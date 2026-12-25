//! Shot planning: the anime production workflow spine.
//!
//! Production workflow adapted from anime-studio by seeconever (MIT).
//!
//! A production is one JSON record under `<root>/shotplans/`,
//! persisted through the store's own patterns (see `store`):
//! every validation runs read-only in a plan, the write commits
//! atomically under the store lock via `Store::mutate`, and a
//! refused call writes nothing.
//!
//! The workflow is data: nine steps in fixed order, artefact
//! gates after steps 3, 4 and 5, a shot table whose hold spans
//! must account for every frame arithmetically, and a review
//! loop (minimum three rounds; a check not run blocks exactly
//! as a check failed) as the only route to `Approved` at step 9.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::store::{
    Planned, Store, StoreError, StoreResult, arg_id, read_json_file, req_text, valid_id,
};

/// The nine steps, in order. Step numbers are 1-based indexes
/// into this list.
pub const STEP_NAMES: [&str; 9] = [
    "idea", "script", "shots", "keys", "colour", "motion", "cleanup", "sound", "edit",
];

/// Steps that may advance only with an artefact reference and a
/// gate note, recording a `GateRecord`.
const GATE_STEPS: [u64; 3] = [3, 4, 5];

/// The only motion routes a shot may take. There is no fourth
/// route: a shot no route can carry is cut or re-staged at the
/// step-3 gate, never silently re-routed (`NoRouteForShot`).
const ROUTES: [&str; 3] = ["LayeredCode", "SpecTimeline", "Stage3D"];

const MAX_IDENTITY_BLOCKS: usize = 8;
const MAX_SHOTS: usize = 512;
const MAX_WEAK: usize = 3;
const CHECKLIST_ITEMS: usize = 13;
const MIN_REVIEW_ROUNDS: u64 = 3;
const MAX_NAME_CHARS: usize = 120;
const MAX_TEXT_CHARS: usize = 500;
const MAX_REF_CHARS: usize = 1024;

fn production_file(store: &Store, production_id: &str) -> PathBuf {
    store
        .root()
        .join("shotplans")
        .join(format!("{production_id}.json"))
}

fn load(store: &Store, production_id: &str) -> StoreResult<Value> {
    read_json_file(&production_file(store, production_id))?.ok_or_else(|| {
        StoreError::new(
            "not_found",
            format!("no shotplan production {production_id}"),
        )
    })
}

fn envelope(args: &Value) -> StoreResult<Value> {
    args.get("envelope")
        .cloned()
        .ok_or_else(|| StoreError::invalid("envelope is required"))
}

fn steps_json() -> Value {
    STEP_NAMES
        .iter()
        .enumerate()
        .map(|(i, name)| json!({"step": i + 1, "name": name, "state": "NotStarted"}))
        .collect()
}

fn step_state(production: &Value, step: u64) -> String {
    production["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|s| s["step"].as_u64() == Some(step)))
        .and_then(|s| s["state"].as_str())
        .unwrap_or("NotStarted")
        .to_string()
}

fn set_step_state(production: &mut Value, step: u64, state: &str) {
    if let Some(steps) = production["steps"].as_array_mut() {
        for entry in steps.iter_mut() {
            if entry["step"].as_u64() == Some(step) {
                entry["state"] = json!(state);
            }
        }
    }
}

/// Validate one identity block: exactly 6 lines (age/build,
/// hair, eyes, clothes, odd detail — the block's fixed topics)
/// and exactly 5 hex palette colours. A malformed block is
/// refused by name and index; nothing is normalised silently.
fn validate_identity_block(block: &Value, index: usize) -> StoreResult<Value> {
    let lines = block
        .get("lines")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            StoreError::invalid_record(format!(
                "identity block {index}: lines must be an array of exactly 6 lines \
                 (age/build, hair, eyes, clothes, odd detail)"
            ))
        })?;
    if lines.len() != 6 {
        return Err(StoreError::invalid_record(format!(
            "identity block {index}: expected exactly 6 lines \
             (age/build, hair, eyes, clothes, odd detail), got {}",
            lines.len()
        )));
    }
    for (i, line) in lines.iter().enumerate() {
        let text = line.as_str().map(str::trim).unwrap_or("");
        if text.is_empty() || text.chars().count() > MAX_TEXT_CHARS {
            return Err(StoreError::invalid_record(format!(
                "identity block {index}: line {} must be a non-empty string of at most \
                 {MAX_TEXT_CHARS} chars",
                i + 1
            )));
        }
    }
    let palette = block
        .get("palette")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            StoreError::invalid_record(format!(
                "identity block {index}: palette must be an array of exactly 5 hex colours"
            ))
        })?;
    if palette.len() != 5 {
        return Err(StoreError::invalid_record(format!(
            "identity block {index}: expected exactly 5 palette colours, got {}",
            palette.len()
        )));
    }
    for colour in palette {
        let text = colour.as_str().unwrap_or("");
        let hex = text.strip_prefix('#').unwrap_or("");
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(StoreError::invalid_record(format!(
                "identity block {index}: palette colour {text:?} is not a #RRGGBB hex colour"
            )));
        }
    }
    Ok(block.clone())
}

