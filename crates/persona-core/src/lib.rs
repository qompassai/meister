//! persona-core — the authoring form of the Persona Engine take
//! (VTuber grill item 5, ITEM5-SPEC.md) for meister.
//!
//! Meister is an authoring surface: it holds no live voice turn
//! and renders nothing. What it authors, validates and freezes
//! is data other surfaces consume:
//!
//! * `persona-emotion/1` — the frozen persona spec: the closed
//!   `[EMOTION:<tag>]` table (tag → expression + motion group),
//!   the hold, and the neutral fallback. Its identity is the
//!   SHA-256 of its canonical bytes. Persona *data* (which
//!   character uses which expressions) is not this crate's: the
//!   protocol and the mapper only.
//! * The bake — timed phoneme tokens in, timed mouth frames out
//!   (the VBridger phoneme set), plus the `[EMOTION:…]` markers
//!   of the authored text resolved against the same token
//!   timings into timed expression events. The join key is the
//!   scene timing map's dialogue markers (TIMING-01): a bake is
//!   authored against the tokens those markers name.
//! * The ARKit-52 → VBridger mapper, for authored specs that
//!   carry a recorded ARKit track: 52 weights in, the 17-id
//!   parameter vector out.
//!
//! Every output frame is `estate-faceparams/1`-shaped: a named
//! parameter vector whose ids carry declared min/max/default
//! (see `PARAMS`), serialisable in the C4 JSONL frame shape
//! `{"i","t","face","p":{…}}`.
//!
//! Source of the mechanisms: elevenyellow/handcrafted-persona-engine
//! @ a709b18b. Licence evidence: no LICENSE or NOTICE file exists
//! anywhere in that tree (full-tree search, 2026-12-28); the
//! Owner's no-licence standard treats no recorded licence as
//! unrestricted use, and the take is made under that standard.
//! The data tables in `data/persona-tables.json` are
//! machine-extracted from ITEM5-SPEC.json — never retyped.
//!
//! Nothing here performs IO, plays audio, or runs a session:
//! validation is total and every refusal is a named
//! `PersonaError`, never a panic.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::OnceLock;

use serde_json::{Map, Value, json};

mod sha256;

pub use sha256::sha256_hex;

/// The frozen persona spec format this crate loads.
pub const FORMAT: &str = "persona-emotion/1";
/// The baked performance format `bake` emits.
pub const BAKE_FORMAT: &str = "persona-bake/1";
/// The parameter-vector shape every frame follows.
pub const FRAME_FORMAT: &str = "estate-faceparams/1";

// Bounds (Tiger Style: every loop and collection is bounded).
pub const MAX_SPEC_BYTES: usize = 65_536;
pub const MAX_TAGS: usize = 64;
pub const MAX_TEXT_CHARS: usize = 100_000;
pub const MAX_TOKENS: usize = 4_096;
pub const MAX_PHONEME_CHARS: usize = 512;
pub const MAX_FRAMES: usize = 65_536;
pub const MAX_ID_CHARS: usize = 64;

/// One named refusal: a stable code and a located message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaError {
    pub code: &'static str,
    pub message: String,
}

