//! JSON document binding for the transfer model.
//!
//! The makers (meister, ardor) speak JSON over MCP; this module is
//! the single binding between a JSON document and the core model, so
//! every host runs the identical transfer from the identical
//! document. A transfer document is:
//!
//! ```text
//! { "assets":  { "meshes": [...], "clips": [...], "controllers": [...] },
//!   "source":  { "name": ..., "root": 0, "nodes": [node | null, ...] },
//!   "target":  { ... same shape as source ... },
//!   "options": { ... optional; every field optional ... } }
//! ```
//!
//! Ids (nodes, meshes, clips, controllers) are arena indices, as in
//! the model. Node `parent`/`children` are carried verbatim: the
//! document is authoritative for the arena it describes. Unknown
//! keys are refused, never ignored — a misspelled field is a
//! document error, not a silent default.
//!
//! [`run_transfer_document`] is the whole surface: parse, transfer,
//! and render `{ "report": ..., "target": ..., "assets": ... }`.

use std::fmt;

use serde_json::{Map, Value, json};

use crate::humanoid::ScaleDiagnosis;
use crate::model::{
    Assets, Avatar, Binding, Clip, CompKind, Component, Controller, FieldValue, Layer, Mesh,
    MeshOrigin, Motion, Node, Ref, State, StateMachine,
};
use crate::transfer::{Options, TransferReport};

/// A document that does not describe a valid transfer input.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentError(pub String);

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "document_invalid: {}", self.0)
    }
}

impl std::error::Error for DocumentError {}

type DResult<T> = Result<T, DocumentError>;

fn err<T>(msg: impl Into<String>) -> DResult<T> {
    Err(DocumentError(msg.into()))
}

/// Bounds (Tiger Style: no unbounded work on an untrusted document).
const MAX_NODES: usize = 100_000;
const MAX_ASSETS: usize = 100_000;
const MAX_FIELDS: usize = 10_000;

// ---------------------------------------------------------------------------
// Scalar helpers
// ---------------------------------------------------------------------------

fn obj<'a>(v: &'a Value, what: &str) -> DResult<&'a Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| DocumentError(format!("{what}: expected an object")))
}

fn arr<'a>(v: &'a Value, what: &str) -> DResult<&'a Vec<Value>> {
    v.as_array()
        .ok_or_else(|| DocumentError(format!("{what}: expected an array")))
}

fn key<'a>(o: &'a Map<String, Value>, k: &str, what: &str) -> DResult<&'a Value> {
    o.get(k)
        .ok_or_else(|| DocumentError(format!("{what}: missing key `{k}`")))
}

fn opt_key<'a>(o: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    o.get(k).filter(|v| !v.is_null())
}

fn reject_unknown(o: &Map<String, Value>, allowed: &[&str], what: &str) -> DResult<()> {
    for k in o.keys() {
        if !allowed.contains(&k.as_str()) {
            return err(format!("{what}: unknown key `{k}`"));
        }
    }
    Ok(())
}

fn as_str(v: &Value, what: &str) -> DResult<String> {
    v.as_str()
        .map(str::to_string)
        .ok_or_else(|| DocumentError(format!("{what}: expected a string")))
}

fn as_bool(v: &Value, what: &str) -> DResult<bool> {
    v.as_bool()
        .ok_or_else(|| DocumentError(format!("{what}: expected a boolean")))
}

fn as_usize(v: &Value, what: &str) -> DResult<usize> {
    let n = v
        .as_u64()
        .ok_or_else(|| DocumentError(format!("{what}: expected a non-negative integer")))?;
    usize::try_from(n).map_err(|_| DocumentError(format!("{what}: integer out of range")))
}

fn as_u32(v: &Value, what: &str) -> DResult<u32> {
    let n = as_usize(v, what)?;
    u32::try_from(n).map_err(|_| DocumentError(format!("{what}: integer out of range")))
}

fn as_i64(v: &Value, what: &str) -> DResult<i64> {
    v.as_i64()
        .ok_or_else(|| DocumentError(format!("{what}: expected an integer")))
}

