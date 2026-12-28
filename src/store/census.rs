//! The canon census and the system-spec validators it runs. (Split from `store.rs`, 2026-12-25.)

use super::descent::{census_cast, census_project};
use super::support::{req_arr, req_text, valid_id};
use super::*;

// ---------------------------------------------------------------
// The canon census
// ---------------------------------------------------------------

pub(super) struct Census {
    pub(super) body: Value,
    pub(super) checked: usize,
    pub(super) unverified: usize,
    /// The census does not describe the project's present state.
    pub(super) stale: bool,
    /// Why, when `stale`; empty otherwise.
    pub(super) stale_reason: String,
}

/// Decide staleness from the three hashes a census run knows: the
/// state it started on, the state it ended on, and (optionally)
/// the state a census the caller holds was run against. Returns
/// the reason when stale.
///
/// Two ways to be stale: the project changed while the census was
/// running, so its claims straddle two states; or the caller's
/// earlier census was run against a state that is no longer the
/// project's.
pub(super) fn staleness(before: &str, after: &str, prior: Option<&str>) -> Option<String> {
    if before != after {
        return Some(format!(
            "the project changed while the census ran (state {before} became {after})"
        ));
    }
    match prior {
        Some(prior) if prior != before => Some(format!(
            "the census recorded against state {prior} no longer describes the project \
             (state is now {before})"
        )),
        _ => None,
    }
}

pub(super) struct CensusBuilder {
    pub(super) checks: Vec<Value>,
    pub(super) failures: Vec<String>,
}

impl CensusBuilder {
    pub(super) fn new() -> Self {
        CensusBuilder {
            checks: Vec::new(),
            failures: Vec::new(),
        }
    }

    /// Record one claim. `verified` is the claim's truth as
    /// recomputed from its source; a false claim is also a named
    /// failure.
    pub(super) fn check(&mut self, claim: Claim) {
        if !claim.verified {
            self.failures
                .push(format!("{}: {}", claim.id, claim.detail));
        }
        self.checks.push(json!({
            "id": claim.id,
            "subject": claim.subject,
            "claim": claim.claim,
            "value": claim.value,
            "source_artifact": claim.source_artifact,
            "source_sha256": claim.source_sha256,
            "status": if claim.verified { "verified" } else { "unverified" },
            "detail": claim.detail,
        }));
    }
}

/// One census claim: what was asserted, the value it carried,
/// the source artifact its truth recomputes from (with the
/// SHA-256 that source must carry), and the recomputed verdict.
pub(super) struct Claim {
    pub(super) id: String,
    pub(super) subject: String,
    pub(super) claim: String,
    pub(super) value: Value,
    pub(super) source_artifact: String,
    pub(super) source_sha256: Option<String>,
    pub(super) verified: bool,
    pub(super) detail: String,
}

/// Verify one source artifact: resolve (relative paths resolve
/// against the project directory), bound, hash, compare.
pub(super) fn verify_source(
    project_dir: &Path,
    source_artifact: &str,
    expected_sha256: &str,
) -> (bool, String) {
    let path = if Path::new(source_artifact).is_absolute() {
        PathBuf::from(source_artifact)
    } else {
        project_dir.join(source_artifact)
    };
    let metadata = match fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return (false, format!("source unreadable: {e}")),
    };
    if metadata.len() > MAX_SOURCE_BYTES {
        return (false, "source exceeds the census byte bound".to_string());
    }
    match fs::read(&path) {
        Ok(bytes) => {
            let actual = sha256_hex(&bytes);
            if actual == expected_sha256 {
                (true, "source hash matches".to_string())
            } else {
                (false, format!("source hash mismatch: actual {actual}"))
            }
        }
        Err(e) => (false, format!("source unreadable: {e}")),
    }
}

/// Hash a record file the census itself read, for use as the
/// source hash of structural checks over that record.
pub(super) fn file_sha256(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if metadata.len() > MAX_RECORD_BYTES {
        return None;
    }
    fs::read(path).ok().map(|bytes| sha256_hex(&bytes))
}