impl PersonaError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        PersonaError {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for PersonaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PersonaError {}

pub type PersonaResult<T> = Result<T, PersonaError>;

// ----------------------------------------------------------------
// Parameter vector shape (estate-faceparams/1)
// ----------------------------------------------------------------

/// One declared parameter id: range and default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamDecl {
    pub id: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

/// The 17 ids the ARKit mapper produces, in frame order.
pub const PARAMS: [ParamDecl; 17] = [
    ParamDecl {
        id: "ParamMouthOpenY",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamJawOpen",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamMouthForm",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamMouthShrug",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamMouthFunnel",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamMouthPuckerWiden",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamMouthPressLipOpen",
        min: -1.3,
        max: 1.3,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamMouthX",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamCheekPuffC",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamEyeLOpen",
        min: 0.0,
        max: 2.0,
        default: 1.0,
    },
    ParamDecl {
        id: "ParamEyeROpen",
        min: 0.0,
        max: 2.0,
        default: 1.0,
    },
    ParamDecl {
        id: "ParamEyeSquintL",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamEyeSquintR",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamBrowLY",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamBrowRY",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamBrowInnerUp",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ParamDecl {
        id: "ParamCheek",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
];

/// The 9 mouth ids a phoneme pose sets, in pose-field order.
const MOUTH_IDS: [&str; 9] = [
    "ParamMouthOpenY",
    "ParamJawOpen",
    "ParamMouthForm",
    "ParamMouthShrug",
    "ParamMouthFunnel",
    "ParamMouthPuckerWiden",
    "ParamMouthPressLipOpen",
    "ParamMouthX",
    "ParamCheekPuffC",
];

/// One parameter frame: values for a subset of the declared ids.
/// Absent ids carry their declared default downstream; a frame
/// never invents an undeclared id.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub values: BTreeMap<&'static str, f32>,
}

impl Frame {
    fn from_pairs(pairs: &[(&'static str, f32)]) -> Frame {
        Frame {
            values: pairs.iter().copied().collect(),
        }
    }

    /// The full 17-id vector with defaults filled in.
    pub fn full_vector(&self) -> BTreeMap<&'static str, f32> {
        PARAMS
            .iter()
            .map(|d| (d.id, *self.values.get(d.id).unwrap_or(&d.default)))
            .collect()
    }

    /// Componentwise lerp; an id absent on either side stays
    /// absent (the source timeline's nullable-field rule).
    pub fn lerp(&self, other: &Frame, t: f32) -> Frame {
        let mut values = BTreeMap::new();
        for (id, a) in &self.values {
            if let Some(b) = other.values.get(id) {
                values.insert(*id, a + (b - a) * t);
            }
        }
        Frame { values }
    }

    /// The C4 JSONL frame shape: `{"i","t","face","p":{…}}`.
    pub fn to_jsonl(&self, index: u64, t_seconds: f64) -> String {
        let p: Map<String, Value> = self
            .full_vector()
            .iter()
            .map(|(id, v)| ((*id).to_string(), Value::from(f64::from(*v))))
            .collect();
        json!({"i": index, "t": t_seconds, "face": FRAME_FORMAT, "p": p}).to_string()
    }
}

// ----------------------------------------------------------------
// A1 — ARKit-52 → VBridger mapper
// ----------------------------------------------------------------

fn clamp01(t: f32) -> f32 {
    t.clamp(0.0, 1.0)
}

fn ease_in(t: f32) -> f32 {
    let t = clamp01(t);
    t * (2.0 - t)
}

/// 3-key Hermite spline with keys (lo,lo,0), (0,0,2·span),
/// (hi,hi,0), evaluated per segment (ResponseCurves semantics).
fn center_weighted(t: f32, lo: f32, hi: f32) -> f32 {
    let t = t.clamp(lo, hi);
    let span = hi - lo;
    let (x0, y0, m0, x1, y1, m1) = if t <= 0.0 {
        (lo, lo, 0.0, 0.0, 0.0, 2.0 * span)
    } else {
        (0.0, 0.0, 2.0 * span, hi, hi, 0.0)
    };
    let seg = x1 - x0;
    if seg == 0.0 {
        return y1;
    }
    let s = (t - x0) / seg;
    let (s2, s3) = (s * s, s * s * s);
    let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
    let h10 = s3 - 2.0 * s2 + s;
    let h01 = -2.0 * s3 + 3.0 * s2;
    let h11 = s3 - s2;
    h00 * y0 + h10 * seg * m0 + h01 * y1 + h11 * seg * m1
}

/// Map exactly 52 ARKit blendshape weights (standard ARKit
/// order) to the 17-id VBridger parameter frame. A wrong length
/// or a non-finite weight is a named refusal, never a panic.
pub fn arkit_to_frame(weights: &[f32]) -> PersonaResult<Frame> {
    if weights.len() != 52 {
        return Err(PersonaError::new(
            "arkit_len",
            format!(
                "ARKit input has {} weights, exactly 52 required",
                weights.len()
            ),
        ));
    }
    if let Some((i, _)) = weights.iter().enumerate().find(|(_, w)| !w.is_finite()) {
        return Err(PersonaError::new(
            "arkit_nonfinite",
            format!("ARKit weight {i} is not finite"),
        ));
    }
    let w = |i: usize| weights[i];
    let jaw_open = ease_in(clamp01(w(17)));
    let mouth_open_y = ease_in(clamp01(
        (w(17) - w(18)) - (w(32) + w(31)) * 0.2 + w(19) * 0.2,
    ));
    let mouth_form = ((2.0 - w(25) - w(26) - w(20) + w(24) + w(23) + (w(27) + w(28)) / 2.0) / 4.0)
        .clamp(-1.0, 1.0);
    let mouth_funnel = clamp01(w(19) - w(17) * 0.2);
    let mouth_press = center_weighted(
        ((w(40) + w(39) + w(38) + w(37)) / 1.8 - (w(31) + w(32))).clamp(-1.3, 1.3),
        -1.3,
        1.3,
    );
    let pucker_widen = ((w(28) + w(27)) * 2.0 - w(20)).clamp(-1.0, 1.0);
    let mouth_x = ((w(21) - w(22)) + (w(23) - w(24))).clamp(-1.0, 1.0);
    let mouth_shrug = clamp01((w(34) + w(33) + w(36) + w(35)) / 4.0);
    let cheek_puff = clamp01(w(46));
    let eye_l = ((0.5 - w(0) * 0.8 + w(6) * 0.8) * 2.0).clamp(0.0, 2.0);
    let eye_r = ((0.5 - w(7) * 0.8 + w(13) * 0.8) * 2.0).clamp(0.0, 2.0);
    let brow_l = ((w(44) - w(41)) + (w(22) - w(21)) / 8.0).clamp(-1.0, 1.0);
    let brow_r = ((w(45) - w(42)) + (w(21) - w(22)) / 8.0).clamp(-1.0, 1.0);
    Ok(Frame::from_pairs(&[
        ("ParamMouthOpenY", mouth_open_y),
        ("ParamJawOpen", jaw_open),
        ("ParamMouthForm", mouth_form),
        ("ParamMouthShrug", mouth_shrug),
        ("ParamMouthFunnel", mouth_funnel),
        ("ParamMouthPuckerWiden", pucker_widen),
        ("ParamMouthPressLipOpen", mouth_press),
        ("ParamMouthX", mouth_x),
        ("ParamCheekPuffC", cheek_puff),
        ("ParamEyeLOpen", eye_l),
        ("ParamEyeROpen", eye_r),
        ("ParamEyeSquintL", clamp01(w(5))),
        ("ParamEyeSquintR", clamp01(w(12))),
        ("ParamBrowLY", brow_l),
        ("ParamBrowRY", brow_r),
        ("ParamBrowInnerUp", clamp01(w(43))),
        ("ParamCheek", clamp01((w(47) + w(48)) / 2.0)),
    ]))
}

// ----------------------------------------------------------------
// Data tables (machine-extracted from ITEM5-SPEC.json)
// ----------------------------------------------------------------

const TABLES_JSON: &str = include_str!("../data/persona-tables.json");

struct Tables {
    /// Phoneme key → 9 mouth values in `MOUTH_IDS` order.
    phonemes: BTreeMap<String, [f32; 9]>,
    /// The closed emotion set: tag → (expression, motion group).
    emotions: BTreeMap<String, (String, String)>,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        // The tables are a build-time constant extracted from the
        // spec of record; a malformed constant is a build defect,
        // so this parse is total by construction and tested.
        let doc: Value = serde_json::from_str(TABLES_JSON).expect("persona tables parse");
        let fields = [
            "open_y",
            "jaw_open",
            "form",
            "shrug",
            "funnel",
            "pucker_widen",
            "press_lip",
            "mouth_x",
            "cheek_puff",
        ];
        let mut phonemes = BTreeMap::new();
        for (key, pose) in doc["phoneme_poses"].as_object().expect("phoneme_poses") {
            let mut values = [0.0f32; 9];
            for (i, field) in fields.iter().enumerate() {
                values[i] = pose[field].as_f64().expect("pose field") as f32;
            }
            phonemes.insert(key.clone(), values);
        }
        let mut emotions = BTreeMap::new();
        for (tag, entry) in doc["emotion_map"].as_object().expect("emotion_map") {
            emotions.insert(
                tag.clone(),
                (
                    entry["expression"]
                        .as_str()
                        .expect("expression")
                        .to_string(),
                    entry["motion_group"]
                        .as_str()
                        .expect("motion_group")
                        .to_string(),
                ),
            );
        }
        Tables { phonemes, emotions }
    })
}

/// The closed emotion tag set, sorted.
pub fn closed_tags() -> Vec<&'static str> {
    tables().emotions.keys().map(String::as_str).collect()
}

