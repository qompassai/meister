//! The transfer pipeline (SPEC §1–§9), in the specification's order:
//! match, remove extras, add missing, copy transforms / active state /
//! components, copy renderer data and blendshape weights, remap
//! references, adapt animation controllers.

use std::collections::{HashMap, HashSet};

use crate::humanoid::{ScaleDiagnosis, armature_scale_diagnosis};
use crate::matching::{Matches, build_matches, invert};
use crate::model::{
    Assets, Avatar, Clip, ClipId, CompKind, Controller, ControllerId, FieldValue, MeshOrigin,
    Motion, Node, NodeId, Ref, StateMachine,
};

#[derive(Clone, Debug)]
pub struct Options {
    pub copy_transforms: bool,
    pub add_extra_objects: bool,
    pub remove_extra_objects: bool,
    pub copy_components: bool,
    pub copy_active_state: bool,
    pub copy_materials: bool,
    pub copy_blendshapes: bool,
    /// Safe mode: count broken components instead of removing them.
    pub copy_missing_components: bool,
    pub remove_extra_components: bool,
    /// Asset folder the adapted animation assets are written under.
    pub save_folder: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            copy_transforms: true,
            add_extra_objects: true,
            remove_extra_objects: true,
            copy_components: true,
            copy_active_state: true,
            copy_materials: true,
            copy_blendshapes: true,
            copy_missing_components: false,
            remove_extra_components: false,
            save_folder: "Assets".to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferReport {
    pub transforms_copied: usize,
    pub components_copied: usize,
    pub components_removed: usize,
    pub renderers_updated: usize,
    pub blendshape_weights_copied: usize,
    pub missing_removed: usize,
    pub missing_counted: usize,
    pub created_nodes: Vec<String>,
    pub deleted_nodes: Vec<String>,
    pub produced_assets: Vec<String>,
    pub scale_diagnosis: Option<ScaleDiagnosis>,
}

/// A copied component, identified stably (node, kind, occurrence among
/// non-missing components of that kind on the node) so later removals
/// cannot stale the handle. `created` distinguishes a component cloned
/// wholesale onto the target (all its references are source-space) from
/// one whose values were pasted into an existing target component (its
/// bindings are the target's own; only its plain fields are
/// source-space). Reference remapping depends on the distinction.
#[derive(Clone, Debug)]
struct CopiedRef {
    node: NodeId,
    kind: CompKind,
    occurrence: usize,
    created: bool,
}

pub fn transfer(
    source: &Avatar,
    target: &mut Avatar,
    assets: &mut Assets,
    options: &Options,
) -> TransferReport {
    let mut report = TransferReport {
        scale_diagnosis: armature_scale_diagnosis(source, target),
        ..TransferReport::default()
    };

    let mut matches = build_matches(source, target);

    if options.remove_extra_objects {
        report.deleted_nodes = remove_extra_objects(target, &matches);
        matches = build_matches(source, target);
    }

    let mut created: HashSet<NodeId> = HashSet::new();
    if options.add_extra_objects {
        created = add_missing_objects(source, target, &mut matches);
        for &id in &created {
            report.created_nodes.push(target.path_of(id));
        }
        report.created_nodes.sort();
    }

    let (target_order, _) = target.path_map();
    let mut copied: Vec<CopiedRef> = Vec::new();

    // Main pass.
    for (_, target_id) in &target_order {
        let target_id = *target_id;
        if options.copy_components && !options.copy_missing_components {
            report.missing_removed += remove_missing_components(target, target_id);
        }
        let Some(&source_id) = matches.get(&target_id) else {
            continue;
        };
        let is_root = target_id == target.root;
        if options.copy_transforms {
            let (sp, sr, ss) = {
                let s = source.node(source_id);
                (s.position, s.rotation, s.scale)
            };
            let t = target.node_mut(target_id);
            if is_root {
                t.scale = ss;
            } else {
                t.position = sp;
                t.rotation = sr;
                t.scale = ss;
            }
            report.transforms_copied += 1;
        }
        if options.copy_active_state {
            let active = source.node(source_id).active;
            target.node_mut(target_id).active = active;
        }
        if options.copy_components {
            let ctx = CopyCtx {
                source,
                assets,
                source_id,
                target_id,
                remove_extra: options.remove_extra_components,
                is_created_node: created.contains(&target_id),
            };
            let (n_copied, n_removed) = copy_components_at(target, &ctx, &mut copied);
            report.components_copied += n_copied;
            report.components_removed += n_removed;
        }
    }

    if options.copy_components && options.copy_missing_components {
        for (_, target_id) in &target_order {
            report.missing_counted += count_missing_components(target, *target_id);
        }
    }

    // Renderer / blendshape pass.
    for (_, target_id) in &target_order {
        let target_id = *target_id;
        let Some(&source_id) = matches.get(&target_id) else {
            continue;
        };
        if options.copy_materials && copy_renderer_data(source, target, source_id, target_id) {
            report.renderers_updated += 1;
        }
        if options.copy_blendshapes {
            report.blendshape_weights_copied +=
                copy_blendshape_weights(source, target, assets, source_id, target_id);
        }
    }

    if options.copy_components {
        remap_copied_references(source, target, &copied, &matches);
        let produced = adapt_copied_controllers(source, target, assets, &copied, &matches, options);
        report.produced_assets = produced;
    }

    report
}

// ---------------------------------------------------------------------------
// Structural reconciliation (SPEC §3)
// ---------------------------------------------------------------------------

/// Nodes named by any skinned renderer's root bone or bone list, plus
/// their ancestors up to and including the root.
fn collect_rig_protected(avatar: &Avatar) -> HashSet<NodeId> {
    let mut protected: HashSet<NodeId> = HashSet::new();
    for slot in &avatar.nodes {
        let Some(node) = slot else { continue };
        for comp in &node.components {
            if comp.kind != CompKind::SkinnedMeshRenderer {
                continue;
            }
            let mut seeds: Vec<NodeId> = comp.bones.clone();
            if let Some(root_bone) = comp.root_bone {
                seeds.push(root_bone);
            }
            for seed in seeds {
                let mut current = seed;
                loop {
                    protected.insert(current);
                    if current == avatar.root {
                        break;
                    }
                    match avatar.node(current).parent {
                        Some(parent) => current = parent,
                        None => break,
                    }
                }
            }
        }
    }
    protected
}

fn remove_extra_objects(target: &mut Avatar, matches: &Matches) -> Vec<String> {
    let protected = collect_rig_protected(target);
    let (order, _) = target.path_map();
    let extra: HashSet<NodeId> = order
        .iter()
        .map(|(_, id)| *id)
        .filter(|&id| id != target.root && !matches.contains_key(&id) && !protected.contains(&id))
        .collect();
    // Only subtree roots of the extra set are deleted by name; deleting
    // one deletes its subtree. A protected node can never sit under an
    // extra node (protection includes ancestors), so this is safe.
    let mut deleted_paths: Vec<String> = Vec::new();
    let mut roots: Vec<NodeId> = Vec::new();
    for (path, id) in &order {
        if !extra.contains(id) {
            continue;
        }
        deleted_paths.push(path.clone());
        let parent_is_extra = target.node(*id).parent.is_some_and(|p| extra.contains(&p));
        if !parent_is_extra {
            roots.push(*id);
        }
    }
    for id in roots {
        if target.is_live(id) {
            target.delete_subtree(id);
        }
    }
    deleted_paths
}

fn add_missing_objects(
    source: &Avatar,
    target: &mut Avatar,
    matches: &mut Matches,
) -> HashSet<NodeId> {
    let mut source_to_target = invert(matches);
    let (source_order, _) = source.path_map();
    // Increasing path depth; ties broken by path for determinism.
    let mut by_depth: Vec<&(String, NodeId)> = source_order.iter().collect();
    by_depth.sort_by(|a, b| {
        let da = a.0.matches('/').count();
        let db = b.0.matches('/').count();
        da.cmp(&db).then_with(|| a.0.cmp(&b.0))
    });

    let mut created: HashSet<NodeId> = HashSet::new();
    for (_, source_id) in by_depth {
        let source_id = *source_id;
        if source_to_target.contains_key(&source_id) {
            continue;
        }
        let Some(parent) = source.node(source_id).parent else {
            continue;
        };
        let Some(&target_parent) = source_to_target.get(&parent) else {
            continue;
        };
        let s = source.node(source_id);
        let mut node = Node::new(&s.name);
        node.position = s.position;
        node.rotation = s.rotation;
        node.scale = s.scale;
        let new_id = target.add_node(target_parent, node);
        matches.insert(new_id, source_id);
        source_to_target.insert(source_id, new_id);
        created.insert(new_id);
    }
    created
}

// ---------------------------------------------------------------------------
// Component copy (SPEC §5, §6)
// ---------------------------------------------------------------------------

fn remove_missing_components(avatar: &mut Avatar, node_id: NodeId) -> usize {
    let node = avatar.node_mut(node_id);
    let before = node.components.len();
    node.components.retain(|c| !c.missing);
    before - node.components.len()
}

fn count_missing_components(avatar: &Avatar, node_id: NodeId) -> usize {
    avatar
        .node(node_id)
        .components
        .iter()
        .filter(|c| c.missing)
        .count()
}

/// Indices of a node's live (non-missing) components, in list order.
fn live_comp_indices(node: &Node) -> Vec<usize> {
    node.components
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.missing)
        .map(|(i, _)| i)
        .collect()
}

