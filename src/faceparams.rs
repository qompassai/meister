//! estate-faceparams/1 extended takes — the loader law and the
//! take→clip compiler (VTuber grill item 3, meister leg,
//! 2026-12-28). A take is a *performance source*: an author
//! records or generates one, reviews it, and freezes it as a
//! record; this module validates the take against the spec of
//! record and compiles it into `torogao-motion-clip/2` parameter
//! channels. Meister has no live/playback surface, so this is
//! the take→clip authoring route only — no injection lives here.
//!
//! The contract of record (hatch
//! `vtuber-avatar-grill-20261227/ITEM3-SPEC-ACCOUNT.md`, the
//! C4-DESIGN amendment, and param-inject-1.md §4 Groups / §6):
//!
//! - Header line: `format: "estate-faceparams/1"`, the flat face
//!   params the take declares in `params[]` (possibly none — a
//!   groups-only take is valid), and the extended groups in
//!   `groups: [{id, channels: [{id, min, max, default}]}]`.
//! - One JSON object per frame: flat face values under `p`,
//!   group values under `g: {group_id: {channel_id: value}}`
//!   (distinct from `p`), and discrete gesture events under
//!   `gestures: [{type, hand, t, score}]`. A group absent from
//!   a frame is not present that frame — never held, never
//!   default-filled — so its compiled channel simply has no
//!   key at that frame.
//! - Groups: `pose` (33 MediaPipe landmarks × _X/_Y/_Z/_V =
//!   132 channels), `hand_left` / `hand_right` (21 × _X/_Y/_Z =
//!   63 each). A channel id is the PascalCased landmark name +
//!   `_` + axis. Hand channels are frame coordinates: X/Y are
//!   0..1, Z is −2..2. Pose landmarks are an extrapolated body
//!   estimate, not frame coordinates (cure 2026-12-28, from
//!   real MediaPipe Holistic output): pose X is −1..3, Y is
//!   −1..6, Z is −5..5, V is 0..1. Every default is 0.0. The
//!   executable spec of record is the C4
//!   package's `facetrack/groups.py` `GROUP_SPEC`; the tables
//!   below are that spec in Rust form.
//! - Gesture types are the MediaPipe Gesture Recognizer canned
//!   categories minus `"None"`: a `"None"` reading is never an
//!   event and a take carrying one refuses by name
//!   (`gesture_none_not_event`).
//!
//! Compilation: face params keep their stream ids as channel
//! names; group channels are namespaced by their group
//! (`pose/Nose_X`, `hand_left/Wrist_X`) so pose/hand channels
//! can never collide with face ids or with each other. Keys
//! are the planted per-frame values exactly, `interp: "step"`
//! (sampled data carries no tangents to invent).
//! `torogao-motion-clip/2` has no event form — its document is
//! channels only — so gesture events are NOT faked into a
//! channel: they compile to a named sidecar
//! (`estate-faceparams-gestures/1`) returned beside the clip
//! and emitted as its own file by the `faceparams-clip/1`
//! emitter.
//!
//! Shape of the landing, mirroring `style_canon`: the take
//! rides `meister_system_define` as the core system kind
//! `faceparams_take` (the spec is `{"take": "<JSONL text>"}`,
//! validated here at define time), and compilation is the
//! `faceparams-clip/1` emitter on `meister_emit`. No tool is
//! added. Refusals are fail-closed and named: `code` is the
//! refusal's stable prefix and `message` names the offending
//! id/value, in the `CanonError` shape.

use serde_json::{Map, Value, json};

use crate::hash::sha256_hex;

/// The emitter name `meister_emit` carries for the compiler.
pub const EMITTER: &str = "faceparams-clip/1";

/// The core system kind that carries a take record.
pub const SYSTEM_KIND: &str = "faceparams_take";

/// The gesture sidecar's format string.
pub const GESTURE_SIDECAR_FORMAT: &str = "estate-faceparams-gestures/1";

/// The flat face set of record: (id, min, max, default). The
/// same table `crate::osf` and the param-inject registry carry.
pub const FACE_PARAMS: [(&str, f64, f64, f64); 11] = [
    ("ParamAngleX", -30.0, 30.0, 0.0),
    ("ParamAngleY", -30.0, 30.0, 0.0),
    ("ParamAngleZ", -30.0, 30.0, 0.0),
    ("ParamEyeLOpen", 0.0, 1.0, 1.0),
    ("ParamEyeROpen", 0.0, 1.0, 1.0),
    ("ParamEyeBallX", -1.0, 1.0, 0.0),
    ("ParamEyeBallY", -1.0, 1.0, 0.0),
    ("ParamBrowLY", -1.0, 1.0, 0.0),
    ("ParamBrowRY", -1.0, 1.0, 0.0),
    ("ParamMouthOpenY", 0.0, 1.0, 0.0),
    ("ParamMouthForm", -1.0, 1.0, 0.0),
];