/// The phoneme pose for one key; an unknown phoneme is the
/// Neutral pose (all zeros), exactly as the source falls back.
pub fn phoneme_pose(key: &str) -> Frame {
    let values = tables().phonemes.get(key).copied().unwrap_or([0.0; 9]);
    Frame {
        values: MOUTH_IDS.iter().copied().zip(values).collect(),
    }
}

/// Split a phoneme string into table keys: greedy longest match
/// (the multi-char key `SIL`), else one char; stress marks
/// (ˈ, ˌ, ː), whitespace, and characters that are part of no
/// key are skipped (SplitPhonemes behaviour, ITEM5-SPEC §A2).
pub fn split_phonemes(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&['S', 'I', 'L']) && tables().phonemes.contains_key("SIL") {
            out.push("SIL".to_string());
            i += 3;
            continue;
        }
        let c = chars[i];
        if c.is_whitespace() || matches!(c, 'ˈ' | 'ˌ' | 'ː') {
            i += 1;
            continue;
        }
        let key = c.to_string();
        if tables().phonemes.contains_key(&key) {
            out.push(key);
        }
        i += 1;
    }
    out
}

// ----------------------------------------------------------------
// B — the persona-emotion/1 frozen spec
// ----------------------------------------------------------------

/// One tag row of the spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagEntry {
    pub tag: String,
    pub expression: String,
    pub motion_group: String,
}

