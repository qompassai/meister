//! Character-production coordination and fitting review.
//!
//! A character production is one JSON record under
//! `<root>/productions/`, persisted through the store's own
//! patterns (see `store`): every validation runs read-only in
//! a plan, the write commits atomically under the store lock
//! via `Store::mutate`, and a refused call writes nothing.
//!
//! The production graph has four specialist branches — head,
//! body, hair, garments. Exactly one branch writes at a time:
//! submitting a branch claims the single writer slot, and the
//! slot is released only when the review tool decides that
//! branch. A branch is approved only through the review tool,
//! and only when its submission carries a matched comparison
//! reference. `resume` returns the saved record exactly as it
//! stands on disk, so a run can be picked up where it stopped.
//!
//! Fitting review extends the same discipline to character
//! fits: paired-view comparison records (fit preview against
//! review sheet), weakest-crop flagging, and held-out-view
//! checks. A fit review approves only at the required round
//! with every checklist item `Pass`, no comparison item `Fail`
//! or `NotRun` outstanding, a recorded comparison for every
//! branch, and a passing held-out view — the shotplan review
//! law (a check not run blocks exactly as a check failed)
//! applied to character fits.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::store::{Planned, Store, StoreError, StoreResult, arg_id, read_json_file, req_text};

/// The four specialist branches, in production order.
pub const BRANCHES: [&str; 4] = ["head", "body", "hair", "garments"];

const FIT_CHECKLIST_ITEMS: usize = 6;
const MIN_FIT_REVIEW_ROUNDS: u64 = 3;
const MAX_COMPARISONS: usize = 64;
const MAX_NAME_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 500;
const MAX_REF_CHARS: usize = 1024;

fn production_file(store: &Store, production_id: &str) -> PathBuf {
    store
        .root()
        .join("productions")
        .join(format!("{production_id}.json"))
}

fn load(store: &Store, production_id: &str) -> StoreResult<Value> {
    read_json_file(&production_file(store, production_id))?.ok_or_else(|| {
        StoreError::new(
            "not_found",
            format!("no character production {production_id}"),
        )
    })
}

fn envelope(args: &Value) -> StoreResult<Value> {
    args.get("envelope")
        .cloned()
        .ok_or_else(|| StoreError::invalid("envelope is required"))
}

fn branch_arg(args: &Value) -> StoreResult<String> {
    let branch = req_text(args, "branch", MAX_NAME_CHARS)?;
    if BRANCHES.contains(&branch.as_str()) {
        Ok(branch)
    } else {
        Err(StoreError::new(
            "unknown_branch",
            format!(
                "branch {branch:?} refused (unknown_branch); the branches are \
                 head, body, hair, garments"
            ),
        ))
    }
}

fn branch_state(production: &Value, branch: &str) -> String {
    production["branches"]
        .as_array()
        .and_then(|branches| {
            branches
                .iter()
                .find(|b| b["branch"].as_str() == Some(branch))
        })
        .and_then(|b| b["state"].as_str())
        .unwrap_or("NotStarted")
        .to_string()
}

fn set_branch(production: &mut Value, branch: &str, state: &str, submission: Value) {
    if let Some(branches) = production["branches"].as_array_mut() {
        for entry in branches.iter_mut() {
            if entry["branch"].as_str() == Some(branch) {
                entry["state"] = json!(state);
                entry["submission"] = submission;
                return;
            }
        }
    }
}

fn approved_branches(production: &Value) -> usize {
    BRANCHES
        .iter()
        .filter(|branch| branch_state(production, branch) == "Approved")
        .count()
}

fn req_ref(args: &Value, field: &str, code: &'static str, why: &str) -> StoreResult<String> {
    args.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_REF_CHARS)
        .map(str::to_string)
        .ok_or_else(|| StoreError::new(code, why.to_string()))
}

/// `meister_production_create`: open a character production —
/// id, title and character name; all four branches
/// `NotStarted`, no writer, no comparisons, fit not reviewed.
pub fn create(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_create(store, args))
}