impl Census {
    pub(super) fn run(store: &Store, project_id: &str, prior: Option<&str>) -> StoreResult<Census> {
        // The state is hashed before the first claim and again
        // after the last: a census is only as good as the state it
        // names, so a state that moved underneath it is reported,
        // not papered over.
        let state_hash = store.state_hash(project_id)?;
        let project = store.read_project(project_id)?;
        let project_dir = store.project_dir(project_id);
        let project_file = store.project_file(project_id);
        let project_sha = file_sha256(&project_file);
        let mut b = CensusBuilder::new();
        census_project(&mut b, &project, &project_dir, &project_sha);
        let cast = store.read_cast_records(project_id)?;
        let mut locks = 0usize;
        let mut governing_refs = 0usize;
        let mut chain_entries = 0usize;
        for record in &cast {
            let (l, g, m) = census_cast(&mut b, store, project_id, &project_dir, record);
            locks += l;
            governing_refs += g;
            chain_entries += m;
        }
        let systems = store.read_system_records(project_id)?;
        let mut census_extra = systems.clone();
        for family in ["scenes", "levels", "narrative"] {
            census_extra.extend(store.read_family_records(project_id, family)?);
        }
        let (references, duplicate_ids) =
            census_references(&mut b, store, project_id, &project, &cast, &census_extra);
        census_systems(&mut b, &project_dir, &systems);
        let (sanitization_hits, differentiation) =
            census_narrative_checks(&mut b, store, project_id, &project_dir, &cast)?;
        let stale_reason = staleness(&state_hash, &store.state_hash(project_id)?, prior);
        let stale = stale_reason.is_some();
        let stale_reason = stale_reason.unwrap_or_default();
        if stale {
            b.failures.push(format!("census_stale: {stale_reason}"));
        }
        let checked = b.checks.len();
        let unverified = b
            .checks
            .iter()
            .filter(|c| c["status"] == "unverified")
            .count();
        let body = json!({
            "project_id": project_id,
            "state_hash": state_hash,
            "stale": stale,
            "checked": checked,
            "unverified": unverified,
            "verdict": if unverified == 0 && !stale { "pass" } else { "review" },
            "counts": {
                "cast_records": cast.len(),
                "identity_locks": locks,
                "canon_facts": project["canon"].as_array().map_or(0, Vec::len),
                "governing_references": governing_refs,
                "media_chain_entries": chain_entries,
                "references_checked": references,
                "duplicate_record_ids": duplicate_ids,
                "system_records": systems.len(),
                "sanitization_hits": sanitization_hits,
                "unit_states": store.unit_state_counts(project_id),
            },
            "differentiation": differentiation,
            "checks": b.checks,
            "failures": b.failures,
        });
        Ok(Census {
            body,
            checked,
            unverified,
            stale,
            stale_reason,
        })
    }
}