fn as_f32(v: &Value, what: &str) -> DResult<f32> {
    let n = v
        .as_f64()
        .ok_or_else(|| DocumentError(format!("{what}: expected a number")))?;
    Ok(n as f32)
}

fn str_list(v: &Value, what: &str) -> DResult<Vec<String>> {
    arr(v, what)?.iter().map(|x| as_str(x, what)).collect()
}

fn usize_list(v: &Value, what: &str) -> DResult<Vec<usize>> {
    arr(v, what)?.iter().map(|x| as_usize(x, what)).collect()
}

fn u32_list(v: &Value, what: &str) -> DResult<Vec<u32>> {
    arr(v, what)?.iter().map(|x| as_u32(x, what)).collect()
}

fn f32_list(v: &Value, what: &str) -> DResult<Vec<f32>> {
    arr(v, what)?.iter().map(|x| as_f32(x, what)).collect()
}

fn vec3(v: &Value, what: &str) -> DResult<[f32; 3]> {
    let xs = f32_list(v, what)?;
    xs.try_into()
        .map_err(|_| DocumentError(format!("{what}: expected exactly 3 numbers")))
}

fn vec4(v: &Value, what: &str) -> DResult<[f32; 4]> {
    let xs = f32_list(v, what)?;
    xs.try_into()
        .map_err(|_| DocumentError(format!("{what}: expected exactly 4 numbers")))
}

fn opt_usize(o: &Map<String, Value>, k: &str, what: &str) -> DResult<Option<usize>> {
    match opt_key(o, k) {
        Some(v) => Ok(Some(as_usize(v, what)?)),
        None => Ok(None),
    }
}

fn opt_u32(o: &Map<String, Value>, k: &str, what: &str) -> DResult<Option<u32>> {
    match opt_key(o, k) {
        Some(v) => Ok(Some(as_u32(v, what)?)),
        None => Ok(None),
    }
}

// ---------------------------------------------------------------------------
// Assets
// ---------------------------------------------------------------------------

fn mesh_from_json(v: &Value) -> DResult<Mesh> {
    let o = obj(v, "mesh")?;
    reject_unknown(o, &["name", "origin", "blendshapes"], "mesh")?;
    let origin_v = key(o, "origin", "mesh")?;
    let origin = match origin_v.as_str() {
        Some("source_base") => MeshOrigin::SourceBase,
        _ => {
            let oo = obj(origin_v, "mesh.origin")?;
            reject_unknown(oo, &["external"], "mesh.origin")?;
            MeshOrigin::External(as_u32(key(oo, "external", "mesh.origin")?, "mesh.origin")?)
        }
    };
    Ok(Mesh {
        name: as_str(key(o, "name", "mesh")?, "mesh.name")?,
        origin,
        blendshapes: str_list(key(o, "blendshapes", "mesh")?, "mesh.blendshapes")?,
    })
}

fn mesh_to_json(m: &Mesh) -> Value {
    let origin = match m.origin {
        MeshOrigin::SourceBase => json!("source_base"),
        MeshOrigin::External(id) => json!({ "external": id }),
    };
    json!({ "name": m.name, "origin": origin, "blendshapes": m.blendshapes })
}

fn binding_from_json(v: &Value) -> DResult<Binding> {
    let o = obj(v, "binding")?;
    reject_unknown(o, &["path", "property", "object_ref", "data"], "binding")?;
    Ok(Binding {
        path: as_str(key(o, "path", "binding")?, "binding.path")?,
        property: as_str(key(o, "property", "binding")?, "binding.property")?,
        object_ref: as_bool(key(o, "object_ref", "binding")?, "binding.object_ref")?,
        data: f32_list(key(o, "data", "binding")?, "binding.data")?,
    })
}

fn binding_to_json(b: &Binding) -> Value {
    json!({
        "path": b.path,
        "property": b.property,
        "object_ref": b.object_ref,
        "data": b.data,
    })
}