fn plan_create(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let title = req_text(args, "title", MAX_NAME_CHARS)?;
    let character = req_text(args, "character", MAX_NAME_CHARS)?;
    let file = production_file(store, &production_id);
    if file.exists() {
        return Err(StoreError::new(
            "conflict",
            format!("character production {production_id} already exists"),
        ));
    }
    let record = json!({
        "record_type": "meister_production",
        "schema_version": 1,
        "production_id": production_id,
        "title": title,
        "character": character,
        "branches": BRANCHES.iter().map(|branch| json!({
            "branch": branch, "state": "NotStarted", "submission": Value::Null,
        })).collect::<Vec<_>>(),
        "writer": Value::Null,
        "comparisons": [],
        "fit_review_rounds": [],
        "fit_status": "NotRun",
        "status": "InProduction",
        "envelope": envelope(args)?,
    });
    Ok(Planned {
        write: Some((file, record)),
        body: json!({
            "production_id": production_id,
            "title": title,
            "character": character,
            "branches": BRANCHES,
            "status": "InProduction",
        }),
    })
}

/// `meister_production_branch_submit`: submit one branch for
/// approval. Submitting claims the single writer slot: while a
/// branch is under review, a submission from any other branch
/// is refused by name (`single_writer`). A submission must
/// carry its artefact reference and a matched comparison
/// reference — no comparison, no submission.
pub fn branch_submit(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_branch_submit(store, args))
}

fn plan_branch_submit(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let branch = branch_arg(args)?;
    let mut production = load(store, &production_id)?;
    if production["status"].as_str() == Some("Approved") {
        return Err(StoreError::new(
            "conflict",
            format!("production {production_id} is Approved; its branches are closed"),
        ));
    }
    if branch_state(&production, &branch) != "NotStarted" {
        return Err(StoreError::new(
            "conflict",
            format!(
                "branch {branch} is {}; only a NotStarted branch can be submitted",
                branch_state(&production, &branch)
            ),
        ));
    }
    if let Some(writer) = production["writer"].as_str() {
        return Err(StoreError::new(
            "single_writer",
            format!(
                "branch {branch} cannot write: branch {writer} is the active writer \
                 (one writer at a time); {writer} must be decided by \
                 meister_production_review before another branch submits"
            ),
        ));
    }
    let artefact_ref = req_ref(
        args,
        "artefact_ref",
        "artefact_required",
        "a branch submission requires an artefact_ref",
    )?;
    let comparison_ref = req_ref(
        args,
        "comparison_ref",
        "comparison_required",
        "a branch submission requires a comparison_ref: the matched comparison \
         attached as approval evidence (no comparison, no submission)",
    )?;
    let note = match args.get("note") {
        None => String::new(),
        Some(value) => value
            .as_str()
            .map(str::trim)
            .filter(|s| s.chars().count() <= MAX_TEXT_CHARS)
            .ok_or_else(|| StoreError::invalid("note must be a string of at most 500 chars"))?
            .to_string(),
    };
    set_branch(
        &mut production,
        &branch,
        "Submitted",
        json!({"artefact_ref": artefact_ref, "comparison_ref": comparison_ref, "note": note}),
    );
    production["writer"] = json!(branch);
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "branch": branch,
            "state": "Submitted",
            "writer": branch,
            "status": "InProduction",
        }),
    })
}

/// `meister_production_review`: decide one submitted branch —
/// the only route to a branch `Approved`. Approval requires
/// the submission's matched comparison evidence to still be
/// attached. Either decision releases the writer slot. When
/// the last branch is approved the production is `Approved`.
pub fn review(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_review(store, args))
}