/// NAR-05: sanitization and differentiation, as census claims
/// and reports.
///
/// Sanitization: when the project carries a `denylist.json`
/// record (`{terms: [...]}` — the teaching games' law: no
/// studio name, no real project, no real person in shipped
/// text), every shippable text field of the narrative records
/// is scanned: dialogue line text and choice labels, story
/// beat titles and quest titles. A hit is an unverified claim
/// locating the field; the text is never silently edited.
///
/// Differentiation: for each cast pair, a shared display name
/// is a collision outright (an unverified claim); descriptor
/// overlap is reported as a Jaccard number in the body — the
/// machine reports, the Owner decides.
pub(super) fn census_narrative_checks(
    b: &mut CensusBuilder,
    store: &Store,
    project_id: &str,
    project_dir: &Path,
    cast: &[Value],
) -> StoreResult<(usize, Vec<Value>)> {
    let mut hits = 0usize;
    let denylist_path = project_dir.join("denylist.json");
    if denylist_path.exists() {
        let raw = fs::read_to_string(&denylist_path)
            .map_err(|e| StoreError::io(format!("denylist unreadable: {e}")))?;
        let parsed: Value = serde_json::from_str(&raw).map_err(|e| {
            StoreError::invalid_record(format!("denylist record does not parse: {e}"))
        })?;
        let terms: Vec<String> = parsed
            .get("terms")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| t.as_str().map(|t| t.to_lowercase()))
                    .collect()
            })
            .unwrap_or_default();
        if !terms.is_empty() {
            for (rel, record) in store.read_family_records(project_id, "narrative")? {
                let mut fields: Vec<(String, String)> = Vec::new();
                if record.get("record_type").and_then(Value::as_str) == Some("meister_dialogue")
                    && let Some(lines) = record.get("lines").and_then(Value::as_array)
                {
                    for (i, line) in lines.iter().enumerate() {
                        if let Some(text) = line.get("text").and_then(Value::as_str) {
                            fields.push((format!("lines[{i}].text"), text.to_string()));
                        }
                        if let Some(choices) = line.get("choices").and_then(Value::as_array) {
                            for (j, choice) in choices.iter().enumerate() {
                                if let Some(label) = choice.get("label").and_then(Value::as_str) {
                                    fields.push((
                                        format!("lines[{i}].choices[{j}].label"),
                                        label.to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }
                if record.get("record_type").and_then(Value::as_str) == Some("meister_story_arc")
                    && let Some(beats) = record.get("beats").and_then(Value::as_array)
                {
                    for (i, beat) in beats.iter().enumerate() {
                        if let Some(title) = beat.get("title").and_then(Value::as_str) {
                            fields.push((format!("beats[{i}].title"), title.to_string()));
                        }
                        if let Some(quests) = beat.get("quests").and_then(Value::as_array) {
                            for (j, quest) in quests.iter().enumerate() {
                                if let Some(title) = quest.get("title").and_then(Value::as_str) {
                                    fields.push((
                                        format!("beats[{i}].quests[{j}].title"),
                                        title.to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }
                for (field, text) in &fields {
                    let lowered = text.to_lowercase();
                    for term in &terms {
                        if lowered.contains(term.as_str()) {
                            hits += 1;
                            b.check(Claim {
                                id: format!("sanitize:{rel}:{field}"),
                                subject: rel.clone(),
                                claim: "sanitization_hit: shipped text carries no denylisted term"
                                    .to_string(),
                                value: json!(term),
                                source_artifact: "denylist.json".to_string(),
                                source_sha256: None,
                                verified: false,
                                detail: format!(
                                    "denylisted term {term:?} found at {field} of {rel}"
                                ),
                            });
                        }
                    }
                }
            }
        }
    }
    // Differentiation over cast pairs.
    let descriptors = |record: &Value| -> Vec<String> {
        let identity = &record["identity"];
        if let Some(list) = identity.get("descriptors").and_then(Value::as_array) {
            return list
                .iter()
                .filter_map(|d| d.as_str().map(|d| d.to_lowercase()))
                .collect();
        }
        let mut tokens: Vec<String> = Vec::new();
        for key in ["display_name", "role"] {
            if let Some(text) = identity.get(key).and_then(Value::as_str) {
                for token in text.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
                    if !token.is_empty() {
                        tokens.push(token.to_string());
                    }
                }
            }
        }
        tokens.sort();
        tokens.dedup();
        tokens
    };
    let mut pairs: Vec<Value> = Vec::new();
    for i in 0..cast.len() {
        for j in (i + 1)..cast.len() {
            let (a, b_rec) = (&cast[i], &cast[j]);
            let a_id = a["character_id"].as_str().unwrap_or_default().to_string();
            let b_id = b_rec["character_id"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let a_name = a["identity"]["display_name"]
                .as_str()
                .unwrap_or(&a_id)
                .to_lowercase();
            let b_name = b_rec["identity"]["display_name"]
                .as_str()
                .unwrap_or(&b_id)
                .to_lowercase();
            let collision = a_name == b_name;
            if collision {
                b.check(Claim {
                    id: format!("differentiation:{a_id}:{b_id}"),
                    subject: a_id.clone(),
                    claim: "differentiation_collision: cast display names are distinct".to_string(),
                    value: json!(a_name),
                    source_artifact: format!("cast/{b_id}.json"),
                    source_sha256: None,
                    verified: false,
                    detail: format!(
                        "cast members {a_id} and {b_id} share the display name {a_name:?}"
                    ),
                });
            }
            let da = descriptors(a);
            let db = descriptors(b_rec);
            let set_a: std::collections::BTreeSet<&String> = da.iter().collect();
            let set_b: std::collections::BTreeSet<&String> = db.iter().collect();
            let shared = set_a.intersection(&set_b).count();
            let union = set_a.union(&set_b).count();
            let overlap = if union == 0 {
                0.0
            } else {
                (shared as f64 / union as f64 * 1000.0).round() / 1000.0
            };
            pairs.push(json!({
                "a": a_id,
                "b": b_id,
                "name_collision": collision,
                "descriptor_overlap": overlap,
            }));
        }
    }
    Ok((hits, pairs))
}

/// One reference-resolution claim (STORE-03, `canon_orphan`).
#[allow(clippy::too_many_arguments)]
pub(super) fn ref_claim(
    b: &mut CensusBuilder,
    character_id: &str,
    kind: &str,
    target: &str,
    rel: &str,
    sha: &Option<String>,
    resolved: bool,
    project_id: &str,
) {
    b.check(Claim {
        id: format!("cast:{character_id}:ref:{kind}"),
        subject: character_id.to_string(),
        claim: "canon_orphan: every id a record references resolves".to_string(),
        value: json!(target),
        source_artifact: rel.to_string(),
        source_sha256: sha.clone(),
        verified: resolved,
        detail: if resolved {
            format!("reference to {kind} {target} resolves")
        } else {
            format!(
                "{rel} references {kind} {target}, which does not resolve in project {project_id}"
            )
        },
    });
}

/// STORE-03: the reference graph and record-id uniqueness, as
/// census claims over the records the census already read.
///
/// `canon_orphan` — every id a record references resolves: a cast
/// record's project, each form's governing reference, and the
/// identity lock's form and governing reference (the lock's
/// governing reference must also be the locked form's own, the
/// D-1410 contract recomputed as a reference claim).
///
/// `record_id_duplicate` — `envelope.record_id` is unique per
/// project (audit item A13): one claim per record; every record
/// carrying a shared id is unverified, naming all its holders.
///
/// Returns (references checked, distinct duplicated record ids).
pub(super) fn census_references(
    b: &mut CensusBuilder,
    store: &Store,
    project_id: &str,
    project: &Value,
    cast: &[Value],
    extra: &[(String, Value)],
) -> (usize, usize) {
    let project_dir = store.project_dir(project_id);
    // Record-id uniqueness across the project's records.
    let mut holders: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut records: Vec<(String, Option<String>)> = Vec::new();
    let project_id_value = project["envelope"]["record_id"]
        .as_str()
        .map(str::to_string);
    if let Some(id) = &project_id_value {
        holders
            .entry(id.clone())
            .or_default()
            .push("project.json".to_string());
    }
    records.push(("project.json".to_string(), project_id_value));
    for record in cast {
        let character_id = record["character_id"].as_str().unwrap_or("?");
        let rel = format!("cast/{character_id}.json");
        let id = record["envelope"]["record_id"].as_str().map(str::to_string);
        if let Some(id) = &id {
            holders.entry(id.clone()).or_default().push(rel.clone());
        }
        records.push((rel, id));
    }
    for (rel, record) in extra {
        let id = record["envelope"]["record_id"].as_str().map(str::to_string);
        if let Some(id) = &id {
            holders.entry(id.clone()).or_default().push(rel.clone());
        }
        records.push((rel.clone(), id));
    }
    let duplicate_ids = holders.values().filter(|v| v.len() > 1).count();
    for (rel, id) in &records {
        let (verified, detail) = match id {
            None => (false, "record carries no envelope.record_id".to_string()),
            Some(id) => {
                let held_by = &holders[id];
                if held_by.len() > 1 {
                    (
                        false,
                        format!("record_id {id} is shared by {}", held_by.join(", ")),
                    )
                } else {
                    (true, format!("record_id {id} is unique in the project"))
                }
            }
        };
        b.check(Claim {
            id: format!("record:{rel}:record_id"),
            subject: project_id.to_string(),
            claim: "record_id_duplicate: envelope.record_id is unique per project".to_string(),
            value: json!(id),
            source_artifact: rel.clone(),
            source_sha256: file_sha256(&project_dir.join(rel)),
            verified,
            detail,
        });
    }
    // Reference resolution, per cast record.
    let mut references = 0usize;
    for record in cast {
        let character_id = record["character_id"].as_str().unwrap_or("?");
        let rel = format!("cast/{character_id}.json");
        let sha = file_sha256(&project_dir.join(&rel));
        let identity = &record["identity"];
        let governing_refs = identity["governing_references"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let governing: BTreeSet<&str> = governing_refs
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect();
        let forms = identity["forms"].as_array().cloned().unwrap_or_default();
        references += 1;
        let target = record["project_id"].as_str().unwrap_or("");
        ref_claim(
            b,
            character_id,
            "project",
            target,
            &rel,
            &sha,
            target == project_id,
            project_id,
        );
        for form in &forms {
            if let Some(g) = form["governing_reference_id"].as_str() {
                references += 1;
                ref_claim(
                    b,
                    character_id,
                    "form_governing",
                    g,
                    &rel,
                    &sha,
                    governing.contains(g),
                    project_id,
                );
            }
        }
        if let Some(lock) = record.get("identity_lock").filter(|v| !v.is_null()) {
            let locked_form = lock["form_id"]
                .as_str()
                .and_then(|fid| forms.iter().find(|f| f["form_id"].as_str() == Some(fid)));
            if let Some(fid) = lock["form_id"].as_str() {
                references += 1;
                ref_claim(
                    b,
                    character_id,
                    "lock_form",
                    fid,
                    &rel,
                    &sha,
                    locked_form.is_some(),
                    project_id,
                );
            }
            if let Some(g) = lock["governing_reference_id"].as_str() {
                references += 1;
                let resolved = governing.contains(g)
                    && locked_form.is_some_and(|f| f["governing_reference_id"].as_str() == Some(g));
                ref_claim(
                    b,
                    character_id,
                    "lock_governing",
                    g,
                    &rel,
                    &sha,
                    resolved,
                    project_id,
                );
            }
        }
    }
    (references, duplicate_ids)
}

/// The system kinds (SYS-02..07 plus style-canon/1 and, from
/// 2026-12-28, param_inject — the param-inject/1 drive profile). The
/// catalog's `meister_system_define` kind enum is these plus
/// `pack::PACK_SYSTEM_KIND` (RPG-01), the carrier for pack
/// records. `style_canon` (M1, 2026-12-01) carries a
/// style-canon/1 document as the record's spec, validated under
/// the SC1 loader law by `crate::style_canon`.
pub(crate) const SYSTEM_KINDS: &[&str] = &[
    "schedule",
    "flags",
    "progression_dag",
    "economy",
    "state_machine",
    "minigame",
    "style_canon",
    "param_inject",
    "faceparams_take",
];

pub(super) const MAX_FLAGS: usize = 1_024;
pub(super) const MAX_STATES: usize = 128;
pub(super) const MAX_TRANSITIONS: usize = 1_024;
pub(super) const MAX_EVENTS: usize = 1_024;
pub(super) const MAX_ECONOMY_ENTRIES: usize = 512;
pub(super) const MAX_FLOWS: usize = 1_024;
pub(super) const MAX_MINIGAME_INPUTS: usize = 64;

/// A graph refusal as a store refusal, code intact.
pub(super) fn graph_guard(result: Result<(), GraphError>) -> StoreResult<()> {
    result.map_err(|e| StoreError::new(e.code(), e.message()))
}

/// An integer field of a spec object. Floats are refused as
/// floats: JSON numbers that are not integers never coerce.
pub(super) fn spec_int(obj: &Value, field: &str, what: &str) -> StoreResult<i64> {
    match obj.get(field) {
        Some(Value::Number(n)) => n.as_i64().ok_or_else(|| {
            StoreError::invalid_record(format!("{what} {field} must be an integer, not a float"))
        }),
        Some(_) => Err(StoreError::invalid_record(format!(
            "{what} {field} must be an integer"
        ))),
        None => Err(StoreError::invalid_record(format!(
            "{what} needs an integer {field}"
        ))),
    }
}

/// Validate one system spec against its kind's contract. `flags`
/// is the project's declared-flag namespace (SYS-02 records),
/// which guards and schedule events must name.
pub(super) fn validate_system_spec(
    kind: &str,
    spec: &Value,
    flags: &BTreeSet<String>,
) -> StoreResult<()> {
    match kind {
        "flags" => validate_flags_spec(spec),
        "state_machine" => validate_state_machine_spec(spec, flags),
        "progression_dag" => validate_dag_spec(spec),
        "economy" => validate_economy_spec(spec),
        "schedule" => validate_schedule_spec(spec, flags),
        "minigame" => validate_minigame_spec(spec),
        "style_canon" => {
            crate::style_canon::validate_canon(spec).map_err(|e| StoreError::new(e.code, e.message))
        }
        "param_inject" => super::emit::validate_param_inject_spec(spec),
        "faceparams_take" => crate::faceparams::validate_take_spec(spec)
            .map_err(|e| StoreError::new(e.code, e.message)),
        _ => Err(StoreError::invalid(format!("unknown system kind {kind}"))),
    }
}

/// SYS-02 — declared flags: `id`, `type` in {bool, int},
/// `initial`, and integer bounds for `int` flags.
pub(super) fn validate_flags_spec(spec: &Value) -> StoreResult<()> {
    let list = req_arr(spec, "flags", MAX_FLAGS)?;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for flag in list {
        let id = valid_id(&req_text(flag, "id", MAX_ID_CHARS)?)?;
        if !seen.insert(id.clone()) {
            return Err(StoreError::new(
                "flag_duplicate",
                format!("flag {id} is declared twice"),
            ));
        }
        match req_text(flag, "type", MAX_ID_CHARS)?.as_str() {
            "bool" => {
                if !flag["initial"].is_boolean() {
                    return Err(StoreError::invalid_record(format!(
                        "bool flag {id} needs a boolean initial"
                    )));
                }
            }
            "int" => {
                let what = format!("int flag {id}");
                let min = spec_int(flag, "min", &what)?;
                let max = spec_int(flag, "max", &what)?;
                let initial = spec_int(flag, "initial", &what)?;
                if min > max {
                    return Err(StoreError::invalid_record(format!(
                        "int flag {id} has min {min} above max {max}"
                    )));
                }
                if initial < min || initial > max {
                    return Err(StoreError::invalid_record(format!(
                        "int flag {id} initial {initial} is outside [{min}, {max}]"
                    )));
                }
            }
            other => {
                return Err(StoreError::invalid_record(format!(
                    "flag {id} has unknown type {other}"
                )));
            }
        }
    }
    Ok(())
}

/// SYS-03 — a state machine: declared states, an initial state,
/// terminal states, and transitions whose endpoints are declared
/// and whose guards name declared flags. Every non-terminal
/// state must be reachable from the initial state.
pub(super) fn validate_state_machine_spec(
    spec: &Value,
    flags: &BTreeSet<String>,
) -> StoreResult<()> {
    let raw_states = req_arr(spec, "states", MAX_STATES)?;
    let mut states: Vec<String> = Vec::new();
    for state in raw_states {
        let raw = state
            .as_str()
            .ok_or_else(|| StoreError::invalid_record("states must be id strings"))?;
        let id = valid_id(raw)?;
        if states.contains(&id) {
            return Err(StoreError::invalid_record(format!(
                "state {id} is declared twice"
            )));
        }
        states.push(id);
    }
    if states.is_empty() {
        return Err(StoreError::invalid_record(
            "a state machine declares at least one state",
        ));
    }
    let initial = valid_id(&req_text(spec, "initial", MAX_ID_CHARS)?)?;
    if !states.contains(&initial) {
        return Err(StoreError::new(
            "state_undeclared",
            format!("initial state {initial} is not a declared state"),
        ));
    }
    let mut terminal: BTreeSet<String> = BTreeSet::new();
    if let Some(list) = spec.get("terminal") {
        let list = list
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("terminal must be an array of state ids"))?;
        for state in list {
            let raw = state
                .as_str()
                .ok_or_else(|| StoreError::invalid_record("terminal must be id strings"))?;
            let id = valid_id(raw)?;
            if !states.contains(&id) {
                return Err(StoreError::new(
                    "state_undeclared",
                    format!("terminal state {id} is not a declared state"),
                ));
            }
            terminal.insert(id);
        }
    }
    let transitions = req_arr(spec, "transitions", MAX_TRANSITIONS)?;
    let mut edges: Vec<(String, String)> = Vec::new();
    for transition in transitions {
        let from = valid_id(&req_text(transition, "from", MAX_ID_CHARS)?)?;
        let to = valid_id(&req_text(transition, "to", MAX_ID_CHARS)?)?;
        for (role, id) in [("from", &from), ("to", &to)] {
            if !states.contains(id) {
                return Err(StoreError::new(
                    "state_undeclared",
                    format!("transition {role} names undeclared state {id}"),
                ));
            }
        }
        if let Some(guard) = transition.get("guard") {
            let guard = guard.as_str().ok_or_else(|| {
                StoreError::invalid_record("a transition guard must be a flag id string")
            })?;
            if !flags.contains(guard) {
                return Err(StoreError::new(
                    "flag_undeclared",
                    format!("transition guard names undeclared flag {guard}"),
                ));
            }
        }
        edges.push((from, to));
    }
    let roots = std::slice::from_ref(&initial);
    graph_guard(graph::validate(&states, &edges, roots, false, false))?;
    let seen = graph::reachable(&states, &edges, roots);
    let lost: Vec<&str> = states
        .iter()
        .filter(|s| !seen.contains(*s) && !terminal.contains(*s))
        .map(String::as_str)
        .collect();
    if !lost.is_empty() {
        return Err(StoreError::new(
            "graph_unreachable",
            format!("states unreachable from {initial}: {}", lost.join(", ")),
        ));
    }
    Ok(())
}

/// SYS-04 — a progression DAG: unlock nodes with prerequisites.
/// Prerequisites must be declared, the graph must be acyclic,
/// and every node must be reachable from a root (declared via
/// `roots`, or the prerequisite-free nodes when undeclared).
pub(super) fn validate_dag_spec(spec: &Value) -> StoreResult<()> {
    let list = req_arr(spec, "nodes", graph::MAX_NODES)?;
    let mut ids: Vec<String> = Vec::new();
    for node in list {
        let id = valid_id(&req_text(node, "id", MAX_ID_CHARS)?)?;
        if ids.contains(&id) {
            return Err(StoreError::invalid_record(format!(
                "node {id} is declared twice"
            )));
        }
        ids.push(id);
    }
    // Edges point prerequisite -> dependent, the direction in
    // which reachability flows.
    let mut edges: Vec<(String, String)> = Vec::new();
    for node in list {
        let id = req_text(node, "id", MAX_ID_CHARS)?;
        if let Some(requires) = node.get("requires") {
            let requires = requires.as_array().ok_or_else(|| {
                StoreError::invalid_record("requires must be an array of node ids")
            })?;
            for req in requires {
                let req = req.as_str().ok_or_else(|| {
                    StoreError::invalid_record("requires entries must be node id strings")
                })?;
                edges.push((req.to_string(), id.clone()));
            }
        }
    }
    let recommended = dag_recommended_edges(list)?;
    if let Some((from, to)) = recommended.iter().find(|e| edges.contains(e)) {
        return Err(StoreError::invalid_record(format!(
            "{from} -> {to} is declared both required and recommended; an edge has one class"
        )));
    }
    let roots: Vec<String> = match spec.get("roots") {
        Some(list) => {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record("roots must be an array of node ids"))?;
            let mut roots = Vec::new();
            for root in list {
                let raw = root.as_str().ok_or_else(|| {
                    StoreError::invalid_record("roots entries must be node id strings")
                })?;
                roots.push(valid_id(raw)?);
            }
            roots
        }
        None => ids
            .iter()
            .filter(|id| !edges.iter().any(|(_, to)| to == *id))
            .cloned()
            .collect(),
    };
    // Hard edges alone decide reachability: a recommended edge
    // advises, never blocks (SYS-11a).
    graph_guard(graph::validate(&ids, &edges, &roots, true, true))?;
    if recommended.is_empty() {
        return Ok(());
    }
    // Advice must be followable: hard and recommended edges
    // together stay acyclic, and every endpoint is declared.
    let mut all = edges;
    all.extend(recommended);
    graph_guard(graph::validate(&ids, &all, &roots, true, false))
}

/// A progression_dag's recommended-prerequisite edges
/// (SYS-11a), prerequisite -> dependent, sorted and deduplicated.
/// Shape errors only; endpoint and cycle checks are the graph
/// validator's.
pub(super) fn dag_recommended_edges(nodes: &[Value]) -> StoreResult<Vec<(String, String)>> {
    let mut edges: Vec<(String, String)> = Vec::new();
    for node in nodes {
        let Some(recommends) = node.get("recommends") else {
            continue;
        };
        let id = req_text(node, "id", MAX_ID_CHARS)?;
        let recommends = recommends
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("recommends must be an array of node ids"))?;
        for rec in recommends {
            let rec = rec.as_str().ok_or_else(|| {
                StoreError::invalid_record("recommends entries must be node id strings")
            })?;
            edges.push((rec.to_string(), id.clone()));
        }
    }
    edges.sort();
    edges.dedup();
    Ok(edges)
}

/// An economy amount or bound (SYS-05). A float is its own
/// refusal: the combat law is integers and booleans, no floats.
pub(super) fn economy_int(obj: &Value, field: &str, what: &str) -> StoreResult<i64> {
    match obj.get(field) {
        Some(Value::Number(n)) => n.as_i64().ok_or_else(|| {
            StoreError::new(
                "economy_float",
                format!("{what} {field} must be an integer; floats are refused"),
            )
        }),
        Some(_) => Err(StoreError::invalid_record(format!(
            "{what} {field} must be an integer"
        ))),
        None => Err(StoreError::invalid_record(format!(
            "{what} needs an integer {field}"
        ))),
    }
}

/// A declared economy bound: absent is `economy_unbounded`.
pub(super) fn economy_bound(obj: &Value, field: &str, what: &str) -> StoreResult<i64> {
    match obj.get(field) {
        None => Err(StoreError::new(
            "economy_unbounded",
            format!("{what} declares no {field} bound; economy values are bounded integers"),
        )),
        Some(Value::Number(n)) => n.as_i64().ok_or_else(|| {
            StoreError::new(
                "economy_float",
                format!("{what} {field} must be an integer; floats are refused"),
            )
        }),
        Some(_) => Err(StoreError::invalid_record(format!(
            "{what} {field} must be an integer"
        ))),
    }
}

/// SYS-05 — an economy: currencies and resources with declared
/// integer bounds, and sources/sinks flowing declared ids in
/// integer amounts. Integers only.
pub(super) fn validate_economy_spec(spec: &Value) -> StoreResult<()> {
    let mut declared: BTreeSet<String> = BTreeSet::new();
    for family in ["currencies", "resources"] {
        if let Some(list) = spec.get(family) {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record(format!("{family} must be an array")))?;
            if list.len() > MAX_ECONOMY_ENTRIES {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!("{family} exceeds the bound of {MAX_ECONOMY_ENTRIES}"),
                ));
            }
            for entry in list {
                let id = valid_id(&req_text(entry, "id", MAX_ID_CHARS)?)?;
                if !declared.insert(id.clone()) {
                    return Err(StoreError::invalid_record(format!(
                        "economy id {id} is declared twice"
                    )));
                }
                let what = format!("economy entry {id}");
                let min = economy_bound(entry, "min", &what)?;
                let max = economy_bound(entry, "max", &what)?;
                if min > max {
                    return Err(StoreError::invalid_record(format!(
                        "economy entry {id} has min {min} above max {max}"
                    )));
                }
            }
        }
    }
    if declared.is_empty() {
        return Err(StoreError::invalid_record(
            "an economy declares at least one currency or resource",
        ));
    }
    for family in ["sources", "sinks"] {
        if let Some(list) = spec.get(family) {
            let list = list
                .as_array()
                .ok_or_else(|| StoreError::invalid_record(format!("{family} must be an array")))?;
            if list.len() > MAX_FLOWS {
                return Err(StoreError::new(
                    "bound_exceeded",
                    format!("{family} exceeds the bound of {MAX_FLOWS}"),
                ));
            }
            for flow in list {
                let target = req_text(flow, "currency", MAX_ID_CHARS)?;
                if !declared.contains(&target) {
                    return Err(StoreError::invalid_record(format!(
                        "{family} entry names undeclared currency {target}"
                    )));
                }
                economy_int(flow, "amount", &format!("{family} entry for {target}"))?;
            }
        }
    }
    Ok(())
}

/// SYS-06 — a schedule: time-ordered events over integer ticks.
/// Each event names a declared flag condition and an effect;
/// exclusive events may not share a tick.
pub(super) fn validate_schedule_spec(spec: &Value, flags: &BTreeSet<String>) -> StoreResult<()> {
    let events = req_arr(spec, "events", MAX_EVENTS)?;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut last_tick: Option<i64> = None;
    let mut exclusive: BTreeMap<i64, String> = BTreeMap::new();
    for event in events {
        let id = valid_id(&req_text(event, "id", MAX_ID_CHARS)?)?;
        if !seen.insert(id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "event {id} is declared twice"
            )));
        }
        let tick = spec_int(event, "tick", &format!("event {id}"))?;
        if tick < 0 {
            return Err(StoreError::invalid_record(format!(
                "event {id} has negative tick {tick}"
            )));
        }
        if let Some(last) = last_tick
            && tick < last
        {
            return Err(StoreError::invalid_record(format!(
                "events must be time-ordered: event {id} at tick {tick} follows tick {last}"
            )));
        }
        last_tick = Some(tick);
        let flag = req_text(event, "flag", MAX_ID_CHARS)?;
        if !flags.contains(&flag) {
            return Err(StoreError::new(
                "flag_undeclared",
                format!("event {id} names undeclared flag {flag}"),
            ));
        }
        req_text(event, "effect", MAX_TEXT_CHARS)?;
        if event.get("exclusive").and_then(Value::as_bool) == Some(true)
            && let Some(other) = exclusive.insert(tick, id.clone())
        {
            return Err(StoreError::invalid_record(format!(
                "exclusive events {other} and {id} overlap at tick {tick}"
            )));
        }
    }
    Ok(())
}

/// SYS-07 — a minigame: rules, inputs, and a judge named as an
/// artifact path plus SHA-256. Meister never runs the judge;
/// the census verifies the reference. The path is relative and
/// may not climb out of the project.
pub(super) fn validate_minigame_spec(spec: &Value) -> StoreResult<()> {
    if spec.get("rules").is_none_or(Value::is_null) {
        return Err(StoreError::invalid_record("a minigame names its rules"));
    }
    if let Some(inputs) = spec.get("inputs") {
        let inputs = inputs
            .as_array()
            .ok_or_else(|| StoreError::invalid_record("minigame inputs must be an array"))?;
        if inputs.len() > MAX_MINIGAME_INPUTS {
            return Err(StoreError::new(
                "bound_exceeded",
                format!("minigame inputs exceed the bound of {MAX_MINIGAME_INPUTS}"),
            ));
        }
    }
    let judge = spec.get("judge").filter(|v| v.is_object()).ok_or_else(|| {
        StoreError::invalid_record("a minigame names its judge as {path, sha256}")
    })?;
    let path = judge
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_PATH_CHARS)
        .ok_or_else(|| StoreError::invalid_record("judge path must be a non-empty string"))?;
    let path_ref = Path::new(path);
    if path_ref.is_absolute()
        || path_ref
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(StoreError::invalid_record(format!(
            "judge path {path} must be a relative path inside the project"
        )));
    }
    let _sha = judge
        .get("sha256")
        .and_then(Value::as_str)
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| StoreError::invalid_record("judge sha256 must be 64 hex characters"))?;
    Ok(())
}

