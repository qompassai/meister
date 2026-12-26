//! Identity governance and identity locks (the canon model, encoded). (Split from `store.rs`, 2026-12-25.)

use super::support::{opt_text, req_arr, req_sha256, valid_id};
use super::*;

// ---------------------------------------------------------------
// Identity governance (the Light Show canon model, encoded)
// ---------------------------------------------------------------

/// One named reference object (`{id, path, sha256, source, ...}`).
pub(super) fn validate_reference(reference: &Value, kind_field: bool) -> StoreResult<String> {
    if !reference.is_object() {
        return Err(StoreError::invalid_record("reference must be an object"));
    }
    let id = valid_id(
        reference
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )
    .map_err(|_| StoreError::invalid_record("reference id is not a valid id"))?;
    opt_text(reference, "path", MAX_PATH_CHARS)?;
    req_sha256(reference, "sha256")?;
    opt_text(reference, "source", MAX_TEXT_CHARS)?;
    if kind_field {
        opt_text(reference, "kind", MAX_TEXT_CHARS)?;
    }
    Ok(id)
}

/// Validate one character identity record against the governance
/// rules. Pure structure and consistency — file/hash truth is
/// the census's layer.
pub(super) fn validate_identity(identity: &Value) -> StoreResult<()> {
    opt_text(identity, "display_name", MAX_NAME_CHARS)?;
    opt_text(identity, "role", MAX_TEXT_CHARS)?;
    let scheme = opt_text(identity, "model_scheme", MAX_TEXT_CHARS)?;
    if scheme != "two_model" && scheme != "single_model" {
        return Err(StoreError::invalid_record(
            "model_scheme must be two_model or single_model",
        ));
    }
    let refs = req_arr(identity, "governing_references", MAX_REFERENCES)?;
    if refs.is_empty() {
        return Err(StoreError::invalid_record(
            "governing_references must name at least one governing reference",
        ));
    }
    let mut ref_ids = BTreeSet::new();
    let mut canonical_refs = BTreeSet::new();
    for reference in refs {
        let id = validate_reference(reference, true)?;
        if !ref_ids.insert(id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "duplicate governing reference {id}"
            )));
        }
        match reference.get("status").and_then(Value::as_str) {
            Some("canonical") => {
                canonical_refs.insert(id);
            }
            Some("supporting") => {}
            _ => {
                return Err(StoreError::invalid_record(
                    "governing reference status must be canonical or supporting",
                ));
            }
        }
    }
    for field in ["appearance_references", "rig_references"] {
        let arr = req_arr(identity, field, MAX_REFERENCES)?;
        let mut seen = BTreeSet::new();
        for reference in arr {
            let id = validate_reference(reference, false)?;
            if !seen.insert(id.clone()) {
                return Err(StoreError::invalid_record(format!(
                    "duplicate {field} entry {id}"
                )));
            }
        }
    }
    validate_forms(identity, &scheme, &ref_ids, &canonical_refs)?;
    validate_media_chain(identity)?;
    validate_quarantine(identity)?;
    Ok(())
}