/// `meister_shotplan_create`: open a production — id, title,
/// fps (default 24) and its identity blocks, all nine steps
/// `NotStarted`.
pub fn create(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_create(store, args))
}

fn plan_create(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let title = req_text(args, "title", MAX_NAME_CHARS)?;
    let fps: u64 = match args.get("fps") {
        None => 24,
        Some(value) => value
            .as_u64()
            .filter(|fps| (1..=120).contains(fps))
            .ok_or_else(|| StoreError::invalid("fps must be an integer in 1..=120"))?,
    };
    let blocks = args
        .get("identity")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("identity must be an array of blocks"))?;
    if blocks.is_empty() || blocks.len() > MAX_IDENTITY_BLOCKS {
        return Err(StoreError::invalid_record(format!(
            "identity must carry 1..={MAX_IDENTITY_BLOCKS} blocks, got {}",
            blocks.len()
        )));
    }
    let mut identity = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        identity.push(validate_identity_block(block, i)?);
    }
    let file = production_file(store, &production_id);
    if file.exists() {
        return Err(StoreError::new(
            "conflict",
            format!("shotplan production {production_id} already exists"),
        ));
    }
    let record = json!({
        "record_type": "meister_shotplan",
        "schema_version": 1,
        "production_id": production_id,
        "title": title,
        "fps": fps,
        "identity": identity,
        "steps": steps_json(),
        "shots": [],
        "gates": [],
        "review_rounds": [],
        "status": "InProduction",
        "envelope": envelope(args)?,
    });
    Ok(Planned {
        write: Some((file, record)),
        body: json!({
            "production_id": production_id,
            "title": title,
            "fps": fps,
            "status": "InProduction",
        }),
    })
}