/// SYS-07 — the census covers minigame judge references: the
/// judge artifact must carry the hash the record declares.
pub(super) fn census_systems(
    b: &mut CensusBuilder,
    project_dir: &Path,
    systems: &[(String, Value)],
) {
    for (_, record) in systems {
        if record["kind"].as_str() != Some("minigame") {
            continue;
        }
        let system_id = record["system_id"].as_str().unwrap_or("?");
        let judge = &record["spec"]["judge"];
        let source = judge["path"].as_str().unwrap_or("");
        let expected = judge["sha256"].as_str().unwrap_or("");
        let (ok, detail) = verify_source(project_dir, source, expected);
        b.check(Claim {
            id: format!("system:{system_id}:judge"),
            subject: system_id.to_string(),
            claim: "minigame judge artifact carries its recorded hash".to_string(),
            value: json!(expected),
            source_artifact: source.to_string(),
            source_sha256: Some(expected.to_string()),
            verified: ok,
            detail,
        });
    }
}

/// The (from, to) pairs of one scene-graph edge list (`edges`
/// or `links`); a missing list is empty, a malformed entry is
/// a shape refusal.
pub(super) fn scene_pairs(graph: &Value, field: &str) -> StoreResult<Vec<(String, String)>> {
    let Some(list) = graph.get(field) else {
        return Ok(Vec::new());
    };
    let list = list.as_array().ok_or_else(|| {
        StoreError::invalid_record(format!("scene graph {field} must be an array"))
    })?;
    let mut pairs = Vec::new();
    for entry in list {
        let from = entry["from"].as_str().ok_or_else(|| {
            StoreError::invalid_record(format!(
                "scene graph {field} entries name string from/to ids"
            ))
        })?;
        let to = entry["to"].as_str().ok_or_else(|| {
            StoreError::invalid_record(format!(
                "scene graph {field} entries name string from/to ids"
            ))
        })?;
        pairs.push((from.to_string(), to.to_string()));
    }
    Ok(pairs)
}