/// MediaPipe pose topology, index order 0..32 (official names).
const POSE_LANDMARKS: [&str; 33] = [
    "nose",
    "left_eye_inner",
    "left_eye",
    "left_eye_outer",
    "right_eye_inner",
    "right_eye",
    "right_eye_outer",
    "left_ear",
    "right_ear",
    "mouth_left",
    "mouth_right",
    "left_shoulder",
    "right_shoulder",
    "left_elbow",
    "right_elbow",
    "left_wrist",
    "right_wrist",
    "left_pinky",
    "right_pinky",
    "left_index",
    "right_index",
    "left_thumb",
    "right_thumb",
    "left_hip",
    "right_hip",
    "left_knee",
    "right_knee",
    "left_ankle",
    "right_ankle",
    "left_heel",
    "right_heel",
    "left_foot_index",
    "right_foot_index",
];

/// MediaPipe hand topology, index order 0..20 (official names).
const HAND_LANDMARKS: [&str; 21] = [
    "wrist",
    "thumb_cmc",
    "thumb_mcp",
    "thumb_ip",
    "thumb_tip",
    "index_finger_mcp",
    "index_finger_pip",
    "index_finger_dip",
    "index_finger_tip",
    "middle_finger_mcp",
    "middle_finger_pip",
    "middle_finger_dip",
    "middle_finger_tip",
    "ring_finger_mcp",
    "ring_finger_pip",
    "ring_finger_dip",
    "ring_finger_tip",
    "pinky_mcp",
    "pinky_pip",
    "pinky_dip",
    "pinky_tip",
];

/// The gesture event types of record (the recognizer's canned
/// categories, `"None"` excluded — it is never an event).
pub const GESTURE_TYPES: [&str; 7] = [
    "Closed_Fist",
    "Open_Palm",
    "Pointing_Up",
    "Thumb_Down",
    "Thumb_Up",
    "Victory",
    "ILoveYou",
];

/// One named refusal, in the `CanonError` shape.
#[derive(Debug)]
pub struct FaceError {
    pub code: &'static str,
    pub message: String,
}

impl FaceError {
    fn new(code: &'static str, named: impl Into<String>) -> Self {
        FaceError {
            code,
            message: named.into(),
        }
    }
}

type FaceResult<T> = Result<T, FaceError>;

