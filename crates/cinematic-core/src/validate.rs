//! Shot validation (SPEC §3, §4 camera contract, §8 refusals).
//!
//! Frame ranges are half-open: `[frames.start, frames.end)`. A key,
//! cut, or slot end may sit at most at `frames.end`; slot ranges are
//! `[start, end)` within the shot range. This is the reading that
//! makes `frames: {start: 0, end: 48}` a 48-frame shot at 24 fps.

use std::collections::HashSet;

use serde_json::Value;

use crate::canonical::canonical_hash;
use crate::error::{CineError, CineResult};

pub const CINE_MAX_FRAMES: i64 = 36_000;
pub const CINE_MAX_SETUPS: usize = 16;
pub const CINE_MAX_KEYS: usize = 512;
pub const CINE_MAX_CUTS: usize = 256;
pub const CINE_MAX_SLOTS: usize = 64;

pub const SHOT_FORMAT: &str = "cinematic-shot/1";
pub const MANIFEST_FORMAT: &str = "cinematic-render-manifest/1";
pub const RENDER_CONTRACT: &str = "phone-mp4/1";

/// Face-state ladder vocabulary (SPEC §3).
pub const LADDER_STATES: [&str; 11] = [
    "neutral",
    "iki-gao",
    "iki-kake",
    "ahegao",
    "torogao",
    "ahetoro",
    "mesugao",
    "pleading",
    "fucked-silly",
    "trance",
    "corpus-peak",
];

/// Categories that require a non-null `expression_state` (SPEC §3).
pub const COUPLED_CATEGORIES: [&str; 4] = ["SX-02", "SX-03", "SX-04", "SX-06"];

const TANGENT_MODES: [&str; 3] = ["smooth", "linear", "step"];

fn obj<'a>(value: &'a Value, what: &str) -> CineResult<&'a serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| CineError::format(format!("{what} must be an object")))
}

fn arr<'a>(value: &'a Value, what: &str) -> CineResult<&'a Vec<Value>> {
    value
        .as_array()
        .ok_or_else(|| CineError::format(format!("{what} must be an array")))
}

fn field<'a>(value: &'a Value, name: &str, what: &str) -> CineResult<&'a Value> {
    value
        .get(name)
        .ok_or_else(|| CineError::format(format!("{what} is missing field `{name}`")))
}

fn as_i64(value: &Value, what: &str) -> CineResult<i64> {
    value
        .as_i64()
        .ok_or_else(|| CineError::format(format!("{what} must be an integer")))
}

fn as_f64(value: &Value, what: &str) -> CineResult<f64> {
    value
        .as_f64()
        .ok_or_else(|| CineError::format(format!("{what} must be a number")))
}

fn as_str<'a>(value: &'a Value, what: &str) -> CineResult<&'a str> {
    value
        .as_str()
        .ok_or_else(|| CineError::format(format!("{what} must be a string")))
}

fn vec3(value: &Value, what: &str) -> CineResult<[f64; 3]> {
    let items = arr(value, what)?;
    if items.len() != 3 {
        return Err(CineError::format(format!(
            "{what} must have exactly 3 components"
        )));
    }
    Ok([
        as_f64(&items[0], what)?,
        as_f64(&items[1], what)?,
        as_f64(&items[2], what)?,
    ])
}

fn check_volume(v: [f64; 3], what: &str) -> CineResult<()> {
    for component in v {
        if !component.is_finite() || component.abs() > 50.0 {
            return Err(CineError::camera_volume(format!(
                "{what} component {component} is outside the ±50 m contract volume"
            )));
        }
    }
    Ok(())
}

fn check_tangent_block(value: &Value, what: &str) -> CineResult<()> {
    let block = obj(value, what)?;
    vec3(field(value, "position", what)?, what)?;
    vec3(field(value, "target", what)?, what)?;
    as_f64(field(value, "fov", what)?, what)?;
    if block.len() != 3 {
        return Err(CineError::format(format!(
            "{what} must carry exactly position, target, and fov"
        )));
    }
    Ok(())
}

/// The shot's frame range `(start, end)`, half-open.
pub fn frame_range(doc: &Value) -> CineResult<(i64, i64)> {
    let frames = field(doc, "frames", "shot")?;
    let start = as_i64(field(frames, "start", "frames")?, "frames.start")?;
    let end = as_i64(field(frames, "end", "frames")?, "frames.end")?;
    Ok((start, end))
}