pub(super) fn validate_forms(
    identity: &Value,
    scheme: &str,
    ref_ids: &BTreeSet<String>,
    canonical_refs: &BTreeSet<String>,
) -> StoreResult<()> {
    let forms = req_arr(identity, "forms", MAX_FORMS)?;
    if forms.is_empty() {
        return Err(StoreError::invalid_record(
            "forms must carry at least one form",
        ));
    }
    let mut canonical_kinds: Vec<String> = Vec::new();
    for form in forms {
        if !form.is_object() {
            return Err(StoreError::invalid_record("form must be an object"));
        }
        valid_id(
            form.get("form_id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|_| StoreError::invalid_record("form_id is not a valid id"))?;
        valid_id(
            form.get("design_id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|_| StoreError::invalid_record("design_id is not a valid id"))?;
        let kind = opt_text(form, "kind", MAX_TEXT_CHARS)?;
        let governing = opt_text(form, "governing_reference_id", MAX_ID_CHARS)?;
        if !ref_ids.contains(&governing) {
            return Err(StoreError::invalid_record(format!(
                "form governing_reference_id {governing} is not a governing reference"
            )));
        }
        match form.get("canon_status").and_then(Value::as_str) {
            Some("canonical") => {
                if !canonical_refs.contains(&governing) {
                    return Err(StoreError::invalid_record(format!(
                        "canonical form is governed by non-canonical reference {governing}"
                    )));
                }
                if canonical_kinds.contains(&kind) {
                    return Err(StoreError::invalid_record(format!(
                        "two canonical forms of kind {kind}: one canonical model per kind"
                    )));
                }
                canonical_kinds.push(kind);
            }
            Some("quarantined") | Some("superseded") => {
                let quarantine = form
                    .get("quarantine")
                    .filter(|q| q.is_object())
                    .ok_or_else(|| {
                        StoreError::invalid_record(
                            "a non-canonical form must carry its quarantine record \
                             (reason + ruling_ref)",
                        )
                    })?;
                opt_text(quarantine, "reason", MAX_TEXT_CHARS)?;
                opt_text(quarantine, "ruling_ref", MAX_TEXT_CHARS)?;
            }
            _ => {
                return Err(StoreError::invalid_record(
                    "form canon_status must be canonical, quarantined, or superseded",
                ));
            }
        }
    }
    match scheme {
        "two_model" => {
            let mut kinds = canonical_kinds.clone();
            kinds.sort();
            if kinds != ["base", "grown"] {
                return Err(StoreError::invalid_record(
                    "two_model governance: exactly one canonical base form and one \
                     canonical grown form; every further design is quarantined",
                ));
            }
        }
        _ => {
            if canonical_kinds.len() != 1 {
                return Err(StoreError::invalid_record(
                    "single_model governance: exactly one canonical form",
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_media_chain(identity: &Value) -> StoreResult<()> {
    let chain = req_arr(identity, "media_chain", MAX_CHAIN_ENTRIES)?;
    for entry in chain {
        if !entry.is_object() {
            return Err(StoreError::invalid_record(
                "media chain entry must be an object",
            ));
        }
        opt_text(entry, "path", MAX_PATH_CHARS)?;
        opt_text(entry, "snapshot_id", MAX_TEXT_CHARS)?;
        req_sha256(entry, "sha256")?;
        match entry.get("status").and_then(Value::as_str) {
            Some("candidate") => {}
            Some("admitted") => {
                let verdict = opt_text(entry, "verdict", MAX_TEXT_CHARS)?;
                if verdict.eq_ignore_ascii_case("pending") {
                    return Err(StoreError::invalid_record(
                        "an admitted keeper needs a recorded verdict, not pending",
                    ));
                }
            }
            Some("quarantined") => {
                opt_text(entry, "verdict", MAX_TEXT_CHARS)?;
            }
            _ => {
                return Err(StoreError::invalid_record(
                    "media chain status must be candidate, admitted, or quarantined",
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn validate_quarantine(identity: &Value) -> StoreResult<()> {
    let arr = req_arr(identity, "quarantined_variants", MAX_REFERENCES)?;
    for variant in arr {
        if !variant.is_object() {
            return Err(StoreError::invalid_record(
                "quarantined variant must be an object",
            ));
        }
        valid_id(
            variant
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
        .map_err(|_| StoreError::invalid_record("quarantined variant id is invalid"))?;
        opt_text(variant, "path", MAX_PATH_CHARS)?;
        req_sha256(variant, "sha256")?;
        opt_text(variant, "reason", MAX_TEXT_CHARS)?;
        opt_text(variant, "ruling_ref", MAX_TEXT_CHARS)?;
    }
    Ok(())
}

// ---------------------------------------------------------------
// Identity locks (D-1410)
// ---------------------------------------------------------------

/// A sourced lock component: `{description, source_artifact,
/// source_sha256}`.
pub(super) fn validate_sourced(obj: &Value, field: &str) -> StoreResult<()> {
    let component = obj
        .get(field)
        .filter(|v| v.is_object())
        .ok_or_else(|| StoreError::invalid_record(format!("lock {field} must be an object")))?;
    opt_text(component, "description", MAX_TEXT_CHARS)
        .map_err(|_| StoreError::invalid_record(format!("lock {field}.description is required")))?;
    opt_text(component, "source_artifact", MAX_PATH_CHARS).map_err(|_| {
        StoreError::invalid_record(format!("lock {field}.source_artifact is required"))
    })?;
    req_sha256(component, "source_sha256")
        .map_err(|_| StoreError::invalid_record(format!("lock {field}.source_sha256 invalid")))?;
    Ok(())
}

/// Validate a lock against the identity it locks. The lock is a
/// hard gate: every D-1410 dimension must be present and sourced,
/// and it must name the identity's canonical form and that
/// form's governing reference.
pub(super) fn validate_lock(lock: &Value, identity: &Value) -> StoreResult<()> {
    let form_id = opt_text(lock, "form_id", MAX_ID_CHARS)?;
    let governing = opt_text(lock, "governing_reference_id", MAX_ID_CHARS)?;
    let forms = identity["forms"].as_array().cloned().unwrap_or_default();
    let form = forms
        .iter()
        .find(|f| f["form_id"].as_str() == Some(form_id.as_str()))
        .ok_or_else(|| StoreError::invalid_record(format!("lock names unknown form {form_id}")))?;
    if form["canon_status"].as_str() != Some("canonical") {
        return Err(StoreError::invalid_record(format!(
            "lock names form {form_id}, which is not the canonical form"
        )));
    }
    if form["governing_reference_id"].as_str() != Some(governing.as_str()) {
        return Err(StoreError::invalid_record(format!(
            "lock governing_reference_id {governing} does not govern form {form_id}"
        )));
    }
    validate_sourced(lock, "silhouette")?;
    validate_sourced(lock, "face_proportions")?;
    validate_sourced(lock, "body_proportions")?;
    let palette = req_arr(lock, "palette", MAX_PALETTE_ENTRIES)?;
    if palette.is_empty() {
        return Err(StoreError::invalid_record(
            "lock palette must carry at least one colour",
        ));
    }
    for colour in palette {
        opt_text(colour, "name", MAX_TEXT_CHARS)?;
        let hex = opt_text(colour, "hex", 7)?;
        let bytes = hex.as_bytes();
        if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
        {
            return Err(StoreError::invalid_record(format!(
                "palette hex {hex:?} is not #RRGGBB"
            )));
        }
        opt_text(colour, "source_artifact", MAX_PATH_CHARS)?;
        req_sha256(colour, "source_sha256")?;
    }
    let thumb = lock
        .get("thumbnail_recognizability")
        .filter(|v| v.is_object())
        .ok_or_else(|| {
            StoreError::invalid_record("lock thumbnail_recognizability must be an object")
        })?;
    for dim in ["width_px", "height_px"] {
        let v = thumb.get(dim).and_then(Value::as_u64).ok_or_else(|| {
            StoreError::invalid_record(format!("thumbnail {dim} must be an integer"))
        })?;
        if !(8..=512).contains(&v) {
            return Err(StoreError::invalid_record(format!(
                "thumbnail {dim} must be within 8..=512"
            )));
        }
    }
    if thumb.get("recognisable").and_then(Value::as_bool) != Some(true) {
        return Err(StoreError::invalid_record(
            "thumbnail_recognizability.recognisable must be true to lock: \
             a thumbnail that does not read as the character cannot be locked",
        ));
    }
    opt_text(thumb, "evidence", MAX_TEXT_CHARS)?;
    opt_text(thumb, "source_artifact", MAX_PATH_CHARS)?;
    req_sha256(thumb, "source_sha256")?;
    opt_text(lock, "ruling", MAX_TEXT_CHARS)?;
    Ok(())
}