/// A loaded, validated persona-emotion/1 spec.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonaSpec {
    pub tags: Vec<TagEntry>,
    pub hold_seconds: f64,
    pub neutral_expression: String,
    pub neutral_motion_group: String,
    /// SHA-256 of the spec's canonical bytes: the spec identity.
    pub sha256: String,
}

/// Canonical bytes of a JSON value: object keys sorted, no
/// insignificant whitespace. The spec identity hashes these.
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    fn write(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (n, key) in keys.iter().enumerate() {
                    if n > 0 {
                        out.push(',');
                    }
                    out.push_str(&Value::String((*key).clone()).to_string());
                    out.push(':');
                    write(&map[*key], out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (n, item) in items.iter().enumerate() {
                    if n > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut text = String::new();
    write(value, &mut text);
    text.into_bytes()
}

fn req_str<'a>(obj: &'a Value, field: &str, what: &str) -> PersonaResult<&'a str> {
    obj.get(field)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_ID_CHARS.max(256))
        .ok_or_else(|| {
            PersonaError::new(
                "spec_field",
                format!("{what} field {field} must be a non-empty string"),
            )
        })
}

/// Load and validate a persona-emotion/1 spec from its JSON
/// text. Refusals are named: bad JSON, wrong format, a missing
/// field, hold ≤ 0, a duplicate tag, or a tag outside the
/// closed set. Nothing is invented and nothing panics.
pub fn load_spec(text: &str) -> PersonaResult<PersonaSpec> {
    if text.len() > MAX_SPEC_BYTES {
        return Err(PersonaError::new(
            "bound_exceeded",
            format!(
                "persona spec is {} bytes, over the bound of {MAX_SPEC_BYTES}",
                text.len()
            ),
        ));
    }
    let doc: Value = serde_json::from_str(text).map_err(|e| {
        PersonaError::new("spec_json", format!("persona spec is not valid JSON: {e}"))
    })?;
    if doc.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(PersonaError::new(
            "spec_format",
            format!("persona spec format must be {FORMAT}"),
        ));
    }
    let hold = doc
        .get("hold_seconds")
        .and_then(Value::as_f64)
        .filter(|h| h.is_finite() && *h > 0.0)
        .ok_or_else(|| {
            PersonaError::new("spec_hold", "hold_seconds must be a finite number > 0")
        })?;
    let neutral = doc
        .get("neutral")
        .filter(|v| v.is_object())
        .ok_or_else(|| PersonaError::new("spec_field", "neutral must be an object"))?;
    let neutral_expression = req_str(neutral, "expression", "neutral")?.to_string();
    let neutral_motion_group = req_str(neutral, "motion_group", "neutral")?.to_string();
    let rows = doc
        .get("tags")
        .and_then(Value::as_array)
        .ok_or_else(|| PersonaError::new("spec_field", "tags must be an array"))?;
    if rows.is_empty() || rows.len() > MAX_TAGS {
        return Err(PersonaError::new(
            "bound_exceeded",
            format!(
                "persona spec has {} tags, bound is 1..={MAX_TAGS}",
                rows.len()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut tags = Vec::with_capacity(rows.len());
    for row in rows {
        let tag = req_str(row, "tag", "tag row")?;
        if !seen.insert(tag.to_string()) {
            return Err(PersonaError::new(
                "spec_duplicate_tag",
                format!("tag {tag} is declared twice"),
            ));
        }
        let known = tables().emotions.get(tag).ok_or_else(|| {
            PersonaError::new(
                "spec_unknown_tag",
                format!("tag {tag} is not in the closed persona tag set"),
            )
        })?;
        let expression = req_str(row, "expression", "tag row")?;
        let motion_group = req_str(row, "motion_group", "tag row")?;
        if expression != known.0 || motion_group != known.1 {
            return Err(PersonaError::new(
                "spec_tag_mismatch",
                format!(
                    "tag {tag} maps to ({}, {}) in the closed set, not ({expression}, {motion_group})",
                    known.0, known.1
                ),
            ));
        }
        tags.push(TagEntry {
            tag: tag.to_string(),
            expression: expression.to_string(),
            motion_group: motion_group.to_string(),
        });
    }
    let sha256 = sha256_hex(&canonical_bytes(&doc));
    Ok(PersonaSpec {
        tags,
        hold_seconds: hold,
        neutral_expression,
        neutral_motion_group,
        sha256,
    })
}

impl PersonaSpec {
    /// The spec's own canonical document (the default full
    /// table): what a fresh authoring project starts from.
    pub fn default_document() -> Value {
        let tags: Vec<Value> = tables()
            .emotions
            .iter()
            .map(|(tag, (expression, motion_group))| {
                json!({"tag": tag, "expression": expression, "motion_group": motion_group})
            })
            .collect();
        json!({
            "format": FORMAT,
            "hold_seconds": 3.0,
            "neutral": {"expression": "neutral", "motion_group": "Talking"},
            "tags": tags,
        })
    }

    fn lookup(&self, tag: &str) -> Option<&TagEntry> {
        self.tags.iter().find(|t| t.tag == tag)
    }
}

// ----------------------------------------------------------------
// B — extraction, timing resolution, events
// ----------------------------------------------------------------

/// One extracted `[EMOTION:…]` marker: its tag and its character
/// offset in the cleaned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub tag: String,
    pub offset: usize,
}

/// Extraction output: the cleaned text, the markers in order,
/// and how many empty tags were skipped with a warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extraction {
    pub clean_text: String,
    pub markers: Vec<Marker>,
    pub empty_tags_skipped: usize,
}

/// Strip every `[EMOTION:…]` tag from `text`, recording each
/// non-empty tag's character offset in the cleaned text. An
/// empty tag value is skipped (not recorded). An unterminated
/// `[EMOTION:` is a named refusal, never a silent pass-through.
pub fn extract_emotions(text: &str) -> PersonaResult<Extraction> {
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(PersonaError::new(
            "bound_exceeded",
            format!("text is over the bound of {MAX_TEXT_CHARS} chars"),
        ));
    }
    let mut clean = String::with_capacity(text.len());
    let mut markers = Vec::new();
    let mut empty_tags_skipped = 0usize;
    let mut rest = text;
    while let Some(start) = rest.find("[EMOTION:") {
        let (before, from_tag) = rest.split_at(start);
        clean.push_str(before);
        let Some(end) = from_tag.find(']') else {
            return Err(PersonaError::new(
                "emotion_unterminated",
                "an [EMOTION: tag has no closing ]",
            ));
        };
        let value = &from_tag["[EMOTION:".len()..end];
        if value.trim().is_empty() {
            empty_tags_skipped += 1;
        } else {
            markers.push(Marker {
                tag: value.to_string(),
                offset: clean.chars().count(),
            });
        }
        rest = &from_tag[end + 1..];
    }
    clean.push_str(rest);
    Ok(Extraction {
        clean_text: clean,
        markers,
        empty_tags_skipped,
    })
}