/// The n-th live component of `kind` on the node: (component index,
/// occurrence). Occurrence counts live components of the kind only.
fn nth_live_of_kind(node: &Node, kind: &CompKind, n: usize) -> Option<(usize, usize)> {
    let mut seen = 0usize;
    for (i, comp) in node.components.iter().enumerate() {
        if comp.missing || &comp.kind != kind {
            continue;
        }
        if seen == n {
            return Some((i, seen));
        }
        seen += 1;
    }
    None
}

/// Per-pair context for the component-copy pass.
struct CopyCtx<'a> {
    source: &'a Avatar,
    assets: &'a Assets,
    source_id: NodeId,
    target_id: NodeId,
    remove_extra: bool,
    is_created_node: bool,
}

fn copy_components_at(
    target: &mut Avatar,
    ctx: &CopyCtx,
    copied: &mut Vec<CopiedRef>,
) -> (usize, usize) {
    let (source, assets, source_id, target_id, remove_extra, is_created_node) = (
        ctx.source,
        ctx.assets,
        ctx.source_id,
        ctx.target_id,
        ctx.remove_extra,
        ctx.is_created_node,
    );
    let source_node = source.node(source_id);
    let src_live = live_comp_indices(source_node);

    // Does any source geometry component here point into the source
    // base's own mesh library? (Mesh renderers carry no mesh of their
    // own and never count, per the specification.)
    let src_geo = src_live.iter().any(|&i| {
        let comp = &source_node.components[i];
        matches!(
            comp.kind,
            CompKind::SkinnedMeshRenderer | CompKind::MeshFilter | CompKind::MeshCollider
        ) && comp
            .mesh
            .is_some_and(|m| assets.meshes[m].origin == MeshOrigin::SourceBase)
    });

    // Source counts per kind (for remove-extra) and the target snapshot.
    let mut source_counts: HashMap<CompKind, usize> = HashMap::new();
    for &i in &src_live {
        *source_counts
            .entry(source_node.components[i].kind.clone())
            .or_insert(0) += 1;
    }
    let target_snapshot: Vec<(usize, CompKind)> = live_comp_indices(target.node(target_id))
        .into_iter()
        .map(|i| (i, target.node(target_id).components[i].kind.clone()))
        .collect();

    let mut n_copied = 0usize;
    let mut occurrence: HashMap<CompKind, usize> = HashMap::new();
    for &i in &src_live {
        let source_comp = &source_node.components[i];
        let kind = source_comp.kind.clone();
        let occ = {
            let e = occurrence.entry(kind.clone()).or_insert(0);
            let v = *e;
            *e += 1;
            v
        };
        if let Some((target_index, _)) = nth_live_of_kind(target.node(target_id), &kind, occ) {
            // Paste values into the existing component, preserving the
            // target's own bindings.
            let target_comp = &mut target.node_mut(target_id).components[target_index];
            let stash = (
                target_comp.mesh,
                target_comp.root_bone,
                target_comp.bones.clone(),
                target_comp.blend_weights.clone(),
                target_comp.materials.clone(),
                target_comp.avatar_asset,
            );
            target_comp.fields = source_comp.fields.clone();
            target_comp.controller = source_comp.controller;
            target_comp.mesh = stash.0;
            target_comp.root_bone = stash.1;
            target_comp.bones = stash.2;
            target_comp.blend_weights = stash.3;
            target_comp.materials = stash.4;
            target_comp.avatar_asset = stash.5;
            copied.push(CopiedRef {
                node: target_id,
                kind,
                occurrence: occ,
                created: false,
            });
            n_copied += 1;
        } else {
            let may_create = !kind.is_geometry() || (is_created_node && !src_geo);
            if may_create {
                target
                    .node_mut(target_id)
                    .components
                    .push(source_comp.clone());
                copied.push(CopiedRef {
                    node: target_id,
                    kind,
                    occurrence: occ,
                    created: true,
                });
                n_copied += 1;
            }
        }
    }

    let mut n_removed = 0usize;
    if remove_extra {
        // Remove, per non-geometry kind, snapshot occurrences at or
        // beyond the source's count. Highest list indices first so
        // earlier indices stay valid while removing.
        let mut per_kind_seen: HashMap<CompKind, usize> = HashMap::new();
        let mut to_remove: Vec<usize> = Vec::new();
        for (index, kind) in &target_snapshot {
            let seen = {
                let e = per_kind_seen.entry(kind.clone()).or_insert(0);
                let v = *e;
                *e += 1;
                v
            };
            if kind.is_geometry() {
                continue;
            }
            let allowed = source_counts.get(kind).copied().unwrap_or(0);
            if seen >= allowed {
                to_remove.push(*index);
            }
        }
        to_remove.sort_unstable_by(|a, b| b.cmp(a));
        for index in to_remove {
            target.node_mut(target_id).components.remove(index);
            n_removed += 1;
        }
    }

    (n_copied, n_removed)
}