fn validate_source(doc: &Value) -> CineResult<()> {
    let source = field(doc, "source", "shot")?;
    obj(source, "source")?;
    let kind = as_str(field(source, "kind", "source")?, "source.kind")?;
    let format = as_str(field(source, "format", "source")?, "source.format")?;
    let admitted = matches!(
        (kind, format),
        ("paired-scene", "torogao-paired-scene/1") | ("clip", "torogao-motion-clip/2")
    );
    if !admitted {
        return Err(CineError::source_kind(format!(
            "source kind/format pair ({kind}, {format}) is not admitted"
        )));
    }
    let declared_freeze = as_str(field(source, "freeze", "source")?, "source.freeze")?;
    let embedded = field(source, "document", "source")?;
    obj(embedded, "source.document")?;
    let embedded_format = as_str(
        field(embedded, "format", "source.document")?,
        "source.document.format",
    )?;
    if embedded_format != format {
        return Err(CineError::source_format(format!(
            "embedded document format {embedded_format} != declared format {format}"
        )));
    }
    // The embedded document's own freeze hash: read from the
    // embedded freeze block's `hash` field OR its `sha256` field
    // (SPEC §3 amendment, 2026-12-02: `torogao-paired-scene/1`
    // stamps `freeze.sha256`). If both are present they must
    // agree. String consistency only — recomputing the source's
    // hash is its own gate tool's job (SPEC §3).
    let freeze_block = embedded.get("freeze");
    let hash_field = freeze_block
        .and_then(|f| f.get("hash"))
        .and_then(Value::as_str);
    let sha256_field = freeze_block
        .and_then(|f| f.get("sha256"))
        .and_then(Value::as_str);
    let embedded_freeze = match (hash_field, sha256_field) {
        (Some(h), Some(s)) => {
            if h != s {
                return Err(CineError::source_freeze(format!(
                    "embedded freeze.hash {h} != embedded freeze.sha256 {s}"
                )));
            }
            h
        }
        (Some(h), None) => h,
        (None, Some(s)) => s,
        (None, None) => {
            return Err(CineError::source_freeze(
                "embedded document carries no freeze.hash or freeze.sha256".to_string(),
            ));
        }
    };
    if embedded_freeze != declared_freeze {
        return Err(CineError::source_freeze(format!(
            "embedded freeze hash {embedded_freeze} != declared source freeze {declared_freeze}"
        )));
    }
    Ok(())
}

fn validate_setups(doc: &Value, start: i64, end: i64, frozen: bool) -> CineResult<()> {
    let setups = field(doc, "setups", "shot")?;
    let setups = obj(setups, "setups")?;
    if setups.len() > CINE_MAX_SETUPS {
        return Err(CineError::limit(format!(
            "{} setups exceeds CINE_MAX_SETUPS = {CINE_MAX_SETUPS}",
            setups.len()
        )));
    }
    if setups.is_empty() {
        return Err(CineError::format("setups must not be empty"));
    }
    for (name, setup) in setups {
        let keys = field(setup, "keys", "setup")?;
        let keys = arr(keys, "setup.keys")?;
        if keys.len() > CINE_MAX_KEYS {
            return Err(CineError::limit(format!(
                "setup {name} has {} keys, exceeding CINE_MAX_KEYS = {CINE_MAX_KEYS}",
                keys.len()
            )));
        }
        if keys.is_empty() {
            return Err(CineError::format(format!(
                "setup {name} must carry at least one key"
            )));
        }
        let mut previous: Option<i64> = None;
        for key in keys {
            obj(key, "key")?;
            let frame = as_i64(field(key, "frame", "key")?, "key.frame")?;
            if frame < start || frame >= end {
                return Err(CineError::camera_frame(format!(
                    "key frame {frame} in setup {name} is outside the shot range [{start}, {end})"
                )));
            }
            if let Some(prev) = previous
                && frame <= prev
            {
                return Err(CineError::camera_frame(format!(
                    "key frames in setup {name} are not strictly increasing ({prev} then {frame})"
                )));
            }
            previous = Some(frame);
            let position = vec3(field(key, "position", "key")?, "key.position")?;
            let target = vec3(field(key, "target", "key")?, "key.target")?;
            check_volume(position, "key.position")?;
            check_volume(target, "key.target")?;
            let fov = as_f64(field(key, "fov_deg", "key")?, "key.fov_deg")?;
            if !(10.0..=120.0).contains(&fov) {
                return Err(CineError::camera_fov(format!(
                    "key fov_deg {fov} in setup {name} is outside [10, 120]"
                )));
            }
            if frozen {
                if key.get("tangent").is_some() {
                    return Err(CineError::format(format!(
                        "frozen key in setup {name} still carries a tangent mode"
                    )));
                }
                check_tangent_block(field(key, "tan_in", "key")?, "key.tan_in")?;
                check_tangent_block(field(key, "tan_out", "key")?, "key.tan_out")?;
            } else {
                let mode = as_str(field(key, "tangent", "key")?, "key.tangent")?;
                if !TANGENT_MODES.contains(&mode) {
                    return Err(CineError::format(format!(
                        "key tangent mode {mode} in setup {name} is not smooth, linear, or step"
                    )));
                }
            }
        }
    }
    Ok(())
}

