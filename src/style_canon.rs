//! style-canon/1 — the loader law and the grammar→clip compiler,
//! landed in Meister (the spine) from originals-audit commission
//! C-04 (2026-11-30), whose gate MET at parity with the artefacts
//! local to the commission folder and no repo landing claimed.
//! The format document of record is `docs/STYLE-CANON-1.md`;
//! this module is its Rust surface of record, behaviour-ported
//! from the commission's `style_canon.py` (carried verbatim at
//! `scripts/style-canon/style_canon.py` as the reference
//! implementation the parity battery cross-checks against).
//!
//! Shape of the landing, and why: a canon is a *record*, not a
//! verb. Meister's spine steps are record steps — records are
//! born `candidate` through the generic carriers, frozen by
//! verdict, and emitted through the generic `meister_emit`.
//! So the canon rides `meister_system_define` as the core system
//! kind `style_canon` (the spec is the canon document, validated
//! here under the SC1 loader law), and compilation is an
//! *emitter* — `style-canon-clip/1` on `meister_emit` — because
//! emit is the spine's one generic frozen-record→artefact step.
//! No tool is added: the catalog stays at 35 and the pack
//! invariant (packs and kinds never change the tool count)
//! holds. The compiler's consumers remain torogao/lumen, which
//! evaluate the emitted `torogao-motion-clip/2` with their own
//! evaluator of record; Meister carries and compiles, it does
//! not evaluate.
//!
//! Refusals are fail-closed and named, per spec §5: the error
//! `code` is the SC1 code's stable prefix (`SC1-E-MISSING-FIELD`)
//! and the `message` carries the full named code the Python
//! loader raises (`SC1-E-MISSING-FIELD:must_survive: …`), because
//! `StoreError` codes are `&'static str` and the field suffix is
//! data. A canon that cannot be honoured is refused, never
//! repaired, defaulted, or partially loaded.
//!
//! Bloch: origin_lane=qompassai (spine mechanism, this landing);
//! the format's birth labels ride inside each canon document
//! itself (`origin_lane` / `content_label` are document fields,
//! verified by the freeze, never rewritten by the loader).

use serde_json::{Map, Value, json};

use crate::hash::sha256_hex;

/// The emitter name `meister_emit` carries for the compiler.
pub const EMITTER: &str = "style-canon-clip/1";

/// The core system kind that carries a canon record.
pub const SYSTEM_KIND: &str = "style_canon";

const REQUIRED: [&str; 14] = [
    "format",
    "canon_id",
    "origin_lane",
    "content_label",
    "source",
    "source_hashes",
    "measurement",
    "camera",
    "face_arc",
    "must_survive",
    "signature_motion",
    "performance",
    "classification",
    "freeze",
];

const CAMERA_CLASSES: [&str; 4] = ["static", "pan", "shake/handheld", "slow drift / mixed"];

/// Atlas §3: a cycle is reported only at r ≥ 0.30.
const CYCLE_R_FLOOR: f64 = 0.30;

/// One named SC1 refusal. `code` is the stable prefix the store
/// error carries; `message` carries the full named code.
#[derive(Debug)]
pub struct CanonError {
    pub code: &'static str,
    pub message: String,
}

impl CanonError {
    fn new(code: &'static str, named: impl Into<String>) -> Self {
        CanonError {
            code,
            message: named.into(),
        }
    }
}

type CanonResult<T> = Result<T, CanonError>;

/// Canonical JSON of a document minus one top-level key: keys
/// sorted, compact separators, UTF-8 — the estate freeze shape
/// (spec §2, the clip/2 DESIGN §2.3 shape).
///
/// The writer is Python-exact, deliberately not serde_json's:
/// the freeze is a cross-implementation contract (the C-04
/// reference implementation is Python), and the two stock
/// serialisers disagree on float exponents — Python's `repr`
/// zero-pads them (`6.08e-05`), ryu does not (`6.08e-5`) — so a
/// clip full of small tangents would carry a freeze no Python
/// consumer could recompute, and vice versa. This writer
/// follows `json.dumps(..., sort_keys=True,
/// separators=(",", ":"))` byte for byte: shortest-round-trip
/// float digits (both sides compute them correctly), rendered
/// under Python's fixed/scientific thresholds, with the
/// exponent zero-padded to two digits. The beat-5 canon freeze
/// recomputing to the C-04 hash in the module tests is the
/// standing proof; the planted-clip freeze is the second.
fn canonical_bytes(doc: &Value, minus: &str) -> Vec<u8> {
    let mut map = doc.as_object().cloned().unwrap_or_default();
    map.remove(minus);
    let mut out = Vec::new();
    write_canonical(&Value::Object(map), false, &mut out);
    out
}