/// One timed token of a segment: its text, the whitespace that
/// follows it, and its start time in seconds. The shape the
/// source's timing resolution consumes.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub text: String,
    pub whitespace: String,
    pub start_seconds: f64,
}

/// One segment of tokens, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub tokens: Vec<Token>,
}

/// A tag resolved to a fire time.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedTag {
    pub tag: String,
    pub fire_seconds: f64,
}

/// Resolve markers to fire times across segments, in order,
/// with a running character cursor: a marker fires at the
/// start of the token whose span (text + following whitespace,
/// from the cursor) first covers its offset; markers before the
/// cursor are already consumed. Markers no token covers are a
/// named refusal.
pub fn resolve_markers(markers: &[Marker], segments: &[Segment]) -> PersonaResult<Vec<TimedTag>> {
    let mut out = Vec::with_capacity(markers.len());
    let mut cursor = 0usize;
    let mut idx = 0usize;
    for segment in segments {
        for token in segment.tokens.iter() {
            if !token.start_seconds.is_finite() || token.start_seconds < 0.0 {
                return Err(PersonaError::new(
                    "token_time",
                    "token start_seconds must be finite and >= 0",
                ));
            }
            let token_end = cursor + token.text.chars().count() + token.whitespace.chars().count();
            while idx < markers.len() && markers[idx].offset < token_end {
                if markers[idx].offset >= cursor {
                    out.push(TimedTag {
                        tag: markers[idx].tag.clone(),
                        fire_seconds: token.start_seconds,
                    });
                }
                idx += 1;
            }
            cursor = token_end;
        }
    }
    if idx < markers.len() {
        return Err(PersonaError::new(
            "marker_uncovered",
            format!(
                "marker for tag {} at offset {} is covered by no token",
                markers[idx].tag, markers[idx].offset
            ),
        ));
    }
    Ok(out)
}

/// One timed expression event: what fires, when, and when the
/// hold reverts to neutral (absent when a newer tag overrides
/// first — the override is the next event in the list).
#[derive(Debug, Clone, PartialEq)]
pub struct EmotionEvent {
    pub tag: String,
    pub expression: String,
    pub motion_group: String,
    pub fire_seconds: f64,
    pub revert_seconds: Option<f64>,
}

