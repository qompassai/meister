//! The `estate-rig/1` model format: typed model, fail-fast
//! path-qualified validator (`parse_model`), and the deterministic
//! writer (`write_model`). The contract mirrors the `.iki` v1 format
//! (zeikar/iki, MIT) read firsthand from `packages/format/src`
//! (types, validator, parameters, animations), versioned as the
//! estate's own. Every error names its path, e.g.
//! `parts[3].mesh.indices[12]`.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const FORMAT_MARKER: &str = "estate-rig/1";
pub const FORMAT_VERSION: u64 = 1;
pub const GENERATOR_LABEL_MAX: usize = 128;
pub const DEFAULT_LOOP: &str = "Idle";
pub const DEFAULT_FADE_SECONDS: f64 = 0.4;

/// The Cubism-standard parameter ids (iki `StandardParameter`).
pub const STANDARD_PARAMETERS: &[&str] = &[
    "ParamMouthOpenY",
    "ParamMouthForm",
    "ParamMouthWidth",
    "ParamMouthX",
    "ParamMouthCorner",
    "ParamEyeLOpen",
    "ParamEyeROpen",
    "ParamEyeLSmile",
    "ParamEyeRSmile",
    "ParamEyeLForm",
    "ParamEyeRForm",
    "ParamEyeBallX",
    "ParamEyeBallY",
    "ParamAngleX",
    "ParamAngleY",
    "ParamAngleZ",
    "ParamBodyAngleX",
    "ParamBodyAngleY",
    "ParamBodyAngleZ",
    "ParamBreath",
    "ParamAmbientSway",
    "ParamBrowLY",
    "ParamBrowRY",
    "ParamBrowLAngle",
    "ParamBrowRAngle",
    "ParamCheek",
    "ParamHairSwayX",
    "ParamHairSwayZ",
    "ParamHairBackSway",
    "ParamHairBackWave",
    "ParamHairBackLift",
    "ParamHairFrontLift",
    "ParamHairFrontLiftB",
    "ParamHairSideWave",
    "ParamHairSideLift",
    "ParamArmL",
    "ParamArmR",
    "ParamElbowL",
    "ParamElbowR",
    "ParamArmPoseL",
    "ParamArmPoseR",
    "ParamArmPoseAngleL",
    "ParamArmPoseAngleR",
];