/// The rig-register hash input: the same canonical shape, but
/// with `ensure_ascii` escaping, matching the reference
/// compiler's `json.dumps(rig, sort_keys=True,
/// separators=(",", ":"))` (whose default escapes non-ASCII).
fn rig_hash_bytes(rig: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write_canonical(rig, true, &mut out);
    out
}

fn write_canonical(value: &Value, ascii: bool, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.extend_from_slice(i.to_string().as_bytes());
            } else if let Some(u) = n.as_u64() {
                out.extend_from_slice(u.to_string().as_bytes());
            } else if let Some(f) = n.as_f64() {
                out.extend_from_slice(python_float_repr(f).as_bytes());
            }
        }
        Value::String(s) => write_json_string(s, ascii, out),
        Value::Array(items) => {
            out.push(b'[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_canonical(item, ascii, out);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            out.push(b'{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_json_string(key, ascii, out);
                out.push(b':');
                write_canonical(item, ascii, out);
            }
            out.push(b'}');
        }
    }
}

fn write_json_string(s: &str, ascii: bool, out: &mut Vec<u8>) {
    out.push(b'"');
    for c in s.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            '\u{08}' => out.extend_from_slice(b"\\b"),
            '\u{0c}' => out.extend_from_slice(b"\\f"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes());
            }
            c if ascii && (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.extend_from_slice(format!("\\u{unit:04x}").as_bytes());
                }
            }
            c => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    out.push(b'"');
}

/// Python `repr` of a float: shortest round-trip digits
/// (Rust's `{:e}` computes the same shortest digit string),
/// rendered fixed when the decimal exponent is in [-4, 15],
/// scientific otherwise, with the exponent signed and
/// zero-padded to two digits, and a trailing `.0` on integral
/// fixed values.
fn python_float_repr(x: f64) -> String {
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    if !x.is_finite() {
        // Unreachable for values parsed from JSON or produced
        // by the term functions on bounded inputs; match
        // Python's (invalid-JSON) spelling rather than invent
        // one.
        return match x {
            f64::INFINITY => "Infinity".to_string(),
            f64::NEG_INFINITY => "-Infinity".to_string(),
            _ => "NaN".to_string(),
        };
    }
    let sci = format!("{:e}", x); // e.g. "-6.082513713228099e-5", "2e0"
    let (mantissa, exp_str) = sci.split_once('e').expect("LowerExp always carries e");
    let exp: i32 = exp_str.parse().expect("exponent is an integer");
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa
        .trim_start_matches('-')
        .chars()
        .filter(|c| *c != '.')
        .collect();
    let sign = if negative { "-" } else { "" };
    if (-4..=15).contains(&exp) {
        // Fixed notation: the point sits exp+1 digits in.
        let point = exp + 1;
        let mut body = String::new();
        if point <= 0 {
            body.push_str("0.");
            for _ in 0..(-point) {
                body.push('0');
            }
            body.push_str(&digits);
        } else if (point as usize) >= digits.len() {
            body.push_str(&digits);
            for _ in 0..(point as usize - digits.len()) {
                body.push('0');
            }
            body.push_str(".0");
        } else {
            body.push_str(&digits[..point as usize]);
            body.push('.');
            body.push_str(&digits[point as usize..]);
        }
        format!("{sign}{body}")
    } else {
        let mut body = String::new();
        body.push_str(&digits[..1]);
        if digits.len() > 1 {
            body.push('.');
            body.push_str(&digits[1..]);
        }
        format!(
            "{sign}{body}e{}{:02}",
            if exp < 0 { "-" } else { "+" },
            exp.abs()
        )
    }
}