/// Apply timed tags through the spec: each fires its mapped
/// expression + motion group at force priority, holds
/// `hold_seconds`, then reverts to the spec's neutral
/// (expression `neutral`, motion group `Talking` in the
/// default spec) unless a newer tag overrides. A tag the spec
/// does not carry is a named error, never an invention.
pub fn emotion_events(spec: &PersonaSpec, timed: &[TimedTag]) -> PersonaResult<Vec<EmotionEvent>> {
    let mut events = Vec::with_capacity(timed.len());
    for (i, tag) in timed.iter().enumerate() {
        let entry = spec.lookup(&tag.tag).ok_or_else(|| {
            PersonaError::new(
                "unknown_tag",
                format!("tag {} is not in this persona spec", tag.tag),
            )
        })?;
        let revert = match timed.get(i + 1) {
            Some(next) if next.fire_seconds < tag.fire_seconds + spec.hold_seconds => None,
            _ => Some(tag.fire_seconds + spec.hold_seconds),
        };
        events.push(EmotionEvent {
            tag: tag.tag.clone(),
            expression: entry.expression.clone(),
            motion_group: entry.motion_group.clone(),
            fire_seconds: tag.fire_seconds,
            revert_seconds: revert,
        });
    }
    Ok(events)
}

// ----------------------------------------------------------------
// A2 + B — the bake
// ----------------------------------------------------------------

/// One authored token for the bake: the word's text and
/// following whitespace (the emotion join), its phoneme string,
/// and its start/duration in seconds (the timing join).
#[derive(Debug, Clone, PartialEq)]
pub struct BakeToken {
    pub text: String,
    pub whitespace: String,
    pub phonemes: String,
    pub start_seconds: f64,
    pub duration_seconds: f64,
}

/// One baked mouth frame: a time and its 9-id mouth frame.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedFrame {
    pub t_seconds: f64,
    pub frame: Frame,
}

/// The bake output: clean text, mouth frames in time order,
/// and the emotion events over the same tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct Bake {
    pub clean_text: String,
    pub frames: Vec<BakedFrame>,
    pub events: Vec<EmotionEvent>,
    pub empty_tags_skipped: usize,
}

/// Bake one authored passage: extract the emotion tags from
/// `text`, resolve them against `tokens`, and stamp each
/// token's phoneme poses evenly across its duration
/// (start + i·(duration/count)). Refusals are named: bad
/// timings, an uncovered marker, an unknown tag.
pub fn bake(spec: &PersonaSpec, text: &str, tokens: &[BakeToken]) -> PersonaResult<Bake> {
    if tokens.len() > MAX_TOKENS {
        return Err(PersonaError::new(
            "bound_exceeded",
            format!(
                "bake has {} tokens, over the bound of {MAX_TOKENS}",
                tokens.len()
            ),
        ));
    }
    let extraction = extract_emotions(text)?;
    let segments = [Segment {
        tokens: tokens
            .iter()
            .map(|t| Token {
                text: t.text.clone(),
                whitespace: t.whitespace.clone(),
                start_seconds: t.start_seconds,
            })
            .collect(),
    }];
    let timed = resolve_markers(&extraction.markers, &segments)?;
    let events = emotion_events(spec, &timed)?;
    let mut frames = Vec::new();
    for token in tokens {
        if !token.start_seconds.is_finite()
            || token.start_seconds < 0.0
            || !token.duration_seconds.is_finite()
            || token.duration_seconds < 0.0
        {
            return Err(PersonaError::new(
                "token_time",
                "token start/duration must be finite and >= 0",
            ));
        }
        if token.phonemes.chars().count() > MAX_PHONEME_CHARS {
            return Err(PersonaError::new(
                "bound_exceeded",
                format!("a token's phonemes exceed {MAX_PHONEME_CHARS} chars"),
            ));
        }
        let phonemes = split_phonemes(&token.phonemes);
        if phonemes.is_empty() {
            continue;
        }
        let step = token.duration_seconds / phonemes.len() as f64;
        for (i, phoneme) in phonemes.iter().enumerate() {
            if frames.len() >= MAX_FRAMES {
                return Err(PersonaError::new(
                    "bound_exceeded",
                    format!("bake exceeds {MAX_FRAMES} frames"),
                ));
            }
            frames.push(BakedFrame {
                t_seconds: token.start_seconds + i as f64 * step,
                frame: phoneme_pose(phoneme),
            });
        }
    }
    frames.sort_by(|a, b| a.t_seconds.total_cmp(&b.t_seconds));
    Ok(Bake {
        clean_text: extraction.clean_text,
        frames,
        events,
        empty_tags_skipped: extraction.empty_tags_skipped,
    })
}