/// Validate one shot against the frame-accounting law at the
/// production's fps. Returns the normalised shot and its frame
/// count.
fn validate_shot(shot: &Value, fps: u64) -> StoreResult<(Value, u64)> {
    let id = valid_id(req_text(shot, "id", 64)?.as_str())?;
    let seconds = shot
        .get("seconds")
        .and_then(Value::as_f64)
        .filter(|s| s.is_finite() && *s > 0.0 && *s <= 600.0)
        .ok_or_else(|| {
            StoreError::invalid_record(format!("shot {id}: seconds must be a number in (0, 600]"))
        })?;
    let size = req_text(shot, "size", MAX_NAME_CHARS)?;
    let camera = req_text(shot, "camera", MAX_NAME_CHARS)?;
    let novelty = req_text(shot, "novelty", MAX_TEXT_CHARS)?;
    let route = req_text(shot, "route", MAX_NAME_CHARS)?;
    if !ROUTES.contains(&route.as_str()) {
        return Err(StoreError::new(
            "NoRouteForShot",
            format!(
                "shot {id}: route {route:?} refused (NoRouteForShot); the only routes are \
                 LayeredCode, SpecTimeline, Stage3D — a shot no route can carry is cut \
                 or re-staged at the step-3 gate"
            ),
        ));
    }
    let expected = (seconds * fps as f64).round() as u64;
    if expected == 0 {
        return Err(StoreError::invalid_record(format!(
            "shot {id}: round({seconds}s x {fps} fps) = 0 frames; a shot needs at least one frame"
        )));
    }
    let holds = shot
        .get("holds")
        .and_then(Value::as_array)
        .filter(|holds| !holds.is_empty())
        .ok_or_else(|| {
            StoreError::invalid_record(format!(
                "shot {id}: holds must be a non-empty array of hold spans"
            ))
        })?;
    let mut next_from: u64 = 0;
    let mut sum: u64 = 0;
    let mut spans: Vec<String> = Vec::new();
    for (j, hold) in holds.iter().enumerate() {
        let drawing = hold.get("drawing").and_then(Value::as_u64).ok_or_else(|| {
            StoreError::invalid_record(format!(
                "shot {id}: hold {j} drawing must be a non-negative integer"
            ))
        })?;
        let from_frame = hold
            .get("from_frame")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                StoreError::invalid_record(format!(
                    "shot {id}: hold {j} from_frame must be a non-negative integer"
                ))
            })?;
        let frames = hold
            .get("frames")
            .and_then(Value::as_u64)
            .filter(|frames| *frames >= 1)
            .ok_or_else(|| {
                StoreError::invalid_record(format!(
                    "shot {id}: hold {j} frames must be an integer >= 1"
                ))
            })?;
        if from_frame != next_from {
            return Err(StoreError::new(
                "hold_span_gap",
                format!(
                    "shot {id}: hold {j} starts at frame {from_frame} but the previous \
                     hold ends at frame {next_from}; hold spans must be contiguous \
                     from frame 0"
                ),
            ));
        }
        spans.push(format!(
            "drawing {drawing}: frames {from_frame}..{} ({frames}f)",
            from_frame + frames
        ));
        next_from += frames;
        sum += frames;
    }
    if sum != expected {
        return Err(StoreError::new(
            "hold_sum_mismatch",
            format!(
                "shot {id}: holds sum to {sum} frames ({}) but round({seconds}s x {fps} fps) \
                 = {expected} frames",
                spans.join(", ")
            ),
        ));
    }
    Ok((
        json!({
            "id": id,
            "seconds": seconds,
            "size": size,
            "camera": camera,
            "novelty": novelty,
            "route": route,
            "holds": shot["holds"].clone(),
        }),
        sum,
    ))
}

/// `meister_shotplan_shots_set`: set the shot table (the step-3
/// deliverable). Every shot's hold spans must be contiguous
/// from frame 0 and sum exactly to `round(seconds * fps)`.
pub fn shots_set(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_shots_set(store, args))
}

fn plan_shots_set(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let mut production = load(store, &production_id)?;
    if production["status"].as_str() == Some("Approved") {
        return Err(StoreError::new(
            "conflict",
            format!("production {production_id} is Approved; its shot table is closed"),
        ));
    }
    let fps = production["fps"].as_u64().unwrap_or(24);
    let raw_shots = args
        .get("shots")
        .and_then(Value::as_array)
        .filter(|shots| !shots.is_empty())
        .ok_or_else(|| StoreError::invalid_record("shots must be a non-empty array"))?;
    if raw_shots.len() > MAX_SHOTS {
        return Err(StoreError::new(
            "bound_exceeded",
            format!("{} shots exceeds the bound of {MAX_SHOTS}", raw_shots.len()),
        ));
    }
    let mut shots = Vec::new();
    let mut total_frames: u64 = 0;
    for shot in raw_shots {
        let (shot, frames) = validate_shot(shot, fps)?;
        total_frames += frames;
        shots.push(shot);
    }
    let shot_count = shots.len();
    production["shots"] = json!(shots);
    if step_state(&production, 3) == "NotStarted" {
        set_step_state(&mut production, 3, "Drafted");
    }
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "shot_count": shot_count,
            "total_frames": total_frames,
            "status": "InProduction",
        }),
    })
}

/// `meister_shotplan_step_advance`: advance one step to
/// `Approved`, in order. Gate steps (3, 4, 5) need an artefact
/// reference and a gate note and record a `GateRecord`. Step 9
/// is refused here — approving it is the review tool's act only.
pub fn step_advance(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_step_advance(store, args))
}