/// Parameters a loop may never animate (procedural in the host).
const LOOP_FORBIDDEN: &[&str] = &[
    "ParamEyeLOpen",
    "ParamEyeROpen",
    "ParamBreath",
    "ParamAmbientSway",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Generator {
    pub tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rigger: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Texture {
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UvRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureRef {
    pub index: usize,
    pub uv: UvRect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub x: f64,
    pub y: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f64>,
    #[serde(rename = "scaleX", skip_serializing_if = "Option::is_none")]
    pub scale_x: Option<f64>,
    #[serde(rename = "scaleY", skip_serializing_if = "Option::is_none")]
    pub scale_y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
}

impl Transform {
    pub fn rotation(&self) -> f64 {
        self.rotation.unwrap_or(0.0)
    }
    pub fn scale_x(&self) -> f64 {
        self.scale_x.unwrap_or(1.0)
    }
    pub fn scale_y(&self) -> f64 {
        self.scale_y.unwrap_or(1.0)
    }
    pub fn opacity(&self) -> f64 {
        self.opacity.unwrap_or(1.0)
    }
}

pub const CHANNELS: &[&str] = &[
    "translateX",
    "translateY",
    "rotate",
    "scaleX",
    "scaleY",
    "opacity",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub parameter: String,
    pub channel: String,
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<f64>,
    pub uvs: Vec<f64>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyform {
    pub value: f64,
    pub offsets: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    pub parameter: String,
    pub keyforms: Vec<Keyform>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grid2dKeyform {
    pub offsets: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warp2d {
    pub parameter: String,
    #[serde(rename = "parameterY")]
    pub parameter_y: String,
    #[serde(rename = "valuesX")]
    pub values_x: Vec<f64>,
    #[serde(rename = "valuesY")]
    pub values_y: Vec<f64>,
    #[serde(rename = "keyforms2d")]
    pub keyforms_2d: Vec<Grid2dKeyform>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub masks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcclusionStop {
    pub value: f64,
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Occlusion {
    pub by: Vec<String>,
    pub parameter: String,
    pub stops: Vec<OcclusionStop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub color: [f64; 4],
    pub width: f64,
    pub height: f64,
    pub transform: Transform,
    pub order: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bindings: Option<Vec<Binding>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<TextureRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deformer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh: Option<Mesh>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warps: Option<Vec<Warp>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warp2d: Option<Warp2d>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warps2d: Option<Vec<Warp2d>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<Clip>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<Occlusion>,
}

impl Part {
    pub fn all_warps2d(&self) -> Vec<&Warp2d> {
        let mut out = Vec::new();
        if let Some(w) = &self.warp2d {
            out.push(w);
        }
        if let Some(ws) = &self.warps2d {
            out.extend(ws.iter());
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pivot {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarpGrid {
    pub cols: usize,
    pub rows: usize,
    pub points: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum Deformer {
    #[serde(rename = "matrix")]
    Matrix {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        pivot: Pivot,
        #[serde(skip_serializing_if = "Option::is_none")]
        transform: Option<Transform>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bindings: Option<Vec<Binding>>,
    },
    #[serde(rename = "warp")]
    Warp {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        grid: WarpGrid,
        #[serde(skip_serializing_if = "Option::is_none")]
        warps: Option<Vec<Warp>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        warp2d: Option<Warp2d>,
    },
}

impl Deformer {
    pub fn id(&self) -> &str {
        match self {
            Deformer::Matrix { id, .. } | Deformer::Warp { id, .. } => id,
        }
    }
    pub fn parent(&self) -> Option<&str> {
        match self {
            Deformer::Matrix { parent, .. } | Deformer::Warp { parent, .. } => {
                parent.as_deref()
            }
        }
    }
    pub fn is_warp(&self) -> bool {
        matches!(self, Deformer::Warp { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsInput {
    pub parameter: String,
    pub weight: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsOutput {
    pub parameter: String,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Physics {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<PhysicsInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<PhysicsInput>>,
    pub output: PhysicsOutput,
    pub mass: f64,
    pub stiffness: f64,
    pub damping: f64,
}

impl Physics {
    pub fn inputs(&self) -> Vec<&PhysicsInput> {
        if let Some(list) = &self.inputs {
            list.iter().collect()
        } else if let Some(one) = &self.input {
            vec![one]
        } else {
            vec![]
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainSegment {
    pub output: PhysicsOutput,
    #[serde(rename = "restAngle", skip_serializing_if = "Option::is_none")]
    pub rest_angle: Option<f64>,
    pub mass: f64,
    pub stiffness: f64,
    pub damping: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gravity {
    pub angle: f64,
    pub strength: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsChain {
    pub id: String,
    #[serde(rename = "anchorDeformer")]
    pub anchor_deformer: String,
    pub gravity: Gravity,
    pub segments: Vec<ChainSegment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpressionParameter {
    pub parameter: String,
    pub value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blend: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    pub id: String,
    pub description: String,
    #[serde(rename = "fadeIn", skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    #[serde(rename = "fadeOut", skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    pub parameters: Vec<ExpressionParameter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionCurve {
    pub parameter: String,
    pub keys: Vec<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionClip {
    pub description: String,
    pub duration: f64,
    #[serde(rename = "fadeIn", skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    #[serde(rename = "fadeOut", skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#loop: Option<bool>,
    pub curves: Vec<MotionCurve>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub format: String,
    pub version: u64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<Generator>,
    pub canvas: Canvas,
    pub parameters: Vec<Parameter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub textures: Option<Vec<Texture>>,
    pub parts: Vec<Part>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deformers: Option<Vec<Deformer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physics: Option<Vec<Physics>>,
    #[serde(rename = "physicsChains", skip_serializing_if = "Option::is_none")]
    pub physics_chains: Option<Vec<PhysicsChain>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expressions: Option<Vec<Expression>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motions: Option<std::collections::BTreeMap<String, Vec<MotionClip>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loops: Option<std::collections::BTreeMap<String, Vec<MotionClip>>>,
}

impl Model {
    pub fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.id == id)
    }
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }
    pub fn deformer(&self, id: &str) -> Option<&Deformer> {
        self.deformers.as_ref()?.iter().find(|d| d.id() == id)
    }
}

/// Serialise a validated model deterministically: struct field
/// order, sorted motion/loop group keys (BTreeMap), no timestamps.
pub fn write_model(model: &Model) -> String {
    serde_json::to_string(model).expect("a typed model always serialises")
}

// ---------- validation helpers over the raw document ----------

fn fail(path: &str, msg: impl std::fmt::Display) -> String {
    if path.is_empty() {
        msg.to_string()
    } else {
        format!("{path}: {msg}")
    }
}

fn as_obj<'a>(v: &'a Value, path: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| fail(path, "expected an object"))
}

fn req<'a>(o: &'a Map<String, Value>, key: &str, path: &str) -> Result<&'a Value, String> {
    o.get(key).ok_or_else(|| fail(&format!("{path}.{key}"), "missing required field"))
}

fn num(v: &Value, path: &str) -> Result<f64, String> {
    let n = v.as_f64().ok_or_else(|| fail(path, "expected a finite number"))?;
    if !n.is_finite() {
        return Err(fail(path, "number is not finite"));
    }
    Ok(n)
}

fn req_num(o: &Map<String, Value>, key: &str, path: &str) -> Result<f64, String> {
    num(req(o, key, path)?, &format!("{path}.{key}"))
}

fn opt_num(o: &Map<String, Value>, key: &str, path: &str) -> Result<Option<f64>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(num(v, &format!("{path}.{key}"))?)),
    }
}

fn req_str<'a>(o: &'a Map<String, Value>, key: &str, path: &str) -> Result<&'a str, String> {
    req(o, key, path)?.as_str().ok_or_else(|| fail(&format!("{path}.{key}"), "expected a string"))
}

fn opt_str<'a>(o: &'a Map<String, Value>, key: &str, path: &str) -> Result<Option<&'a str>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(v.as_str().ok_or_else(|| fail(&format!("{path}.{key}"), "expected a string"))?)),
    }
}

fn req_arr<'a>(o: &'a Map<String, Value>, key: &str, path: &str) -> Result<&'a Vec<Value>, String> {
    req(o, key, path)?.as_array().ok_or_else(|| fail(&format!("{path}.{key}"), "expected an array"))
}

fn opt_arr<'a>(o: &'a Map<String, Value>, key: &str, path: &str) -> Result<Option<&'a Vec<Value>>, String> {
    match o.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(v.as_array().ok_or_else(|| fail(&format!("{path}.{key}"), "expected an array"))?)),
    }
}

fn num_arr(v: &Value, path: &str) -> Result<Vec<f64>, String> {
    let arr = v.as_array().ok_or_else(|| fail(path, "expected an array of numbers"))?;
    arr.iter().enumerate().map(|(i, x)| num(x, &format!("{path}[{i}]"))).collect()
}

fn req_num_arr(o: &Map<String, Value>, key: &str, path: &str) -> Result<Vec<f64>, String> {
    num_arr(req(o, key, path)?, &format!("{path}.{key}"))
}

fn check_label(s: &str, path: &str) -> Result<(), String> {
    if s.trim().is_empty() {
        return Err(fail(path, "label is blank"));
    }
    if s.chars().count() > GENERATOR_LABEL_MAX {
        return Err(fail(path, format!("label exceeds {GENERATOR_LABEL_MAX} characters")));
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(fail(path, "label contains a control character"));
    }
    Ok(())
}

struct Ctx {
    params: Vec<(String, f64, f64)>,
    part_ids: Vec<String>,
    part_has_mesh: Vec<bool>,
    part_clipped: Vec<bool>,
    part_occluded: Vec<bool>,
    deformer_ids: Vec<String>,
    deformer_is_warp: Vec<bool>,
    physics_outputs: Vec<String>,
}

impl Ctx {
    fn param_range(&self, id: &str) -> Option<(f64, f64)> {
        self.params.iter().find(|(p, _, _)| p == id).map(|(_, a, b)| (*a, *b))
    }
    fn need_param(&self, id: &str, path: &str) -> Result<(f64, f64), String> {
        self.param_range(id).ok_or_else(|| fail(path, format!("undeclared parameter \"{id}\"")))
    }
}

fn validate_binding(v: &Value, path: &str, ctx: &Ctx, matrix_only: bool) -> Result<(), String> {
    let o = as_obj(v, path)?;
    let param = req_str(o, "parameter", path)?;
    ctx.need_param(param, &format!("{path}.parameter"))?;
    let channel = req_str(o, "channel", path)?;
    if !CHANNELS.contains(&channel) {
        return Err(fail(&format!("{path}.channel"), format!("unknown channel \"{channel}\"")));
    }
    if matrix_only && channel == "opacity" {
        return Err(fail(&format!("{path}.channel"), "opacity is not a matrix channel (deformer bindings carry no opacity)"));
    }
    req_num(o, "from", path)?;
    req_num(o, "to", path)?;
    Ok(())
}

fn validate_warp(v: &Value, path: &str, ctx: &Ctx, target_len: usize) -> Result<(), String> {
    let o = as_obj(v, path)?;
    let param = req_str(o, "parameter", path)?;
    let (min, max) = ctx.need_param(param, &format!("{path}.parameter"))?;
    let keyforms = req_arr(o, "keyforms", path)?;
    if keyforms.is_empty() {
        return Err(fail(&format!("{path}.keyforms"), "keyforms is empty"));
    }
    let mut prev: Option<f64> = None;
    for (i, kf) in keyforms.iter().enumerate() {
        let kp = format!("{path}.keyforms[{i}]");
        let ko = as_obj(kf, &kp)?;
        let value = req_num(ko, "value", &kp)?;
        if value < min || value > max {
            return Err(fail(&format!("{kp}.value"), format!("keyform value {value} is outside the range [{min}, {max}] of parameter \"{param}\"")));
        }
        if let Some(p) = prev
            && value <= p {
                return Err(fail(&format!("{kp}.value"), "keyform values must be strictly ascending"));
            }
        prev = Some(value);
        let offsets = req_num_arr(ko, "offsets", &kp)?;
        if offsets.len() != target_len {
            return Err(fail(&format!("{kp}.offsets"), format!("offsets length {} does not match the target length {target_len}", offsets.len())));
        }
    }
    Ok(())
}

fn validate_warp2d(v: &Value, path: &str, ctx: &Ctx, target_len: usize) -> Result<(), String> {
    let o = as_obj(v, path)?;
    let param = req_str(o, "parameter", path)?;
    let (min_x, max_x) = ctx.need_param(param, &format!("{path}.parameter"))?;
    let param_y = req_str(o, "parameterY", path)?;
    let (min_y, max_y) = ctx.need_param(param_y, &format!("{path}.parameterY"))?;
    if param == param_y {
        return Err(fail(&format!("{path}.parameterY"), "parameterY must differ from parameter"));
    }
    let values_x = req_num_arr(o, "valuesX", path)?;
    let values_y = req_num_arr(o, "valuesY", path)?;
    for (label, vals, min, max) in [("valuesX", &values_x, min_x, max_x), ("valuesY", &values_y, min_y, max_y)] {
        if vals.len() < 2 {
            return Err(fail(&format!("{path}.{label}"), "needs at least 2 values"));
        }
        for (i, val) in vals.iter().enumerate() {
            if *val < min || *val > max {
                return Err(fail(&format!("{path}.{label}[{i}]"), format!("value {val} is outside the parameter range [{min}, {max}]")));
            }
            if i > 0 && *val <= vals[i - 1] {
                return Err(fail(&format!("{path}.{label}[{i}]"), "values must be strictly ascending"));
            }
        }
    }
    let keyforms = req_arr(o, "keyforms2d", path)?;
    let expect = values_x.len() * values_y.len();
    if keyforms.len() != expect {
        return Err(fail(&format!("{path}.keyforms2d"), format!("keyforms2d length {} != valuesX.len * valuesY.len ({expect})", keyforms.len())));
    }
    for (i, kf) in keyforms.iter().enumerate() {
        let kp = format!("{path}.keyforms2d[{i}]");
        let ko = as_obj(kf, &kp)?;
        let offsets = req_num_arr(ko, "offsets", &kp)?;
        if offsets.len() != target_len {
            return Err(fail(&format!("{kp}.offsets"), format!("offsets length {} does not match the target length {target_len}", offsets.len())));
        }
    }
    Ok(())
}

fn validate_transform(v: &Value, path: &str, allow_opacity: bool) -> Result<(), String> {
    let o = as_obj(v, path)?;
    req_num(o, "x", path)?;
    req_num(o, "y", path)?;
    opt_num(o, "rotation", path)?;
    opt_num(o, "scaleX", path)?;
    opt_num(o, "scaleY", path)?;
    if let Some(op) = opt_num(o, "opacity", path)? {
        if !allow_opacity {
            return Err(fail(&format!("{path}.opacity"), "deformer transforms carry no opacity"));
        }
        if !(0.0..=1.0).contains(&op) {
            return Err(fail(&format!("{path}.opacity"), "opacity outside 0..1"));
        }
    }
    Ok(())
}

fn validate_clips(clips: &std::collections::BTreeMap<String, Vec<MotionClip>>, path: &str, ctx: &Ctx, is_loop: bool) -> Result<(), String> {
    for (group, list) in clips {
        let gp = format!("{path}.{group}");
        if group.is_empty() {
            return Err(fail(path, "motion/loop group name is empty"));
        }
        if !is_loop && group == DEFAULT_LOOP {
            return Err(fail(&gp, format!("motions may not name the default loop \"{DEFAULT_LOOP}\" (it belongs in loops)")));
        }
        if list.is_empty() {
            return Err(fail(&gp, "clip group is empty"));
        }
        let mut group_params: Option<Vec<String>> = None;
        for (i, clip) in list.iter().enumerate() {
            let cp = format!("{gp}[{i}]");
            if clip.description.trim().is_empty() {
                return Err(fail(&format!("{cp}.description"), "description is blank"));
            }
            if clip.duration <= 0.0 {
                return Err(fail(&format!("{cp}.duration"), "duration must be > 0"));
            }
            for (label, fade) in [("fadeIn", clip.fade_in), ("fadeOut", clip.fade_out)] {
                if let Some(f) = fade {
                    if f < 0.0 {
                        return Err(fail(&format!("{cp}.{label}"), "fade must be >= 0"));
                    }
                    if !is_loop && f > clip.duration {
                        return Err(fail(&format!("{cp}.{label}"), "a one-shot clip's fade may not exceed its duration"));
                    }
                }
            }
            if clip.curves.is_empty() {
                return Err(fail(&format!("{cp}.curves"), "curves is empty"));
            }
            let mut seen: Vec<String> = Vec::new();
            for (j, curve) in clip.curves.iter().enumerate() {
                let vp = format!("{cp}.curves[{j}]");
                ctx.need_param(&curve.parameter, &format!("{vp}.parameter"))?;
                if seen.contains(&curve.parameter) {
                    return Err(fail(&format!("{vp}.parameter"), format!("parameter \"{}\" is animated twice in one clip", curve.parameter)));
                }
                seen.push(curve.parameter.clone());
                if is_loop && LOOP_FORBIDDEN.contains(&curve.parameter.as_str()) {
                    return Err(fail(&format!("{vp}.parameter"), format!("a loop may not animate \"{}\" (procedural)", curve.parameter)));
                }
                if let Some(interp) = &curve.interpolation
                    && interp != "smooth" && interp != "linear" {
                        return Err(fail(&format!("{vp}.interpolation"), format!("unknown interpolation \"{interp}\"")));
                    }
                if curve.keys.is_empty() {
                    return Err(fail(&format!("{vp}.keys"), "keys is empty"));
                }
                let mut prev: Option<f64> = None;
                for (k, key) in curve.keys.iter().enumerate() {
                    let (t, val) = (key[0], key[1]);
                    if !t.is_finite() || !val.is_finite() {
                        return Err(fail(&format!("{vp}.keys[{k}]"), "key is not finite"));
                    }
                    if t < 0.0 || t > clip.duration {
                        return Err(fail(&format!("{vp}.keys[{k}]"), format!("key time {t} is outside [0, {}]", clip.duration)));
                    }
                    if let Some(p) = prev
                        && t <= p {
                            return Err(fail(&format!("{vp}.keys[{k}]"), "key times must be strictly increasing"));
                        }
                    prev = Some(t);
                }
            }
            seen.sort();
            if is_loop {
                match &group_params {
                    None => group_params = Some(seen),
                    Some(prev) => {
                        if *prev != seen {
                            return Err(fail(&cp, "every clip of one loop must animate the same parameter set"));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Parse and validate a raw document. Fail-fast: the first
/// violation found is the one path-qualified error returned.
pub fn parse_model(doc: &Value) -> Result<Model, String> {
    let root = as_obj(doc, "")?;
    let format = req_str(root, "format", "")?;
    if format != FORMAT_MARKER {
        return Err(fail("format", format!("wrong format marker \"{format}\" (expected \"{FORMAT_MARKER}\")")));
    }
    let version = req(root, "version", "")?.as_u64().ok_or_else(|| fail("version", "expected an unsigned integer"))?;
    if version != FORMAT_VERSION {
        return Err(fail("version", format!("unsupported version {version} (expected {FORMAT_VERSION})")));
    }
    let name = req_str(root, "name", "")?;
    if name.trim().is_empty() {
        return Err(fail("name", "name is blank"));
    }
    if let Some(g) = root.get("generator")
        && !g.is_null() {
            let go = as_obj(g, "generator")?;
            check_label(req_str(go, "tool", "generator")?, "generator.tool")?;
            if let Some(r) = opt_str(go, "rigger", "generator")? {
                check_label(r, "generator.rigger")?;
            }
            if let Some(p) = opt_str(go, "plugin", "generator")? {
                check_label(p, "generator.plugin")?;
            }
        }
    let canvas_o = as_obj(req(root, "canvas", "")?, "canvas")?;
    let cw = req_num(canvas_o, "width", "canvas")?;
    let ch = req_num(canvas_o, "height", "canvas")?;
    if cw <= 0.0 || ch <= 0.0 {
        return Err(fail("canvas", "canvas width and height must be > 0"));
    }

    let mut ctx = Ctx {
        params: Vec::new(),
        part_ids: Vec::new(),
        part_has_mesh: Vec::new(),
        part_clipped: Vec::new(),
        part_occluded: Vec::new(),
        deformer_ids: Vec::new(),
        deformer_is_warp: Vec::new(),
        physics_outputs: Vec::new(),
    };
    let params = req_arr(root, "parameters", "")?;
    for (i, p) in params.iter().enumerate() {
        let pp = format!("parameters[{i}]");
        let po = as_obj(p, &pp)?;
        let id = req_str(po, "id", &pp)?;
        if id.is_empty() {
            return Err(fail(&format!("{pp}.id"), "parameter id is empty"));
        }
        if ctx.param_range(id).is_some() {
            return Err(fail(&format!("{pp}.id"), format!("duplicate parameter id \"{id}\"")));
        }
        let min = req_num(po, "min", &pp)?;
        let max = req_num(po, "max", &pp)?;
        if min >= max {
            return Err(fail(&format!("{pp}.min"), "min must be < max"));
        }
        req_num(po, "default", &pp)?;
        ctx.params.push((id.to_string(), min, max));
    }

    if let Some(textures) = opt_arr(root, "textures", "")? {
        for (i, t) in textures.iter().enumerate() {
            let tp = format!("textures[{i}]");
            let to = as_obj(t, &tp)?;
            let source = req_str(to, "source", &tp)?;
            if !source.starts_with("data:image/") {
                return Err(fail(&format!("{tp}.source"), "texture source must be a data:image/ URI"));
            }
        }
    }
    let texture_count = opt_arr(root, "textures", "")?.map_or(0, |t| t.len());

    // Physics outputs are needed by the occlusion rule, so scan
    // the raw physics blocks before parts.
    if let Some(physics) = opt_arr(root, "physics", "")? {
        for (i, r) in physics.iter().enumerate() {
            let rp = format!("physics[{i}]");
            let ro = as_obj(r, &rp)?;
            if let Some(out) = ro.get("output") {
                let oo = as_obj(out, &format!("{rp}.output"))?;
                if let Some(p) = opt_str(oo, "parameter", &format!("{rp}.output"))? {
                    ctx.physics_outputs.push(p.to_string());
                }
            }
        }
    }
    if let Some(chains) = opt_arr(root, "physicsChains", "")? {
        for (i, c) in chains.iter().enumerate() {
            let cp = format!("physicsChains[{i}]");
            let co = as_obj(c, &cp)?;
            if let Some(segments) = opt_arr(co, "segments", &cp)? {
                for seg in segments {
                    if let Some(out) = seg.get("output")
                        && let Ok(oo) = as_obj(out, "")
                            && let Ok(Some(p)) = opt_str(oo, "parameter", "") {
                                ctx.physics_outputs.push(p.to_string());
                            }
                }
            }
        }
    }

    // Deformer headers first (parts and chains reference them).
    let deformers_raw = opt_arr(root, "deformers", "")?;
    if let Some(deformers) = &deformers_raw {
        for (i, d) in deformers.iter().enumerate() {
            let dp = format!("deformers[{i}]");
            let do_ = as_obj(d, &dp)?;
            let id = req_str(do_, "id", &dp)?;
            if ctx.deformer_ids.iter().any(|x| x == id) {
                return Err(fail(&format!("{dp}.id"), format!("duplicate deformer id \"{id}\"")));
            }
            let kind = opt_str(do_, "kind", &dp)?.unwrap_or("matrix");
            ctx.deformer_ids.push(id.to_string());
            ctx.deformer_is_warp.push(kind == "warp");
        }
    }

    // Parts.
    let parts = req_arr(root, "parts", "")?;
    if parts.is_empty() {
        return Err(fail("parts", "parts is empty"));
    }
    for (i, p) in parts.iter().enumerate() {
        let pp = format!("parts[{i}]");
        let po = as_obj(p, &pp)?;
        let id = req_str(po, "id", &pp)?;
        if ctx.part_ids.iter().any(|x| x == id) {
            return Err(fail(&format!("{pp}.id"), format!("duplicate part id \"{id}\"")));
        }
        ctx.part_ids.push(id.to_string());
        ctx.part_clipped.push(po.get("clip").is_some_and(|c| !c.is_null()));
        ctx.part_occluded.push(po.get("occlusion").is_some_and(|c| !c.is_null()));
        let color = req_num_arr(po, "color", &pp)?;
        if color.len() != 4 {
            return Err(fail(&format!("{pp}.color"), "color needs exactly 4 channels"));
        }
        for (j, c) in color.iter().enumerate() {
            if !(0.0..=1.0).contains(c) {
                return Err(fail(&format!("{pp}.color[{j}]"), "color channel outside 0..1"));
            }
        }
        if req_num(po, "width", &pp)? <= 0.0 {
            return Err(fail(&format!("{pp}.width"), "width must be > 0"));
        }
        if req_num(po, "height", &pp)? <= 0.0 {
            return Err(fail(&format!("{pp}.height"), "height must be > 0"));
        }
        validate_transform(req(po, "transform", &pp)?, &format!("{pp}.transform"), true)?;
        req_num(po, "order", &pp)?;
        if let Some(bindings) = opt_arr(po, "bindings", &pp)? {
            for (j, b) in bindings.iter().enumerate() {
                validate_binding(b, &format!("{pp}.bindings[{j}]"), &ctx, false)?;
            }
        }
        if let Some(t) = po.get("texture")
            && !t.is_null() {
                let tp = format!("{pp}.texture");
                let to = as_obj(t, &tp)?;
                let index = req(to, "index", &tp)?.as_u64().ok_or_else(|| fail(&format!("{tp}.index"), "expected an unsigned integer"))? as usize;
                if index >= texture_count {
                    return Err(fail(&format!("{tp}.index"), format!("texture index {index} out of range ({texture_count} textures)")));
                }
                let uv_o = as_obj(req(to, "uv", &tp)?, &format!("{tp}.uv"))?;
                let (ux, uy, uw, uh) = (
                    req_num(uv_o, "x", &format!("{tp}.uv"))?,
                    req_num(uv_o, "y", &format!("{tp}.uv"))?,
                    req_num(uv_o, "width", &format!("{tp}.uv"))?,
                    req_num(uv_o, "height", &format!("{tp}.uv"))?,
                );
                if !(0.0..=1.0).contains(&ux) || !(0.0..=1.0).contains(&uy) || uw <= 0.0 || uh <= 0.0 || ux + uw > 1.0 + 1e-9 || uy + uh > 1.0 + 1e-9 {
                    return Err(fail(&format!("{tp}.uv"), "uv rect must lie inside 0..1 with positive size"));
                }
            }
        let mut vertex_len: Option<usize> = None;
        if let Some(m) = po.get("mesh")
            && !m.is_null() {
                let mp = format!("{pp}.mesh");
                let mo = as_obj(m, &mp)?;
                let vertices = req_num_arr(mo, "vertices", &mp)?;
                if vertices.len() < 6 || vertices.len() % 2 != 0 {
                    return Err(fail(&format!("{mp}.vertices"), "vertices must be a non-empty flat [x,y,...] array"));
                }
                let uvs = req_num_arr(mo, "uvs", &mp)?;
                if uvs.len() != vertices.len() {
                    return Err(fail(&format!("{mp}.uvs"), "uvs length must equal vertices length"));
                }
                for (j, u) in uvs.iter().enumerate() {
                    if !(0.0..=1.0).contains(u) {
                        return Err(fail(&format!("{mp}.uvs[{j}]"), "mesh uv outside 0..1"));
                    }
                }
                let indices = req_arr(mo, "indices", &mp)?;
                if indices.is_empty() || indices.len() % 3 != 0 {
                    return Err(fail(&format!("{mp}.indices"), "indices length must be a positive multiple of 3"));
                }
                let vcount = vertices.len() / 2;
                for (j, ix) in indices.iter().enumerate() {
                    let v = ix.as_u64().ok_or_else(|| fail(&format!("{mp}.indices[{j}]"), "expected an unsigned integer"))?;
                    if v as usize >= vcount {
                        return Err(fail(&format!("{mp}.indices[{j}]"), format!("mesh index {v} out of range ({vcount} vertices)")));
                    }
                }
                vertex_len = Some(vertices.len());
            }
        ctx.part_has_mesh.push(vertex_len.is_some());
        let has_warps = po.get("warps").is_some_and(|w| !w.is_null())
            || po.get("warp2d").is_some_and(|w| !w.is_null())
            || po.get("warps2d").is_some_and(|w| !w.is_null());
        if has_warps && vertex_len.is_none() {
            return Err(fail(&pp, "warps require a mesh"));
        }
        if let (Some(vlen), Some(warps)) = (vertex_len, opt_arr(po, "warps", &pp)?) {
            for (j, w) in warps.iter().enumerate() {
                validate_warp(w, &format!("{pp}.warps[{j}]"), &ctx, vlen)?;
            }
        }
        if let Some(vlen) = vertex_len {
            if let Some(w) = po.get("warp2d")
                && !w.is_null() {
                    validate_warp2d(w, &format!("{pp}.warp2d"), &ctx, vlen)?;
                }
            if let Some(ws) = opt_arr(po, "warps2d", &pp)? {
                for (j, w) in ws.iter().enumerate() {
                    validate_warp2d(w, &format!("{pp}.warps2d[{j}]"), &ctx, vlen)?;
                }
            }
        }
        if let Some(d) = opt_str(po, "deformer", &pp)?
            && !ctx.deformer_ids.iter().any(|x| x == d) {
                return Err(fail(&format!("{pp}.deformer"), format!("undeclared deformer \"{d}\"")));
            }
    }
    // Part cross-rules: warp children need a mesh; clip; occlusion.
    for (i, p) in parts.iter().enumerate() {
        let pp = format!("parts[{i}]");
        let po = as_obj(p, &pp)?;
        if let Some(d) = opt_str(po, "deformer", &pp)? {
            let di = ctx.deformer_ids.iter().position(|x| x == d).unwrap_or(usize::MAX);
            if di < ctx.deformer_is_warp.len() && ctx.deformer_is_warp[di] && !ctx.part_has_mesh[i] {
                return Err(fail(&format!("{pp}.deformer"), format!("part under warp deformer \"{d}\" must carry a mesh")));
            }
        }
        if ctx.part_clipped[i] && ctx.part_occluded[i] {
            return Err(fail(&pp, "a part is not both clipped and occluded"));
        }
        if let Some(c) = po.get("clip")
            && !c.is_null() {
                let cp = format!("{pp}.clip");
                let co = as_obj(c, &cp)?;
                let masks = req_arr(co, "masks", &cp)?;
                if masks.is_empty() {
                    return Err(fail(&format!("{cp}.masks"), "clip masks is empty"));
                }
                for (j, m) in masks.iter().enumerate() {
                    let mid = m.as_str().ok_or_else(|| fail(&format!("{cp}.masks[{j}]"), "expected a string"))?;
                    let mi = ctx.part_ids.iter().position(|x| x == mid).ok_or_else(|| fail(&format!("{cp}.masks[{j}]"), format!("clip mask \"{mid}\" is not a declared part")))?;
                    if !ctx.part_has_mesh[mi] {
                        return Err(fail(&format!("{cp}.masks[{j}]"), format!("clip mask \"{mid}\" carries no mesh (a mask must be a mesh part)")));
                    }
                    if ctx.part_clipped[mi] {
                        return Err(fail(&format!("{cp}.masks[{j}]"), format!("clip mask \"{mid}\" is itself clipped (masks are flat, no nesting)")));
                    }
                    if ctx.part_occluded[mi] {
                        return Err(fail(&format!("{cp}.masks[{j}]"), format!("clip mask \"{mid}\" is occluded (a clip mask is never occluded)")));
                    }
                }
            }
        if let Some(oc) = po.get("occlusion")
            && !oc.is_null() {
                let op = format!("{pp}.occlusion");
                let oo = as_obj(oc, &op)?;
                let param = req_str(oo, "parameter", &op)?;
                let (min, max) = ctx.need_param(param, &format!("{op}.parameter"))?;
                if ctx.physics_outputs.iter().any(|x| x == param) {
                    return Err(fail(&format!("{op}.parameter"), format!("occlusion parameter \"{param}\" is a physics output")));
                }
                let by = req_arr(oo, "by", &op)?;
                if by.is_empty() {
                    return Err(fail(&format!("{op}.by"), "occlusion by is empty"));
                }
                for (j, b) in by.iter().enumerate() {
                    let bid = b.as_str().ok_or_else(|| fail(&format!("{op}.by[{j}]"), "expected a string"))?;
                    let bi = ctx.part_ids.iter().position(|x| x == bid).ok_or_else(|| fail(&format!("{op}.by[{j}]"), format!("occluder \"{bid}\" is not a declared part")))?;
                    if !ctx.part_has_mesh[bi] {
                        return Err(fail(&format!("{op}.by[{j}]"), format!("occluder \"{bid}\" carries no mesh")));
                    }
                    if ctx.part_clipped[bi] || ctx.part_occluded[bi] {
                        return Err(fail(&format!("{op}.by[{j}]"), format!("occluder \"{bid}\" must be neither clipped nor occluded")));
                    }
                }
                let stops = req_arr(oo, "stops", &op)?;
                if stops.is_empty() {
                    return Err(fail(&format!("{op}.stops"), "occlusion stops is empty"));
                }
                let mut prev: Option<f64> = None;
                for (j, s) in stops.iter().enumerate() {
                    let sp = format!("{op}.stops[{j}]");
                    let so = as_obj(s, &sp)?;
                    let value = req_num(so, "value", &sp)?;
                    let amount = req_num(so, "amount", &sp)?;
                    if value < min || value > max {
                        return Err(fail(&format!("{sp}.value"), format!("stop value {value} is outside the range [{min}, {max}] of parameter \"{param}\"")));
                    }
                    if !(0.0..=1.0).contains(&amount) {
                        return Err(fail(&format!("{sp}.amount"), "occlusion amount outside 0..1"));
                    }
                    if let Some(prev) = prev
                        && value <= prev {
                            return Err(fail(&format!("{sp}.value"), "occlusion stops must be strictly ascending"));
                        }
                    prev = Some(value);
                }
            }
    }

    // Deformers in full.
    if let Some(deformers) = &deformers_raw {
        let mut grids: Vec<Option<(Vec<f64>, usize, usize)>> = Vec::new();
        for (i, d) in deformers.iter().enumerate() {
            let dp = format!("deformers[{i}]");
            let do_ = as_obj(d, &dp)?;
            let kind = opt_str(do_, "kind", &dp)?.unwrap_or("matrix");
            if kind != "matrix" && kind != "warp" {
                return Err(fail(&format!("{dp}.kind"), format!("unknown deformer kind \"{kind}\"")));
            }
            if let Some(parent) = opt_str(do_, "parent", &dp)? {
                let pi = ctx.deformer_ids.iter().position(|x| x == parent).ok_or_else(|| fail(&format!("{dp}.parent"), format!("undeclared parent deformer \"{parent}\"")))?;
                if kind == "warp" && ctx.deformer_is_warp[pi] {
                    return Err(fail(&format!("{dp}.parent"), format!("warp deformer under warp deformer \"{parent}\" (a warp's parent is a matrix deformer or absent)")));
                }
            }
            if kind == "matrix" {
                let pivot_o = as_obj(req(do_, "pivot", &dp)?, &format!("{dp}.pivot"))?;
                req_num(pivot_o, "x", &format!("{dp}.pivot"))?;
                req_num(pivot_o, "y", &format!("{dp}.pivot"))?;
                if let Some(t) = do_.get("transform")
                    && !t.is_null() {
                        validate_transform(t, &format!("{dp}.transform"), false)?;
                    }
                if let Some(bindings) = opt_arr(do_, "bindings", &dp)? {
                    for (j, b) in bindings.iter().enumerate() {
                        validate_binding(b, &format!("{dp}.bindings[{j}]"), &ctx, true)?;
                    }
                }
                grids.push(None);
            } else {
                let grid_o = as_obj(req(do_, "grid", &dp)?, &format!("{dp}.grid"))?;
                let cols = req(grid_o, "cols", &format!("{dp}.grid"))?.as_u64().ok_or_else(|| fail(&format!("{dp}.grid.cols"), "expected an unsigned integer"))? as usize;
                let rows = req(grid_o, "rows", &format!("{dp}.grid"))?.as_u64().ok_or_else(|| fail(&format!("{dp}.grid.rows"), "expected an unsigned integer"))? as usize;
                if cols == 0 || rows == 0 {
                    return Err(fail(&format!("{dp}.grid"), "grid cols and rows must be >= 1"));
                }
                let points = req_num_arr(grid_o, "points", &format!("{dp}.grid"))?;
                let expect = (cols + 1) * (rows + 1) * 2;
                if points.len() != expect {
                    return Err(fail(&format!("{dp}.grid.points"), format!("grid points length {} != (cols+1)*(rows+1)*2 ({expect})", points.len())));
                }
                let w = cols + 1;
                for r in 0..=rows {
                    for c in 0..=cols {
                        let (x, y) = (points[(r * w + c) * 2], points[(r * w + c) * 2 + 1]);
                        if c > 0 && x <= points[(r * w + c - 1) * 2] {
                            return Err(fail(&format!("{dp}.grid.points"), format!("rest grid is not a regular lattice: x must strictly increase along a row (row {r}, col {c}); a bottom-row-first grid is refused")));
                        }
                        if r > 0 && y >= points[((r - 1) * w + c) * 2 + 1] {
                            return Err(fail(&format!("{dp}.grid.points"), format!("rest grid is not a regular lattice: y must strictly decrease down a column (row {r}, col {c}); row 0 is the top")));
                        }
                    }
                }
                let has_warps = do_.get("warps").is_some_and(|w| !w.is_null());
                let has_warp2d = do_.get("warp2d").is_some_and(|w| !w.is_null());
                if has_warps && has_warp2d {
                    return Err(fail(&dp, "a warp deformer carries warps XOR warp2d, never both"));
                }
                if let Some(warps) = opt_arr(do_, "warps", &dp)? {
                    let mut seen: Vec<String> = Vec::new();
                    for (j, w) in warps.iter().enumerate() {
                        validate_warp(w, &format!("{dp}.warps[{j}]"), &ctx, points.len())?;
                        let wo = as_obj(w, &format!("{dp}.warps[{j}]"))?;
                        let param = req_str(wo, "parameter", &format!("{dp}.warps[{j}]"))?;
                        if seen.iter().any(|s| s == param) {
                            return Err(fail(&format!("{dp}.warps[{j}].parameter"), format!("repeated parameter \"{param}\" in one deformer's warps")));
                        }
                        seen.push(param.to_string());
                    }
                }
                if let Some(w) = do_.get("warp2d")
                    && !w.is_null() {
                        validate_warp2d(w, &format!("{dp}.warp2d"), &ctx, points.len())?;
                    }
                grids.push(Some((points, cols, rows)));
            }
        }
        // Cycles + matrix-under-warp pivot rule.
        for (i, d) in deformers.iter().enumerate() {
            let dp = format!("deformers[{i}]");
            let do_ = as_obj(d, &dp)?;
            let mut chain: Vec<usize> = vec![i];
            let mut cur = i;
            loop {
                let co = as_obj(&deformers[cur], "")?;
                match opt_str(co, "parent", "")? {
                    None => break,
                    Some(parent) => {
                        let pi = ctx.deformer_ids.iter().position(|x| x == parent).unwrap_or(usize::MAX);
                        if chain.contains(&pi) {
                            return Err(fail(&format!("{dp}.parent"), "deformer hierarchy contains a cycle"));
                        }
                        chain.push(pi);
                        cur = pi;
                    }
                }
            }
            let kind = opt_str(do_, "kind", &dp)?.unwrap_or("matrix");
            if kind == "matrix"
                && let Some(parent) = opt_str(do_, "parent", &dp)? {
                    let pi = ctx.deformer_ids.iter().position(|x| x == parent).unwrap_or(usize::MAX);
                    if pi < grids.len()
                        && let Some((points, cols, rows)) = &grids[pi] {
                            let pivot_o = as_obj(req(do_, "pivot", &dp)?, &format!("{dp}.pivot"))?;
                            let (px, py) = (req_num(pivot_o, "x", &format!("{dp}.pivot"))?, req_num(pivot_o, "y", &format!("{dp}.pivot"))?);
                            let w = cols + 1;
                            let (min_x, max_x) = (points[0], points[cols * 2]);
                            let (max_y, min_y) = (points[1], points[(rows * w) * 2 + 1]);
                            if px < min_x || px > max_x || py < min_y || py > max_y {
                                return Err(fail(&format!("{dp}.pivot"), format!("a matrix deformer under warp \"{parent}\" must have its pivot inside the warp's rest grid")));
                            }
                        }
                }
        }
    }

    // Physics.
    if let Some(physics) = opt_arr(root, "physics", "")? {
        let mut ids: Vec<String> = Vec::new();
        for (i, r) in physics.iter().enumerate() {
            let rp = format!("physics[{i}]");
            let ro = as_obj(r, &rp)?;
            let id = req_str(ro, "id", &rp)?;
            if ids.iter().any(|x| x == id) {
                return Err(fail(&format!("{rp}.id"), format!("duplicate physics id \"{id}\"")));
            }
            ids.push(id.to_string());
            let has_input = ro.get("input").is_some_and(|v| !v.is_null());
            let has_inputs = ro.get("inputs").is_some_and(|v| !v.is_null());
            if has_input == has_inputs {
                return Err(fail(&rp, "a physics rig carries input XOR inputs, exactly one"));
            }
            let out_o = as_obj(req(ro, "output", &rp)?, &format!("{rp}.output"))?;
            let out_param = req_str(out_o, "parameter", &format!("{rp}.output"))?;
            ctx.need_param(out_param, &format!("{rp}.output.parameter"))?;
            req_num(out_o, "scale", &format!("{rp}.output"))?;
            let mut inputs: Vec<&Value> = Vec::new();
            if has_input {
                inputs.push(req(ro, "input", &rp)?);
            } else if let Some(list) = opt_arr(ro, "inputs", &rp)? {
                if list.is_empty() {
                    return Err(fail(&format!("{rp}.inputs"), "inputs is empty"));
                }
                inputs.extend(list.iter());
            }
            for (j, inp) in inputs.iter().enumerate() {
                let ip = if has_input { format!("{rp}.input") } else { format!("{rp}.inputs[{j}]") };
                let io = as_obj(inp, &ip)?;
                let param = req_str(io, "parameter", &ip)?;
                ctx.need_param(param, &format!("{ip}.parameter"))?;
                if param == out_param {
                    return Err(fail(&format!("{ip}.parameter"), format!("physics input parameter \"{param}\" equals its output parameter (a spring may not drive itself)")));
                }
                req_num(io, "weight", &ip)?;
                if let Some(mode) = opt_str(io, "mode", &ip)?
                    && mode != "follow" && mode != "lag" {
                        return Err(fail(&format!("{ip}.mode"), format!("unknown physics input mode \"{mode}\"")));
                    }
            }
            if req_num(ro, "mass", &rp)? <= 0.0 {
                return Err(fail(&format!("{rp}.mass"), "mass must be > 0"));
            }
            if req_num(ro, "stiffness", &rp)? <= 0.0 {
                return Err(fail(&format!("{rp}.stiffness"), "stiffness must be > 0"));
            }
            if req_num(ro, "damping", &rp)? < 0.0 {
                return Err(fail(&format!("{rp}.damping"), "damping must be >= 0"));
            }
        }
    }
    if let Some(chains) = opt_arr(root, "physicsChains", "")? {
        let mut ids: Vec<String> = Vec::new();
        for (i, c) in chains.iter().enumerate() {
            let cp = format!("physicsChains[{i}]");
            let co = as_obj(c, &cp)?;
            let id = req_str(co, "id", &cp)?;
            if ids.iter().any(|x| x == id) {
                return Err(fail(&format!("{cp}.id"), format!("duplicate physics chain id \"{id}\"")));
            }
            ids.push(id.to_string());
            let anchor = req_str(co, "anchorDeformer", &cp)?;
            let ai = ctx.deformer_ids.iter().position(|x| x == anchor).ok_or_else(|| fail(&format!("{cp}.anchorDeformer"), format!("anchor deformer \"{anchor}\" is not declared")))?;
            if ctx.deformer_is_warp[ai] {
                return Err(fail(&format!("{cp}.anchorDeformer"), format!("anchor deformer \"{anchor}\" must be a matrix deformer")));
            }
            let grav_o = as_obj(req(co, "gravity", &cp)?, &format!("{cp}.gravity"))?;
            req_num(grav_o, "angle", &format!("{cp}.gravity"))?;
            if req_num(grav_o, "strength", &format!("{cp}.gravity"))? < 0.0 {
                return Err(fail(&format!("{cp}.gravity.strength"), "gravity strength must be >= 0"));
            }
            let segments = req_arr(co, "segments", &cp)?;
            if segments.is_empty() {
                return Err(fail(&format!("{cp}.segments"), "segments is empty"));
            }
            for (j, s) in segments.iter().enumerate() {
                let sp = format!("{cp}.segments[{j}]");
                let so = as_obj(s, &sp)?;
                let out_o = as_obj(req(so, "output", &sp)?, &format!("{sp}.output"))?;
                let param = req_str(out_o, "parameter", &format!("{sp}.output"))?;
                ctx.need_param(param, &format!("{sp}.output.parameter"))?;
                req_num(out_o, "scale", &format!("{sp}.output"))?;
                opt_num(so, "restAngle", &sp)?;
                if req_num(so, "mass", &sp)? <= 0.0 {
                    return Err(fail(&format!("{sp}.mass"), "segment mass must be > 0"));
                }
                if req_num(so, "stiffness", &sp)? < 0.0 {
                    return Err(fail(&format!("{sp}.stiffness"), "segment stiffness must be >= 0"));
                }
                if req_num(so, "damping", &sp)? < 0.0 {
                    return Err(fail(&format!("{sp}.damping"), "segment damping must be >= 0"));
                }
            }
        }
    }

    // Typed decode: a matrix deformer may omit `kind` (upstream
    // default), so fill it before the tagged-enum decode.
    let mut doc2 = doc.clone();
    if let Some(deformers) = doc2.get_mut("deformers").and_then(|d| d.as_array_mut()) {
        for d in deformers {
            if let Some(o) = d.as_object_mut() {
                o.entry("kind".to_string()).or_insert_with(|| Value::String("matrix".into()));
            }
        }
    }
    let model: Model = serde_json::from_value(doc2).map_err(|e| fail("", format!("model does not decode after validation: {e}")))?;
    if let Some(exprs) = &model.expressions {
        let mut ids: Vec<String> = Vec::new();
        for (i, e) in exprs.iter().enumerate() {
            let ep = format!("expressions[{i}]");
            if e.id.is_empty() {
                return Err(fail(&format!("{ep}.id"), "expression id is empty"));
            }
            if ids.contains(&e.id) {
                return Err(fail(&format!("{ep}.id"), format!("duplicate expression id \"{}\"", e.id)));
            }
            ids.push(e.id.clone());
            if e.description.trim().is_empty() {
                return Err(fail(&format!("{ep}.description"), "description is blank"));
            }
            if e.parameters.is_empty() {
                return Err(fail(&format!("{ep}.parameters"), "parameters is empty"));
            }
            let mut seen: Vec<String> = Vec::new();
            for (j, p) in e.parameters.iter().enumerate() {
                let pp = format!("{ep}.parameters[{j}]");
                ctx.need_param(&p.parameter, &format!("{pp}.parameter"))?;
                if seen.contains(&p.parameter) {
                    return Err(fail(&format!("{pp}.parameter"), format!("parameter \"{}\" appears twice in one expression", p.parameter)));
                }
                seen.push(p.parameter.clone());
                if !p.value.is_finite() {
                    return Err(fail(&format!("{pp}.value"), "value is not finite"));
                }
                if let Some(blend) = &p.blend
                    && !["add", "multiply", "overwrite"].contains(&blend.as_str()) {
                        return Err(fail(&format!("{pp}.blend"), format!("unknown blend \"{blend}\"")));
                    }
            }
            for (label, fade) in [("fadeIn", e.fade_in), ("fadeOut", e.fade_out)] {
                if let Some(f) = fade
                    && f < 0.0 {
                        return Err(fail(&format!("{ep}.{label}"), "fade must be >= 0"));
                    }
            }
        }
    }
    if let Some(motions) = &model.motions {
        validate_clips(motions, "motions", &ctx, false)?;
    }
    if let Some(loops) = &model.loops {
        validate_clips(loops, "loops", &ctx, true)?;
    }
    Ok(model)
}

/// Parse a JSON text into a validated model. Malformed JSON is a
/// named refusal, never a panic.
pub fn load_model(text: &str) -> Result<Model, String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("malformed JSON: {e}"))?;
    parse_model(&doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> Value {
        serde_json::json!({
            "format": "estate-rig/1", "version": 1, "name": "t",
            "canvas": {"width": 100, "height": 100},
            "parameters": [
                {"id": "ParamAngleX", "min": -30, "max": 30, "default": 0},
                {"id": "ParamMouthOpenY", "min": 0, "max": 1, "default": 0}
            ],
            "parts": [
                {"id": "face", "color": [1,1,1,1], "width": 10, "height": 10,
                 "transform": {"x": 0, "y": 0}, "order": 0}
            ]
        })
    }

    #[test]
    fn minimal_model_validates_and_round_trips() {
        let m = parse_model(&minimal()).unwrap();
        let a = write_model(&m);
        let m2 = load_model(&a).unwrap();
        assert_eq!(a, write_model(&m2));
    }

    #[test]
    fn wrong_marker_refused() {
        let mut d = minimal();
        d["format"] = Value::String("iki".into());
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("format"), "{e}");
    }

    #[test]
    fn malformed_json_refused() {
        assert!(load_model("{nope").unwrap_err().contains("malformed JSON"));
    }

    #[test]
    fn undeclared_parameter_in_binding_refused() {
        let mut d = minimal();
        d["parts"][0]["bindings"] = serde_json::json!([
            {"parameter": "ParamNope", "channel": "rotate", "from": 0, "to": 1}
        ]);
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("parts[0].bindings[0].parameter"), "{e}");
        assert!(e.contains("undeclared parameter"), "{e}");
    }

    #[test]
    fn keyform_value_out_of_range_refused() {
        let mut d = minimal();
        d["parts"][0]["mesh"] = serde_json::json!({
            "vertices": [-0.5,-0.5, 0.5,-0.5, 0.5,0.5, -0.5,0.5],
            "uvs": [0,0, 1,0, 1,1, 0,1],
            "indices": [0,1,2, 0,2,3]
        });
        d["parts"][0]["warps"] = serde_json::json!([
            {"parameter": "ParamAngleX", "keyforms": [{"value": 99, "offsets": [0,0,0,0,0,0,0,0]}]}
        ]);
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("outside the range"), "{e}");
    }

    #[test]
    fn mesh_index_out_of_range_refused_by_path() {
        let mut d = minimal();
        d["parts"][0]["mesh"] = serde_json::json!({
            "vertices": [-0.5,-0.5, 0.5,-0.5, 0.5,0.5],
            "uvs": [0,0, 1,0, 1,1],
            "indices": [0,1,7]
        });
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("parts[0].mesh.indices[2]"), "{e}");
    }

    #[test]
    fn planted_bad_rigs_refused_by_name() {
        // Bottom-row-first warp grid.
        let mut d = minimal();
        d["deformers"] = serde_json::json!([
            {"kind": "warp", "id": "w", "grid": {"cols": 1, "rows": 1, "points": [-10,-10, 10,-10, -10,10, 10,10]}}
        ]);
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("bottom-row-first") || e.contains("regular lattice"), "{e}");
        // Warp under warp.
        let mut d = minimal();
        d["deformers"] = serde_json::json!([
            {"kind": "warp", "id": "w1", "grid": {"cols": 1, "rows": 1, "points": [-10,10, 10,10, -10,-10, 10,-10]}},
            {"kind": "warp", "id": "w2", "parent": "w1", "grid": {"cols": 1, "rows": 1, "points": [-10,10, 10,10, -10,-10, 10,-10]}}
        ]);
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("warp deformer under warp"), "{e}");
        // Clipless mask: mask part without a mesh.
        let mut d = minimal();
        d["parts"].as_array_mut().unwrap().push(serde_json::json!(
            {"id": "iris", "color": [1,1,1,1], "width": 4, "height": 4, "transform": {"x": 0, "y": 0}, "order": 1, "clip": {"masks": ["face"]}}
        ));
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("carries no mesh"), "{e}");
        // Physics input == output.
        let mut d = minimal();
        d["physics"] = serde_json::json!([
            {"id": "p", "input": {"parameter": "ParamAngleX", "weight": 1}, "output": {"parameter": "ParamAngleX", "scale": 1}, "mass": 1, "stiffness": 1, "damping": 0}
        ]);
        let e = parse_model(&d).unwrap_err();
        assert!(e.contains("equals its output"), "{e}");
    }
}