// ---------------------------------------------------------------------------
// Renderer data and blendshapes (SPEC §7)
// ---------------------------------------------------------------------------

fn first_renderer(node: &Node) -> Option<usize> {
    node.components
        .iter()
        .position(|c| !c.missing && c.kind.is_renderer())
}

fn copy_renderer_data(
    source: &Avatar,
    target: &mut Avatar,
    source_id: NodeId,
    target_id: NodeId,
) -> bool {
    let (Some(si), Some(ti)) = (
        first_renderer(source.node(source_id)),
        first_renderer(target.node(target_id)),
    ) else {
        return false;
    };
    let materials = source.node(source_id).components[si].materials.clone();
    target.node_mut(target_id).components[ti].materials = materials;
    true
}

fn first_skinned(node: &Node) -> Option<usize> {
    node.components
        .iter()
        .position(|c| !c.missing && c.kind == CompKind::SkinnedMeshRenderer)
}

fn copy_blendshape_weights(
    source: &Avatar,
    target: &mut Avatar,
    assets: &Assets,
    source_id: NodeId,
    target_id: NodeId,
) -> usize {
    let (Some(si), Some(ti)) = (
        first_skinned(source.node(source_id)),
        first_skinned(target.node(target_id)),
    ) else {
        return 0;
    };
    let source_comp = &source.node(source_id).components[si];
    let target_comp = &target.node(target_id).components[ti];
    let (Some(source_mesh_id), Some(target_mesh_id)) = (source_comp.mesh, target_comp.mesh) else {
        return 0;
    };
    let source_mesh = &assets.meshes[source_mesh_id];
    let target_mesh = &assets.meshes[target_mesh_id];
    let source_weights = source_comp.blend_weights.clone();
    // Resolve the whole name mapping before mutating the component.
    let mut assignments: Vec<(usize, f32)> = Vec::new();
    for (i, name) in source_mesh.blendshapes.iter().enumerate() {
        if let Some(j) = target_mesh.blendshape_index(name) {
            assignments.push((j, source_weights.get(i).copied().unwrap_or(0.0)));
        }
    }
    let target_len = target_mesh.blendshapes.len();
    let copied = assignments.len();
    let target_comp = &mut target.node_mut(target_id).components[ti];
    if target_comp.blend_weights.len() < target_len {
        target_comp.blend_weights.resize(target_len, 0.0);
    }
    for (j, weight) in assignments {
        target_comp.blend_weights[j] = weight;
    }
    copied
}