/// SYS-08, define-time shape: nodes carry unique valid ids;
/// edge and link lists are well-formed pairs. Structural truth
/// (dangling refs, cycles) is the validator's verdict, not the
/// define's — a scene may be authored before it is sound.
pub(super) fn scene_graph_shape(graph: &Value) -> StoreResult<()> {
    let nodes = graph["nodes"]
        .as_array()
        .ok_or_else(|| StoreError::invalid_record("scene graph nodes must be an array"))?;
    if nodes.len() > graph::MAX_NODES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "scene graph has {} nodes, over the bound of {}",
                nodes.len(),
                graph::MAX_NODES
            ),
        ));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for node in nodes {
        let raw = node["id"]
            .as_str()
            .ok_or_else(|| StoreError::invalid_record("scene graph nodes carry string ids"))?;
        let id = valid_id(raw)?;
        if !seen.insert(id.clone()) {
            return Err(StoreError::invalid_record(format!(
                "scene node {id} is declared twice"
            )));
        }
    }
    let total = scene_pairs(graph, "edges")?.len() + scene_pairs(graph, "links")?.len();
    if total > graph::MAX_EDGES {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "scene graph has {total} edges and links, over the bound of {}",
                graph::MAX_EDGES
            ),
        ));
    }
    Ok(())
}