fn validate_cuts(doc: &Value, start: i64, end: i64) -> CineResult<()> {
    let setups = obj(field(doc, "setups", "shot")?, "setups")?;
    let cuts = field(doc, "cuts", "shot")?;
    let cuts = arr(cuts, "cuts")?;
    if cuts.len() > CINE_MAX_CUTS {
        return Err(CineError::limit(format!(
            "{} cuts exceeds CINE_MAX_CUTS = {CINE_MAX_CUTS}",
            cuts.len()
        )));
    }
    if cuts.is_empty() {
        return Err(CineError::cut_setup(
            "a shot needs at least one cut, at frames.start",
        ));
    }
    let mut previous: Option<i64> = None;
    for cut in cuts {
        obj(cut, "cut")?;
        let frame = as_i64(field(cut, "frame", "cut")?, "cut.frame")?;
        if frame < start || frame >= end {
            return Err(CineError::camera_frame(format!(
                "cut frame {frame} is outside the shot range [{start}, {end})"
            )));
        }
        if let Some(prev) = previous
            && frame <= prev
        {
            return Err(CineError::camera_frame(format!(
                "cut frames are not strictly increasing ({prev} then {frame})"
            )));
        }
        previous = Some(frame);
        let setup = as_str(field(cut, "setup", "cut")?, "cut.setup")?;
        if !setups.contains_key(setup) {
            return Err(CineError::cut_setup(format!(
                "cut at frame {frame} names unknown setup {setup}"
            )));
        }
    }
    let first = as_i64(field(&cuts[0], "frame", "cut")?, "cut.frame")?;
    if first != start {
        return Err(CineError::cut_setup(format!(
            "first cut is at frame {first}, not at frames.start {start}"
        )));
    }
    Ok(())
}