fn plan_step_advance(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let step = args
        .get("step")
        .and_then(Value::as_u64)
        .filter(|step| (1..=9).contains(step))
        .ok_or_else(|| StoreError::invalid("step must be an integer in 1..=9"))?;
    let mut production = load(store, &production_id)?;
    if production["status"].as_str() == Some("Approved") {
        return Err(StoreError::new(
            "conflict",
            format!("production {production_id} is already Approved"),
        ));
    }
    if step == 9 {
        return Err(StoreError::new(
            "review_only",
            "step 9 (edit) advances to Approved only through meister_shotplan_review; \
             step_advance refuses it",
        ));
    }
    for earlier in 1..step {
        let state = step_state(&production, earlier);
        if state != "Approved" {
            return Err(StoreError::new(
                "step_skip_refused",
                format!(
                    "cannot advance step {step} ({}): step {earlier} ({}) is {state}, \
                     not Approved — steps advance in order, no skipping",
                    STEP_NAMES[(step - 1) as usize],
                    STEP_NAMES[(earlier - 1) as usize]
                ),
            ));
        }
    }
    if step_state(&production, step) == "Approved" {
        return Err(StoreError::new(
            "conflict",
            format!(
                "step {step} ({}) is already Approved",
                STEP_NAMES[(step - 1) as usize]
            ),
        ));
    }
    if GATE_STEPS.contains(&step) {
        let artefact_ref = args
            .get("artefact_ref")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= MAX_REF_CHARS)
            .ok_or_else(|| {
                StoreError::new(
                    "gate_artefact_required",
                    format!(
                        "step {step} ({}) is a gate step: advancing it requires an \
                         artefact_ref and a gate_note (no artefact, no advance)",
                        STEP_NAMES[(step - 1) as usize]
                    ),
                )
            })?;
        let gate_note = args
            .get("gate_note")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= MAX_TEXT_CHARS)
            .ok_or_else(|| {
                StoreError::new(
                    "gate_artefact_required",
                    format!(
                        "step {step} ({}) is a gate step: advancing it requires an \
                         artefact_ref and a gate_note (no artefact, no advance)",
                        STEP_NAMES[(step - 1) as usize]
                    ),
                )
            })?;
        production["gates"]
            .as_array_mut()
            .ok_or_else(|| StoreError::invalid_record("production gates are not an array"))?
            .push(json!({
                "step": step,
                "name": STEP_NAMES[(step - 1) as usize],
                "artefact_ref": artefact_ref,
                "note": gate_note,
            }));
    }
    set_step_state(&mut production, step, "Approved");
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "step": step,
            "state": "Approved",
            "status": "InProduction",
        }),
    })
}

/// `meister_shotplan_review`: record one review round — the
/// 13-item checklist (each `Pass` | `Fail` | `NotRun`), the
/// weakest list (at most 3), and the evidence strip reference.
/// The production is `Approved` (and step 9 with it) only when
/// rounds >= 3 and the latest round has zero `Fail` and zero
/// `NotRun`; the answer names every blocking item.
pub fn review(store: &Store, args: &Value) -> StoreResult<Value> {
    store.mutate(|| plan_review(store, args))
}

