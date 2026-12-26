//! TIMING-01 - audio as timing reference in scene metadata. (Split from `store.rs`, 2026-12-25.)

use super::support::req_text;
use super::*;

// ----------------------------------------------------------------
// TIMING-01 — audio as timing reference in scene metadata.
//
// Ruled 2026-12-01 (OpenToonz walk, Item 17): the sound-column
// mechanism stays rejected — no scene format grows an audio
// mixer — but a scene may carry a timing reference: an audio
// FILE named by path + SHA-256, plus a marker map (dialogue
// lines, beats, cue points at integer millisecond offsets), as
// production metadata in the scene record. The reference is
// metadata only: no code path in meister decodes or plays the
// file (the AUDIO SILENCE RULE binds absolutely); the bytes
// are hashed, never heard. The consumer is the viseme bake,
// which reads the map through `meister_scene_timing_get`
// (meister-timing-map/1) and aligns its cues against the
// markers — `dialogue` markers name dialogue lines, the
// bake's join key. A reference whose hash no longer matches
// the file on disk fails loudly at scene_validate, at the
// timing read, and at freeze (verdict adoption) — never a
// silent retime.
//
// `timing_reference_shape` is the define-time half (bounded,
// typed fields — a scene may be authored before its audio
// exists on this machine). The validate-time half is
// `Store::timing_verdict`: structural re-checks plus the live
// hash check, reported as refusal codes and `timing_findings`.

pub(super) const MAX_TIMING_MARKERS: usize = 1024;
pub(super) const MAX_TIMING_OFFSET_MS: i64 = 86_400_000;
pub(super) const MAX_TIMING_PATH_CHARS: usize = 1024;
/// The read bound for the reference check: the file is hashed
/// whole, so the hash input is bounded like every other
/// caller-enforced bound in this store (cf. asset intake's
/// 32 MiB source bound; audio runs longer, so the bound does).
pub(super) const MAX_TIMING_AUDIO_BYTES: usize = 512 * 1024 * 1024;
/// Marker kinds: the map's whole vocabulary.
pub(super) const TIMING_MARKER_KINDS: [&str; 3] = ["dialogue", "beat", "cue"];

/// The validate-time TIMING-01 verdict: refusal codes (merged
/// into the scene verdict's refusals by the caller) plus the
/// findings array — the audio row carries declared vs actual
/// digest and the byte count, the markers row the count and
/// every problem code found.
pub(super) struct TimingVerdict {
    pub(super) refusal_codes: Vec<&'static str>,
    pub(super) findings: Vec<Value>,
    pub(super) resolved_path: String,
    pub(super) audio_bytes: Option<u64>,
}

impl TimingVerdict {
    pub(super) fn new() -> TimingVerdict {
        TimingVerdict {
            refusal_codes: Vec::new(),
            findings: Vec::new(),
            resolved_path: String::new(),
            audio_bytes: None,
        }
    }

    pub(super) fn refuse(&mut self, code: &'static str) {
        if !self.refusal_codes.contains(&code) {
            self.refusal_codes.push(code);
        }
    }
}

/// The define-time TIMING-01 shape: an audio object naming a
/// non-empty path and a 64-hex digest, and a bounded marker
/// array whose entries carry a unique name, a kind in the
/// vocabulary, and an integer offset in range. No floats in
/// records (the estate convention): a fractional offset is a
/// malformed record, not a rounding opportunity.
pub(super) fn timing_reference_shape(reference: &Value) -> StoreResult<()> {
    let audio = reference
        .get("audio")
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record("timing_reference audio must be an object"))?;
    req_text(audio, "path", MAX_TIMING_PATH_CHARS)?;
    let sha = req_text(audio, "sha256", MAX_ID_CHARS)?;
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(StoreError::invalid_record(
            "timing_reference audio sha256 must be 64 hex characters",
        ));
    }
    let markers = reference
        .get("markers")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("timing_reference markers must be an array"))?;
    if markers.len() > MAX_TIMING_MARKERS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "timing_reference has {} markers, over the bound of {MAX_TIMING_MARKERS}",
                markers.len()
            ),
        ));
    }
    let mut names = BTreeSet::new();
    for marker in markers {
        if !marker.is_object() {
            return Err(StoreError::invalid_record(
                "timing_reference markers must be objects",
            ));
        }
        let name = req_text(marker, "name", MAX_NAME_CHARS)?;
        if !names.insert(name.clone()) {
            return Err(StoreError::invalid_record(format!(
                "timing marker {name} is declared twice"
            )));
        }
        let kind = req_text(marker, "kind", MAX_ID_CHARS)?;
        if !TIMING_MARKER_KINDS.contains(&kind.as_str()) {
            return Err(StoreError::invalid_record(format!(
                "timing marker kind {kind} is not dialogue, beat or cue"
            )));
        }
        match marker.get("offset_ms").and_then(Value::as_i64) {
            Some(ms) if (0..=MAX_TIMING_OFFSET_MS).contains(&ms) => {}
            _ => {
                return Err(StoreError::invalid_record(format!(
                    "timing marker {name} offset_ms must be an integer in 0..={MAX_TIMING_OFFSET_MS}"
                )));
            }
        }
    }
    Ok(())
}
