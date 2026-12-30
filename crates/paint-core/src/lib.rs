//! paint-core: meister's inspection surface for `lumen-paint/1`
//! stroke specs. Specs are plain JSON values here: validate them
//! fail-closed, inspect them, and edit them with set-* operations
//! that refuse without mutating. The canonical form and freeze hash
//! match the lumen-paint/1 spec (SPEC.md in the lumen tree): JSON
//! value serialisation with sorted keys and shortest round-trip
//! floats, hashed with SHA-256.

pub use serde_json::Value;
use serde_json::{Map, json};
use sha2::{Digest, Sha256};

pub const FORMAT: &str = "lumen-paint/1";
pub const MAX_STEPS: u64 = 10_000_000;
pub const CUSTOM_TABLE_LEN: usize = 257;

#[derive(Debug, Clone, PartialEq)]
pub struct PaintCoreError(pub String);

impl std::fmt::Display for PaintCoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for PaintCoreError {}

type Result<T> = std::result::Result<T, PaintCoreError>;

fn err(code: &str, msg: &str) -> PaintCoreError {
    PaintCoreError(format!("{code}: {msg}"))
}

fn get<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key)
        .ok_or_else(|| err("PAINTCORE-SHAPE", &format!("missing field {key}")))
}

fn as_f64(v: &Value, field: &str) -> Result<f64> {
    v.as_f64().filter(|x| x.is_finite()).ok_or_else(|| {
        err(
            "PAINTCORE-SHAPE",
            &format!("{field} must be a finite number"),
        )
    })
}

fn in_range(v: f64, lo: f64, hi: f64, field: &str) -> Result<f64> {
    if (lo..=hi).contains(&v) {
        Ok(v)
    } else {
        Err(err(
            "PAINTCORE-RANGE",
            &format!("{field} value {v} outside [{lo}, {hi}]"),
        ))
    }
}

// ---- seeded hash (the spec's authoring rule, re-derived here) ----