fn pascal(snake: &str) -> String {
    snake
        .split('_')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// Hand-group axis ranges: frame coordinates, so X/Y are
/// 0..1 and Z is −2..2.
fn hand_axis_range(axis: char) -> (f64, f64, f64) {
    match axis {
        'Z' => (-2.0, 2.0, 0.0),
        _ => (0.0, 1.0, 0.0), // X, Y
    }
}

/// Pose-group axis ranges (cure 2026-12-28): MediaPipe pose
/// landmarks are an extrapolated body estimate, not frame
/// coordinates — real output runs past the frame on every
/// axis. X is −1..3, Y is −1..6, Z is −5..5, V stays 0..1.
fn pose_axis_range(axis: char) -> (f64, f64, f64) {
    match axis {
        'X' => (-1.0, 3.0, 0.0),
        'Y' => (-1.0, 6.0, 0.0),
        'Z' => (-5.0, 5.0, 0.0),
        _ => (0.0, 1.0, 0.0), // V
    }
}

/// The group spec of record, generated from the landmark
/// tables: (group id, [(channel id, min, max, default)]).
pub fn group_spec() -> Vec<(&'static str, Vec<(String, f64, f64, f64)>)> {
    let build = |landmarks: &[&str], axes: &str, range: fn(char) -> (f64, f64, f64)| {
        let mut out = Vec::new();
        for lm in landmarks {
            for axis in axes.chars() {
                let (min, max, default) = range(axis);
                out.push((format!("{}_{axis}", pascal(lm)), min, max, default));
            }
        }
        out
    };
    vec![
        ("pose", build(&POSE_LANDMARKS, "XYZV", pose_axis_range)),
        ("hand_left", build(&HAND_LANDMARKS, "XYZ", hand_axis_range)),
        ("hand_right", build(&HAND_LANDMARKS, "XYZ", hand_axis_range)),
    ]
}

fn face_param(id: &str) -> Option<(f64, f64, f64)> {
    FACE_PARAMS
        .iter()
        .find(|p| p.0 == id)
        .map(|p| (p.1, p.2, p.3))
}

/// A validated extended take: the header and frame documents,
/// unmodified.
#[derive(Debug)]
pub struct Take {
    pub header: Value,
    pub frames: Vec<Value>,
    /// Declared groups, in header order: group ids only (the
    /// channel tables were checked against the spec of record).
    pub groups: Vec<String>,
    fps: f64,
}

fn num_field(obj: &Map<String, Value>, field: &str) -> Option<f64> {
    obj.get(field)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
}

fn check_declared(
    entry: &Value,
    id: &str,
    want: (f64, f64, f64),
    mismatch_code: &'static str,
    mismatch_name: String,
) -> FaceResult<()> {
    let obj = entry.as_object().ok_or_else(|| {
        FaceError::new(
            "faceparams_malformed",
            format!("faceparams_malformed: declaration for {id} is not an object"),
        )
    })?;
    let got = (
        num_field(obj, "min"),
        num_field(obj, "max"),
        num_field(obj, "default"),
    );
    match got {
        (Some(min), Some(max), Some(default))
            if min == want.0 && max == want.1 && default == want.2 =>
        {
            Ok(())
        }
        _ => Err(FaceError::new(mismatch_code, mismatch_name)),
    }
}

fn check_value(
    value: &Value,
    range: (f64, f64),
    range_code: &'static str,
    range_name: String,
    nan_code: &'static str,
    nan_name: String,
) -> FaceResult<f64> {
    let v = value
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or_else(|| FaceError::new(nan_code, nan_name))?;
    if v < range.0 || v > range.1 {
        return Err(FaceError::new(range_code, range_name));
    }
    Ok(v)
}

/// Parse and validate one extended take (JSONL text) against
/// the spec of record. Pure: nothing is written, and unknown
/// ids, out-of-range values, and `"None"` gestures refuse by
/// name — never a panic, never a silent drop.
pub fn parse_take(text: &str) -> FaceResult<Take> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header_line = lines.next().ok_or_else(|| {
        FaceError::new(
            "faceparams_empty",
            "faceparams_empty: the take has no header line",
        )
    })?;
    let header: Value = serde_json::from_str(header_line).map_err(|e| {
        FaceError::new(
            "faceparams_malformed",
            format!("faceparams_malformed: header line is not JSON: {e}"),
        )
    })?;
    if header["format"].as_str() != Some("estate-faceparams/1") {
        return Err(FaceError::new(
            "faceparams_format",
            format!("faceparams_format: {:?}", header["format"]),
        ));
    }
    // Flat face set: every declared id is checked against the
    // spec of record (no unknown ids, no duplicates, the spec's
    // own ranges). Completeness is NOT required (Owner ruling
    // 2026-12-28): a take declares the params its producer
    // emits — a groups-only take declares none (`params: []`) —
    // matching the Python, torogao and lumen readers.
    let params = header["params"].as_array().ok_or_else(|| {
        FaceError::new(
            "faceparams_missing_params",
            "faceparams_missing_params: header carries no params array",
        )
    })?;
    let mut seen_face: Vec<&str> = Vec::new();
    for entry in params {
        let id = entry["id"].as_str().ok_or_else(|| {
            FaceError::new(
                "faceparams_malformed",
                "faceparams_malformed: a header param has no id string",
            )
        })?;
        let spec = face_param(id).ok_or_else(|| {
            FaceError::new("unknown_face_param", format!("unknown_face_param: {id}"))
        })?;
        if seen_face.contains(&id) {
            return Err(FaceError::new(
                "face_param_duplicate",
                format!("face_param_duplicate: {id}"),
            ));
        }
        seen_face.push(id);
        check_declared(
            entry,
            id,
            spec,
            "face_param_spec_mismatch",
            format!("face_param_spec_mismatch: {id}"),
        )?;
    }
    // Groups: optional (a plain face-only take is valid), but a
    // declared group must be a group of record with exactly the
    // spec's channel table.
    let spec_groups = group_spec();
    let mut declared_groups: Vec<String> = Vec::new();
    if let Some(groups) = header.get("groups") {
        let groups = groups.as_array().ok_or_else(|| {
            FaceError::new(
                "faceparams_malformed",
                "faceparams_malformed: header groups is not an array",
            )
        })?;
        for group in groups {
            let gid = group["id"].as_str().ok_or_else(|| {
                FaceError::new(
                    "faceparams_malformed",
                    "faceparams_malformed: a header group has no id string",
                )
            })?;
            let (_, channels) = spec_groups
                .iter()
                .find(|(id, _)| *id == gid)
                .ok_or_else(|| {
                    FaceError::new("unknown_group_id", format!("unknown_group_id: {gid}"))
                })?;
            if declared_groups.iter().any(|g| g == gid) {
                return Err(FaceError::new(
                    "group_duplicate",
                    format!("group_duplicate: {gid}"),
                ));
            }
            declared_groups.push(gid.to_string());
            let declared = group["channels"].as_array().ok_or_else(|| {
                FaceError::new(
                    "faceparams_malformed",
                    format!("faceparams_malformed: group {gid} carries no channels array"),
                )
            })?;
            let mut seen: Vec<&str> = Vec::new();
            for entry in declared {
                let cid = entry["id"].as_str().ok_or_else(|| {
                    FaceError::new(
                        "faceparams_malformed",
                        format!("faceparams_malformed: a channel of group {gid} has no id string"),
                    )
                })?;
                let spec = channels.iter().find(|c| c.0 == cid).ok_or_else(|| {
                    FaceError::new(
                        "unknown_group_channel",
                        format!("unknown_group_channel: {gid}/{cid}"),
                    )
                })?;
                if seen.contains(&cid) {
                    return Err(FaceError::new(
                        "group_channel_duplicate",
                        format!("group_channel_duplicate: {gid}/{cid}"),
                    ));
                }
                seen.push(cid);
                check_declared(
                    entry,
                    cid,
                    (spec.1, spec.2, spec.3),
                    "group_channel_spec_mismatch",
                    format!("group_channel_spec_mismatch: {gid}/{cid}"),
                )?;
            }
            for (cid, ..) in channels {
                if !seen.contains(&cid.as_str()) {
                    return Err(FaceError::new(
                        "group_channel_missing",
                        format!("group_channel_missing: {gid}/{cid}"),
                    ));
                }
            }
        }
    }
    let fps = header["source"]["fps"]
        .as_f64()
        .filter(|f| f.is_finite() && *f > 0.0 && f.fract() == 0.0)
        .ok_or_else(|| {
            FaceError::new(
                "faceparams_fps",
                format!(
                    "faceparams_fps: source.fps must be a positive integer, got {:?}",
                    header["source"]["fps"]
                ),
            )
        })?;
    // Frames.
    let mut frames = Vec::new();
    for (n, line) in lines.enumerate() {
        let frame: Value = serde_json::from_str(line).map_err(|e| {
            FaceError::new(
                "faceparams_malformed",
                format!(
                    "faceparams_malformed: frame line {} is not JSON: {e}",
                    n + 2
                ),
            )
        })?;
        let frame = frame.as_object().ok_or_else(|| {
            FaceError::new(
                "faceparams_malformed",
                format!(
                    "faceparams_malformed: frame line {} is not an object",
                    n + 2
                ),
            )
        })?;
        if let Some(p) = frame.get("p") {
            let p = p.as_object().ok_or_else(|| {
                FaceError::new(
                    "faceparams_malformed",
                    "faceparams_malformed: frame p is not an object",
                )
            })?;
            for (id, value) in p {
                let spec = face_param(id).ok_or_else(|| {
                    FaceError::new("unknown_face_param", format!("unknown_face_param: {id}"))
                })?;
                check_value(
                    value,
                    (spec.0, spec.1),
                    "face_param_out_of_range",
                    format!("face_param_out_of_range: {id} = {value}"),
                    "face_param_not_numeric",
                    format!("face_param_not_numeric: {id}"),
                )?;
            }
        }
        if let Some(g) = frame.get("g") {
            let g = g.as_object().ok_or_else(|| {
                FaceError::new(
                    "faceparams_malformed",
                    "faceparams_malformed: frame g is not an object",
                )
            })?;
            for (gid, block) in g {
                if !declared_groups.iter().any(|d| d == gid) {
                    return Err(FaceError::new(
                        "unknown_group_id",
                        format!("unknown_group_id: {gid}"),
                    ));
                }
                let (_, channels) = spec_groups
                    .iter()
                    .find(|(id, _)| id == gid)
                    .expect("declared group is a group of record");
                let block = block.as_object().ok_or_else(|| {
                    FaceError::new(
                        "faceparams_malformed",
                        format!("faceparams_malformed: frame g.{gid} is not an object"),
                    )
                })?;
                for (cid, value) in block {
                    let spec = channels.iter().find(|c| &c.0 == cid).ok_or_else(|| {
                        FaceError::new(
                            "unknown_group_channel",
                            format!("unknown_group_channel: {gid}/{cid}"),
                        )
                    })?;
                    check_value(
                        value,
                        (spec.1, spec.2),
                        "group_channel_out_of_range",
                        format!("group_channel_out_of_range: {gid}/{cid} = {value}"),
                        "group_channel_not_numeric",
                        format!("group_channel_not_numeric: {gid}/{cid}"),
                    )?;
                }
            }
        }
        if let Some(gestures) = frame.get("gestures") {
            let gestures = gestures.as_array().ok_or_else(|| {
                FaceError::new(
                    "faceparams_malformed",
                    "faceparams_malformed: frame gestures is not an array",
                )
            })?;
            for event in gestures {
                validate_gesture(event)?;
            }
        }
        frames.push(Value::Object(frame.clone()));
    }
    if frames.is_empty() {
        return Err(FaceError::new(
            "faceparams_empty",
            "faceparams_empty: the take has no frames",
        ));
    }
    Ok(Take {
        header,
        frames,
        groups: declared_groups,
        fps,
    })
}