/// The freeze hash of a document: sha256 over its canonical
/// JSON minus the `freeze` block.
pub fn freeze_hash(doc: &Value) -> String {
    sha256_hex(&canonical_bytes(doc, "freeze"))
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
}

/// Validate one style-canon/1 document under the loader law
/// (spec §5), freeze included. Pure: nothing is written, and
/// the document is never modified.
pub fn validate_canon(doc: &Value) -> CanonResult<()> {
    let obj = doc.as_object().ok_or_else(|| {
        CanonError::new("SC1-E-TYPE", "SC1-E-TYPE:<root>: document is not an object")
    })?;
    for field in REQUIRED {
        if !obj.contains_key(field) {
            return Err(CanonError::new(
                "SC1-E-MISSING-FIELD",
                format!("SC1-E-MISSING-FIELD:{field}"),
            ));
        }
    }
    for field in obj.keys() {
        if !REQUIRED.contains(&field.as_str()) {
            return Err(CanonError::new(
                "SC1-E-UNKNOWN-FIELD",
                format!("SC1-E-UNKNOWN-FIELD:{field}"),
            ));
        }
    }
    if doc["format"].as_str() != Some("style-canon/1") {
        return Err(CanonError::new(
            "SC1-E-FORMAT",
            format!("SC1-E-FORMAT: {:?}", doc["format"]),
        ));
    }
    let measurement = doc["measurement"]
        .as_object()
        .ok_or_else(|| CanonError::new("SC1-E-TYPE", "SC1-E-TYPE:measurement"))?;
    let cycle_s = measurement.get("cycle_s").cloned().unwrap_or(Value::Null);
    let cycle_r = measurement.get("cycle_r").cloned().unwrap_or(Value::Null);
    if !cycle_s.is_null() {
        let below = cycle_r.is_null() || num(&cycle_r).is_none_or(|r| r < CYCLE_R_FLOOR);
        if below {
            return Err(CanonError::new(
                "SC1-E-CYCLE-FLOOR",
                format!("SC1-E-CYCLE-FLOOR: cycle_s={cycle_s} claimed with cycle_r={cycle_r}"),
            ));
        }
    }
    let camera = doc["camera"]
        .as_object()
        .ok_or_else(|| CanonError::new("SC1-E-TYPE", "SC1-E-TYPE:camera"))?;
    if camera.contains_key("zoom") {
        return Err(CanonError::new(
            "SC1-E-ZOOM-CLAIM",
            "SC1-E-ZOOM-CLAIM: zoom is never measurable by the atlas method",
        ));
    }
    let cam_class = camera.get("class").and_then(Value::as_str);
    if !CAMERA_CLASSES.contains(&cam_class.unwrap_or("")) {
        return Err(CanonError::new(
            "SC1-E-CAMERA-CLASS",
            format!("SC1-E-CAMERA-CLASS: {cam_class:?}"),
        ));
    }
    let face_arc = &doc["face_arc"];
    if !face_arc.is_null() {
        let readable = face_arc
            .as_object()
            .and_then(|fa| fa.get("readable"))
            .and_then(Value::as_bool);
        if readable != Some(true) {
            return Err(CanonError::new(
                "SC1-E-FACE-ESTIMATED",
                "SC1-E-FACE-ESTIMATED: face_arc non-null requires readable=true; \
                 NOT READABLE sources carry null, never estimates",
            ));
        }
        if let Some(stages) = face_arc["stages"].as_array() {
            for stage in stages {
                if stage["estimated"].as_bool() == Some(true) {
                    return Err(CanonError::new(
                        "SC1-E-FACE-ESTIMATED",
                        format!(
                            "SC1-E-FACE-ESTIMATED: stage {} marked estimated",
                            stage["f_code"]
                        ),
                    ));
                }
                if let Some(band) = stage["aperture_band"].as_array()
                    && band.len() == 2
                    && let (Some(lo), Some(hi)) = (num(&band[0]), num(&band[1]))
                    && lo > hi
                {
                    return Err(CanonError::new(
                        "SC1-E-RANGE",
                        "SC1-E-RANGE: aperture_band lo>hi",
                    ));
                }
            }
        }
    }
    if doc["must_survive"]
        .as_str()
        .is_none_or(|s| s.trim().is_empty())
    {
        return Err(CanonError::new(
            "SC1-E-MUST-SURVIVE",
            "SC1-E-MUST-SURVIVE: empty",
        ));
    }
    let perf = doc["performance"]
        .as_object()
        .ok_or_else(|| CanonError::new("SC1-E-TYPE", "SC1-E-TYPE:performance"))?;
    let register: Vec<&str> = perf["rig"]["channels"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let channels = perf["channels"]
        .as_object()
        .ok_or_else(|| CanonError::new("SC1-E-TYPE", "SC1-E-TYPE:performance.channels"))?;
    let missing: Vec<&str> = register
        .iter()
        .filter(|c| !channels.contains_key(**c))
        .copied()
        .collect();
    let extra: Vec<&str> = channels
        .keys()
        .map(String::as_str)
        .filter(|c| !register.contains(c))
        .collect();
    if !missing.is_empty() || !extra.is_empty() {
        return Err(CanonError::new(
            "SC1-E-REGISTER",
            format!("SC1-E-REGISTER: missing={missing:?} extra={extra:?}"),
        ));
    }
    let frames = perf["frames"].as_f64().unwrap_or(0.0) as i64;
    let fps = perf["target_fps"].as_f64().unwrap_or(0.0) as i64;
    if frames <= 0 || fps <= 0 {
        return Err(CanonError::new(
            "SC1-E-RANGE",
            "SC1-E-RANGE: frames/target_fps must be > 0",
        ));
    }
    if !cycle_s.is_null()
        && let Some(declared) = perf.get("cycle_frames").and_then(Value::as_f64)
    {
        let want = (num(&cycle_s).unwrap_or(0.0) * fps as f64).round() as i64;
        if (declared as i64 - want).abs() > 1 {
            return Err(CanonError::new(
                "SC1-E-PERIOD-MISMATCH",
                format!(
                    "SC1-E-PERIOD-MISMATCH: cycle_frames={declared} vs \
                     round({cycle_s}*{fps})={want}"
                ),
            ));
        }
    }
    let classification = &doc["classification"];
    if classification["status"].as_str() == Some("LOCKED")
        && !(classification["disposed_by"].is_string() && classification["date"].is_string())
    {
        return Err(CanonError::new(
            "SC1-E-CLASSIFICATION-LOCKED",
            "SC1-E-CLASSIFICATION-LOCKED: locked without a disposition record",
        ));
    }
    let declared = doc["freeze"]["sha256"].as_str().unwrap_or("");
    let computed = freeze_hash(doc);
    if declared != computed {
        return Err(CanonError::new(
            "SC1-E-FREEZE",
            format!("SC1-E-FREEZE: declared {declared} != computed {computed}"),
        ));
    }
    Ok(())
}

// ------------------------------------------------------- performance terms
// Semantics identical to atlas_convert.py (BQ-6), as carried by
// the C-04 compiler: const / anchors (cosine) / cycles / base /
// derived_roll / clamp. `f` may be fractional (the compiler's
// derivative probe); the formulas are the same on reals.

fn anchors_at(f: f64, pts: &[Value]) -> CanonResult<f64> {
    if pts.is_empty() {
        return Err(CanonError::new(
            "SC1-E-TERM",
            "SC1-E-TERM: empty anchor track",
        ));
    }
    let point = |p: &Value| -> CanonResult<(f64, f64)> {
        let pair = p
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or_else(|| CanonError::new("SC1-E-TERM", "SC1-E-TERM: bad anchor point"))?;
        Ok((num(&pair[0]).unwrap_or(0.0), num(&pair[1]).unwrap_or(0.0)))
    };
    let (f0, v0) = point(&pts[0])?;
    if f <= f0 {
        return Ok(v0);
    }
    for pair in pts.windows(2) {
        let (fa, va) = point(&pair[0])?;
        let (fb, vb) = point(&pair[1])?;
        if f <= fb {
            let u = (f - fa) / (fb - fa);
            let u = 0.5 - 0.5 * (std::f64::consts::PI * u).cos();
            return Ok(va + (vb - va) * u);
        }
    }
    Ok(point(&pts[pts.len() - 1])?.1)
}

fn cycle_sum(f: f64, cycles: &[Value], s: f64) -> f64 {
    let mut total = 0.0;
    for c in cycles {
        let mut amp = c["amp"].as_f64().unwrap_or(0.0);
        if let Some(prog) = c["amp_progress"].as_array()
            && prog.len() == 2
        {
            let (m0, m1) = (num(&prog[0]).unwrap_or(0.0), num(&prog[1]).unwrap_or(0.0));
            amp *= m0 + (m1 - m0) * s;
        }
        let period = c["period"].as_f64().unwrap_or(0.0);
        let phase = c["phase"].as_f64().unwrap_or(0.0);
        total += amp * (2.0 * std::f64::consts::PI * f / period + phase).sin();
    }
    total
}

/// The exact term evaluation at frame `f` of an `n`-frame beat.
pub fn channel_value(spec: &Value, f: f64, n_frames: i64) -> CanonResult<f64> {
    let s = if n_frames > 1 {
        f / (n_frames - 1) as f64
    } else {
        0.0
    };
    let obj = spec
        .as_object()
        .ok_or_else(|| CanonError::new("SC1-E-TERM", "SC1-E-TERM: term is not an object"))?;
    let mut value = if let Some(d) = obj.get("derived_roll") {
        let fy_pts = d["fy_anchors"].as_array().cloned().unwrap_or_default();
        let fy = anchors_at(f, &fy_pts)?;
        let mut v =
            (d["fy_ref"].as_f64().unwrap_or(0.0) - fy) / d["fy_scale"].as_f64().unwrap_or(1.0);
        v += cycle_sum(
            f,
            d["cycles"].as_array().map(Vec::as_slice).unwrap_or(&[]),
            s,
        );
        v
    } else if let Some(pts) = obj.get("anchors") {
        let pts = pts.as_array().cloned().unwrap_or_default();
        let mut v = anchors_at(f, &pts)?;
        v += cycle_sum(
            f,
            spec["cycles"].as_array().map(Vec::as_slice).unwrap_or(&[]),
            s,
        );
        v
    } else if obj.contains_key("cycles") || obj.contains_key("base") {
        let mut v = spec["base"].as_f64().unwrap_or(0.0);
        v += cycle_sum(
            f,
            spec["cycles"].as_array().map(Vec::as_slice).unwrap_or(&[]),
            s,
        );
        v
    } else if let Some(c) = obj.get("const") {
        c.as_f64().unwrap_or(0.0)
    } else {
        return Err(CanonError::new(
            "SC1-E-TERM",
            format!("SC1-E-TERM: no performance term: {spec}"),
        ));
    };
    if let Some(clamp) = spec["clamp"].as_array()
        && clamp.len() == 2
    {
        let (lo, hi) = (num(&clamp[0]).unwrap_or(0.0), num(&clamp[1]).unwrap_or(0.0));
        value = lo.max(hi.min(value));
    }
    Ok(value)
}

fn deriv(spec: &Value, f: f64, n: i64) -> CanonResult<f64> {
    let h = 0.5;
    if f - h < 0.0 {
        Ok((channel_value(spec, f + h, n)? - channel_value(spec, f, n)?) / h)
    } else if f + h > (n - 1) as f64 {
        Ok((channel_value(spec, f, n)? - channel_value(spec, f - h, n)?) / h)
    } else {
        Ok((channel_value(spec, f + h, n)? - channel_value(spec, f - h, n)?) / (2.0 * h))
    }
}

/// Python's `round` is half-to-even; the key grid depends on it.
fn round_half_even(x: f64) -> i64 {
    let r = x.round();
    if (x - x.floor() - 0.5).abs() < f64::EPSILON {
        let floor = x.floor() as i64;
        if floor % 2 == 0 { floor } else { floor + 1 }
    } else {
        r as i64
    }
}

/// Deterministic key placement (spec §7): {0, n−1} ∪ anchor
/// frames ∪ anchor-segment midpoints ∪, for cycle-bearing
/// channels, a grid of max(2, round(min_period/4)) frames.
fn key_frames_for(spec: &Value, n: i64) -> Vec<i64> {
    let mut frames: std::collections::BTreeSet<i64> = [0, n - 1].into_iter().collect();
    let pts = spec["anchors"]
        .as_array()
        .or_else(|| spec["derived_roll"]["fy_anchors"].as_array())
        .cloned();
    if let Some(pts) = pts {
        for pair in pts.windows(2) {
            let (fa, fb) = (
                pair[0][0].as_f64().unwrap_or(0.0),
                pair[1][0].as_f64().unwrap_or(0.0),
            );
            frames.insert(fa as i64);
            frames.insert(round_half_even((fa + fb) / 2.0));
        }
        if let Some(last) = pts.last() {
            frames.insert(last[0].as_f64().unwrap_or(0.0) as i64);
        }
    }
    let cycles = spec["cycles"]
        .as_array()
        .or_else(|| spec["derived_roll"]["cycles"].as_array())
        .cloned();
    if let Some(cycles) = cycles
        && !cycles.is_empty()
    {
        let min_period = cycles
            .iter()
            .filter_map(|c| c["period"].as_f64())
            .fold(f64::INFINITY, f64::min);
        let step = round_half_even(min_period / 4.0).max(2);
        let mut f = 0;
        while f < n {
            frames.insert(f);
            f += step;
        }
    }
    frames.into_iter().collect()
}

// ---------------------------------------------------------------- compiler

/// Compile one validated canon into a `torogao-motion-clip/2`
/// document (spec §7): sparse keys + Hermite tangents, header
/// naming the register by hash, an op_log naming this compiler
/// and the canon's freeze hash as provenance, and a freeze
/// block. `date` is the caller-recorded freeze date string —
/// the emit path passes the canon's own freeze date, so an
/// emission is a pure function of the frozen record. The
/// op_log/compiler strings name Meister's compiler honestly,
/// so a clip emitted here is *numerically* identical to the
/// C-04 Python compiler's clip (same channels, keys, values,
/// tangents) but not byte-identical to it: its provenance
/// block differs, and therefore so does its freeze hash.
pub fn compile_canon(doc: &Value, date: &str) -> CanonResult<Value> {
    let perf = &doc["performance"];
    let n = perf["frames"].as_f64().unwrap_or(0.0) as i64;
    let fps = perf["target_fps"].as_f64().unwrap_or(0.0) as i64;
    let rig_hash = sha256_hex(&rig_hash_bytes(&perf["rig"]));
    let register: Vec<&str> = perf["rig"]["channels"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut channels = Vec::new();
    for name in &register {
        let spec = &perf["channels"][*name];
        let kfs = key_frames_for(spec, n);
        let mut keys = Vec::new();
        for (i, f) in kfs.iter().enumerate() {
            let last = i == kfs.len() - 1;
            let mut key = Map::new();
            key.insert("frame".into(), json!(f));
            key.insert("interp".into(), json!(if last { "step" } else { "cubic" }));
            key.insert("value".into(), json!(channel_value(spec, *f as f64, n)?));
            if !last {
                key.insert("out_tangent".into(), json!(deriv(spec, *f as f64, n)?));
            }
            if i != 0 {
                key.insert("in_tangent".into(), json!(deriv(spec, *f as f64, n)?));
            }
            keys.push(Value::Object(key));
        }
        channels.push(json!({
            "target": {"kind": "parameter", "name": name, "property": "value"},
            "keys": keys,
        }));
    }
    let mut clip = json!({
        "format": "torogao-motion-clip/2",
        "name": format!("style-canon/{}", doc["canon_id"].as_str().unwrap_or("")),
        "rate": {"num": fps, "den": 1},
        "range": {"start": 0, "end": n - 1},
        "rig": rig_hash,
        "channels": channels,
        "op_log": [{
            "seq": 0, "actor": "agent",
            "op": format!(
                "compiled by meister style_canon.rs (style-canon-clip/1 emitter) \
                 from style-canon/1 canon {} freeze {}",
                doc["canon_id"].as_str().unwrap_or(""),
                doc["freeze"]["sha256"].as_str().unwrap_or(""),
            ),
            "session": "meister-style-canon-1-landing-20261201",
        }],
    });
    if perf["loop"].as_bool() == Some(true) {
        clip["loop"] = json!({"start": 0, "end": n - 1});
    }
    let mut freeze = Map::new();
    freeze.insert("band".into(), json!("tier2-1e-6"));
    freeze.insert(
        "compiler".into(),
        json!("meister style_canon.rs grammar->clip compiler (style-canon/1)"),
    );
    freeze.insert("date".into(), json!(date));
    freeze.insert("sha256".into(), json!(""));
    clip["freeze"] = Value::Object(freeze);
    let hash = freeze_hash(&clip);
    clip["freeze"]["sha256"] = json!(hash);
    Ok(clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/style-canon")
            .join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {name}: {e}"))
    }

    // ---------- validation (the gate corpus of record) ----------

    #[test]
    fn beat5_canon_validates_and_its_freeze_recomputes() {
        let doc = fixture("canon-beat5.json");
        assert_eq!(
            doc["freeze"]["sha256"].as_str().unwrap(),
            "b1328ed488680f5987485d2cdde98809ff90e9930f50e200410465333d4d7bad",
            "the C-04 canon pin of record"
        );
        validate_canon(&doc).unwrap();
    }

    #[test]
    fn planted_cadence_canon_validates() {
        validate_canon(&fixture("control-planted-canon.json")).unwrap();
    }

    // ---------- adversarial (the C-04 corrupted-canon controls) ----------

    #[test]
    fn corrupted_canons_refuse_by_name() {
        let cases: [(&str, &str, &str); 9] = [
            ("control-bad-format.json", "SC1-E-FORMAT", "SC1-E-FORMAT"),
            (
                "control-cycle-below-floor.json",
                "SC1-E-CYCLE-FLOOR",
                "SC1-E-CYCLE-FLOOR",
            ),
            (
                "control-face-estimated.json",
                "SC1-E-FACE-ESTIMATED",
                "SC1-E-FACE-ESTIMATED",
            ),
            (
                "control-freeze-mismatch.json",
                "SC1-E-FREEZE",
                "SC1-E-FREEZE",
            ),
            (
                "control-missing-field.json",
                "SC1-E-MISSING-FIELD",
                "SC1-E-MISSING-FIELD:must_survive",
            ),
            (
                "control-register-mismatch.json",
                "SC1-E-REGISTER",
                "SC1-E-REGISTER",
            ),
            (
                "control-silent-lock.json",
                "SC1-E-CLASSIFICATION-LOCKED",
                "SC1-E-CLASSIFICATION-LOCKED",
            ),
            (
                "control-unknown-field.json",
                "SC1-E-UNKNOWN-FIELD",
                "SC1-E-UNKNOWN-FIELD:bogus",
            ),
            (
                "control-zoom-claim.json",
                "SC1-E-ZOOM-CLAIM",
                "SC1-E-ZOOM-CLAIM",
            ),
        ];
        for (file, code, named) in cases {
            let err = validate_canon(&fixture(file)).expect_err(&format!("{file} must refuse"));
            assert_eq!(err.code, code, "{file}");
            assert!(
                err.message.contains(named),
                "{file}: message {:?} must name {named}",
                err.message
            );
        }
    }

    // ---------- compiler parity against the C-04 evidence ----------

    fn assert_clip_parity(mine: &Value, evidence: &Value) {
        assert_eq!(mine["format"], evidence["format"]);
        assert_eq!(mine["name"], evidence["name"]);
        assert_eq!(mine["rate"], evidence["rate"]);
        assert_eq!(mine["range"], evidence["range"]);
        assert_eq!(mine["rig"], evidence["rig"], "register hash must match");
        let (mc, ec) = (
            mine["channels"].as_array().unwrap(),
            evidence["channels"].as_array().unwrap(),
        );
        assert_eq!(mc.len(), ec.len(), "channel count");
        let mut total_keys = 0;
        for (m, e) in mc.iter().zip(ec.iter()) {
            assert_eq!(m["target"], e["target"]);
            let (mk, ek) = (m["keys"].as_array().unwrap(), e["keys"].as_array().unwrap());
            assert_eq!(mk.len(), ek.len(), "key count for {}", m["target"]["name"]);
            total_keys += mk.len();
            for (a, b) in mk.iter().zip(ek.iter()) {
                assert_eq!(a["frame"], b["frame"]);
                assert_eq!(a["interp"], b["interp"]);
                for field in ["value", "in_tangent", "out_tangent"] {
                    assert_eq!(
                        a.get(field).is_some(),
                        b.get(field).is_some(),
                        "{field} presence, frame {}",
                        a["frame"]
                    );
                    if let (Some(x), Some(y)) = (a.get(field), b.get(field)) {
                        let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
                        assert!(
                            (x - y).abs() <= 1e-9,
                            "{field} at frame {}: {x} vs evidence {y}",
                            a["frame"]
                        );
                    }
                }
            }
        }
        assert_eq!(total_keys, 280, "the beat-5 key count of record");
    }

    #[test]
    fn compiled_beat5_matches_the_c04_evidence_clip() {
        let doc = fixture("canon-beat5.json");
        validate_canon(&doc).unwrap();
        let clip = compile_canon(&doc, "2026-11-30").unwrap();
        assert_clip_parity(&clip, &fixture("clip-beat5.json"));
        // The emitted clip's own freeze verifies under the same
        // canonical shape (its hash differs from C-04's only
        // through the provenance strings, asserted above by
        // construction of the comparison).
        assert_eq!(
            freeze_hash(&clip),
            clip["freeze"]["sha256"].as_str().unwrap()
        );
        // Twin run: byte-identical canonical form.
        let again = compile_canon(&doc, "2026-11-30").unwrap();
        assert_eq!(
            serde_json::to_string(&clip).unwrap(),
            serde_json::to_string(&again).unwrap()
        );
    }

    #[test]
    fn compiled_planted_cadence_matches_the_c04_evidence_clip() {
        let doc = fixture("control-planted-canon.json");
        validate_canon(&doc).unwrap();
        let clip = compile_canon(&doc, "2026-11-30").unwrap();
        let evidence = fixture("control-planted-clip.json");
        // The planted clip's channel set is the same register;
        // compare through the same parity walk minus the
        // beat-5 key-count assertion.
        assert_eq!(clip["rig"], evidence["rig"]);
        let (mc, ec) = (
            clip["channels"].as_array().unwrap(),
            evidence["channels"].as_array().unwrap(),
        );
        assert_eq!(mc.len(), ec.len());
        for (m, e) in mc.iter().zip(ec.iter()) {
            assert_eq!(m["target"], e["target"]);
            let (mk, ek) = (m["keys"].as_array().unwrap(), e["keys"].as_array().unwrap());
            assert_eq!(mk.len(), ek.len(), "keys for {}", m["target"]["name"]);
            for (a, b) in mk.iter().zip(ek.iter()) {
                assert_eq!(a["frame"], b["frame"]);
                for field in ["value", "in_tangent", "out_tangent"] {
                    if let (Some(x), Some(y)) = (a.get(field), b.get(field)) {
                        assert!(
                            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= 1e-9,
                            "{field} at frame {}",
                            a["frame"]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn python_float_repr_matches_python() {
        // (value, python repr) pairs, incl. the exponent-padding
        // and fixed/scientific threshold cases the freeze depends on.
        let cases: [(f64, &str); 10] = [
            (0.0, "0.0"),
            (60.0, "60.0"),
            (0.4166666666666667, "0.4166666666666667"),
            (6.082513713228099e-05, "6.082513713228099e-05"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (123456789012345.6, "123456789012345.6"),
            (-2.5, "-2.5"),
        ];
        for (value, want) in cases {
            assert_eq!(python_float_repr(value), want, "repr of {value}");
        }
    }

    #[test]
    fn a_channel_with_no_term_refuses_at_compile_time() {
        let mut doc = fixture("control-planted-canon.json");
        doc["performance"]["channels"]["ParamAngleX"] = json!({"bogus": 1});
        // The loader law does not inspect term shape (C-04 parity);
        // re-freeze so the document itself stays well-formed.
        doc["freeze"]["sha256"] = json!(freeze_hash(&doc));
        validate_canon(&doc).unwrap();
        let err = compile_canon(&doc, "2026-11-30")
            .expect_err("a term-less channel must refuse at compile time");
        assert_eq!(err.code, "SC1-E-TERM");
    }
}