/// The bake as its frozen document (`persona-bake/1`): the
/// spec identity it was baked against, the clean text, the
/// mouth frames as C4-shaped JSONL frame objects, and the
/// emotion events with their neutral reverts.
pub fn bake_document(spec: &PersonaSpec, bake: &Bake) -> Value {
    let frames: Vec<Value> = bake
        .frames
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let text = f.frame.to_jsonl(i as u64, f.t_seconds);
            serde_json::from_str(&text).expect("frame jsonl parses")
        })
        .collect();
    let events: Vec<Value> = bake
        .events
        .iter()
        .map(|e| {
            json!({
                "tag": e.tag,
                "expression": e.expression,
                "motion_group": e.motion_group,
                "fire_seconds": e.fire_seconds,
                "revert_seconds": e.revert_seconds,
                "priority": "force",
            })
        })
        .collect();
    json!({
        "format": BAKE_FORMAT,
        "frame_format": FRAME_FORMAT,
        "spec_format": FORMAT,
        "spec_sha256": spec.sha256,
        "hold_seconds": spec.hold_seconds,
        "neutral": {
            "expression": spec.neutral_expression,
            "motion_group": spec.neutral_motion_group,
            "priority": "normal",
        },
        "clean_text": bake.clean_text,
        "empty_tags_skipped": bake.empty_tags_skipped,
        "frames": frames,
        "events": events,
    })
}

// ----------------------------------------------------------------
// C — the aituber-dialect emotion crosswalk (VTuber grill item 10)
//
// Mechanism-only clean-room: the aituber dialect's closed tag set
// (neutral, happy, sad, angry, relaxed, surprised) and its pairs
// against this crate's [EMOTION:…] closed set are re-derived from
// the source's documented behaviour, as fixed in the item-10
// shared design of record. No source code or content crosses in.
// ----------------------------------------------------------------

/// The marker tag that carries the protocol neutral state on the
/// `[EMOTION:…]` side of a translation: the neutral state has no
/// emoji in the closed set (it is the spec's `neutral` expression
/// with the `Talking` motion group), so a translated marker names
/// it directly instead of inventing a tag.
pub const NEUTRAL_STATE_TAG: &str = "neutral";

/// One tag of the aituber dialect's closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AituberTag {
    Neutral,
    Happy,
    Sad,
    Angry,
    Relaxed,
    Surprised,
}

impl AituberTag {
    /// The dialect spelling, e.g. `happy` for the `[happy]` tag.
    pub fn as_str(&self) -> &'static str {
        match self {
            AituberTag::Neutral => "neutral",
            AituberTag::Happy => "happy",
            AituberTag::Sad => "sad",
            AituberTag::Angry => "angry",
            AituberTag::Relaxed => "relaxed",
            AituberTag::Surprised => "surprised",
        }
    }

    /// Parse one dialect spelling; anything outside the closed
    /// set is the named refusal `crosswalk_unknown_tag`.
    pub fn parse(spelling: &str) -> PersonaResult<AituberTag> {
        match spelling {
            "neutral" => Ok(AituberTag::Neutral),
            "happy" => Ok(AituberTag::Happy),
            "sad" => Ok(AituberTag::Sad),
            "angry" => Ok(AituberTag::Angry),
            "relaxed" => Ok(AituberTag::Relaxed),
            "surprised" => Ok(AituberTag::Surprised),
            other => Err(PersonaError::new(
                "crosswalk_unknown_tag",
                format!("{other:?} is not a tag of the aituber dialect's closed set"),
            )),
        }
    }

    /// The `[EMOTION:…]` counterpart: the paired emoji tag, or
    /// `None` for `Neutral`, which maps to the protocol neutral
    /// state (see [`NEUTRAL_STATE_TAG`]) rather than to a tag.
    /// The pairs are the design of record's: happy/sad exact,
    /// angry/surprised by motion group, relaxed the one affinity
    /// pair (😎 cool / Confident, the closed set's only
    /// low-arousal composed expression).
    pub fn emotion_tag(&self) -> Option<&'static str> {
        match self {
            AituberTag::Neutral => None,
            AituberTag::Happy => Some("😊"),
            AituberTag::Sad => Some("😢"),
            AituberTag::Angry => Some("😤"),
            AituberTag::Relaxed => Some("😎"),
            AituberTag::Surprised => Some("😲"),
        }
    }
}

/// The aituber counterpart of one `[EMOTION:…]` closed-set tag.
/// A closed-set tag with no counterpart is the named refusal
/// `crosswalk_no_counterpart` (the 12 unpaired tags); a tag
/// outside the closed set is `crosswalk_unknown_tag`. The
/// protocol neutral state ([`NEUTRAL_STATE_TAG`]) maps to
/// [`AituberTag::Neutral`].
pub fn emotion_to_aituber(tag: &str) -> PersonaResult<AituberTag> {
    if tag == NEUTRAL_STATE_TAG {
        return Ok(AituberTag::Neutral);
    }
    if !tables().emotions.contains_key(tag) {
        return Err(PersonaError::new(
            "crosswalk_unknown_tag",
            format!("{tag:?} is not a tag of the [EMOTION:…] closed set"),
        ));
    }
    match tag {
        "😊" => Ok(AituberTag::Happy),
        "😢" => Ok(AituberTag::Sad),
        "😤" => Ok(AituberTag::Angry),
        "😎" => Ok(AituberTag::Relaxed),
        "😲" => Ok(AituberTag::Surprised),
        other => Err(PersonaError::new(
            "crosswalk_no_counterpart",
            format!("{other:?} has no counterpart in the aituber dialect"),
        )),
    }
}