fn validate_gesture(event: &Value) -> FaceResult<()> {
    let obj = event.as_object().ok_or_else(|| {
        FaceError::new("gesture_malformed", format!("gesture_malformed: {event}"))
    })?;
    let typ = obj.get("type").and_then(Value::as_str).ok_or_else(|| {
        FaceError::new("gesture_malformed", format!("gesture_malformed: {event}"))
    })?;
    if typ == "None" {
        return Err(FaceError::new(
            "gesture_none_not_event",
            "gesture_none_not_event: \"None\" is never an event".to_string(),
        ));
    }
    if !GESTURE_TYPES.contains(&typ) {
        return Err(FaceError::new(
            "unknown_gesture_type",
            format!("unknown_gesture_type: {typ}"),
        ));
    }
    let hand = obj.get("hand").and_then(Value::as_str).ok_or_else(|| {
        FaceError::new("gesture_malformed", format!("gesture_malformed: {event}"))
    })?;
    if !["L", "R"].contains(&hand) {
        return Err(FaceError::new(
            "unknown_gesture_hand",
            format!("unknown_gesture_hand: {hand}"),
        ));
    }
    let score = obj
        .get("score")
        .and_then(Value::as_f64)
        .filter(|s| s.is_finite())
        .ok_or_else(|| {
            FaceError::new("gesture_malformed", format!("gesture_malformed: {event}"))
        })?;
    if !(0.0..=1.0).contains(&score) {
        return Err(FaceError::new(
            "gesture_score_out_of_range",
            format!("gesture_score_out_of_range: {score}"),
        ));
    }
    if obj
        .get("t")
        .and_then(Value::as_f64)
        .is_none_or(|t| !t.is_finite())
    {
        return Err(FaceError::new(
            "gesture_malformed",
            format!("gesture_malformed: {event}"),
        ));
    }
    Ok(())
}