/// SYS-08, the validator: SYS-01 checks plus orphan checks over
/// a stored scene graph, as a list of typed refusal codes (one
/// per refusal). Bounds first, then dangling references (edges
/// and dialogue-link placeholders alike), then the cycle check
/// a scene that declares itself acyclic must pass.
pub(super) fn scene_refusals(graph: &Value) -> Vec<String> {
    let refusal = |code: &str| vec![code.to_string()];
    if !graph.is_object() {
        return refusal("invalid_record");
    }
    let Some(nodes) = graph["nodes"].as_array() else {
        return refusal("invalid_record");
    };
    let mut ids: Vec<String> = Vec::new();
    for node in nodes {
        match node["id"].as_str() {
            Some(id) => ids.push(id.to_string()),
            None => return refusal("invalid_record"),
        }
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for id in &ids {
        if !seen.insert(id.as_str()) {
            return refusal("invalid_record");
        }
    }
    let (Ok(edges), Ok(links)) = (scene_pairs(graph, "edges"), scene_pairs(graph, "links")) else {
        return refusal("invalid_record");
    };
    if ids.len() > graph::MAX_NODES || edges.len() + links.len() > graph::MAX_EDGES {
        return refusal("bound_exceeded");
    }
    let declared: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut refusals: Vec<String> = Vec::new();
    for (from, to) in edges.iter().chain(links.iter()) {
        for end in [from, to] {
            if !declared.contains(end.as_str()) {
                refusals.push("graph_dangling_ref".to_string());
            }
        }
    }
    if graph["acyclic"].as_bool() == Some(true)
        && let Err(e) = graph::validate(&ids, &edges, &[], true, false)
    {
        refusals.push(e.code().to_string());
    }
    refusals
}
