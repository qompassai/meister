//! Persona authoring (VTuber grill item 5, ITEM5-SPEC):
//! the persona-emotion/1 spec and the persona bake.
//! (Split from `store.rs` by the same convention as `timing.rs`.)
//!
//! Meister authors and freezes data; it runs no live voice
//! turn and renders nothing. The two tools here are the
//! authoring form of the Persona Engine take:
//!
//! * `meister_persona_define` validates a `persona-emotion/1`
//!   spec with persona-core (the closed `[EMOTION:…]` tag
//!   table, hold, neutral fallback) and stores it under its
//!   canonical SHA-256. Persona *data* — which character uses
//!   which expressions — stays with the persona-data owner;
//!   this is protocol + mapper only. It complements, and does
//!   not duplicate, `meister_reaction_set`: a reaction record
//!   is per-character whole-body detail for one emotion, while
//!   a persona spec is the shared tag protocol those emotions
//!   are named in.
//! * `meister_persona_bake` bakes one authored passage against
//!   a stored spec: timed phoneme tokens (the timing join is
//!   the scene timing map's dialogue markers, TIMING-01) become
//!   timed VBridger mouth frames in the `estate-faceparams/1`
//!   shape, and the passage's emotion tags become timed
//!   expression events. The bake is a frozen record
//!   (`persona-bake/1`) carrying the spec's SHA-256, so a
//!   consumer can name exactly what it was baked against.
//!
//! SPEC §C (voice turns, VAD, barge-in) is NOT APPLIED here:
//! meister has no audio path at all — the AUDIO SILENCE RULE
//! (see `timing.rs`) binds absolutely, no code path in meister
//! decodes or plays audio, and no tool takes a live turn.
//! The voice-turn mechanism belongs to the estate voice
//! surface, not the authoring spine.

use super::support::req_text;
use super::*;

impl Store {
    pub(super) fn persona_file(&self, project_id: &str, persona_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("persona")
            .join(format!("{persona_id}.json"))
    }

    pub(super) fn persona_bake_file(&self, project_id: &str, bake_id: &str) -> PathBuf {
        self.project_dir(project_id)
            .join("persona")
            .join(format!("{bake_id}.bake.json"))
    }

    /// `meister_persona_define`: validate a persona-emotion/1
    /// spec with persona-core and store it. An invalid spec is
    /// refused with the validator's named code and nothing is
    /// stored; a second define of the same id is a conflict.
    pub fn define_persona(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_define_persona(args))
    }

    pub(super) fn plan_define_persona(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let persona_id = arg_id(args, "persona_id")?;
        self.read_project(&project_id)?;
        let spec = args
            .get("spec")
            .filter(|v| v.is_object())
            .ok_or_else(|| StoreError::invalid_record("spec must be an object"))?
            .clone();
        let loaded = persona_core::load_spec(&spec.to_string())
            .map_err(|e| StoreError::new("invalid_record", format!("persona spec refused: {e}")))?;
        let file = self.persona_file(&project_id, &persona_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("persona {persona_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let record = json!({
            "record_type": "meister_persona",
            "schema_version": 1,
            "project_id": project_id,
            "persona_id": persona_id,
            "format": persona_core::FORMAT,
            "sha256": loaded.sha256,
            "status": "defined",
            "envelope": envelope,
            "spec": spec,
        });
        let body = json!({
            "persona_id": persona_id,
            "sha256": loaded.sha256,
            "tags": loaded.tags.len(),
            "valid": true,
        });
        Ok(Planned {
            write: Some((file, record)),
            body,
        })
    }

    /// `meister_persona_bake`: bake one authored passage
    /// against a stored persona spec and store the frozen
    /// bake. A refused bake (bad token timings, an uncovered
    /// marker, a tag the spec does not carry) writes nothing.
    pub fn bake_persona(&self, args: &Value) -> StoreResult<Value> {
        self.mutate(|| self.plan_bake_persona(args))
    }

    pub(super) fn plan_bake_persona(&self, args: &Value) -> StoreResult<Planned> {
        let project_id = arg_id(args, "project_id")?;
        let persona_id = arg_id(args, "persona_id")?;
        let bake_id = arg_id(args, "bake_id")?;
        self.read_project(&project_id)?;
        let record =
            read_json_file(&self.persona_file(&project_id, &persona_id))?.ok_or_else(|| {
                StoreError::new(
                    "not_found",
                    format!("persona {persona_id} not found in {project_id}"),
                )
            })?;
        let spec = persona_core::load_spec(&record["spec"].to_string()).map_err(|e| {
            StoreError::new(
                "invalid_record",
                format!("stored persona spec no longer validates: {e}"),
            )
        })?;
        let text = req_text(args, "text", persona_core::MAX_TEXT_CHARS)?;
        let token_rows = args
            .get("tokens")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::invalid_record("tokens must be an array"))?;
        if token_rows.len() > persona_core::MAX_TOKENS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!(
                    "bake has {} tokens, over the bound of {}",
                    token_rows.len(),
                    persona_core::MAX_TOKENS
                ),
            ));
        }
        let mut tokens = Vec::with_capacity(token_rows.len());
        for row in token_rows {
            let secs = |field: &str| -> StoreResult<f64> {
                row.get(field).and_then(Value::as_f64).ok_or_else(|| {
                    StoreError::invalid_record(format!("token {field} must be a number"))
                })
            };
            tokens.push(persona_core::BakeToken {
                text: req_text(row, "text", MAX_TEXT_CHARS)?,
                whitespace: row
                    .get("whitespace")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                phonemes: req_text(row, "phonemes", persona_core::MAX_PHONEME_CHARS)?,
                start_seconds: secs("start_seconds")?,
                duration_seconds: secs("duration_seconds")?,
            });
        }
        let bake = persona_core::bake(&spec, &text, &tokens)
            .map_err(|e| StoreError::new("invalid_record", format!("bake refused: {e}")))?;
        let document = persona_core::bake_document(&spec, &bake);
        let file = self.persona_bake_file(&project_id, &bake_id);
        if file.exists() {
            return Err(StoreError::new(
                "conflict",
                format!("persona bake {bake_id} already exists in {project_id}"),
            ));
        }
        let envelope = args
            .get("envelope")
            .cloned()
            .ok_or_else(|| StoreError::invalid("envelope is required"))?;
        let bake_record = json!({
            "record_type": "meister_persona_bake",
            "schema_version": 1,
            "project_id": project_id,
            "persona_id": persona_id,
            "bake_id": bake_id,
            "format": persona_core::BAKE_FORMAT,
            "spec_sha256": spec.sha256,
            "status": "baked",
            "envelope": envelope,
            "bake": document,
        });
        let body = json!({
            "bake_id": bake_id,
            "persona_id": persona_id,
            "spec_sha256": spec.sha256,
            "frames": bake.frames.len(),
            "events": bake.events.len(),
        });
        Ok(Planned {
            write: Some((file, bake_record)),
            body,
        })
    }
}