fn clip_from_json(v: &Value) -> DResult<Clip> {
    let o = obj(v, "clip")?;
    reject_unknown(o, &["name", "bindings"], "clip")?;
    let bindings = arr(key(o, "bindings", "clip")?, "clip.bindings")?
        .iter()
        .map(binding_from_json)
        .collect::<DResult<Vec<_>>>()?;
    Ok(Clip {
        name: as_str(key(o, "name", "clip")?, "clip.name")?,
        bindings,
    })
}

fn clip_to_json(c: &Clip) -> Value {
    let bindings: Vec<Value> = c.bindings.iter().map(binding_to_json).collect();
    json!({ "name": c.name, "bindings": bindings })
}

fn motion_from_json(v: &Value) -> DResult<Motion> {
    if v.as_str() == Some("none") {
        return Ok(Motion::None);
    }
    let o = obj(v, "motion")?;
    reject_unknown(o, &["clip", "blend_tree"], "motion")?;
    if let Some(clip) = opt_key(o, "clip") {
        return Ok(Motion::Clip(as_usize(clip, "motion.clip")?));
    }
    if let Some(tree) = opt_key(o, "blend_tree") {
        let children = arr(tree, "motion.blend_tree")?
            .iter()
            .map(motion_from_json)
            .collect::<DResult<Vec<_>>>()?;
        return Ok(Motion::BlendTree(children));
    }
    err("motion: expected \"none\", {\"clip\": id}, or {\"blend_tree\": [...]}")
}

fn motion_to_json(m: &Motion) -> Value {
    match m {
        Motion::None => json!("none"),
        Motion::Clip(id) => json!({ "clip": id }),
        Motion::BlendTree(children) => {
            json!({ "blend_tree": children.iter().map(motion_to_json).collect::<Vec<_>>() })
        }
    }
}

fn state_machine_from_json(v: &Value) -> DResult<StateMachine> {
    let o = obj(v, "state_machine")?;
    reject_unknown(o, &["states", "children"], "state_machine")?;
    let mut states = Vec::new();
    for sv in arr(key(o, "states", "state_machine")?, "state_machine.states")? {
        let so = obj(sv, "state")?;
        reject_unknown(so, &["name", "motion"], "state")?;
        states.push(State {
            name: as_str(key(so, "name", "state")?, "state.name")?,
            motion: motion_from_json(key(so, "motion", "state")?)?,
        });
    }
    let mut children = Vec::new();
    for cv in arr(
        key(o, "children", "state_machine")?,
        "state_machine.children",
    )? {
        children.push(state_machine_from_json(cv)?);
    }
    Ok(StateMachine { states, children })
}

fn state_machine_to_json(sm: &StateMachine) -> Value {
    let states: Vec<Value> = sm
        .states
        .iter()
        .map(|s| json!({ "name": s.name, "motion": motion_to_json(&s.motion) }))
        .collect();
    let children: Vec<Value> = sm.children.iter().map(state_machine_to_json).collect();
    json!({ "states": states, "children": children })
}

fn controller_from_json(v: &Value) -> DResult<Controller> {
    let o = obj(v, "controller")?;
    reject_unknown(
        o,
        &["name", "has_asset", "layers", "override_base", "overrides"],
        "controller",
    )?;
    let mut layers = Vec::new();
    for lv in arr(key(o, "layers", "controller")?, "controller.layers")? {
        let lo = obj(lv, "layer")?;
        reject_unknown(lo, &["state_machine"], "layer")?;
        layers.push(Layer {
            state_machine: state_machine_from_json(key(lo, "state_machine", "layer")?)?,
        });
    }
    let mut overrides = Vec::new();
    for ov in arr(key(o, "overrides", "controller")?, "controller.overrides")? {
        let pair = arr(ov, "controller.overrides entry")?;
        if pair.len() != 2 {
            return err("controller.overrides entry: expected [clip, clip | null]");
        }
        let base = as_usize(&pair[0], "controller.overrides base")?;
        let replacement = if pair[1].is_null() {
            None
        } else {
            Some(as_usize(&pair[1], "controller.overrides replacement")?)
        };
        overrides.push((base, replacement));
    }
    Ok(Controller {
        name: as_str(key(o, "name", "controller")?, "controller.name")?,
        has_asset: as_bool(key(o, "has_asset", "controller")?, "controller.has_asset")?,
        layers,
        override_base: opt_usize(o, "override_base", "controller.override_base")?,
        overrides,
    })
}