/// One marker of an aituber-dialect parse: the tag and its
/// character offset in the cleaned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AituberMarker {
    pub tag: AituberTag,
    pub offset: usize,
}

/// Aituber-dialect parse output: the cleaned text and the markers
/// in order, at cleaned-text character offsets — the same
/// extraction semantics as [`extract_emotions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AituberExtraction {
    pub clean_text: String,
    pub markers: Vec<AituberMarker>,
}

/// Is `word` shaped like a dialect tag: one or more lowercase
/// ASCII letters? Only tag-shaped bracketed tokens engage the
/// dialect's rules; any other bracketed text is literal.
fn tag_shaped(word: &str) -> bool {
    !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase())
}

/// Parse aituber-dialect text to (clean text, markers at
/// clean-text offsets). A bracketed tag-shaped token outside the
/// closed set is the named refusal `crosswalk_unknown_tag`, never
/// silently passed through; an unterminated tag-shaped opening is
/// `aituber_unterminated`. Bracketed text that is not tag-shaped
/// (`[Note]`, `[1]`) is literal text.
pub fn parse_aituber(text: &str) -> PersonaResult<AituberExtraction> {
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(PersonaError::new(
            "bound_exceeded",
            format!("text is over the bound of {MAX_TEXT_CHARS} chars"),
        ));
    }
    let mut clean = String::with_capacity(text.len());
    let mut markers = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let (before, _) = rest.split_at(open);
        let inner_start = open + 1;
        match rest[inner_start..].find(']') {
            Some(close_rel) => {
                let word = &rest[inner_start..inner_start + close_rel];
                if tag_shaped(word) {
                    let tag = AituberTag::parse(word)?;
                    clean.push_str(before);
                    markers.push(AituberMarker {
                        tag,
                        offset: clean.chars().count(),
                    });
                    rest = &rest[inner_start + close_rel + 1..];
                } else {
                    // Literal bracket: keep the '[' and scan on.
                    clean.push_str(before);
                    clean.push('[');
                    rest = &rest[inner_start..];
                }
            }
            None => {
                // No closing bracket anywhere: a tail that is
                // exactly one tag-shaped word is an unterminated
                // tag; anything else is literal text.
                if tag_shaped(&rest[inner_start..]) {
                    return Err(PersonaError::new(
                        "aituber_unterminated",
                        "an aituber tag has no closing ]",
                    ));
                }
                clean.push_str(rest);
                rest = "";
            }
        }
    }
    clean.push_str(rest);
    Ok(AituberExtraction {
        clean_text: clean,
        markers,
    })
}

/// Translate aituber-dialect text to the `[EMOTION:…]` side:
/// clean text plus markers at the same clean-text offsets, each
/// carrying its paired emoji tag — or [`NEUTRAL_STATE_TAG`] for a
/// `[neutral]` marker, which is the protocol neutral state.
pub fn aituber_text_to_emotion(text: &str) -> PersonaResult<Extraction> {
    let parsed = parse_aituber(text)?;
    let markers = parsed
        .markers
        .into_iter()
        .map(|marker| Marker {
            tag: marker
                .tag
                .emotion_tag()
                .unwrap_or(NEUTRAL_STATE_TAG)
                .to_string(),
            offset: marker.offset,
        })
        .collect();
    Ok(Extraction {
        clean_text: parsed.clean_text,
        markers,
        empty_tags_skipped: 0,
    })
}

/// Translate `[EMOTION:…]` text to the aituber side: clean text
/// plus markers at the same clean-text offsets. Extraction is
/// [`extract_emotions`] itself; each marker then crosses by
/// [`emotion_to_aituber`], so an unpaired tag is
/// `crosswalk_no_counterpart` and a tag outside the closed set is
/// `crosswalk_unknown_tag`.
pub fn emotion_text_to_aituber(text: &str) -> PersonaResult<AituberExtraction> {
    let extracted = extract_emotions(text)?;
    let mut markers = Vec::with_capacity(extracted.markers.len());
    for marker in &extracted.markers {
        markers.push(AituberMarker {
            tag: emotion_to_aituber(&marker.tag)?,
            offset: marker.offset,
        });
    }
    Ok(AituberExtraction {
        clean_text: extracted.clean_text,
        markers,
    })
}