fn plan_review(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let branch = branch_arg(args)?;
    let decision = req_text(args, "decision", MAX_NAME_CHARS)?;
    if !["Approve", "Reject"].contains(&decision.as_str()) {
        return Err(StoreError::invalid(format!(
            "decision must be Approve or Reject, got {decision:?}"
        )));
    }
    let mut production = load(store, &production_id)?;
    if branch_state(&production, &branch) != "Submitted" {
        return Err(StoreError::new(
            "branch_not_submitted",
            format!(
                "branch {branch} is {}; approval is the review tool's act on a \
                 Submitted branch only",
                branch_state(&production, &branch)
            ),
        ));
    }
    if decision == "Approve" {
        let comparison = production["branches"]
            .as_array()
            .and_then(|branches| {
                branches
                    .iter()
                    .find(|b| b["branch"].as_str() == Some(branch.as_str()))
            })
            .and_then(|b| b["submission"]["comparison_ref"].as_str())
            .unwrap_or("");
        if comparison.is_empty() {
            return Err(StoreError::new(
                "comparison_required",
                format!(
                    "branch {branch} cannot be approved: its submission carries no \
                     matched comparison evidence"
                ),
            ));
        }
        let submission = production["branches"]
            .as_array()
            .and_then(|branches| {
                branches
                    .iter()
                    .find(|b| b["branch"].as_str() == Some(branch.as_str()))
            })
            .map(|b| b["submission"].clone())
            .unwrap_or(Value::Null);
        set_branch(&mut production, &branch, "Approved", submission);
    } else {
        set_branch(&mut production, &branch, "NotStarted", Value::Null);
    }
    production["writer"] = Value::Null;
    let approved = approved_branches(&production);
    if approved == BRANCHES.len() {
        production["status"] = json!("Approved");
    }
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "branch": branch,
            "decision": decision,
            "approved_branches": approved,
            "status": if approved == BRANCHES.len() { "Approved" } else { "InProduction" },
        }),
    })
}

/// `meister_production_resume`: return the saved production
/// record exactly as it stands on disk — branches, writer,
/// comparisons and fit rounds — so a saved run resumes from
/// its recorded state, nothing recomputed or normalised.
pub fn resume(store: &Store, args: &Value) -> StoreResult<Value> {
    let production_id = arg_id(args, "production_id")?;
    load(store, &production_id)
}

/// `meister_production_compare`: record one paired-view
/// comparison for a branch — the fit preview against the
/// review sheet — with its result, an optional weakest-crop
/// flag, and whether this view was held out from the fitting
/// work (a held-out view is evidence the fit was not tuned
/// against).
pub fn compare(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_compare(store, args))
}

fn plan_compare(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let branch = branch_arg(args)?;
    let mut production = load(store, &production_id)?;
    if production["fit_status"].as_str() == Some("Approved") {
        return Err(StoreError::new(
            "conflict",
            format!("production {production_id} fit is Approved; its comparisons are closed"),
        ));
    }
    let fit_preview_ref = req_ref(
        args,
        "fit_preview_ref",
        "comparison_required",
        "a comparison requires a fit_preview_ref (the fit-preview side of the pair)",
    )?;
    let review_sheet_ref = req_ref(
        args,
        "review_sheet_ref",
        "comparison_required",
        "a comparison requires a review_sheet_ref (the review-sheet side of the pair)",
    )?;
    let result = req_text(args, "result", MAX_NAME_CHARS)?;
    if !["Pass", "Fail", "NotRun"].contains(&result.as_str()) {
        return Err(StoreError::invalid(format!(
            "result must be Pass, Fail or NotRun, got {result:?}"
        )));
    }
    let held_out = match args.get("held_out") {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| StoreError::invalid("held_out must be a boolean"))?,
    };
    let weakest_crop = match args.get("weakest_crop") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().count() <= MAX_TEXT_CHARS)
                .ok_or_else(|| {
                    StoreError::invalid_record(
                        "weakest_crop must be a non-empty string naming the flagged crop",
                    )
                })?
                .to_string(),
        ),
    };
    let comparisons = production["comparisons"]
        .as_array_mut()
        .ok_or_else(|| StoreError::invalid_record("production comparisons are not an array"))?;
    if comparisons.len() >= MAX_COMPARISONS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!(
                "{} comparisons exceeds the bound of {MAX_COMPARISONS}",
                comparisons.len()
            ),
        ));
    }
    comparisons.push(json!({
        "branch": branch,
        "fit_preview_ref": fit_preview_ref,
        "review_sheet_ref": review_sheet_ref,
        "result": result,
        "held_out": held_out,
        "weakest_crop": weakest_crop,
    }));
    let count = comparisons.len();
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "branch": branch,
            "result": result,
            "weakest_flagged": weakest_crop.is_some(),
            "comparison_count": count,
        }),
    })
}