fn hash01(seed: u64, salt: u64) -> f64 {
    let mut z = seed
        .wrapping_add(0u64.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(salt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

// ---- standard brushes as data rows (the spec's table) ----

// A data-row constructor: one argument per brush parameter field.
#[allow(clippy::too_many_arguments)]
fn brush_row(
    name: &str,
    weight: f64,
    scatter: f64,
    sharpness: f64,
    grain: f64,
    opacity: f64,
    spacing: f64,
    ty: &str,
    rotate: &str,
    marker_tip: f64,
) -> Value {
    json!({
        "name": name,
        "weight": weight,
        "scatter": scatter,
        "sharpness": sharpness,
        "grain": grain,
        "opacity": opacity,
        "spacing": spacing,
        "pressure": "bump",
        "type": ty,
        "rotate": rotate,
        "marker_tip": marker_tip,
    })
}

/// The 11 standard brushes as data rows in the brush parameter
/// space. Charcoal and spray carry the values named in the grill
/// record; the rest are estate-authored rows.
pub fn standard_brushes() -> Value {
    Value::Array(vec![
        brush_row("pen", 0.3, 0.0, 0.9, 0.1, 1.0, 0.08, "default", "none", 0.0),
        brush_row(
            "rotring", 0.2, 0.0, 1.0, 0.05, 1.0, 0.08, "default", "none", 0.0,
        ),
        brush_row("2B", 0.5, 0.3, 0.5, 0.6, 0.9, 0.05, "default", "none", 0.0),
        brush_row(
            "HB", 0.4, 0.2, 0.6, 0.45, 0.95, 0.05, "default", "none", 0.0,
        ),
        brush_row(
            "2H", 0.35, 0.15, 0.7, 0.35, 0.9, 0.05, "default", "none", 0.0,
        ),
        brush_row(
            "cpencil", 0.45, 0.4, 0.5, 0.5, 0.85, 0.05, "default", "none", 0.0,
        ),
        brush_row(
            "pastel", 0.9, 0.8, 0.3, 0.7, 0.8, 0.04, "custom", "random", 0.0,
        ),
        brush_row(
            "crayon", 0.7, 0.6, 0.35, 0.75, 0.85, 0.04, "default", "none", 0.0,
        ),
        brush_row(
            "charcoal", 0.35, 1.5, 0.25, 0.85, 0.9, 0.03, "default", "none", 0.0,
        ),
        brush_row("spray", 1.2, 6.0, 0.0, 0.3, 0.6, 0.5, "spray", "none", 0.0),
        brush_row(
            "marker", 1.0, 0.0, 0.8, 0.15, 0.85, 0.06, "marker", "none", 0.45,
        ),
    ])
}

pub fn standard_brush(name: &str) -> Option<Value> {
    standard_brushes()
        .as_array()?
        .iter()
        .find(|b| b.get("name").and_then(|n| n.as_str()) == Some(name))
        .cloned()
}

// ---- canonical form + freeze hash ----

/// Canonical bytes of a spec value (sorted keys, no whitespace).
pub fn canonical_bytes(spec: &Value) -> Vec<u8> {
    serde_json::to_vec(spec).unwrap_or_default()
}

/// SHA-256 freeze hash over the canonical bytes.
pub fn freeze_hash(spec: &Value) -> String {
    let mut h = Sha256::new();
    h.update(canonical_bytes(spec));
    format!("{:x}", h.finalize())
}

// ---- validation (fail-closed) ----

fn validate_brush(b: &Value) -> Result<()> {
    for f in [
        "weight",
        "scatter",
        "sharpness",
        "grain",
        "opacity",
        "spacing",
        "marker_tip",
    ] {
        as_f64(get(b, f)?, f)?;
    }
    let weight = as_f64(get(b, "weight")?, "weight")?;
    if weight <= 0.0 {
        return Err(err("PAINTCORE-RANGE", "brush weight must be > 0"));
    }
    let spacing = as_f64(get(b, "spacing")?, "spacing")?;
    if spacing <= 0.0 {
        return Err(err("PAINTCORE-RANGE", "brush spacing must be > 0"));
    }
    in_range(as_f64(get(b, "opacity")?, "opacity")?, 0.0, 1.0, "opacity")?;
    in_range(
        as_f64(get(b, "sharpness")?, "sharpness")?,
        0.0,
        1.0,
        "sharpness",
    )?;
    in_range(
        as_f64(get(b, "marker_tip")?, "marker_tip")?,
        0.0,
        1.0,
        "marker_tip",
    )?;
    match get(b, "type")?.as_str() {
        Some("default" | "marker" | "spray" | "custom" | "image") => {}
        other => {
            return Err(err(
                "PAINTCORE-RANGE",
                &format!("unknown brush type {other:?}"),
            ));
        }
    }
    match get(b, "rotate")?.as_str() {
        Some("none" | "random" | "natural") => {}
        other => {
            return Err(err(
                "PAINTCORE-RANGE",
                &format!("unknown rotate mode {other:?}"),
            ));
        }
    }
    match get(b, "pressure")?.as_str() {
        Some("bump" | "custom" | "linear") => {}
        other => {
            return Err(err(
                "PAINTCORE-RANGE",
                &format!("unknown pressure name {other:?}"),
            ));
        }
    }
    Ok(())
}

fn validate_pressure(p: &Value) -> Result<()> {
    match get(p, "model")?.as_str() {
        Some("bump") => {
            in_range(as_f64(get(p, "peak")?, "peak")?, 0.0, 1.0, "peak")?;
            let e = as_f64(get(p, "exponent")?, "exponent")?;
            if e <= 0.0 {
                return Err(err("PAINTCORE-RANGE", "bump exponent must be > 0"));
            }
            in_range(as_f64(get(p, "min")?, "min")?, 0.0, 2.0, "min")?;
            in_range(as_f64(get(p, "max")?, "max")?, 0.0, 2.0, "max")?;
        }
        Some("custom") => {
            let table = get(p, "table")?
                .as_array()
                .ok_or_else(|| err("PAINTCORE-SHAPE", "custom table must be an array"))?;
            if table.len() != CUSTOM_TABLE_LEN {
                return Err(err(
                    "PAINTCORE-RANGE",
                    &format!(
                        "custom pressure table must have {CUSTOM_TABLE_LEN} entries, got {}",
                        table.len()
                    ),
                ));
            }
            for v in table {
                let x = as_f64(v, "table entry")?;
                if !(0.0..=2.0).contains(&x) {
                    return Err(err(
                        "PAINTCORE-PRESSURE-CURVE",
                        &format!("custom pressure value {x} outside [0, 2]"),
                    ));
                }
            }
        }
        Some("linear") => {
            in_range(as_f64(get(p, "min")?, "min")?, 0.0, 2.0, "min")?;
            in_range(as_f64(get(p, "max")?, "max")?, 0.0, 2.0, "max")?;
        }
        other => {
            return Err(err(
                "PAINTCORE-RANGE",
                &format!("unknown pressure model {other:?}"),
            ));
        }
    }
    Ok(())
}

fn piece_length(piece: &Value) -> Result<f64> {
    match get(piece, "kind")?.as_str() {
        Some("line") => {
            let from = get(piece, "from")?;
            let to = get(piece, "to")?;
            let (fx, fy) = point(from)?;
            let (tx, ty) = point(to)?;
            Ok(((tx - fx).powi(2) + (ty - fy).powi(2)).sqrt())
        }
        Some("arc") => {
            let radius = as_f64(get(piece, "radius")?, "radius")?;
            if radius <= 0.0 {
                return Err(err("PAINTCORE-RANGE", "arc radius must be > 0"));
            }
            let sweep = as_f64(get(piece, "sweep")?, "sweep")?;
            point(get(piece, "center")?)?;
            as_f64(get(piece, "start")?, "start")?;
            Ok(sweep.abs() * radius)
        }
        other => Err(err(
            "PAINTCORE-RANGE",
            &format!("unknown piece kind {other:?}"),
        )),
    }
}

fn point(v: &Value) -> Result<(f64, f64)> {
    let a = v
        .as_array()
        .ok_or_else(|| err("PAINTCORE-SHAPE", "point must be [x, y]"))?;
    if a.len() != 2 {
        return Err(err("PAINTCORE-SHAPE", "point must have 2 coordinates"));
    }
    Ok((as_f64(&a[0], "x")?, as_f64(&a[1], "y")?))
}

fn validate_stroke(s: &Value) -> Result<()> {
    if get(s, "op")?.as_str() != Some("stroke") {
        return Err(err("PAINTCORE-SHAPE", "op must be \"stroke\""));
    }
    get(s, "seed")?
        .as_u64()
        .ok_or_else(|| err("PAINTCORE-SHAPE", "seed must be an unsigned integer"))?;
    let colour = get(s, "colour")?
        .as_array()
        .ok_or_else(|| err("PAINTCORE-SHAPE", "colour must be [r, g, b, a]"))?;
    if colour.len() != 4 || colour.iter().any(|c| c.as_u64().is_none_or(|v| v > 255)) {
        return Err(err("PAINTCORE-RANGE", "colour entries must be bytes"));
    }
    let brush = get(s, "brush")?;
    validate_brush(brush)?;
    validate_pressure(get(s, "pressure")?)?;
    let pieces = get(s, "pieces")?
        .as_array()
        .ok_or_else(|| err("PAINTCORE-SHAPE", "pieces must be an array"))?;
    // Step cap, checked at spec level like the lumen home.
    let spacing = as_f64(get(brush, "spacing")?, "spacing")?;
    let weight = as_f64(get(brush, "weight")?, "weight")?;
    let dist = spacing * weight * 10.0;
    let mut steps: u64 = 0;
    for piece in pieces {
        if let Some(p) = piece.get("pressure") {
            in_range(as_f64(p, "piece pressure")?, 0.0, 2.0, "piece pressure")?;
        }
        let len = piece_length(piece)?;
        if len > 0.0 {
            if dist <= 0.0 {
                return Err(err("PAINTCORE-STEP-CAP", "non-positive step distance"));
            }
            steps = steps.saturating_add((len / dist).round() as u64);
            if steps > MAX_STEPS {
                return Err(err(
                    "PAINTCORE-STEP-CAP",
                    &format!("{steps} steps exceeds cap {MAX_STEPS}"),
                ));
            }
        }
    }
    if let Some(env) = s.get("envelope") {
        let env = env
            .as_array()
            .ok_or_else(|| err("PAINTCORE-SHAPE", "envelope must be an array"))?;
        let mut prev = f64::NEG_INFINITY;
        for pt in env {
            let (t, v) = point(pt)?;
            in_range(t, 0.0, 1.0, "envelope t")?;
            in_range(v, 0.0, 2.0, "envelope value")?;
            if t < prev {
                return Err(err(
                    "PAINTCORE-RANGE",
                    "envelope points must be sorted by t",
                ));
            }
            prev = t;
        }
    }
    Ok(())
}

/// Validate a whole `lumen-paint/1` document, fail-closed.
pub fn validate(spec: &Value) -> Result<()> {
    if get(spec, "format")?.as_str() != Some(FORMAT) {
        return Err(err("PAINTCORE-FORMAT", &format!("format must be {FORMAT}")));
    }
    let canvas = get(spec, "canvas")?;
    for f in ["width", "height"] {
        let v = get(canvas, f)?
            .as_u64()
            .ok_or_else(|| err("PAINTCORE-SHAPE", &format!("canvas {f} must be an integer")))?;
        if !(1..=8192).contains(&v) {
            return Err(err(
                "PAINTCORE-RANGE",
                &format!("canvas {f} must be in 1..=8192"),
            ));
        }
    }
    let ops = get(spec, "ops")?
        .as_array()
        .ok_or_else(|| err("PAINTCORE-SHAPE", "ops must be an array"))?;
    for op in ops {
        validate_stroke(op)?;
    }
    Ok(())
}

/// A short inspection summary of a valid spec.
pub fn dump(spec: &Value) -> Result<Value> {
    validate(spec)?;
    let ops = spec["ops"].as_array().unwrap();
    let mut summaries = Vec::new();
    for op in ops {
        let pieces = op["pieces"].as_array().unwrap();
        let mut total = 0.0f64;
        for p in pieces {
            total += piece_length(p)?;
        }
        summaries.push(json!({
            "brush": op["brush"]["name"],
            "type": op["brush"]["type"],
            "seed": op["seed"],
            "pieces": pieces.len(),
            "total_length": total,
            "pressure_model": op["pressure"]["model"],
        }));
    }
    Ok(json!({
        "format": FORMAT,
        "canvas": spec["canvas"],
        "ops": summaries,
        "freeze_hash": freeze_hash(spec),
    }))
}

// ---- authoring + edits ----

/// Build the one-stroke op-log for a line stroke, using the spec's
/// seed authoring rule for the bump pressure model. This is the
/// by-hand authoring route; its canonical bytes match the lumen
/// code route for the same inputs (dual-usability gate).
pub fn build_spec(
    brush_name: &str,
    seed: u64,
    colour: [u8; 4],
    from: [f64; 2],
    to: [f64; 2],
    canvas: [u32; 2],
) -> Result<Value> {
    let brush = standard_brush(brush_name).ok_or_else(|| {
        err(
            "PAINTCORE-RANGE",
            &format!("unknown standard brush: {brush_name}"),
        )
    })?;
    let peak = 0.2 + 0.6 * hash01(seed, 101);
    let exponent = 2.0 * (3.0 + 0.5 * hash01(seed, 102));
    let spec = json!({
        "format": FORMAT,
        "canvas": { "width": canvas[0], "height": canvas[1] },
        "ops": [{
            "op": "stroke",
            "seed": seed,
            "colour": colour,
            "brush": brush,
            "pressure": { "model": "bump", "peak": peak, "exponent": exponent, "min": 0.25, "max": 1.0 },
            "pieces": [{ "kind": "line", "from": from, "to": to, "pressure": 1.0 }],
            "envelope": [],
        }],
    });
    validate(&spec)?;
    Ok(spec)
}

fn stroke_mut(spec: &mut Value, op_idx: usize) -> Result<&mut Map<String, Value>> {
    spec.get_mut("ops")
        .and_then(|o| o.as_array_mut())
        .and_then(|ops| ops.get_mut(op_idx))
        .and_then(|op| op.as_object_mut())
        .ok_or_else(|| {
            err(
                "PAINTCORE-SHAPE",
                &format!("no stroke op at index {op_idx}"),
            )
        })
}

/// Edit one stroke's brush field. The edit is applied to a clone and
/// validated; a refused edit returns an error and the input spec is
/// never touched.
fn edit_brush(spec: &Value, op_idx: usize, field: &str, value: Value) -> Result<Value> {
    let mut next = spec.clone();
    {
        let stroke = stroke_mut(&mut next, op_idx)?;
        let brush = stroke
            .get_mut("brush")
            .and_then(|b| b.as_object_mut())
            .ok_or_else(|| err("PAINTCORE-SHAPE", "stroke has no brush object"))?;
        brush.insert(field.to_string(), value);
    }
    validate(&next)?;
    Ok(next)
}

pub fn set_weight(spec: &Value, op_idx: usize, weight: f64) -> Result<Value> {
    if !weight.is_finite() || weight <= 0.0 {
        return Err(err("PAINTCORE-RANGE", "weight must be finite and > 0"));
    }
    edit_brush(spec, op_idx, "weight", json!(weight))
}

pub fn set_opacity(spec: &Value, op_idx: usize, opacity: f64) -> Result<Value> {
    in_range(opacity, 0.0, 1.0, "opacity")?;
    edit_brush(spec, op_idx, "opacity", json!(opacity))
}

pub fn set_seed(spec: &Value, op_idx: usize, seed: u64) -> Result<Value> {
    let mut next = spec.clone();
    {
        let stroke = stroke_mut(&mut next, op_idx)?;
        stroke.insert("seed".to_string(), json!(seed));
    }
    validate(&next)?;
    Ok(next)
}

pub fn set_peak(spec: &Value, op_idx: usize, peak: f64) -> Result<Value> {
    in_range(peak, 0.0, 1.0, "peak")?;
    let mut next = spec.clone();
    {
        let stroke = stroke_mut(&mut next, op_idx)?;
        let pressure = stroke
            .get_mut("pressure")
            .and_then(|p| p.as_object_mut())
            .ok_or_else(|| err("PAINTCORE-SHAPE", "stroke has no pressure object"))?;
        if pressure.get("model").and_then(|m| m.as_str()) != Some("bump") {
            return Err(err(
                "PAINTCORE-RANGE",
                "set-peak applies to bump pressure models only",
            ));
        }
        pressure.insert("peak".to_string(), json!(peak));
    }
    validate(&next)?;
    Ok(next)
}