fn controller_to_json(c: &Controller) -> Value {
    let layers: Vec<Value> = c
        .layers
        .iter()
        .map(|l| json!({ "state_machine": state_machine_to_json(&l.state_machine) }))
        .collect();
    let overrides: Vec<Value> = c
        .overrides
        .iter()
        .map(|(base, replacement)| json!([base, replacement]))
        .collect();
    json!({
        "name": c.name,
        "has_asset": c.has_asset,
        "layers": layers,
        "override_base": c.override_base,
        "overrides": overrides,
    })
}

/// Parse the shared asset table.
pub fn assets_from_json(v: &Value) -> DResult<Assets> {
    let o = obj(v, "assets")?;
    reject_unknown(o, &["meshes", "clips", "controllers"], "assets")?;
    let meshes_v = arr(key(o, "meshes", "assets")?, "assets.meshes")?;
    let clips_v = arr(key(o, "clips", "assets")?, "assets.clips")?;
    let controllers_v = arr(key(o, "controllers", "assets")?, "assets.controllers")?;
    if meshes_v.len() + clips_v.len() + controllers_v.len() > MAX_ASSETS {
        return err("assets: table exceeds the size bound");
    }
    let mut assets = Assets::new();
    for mv in meshes_v {
        assets.add_mesh(mesh_from_json(mv)?);
    }
    for cv in clips_v {
        assets.add_clip(clip_from_json(cv)?);
    }
    for cv in controllers_v {
        assets.add_controller(controller_from_json(cv)?);
    }
    Ok(assets)
}