// ---------------------------------------------------------------------------
// Reference remapping (SPEC §8)
// ---------------------------------------------------------------------------

fn resolve_copied(target: &Avatar, copied_ref: &CopiedRef) -> Option<usize> {
    nth_live_of_kind(
        target.node(copied_ref.node),
        &copied_ref.kind,
        copied_ref.occurrence,
    )
    .map(|(i, _)| i)
}

/// Occurrence of a source component among live components of its kind.
fn occurrence_of(source: &Avatar, node_id: NodeId, index: usize) -> Option<(CompKind, usize)> {
    let node = source.node(node_id);
    let comp = node.components.get(index)?;
    if comp.missing {
        return None;
    }
    let occ = node
        .components
        .iter()
        .take(index)
        .filter(|c| !c.missing && c.kind == comp.kind)
        .count();
    Some((comp.kind.clone(), occ))
}

fn remap_ref(
    r: &Ref,
    source: &Avatar,
    target: &Avatar,
    source_to_target: &HashMap<NodeId, NodeId>,
) -> Ref {
    match r {
        Ref::Node(node) => match source_to_target.get(node) {
            Some(&mapped) => Ref::Node(mapped),
            None => r.clone(),
        },
        Ref::Component { node, index } => {
            let (Some(&mapped_node), Some((kind, occ))) = (
                source_to_target.get(node),
                occurrence_of(source, *node, *index),
            ) else {
                return r.clone();
            };
            let target_node = target.node(mapped_node);
            match nth_live_of_kind(target_node, &kind, occ) {
                Some((ti, _)) => Ref::Component {
                    node: mapped_node,
                    index: ti,
                },
                None => {
                    // Kind present but occurrence missing: first of kind.
                    match nth_live_of_kind(target_node, &kind, 0) {
                        Some((ti, _)) => Ref::Component {
                            node: mapped_node,
                            index: ti,
                        },
                        None => r.clone(),
                    }
                }
            }
        }
        Ref::Controller(_) | Ref::Asset(_) => r.clone(),
    }
}