fn plan_review(store: &Store, args: &Value) -> StoreResult<Planned> {
    let production_id = arg_id(args, "production_id")?;
    let mut production = load(store, &production_id)?;
    if production["status"].as_str() == Some("Approved") {
        return Err(StoreError::new(
            "conflict",
            format!("production {production_id} is already Approved"),
        ));
    }
    let checklist = args
        .get("checklist")
        .and_then(Value::as_array)
        .ok_or_else(|| StoreError::invalid_record("checklist must be an array of 13 results"))?;
    if checklist.len() != CHECKLIST_ITEMS {
        return Err(StoreError::invalid_record(format!(
            "checklist must carry exactly {CHECKLIST_ITEMS} results, got {}",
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
    let weakest = match args.get("weakest") {
        None => Vec::new(),
        Some(value) => {
            let list = value.as_array().ok_or_else(|| {
                StoreError::invalid_record("weakest must be an array of at most 3 strings")
            })?;
            if list.len() > MAX_WEAK {
                return Err(StoreError::invalid_record(format!(
                    "weakest carries {} entries; the bound is {MAX_WEAK}",
                    list.len()
                )));
            }
            let mut out = Vec::new();
            for entry in list {
                let text = entry
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.chars().count() <= MAX_TEXT_CHARS)
                    .ok_or_else(|| {
                        StoreError::invalid_record("weakest entries must be non-empty strings")
                    })?;
                out.push(text.to_string());
            }
            out
        }
    };
    let evidence_strip_ref = req_text(args, "evidence_strip_ref", MAX_REF_CHARS)?;
    let round = production["review_rounds"]
        .as_array()
        .map(|rounds| rounds.len() as u64 + 1)
        .unwrap_or(1);
    production["review_rounds"]
        .as_array_mut()
        .ok_or_else(|| StoreError::invalid_record("production review_rounds are not an array"))?
        .push(json!({
            "round": round,
            "checklist": checklist.clone(),
            "weakest": weakest,
            "evidence_strip_ref": evidence_strip_ref,
        }));
    let mut blocking: Vec<String> = Vec::new();
    if round < MIN_REVIEW_ROUNDS {
        blocking.push(format!(
            "rounds {round} < {MIN_REVIEW_ROUNDS} (the review loop runs at least \
             {MIN_REVIEW_ROUNDS} rounds before Approved)"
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
    let approved = blocking.is_empty();
    if approved {
        set_step_state(&mut production, 9, "Approved");
        production["status"] = json!("Approved");
    }
    Ok(Planned {
        write: Some((production_file(store, &production_id), production)),
        body: json!({
            "production_id": production_id,
            "round": round,
            "approved": approved,
            "status": if approved { "Approved" } else { "InProduction" },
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
            std::env::temp_dir().join(format!("meister-shotplan-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        (Store::new(root.clone()), root)
    }

    fn envelope() -> Value {
        json!({"record_id": "rec-1", "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "shotplan tests"})
    }

    fn good_identity() -> Value {
        json!([{
            "lines": ["early-20s, slim build", "black bob, blunt fringe",
                      "amber eyes, thick lashes", "cream blouse, pleated skirt",
                      "worn brown satchel", "one odd detail: a chipped front tooth"],
            "palette": ["#1a1a2e", "#e8dcc8", "#c96f2e", "#7a4a21", "#f2ede4"]
        }])
    }

    fn create_args() -> Value {
        json!({"envelope": envelope(), "production_id": "first-short",
               "title": "First Short", "identity": good_identity()})
    }

    fn good_shot() -> Value {
        json!({"id": "s01", "seconds": 2.0, "size": "medium", "camera": "locked",
               "novelty": "hero enters", "route": "LayeredCode",
               "holds": [{"drawing": 1, "from_frame": 0, "frames": 24},
                         {"drawing": 2, "from_frame": 24, "frames": 24}]})
    }

    fn advance(store: &Store, step: u64) -> StoreResult<Value> {
        let mut args = json!({"envelope": envelope(),
                              "production_id": "first-short", "step": step});
        if GATE_STEPS.contains(&step) {
            args["artefact_ref"] = json!(format!("artefacts/step-{step}.png"));
            args["gate_note"] = json!("gate reviewed");
        }
        step_advance(store, &args)
    }

    fn advance_through_sound(store: &Store) {
        create(store, &create_args()).expect("create");
        shots_set(
            store,
            &json!({"envelope": envelope(), "production_id": "first-short",
                    "shots": [good_shot()]}),
        )
        .expect("shots");
        for step in 1..=8u64 {
            advance(store, step).unwrap_or_else(|e| panic!("advance {step}: {}", e.message));
        }
    }

    fn all_pass() -> Value {
        Value::Array(vec![Value::from("Pass"); 13])
    }

    // ---------- validation ----------

    #[test]
    fn malformed_identity_block_is_refused_by_name() {
        let (store, root) = temp_store("identity");
        let mut args = create_args();
        args["identity"][0]["lines"] = json!(["only", "five", "lines", "are", "here"]);
        let err = create(&store, &args).expect_err("5 lines must refuse");
        assert!(err.message.contains("identity block 0"), "{}", err.message);
        assert!(err.message.contains("exactly 6"), "{}", err.message);
        let mut args = create_args();
        args["identity"][0]["palette"] = json!(["#1a1a2e", "#e8dcc8", "#c96f2e", "#7a4a21"]);
        let err = create(&store, &args).expect_err("4 colours must refuse");
        assert!(err.message.contains("exactly 5"), "{}", err.message);
        let mut args = create_args();
        args["identity"][0]["palette"][0] = json!("red");
        let err = create(&store, &args).expect_err("a named colour must refuse");
        assert!(err.message.contains("#RRGGBB"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hold_sum_mismatch_is_refused_with_the_arithmetic() {
        let (store, root) = temp_store("holdsum");
        create(&store, &create_args()).expect("create");
        let mut shot = good_shot();
        shot["holds"][1]["frames"] = json!(12);
        let err = shots_set(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short",
                    "shots": [shot]}),
        )
        .expect_err("a short hold sum must refuse");
        assert_eq!(err.code, "hold_sum_mismatch");
        assert!(err.message.contains("sum to 36 frames"), "{}", err.message);
        assert!(
            err.message.contains("round(2s x 24 fps) = 48 frames"),
            "{}",
            err.message
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hold_gap_is_refused() {
        let (store, root) = temp_store("holdgap");
        create(&store, &create_args()).expect("create");
        let mut shot = good_shot();
        shot["holds"][1]["from_frame"] = json!(30);
        let err = shots_set(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short",
                    "shots": [shot]}),
        )
        .expect_err("a gapped hold must refuse");
        assert_eq!(err.code, "hold_span_gap");
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---------- adversarial ----------

    #[test]
    fn foreign_route_is_refused_by_name() {
        let (store, root) = temp_store("route");
        create(&store, &create_args()).expect("create");
        let mut shot = good_shot();
        shot["route"] = json!("DiffusionI2V");
        let err = shots_set(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short",
                    "shots": [shot]}),
        )
        .expect_err("a foreign route must refuse");
        assert_eq!(err.code, "NoRouteForShot");
        assert!(err.message.contains("DiffusionI2V"), "{}", err.message);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn gate_step_without_artefact_is_refused() {
        let (store, root) = temp_store("gate");
        create(&store, &create_args()).expect("create");
        advance(&store, 1).expect("step 1");
        advance(&store, 2).expect("step 2");
        let err = step_advance(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short", "step": 3}),
        )
        .expect_err("a gate step without an artefact must refuse");
        assert_eq!(err.code, "gate_artefact_required");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn skipping_a_step_and_step_nine_via_advance_are_refused() {
        let (store, root) = temp_store("skip");
        create(&store, &create_args()).expect("create");
        let err = advance(&store, 2).expect_err("skipping step 1 must refuse");
        assert_eq!(err.code, "step_skip_refused");
        let err = step_advance(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short", "step": 9}),
        )
        .expect_err("step 9 via advance must refuse");
        assert_eq!(err.code, "review_only");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn review_approval_is_refused_before_round_three_and_with_a_not_run() {
        let (store, root) = temp_store("review-refuse");
        advance_through_sound(&store);
        let round1 = review(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short",
                    "checklist": all_pass(), "weakest": ["pacing"],
                    "evidence_strip_ref": "strips/round-1.png"}),
        )
        .expect("round 1 records");
        assert_eq!(round1["approved"], json!(false));
        assert!(
            round1["blocking"].to_string().contains("rounds 1 < 3"),
            "{round1}"
        );
        let mut with_not_run = vec!["Pass"; 13];
        with_not_run[6] = "NotRun";
        let round2 = review(
            &store,
            &json!({"envelope": envelope(), "production_id": "first-short",
                    "checklist": with_not_run, "weakest": [],
                    "evidence_strip_ref": "strips/round-2.png"}),
        )
        .expect("round 2 records");
        assert_eq!(round2["approved"], json!(false));
        assert!(
            round2["blocking"]
                .to_string()
                .contains("checklist item 7: NotRun"),
            "{round2}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---------- happy path ----------

    #[test]
    fn happy_path_reaches_approved_at_round_three() {
        let (store, root) = temp_store("happy");
        advance_through_sound(&store);
        for round in 1..=3u64 {
            let body = review(
                &store,
                &json!({"envelope": envelope(), "production_id": "first-short",
                        "checklist": all_pass(), "weakest": ["pacing"],
                        "evidence_strip_ref": format!("strips/round-{round}.png")}),
            )
            .expect("review round records");
            assert_eq!(body["round"], json!(round));
            assert_eq!(body["approved"], json!(round == 3), "round {round}");
        }
        let production = load(&store, "first-short").expect("production loads");
        assert_eq!(production["status"], json!("Approved"));
        assert_eq!(step_state(&production, 9), "Approved");
        assert_eq!(production["gates"].as_array().map(Vec::len), Some(3));
        let _ = std::fs::remove_dir_all(&root);
    }
}