/// Render the shared asset table.
pub fn assets_to_json(a: &Assets) -> Value {
    json!({
        "meshes": a.meshes.iter().map(mesh_to_json).collect::<Vec<_>>(),
        "clips": a.clips.iter().map(clip_to_json).collect::<Vec<_>>(),
        "controllers": a.controllers.iter().map(controller_to_json).collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// Components, fields, references
// ---------------------------------------------------------------------------

fn ref_from_json(v: &Value) -> DResult<Ref> {
    let o = obj(v, "ref")?;
    reject_unknown(o, &["node", "component", "controller", "asset"], "ref")?;
    if let Some(n) = opt_key(o, "node") {
        return Ok(Ref::Node(as_usize(n, "ref.node")?));
    }
    if let Some(c) = opt_key(o, "component") {
        let co = obj(c, "ref.component")?;
        reject_unknown(co, &["node", "index"], "ref.component")?;
        return Ok(Ref::Component {
            node: as_usize(key(co, "node", "ref.component")?, "ref.component.node")?,
            index: as_usize(key(co, "index", "ref.component")?, "ref.component.index")?,
        });
    }
    if let Some(c) = opt_key(o, "controller") {
        return Ok(Ref::Controller(as_usize(c, "ref.controller")?));
    }
    if let Some(a) = opt_key(o, "asset") {
        return Ok(Ref::Asset(as_u32(a, "ref.asset")?));
    }
    err("ref: expected one of node / component / controller / asset")
}

fn ref_to_json(r: &Ref) -> Value {
    match r {
        Ref::Node(id) => json!({ "node": id }),
        Ref::Component { node, index } => json!({ "component": { "node": node, "index": index } }),
        Ref::Controller(id) => json!({ "controller": id }),
        Ref::Asset(id) => json!({ "asset": id }),
    }
}

fn field_from_json(v: &Value) -> DResult<FieldValue> {
    let o = obj(v, "field value")?;
    reject_unknown(
        o,
        &["float", "int", "bool", "text", "ref", "ref_list"],
        "field value",
    )?;
    if let Some(x) = opt_key(o, "float") {
        return Ok(FieldValue::Float(as_f32(x, "field.float")?));
    }
    if let Some(x) = opt_key(o, "int") {
        return Ok(FieldValue::Int(as_i64(x, "field.int")?));
    }
    if let Some(x) = opt_key(o, "bool") {
        return Ok(FieldValue::Bool(as_bool(x, "field.bool")?));
    }
    if let Some(x) = opt_key(o, "text") {
        return Ok(FieldValue::Text(as_str(x, "field.text")?));
    }
    if let Some(x) = opt_key(o, "ref") {
        return Ok(FieldValue::Ref(ref_from_json(x)?));
    }
    if let Some(x) = opt_key(o, "ref_list") {
        let refs = arr(x, "field.ref_list")?
            .iter()
            .map(ref_from_json)
            .collect::<DResult<Vec<_>>>()?;
        return Ok(FieldValue::RefList(refs));
    }
    err("field value: expected one of float / int / bool / text / ref / ref_list")
}

fn field_to_json(f: &FieldValue) -> Value {
    match f {
        FieldValue::Float(x) => json!({ "float": x }),
        FieldValue::Int(x) => json!({ "int": x }),
        FieldValue::Bool(x) => json!({ "bool": x }),
        FieldValue::Text(x) => json!({ "text": x }),
        FieldValue::Ref(r) => json!({ "ref": ref_to_json(r) }),
        FieldValue::RefList(rs) => {
            json!({ "ref_list": rs.iter().map(ref_to_json).collect::<Vec<_>>() })
        }
    }
}

fn kind_from_json(v: &Value) -> DResult<CompKind> {
    match v.as_str() {
        Some("skinned_mesh_renderer") => return Ok(CompKind::SkinnedMeshRenderer),
        Some("mesh_renderer") => return Ok(CompKind::MeshRenderer),
        Some("mesh_filter") => return Ok(CompKind::MeshFilter),
        Some("mesh_collider") => return Ok(CompKind::MeshCollider),
        Some("animator") => return Ok(CompKind::Animator),
        _ => {}
    }
    let o = obj(v, "component.kind")?;
    reject_unknown(o, &["generic"], "component.kind")?;
    Ok(CompKind::Generic(as_str(
        key(o, "generic", "component.kind")?,
        "component.kind.generic",
    )?))
}

fn kind_to_json(k: &CompKind) -> Value {
    match k {
        CompKind::SkinnedMeshRenderer => json!("skinned_mesh_renderer"),
        CompKind::MeshRenderer => json!("mesh_renderer"),
        CompKind::MeshFilter => json!("mesh_filter"),
        CompKind::MeshCollider => json!("mesh_collider"),
        CompKind::Animator => json!("animator"),
        CompKind::Generic(name) => json!({ "generic": name }),
    }
}

fn component_from_json(v: &Value) -> DResult<Component> {
    let o = obj(v, "component")?;
    reject_unknown(
        o,
        &[
            "kind",
            "missing",
            "mesh",
            "root_bone",
            "bones",
            "blend_weights",
            "materials",
            "avatar_asset",
            "controller",
            "fields",
        ],
        "component",
    )?;
    let mut comp = Component::new(kind_from_json(key(o, "kind", "component")?)?);
    if let Some(m) = opt_key(o, "missing") {
        comp.missing = as_bool(m, "component.missing")?;
    }
    comp.mesh = opt_usize(o, "mesh", "component.mesh")?;
    comp.root_bone = opt_usize(o, "root_bone", "component.root_bone")?;
    if let Some(b) = opt_key(o, "bones") {
        comp.bones = usize_list(b, "component.bones")?;
    }
    if let Some(w) = opt_key(o, "blend_weights") {
        comp.blend_weights = f32_list(w, "component.blend_weights")?;
    }
    if let Some(m) = opt_key(o, "materials") {
        comp.materials = u32_list(m, "component.materials")?;
    }
    comp.avatar_asset = opt_u32(o, "avatar_asset", "component.avatar_asset")?;
    comp.controller = opt_usize(o, "controller", "component.controller")?;
    if let Some(f) = opt_key(o, "fields") {
        let fields = arr(f, "component.fields")?;
        if fields.len() > MAX_FIELDS {
            return err("component.fields: exceeds the size bound");
        }
        for fv in fields {
            let pair = arr(fv, "component.fields entry")?;
            if pair.len() != 2 {
                return err("component.fields entry: expected [name, value]");
            }
            let name = as_str(&pair[0], "component.fields entry name")?;
            comp.fields.push((name, field_from_json(&pair[1])?));
        }
    }
    Ok(comp)
}

fn component_to_json(c: &Component) -> Value {
    let fields: Vec<Value> = c
        .fields
        .iter()
        .map(|(name, value)| json!([name, field_to_json(value)]))
        .collect();
    json!({
        "kind": kind_to_json(&c.kind),
        "missing": c.missing,
        "mesh": c.mesh,
        "root_bone": c.root_bone,
        "bones": c.bones,
        "blend_weights": c.blend_weights,
        "materials": c.materials,
        "avatar_asset": c.avatar_asset,
        "controller": c.controller,
        "fields": fields,
    })
}

// ---------------------------------------------------------------------------
// Avatars
// ---------------------------------------------------------------------------

fn node_from_json(v: &Value) -> DResult<Node> {
    let o = obj(v, "node")?;
    reject_unknown(
        o,
        &[
            "name",
            "parent",
            "children",
            "position",
            "rotation",
            "scale",
            "active",
            "components",
        ],
        "node",
    )?;
    let mut node = Node::new(&as_str(key(o, "name", "node")?, "node.name")?);
    node.parent = opt_usize(o, "parent", "node.parent")?;
    if let Some(c) = opt_key(o, "children") {
        node.children = usize_list(c, "node.children")?;
    }
    if let Some(p) = opt_key(o, "position") {
        node.position = vec3(p, "node.position")?;
    }
    if let Some(r) = opt_key(o, "rotation") {
        node.rotation = vec4(r, "node.rotation")?;
    }
    if let Some(s) = opt_key(o, "scale") {
        node.scale = vec3(s, "node.scale")?;
    }
    if let Some(a) = opt_key(o, "active") {
        node.active = as_bool(a, "node.active")?;
    }
    if let Some(cs) = opt_key(o, "components") {
        for cv in arr(cs, "node.components")? {
            node.components.push(component_from_json(cv)?);
        }
    }
    Ok(node)
}

fn node_to_json(n: &Node) -> Value {
    let components: Vec<Value> = n.components.iter().map(component_to_json).collect();
    json!({
        "name": n.name,
        "parent": n.parent,
        "children": n.children,
        "position": n.position,
        "rotation": n.rotation,
        "scale": n.scale,
        "active": n.active,
        "components": components,
    })
}

/// Parse one avatar (arena form: `nodes` in arena order, `null` for
/// a tombstoned slot; `root` defaults to 0).
pub fn avatar_from_json(v: &Value) -> DResult<Avatar> {
    let o = obj(v, "avatar")?;
    reject_unknown(o, &["name", "root", "nodes"], "avatar")?;
    let nodes_v = arr(key(o, "nodes", "avatar")?, "avatar.nodes")?;
    if nodes_v.len() > MAX_NODES {
        return err("avatar.nodes: exceeds the size bound");
    }
    if nodes_v.is_empty() {
        return err("avatar.nodes: an avatar has at least a root node");
    }
    let mut nodes = Vec::with_capacity(nodes_v.len());
    for nv in nodes_v {
        if nv.is_null() {
            nodes.push(None);
        } else {
            nodes.push(Some(node_from_json(nv)?));
        }
    }
    let root = match opt_key(o, "root") {
        Some(r) => as_usize(r, "avatar.root")?,
        None => 0,
    };
    if root >= nodes.len() || nodes[root].is_none() {
        return err("avatar.root: does not name a live node");
    }
    Ok(Avatar {
        name: as_str(key(o, "name", "avatar")?, "avatar.name")?,
        nodes,
        root,
    })
}

/// Render one avatar in arena form.
pub fn avatar_to_json(a: &Avatar) -> Value {
    let nodes: Vec<Value> = a
        .nodes
        .iter()
        .map(|n| match n {
            Some(node) => node_to_json(node),
            None => Value::Null,
        })
        .collect();
    json!({ "name": a.name, "root": a.root, "nodes": nodes })
}

// ---------------------------------------------------------------------------
// Options and report
// ---------------------------------------------------------------------------

/// Parse transfer options; absent document or absent fields take
/// the core defaults.
pub fn options_from_json(v: Option<&Value>) -> DResult<Options> {
    let mut options = Options::default();
    let Some(v) = v else { return Ok(options) };
    let o = obj(v, "options")?;
    reject_unknown(
        o,
        &[
            "copy_transforms",
            "add_extra_objects",
            "remove_extra_objects",
            "copy_components",
            "copy_active_state",
            "copy_materials",
            "copy_blendshapes",
            "copy_missing_components",
            "remove_extra_components",
            "save_folder",
        ],
        "options",
    )?;
    let flag = |k: &str, slot: &mut bool| -> DResult<()> {
        if let Some(v) = opt_key(o, k) {
            *slot = as_bool(v, "options flag")?;
        }
        Ok(())
    };
    flag("copy_transforms", &mut options.copy_transforms)?;
    flag("add_extra_objects", &mut options.add_extra_objects)?;
    flag("remove_extra_objects", &mut options.remove_extra_objects)?;
    flag("copy_components", &mut options.copy_components)?;
    flag("copy_active_state", &mut options.copy_active_state)?;
    flag("copy_materials", &mut options.copy_materials)?;
    flag("copy_blendshapes", &mut options.copy_blendshapes)?;
    flag(
        "copy_missing_components",
        &mut options.copy_missing_components,
    )?;
    flag(
        "remove_extra_components",
        &mut options.remove_extra_components,
    )?;
    if let Some(f) = opt_key(o, "save_folder") {
        options.save_folder = as_str(f, "options.save_folder")?;
    }
    Ok(options)
}

fn diagnosis_to_json(d: &ScaleDiagnosis) -> Value {
    json!({
        "source_scale_x": d.source_scale_x,
        "target_scale_x": d.target_scale_x,
        "ratio": d.ratio,
    })
}

/// Render a transfer report.
pub fn report_to_json(r: &TransferReport) -> Value {
    let diagnosis = match &r.scale_diagnosis {
        Some(d) => diagnosis_to_json(d),
        None => Value::Null,
    };
    json!({
        "transforms_copied": r.transforms_copied,
        "components_copied": r.components_copied,
        "components_removed": r.components_removed,
        "renderers_updated": r.renderers_updated,
        "blendshape_weights_copied": r.blendshape_weights_copied,
        "missing_removed": r.missing_removed,
        "missing_counted": r.missing_counted,
        "created_nodes": r.created_nodes,
        "deleted_nodes": r.deleted_nodes,
        "produced_assets": r.produced_assets,
        "scale_diagnosis": diagnosis,
    })
}

// ---------------------------------------------------------------------------
// The whole surface
// ---------------------------------------------------------------------------

/// Run one transfer from a document
/// `{assets, source, target, options?}` and render
/// `{report, target, assets}` (the asset table as adapted — cloned
/// controllers and clips are appended by the transfer).
pub fn run_transfer_document(doc: &Value) -> DResult<Value> {
    let o = obj(doc, "transfer document")?;
    reject_unknown(
        o,
        &["assets", "source", "target", "options"],
        "transfer document",
    )?;
    let mut assets = assets_from_json(key(o, "assets", "transfer document")?)?;
    let source = avatar_from_json(key(o, "source", "transfer document")?)?;
    let mut target = avatar_from_json(key(o, "target", "transfer document")?)?;
    let options = options_from_json(opt_key(o, "options"))?;
    let report = crate::transfer::transfer(&source, &mut target, &mut assets, &options);
    Ok(json!({
        "report": report_to_json(&report),
        "target": avatar_to_json(&target),
        "assets": assets_to_json(&assets),
    }))
}