fn remap_value(
    value: &mut FieldValue,
    source: &Avatar,
    target: &Avatar,
    source_to_target: &HashMap<NodeId, NodeId>,
) {
    match value {
        FieldValue::Ref(r) => *r = remap_ref(r, source, target, source_to_target),
        FieldValue::RefList(list) => {
            for r in list {
                *r = remap_ref(r, source, target, source_to_target);
            }
        }
        _ => {}
    }
}

fn remap_copied_references(
    source: &Avatar,
    target: &mut Avatar,
    copied: &[CopiedRef],
    matches: &Matches,
) {
    let source_to_target = invert(matches);
    for copied_ref in copied {
        let node_id = copied_ref.node;
        let Some(index) = resolve_copied(target, copied_ref) else {
            continue;
        };
        // Node references in binding slots are source-space only on a
        // wholesale-created component; a paired component's bindings
        // are the target's own and are never remapped.
        if copied_ref.created {
            let comp = &mut target.node_mut(node_id).components[index];
            if let Some(bone) = comp.root_bone
                && let Some(&mapped) = source_to_target.get(&bone)
            {
                comp.root_bone = Some(mapped);
            }
            for bone in &mut comp.bones {
                if let Some(&mapped) = source_to_target.get(bone) {
                    *bone = mapped;
                }
            }
        }
        let mut fields = std::mem::take(&mut target.node_mut(node_id).components[index].fields);
        for (_, value) in &mut fields {
            remap_value(value, source, target, &source_to_target);
        }
        target.node_mut(node_id).components[index].fields = fields;
    }
}

// ---------------------------------------------------------------------------
// Animation controller adaptation (SPEC §9)
// ---------------------------------------------------------------------------

fn sanitize_folder_segment(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.trim().is_empty() {
        "Avatar".to_string()
    } else {
        cleaned
    }
}

fn adapt_copied_controllers(
    source: &Avatar,
    target: &mut Avatar,
    assets: &mut Assets,
    copied: &[CopiedRef],
    matches: &Matches,
    options: &Options,
) -> Vec<String> {
    let source_to_target = invert(matches);
    // Path remap: source path -> matched target node's path.
    let (source_order, _) = source.path_map();
    let mut path_remap: HashMap<String, String> = HashMap::new();
    for (path, source_id) in &source_order {
        if let Some(&target_id) = source_to_target.get(source_id) {
            path_remap.insert(path.clone(), target.path_of(target_id));
        }
    }
    if path_remap.iter().all(|(k, v)| k == v) {
        return Vec::new();
    }

    let folder = format!(
        "{}/AvatarDataTransfer/{}",
        options.save_folder.trim_end_matches('/'),
        sanitize_folder_segment(&target.name)
    );

    let mut adapter = ControllerAdapter {
        path_remap: &path_remap,
        folder: &folder,
        controller_cache: HashMap::new(),
        clip_cache: HashMap::new(),
        produced: Vec::new(),
    };

    // Collect the controller slots to rewrite first (indices stay valid
    // because adaptation only appends assets).
    let mut slots: Vec<(NodeId, usize)> = Vec::new();
    for copied_ref in copied {
        if let Some(index) = resolve_copied(target, copied_ref) {
            slots.push((copied_ref.node, index));
        }
    }

    for (node_id, index) in slots {
        // Animator controller slot.
        if let Some(controller_id) = target.node(node_id).components[index].controller {
            let adapted = adapter.clone_controller(assets, controller_id);
            target.node_mut(node_id).components[index].controller = Some(adapted);
        }
        // Controller references in plain fields.
        let mut fields = std::mem::take(&mut target.node_mut(node_id).components[index].fields);
        for (_, value) in &mut fields {
            let mut stack: Vec<&mut Ref> = Vec::new();
            match value {
                FieldValue::Ref(r) => stack.push(r),
                FieldValue::RefList(list) => stack.extend(list.iter_mut()),
                _ => {}
            }
            for r in stack {
                if let Ref::Controller(id) = *r {
                    let adapted = adapter.clone_controller(assets, id);
                    *r = Ref::Controller(adapted);
                }
            }
        }
        target.node_mut(node_id).components[index].fields = fields;
    }

    adapter.produced
}

