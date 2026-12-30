//! autorig-core — meister's authoring surface for the auto-rig
//! front end (GRILL §3, SFW leg): the slot table, the measured
//! anchors and the strand list of a `lumen-autorig-report/1`
//! document as inspectable, editable data. This is the estate's
//! "check what the auto-rig guessed" step: unknown layers,
//! guessed groups and named fallbacks all stay visible, and a
//! human (or code) can correct an anchor or a slot depth before
//! the rig is used. Implemented on `serde_json::Value` in
//! meister's own tree — no code shared with the lumen crate.

#![forbid(unsafe_code)]

use serde_json::Value;
use sha2::{Digest, Sha256};

pub const FORMAT: &str = "lumen-autorig-report/1";
pub const VERTEX_CAP: u64 = 65_000;

fn err(msg: impl Into<String>) -> String {
    format!("AUTORIG-CORE: {}", msg.into())
}

/// Parse and validate a report document. Fail-closed: a wrong
/// format tag, an over-cap mesh, an out-of-range depth, or a
/// malformed strand is a named refusal, never a silent fix-up.
pub fn parse_report(text: &str) -> Result<Value, String> {
    let doc: Value =
        serde_json::from_str(text).map_err(|e| err(format!("report is not JSON: {e}")))?;
    validate(&doc)?;
    Ok(doc)
}

pub fn validate(doc: &Value) -> Result<(), String> {
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(err(format!("format must be {FORMAT}")));
    }
    let canvas = doc
        .get("canvas")
        .and_then(Value::as_array)
        .ok_or_else(|| err("canvas missing"))?;
    if canvas.len() != 2 || canvas.iter().any(|v| v.as_u64().is_none_or(|n| n == 0)) {
        return Err(err("canvas must be [width, height] with both > 0"));
    }
    if doc
        .get("total_vertices")
        .and_then(Value::as_u64)
        .is_none_or(|n| n > VERTEX_CAP)
    {
        return Err(err(format!(
            "total_vertices missing or over the {VERTEX_CAP} cap"
        )));
    }
    let classes = doc
        .get("classifications")
        .and_then(Value::as_array)
        .ok_or_else(|| err("classifications missing"))?;
    for c in classes {
        let depth = c
            .get("depth")
            .and_then(Value::as_f64)
            .ok_or_else(|| err("classification depth missing"))?;
        if !(0.0..=2.0).contains(&depth) {
            return Err(err(format!("classification depth {depth} outside [0, 2]")));
        }
        // Unknown layers must carry their warning: reported,
        // never silently placed — the surface refuses a report
        // that hides one.
        if c.get("slot").is_some_and(Value::is_null) && c.get("warning").is_none_or(Value::is_null)
        {
            return Err(err(
                "unknown layer without a warning: the report hides an unplaced layer",
            ));
        }
    }
    let strands = doc
        .get("strands")
        .and_then(Value::as_array)
        .ok_or_else(|| err("strands missing"))?;
    for s in strands {
        let path = s
            .get("path")
            .and_then(Value::as_array)
            .ok_or_else(|| err("strand path missing"))?;
        if path.len() < 2 || path.len() > 16 {
            return Err(err(format!(
                "strand path holds {} points, outside 2..=16",
                path.len()
            )));
        }
        let mut last = -1.0f64;
        for p in path {
            let u = p
                .get(2)
                .and_then(Value::as_f64)
                .ok_or_else(|| err("strand point lacks its along-parameter u"))?;
            if !(0.0..=1.0).contains(&u) || u < last {
                return Err(err(
                    "strand along-parameter must be monotonic within [0, 1]",
                ));
            }
            last = u;
        }
    }
    if doc
        .get("anchors")
        .and_then(|a| a.get("face_scale"))
        .and_then(Value::as_f64)
        .is_none_or(|s| s <= 0.0)
    {
        return Err(err("anchors.face_scale missing or not positive"));
    }
    Ok(())
}

/// Canonical serialisation + SHA-256 freeze hash.
pub fn freeze_hash(doc: &Value) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_string(doc).unwrap_or_default().as_bytes())
    )
}

/// The slot table as the report carries it: one row per
/// classification (slot, layer, depth, group, physics, fade,
/// split, warning).
pub fn slots(doc: &Value) -> Vec<Value> {
    doc.get("classifications")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// The measured anchors object.
pub fn anchors(doc: &Value) -> Option<Value> {
    doc.get("anchors").cloned()
}

/// The strand list.
pub fn strands(doc: &Value) -> Vec<Value> {
    doc.get("strands")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Point anchors editable by name: `face_centroid`,
/// `mouth_centroid`, `neck_pivot`, `body_pivot`,
/// `iris_L` / `iris_R`.
fn point_mut<'a>(doc: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    let anchors = doc.get_mut("anchors")?;
    match name {
        "face_centroid" | "mouth_centroid" | "neck_pivot" | "body_pivot" => anchors.get_mut(name),
        "iris_L" | "iris_R" => {
            let side = &name[5..];
            anchors
                .get_mut("eyes")?
                .as_array_mut()?
                .iter_mut()
                .find(|e| e.get("side").and_then(Value::as_str) == Some(side))?
                .get_mut("iris_centroid")
        }
        _ => None,
    }
}

/// Edit one point anchor. Refused (and mutates nothing) for an
/// unknown name or a non-finite / negative coordinate.
pub fn set_anchor(doc: &mut Value, name: &str, x: f64, y: f64) -> Result<(), String> {
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
        return Err(err("anchor coordinates must be finite and >= 0"));
    }
    let point =
        point_mut(doc, name).ok_or_else(|| err(format!("no editable anchor named '{name}'")))?;
    *point = serde_json::json!([x, y]);
    Ok(())
}

/// Edit one slot's depth prior everywhere the report carries it
/// (classifications and parts). Range-checked; refused edits
/// mutate nothing.
pub fn set_slot_depth(doc: &mut Value, slot: &str, depth: f64) -> Result<(), String> {
    if !(0.0..=2.0).contains(&depth) {
        return Err(err(format!("depth {depth} outside [0, 2]")));
    }
    let mut touched = 0usize;
    if let Some(classes) = doc.get_mut("classifications").and_then(Value::as_array_mut) {
        for c in classes.iter_mut() {
            if c.get("slot").and_then(Value::as_str) == Some(slot) {
                c["depth"] = serde_json::json!(depth);
                touched += 1;
            }
        }
    }
    if let Some(parts) = doc.get_mut("parts").and_then(Value::as_array_mut) {
        for p in parts.iter_mut() {
            if p.get("slot").and_then(Value::as_str) == Some(slot) {
                p["depth"] = serde_json::json!(depth);
            }
        }
    }
    if touched == 0 {
        return Err(err(format!("no classification carries slot '{slot}'")));
    }
    Ok(())
}
