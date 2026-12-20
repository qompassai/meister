//! Render manifest generation (SPEC §6).
//!
//! The manifest is generated from the frozen form of a shot: a
//! working document is frozen in memory first (exactly the bytes
//! `freeze` would write), a frozen document is hash-verified by
//! validation. One entry per frame in `[start, end)`; a sound slot
//! is active on frames `[slot.start, slot.end)`. The manifest
//! references the source by kind + freeze hash only — it carries
//! no scene material.

use serde_json::{Value, json};

use crate::camera::{evaluate_validated, freeze_document};
use crate::canonical::canonical_hash;
use crate::error::CineResult;
use crate::validate::MANIFEST_FORMAT;

/// Build the `cinematic-render-manifest/1` document for a shot.
pub fn manifest_document(doc: &Value) -> CineResult<Value> {
    let frozen = freeze_document(doc)?;
    let (start, end) = crate::validate::frame_range(&frozen)?;
    let slots = frozen["sound_slots"]
        .as_array()
        .expect("validated slots")
        .clone();
    let mut entries = Vec::with_capacity((end - start) as usize);
    for frame in start..end {
        let state = evaluate_validated(&frozen, frame)?;
        let active: Vec<Value> = slots
            .iter()
            .filter(|slot| {
                let s = slot["frames"]["start"].as_i64().expect("validated");
                let e = slot["frames"]["end"].as_i64().expect("validated");
                frame >= s && frame < e
            })
            .map(|slot| slot["name"].clone())
            .collect();
        entries.push(json!({
            "frame": state.frame,
            "setup": state.setup,
            "position": state.position,
            "target": state.target,
            "fov_deg": state.fov_deg,
            "slots": active,
        }));
    }
    let mut manifest = json!({
        "format": MANIFEST_FORMAT,
        "title": frozen["title"].clone(),
        "rate": frozen["rate"].clone(),
        "frames": frozen["frames"].clone(),
        "source": {
            "kind": frozen["source"]["kind"].clone(),
            "freeze": frozen["source"]["freeze"].clone(),
        },
        "render": frozen["render"].clone(),
        "entries": entries,
    });
    let hash = canonical_hash(&manifest);
    manifest["freeze"] = json!({
        "hash": hash,
        "tool": "cine-core",
        "version": env!("CARGO_PKG_VERSION"),
    });
    Ok(manifest)
}

/// The `phone-mp4/1` output contract as data (SPEC §6): the
/// encoding parameters an assembler must hit and a verifier must
/// check against an encoded file.
pub fn phone_mp4_contract() -> Value {
    json!({
        "contract": "phone-mp4/1",
        "video_codec": "h264",
        "video_profile": "High",
        "pixel_format": "yuv420p",
        "audio_codec": "aac-lc",
        "audio_track": "always-present (slots rendered or silence)",
        "faststart": true,
        "frame_rate": "the shot's rate",
        "dimensions": "the shot's render block",
    })
}