struct ControllerAdapter<'a> {
    path_remap: &'a HashMap<String, String>,
    folder: &'a str,
    controller_cache: HashMap<ControllerId, ControllerId>,
    clip_cache: HashMap<ClipId, ClipId>,
    produced: Vec<String>,
}

impl ControllerAdapter<'_> {
    fn clone_controller(&mut self, assets: &mut Assets, id: ControllerId) -> ControllerId {
        if let Some(&cached) = self.controller_cache.get(&id) {
            return cached;
        }
        let original = assets.controllers[id].clone();

        if let Some(base) = original.override_base {
            let new_base = self.clone_controller(assets, base);
            let mut overrides: Vec<(ClipId, Option<ClipId>)> = Vec::new();
            for (key, value) in &original.overrides {
                let new_key = self.clip_cache.get(key).copied().unwrap_or(*key);
                let new_value = value.map(|v| self.clone_clip(assets, v));
                overrides.push((new_key, new_value));
            }
            let mut rebuilt = Controller::new(&format!("{}_ADT", original.name));
            rebuilt.override_base = Some(new_base);
            rebuilt.overrides = overrides;
            self.produced.push(format!(
                "{}/{}.overrideController",
                self.folder, rebuilt.name
            ));
            let new_id = assets.add_controller(rebuilt);
            self.controller_cache.insert(id, new_id);
            return new_id;
        }

        if !original.has_asset {
            self.controller_cache.insert(id, id);
            return id;
        }

        let mut cloned = original.clone();
        cloned.name = format!("{}_ADT", original.name);
        for layer in &mut cloned.layers {
            self.remap_state_machine(assets, &mut layer.state_machine);
        }
        self.produced
            .push(format!("{}/{}.controller", self.folder, cloned.name));
        let new_id = assets.add_controller(cloned);
        self.controller_cache.insert(id, new_id);
        new_id
    }

    fn remap_state_machine(&mut self, assets: &mut Assets, machine: &mut StateMachine) {
        for state in &mut machine.states {
            let motion = std::mem::replace(&mut state.motion, Motion::None);
            state.motion = self.remap_motion(assets, motion);
        }
        for child in &mut machine.children {
            self.remap_state_machine(assets, child);
        }
    }

    fn remap_motion(&mut self, assets: &mut Assets, motion: Motion) -> Motion {
        match motion {
            Motion::None => Motion::None,
            Motion::Clip(id) => Motion::Clip(self.clone_clip(assets, id)),
            Motion::BlendTree(children) => Motion::BlendTree(
                children
                    .into_iter()
                    .map(|m| self.remap_motion(assets, m))
                    .collect(),
            ),
        }
    }

    fn clone_clip(&mut self, assets: &mut Assets, id: ClipId) -> ClipId {
        if let Some(&cached) = self.clip_cache.get(&id) {
            return cached;
        }
        let original = assets.clips[id].clone();
        let mut cloned = Clip {
            name: format!("{}_ADT", original.name),
            bindings: original.bindings.clone(),
        };
        for binding in &mut cloned.bindings {
            if let Some(new_path) = self.path_remap.get(&binding.path)
                && *new_path != binding.path
            {
                binding.path = new_path.clone();
            }
        }
        self.produced
            .push(format!("{}/{}.anim", self.folder, cloned.name));
        let new_id = assets.add_clip(cloned);
        self.clip_cache.insert(id, new_id);
        new_id
    }
}