/// `meister_production_fit_review`: record one fit review
/// round — a 6-item checklist (each `Pass` | `Fail` |
/// `NotRun`) and the evidence reference. The fit is
/// `Approved` only when rounds >= 3, the latest checklist is
/// all `Pass`, no recorded comparison is `Fail` or `NotRun`,
/// every branch carries a comparison, and a held-out view
/// has passed. The answer names every blocking item.
pub fn fit_review(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_fit_review(store, args))
}

fn plan_fit_review(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let mut production = load(store, &production_id)?;
    if production["fit_status"].as_str() == Some("Approved") {
        return Err(StoreError::new(
            "conflict",
            format!("production {production_id} fit is already Approved"),
        ));
    }
    let checklist = args
        .get("checklist")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("checklist must be an array of 6 results"))?;
    if checklist.len() != FIT_CHECKLIST_ITEMS {
        return Err(StoreError::invalid_record(format!(
            "checklist must carry exactly {FIT_CHECKLIST_ITEMS} results, got {}",
            checklist.len()
        )));
    }
    for (i, item) in checklist.iter().enumerate() {
        let result = item.as_str().unwrap_or("");
        if !["Pass", "Fail", "NotRun"].contains(&result) {
            return Err(StoreError::invalid_record(format!(
                "checklist item {} must be Pass, Fail or NotRun, got {result:?}",
                i + 1
            )));
        }
    }
    let evidence_ref = req_ref(
        args,
        "evidence_ref",
        "evidence_required",
        "a fit review round requires an evidence_ref (the review sheet of record)",
    )?;
    let round = production["fit_review_rounds"]
        .as_array()
        .map(|rounds| rounds.len() as u64 + 1)
        .unwrap_or(1);
    production["fit_review_rounds"]
        .as_array_mut()
        .ok_or_else(|| StoreError::invalid_record("production fit_review_rounds are not an array"))?
        .push(json!({
            "round": round,
            "checklist": checklist.clone(),
            "evidence_ref": evidence_ref,
        }));
    let mut blocking: Vec<String> = Vec::new();
    if round < MIN_FIT_REVIEW_ROUNDS {
        blocking.push(format!(
            "rounds {round} < {MIN_FIT_REVIEW_ROUNDS} (the fit review loop runs at \
             least {MIN_FIT_REVIEW_ROUNDS} rounds before Approved)"
        ));
    }
    for (i, item) in checklist.iter().enumerate() {
        match item.as_str() {
            Some("Fail") => blocking.push(format!("checklist item {}: Fail", i + 1)),
            Some("NotRun") => blocking.push(format!(
                "checklist item {}: NotRun (a check not run blocks exactly as a fail)",
                i + 1
            )),
            _ => {}
        }
    }
    let comparisons = production["comparisons"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for (i, comparison) in comparisons.iter().enumerate() {
        match comparison["result"].as_str() {
            Some("Fail") => blocking.push(format!(
                "comparison {} (branch {}): Fail",
                i + 1,
                comparison["branch"].as_str().unwrap_or("?")
            )),
            Some("NotRun") => blocking.push(format!(
                "comparison {} (branch {}): NotRun (a check not run blocks exactly as a fail)",
                i + 1,
                comparison["branch"].as_str().unwrap_or("?")
            )),
            _ => {}
        }
    }
    for branch in BRANCHES {
        if !comparisons
            .iter()
            .any(|c| c["branch"].as_str() == Some(branch))
        {
            blocking.push(format!("branch {branch}: no comparison recorded"));
        }
    }
    if !comparisons
        .iter()
        .any(|c| c["held_out"].as_bool() == Some(true) && c["result"].as_str() == Some("Pass"))
    {
        blocking.push("held-out view check: no held-out comparison has passed".to_string());
    }
    let approved = blocking.is_empty();
    if approved {
        production["fit_status"] = json!("Approved");
    }
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "round": round,
            "approved": approved,
            "fit_status": if approved { "Approved" } else { "NotRun" },
            "blocking": blocking,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_store(name: &str) -> (Store, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("meister-production-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        (Store::new(root.clone()), root)
    }

    fn envelope() -> Value {
        json!({"record_id": "rec-1", "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "production tests"})
    }

    fn create_args() -> Value {
        json!({"envelope": envelope(), "production_id": "hero-01",
               "title": "Hero One", "character": "Hero"})
    }

    fn submit(store: &Store, branch: &str) -> StoreResult<Value> {
        branch_submit(
            store,
            &json!({"envelope": envelope(), "production_id": "hero-01",
                    "branch": branch,
                    "artefact_ref": format!("artefacts/{branch}.png"),
                    "comparison_ref": format!("comparisons/{branch}-pair.png"),
                    "note": "ready for review"}),
        )
    }

    fn decide(store: &Store, branch: &str, decision: &str) -> StoreResult<Value> {
        review(
            store,
            &json!({"envelope": envelope(), "production_id": "hero-01",
                    "branch": branch, "decision": decision}),
        )
    }

    fn compare_args(branch: &str, result: &str, held_out: bool) -> Value {
        json!({"envelope": envelope(), "production_id": "hero-01",
               "branch": branch,
               "fit_preview_ref": format!("fits/{branch}-preview.png"),
               "review_sheet_ref": format!("sheets/{branch}-sheet.png"),
               "result": result, "held_out": held_out})
    }

    fn all_pass() -> Value {
        Value::Array(vec![Value::from("Pass"); FIT_CHECKLIST_ITEMS])
    }

    fn fit_round(store: &Store, checklist: Value) -> StoreResult<Value> {
        fit_review(
            store,
            &json!({"envelope": envelope(), "production_id": "hero-01",
                    "checklist": checklist, "evidence_ref": "sheets/fit-review.png"}),
        )
    }

    // ---------- M1: the coordination graph ----------

    #[test]
    fn four_branch_production_runs_end_to_end() {
        let (store, root) = temp_store("e2e");
        create(&store, &create_args()).expect("create");
        for branch in BRANCHES {
            let body = submit(&store, branch).expect("submit");
            assert_eq!(body["state"], json!("Submitted"));
            assert_eq!(body["writer"], json!(branch));
            let body = decide(&store, branch, "Approve").expect("approve");
            assert_eq!(body["decision"], json!("Approve"));
        }
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(saved["status"], json!("Approved"));
        assert_eq!(approved_branches(&saved), 4);
        assert_eq!(saved["writer"], Value::Null);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_write_is_refused_by_name() {
        let (store, root) = temp_store("writer");
        create(&store, &create_args()).expect("create");
        submit(&store, "head").expect("head submits");
        let err = submit(&store, "body").expect_err("a second writer must refuse");
        assert_eq!(err.code, "single_writer");
        assert!(err.message.contains("head"), "{}", err.message);
        assert!(err.message.contains("body"), "{}", err.message);
        // The refused call wrote nothing: body is still NotStarted.
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(branch_state(&saved, "body"), "NotStarted");
        assert_eq!(saved["writer"], json!("head"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn approval_only_via_review_with_comparison_evidence() {
        let (store, root) = temp_store("approval");
        create(&store, &create_args()).expect("create");
        // No submission, no approval.
        let err = decide(&store, "head", "Approve").expect_err("unsubmitted must refuse");
        assert_eq!(err.code, "branch_not_submitted");
        // No comparison attached, no submission.
        let err = branch_submit(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01",
                    "branch": "head", "artefact_ref": "artefacts/head.png"}),
        )
        .expect_err("a submission without a comparison must refuse");
        assert_eq!(err.code, "comparison_required");
        // Submitting does not approve; only the review tool does.
        submit(&store, "head").expect("submit");
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(branch_state(&saved, "head"), "Submitted");
        // A rejection returns the branch to NotStarted and frees the writer.
        decide(&store, "head", "Reject").expect("reject");
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(branch_state(&saved, "head"), "NotStarted");
        assert_eq!(saved["writer"], Value::Null);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_branch_is_refused_by_name() {
        let (store, root) = temp_store("branch");
        create(&store, &create_args()).expect("create");
        let err = submit(&store, "wings").expect_err("a foreign branch must refuse");
        assert_eq!(err.code, "unknown_branch");
        assert!(err.message.contains("wings"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resume_reproduces_saved_state_exactly() {
        let (store, root) = temp_store("resume");
        create(&store, &create_args()).expect("create");
        submit(&store, "head").expect("submit");
        compare(&store, &compare_args("head", "Pass", true)).expect("compare");
        let first = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("first resume");
        // A fresh store over the same root sees the identical record.
        let reopened = Store::new(root.clone());
        let second = resume(
            &reopened,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("second resume");
        assert_eq!(first, second);
        assert_eq!(first["writer"], json!("head"));
        assert_eq!(branch_state(&first, "head"), "Submitted");
        assert_eq!(first["comparisons"].as_array().map(Vec::len), Some(1));
        let err = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "ghost"}),
        )
        .expect_err("a missing production must refuse");
        assert_eq!(err.code, "not_found");
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---------- M2: fitting review instruments ----------

    #[test]
    fn weakest_crop_is_flagged_on_the_comparison() {
        let (store, root) = temp_store("weakest");
        create(&store, &create_args()).expect("create");
        let mut args = compare_args("hair", "Pass", false);
        args["weakest_crop"] = json!("hairline-left crop");
        let body = compare(&store, &args).expect("compare");
        assert_eq!(body["weakest_flagged"], json!(true));
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(
            saved["comparisons"][0]["weakest_crop"],
            json!("hairline-left crop")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fit_review_cannot_approve_with_a_fail_or_a_not_run_outstanding() {
        let (store, root) = temp_store("fit-refuse");
        create(&store, &create_args()).expect("create");
        for branch in BRANCHES {
            compare(&store, &compare_args(branch, "Pass", branch == "head")).expect("compare");
        }
        // Round 1: a checklist Fail blocks, by name.
        let mut with_fail = vec!["Pass"; FIT_CHECKLIST_ITEMS];
        with_fail[2] = "Fail";
        let body = fit_round(&store, json!(with_fail)).expect("round records");
        assert_eq!(body["approved"], json!(false));
        assert!(
            body["blocking"]
                .to_string()
                .contains("checklist item 3: Fail"),
            "{body}"
        );
        // Round 2: a checklist NotRun blocks exactly as a fail.
        let mut with_not_run = vec!["Pass"; FIT_CHECKLIST_ITEMS];
        with_not_run[4] = "NotRun";
        let body = fit_round(&store, json!(with_not_run)).expect("round records");
        assert_eq!(body["approved"], json!(false));
        assert!(
            body["blocking"]
                .to_string()
                .contains("checklist item 5: NotRun"),
            "{body}"
        );
        // Round 3: all Pass in the checklist, but a NotRun comparison
        // recorded now still blocks approval.
        compare(&store, &compare_args("body", "NotRun", false)).expect("compare");
        let body = fit_round(&store, all_pass()).expect("round records");
        assert_eq!(body["approved"], json!(false));
        assert!(
            body["blocking"]
                .to_string()
                .contains("comparison 5 (branch body): NotRun"),
            "{body}"
        );
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(saved["fit_status"], json!("NotRun"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn fit_review_blocks_without_a_held_out_pass_and_approves_at_round_three() {
        let (store, root) = temp_store("fit-happy");
        create(&store, &create_args()).expect("create");
        // No held-out view yet: rounds 1-2 record, approval blocked.
        for branch in BRANCHES {
            compare(&store, &compare_args(branch, "Pass", false)).expect("compare");
        }
        for round in 1..=2u64 {
            let body = fit_round(&store, all_pass()).expect("round records");
            assert_eq!(body["round"], json!(round));
            assert_eq!(body["approved"], json!(false));
            assert!(
                body["blocking"].to_string().contains("held-out view check"),
                "{body}"
            );
        }
        compare(&store, &compare_args("garments", "Pass", true)).expect("held-out compare");
        let body = fit_round(&store, all_pass()).expect("round 3 records");
        assert_eq!(body["round"], json!(3));
        assert_eq!(body["approved"], json!(true));
        assert_eq!(body["fit_status"], json!("Approved"));
        assert_eq!(body["blocking"], json!([]));
        let saved = resume(
            &store,
            &json!({"envelope": envelope(), "production_id": "hero-01"}),
        )
        .expect("resume");
        assert_eq!(saved["fit_status"], json!("Approved"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