fn category_number(category: &str) -> Option<u32> {
    let digits = category.strip_prefix("SX-")?;
    if digits.len() != 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn validate_slots(doc: &Value, start: i64, end: i64) -> CineResult<()> {
    let slots = field(doc, "sound_slots", "shot")?;
    let slots = arr(slots, "sound_slots")?;
    if slots.len() > CINE_MAX_SLOTS {
        return Err(CineError::limit(format!(
            "{} sound slots exceeds CINE_MAX_SLOTS = {CINE_MAX_SLOTS}",
            slots.len()
        )));
    }
    let mut names: HashSet<&str> = HashSet::new();
    for slot in slots {
        obj(slot, "sound slot")?;
        let name = as_str(field(slot, "name", "sound slot")?, "slot.name")?;
        if !names.insert(name) {
            return Err(CineError::slot_name(format!(
                "duplicate sound slot name {name}"
            )));
        }
        let frames = field(slot, "frames", "sound slot")?;
        let s = as_i64(field(frames, "start", "slot.frames")?, "slot.frames.start")?;
        let e = as_i64(field(frames, "end", "slot.frames")?, "slot.frames.end")?;
        if s < start || e > end || e <= s {
            return Err(CineError::slot_frame(format!(
                "slot {name} frames [{s}, {e}) are outside the shot range [{start}, {end}) or inverted"
            )));
        }
        let category = as_str(field(slot, "category", "sound slot")?, "slot.category")?;
        match category_number(category) {
            Some(n) if (1..=14).contains(&n) => {}
            _ => {
                return Err(CineError::slot_category(format!(
                    "slot {name} category {category} is outside SX-01..=SX-14"
                )));
            }
        }
        let state = slot.get("expression_state");
        let state_str: Option<&str> = match state {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.as_str()),
            Some(_) => {
                return Err(CineError::format(format!(
                    "slot {name} expression_state must be a string or null"
                )));
            }
        };
        if let Some(state) = state_str
            && !LADDER_STATES.contains(&state)
        {
            return Err(CineError::slot_state(format!(
                "slot {name} expression_state {state} is not in the ladder vocabulary"
            )));
        }
        if COUPLED_CATEGORIES.contains(&category) && state_str.is_none() {
            return Err(CineError::slot_state_required(format!(
                "slot {name} category {category} is expression-coupled and requires an expression_state"
            )));
        }
        let mode = as_str(field(slot, "mode", "sound slot")?, "slot.mode")?;
        if mode != "one-shot" && mode != "loop" {
            return Err(CineError::format(format!(
                "slot {name} mode {mode} is not one-shot or loop"
            )));
        }
    }
    Ok(())
}

fn validate_render(doc: &Value) -> CineResult<()> {
    let render = field(doc, "render", "shot")?;
    obj(render, "render")?;
    let contract = as_str(field(render, "contract", "render")?, "render.contract")?;
    if contract != RENDER_CONTRACT {
        return Err(CineError::render(format!(
            "render contract {contract} is not {RENDER_CONTRACT}"
        )));
    }
    let width = as_i64(field(render, "width", "render")?, "render.width")?;
    let height = as_i64(field(render, "height", "render")?, "render.height")?;
    if width % 2 != 0
        || height % 2 != 0
        || width < 64
        || height < 64
        || width > 1920
        || height > 1080
    {
        return Err(CineError::render(format!(
            "render dimensions {width}x{height} must be even, >= 64, and <= 1920x1080"
        )));
    }
    Ok(())
}

/// Validate a shot document (working or frozen form). When a
/// `freeze` block is present, the frozen-form rules apply (resolved
/// tangents present, modes absent) and the freeze hash must
/// recompute (SPEC §2, §5).
pub fn validate(doc: &Value) -> CineResult<()> {
    let root = obj(doc, "shot document")?;
    let format = as_str(field(doc, "format", "shot")?, "format")?;
    if format != SHOT_FORMAT {
        return Err(CineError::format(format!(
            "format {format} is not {SHOT_FORMAT}"
        )));
    }
    if !matches!(root.get("title"), Some(Value::String(_))) {
        return Err(CineError::format("title must be a string"));
    }
    let rate = field(doc, "rate", "shot")?;
    obj(rate, "rate")?;
    let num = as_i64(field(rate, "num", "rate")?, "rate.num")?;
    let den = as_i64(field(rate, "den", "rate")?, "rate.den")?;
    if num <= 0 || den <= 0 {
        return Err(CineError::format(format!(
            "rate {num}/{den} is not a positive rational"
        )));
    }
    let (start, end) = frame_range(doc)?;
    if end <= start || end - start > CINE_MAX_FRAMES {
        return Err(CineError::range(format!(
            "frame range [{start}, {end}) is empty, inverted, or over CINE_MAX_FRAMES = {CINE_MAX_FRAMES}"
        )));
    }
    validate_source(doc)?;
    let frozen = root.contains_key("freeze");
    validate_setups(doc, start, end, frozen)?;
    validate_cuts(doc, start, end)?;
    validate_slots(doc, start, end)?;
    validate_render(doc)?;
    if frozen {
        let freeze = field(doc, "freeze", "shot")?;
        let declared = as_str(field(freeze, "hash", "freeze")?, "freeze.hash")?;
        let recomputed = canonical_hash(doc);
        if declared != recomputed {
            return Err(CineError::freeze_mismatch(format!(
                "declared freeze hash {declared} != recomputed {recomputed}"
            )));
        }
    }
    Ok(())
}