/// The define-time validation of one `faceparams_take` system
/// spec: `{"take": "<JSONL text>"}`.
pub fn validate_take_spec(spec: &Value) -> FaceResult<()> {
    let take = spec["take"].as_str().ok_or_else(|| {
        FaceError::new(
            "faceparams_take_missing",
            "faceparams_take_missing: the spec carries no take string",
        )
    })?;
    parse_take(take)?;
    Ok(())
}

/// A compiled take: the motion clip, plus the gesture sidecar
/// document (present only when the take carries gestures).
pub struct CompiledTake {
    pub clip: Value,
    pub gestures: Option<Value>,
}

/// Compile one validated take into a `torogao-motion-clip/2`
/// document plus its gesture sidecar. Pure function of the
/// take: twin runs are byte-identical under the canonical
/// writer. The clip's `rig` names the take's declared register
/// (header params + groups) by hash.
pub fn compile_take(take: &Take, name: &str) -> CompiledTake {
    // Ordered channel collection: face params in spec order,
    // then groups in spec order, channels in spec order.
    let mut order: Vec<String> = Vec::new();
    let mut keys: std::collections::HashMap<String, Vec<Value>> = std::collections::HashMap::new();
    let push = |order: &mut Vec<String>,
                keys: &mut std::collections::HashMap<String, Vec<Value>>,
                channel: String,
                frame: i64,
                value: f64| {
        if !keys.contains_key(&channel) {
            order.push(channel.clone());
        }
        keys.entry(channel).or_default().push(json!({
            "frame": frame, "interp": "step", "value": value,
        }));
    };
    let spec_groups = group_spec();
    let mut gestures: Vec<Value> = Vec::new();
    for (index, frame) in take.frames.iter().enumerate() {
        let frame_no = frame["i"].as_i64().unwrap_or(index as i64);
        // Face channels are pushed in frame order below via a
        // spec-ordered sweep per frame, so `order` ends up in
        // spec order for frame 0's full set; channels first
        // appearing later append after — still deterministic.
        if let Some(p) = frame["p"].as_object() {
            for (id, ..) in &FACE_PARAMS {
                if let Some(v) = p.get(*id).and_then(Value::as_f64) {
                    push(&mut order, &mut keys, id.to_string(), frame_no, v);
                }
            }
        }
        if let Some(g) = frame["g"].as_object() {
            for (gid, channels) in &spec_groups {
                if !take.groups.iter().any(|d| d == gid) {
                    continue;
                }
                if let Some(block) = g.get(*gid).and_then(Value::as_object) {
                    for (cid, ..) in channels {
                        if let Some(v) = block.get(cid).and_then(Value::as_f64) {
                            push(&mut order, &mut keys, format!("{gid}/{cid}"), frame_no, v);
                        }
                    }
                }
            }
        }
        if let Some(events) = frame["gestures"].as_array() {
            for event in events {
                gestures.push(json!({
                    "frame": frame_no,
                    "t": event["t"],
                    "type": event["type"],
                    "hand": event["hand"],
                    "score": event["score"],
                }));
            }
        }
    }
    let channels: Vec<Value> = order
        .iter()
        .map(|name| {
            json!({
                "target": {"kind": "parameter", "name": name, "property": "value"},
                "keys": keys[name],
            })
        })
        .collect();
    let first = take.frames[0]["i"].as_i64().unwrap_or(0);
    let last = take.frames[take.frames.len() - 1]["i"]
        .as_i64()
        .unwrap_or((take.frames.len() - 1) as i64);
    let register = json!({
        "params": take.header["params"],
        "groups": take.header["groups"],
    });
    let mut clip = json!({
        "format": "torogao-motion-clip/2",
        "name": format!("faceparams/{name}"),
        "rate": {"num": take.fps as i64, "den": 1},
        "range": {"start": first, "end": last},
        "rig": sha256_hex(register.to_string().as_bytes()),
        "channels": channels,
        "op_log": [{
            "seq": 0, "actor": "agent",
            "op": "compiled by meister faceparams.rs (faceparams-clip/1 emitter) from an estate-faceparams/1 extended take",
            "session": "meister-faceparams-item3-20261228",
        }],
    });
    let mut freeze = Map::new();
    freeze.insert("band".into(), json!("tier2-1e-6"));
    freeze.insert(
        "compiler".into(),
        json!("meister faceparams.rs take->clip compiler (estate-faceparams/1)"),
    );
    freeze.insert("sha256".into(), json!(""));
    clip["freeze"] = Value::Object(freeze);
    let hash = crate::style_canon::freeze_hash(&clip);
    clip["freeze"]["sha256"] = json!(hash);
    let gestures = if gestures.is_empty() {
        None
    } else {
        Some(json!({
            "format": GESTURE_SIDECAR_FORMAT,
            "clip": clip["name"],
            "events": gestures,
        }))
    };
    CompiledTake { clip, gestures }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/faceparams/take-extended.jsonl");
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
    }

    fn channel<'a>(clip: &'a Value, name: &str) -> &'a Value {
        clip["channels"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["target"]["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("channel {name} missing"))
    }

    fn key_value(clip: &Value, name: &str, frame: i64) -> f64 {
        channel(clip, name)["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["frame"].as_i64() == Some(frame))
            .unwrap_or_else(|| panic!("channel {name} has no key at frame {frame}"))["value"]
            .as_f64()
            .unwrap()
    }

    #[test]
    fn group_spec_matches_the_spec_of_record() {
        let spec = group_spec();
        let counts: Vec<usize> = spec.iter().map(|(_, c)| c.len()).collect();
        assert_eq!(counts, [132, 63, 63]);
        let pose = &spec[0].1;
        assert_eq!(pose[0].0, "Nose_X");
        assert_eq!(pose[3].0, "Nose_V");
        assert_eq!(pose[44].0, "LeftShoulder_X"); // landmark 11 × 4 axes
        // Pose envelope (cure 2026-12-28): X −1..3, Y −1..6,
        // Z −5..5, V 0..1.
        assert_eq!((pose[44].1, pose[44].2, pose[44].3), (-1.0, 3.0, 0.0));
        let nose_y = pose.iter().find(|c| c.0 == "Nose_Y").unwrap();
        assert_eq!((nose_y.1, nose_y.2), (-1.0, 6.0));
        let nose_z = pose.iter().find(|c| c.0 == "Nose_Z").unwrap();
        assert_eq!((nose_z.1, nose_z.2), (-5.0, 5.0));
        let nose_v = pose.iter().find(|c| c.0 == "Nose_V").unwrap();
        assert_eq!((nose_v.1, nose_v.2), (0.0, 1.0));
        let hand = &spec[1].1;
        assert_eq!(hand[0].0, "Wrist_X");
        assert_eq!((hand[0].1, hand[0].2, hand[0].3), (0.0, 1.0, 0.0));
        let wrist_z = hand.iter().find(|c| c.0 == "Wrist_Z").unwrap();
        assert_eq!((wrist_z.1, wrist_z.2), (-2.0, 2.0));
        assert_eq!(hand.iter().last().unwrap().0, "PinkyTip_Z");
    }

    #[test]
    fn planted_take_compiles_to_the_planted_values() {
        let text = fixture();
        let take = parse_take(&text).unwrap();
        assert_eq!(take.frames.len(), 3);
        assert_eq!(take.groups, ["pose", "hand_left", "hand_right"]);
        let compiled = compile_take(&take, "planted");
        let clip = &compiled.clip;
        assert_eq!(clip["format"], "torogao-motion-clip/2");
        assert_eq!(clip["rate"], json!({"num": 30, "den": 1}));
        assert_eq!(clip["range"], json!({"start": 0, "end": 2}));
        // 11 face + 132 pose + 63 + 63 group channels.
        assert_eq!(clip["channels"].as_array().unwrap().len(), 269);
        // Face spot checks (planted literals).
        assert_eq!(key_value(clip, "ParamAngleX", 1), 7.5);
        assert_eq!(key_value(clip, "ParamEyeLOpen", 1), 0.1);
        assert_eq!(key_value(clip, "ParamMouthForm", 2), 0.05);
        // Group spot checks (planted by the fixture generator
        // from GROUP_SPEC; see the account).
        assert_eq!(key_value(clip, "pose/LeftShoulder_X", 0), 0.73);
        assert_eq!(key_value(clip, "pose/Nose_Z", 2), 0.0);
        assert_eq!(key_value(clip, "hand_left/IndexFingerTip_Y", 1), 0.33);
        assert_eq!(key_value(clip, "hand_right/Wrist_X", 2), 0.31);
        // Absent block = no key: hand_right is absent at frame 1.
        let hr = channel(clip, "hand_right/Wrist_X");
        let frames: Vec<i64> = hr["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["frame"].as_i64().unwrap())
            .collect();
        assert_eq!(frames, [0, 2]);
        // Every planted value matches the take exactly: walk
        // the whole fixture through the clip.
        for (index, frame) in take.frames.iter().enumerate() {
            let fno = frame["i"].as_i64().unwrap_or(index as i64);
            for (id, v) in frame["p"].as_object().unwrap() {
                assert_eq!(
                    key_value(clip, id, fno),
                    v.as_f64().unwrap(),
                    "face {id}@{fno}"
                );
            }
            for (gid, block) in frame["g"].as_object().unwrap() {
                for (cid, v) in block.as_object().unwrap() {
                    assert_eq!(
                        key_value(clip, &format!("{gid}/{cid}"), fno),
                        v.as_f64().unwrap(),
                        "{gid}/{cid}@{fno}"
                    );
                }
            }
        }
        // The clip's freeze verifies, and a twin compile is
        // byte-identical.
        assert_eq!(
            crate::style_canon::freeze_hash(clip),
            clip["freeze"]["sha256"].as_str().unwrap()
        );
        let again = compile_take(&take, "planted");
        assert_eq!(clip.to_string(), again.clip.to_string());
        // Gestures ride the sidecar, never a channel.
        let sidecar = compiled.gestures.expect("one planted gesture");
        assert_eq!(sidecar["format"], GESTURE_SIDECAR_FORMAT);
        assert_eq!(
            sidecar["events"],
            json!([{"frame": 1, "t": 0.0333, "type": "Thumb_Up", "hand": "R", "score": 0.87}])
        );
        assert!(
            clip["channels"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| !c["target"]["name"].as_str().unwrap().contains("Thumb_Up")),
            "no gesture may be faked into a channel"
        );
    }

    #[test]
    fn a_plain_face_only_take_still_parses() {
        // Backward compatibility: no groups, no gestures.
        let mut lines: Vec<Value> = fixture()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        lines[0].as_object_mut().unwrap().remove("groups");
        for frame in lines.iter_mut().skip(1) {
            frame.as_object_mut().unwrap().remove("g");
            frame.as_object_mut().unwrap().remove("gestures");
        }
        let text = lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let take = parse_take(&text).unwrap();
        let compiled = compile_take(&take, "plain");
        assert_eq!(compiled.clip["channels"].as_array().unwrap().len(), 11);
        assert!(compiled.gestures.is_none());
    }

    // ---------- adversarial ----------

    fn mutated(mutate: impl Fn(&mut Vec<Value>)) -> String {
        let mut lines: Vec<Value> = fixture()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        mutate(&mut lines);
        lines
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn refuses(text: &str, code: &str, named: &str) {
        let err = parse_take(text).expect_err("must refuse");
        assert_eq!(err.code, code, "message: {}", err.message);
        assert!(
            err.message.contains(named),
            "message {:?} must name {named}",
            err.message
        );
    }

    #[test]
    fn adversarial_takes_refuse_by_name() {
        // Unknown group in a frame.
        refuses(
            &mutated(|l| {
                l[1]["g"]["torso"] = json!({"Nose_X": 0.5});
            }),
            "unknown_group_id",
            "unknown_group_id: torso",
        );
        // Unknown group declared in the header.
        refuses(
            &mutated(|l| {
                l[0]["groups"].as_array_mut().unwrap().push(json!({
                    "id": "torso", "channels": []
                }));
            }),
            "unknown_group_id",
            "unknown_group_id: torso",
        );
        // Unknown channel inside a known group.
        refuses(
            &mutated(|l| {
                l[1]["g"]["pose"]["Nose_W"] = json!(0.5);
            }),
            "unknown_group_channel",
            "unknown_group_channel: pose/Nose_W",
        );
        // Out-of-range group channel (pose Y is −1..6 under
        // the cured envelope; 6.5 is past it — pose Nose_X =
        // 1.5 is inside the cured X −1..3 and no longer
        // refuses).
        refuses(
            &mutated(|l| {
                l[1]["g"]["pose"]["Nose_Y"] = json!(6.5);
            }),
            "group_channel_out_of_range",
            "group_channel_out_of_range: pose/Nose_Y",
        );
        // Out-of-range face param.
        refuses(
            &mutated(|l| {
                l[1]["p"]["ParamAngleX"] = json!(45.0);
            }),
            "face_param_out_of_range",
            "face_param_out_of_range: ParamAngleX",
        );
        // Unknown face param in a frame.
        refuses(
            &mutated(|l| {
                l[1]["p"]["ParamCheekPuff"] = json!(0.5);
            }),
            "unknown_face_param",
            "unknown_face_param: ParamCheekPuff",
        );
        // Unknown gesture type.
        refuses(
            &mutated(|l| {
                l[1]["gestures"] =
                    json!([{"type": "Wave", "hand": "R", "t": 0.0333, "score": 0.5}]);
            }),
            "unknown_gesture_type",
            "unknown_gesture_type: Wave",
        );
        // "None" is never an event.
        refuses(
            &mutated(|l| {
                l[1]["gestures"] =
                    json!([{"type": "None", "hand": "L", "t": 0.0333, "score": 0.99}]);
            }),
            "gesture_none_not_event",
            "gesture_none_not_event",
        );
        // Gesture score out of range.
        refuses(
            &mutated(|l| {
                l[1]["gestures"] =
                    json!([{"type": "Victory", "hand": "L", "t": 0.0333, "score": 1.5}]);
            }),
            "gesture_score_out_of_range",
            "gesture_score_out_of_range",
        );
        // Header declaring a channel the spec does not carry.
        refuses(
            &mutated(|l| {
                l[0]["groups"][0]["channels"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": "Nose_W", "min": 0.0, "max": 1.0, "default": 0.0}));
            }),
            "unknown_group_channel",
            "unknown_group_channel: pose/Nose_W",
        );
        // Wrong format string.
        refuses(
            &mutated(|l| {
                l[0]["format"] = json!("estate-faceparams/2");
            }),
            "faceparams_format",
            "faceparams_format",
        );
    }

    #[test]
    fn a_groups_only_take_validates_and_compiles() {
        // Owner ruling 2026-12-28: no completeness law over the
        // flat face set. A groups-only take (`params: []`, frames
        // carry no `p`) is the real Holistic producer shape.
        let text = mutated(|l| {
            l[0]["params"] = json!([]);
            for frame in l.iter_mut().skip(1) {
                frame.as_object_mut().unwrap().remove("p");
            }
        });
        let take = parse_take(&text).unwrap();
        assert_eq!(take.groups, ["pose", "hand_left", "hand_right"]);
        let compiled = compile_take(&take, "groups-only");
        // 132 pose + 63 + 63 group channels, no face channels.
        assert_eq!(compiled.clip["channels"].as_array().unwrap().len(), 258);
        // The planted gesture still rides the sidecar.
        assert!(compiled.gestures.is_some());
    }

    #[test]
    fn declared_face_params_are_still_spec_checked() {
        // A partial declaration is valid: declared ids are
        // checked, the full set is not required.
        let text = mutated(|l| {
            let keep = l[0]["params"].as_array().unwrap()[..3].to_vec();
            l[0]["params"] = Value::Array(keep);
        });
        parse_take(&text).unwrap();
        // A declared param whose ranges disagree with the spec
        // still refuses by name.
        refuses(
            &mutated(|l| {
                l[0]["params"] = json!([{
                    "id": "ParamAngleX", "min": -30.0, "max": 31.0, "default": 0.0
                }]);
            }),
            "face_param_spec_mismatch",
            "face_param_spec_mismatch: ParamAngleX",
        );
        // An unknown declared id still refuses by name.
        refuses(
            &mutated(|l| {
                l[0]["params"] = json!([{
                    "id": "ParamCheekPuff", "min": 0.0, "max": 1.0, "default": 0.0
                }]);
            }),
            "unknown_face_param",
            "unknown_face_param: ParamCheekPuff",
        );
    }
}
