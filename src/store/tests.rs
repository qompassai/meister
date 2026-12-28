//! The store test suite. (Split from `store.rs`, 2026-12-25.)

use super::census::staleness;
use super::emit::{escape_rust_str, record_hash};
use super::files::read_json_file;
use super::support::{canonical_json, is_hex64};
use super::*;

const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn temp_store(name: &str) -> (Store, PathBuf) {
    let root = std::env::temp_dir().join(format!("meister-store-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    (Store::new(root.clone()), root)
}

fn envelope() -> Value {
    json!({"record_id": "rec-1", "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "store test"})
}

fn source_file(root: &Path) -> PathBuf {
    let dir = root.join("fixtures");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("source.txt");
    fs::write(&file, b"abc").unwrap();
    file
}

fn create_args() -> Value {
    json!({"envelope": envelope(), "name": "First Light", "engine": "bevy",
               "genre_pack": "puzzle"})
}

fn identity(source: &Path) -> Value {
    let p = source.display().to_string();
    json!({
        "display_name": "Warden",
        "role": "keeper of the first floor",
        "model_scheme": "single_model",
        "governing_references": [
            {"id": "sheet", "kind": "sprite_sheet", "path": p, "sha256": ABC_SHA,
             "status": "canonical", "source": "store test fixture"}
        ],
        "appearance_references": [
            {"id": "sheet-view", "path": p, "sha256": ABC_SHA, "source": "fixture"}
        ],
        "rig_references": [
            {"id": "rig", "path": p, "sha256": ABC_SHA, "source": "fixture"}
        ],
        "forms": [
            {"form_id": "sheet", "kind": "stage_sheet", "design_id": "warden-ns1",
             "canon_status": "canonical", "governing_reference_id": "sheet"}
        ],
        "media_chain": [
            {"path": p, "snapshot_id": "snap-1", "sha256": ABC_SHA,
             "status": "candidate", "verdict": "pending"}
        ],
        "quarantined_variants": []
    })
}

fn lock(source: &Path) -> Value {
    let p = source.display().to_string();
    let sourced = |description: &str| json!({"description": description, "source_artifact": p, "source_sha256": ABC_SHA});
    json!({
        "form_id": "sheet",
        "governing_reference_id": "sheet",
        "silhouette": sourced("hooded triangle"),
        "palette": [
            {"name": "accent", "hex": "#B82921", "source_artifact": p,
             "source_sha256": ABC_SHA}
        ],
        "face_proportions": sourced("head 30x36"),
        "body_proportions": sourced("height 234 units"),
        "thumbnail_recognizability": {
            "width_px": 48, "height_px": 64, "recognisable": true,
            "evidence": "store test fixture", "source_artifact": p,
            "source_sha256": ABC_SHA
        },
        "ruling": "D-1410 store test"
    })
}

fn scaffolded(name: &str) -> (Store, PathBuf, PathBuf) {
    let (store, root) = temp_store(name);
    let source = source_file(&root);
    store.create_project(&create_args()).unwrap();
    (store, root, source)
}

/// Every path under `root` with every file's bytes, sorted.
/// Equal snapshots before and after a call mean the call
/// wrote nothing.
fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        for entry in read {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.push((path.clone(), None));
                walk(&path, out);
            } else {
                let bytes = fs::read(&path).unwrap();
                out.push((path, Some(bytes)));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort();
    out
}

/// Hold the store's `flock` from a second open file
/// description, as another process would.
fn hold_lock(root: &Path) -> File {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(LOCK_FILE))
        .unwrap();
    file.try_lock().expect("the test takes the free lock");
    file
}

fn named_create(name: &str) -> Value {
    let mut args = create_args();
    args["name"] = json!(name);
    args
}

fn cast_args(source: &Path) -> Value {
    // The cast record carries its own envelope record_id:
    // STORE-03 holds record_ids unique per project, so a
    // fixture may not reuse the project's "rec-1".
    let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "character_id": "warden", "identity": identity(source)});
    args["envelope"]["record_id"] = json!("rec-cast-warden");
    args
}

fn lock_args(source: &Path) -> Value {
    json!({"envelope": envelope(), "project_id": "first-light",
               "character_id": "warden", "lock": lock(source)})
}

// ---------- validation ----------

#[test]
fn create_inspect_list_roundtrip() {
    let (store, root) = temp_store("roundtrip");
    let body = store.create_project(&create_args()).unwrap();
    assert_eq!(body["project_id"], "first-light");
    assert!(root.join("first-light/project.json").is_file());
    let inspected = store
        .inspect_project(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(inspected["genre_pack"], "puzzle");
    assert_eq!(inspected["cast_count"], 0);
    let listed = store.list_projects(&json!({})).unwrap();
    assert_eq!(listed["count"], 1);
    assert_eq!(listed["next_cursor"], Value::Null);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn list_paginates_by_cursor() {
    let (store, root) = temp_store("paging");
    for name in ["Alpha", "Beta", "Gamma"] {
        let mut args = create_args();
        args["name"] = json!(name);
        store.create_project(&args).unwrap();
    }
    let page1 = store.list_projects(&json!({"limit": 2})).unwrap();
    assert_eq!(page1["count"], 2);
    let cursor = page1["next_cursor"].as_str().unwrap().to_string();
    let page2 = store
        .list_projects(&json!({"limit": 2, "cursor": cursor}))
        .unwrap();
    assert_eq!(page2["count"], 1);
    assert_eq!(page2["projects"][0]["project_id"], "gamma");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cast_add_lock_and_census_pass() {
    let (store, root, source) = scaffolded("census-pass");
    let added = store.add_cast(&cast_args(&source)).unwrap();
    assert_eq!(added["status"], "candidate");
    let locked = store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
        .unwrap();
    assert_eq!(locked["locked"], true);
    assert_eq!(locked["lock_hash"].as_str().unwrap().len(), 64);
    let census = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(census["unverified"], 0);
    assert_eq!(census["verdict"], "pass");
    assert_eq!(census["counts"]["cast_records"], 1);
    assert_eq!(census["counts"]["identity_locks"], 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn canon_fact_with_real_source_passes() {
    let (store, root) = temp_store("fact-pass");
    let source = source_file(&root);
    let mut args = create_args();
    args["canon"] = json!([{
        "id": "floors", "statement": "the descent has eighteen floors",
        "value": 18, "source_artifact": source.display().to_string(),
        "source_sha256": ABC_SHA
    }]);
    store.create_project(&args).unwrap();
    let census = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(census["counts"]["canon_facts"], 1);
    assert_eq!(census["unverified"], 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn first_mutation_creates_an_empty_lock_file_that_is_not_a_project() {
    let (store, root) = temp_store("lock-file");
    store.create_project(&create_args()).unwrap();
    let lock_file = root.join(LOCK_FILE);
    assert!(lock_file.is_file());
    assert_eq!(fs::metadata(&lock_file).unwrap().len(), 0);
    let listed = store.list_projects(&json!({})).unwrap();
    assert_eq!(listed["count"], 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn lock_is_released_after_a_write_and_after_a_refusal() {
    let (mut store, root, source) = scaffolded("lock-release");
    // Success-path calls only: a production-scale bound, so a
    // parallel test's deliberate hold of the process-global
    // STORE_LOCK cannot starve them (see the held-lock test).
    store.lock_wait = Duration::from_secs(5);
    // After a committed write the next mutation takes the lock.
    store.add_cast(&cast_args(&source)).unwrap();
    // After a refusal under the lock, too.
    let dup = store.add_cast(&cast_args(&source)).unwrap_err();
    assert_eq!(dup.code, "conflict");
    store.lock_cast(&lock_args(&source)).unwrap();
    // And the lock is free for another holder afterwards.
    drop(hold_lock(&root));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn concurrent_threads_lose_no_writes() {
    let (store, root) = temp_store("lock-threads");
    std::thread::scope(|scope| {
        for t in 0..4 {
            let store = &store;
            scope.spawn(move || {
                for i in 0..10 {
                    store
                        .create_project(&named_create(&format!("T{t} P{i}")))
                        .unwrap();
                }
            });
        }
    });
    let listed = store.list_projects(&json!({"limit": 100})).unwrap();
    assert_eq!(listed["count"], 40);
    let leftovers = tree(&root)
        .iter()
        .filter(|(path, _)| path.extension().is_some_and(|e| e == "tmp"))
        .count();
    assert_eq!(leftovers, 0, "a temp file outlived its write");
    let _ = fs::remove_dir_all(&root);
}

/// A project with one locked character: a passing census.
fn locked_project(name: &str) -> (Store, PathBuf, PathBuf) {
    let (store, root, source) = scaffolded(name);
    store.add_cast(&cast_args(&source)).unwrap();
    store.lock_cast(&lock_args(&source)).unwrap();
    (store, root, source)
}

fn census_args(prior: &str) -> Value {
    json!({"project_id": "first-light", "prior_state_hash": prior})
}

#[test]
fn same_state_gives_the_same_hash_and_byte_identical_census_bodies() {
    let (store, root, _source) = locked_project("state-stable");
    let first = store.state_hash("first-light").unwrap();
    assert!(is_hex64(&first));
    assert_eq!(store.state_hash("first-light").unwrap(), first);
    let one = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    let two = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(one.to_string(), two.to_string());
    // The census names the state it ran against.
    assert_eq!(one["state_hash"], first.as_str());
    assert_eq!(one["stale"], false);
    assert_eq!(one["verdict"], "pass");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn census_against_the_current_state_hash_is_current() {
    let (store, root, _source) = locked_project("state-current");
    let hash = store.state_hash("first-light").unwrap();
    let census = store.canon_census(&census_args(&hash)).unwrap();
    assert_eq!(census["stale"], false);
    assert_eq!(census["state_hash"], hash.as_str());
    // An absent or null prior asks nothing about staleness.
    let census = store
        .canon_census(&json!({"project_id": "first-light", "prior_state_hash": null}))
        .unwrap();
    assert_eq!(census["stale"], false);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn state_hash_covers_every_record_and_nothing_else() {
    let (store, root, source) = scaffolded("state-cover");
    let bare = store.state_hash("first-light").unwrap();
    // Not records: the lock file, a temp file, a stray source.
    fs::write(root.join("first-light/notes.txt"), b"not a record").unwrap();
    fs::create_dir_all(root.join("first-light/cast")).unwrap();
    fs::write(root.join("first-light/cast/.warden.json-1.tmp"), b"{").unwrap();
    assert_eq!(store.state_hash("first-light").unwrap(), bare);
    fs::remove_file(root.join("first-light/cast/.warden.json-1.tmp")).unwrap();
    // A record: the hash moves.
    store.add_cast(&cast_args(&source)).unwrap();
    assert_ne!(store.state_hash("first-light").unwrap(), bare);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn census_is_a_read_it_writes_nothing() {
    let (store, root, _source) = locked_project("state-readonly");
    let before = tree(&root);
    store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(tree(&root), before);
    let _ = fs::remove_dir_all(&root);
}

// ---------- STORE-03: references and record ids ----------

/// Read a stored record, mutate it, write it back — the
/// behind-the-server's-back tamper the census exists to catch.
fn tamper_cast(root: &Path, mutate: impl FnOnce(&mut Value)) {
    let file = root.join("first-light/cast/warden.json");
    let mut record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    mutate(&mut record);
    fs::write(&file, record.to_string()).unwrap();
}

fn check_named<'v>(body: &'v Value, needle: &str) -> &'v Value {
    body["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_str().unwrap().contains(needle))
        .unwrap_or_else(|| panic!("no check naming {needle}: {body}"))
}

#[test]
fn census_reference_graph_resolves_on_a_locked_project() {
    let (store, root, _source) = locked_project("refs-pass");
    let census = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(census["verdict"], "pass", "census: {census}");
    // project + form governing + lock form + lock governing.
    assert_eq!(census["counts"]["references_checked"], 4);
    assert_eq!(census["counts"]["duplicate_record_ids"], 0);
    for needle in [
        "ref:project",
        "ref:form_governing",
        "ref:lock_form",
        "ref:lock_governing",
        ":record_id",
    ] {
        assert_eq!(
            check_named(&census, needle)["status"],
            "verified",
            "check {needle}: {census}"
        );
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_census_names_a_dangling_cast_project_reference() {
    let (store, root, _source) = locked_project("refs-dangling-project");
    tamper_cast(&root, |r| r["project_id"] = json!("elsewhere"));
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    assert_eq!(err.code, "canon_unverified");
    let body = err.census.expect("the census rides the refusal");
    assert_eq!(check_named(&body, "ref:project")["status"], "unverified");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_census_names_a_dangling_form_governing_reference() {
    let (store, root, _source) = locked_project("refs-dangling-form");
    tamper_cast(&root, |r| {
        r["identity"]["forms"][0]["governing_reference_id"] = json!("missing")
    });
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    let body = err.census.expect("the census rides the refusal");
    assert_eq!(
        check_named(&body, "ref:form_governing")["status"],
        "unverified"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_census_names_a_dangling_lock_form() {
    let (store, root, _source) = locked_project("refs-dangling-lock");
    tamper_cast(&root, |r| r["identity_lock"]["form_id"] = json!("nope"));
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    let body = err.census.expect("the census rides the refusal");
    assert_eq!(check_named(&body, "ref:lock_form")["status"], "unverified");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_census_names_a_duplicate_record_id() {
    let (store, root, _source) = locked_project("refs-duplicate");
    tamper_cast(&root, |r| r["envelope"]["record_id"] = json!("rec-1"));
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    let body = err.census.expect("the census rides the refusal");
    assert_eq!(body["counts"]["duplicate_record_ids"], 1);
    // Both holders of the shared id are unverified.
    let dupes = body["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["id"].as_str().unwrap().contains(":record_id") && c["status"] == "unverified")
        .count();
    assert_eq!(dupes, 2, "census: {body}");
    assert!(
        body["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.as_str().unwrap().contains("record_id rec-1 is shared by")),
        "failures: {body}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_census_reports_orphan_and_duplicate_together() {
    let (store, root, _source) = locked_project("refs-both");
    tamper_cast(&root, |r| {
        r["project_id"] = json!("elsewhere");
        r["envelope"]["record_id"] = json!("rec-1");
    });
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    let body = err.census.expect("the census rides the refusal");
    assert_eq!(check_named(&body, "ref:project")["status"], "unverified");
    assert_eq!(body["counts"]["duplicate_record_ids"], 1);
    let _ = fs::remove_dir_all(&root);
}

// ---------- SYS-02..07: system_define per kind ----------

fn system_args(system_id: &str, kind: &str, spec: Value) -> Value {
    let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "system_id": system_id, "kind": kind, "spec": spec});
    args["envelope"]["record_id"] = json!(format!("rec-{system_id}"));
    args
}

fn flags_spec() -> Value {
    json!({"flags": [
        {"id": "met-warden", "type": "bool", "initial": false},
        {"id": "depth", "type": "int", "initial": 1, "min": 0, "max": 12}
    ]})
}

fn with_flags(name: &str) -> (Store, PathBuf, PathBuf) {
    let (store, root, source) = scaffolded(name);
    store
        .define_system(&system_args("core-flags", "flags", flags_spec()))
        .unwrap();
    (store, root, source)
}

#[test]
fn flags_round_trip_and_redefine_conflicts() {
    let (store, root, _source) = scaffolded("sys-flags");
    let body = store
        .define_system(&system_args("core-flags", "flags", flags_spec()))
        .unwrap();
    assert_eq!(body["status"], "candidate");
    assert_eq!(body["kind"], "flags");
    assert!(root.join("first-light/systems/core-flags.json").is_file());
    let err = store
        .define_system(&system_args("core-flags", "flags", flags_spec()))
        .unwrap_err();
    assert_eq!(err.code, "conflict");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_duplicate_flag_is_flag_duplicate() {
    let (store, root, _source) = scaffolded("sys-flag-dupe");
    let spec = json!({"flags": [
        {"id": "met-warden", "type": "bool", "initial": false},
        {"id": "met-warden", "type": "bool", "initial": true}
    ]});
    let err = store
        .define_system(&system_args("f", "flags", spec))
        .unwrap_err();
    assert_eq!(err.code, "flag_duplicate");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_an_int_flag_without_bounds_is_refused() {
    let (store, root, _source) = scaffolded("sys-flag-nobounds");
    let spec = json!({"flags": [
        {"id": "depth", "type": "int", "initial": 1}
    ]});
    let err = store
        .define_system(&system_args("f", "flags", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_an_int_initial_out_of_bounds_is_refused() {
    let (store, root, _source) = scaffolded("sys-flag-oob");
    let spec = json!({"flags": [
        {"id": "depth", "type": "int", "initial": 99, "min": 0, "max": 12}
    ]});
    let err = store
        .define_system(&system_args("f", "flags", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_float_flag_initial_is_refused() {
    let (store, root, _source) = scaffolded("sys-flag-float");
    let spec = json!({"flags": [
        {"id": "depth", "type": "int", "initial": 1.5, "min": 0, "max": 12}
    ]});
    let err = store
        .define_system(&system_args("f", "flags", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

fn machine_spec() -> Value {
    json!({"states": ["sealed", "open", "cleared"],
    "initial": "sealed", "terminal": ["cleared"],
    "transitions": [
        {"from": "sealed", "to": "open", "guard": "met-warden"},
        {"from": "open", "to": "cleared"}
    ]})
}

/// TEACH-01: the Educational pack's progress-state template is
/// a state machine the core validator accepts as-is.
#[test]
fn teach01_learner_progress_template_defines_as_a_core_state_machine() {
    let (store, root, _source) = scaffolded("teach01-progress");
    let doc: Value =
        serde_json::from_str(include_str!("../../packs/educational/pack.json")).unwrap();
    let template = &doc["systems_templates"][0];
    assert_eq!(template["template_id"], "learner_progress");
    store
        .define_system(&system_args(
            "learner-progress",
            template["system_kind"].as_str().unwrap(),
            template["spec"].clone(),
        ))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_state_machine_round_trips() {
    let (store, root, _source) = with_flags("sys-machine");
    let body = store
        .define_system(&system_args("chamber", "state_machine", machine_spec()))
        .unwrap();
    assert_eq!(body["kind"], "state_machine");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_transition_to_an_undeclared_state_is_state_undeclared() {
    let (store, root, _source) = with_flags("sys-machine-undeclared");
    let mut spec = machine_spec();
    spec["transitions"][1]["to"] = json!("gone");
    let err = store
        .define_system(&system_args("chamber", "state_machine", spec))
        .unwrap_err();
    assert_eq!(err.code, "state_undeclared");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_guard_on_an_undeclared_flag_is_flag_undeclared() {
    let (store, root, _source) = with_flags("sys-machine-guard");
    let mut spec = machine_spec();
    spec["transitions"][0]["guard"] = json!("never-declared");
    let err = store
        .define_system(&system_args("chamber", "state_machine", spec))
        .unwrap_err();
    assert_eq!(err.code, "flag_undeclared");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_an_unreachable_non_terminal_state_is_graph_unreachable() {
    let (store, root, _source) = with_flags("sys-machine-island");
    let spec = json!({"states": ["sealed", "open", "side-room"],
               "initial": "sealed", "terminal": [],
               "transitions": [{"from": "sealed", "to": "open"}]});
    let err = store
        .define_system(&system_args("chamber", "state_machine", spec))
        .unwrap_err();
    assert_eq!(err.code, "graph_unreachable");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_unreachable_terminal_state_is_tolerated() {
    // The plan's contract: graph_unreachable names a
    // NON-terminal unreachable state. A terminal state no
    // path reaches is dead content, not a refusal.
    let (store, root, _source) = with_flags("sys-machine-terminal");
    let spec = json!({"states": ["sealed", "open", "cleared"],
               "initial": "sealed", "terminal": ["cleared"],
               "transitions": [{"from": "sealed", "to": "open"}]});
    store
        .define_system(&system_args("chamber", "state_machine", spec))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_progression_dag_chains_and_branches() {
    let (store, root, _source) = scaffolded("sys-dag");
    let spec = json!({"nodes": [
        {"id": "floor-1"},
        {"id": "floor-2", "requires": ["floor-1"]},
        {"id": "floor-3", "requires": ["floor-1"]},
        {"id": "boss", "requires": ["floor-2", "floor-3"]}
    ]});
    store
        .define_system(&system_args("descent", "progression_dag", spec))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_dag_cycle_is_graph_cycle() {
    let (store, root, _source) = scaffolded("sys-dag-cycle");
    let spec = json!({"nodes": [
        {"id": "a", "requires": ["b"]},
        {"id": "b", "requires": ["a"]}
    ]});
    let err = store
        .define_system(&system_args("descent", "progression_dag", spec))
        .unwrap_err();
    assert_eq!(err.code, "graph_cycle");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_dag_prerequisite_on_an_undeclared_node_is_dangling() {
    let (store, root, _source) = scaffolded("sys-dag-dangling");
    let spec = json!({"nodes": [
        {"id": "a", "requires": ["ghost"]}
    ]});
    let err = store
        .define_system(&system_args("descent", "progression_dag", spec))
        .unwrap_err();
    assert_eq!(err.code, "graph_dangling_ref");
    let _ = fs::remove_dir_all(&root);
}

fn economy_spec() -> Value {
    json!({"currencies": [{"id": "gold", "min": 0, "max": 9999}],
               "sources": [{"currency": "gold", "amount": 50}],
               "sinks": [{"currency": "gold", "amount": 20}]})
}

#[test]
fn an_economy_with_a_source_and_sink_round_trips() {
    let (store, root, _source) = scaffolded("sys-economy");
    store
        .define_system(&system_args("market", "economy", economy_spec()))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_float_economy_amount_is_economy_float() {
    let (store, root, _source) = scaffolded("sys-economy-float");
    let mut spec = economy_spec();
    spec["sources"][0]["amount"] = json!(2.5);
    let err = store
        .define_system(&system_args("market", "economy", spec))
        .unwrap_err();
    assert_eq!(err.code, "economy_float");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_an_economy_entry_without_a_bound_is_economy_unbounded() {
    let (store, root, _source) = scaffolded("sys-economy-unbounded");
    let mut spec = economy_spec();
    spec["currencies"][0].as_object_mut().unwrap().remove("max");
    let err = store
        .define_system(&system_args("market", "economy", spec))
        .unwrap_err();
    assert_eq!(err.code, "economy_unbounded");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_sink_on_an_undeclared_currency_is_refused() {
    let (store, root, _source) = scaffolded("sys-economy-sink");
    let mut spec = economy_spec();
    spec["sinks"][0]["currency"] = json!("silver");
    let err = store
        .define_system(&system_args("market", "economy", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_daily_schedule_round_trips() {
    let (store, root, _source) = with_flags("sys-schedule");
    let spec = json!({"events": [
        {"id": "dawn", "tick": 0, "flag": "met-warden", "effect": "bells"},
        {"id": "dusk", "tick": 10, "flag": "met-warden", "effect": "lamps",
         "exclusive": true}
    ]});
    store
        .define_system(&system_args("day", "schedule", spec))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_negative_tick_is_refused() {
    let (store, root, _source) = with_flags("sys-schedule-negative");
    let spec = json!({"events": [
        {"id": "dawn", "tick": -1, "flag": "met-warden", "effect": "bells"}
    ]});
    let err = store
        .define_system(&system_args("day", "schedule", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_schedule_effect_on_an_undeclared_flag_is_flag_undeclared() {
    let (store, root, _source) = with_flags("sys-schedule-flag");
    let spec = json!({"events": [
        {"id": "dawn", "tick": 0, "flag": "never-declared", "effect": "bells"}
    ]});
    let err = store
        .define_system(&system_args("day", "schedule", spec))
        .unwrap_err();
    assert_eq!(err.code, "flag_undeclared");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_overlapping_exclusive_slots_are_refused() {
    let (store, root, _source) = with_flags("sys-schedule-overlap");
    let spec = json!({"events": [
        {"id": "dawn", "tick": 5, "flag": "met-warden", "effect": "bells",
         "exclusive": true},
        {"id": "dawn-2", "tick": 5, "flag": "met-warden", "effect": "horns",
         "exclusive": true}
    ]});
    let err = store
        .define_system(&system_args("day", "schedule", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

fn minigame_args(root: &Path) -> (Value, PathBuf) {
    let judge_dir = root.join("first-light/judges");
    fs::create_dir_all(&judge_dir).unwrap();
    let judge = judge_dir.join("coin.txt");
    fs::write(&judge, b"abc").unwrap();
    let spec = json!({"rules": "call the coin flip",
               "inputs": ["call"],
               "judge": {"path": "judges/coin.txt", "sha256": ABC_SHA}});
    (system_args("coin-flip", "minigame", spec), judge)
}

#[test]
fn a_minigame_round_trips_and_the_census_verifies_its_judge() {
    let (store, root, _source) = scaffolded("sys-minigame");
    let (args, _judge) = minigame_args(&root);
    store.define_system(&args).unwrap();
    let census = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(census["counts"]["system_records"], 1);
    assert_eq!(
        check_named(&census, "system:coin-flip:judge")["status"],
        "verified"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_judge_without_a_hash_is_refused() {
    let (store, root, _source) = scaffolded("sys-minigame-nohash");
    let spec = json!({"rules": "call it",
               "judge": {"path": "judges/coin.txt"}});
    let err = store
        .define_system(&system_args("coin-flip", "minigame", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_judge_path_with_traversal_is_refused() {
    let (store, root, _source) = scaffolded("sys-minigame-traversal");
    let spec = json!({"rules": "call it",
               "judge": {"path": "../secret.txt", "sha256": ABC_SHA}});
    let err = store
        .define_system(&system_args("coin-flip", "minigame", spec))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_the_census_names_a_judge_hash_mismatch() {
    let (store, root, _source) = scaffolded("sys-minigame-mismatch");
    let (args, judge) = minigame_args(&root);
    store.define_system(&args).unwrap();
    fs::write(&judge, b"tampered").unwrap();
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    let body = err.census.expect("the census rides the refusal");
    assert_eq!(
        check_named(&body, "system:coin-flip:judge")["status"],
        "unverified"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------- SYS-08/09: scenes and the descent law ----------

fn scene_args(scene_id: &str, graph: Value) -> Value {
    let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "scene_id": scene_id, "graph": graph});
    args["envelope"]["record_id"] = json!(format!("rec-scene-{scene_id}"));
    args
}

fn three_node_graph() -> Value {
    json!({"nodes": [{"id": "entry"}, {"id": "vault"}, {"id": "shrine"}],
               "edges": [{"from": "entry", "to": "vault"},
                         {"from": "vault", "to": "shrine"}],
               "links": [{"id": "l1", "from": "entry", "to": "shrine"}]})
}

#[test]
fn a_three_node_scene_defines_and_validates() {
    let (store, root, _source) = scaffolded("sys-scene");
    let body = store
        .define_scene(&scene_args("gatehouse", three_node_graph()))
        .unwrap();
    assert_eq!(body["status"], "candidate");
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
        .unwrap();
    assert_eq!(verdict["valid"], true);
    assert_eq!(verdict["refusals"], json!([]));
    let _ = fs::remove_dir_all(&root);
}

// ---------- TIMING-01: audio as timing reference ----------

fn voice_file(root: &Path) -> (PathBuf, String) {
    let dir = root.join("fixtures");
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("voice.wav");
    let bytes = b"timing-reference voice fixture bytes";
    fs::write(&file, bytes).unwrap();
    (file, sha256_hex(bytes))
}

fn timing_reference(audio: &Path, sha: &str) -> Value {
    json!({
        "audio": {"path": audio.display().to_string(), "sha256": sha},
        "markers": [
            {"name": "line-001", "offset_ms": 1500, "kind": "dialogue"},
            {"name": "beat-01", "offset_ms": 0, "kind": "beat"},
            {"name": "cue-door", "offset_ms": 2750, "kind": "cue"}
        ]
    })
}

fn timed_scene_args(scene_id: &str, reference: Value) -> Value {
    let mut args = scene_args(scene_id, three_node_graph());
    args["timing_reference"] = reference;
    args
}

#[test]
fn a_timed_scene_defines_validates_and_reads_its_map_back() {
    let (store, root, _source) = scaffolded("timing-readback");
    let (voice, sha) = voice_file(&root);
    let body = store
        .define_scene(&timed_scene_args(
            "gatehouse",
            timing_reference(&voice, &sha),
        ))
        .unwrap();
    assert_eq!(body["status"], "candidate");
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
        .unwrap();
    assert_eq!(verdict["valid"], true, "verdict: {verdict}");
    let audio_row = verdict["timing_findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["row"] == "audio")
        .expect("audio finding")
        .clone();
    assert_eq!(audio_row["status"], "verified");
    assert_eq!(audio_row["actual_sha256"], sha.as_str());
    // The consumption contract: the map reads back with the
    // markers at exactly the offsets they were authored at.
    let map = store
        .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
        .unwrap();
    assert_eq!(map["format"], "meister-timing-map/1");
    assert_eq!(map["hash_verified"], true);
    assert_eq!(map["audio"]["sha256"], sha.as_str());
    let markers = map["markers"].as_array().unwrap();
    assert_eq!(markers.len(), 3);
    assert_eq!(markers[0]["name"], "line-001");
    assert_eq!(markers[0]["offset_ms"], 1500);
    assert_eq!(markers[0]["kind"], "dialogue");
    assert_eq!(markers[2]["name"], "cue-door");
    assert_eq!(markers[2]["offset_ms"], 2750);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_project_relative_audio_path_resolves_against_the_project_dir() {
    let (store, root, _source) = scaffolded("timing-relative");
    let dir = root.join("first-light/audio");
    fs::create_dir_all(&dir).unwrap();
    let bytes = b"relative voice bytes";
    fs::write(dir.join("voice.wav"), bytes).unwrap();
    let reference = json!({
        "audio": {"path": "audio/voice.wav", "sha256": sha256_hex(bytes)},
        "markers": [{"name": "line-001", "offset_ms": 250, "kind": "dialogue"}]
    });
    store
        .define_scene(&timed_scene_args("gatehouse", reference))
        .unwrap();
    let map = store
        .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
        .unwrap();
    assert_eq!(map["hash_verified"], true);
    assert_eq!(map["markers"][0]["offset_ms"], 250);
    assert!(
        map["audio"]["resolved_path"]
            .as_str()
            .unwrap()
            .ends_with("first-light/audio/voice.wav"),
        "map: {map}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn freeze_refuses_a_tampered_timing_reference_and_adopts_the_restored_one() {
    let (store, root, _source) = scaffolded("timing-freeze");
    let (voice, sha) = voice_file(&root);
    store
        .define_scene(&timed_scene_args(
            "gatehouse",
            timing_reference(&voice, &sha),
        ))
        .unwrap();
    // The verdict pack pins the record's current canonical
    // hash, read from the stored record itself.
    let record_file = root.join("first-light/scenes/gatehouse.json");
    let record: Value = serde_json::from_str(&fs::read_to_string(&record_file).unwrap()).unwrap();
    let pin = record_hash(&record);
    let adopt = |store: &Store| {
        store.record_verdict(&json!({
            "envelope": envelope(),
            "project_id": "first-light",
            "pack_id": "pack-timing",
            "decision_ref": "TIMING-01 freeze control",
            "ruling": "adopt",
            "subjects": [{"record_id": "rec-scene-gatehouse", "sha256": pin}],
        }))
    };
    // Tampered: the reference no longer verifies, so
    // adoption is refused with the hash-mismatch code — the
    // scene is never frozen against a retimed file.
    fs::write(&voice, b"tampered voice bytes").unwrap();
    let err = adopt(&store).unwrap_err();
    assert_eq!(err.code, "timing_reference_hash_mismatch");
    // Restored byte-for-byte: adoption proceeds.
    fs::write(&voice, b"timing-reference voice fixture bytes").unwrap();
    let body = adopt(&store).unwrap();
    assert_eq!(body["ruling"], "adopt");
    let _ = fs::remove_dir_all(&root);
}

// ---------- TIMING-01: adversarial ----------

#[test]
fn adv_a_tampered_audio_file_fails_validation_and_the_timing_read() {
    let (store, root, _source) = scaffolded("timing-tamper");
    let (voice, sha) = voice_file(&root);
    store
        .define_scene(&timed_scene_args(
            "gatehouse",
            timing_reference(&voice, &sha),
        ))
        .unwrap();
    fs::write(&voice, b"tampered voice bytes").unwrap();
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
        .unwrap();
    assert_eq!(verdict["valid"], false);
    assert!(
        verdict["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "timing_reference_hash_mismatch"),
        "verdict: {verdict}"
    );
    let err = store
        .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
        .unwrap_err();
    assert_eq!(err.code, "timing_reference_hash_mismatch");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_missing_audio_file_is_a_named_refusal_not_a_silent_pass() {
    let (store, root, _source) = scaffolded("timing-missing");
    let (voice, sha) = voice_file(&root);
    store
        .define_scene(&timed_scene_args(
            "gatehouse",
            timing_reference(&voice, &sha),
        ))
        .unwrap();
    fs::remove_file(&voice).unwrap();
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "gatehouse"}))
        .unwrap();
    assert_eq!(verdict["valid"], false);
    assert!(
        verdict["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "timing_reference_file_missing"),
        "verdict: {verdict}"
    );
    let err = store
        .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "gatehouse"}))
        .unwrap_err();
    assert_eq!(err.code, "timing_reference_file_missing");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_hand_edited_record_with_duplicate_marker_names_is_refused() {
    let (store, root, _source) = scaffolded("timing-dupe");
    let (voice, sha) = voice_file(&root);
    let mut reference = timing_reference(&voice, &sha);
    reference["markers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "line-001", "offset_ms": 4000, "kind": "cue"}));
    let dir = root.join("first-light/scenes");
    fs::create_dir_all(&dir).unwrap();
    let record = json!({"record_type": "meister_scene",
               "project_id": "first-light", "scene_id": "dupe",
               "status": "candidate", "envelope": envelope(),
               "graph": three_node_graph(), "timing_reference": reference});
    fs::write(dir.join("dupe.json"), record.to_string()).unwrap();
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "dupe"}))
        .unwrap();
    assert_eq!(verdict["valid"], false);
    assert!(
        verdict["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "timing_marker_duplicate_name"),
        "verdict: {verdict}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_define_refuses_malformed_timing_references() {
    let (store, root, _source) = scaffolded("timing-shape");
    let (voice, sha) = voice_file(&root);
    // A digest that is not 64 hex characters.
    let mut bad = timing_reference(&voice, &sha);
    bad["audio"]["sha256"] = json!("not-a-digest");
    assert!(store.define_scene(&timed_scene_args("s1", bad)).is_err());
    // A marker kind outside the vocabulary.
    let mut bad = timing_reference(&voice, &sha);
    bad["markers"][0]["kind"] = json!("solo");
    assert!(store.define_scene(&timed_scene_args("s2", bad)).is_err());
    // A negative offset.
    let mut bad = timing_reference(&voice, &sha);
    bad["markers"][0]["offset_ms"] = json!(-5);
    assert!(store.define_scene(&timed_scene_args("s3", bad)).is_err());
    // A fractional offset — no floats in records.
    let mut bad = timing_reference(&voice, &sha);
    bad["markers"][0]["offset_ms"] = json!(1500.5);
    assert!(store.define_scene(&timed_scene_args("s4", bad)).is_err());
    // A marker name declared twice.
    let mut bad = timing_reference(&voice, &sha);
    bad["markers"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "beat-01", "offset_ms": 10, "kind": "beat"}));
    assert!(store.define_scene(&timed_scene_args("s5", bad)).is_err());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_scene_without_a_timing_reference_has_no_timing_read() {
    let (store, root, _source) = scaffolded("timing-absent");
    store
        .define_scene(&scene_args("plain", three_node_graph()))
        .unwrap();
    let err = store
        .get_scene_timing(&json!({"project_id": "first-light",
                                      "scene_id": "plain"}))
        .unwrap_err();
    assert_eq!(err.code, "timing_reference_absent");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_cycle_where_the_scene_declares_itself_acyclic_is_refused() {
    let (store, root, _source) = scaffolded("sys-scene-cycle");
    let mut graph = three_node_graph();
    graph["acyclic"] = json!(true);
    graph["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({"from": "shrine", "to": "entry"}));
    store.define_scene(&scene_args("loop", graph)).unwrap();
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "loop"}))
        .unwrap();
    assert_eq!(verdict["valid"], false);
    assert!(
        verdict["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "graph_cycle"),
        "verdict: {verdict}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_dangling_dialogue_link_is_refused() {
    let (store, root, _source) = scaffolded("sys-scene-dangling");
    let mut graph = three_node_graph();
    graph["links"][0]["to"] = json!("nowhere");
    store.define_scene(&scene_args("broken", graph)).unwrap();
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "broken"}))
        .unwrap();
    assert_eq!(verdict["valid"], false);
    assert!(
        verdict["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "graph_dangling_ref"),
        "verdict: {verdict}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_an_oversized_scene_graph_is_refused() {
    let (store, root, _source) = scaffolded("sys-scene-oversized");
    let nodes: Vec<Value> = (0..513).map(|i| json!({"id": format!("n{i}")})).collect();
    let graph = json!({"nodes": nodes, "edges": []});
    // Define refuses it outright (bound_exceeded)…
    let err = store
        .define_scene(&scene_args("huge", graph.clone()))
        .unwrap_err();
    assert_eq!(err.code, "bound_exceeded");
    // …and a hand-written oversized record (authored behind
    // the server's back) is refused by the validator.
    let dir = root.join("first-light/scenes");
    fs::create_dir_all(&dir).unwrap();
    let record = json!({"record_type": "meister_scene",
               "project_id": "first-light", "scene_id": "huge",
               "status": "candidate", "envelope": envelope(),
               "graph": graph});
    fs::write(dir.join("huge.json"), record.to_string()).unwrap();
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "huge"}))
        .unwrap();
    assert_eq!(verdict["valid"], false);
    assert!(
        verdict["refusals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "bound_exceeded"),
        "verdict: {verdict}"
    );
    let _ = fs::remove_dir_all(&root);
}

// ---------------------------------------------------------
// STAGE-01 — the STAGE scene idiom: the cured hub record
// validates with its below-bar rows named; the convicted
// forms are refused with both records named.

/// The cured hub room (the R3-S6 record the Owner passed
/// at S0), transcribed as a stage block: a one-point rig
/// at VP (624, -42), full-room framing at scale 1000,
/// doors of 270/282 units against figures of 234/248, the
/// camp stone anchored mid-floor with its light capped
/// at 850 milli, room luminance 42800/29500/108900 milli
/// — and the below-bar rows the cure still carries: no
/// foreground lip, a parchment/sans Guide plate, a single
/// light source, doors at 1088 milli of the tallest
/// figure against the 1500 bar.
fn hub_stage() -> Value {
    json!({
        "part_tables": [
            {"table_id": "set", "parts": [
                {"part_id": "back-wall", "kind": "wall"},
                {"part_id": "floor", "kind": "ground"},
                {"part_id": "camp-stone", "kind": "light-anchor"}
            ]},
            {"table_id": "doors", "parts": [
                {"part_id": "chamber-door", "kind": "door",
                 "height_units": 270, "leaf": "iron-dark",
                 "plaque": "slate"},
                {"part_id": "side-door", "kind": "door",
                 "height_units": 282, "leaf": "iron-dark",
                 "plaque": "slate"}
            ]},
            {"table_id": "figures", "parts": [
                {"part_id": "delver", "kind": "figure", "height_units": 234},
                {"part_id": "keeper", "kind": "figure", "height_units": 248}
            ]}
        ],
        "camera_rig": {
            "projection": "one-point",
            "vanishing_point": [624, -42],
            "framing": "full-room",
            "scale_milli": 1000
        },
        "composition": {
            "depth_planes": ["back-wall", "mid-ground", "ground-band"],
            "figure_grounding": "within-ground-band",
            "panel_form": "guide-popup",
            "guide_plate": {"surface": "parchment", "typeface": "sans"},
            "light": {
                "sources": 1,
                "grade": "one-warm-grade",
                "anchor_ref": "set:camp-stone",
                "anchor_depth": "mid-floor",
                "stone_cap_milli": 850
            },
            "luminance_milli": {"mean": 42800, "median": 29500, "p95": 108900},
            "placements": [
                {"part_ref": "set:camp-stone", "plane": "ground-band",
                 "depth_band": "mid-floor"},
                {"part_ref": "doors:chamber-door", "plane": "back-wall",
                 "depth_band": "back"},
                {"part_ref": "figures:delver", "plane": "ground-band",
                 "depth_band": "mid-floor"},
                {"part_ref": "figures:keeper", "plane": "ground-band",
                 "depth_band": "mid-floor"}
            ]
        }
    })
}

fn stage_scene(store: &Store, stage: Value) -> Value {
    let mut args = scene_args("hub", three_node_graph());
    args["stage"] = stage;
    store.define_scene(&args).expect("define");
    store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
        .expect("validate")
}

fn finding_codes(verdict: &Value) -> Vec<&str> {
    verdict["stage_findings"]
        .as_array()
        .map(|rows| rows.iter().filter_map(|r| r["code"].as_str()).collect())
        .unwrap_or_default()
}

fn refusal_codes(verdict: &Value) -> Vec<&str> {
    verdict["refusals"]
        .as_array()
        .map(|rows| rows.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

#[test]
fn a_hub_shaped_stage_scene_validates_with_its_below_bar_rows_named() {
    let (store, root, _source) = scaffolded("stage-hub");
    let verdict = stage_scene(&store, hub_stage());
    assert_eq!(verdict["valid"], json!(true));
    assert!(refusal_codes(&verdict).is_empty());
    let mut codes = finding_codes(&verdict);
    codes.sort_unstable();
    assert_eq!(
        codes,
        [
            "stage_foreground_plane_missing",
            "stage_guide_plate_below_bar",
            "stage_ratio_below_bar",
            "stage_single_light_source",
        ]
    );
    let findings = verdict["stage_findings"].as_array().expect("findings");
    assert!(findings.iter().all(|f| f["severity"] == json!("below_bar")));
    let ratio = findings
        .iter()
        .find(|f| f["code"] == json!("stage_ratio_below_bar"))
        .expect("the S16 finding");
    assert_eq!(ratio["row"], json!("S16"));
    assert_eq!(ratio["measured_milli"], json!(1088));
    assert_eq!(ratio["bar_milli"], json!(1500));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_stage_scene_meeting_every_bar_has_no_findings() {
    let (store, root, _source) = scaffolded("stage-bar");
    let mut stage = hub_stage();
    stage["part_tables"][1]["parts"][0]["height_units"] = json!(400);
    stage["part_tables"][1]["parts"][1]["height_units"] = json!(420);
    stage["composition"]["depth_planes"] =
        json!(["back-wall", "mid-ground", "ground-band", "foreground-lip"]);
    stage["composition"]["guide_plate"] = json!({"surface": "dark", "typeface": "serif-bracketed"});
    stage["composition"]["light"]["sources"] = json!(3);
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(true));
    assert_eq!(verdict["stage_findings"], json!([]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_canopy_far_plane_satisfies_the_layered_place() {
    let (store, root, _source) = scaffolded("stage-canopy");
    let mut stage = hub_stage();
    stage["composition"]["depth_planes"] = json!([
        "canopy",
        "silhouette",
        "mid-ground",
        "ground-band",
        "foreground-lip"
    ]);
    stage["composition"]["placements"][1]["plane"] = json!("silhouette");
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(true));
    assert!(!finding_codes(&verdict).contains(&"stage_foreground_plane_missing"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_scene_without_a_stage_block_validates_exactly_as_before() {
    let (store, root, _source) = scaffolded("stage-absent");
    store
        .define_scene(&scene_args("hub", three_node_graph()))
        .expect("define");
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
        .expect("validate");
    assert_eq!(verdict["valid"], json!(true));
    assert!(verdict.get("stage_findings").is_none());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_defined_stage_block_is_stored_on_the_record() {
    let (store, root, _source) = scaffolded("stage-stored");
    let mut args = scene_args("hub", three_node_graph());
    args["stage"] = hub_stage();
    let body = store.define_scene(&args).expect("define");
    let record: Value = serde_json::from_str(
        &fs::read_to_string(body["record_path"].as_str().expect("path")).expect("read"),
    )
    .expect("parse");
    assert_eq!(
        record["stage"]["camera_rig"]["vanishing_point"],
        json!([624, -42])
    );
    assert_eq!(
        record["stage"]["composition"]["luminance_milli"]["mean"],
        json!(42800)
    );
    assert_eq!(
        record["stage"]["part_tables"][1]["parts"][0]["height_units"],
        json!(270)
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_foreground_lip_and_several_sources_clear_the_s15_and_s17_flags() {
    let (store, root, _source) = scaffolded("stage-clear");
    let mut stage = hub_stage();
    stage["composition"]["depth_planes"] =
        json!(["back-wall", "mid-ground", "ground-band", "foreground-lip"]);
    stage["composition"]["light"]["sources"] = json!(3);
    let verdict = stage_scene(&store, stage);
    let mut codes = finding_codes(&verdict);
    codes.sort_unstable();
    assert_eq!(
        codes,
        ["stage_guide_plate_below_bar", "stage_ratio_below_bar"]
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_stage_verdict_is_a_read_and_writes_nothing() {
    let (store, root, _source) = scaffolded("stage-read");
    let mut args = scene_args("hub", three_node_graph());
    args["stage"] = hub_stage();
    store.define_scene(&args).expect("define");
    let before = tree(&root);
    store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
        .expect("validate");
    assert_eq!(tree(&root), before);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_standing_panel_stage_scene_is_refused() {
    let (store, root, _source) = scaffolded("stage-panel");
    let mut stage = hub_stage();
    stage["composition"]["panel_form"] = json!("standing-panel");
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_panel_form_removed"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_dangling_part_reference_is_refused_with_both_records_named() {
    let (store, root, _source) = scaffolded("stage-dangling");
    let mut stage = hub_stage();
    stage["composition"]["placements"][0]["part_ref"] = json!("doors:missing-door");
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_dangling_ref"));
    let finding = verdict["stage_findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|f| f["code"] == json!("stage_dangling_ref"))
        .expect("the REF finding");
    let detail = finding["detail"].as_str().expect("detail");
    assert!(detail.contains("hub"), "the scene is named: {detail}");
    assert!(
        detail.contains("doors:missing-door"),
        "the reference is named: {detail}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_parchment_door_is_refused() {
    let (store, root, _source) = scaffolded("stage-parchment-door");
    let mut stage = hub_stage();
    stage["part_tables"][1]["parts"][0]["leaf"] = json!("parchment");
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_door_ui_material"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_figure_taller_than_the_smallest_door_is_refused() {
    let (store, root, _source) = scaffolded("stage-scale");
    let mut stage = hub_stage();
    stage["part_tables"][2]["parts"][1]["height_units"] = json!(280);
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_scale_contradiction"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_cropped_camera_rig_is_refused() {
    let (store, root, _source) = scaffolded("stage-camera");
    let mut stage = hub_stage();
    stage["camera_rig"]["scale_milli"] = json!(1080);
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_camera_crops_room"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_figure_pasted_before_a_backdrop_is_refused() {
    let (store, root, _source) = scaffolded("stage-backdrop");
    let mut stage = hub_stage();
    stage["composition"]["figure_grounding"] = json!("before-backdrop");
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_figure_not_grounded"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_stage_scene_with_no_light_source_is_refused() {
    let (store, root, _source) = scaffolded("stage-nolight");
    let mut stage = hub_stage();
    stage["composition"]["light"]["sources"] = json!(0);
    let verdict = stage_scene(&store, stage);
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"stage_no_light_source"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_duplicate_stage_part_is_refused_at_define_without_writing() {
    let (store, root, _source) = scaffolded("stage-duplicate");
    let before = tree(&root);
    let mut stage = hub_stage();
    stage["part_tables"][2]["parts"]
        .as_array_mut()
        .expect("parts")
        .push(json!({"part_id": "delver", "kind": "figure", "height_units": 200}));
    let mut args = scene_args("hub", three_node_graph());
    args["stage"] = stage;
    let err = store.define_scene(&args).expect_err("refused");
    assert_eq!(err.code, "invalid_record");
    assert_eq!(tree(&root), before);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_an_oversized_stage_block_is_refused_at_define_without_writing() {
    let (store, root, _source) = scaffolded("stage-oversized");
    let before = tree(&root);
    let mut stage = hub_stage();
    let tables: Vec<Value> = (0..17)
        .map(|i| json!({"table_id": format!("t{i}"), "parts": []}))
        .collect();
    stage["part_tables"] = json!(tables);
    let mut args = scene_args("hub", three_node_graph());
    args["stage"] = stage;
    let err = store.define_scene(&args).expect_err("refused");
    assert_eq!(err.code, "bound_exceeded");
    assert_eq!(tree(&root), before);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_malformed_stage_block_written_behind_the_server_is_refused() {
    let (store, root, _source) = scaffolded("stage-malformed");
    let body = store
        .define_scene(&scene_args("hub", three_node_graph()))
        .expect("define");
    let path = body["record_path"].as_str().expect("path").to_string();
    let mut record: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("parse");
    record["stage"] = json!({"camera_rig": 42});
    fs::write(
        &path,
        serde_json::to_string_pretty(&record).expect("encode"),
    )
    .expect("write");
    let verdict = store
        .validate_scene(&json!({"project_id": "first-light",
                                    "scene_id": "hub"}))
        .expect("validate");
    assert_eq!(verdict["valid"], json!(false));
    assert!(refusal_codes(&verdict).contains(&"invalid_record"));
    let _ = fs::remove_dir_all(&root);
}

fn floor(floor_id: &str, chambers: &[&str], doors: Value) -> Value {
    json!({"floor_id": floor_id,
               "chambers": chambers.iter().map(|c| json!({"id": c})).collect::<Vec<_>>(),
               "entry_points": [{"id": "landing"}],
               "doors": doors})
}

fn descent_layout() -> Value {
    json!({"floors": [
        floor("floor-1", &["entry-hall", "vault"],
              json!([{"id": "d1", "between": ["entry-hall", "vault"]}])),
        floor("floor-2", &["crypt"], json!([])),
        floor("floor-3", &["deep-vault"], json!([]))
    ],
    "stairs": [
        {"id": "s1", "from_floor": "floor-1", "to_floor": "floor-2",
         "direction": "both"},
        {"id": "s2", "from_floor": "floor-2", "to_floor": "floor-3",
         "direction": "both"}
    ]})
}

fn level_args(layout: Value) -> Value {
    let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "level_id": "the-descent", "layout": layout});
    args["envelope"]["record_id"] = json!("rec-level-descent");
    args
}

// ---- SYS-11b: chamber -> scene references at compose ----

const FLOOR12_CHAMBERS: [&str; 5] = [
    "core-alone",
    "panic-handlers-and-entry",
    "volatile-and-memory-mapped-doors",
    "interrupts-and-critical-sections",
    "driver-shape",
];

/// The SYS-11 Floor 12 record set (meister-rung2-gate-20261116
/// evidence): the prerequisite DAG, the five chamber scenes,
/// and the level layout exactly as composed then.
fn floor12_store(tag: &str) -> (Store, PathBuf) {
    let (store, root, _source) = scaffolded(tag);
    store
        .define_system(&system_args(
            "floor-12-prereqs",
            "progression_dag",
            json!({"nodes": [{"id": "floor-5"}, {"id": "floor-9"},
                                 {"id": "floor-12", "requires": ["floor-5"]}]}),
        ))
        .unwrap();
    for scene in FLOOR12_CHAMBERS {
        store
            .define_scene(&scene_args(
                scene,
                json!({"acyclic": true,
                           "nodes": [{"id": "enter"}, {"id": "encounter"}, {"id": "proof"}],
                           "edges": [{"from": "enter", "to": "encounter"},
                                     {"from": "encounter", "to": "proof"}]}),
            ))
            .unwrap();
    }
    (store, root)
}

fn floor12_layout() -> Value {
    let chambers: Vec<Value> = FLOOR12_CHAMBERS.iter().map(|c| json!({"id": c})).collect();
    let doors: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("door-{i}"),
                       "between": [FLOOR12_CHAMBERS[i], FLOOR12_CHAMBERS[i + 1]]})
        })
        .collect();
    json!({"floors": [{"floor_id": "floor-12", "chambers": chambers, "doors": doors,
                           "entry_points": [{"id": "stairs-from-floor-11"},
                                            {"id": "stairs-to-floor-13"}]}],
               "gates": [{"id": "gate-prereqs", "system_id": "floor-12-prereqs"}]})
}

fn floor12_level_args(layout: Value) -> Value {
    let mut args = json!({"envelope": envelope(), "project_id": "first-light",
               "level_id": "floor-12", "layout": layout, "triggers": []});
    args["envelope"]["record_id"] = json!("sys11-level");
    args
}

#[test]
fn sys11b_the_floor12_record_set_composes_unchanged() {
    let (store, root) = floor12_store("s11b-v1");
    let layout = floor12_layout();
    let body = store
        .compose_level(&floor12_level_args(layout.clone()))
        .unwrap();
    assert_eq!(body["floor_count"], 1);
    let record = store
        .find_record_by_id("first-light", "sys11-level")
        .unwrap();
    assert_eq!(record["layout"], layout, "the layout is stored as given");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sys11b_chambers_referencing_their_scenes_compose() {
    let (store, root) = floor12_store("s11b-v2");
    let mut layout = floor12_layout();
    for (i, scene) in FLOOR12_CHAMBERS.iter().enumerate() {
        layout["floors"][0]["chambers"][i]["scene_id"] = json!(scene);
    }
    store
        .compose_level(&floor12_level_args(layout.clone()))
        .unwrap();
    let record = store
        .find_record_by_id("first-light", "sys11-level")
        .unwrap();
    assert_eq!(
        record["layout"]["floors"][0]["chambers"][4]["scene_id"],
        "driver-shape"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sys11b_a_reference_resolves_by_scene_id_not_chamber_id() {
    // Chamber ids and scene ids are separate namespaces: a
    // chamber may carry any declared scene.
    let (store, root) = floor12_store("s11b-v3");
    let mut layout = floor12_layout();
    layout["floors"][0]["chambers"][0]["scene_id"] = json!("driver-shape");
    store.compose_level(&floor12_level_args(layout)).unwrap();
    let _ = fs::remove_dir_all(&root);
}

/// Compose must be refused and the store left byte-identical.
fn sys11b_refused(store: &Store, root: &Path, layout: Value) -> StoreError {
    let before = tree(root);
    let err = store
        .compose_level(&floor12_level_args(layout))
        .unwrap_err();
    assert_eq!(tree(root), before, "a refused compose writes nothing");
    err
}

#[test]
fn adv_sys11b_a_dangling_scene_reference_is_refused_naming_both() {
    let (store, root) = floor12_store("s11b-a1");
    let mut layout = floor12_layout();
    layout["floors"][0]["chambers"][2]["scene_id"] = json!("ghost-scene");
    let err = sys11b_refused(&store, &root, layout);
    assert_eq!(err.code, "graph_dangling_ref");
    for named in [
        "level floor-12",
        "chamber volatile-and-memory-mapped-doors",
        "scene ghost-scene",
    ] {
        assert!(err.message.contains(named), "{named}: {}", err.message);
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_sys11b_a_scene_of_another_project_does_not_resolve() {
    let (store, root) = floor12_store("s11b-a2");
    let mut other = create_args();
    other["name"] = json!("Other Place");
    let other_id = store.create_project(&other).unwrap()["project_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(other_id, "first-light");
    let mut foreign = scene_args("foreign-scene", three_node_graph());
    foreign["project_id"] = json!(other_id);
    store.define_scene(&foreign).unwrap();
    let mut layout = floor12_layout();
    layout["floors"][0]["chambers"][0]["scene_id"] = json!("foreign-scene");
    let err = sys11b_refused(&store, &root, layout);
    assert_eq!(err.code, "graph_dangling_ref", "{}", err.message);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_sys11b_a_non_string_scene_reference_is_invalid() {
    let (store, root) = floor12_store("s11b-a3");
    let mut layout = floor12_layout();
    layout["floors"][0]["chambers"][1]["scene_id"] = json!({"id": "core-alone"});
    let err = sys11b_refused(&store, &root, layout);
    assert_eq!(err.code, "invalid_record", "{}", err.message);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_synthetic_three_floor_descent_composes() {
    let (store, root, _source) = scaffolded("sys-descent");
    let body = store.compose_level(&level_args(descent_layout())).unwrap();
    assert_eq!(body["status"], "candidate");
    assert_eq!(body["floor_count"], 3);
    assert!(root.join("first-light/levels/the-descent.json").is_file());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_floor_with_no_entry_point_is_a_descent_violation() {
    let (store, root, _source) = scaffolded("sys-descent-noentry");
    let mut layout = descent_layout();
    layout["floors"][1]["entry_points"] = json!([]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    assert!(err.message.contains("floor-2"), "message: {}", err.message);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_floor_with_no_chambers_is_a_descent_violation() {
    let (store, root, _source) = scaffolded("sys-descent-nochamber");
    let mut layout = descent_layout();
    layout["floors"][0]["chambers"] = json!([]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_one_sided_door_is_a_descent_violation() {
    let (store, root, _source) = scaffolded("sys-descent-door");
    let mut layout = descent_layout();
    layout["floors"][0]["doors"] = json!([{"id": "d-ghost", "between": ["entry-hall", "nowhere"]}]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    assert!(err.message.contains("d-ghost"), "message: {}", err.message);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_skipped_floor_is_a_descent_violation() {
    let (store, root, _source) = scaffolded("sys-descent-skip");
    let mut layout = descent_layout();
    layout["stairs"] = json!([
        {"id": "s1", "from_floor": "floor-1", "to_floor": "floor-3",
         "direction": "both"}
    ]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_missing_stairs_pair_is_a_descent_violation() {
    let (store, root, _source) = scaffolded("sys-descent-unpaired");
    let mut layout = descent_layout();
    layout["stairs"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["id"] != "s2");
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    assert!(err.message.contains("floor-3"), "message: {}", err.message);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_one_way_stairs_are_a_descent_violation() {
    // D-1659: the player descends AND ascends between floors.
    let (store, root, _source) = scaffolded("sys-descent-oneway");
    let mut layout = descent_layout();
    layout["stairs"][0]["direction"] = json!("down");
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_stairs_to_an_undeclared_floor_are_a_descent_violation() {
    let (store, root, _source) = scaffolded("sys-descent-ghost");
    let mut layout = descent_layout();
    layout["stairs"][1]["to_floor"] = json!("floor-99");
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn level_with_narrative_composes() {
    // NAR-04: dialogue at the camp (a chamber) and the
    // stairs (a trigger), an encounter placed in a declared
    // chamber — the narrative half is real at Rung 3.
    let (store, root, source) = scaffolded("nar-compose");
    store.add_cast(&cast_args(&source)).unwrap();
    store
        .author_dialogue(&json!({"envelope": envelope(), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "a", "speaker": "warden", "text": "Halt."}]}))
        .unwrap();
    let mut layout = descent_layout();
    layout["narrative"] = json!([
        {"floor_id": "floor-1", "chamber": "entry-hall",
         "dialogue_id": "gate-words"}
    ]);
    layout["encounters"] = json!([
        {"id": "e1", "floor_id": "floor-2", "chamber": "crypt"}
    ]);
    let mut args = level_args(layout);
    args["triggers"] = json!([{"id": "t1", "dialogue": "gate-words"}]);
    let body = store.compose_level(&args).unwrap();
    assert_eq!(body["floor_count"], 3);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_level_undeclared_dialogue_link_is_refused() {
    let (store, root, _source) = scaffolded("nar-compose-dangling");
    let mut layout = descent_layout();
    layout["narrative"] = json!([
        {"floor_id": "floor-1", "chamber": "entry-hall",
         "dialogue_id": "no-such-dialogue"}
    ]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "graph_dangling_ref");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_level_encounter_in_undeclared_room_is_refused() {
    let (store, root, _source) = scaffolded("nar-compose-room");
    let mut layout = descent_layout();
    layout["encounters"] = json!([
        {"id": "e1", "floor_id": "floor-1", "chamber": "nowhere"}
    ]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn census_sanitization_hit_locates_the_field() {
    let (store, root) = nar_store("san1");
    store
        .author_dialogue(&json!({"envelope": envelope(), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "a", "speaker": "warden",
                           "text": "The Qompass gate stands."}]}))
        .unwrap();
    fs::write(
        root.join("first-light/denylist.json"),
        "{\"terms\": [\"qompass\"]}",
    )
    .unwrap();
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    assert_eq!(err.code, "canon_unverified");
    let body = err.census.expect("census body rides the refusal");
    assert_eq!(body["counts"]["sanitization_hits"], 1);
    assert!(
        body["failures"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.as_str().unwrap().contains("lines[0].text")),
        "the hit locates its field: {body}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn census_differentiation_collision_and_overlap_report() {
    let (store, root, source) = scaffolded("nar-diff");
    store.add_cast(&cast_args(&source)).unwrap();
    // A second member with the same display name.
    let mut twin = cast_args(&source);
    twin["character_id"] = json!("warden-twin");
    twin["envelope"]["record_id"] = json!("rec-cast-twin");
    store.add_cast(&twin).unwrap();
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    let body = err.census.expect("census body rides the refusal");
    assert!(
        body["failures"].as_array().unwrap().iter().any(|f| f
            .as_str()
            .unwrap()
            .contains("differentiation:warden:warden-twin")),
        "the collision is a named failure: {body}"
    );
    let pairs = body["differentiation"].as_array().unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0]["name_collision"], true);
    assert_eq!(pairs[0]["descriptor_overlap"], 1.0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_gate_on_an_undeclared_progression_system_is_dangling() {
    let (store, root, _source) = scaffolded("sys-descent-gate");
    let mut layout = descent_layout();
    layout["gates"] = json!([{"id": "g1", "system_id": "no-such-dag"}]);
    let err = store.compose_level(&level_args(layout)).unwrap_err();
    assert_eq!(err.code, "graph_dangling_ref");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_descent_with_declared_gates_and_minigames_composes() {
    let (store, root, _source) = scaffolded("sys-descent-full");
    store
        .define_system(&system_args(
            "descent-dag",
            "progression_dag",
            json!({"nodes": [{"id": "floor-1"},
                                 {"id": "floor-2", "requires": ["floor-1"]}]}),
        ))
        .unwrap();
    let judge_dir = root.join("first-light/judges");
    fs::create_dir_all(&judge_dir).unwrap();
    fs::write(judge_dir.join("coin.txt"), b"abc").unwrap();
    store
        .define_system(&system_args(
            "coin-flip",
            "minigame",
            json!({"rules": "call it",
                       "judge": {"path": "judges/coin.txt", "sha256": ABC_SHA}}),
        ))
        .unwrap();
    let mut layout = descent_layout();
    layout["gates"] = json!([{"id": "g1", "system_id": "descent-dag"}]);
    layout["minigames"] = json!([{"id": "m1", "system_id": "coin-flip"}]);
    let body = store.compose_level(&level_args(layout)).unwrap();
    assert_eq!(body["floor_count"], 3);
    let _ = fs::remove_dir_all(&root);
}

// ---------- adversarial ----------

#[test]
fn adv_any_write_after_a_census_makes_it_stale() {
    let (store, root, source) = scaffolded("stale-writes");
    let census = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap();
    let mut held = census["state_hash"].as_str().unwrap().to_string();
    // Each kind of write, in turn, strands the census held.
    let mut herald = cast_args(&source);
    herald["character_id"] = json!("herald");
    let mut herald_lock = lock_args(&source);
    herald_lock["character_id"] = json!("herald");
    let writes: [&dyn Fn(); 3] = [
        &|| {
            store.add_cast(&herald).unwrap();
        },
        &|| {
            store.lock_cast(&herald_lock).unwrap();
        },
        // A write behind the server's back counts too.
        &|| {
            let file = root.join("first-light/project.json");
            let mut record: Value =
                serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
            record["name"] = json!("Second Light");
            fs::write(&file, record.to_string()).unwrap();
        },
    ];
    for write in writes {
        write();
        let before = tree(&root);
        let err = store.canon_census(&census_args(&held)).unwrap_err();
        assert_eq!(err.code, "census_stale");
        let body = err.census.expect("the census rides the refusal");
        assert_eq!(body["stale"], true);
        assert_eq!(body["verdict"], "review");
        assert_ne!(body["state_hash"], held.as_str());
        assert!(
            body["failures"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f.as_str().unwrap().starts_with("census_stale: ")),
            "no named census_stale failure: {body}"
        );
        // The refusal is a read: the store is untouched.
        assert_eq!(tree(&root), before);
        held = body["state_hash"].as_str().unwrap().to_string();
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_reordered_records_hash_the_same_and_a_changed_value_does_not() {
    // Two stores, the same records written in opposite order.
    let (first, root_a, source) = scaffolded("reorder-a");
    let (second, root_b) = temp_store("reorder-b");
    second.create_project(&create_args()).unwrap();
    let mut herald = cast_args(&source);
    herald["character_id"] = json!("herald");
    first.add_cast(&cast_args(&source)).unwrap();
    first.add_cast(&herald).unwrap();
    second.add_cast(&herald).unwrap();
    second.add_cast(&cast_args(&source)).unwrap();
    let hash = first.state_hash("first-light").unwrap();
    assert_eq!(second.state_hash("first-light").unwrap(), hash);
    // The keys inside a record file, reversed and re-spaced.
    let file = root_a.join("first-light/cast/warden.json");
    let record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    let reversed: Vec<String> = record
        .as_object()
        .unwrap()
        .iter()
        .rev()
        .map(|(key, value)| format!("  {}:\n {value}", json!(key)))
        .collect();
    fs::write(&file, format!("{{\n{}\n}}", reversed.join(",\n"))).unwrap();
    assert_eq!(first.state_hash("first-light").unwrap(), hash);
    // One changed value is a different state.
    let mut changed = record.clone();
    changed["identity"]["role"] = json!("keeper of the second floor");
    fs::write(&file, changed.to_string()).unwrap();
    assert_ne!(first.state_hash("first-light").unwrap(), hash);
    // So is the same record under another path.
    fs::write(&file, record.to_string()).unwrap();
    assert_eq!(first.state_hash("first-light").unwrap(), hash);
    fs::rename(&file, root_a.join("first-light/cast/moved.json")).unwrap();
    assert_ne!(first.state_hash("first-light").unwrap(), hash);
    let _ = fs::remove_dir_all(&root_a);
    let _ = fs::remove_dir_all(&root_b);
}

#[test]
fn adv_stale_outranks_unverified_and_the_body_shows_both() {
    let (store, root, source) = scaffolded("stale-and-unverified");
    let held = store.state_hash("first-light").unwrap();
    // An unlocked character: an unverified claim, and a write.
    store.add_cast(&cast_args(&source)).unwrap();
    let err = store.canon_census(&census_args(&held)).unwrap_err();
    assert_eq!(err.code, "census_stale");
    let body = err.census.unwrap();
    assert_eq!(body["stale"], true);
    assert!(body["unverified"].as_u64().unwrap() > 0);
    // Asked without a prior, the same state is unverified, and
    // says it is current.
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    assert_eq!(err.code, "canon_unverified");
    assert_eq!(err.census.unwrap()["stale"], false);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_malformed_prior_state_hash_is_refused_not_ignored() {
    let (store, root, _source) = locked_project("stale-bad-prior");
    let upper = "A".repeat(64);
    for bad in [json!("abc"), json!(upper), json!(7), json!(["x"])] {
        let err = store
            .canon_census(&json!({"project_id": "first-light", "prior_state_hash": bad}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_input", "{bad}");
        assert!(err.census.is_none());
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_record_that_cannot_be_read_fails_the_hash_and_the_census_closed() {
    let (store, root, _source) = locked_project("state-torn");
    fs::write(root.join("first-light/cast/herald.json"), b"{ torn").unwrap();
    let err = store.state_hash("first-light").unwrap_err();
    assert_eq!(err.code, "invalid_record");
    // No hash, no census: never a pass over a state it could
    // not read.
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_a_state_that_moves_mid_census_is_stale() {
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    // Unmoved, with no prior or the matching prior: current.
    assert!(staleness(&a, &a, None).is_none());
    assert!(staleness(&a, &a, Some(&a)).is_none());
    // Moved while running: stale even when the prior matched
    // the state the census started on.
    assert!(staleness(&a, &b, None).is_some());
    assert!(staleness(&a, &b, Some(&a)).is_some());
    // Unmoved, but not the state the caller's census saw.
    assert!(staleness(&a, &a, Some(&b)).is_some());
}

#[test]
fn adv_held_lock_refuses_every_mutation_store_busy_and_writes_nothing() {
    let (mut store, root, source) = scaffolded("lock-busy");
    store.add_cast(&cast_args(&source)).unwrap();
    store.lock_wait = Duration::from_millis(150);
    let holder = hold_lock(&root);
    let before = tree(&root);
    let started = Instant::now();
    let create = store.create_project(&named_create("Second")).unwrap_err();
    let waited = started.elapsed();
    assert_eq!(create.code, "store_busy");
    // The wait is the bound: not shorter, and not unbounded.
    assert!(waited >= Duration::from_millis(150), "waited {waited:?}");
    assert!(waited < Duration::from_secs(5), "waited {waited:?}");
    let mut other_cast = cast_args(&source);
    other_cast["character_id"] = json!("herald");
    assert_eq!(store.add_cast(&other_cast).unwrap_err().code, "store_busy");
    assert_eq!(
        store.lock_cast(&lock_args(&source)).unwrap_err().code,
        "store_busy"
    );
    assert_eq!(tree(&root), before, "a store_busy call wrote something");
    // Released, the same calls land. The success phase runs
    // with a production-scale bound: STORE_LOCK is process-
    // global, and a parallel test may be inside its own
    // deliberate hold (the mutex-bound test holds it for its
    // full 300 ms), which must not starve these calls.
    drop(holder);
    store.lock_wait = Duration::from_secs(5);
    store.create_project(&named_create("Second")).unwrap();
    store.lock_cast(&lock_args(&source)).unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_refusal_on_a_fresh_root_creates_nothing_not_even_the_lock_file() {
    let (store, root) = temp_store("lock-fresh-refusal");
    let mut bad = create_args();
    bad["engine"] = json!("frostbite");
    assert_eq!(
        store.create_project(&bad).unwrap_err().code,
        "invalid_input"
    );
    let missing = store
        .add_cast(&json!({"envelope": envelope(), "project_id": "nope",
                              "character_id": "warden", "identity": json!({})}))
        .unwrap_err();
    assert_eq!(missing.code, "not_found");
    assert!(!root.exists(), "a refused call created the store root");
}

#[test]
fn adv_refusals_on_a_store_without_a_lock_file_leave_it_byte_identical() {
    // A Rung 1 store predates the lock file. Every refusal —
    // input, record, and state conflicts alike — must leave it
    // exactly as found: no lock file appears.
    let (store, root, source) = scaffolded("lock-legacy");
    store.add_cast(&cast_args(&source)).unwrap();
    store.lock_cast(&lock_args(&source)).unwrap();
    fs::remove_file(root.join(LOCK_FILE)).unwrap();
    let before = tree(&root);
    assert_eq!(
        store.create_project(&create_args()).unwrap_err().code,
        "conflict"
    );
    assert_eq!(
        store.add_cast(&cast_args(&source)).unwrap_err().code,
        "conflict"
    );
    let mut changed = lock_args(&source);
    changed["lock"]["ruling"] = json!("a different ruling");
    assert_eq!(
        store.lock_cast(&changed).unwrap_err().code,
        "identity_lock_conflict"
    );
    let mut broken = cast_args(&source);
    broken["character_id"] = json!("herald");
    broken["identity"]["forms"] = json!([]);
    assert_eq!(store.add_cast(&broken).unwrap_err().code, "invalid_record");
    assert_eq!(tree(&root), before, "a refusal touched the store");
    assert!(!root.join(LOCK_FILE).exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_lock_wait_covers_the_in_process_mutex_too() {
    // A thread parked on the flock holds the in-process mutex;
    // a second thread must give up at the same bound, not wait
    // behind it without limit.
    let (mut store, root, _source) = scaffolded("lock-mutex-bound");
    store.lock_wait = Duration::from_millis(300);
    let holder = hold_lock(&root);
    let started = Instant::now();
    std::thread::scope(|scope| {
        for name in ["Left", "Right"] {
            let store = &store;
            scope.spawn(move || {
                let err = store.create_project(&named_create(name)).unwrap_err();
                assert_eq!(err.code, "store_busy");
            });
        }
    });
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(300), "waited {waited:?}");
    assert!(waited < Duration::from_secs(5), "waited {waited:?}");
    drop(holder);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn duplicate_project_and_traversal_ids_are_refused() {
    let (store, root) = temp_store("conflict");
    store.create_project(&create_args()).unwrap();
    let dup = store.create_project(&create_args()).unwrap_err();
    assert_eq!(dup.code, "conflict");
    let mut args = create_args();
    args["project_id"] = json!("../escape");
    let bad = store.create_project(&args).unwrap_err();
    assert_eq!(bad.code, "invalid_input");
    assert!(!root.join("escape").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn two_model_with_two_canonical_grown_forms_is_refused() {
    let (store, root, source) = scaffolded("two-growns");
    let mut id = identity(&source);
    id["model_scheme"] = json!("two_model");
    id["forms"] = json!([
        {"form_id": "base", "kind": "base", "design_id": "d-base",
         "canon_status": "canonical", "governing_reference_id": "sheet"},
        {"form_id": "grown-a", "kind": "grown", "design_id": "d-a",
         "canon_status": "canonical", "governing_reference_id": "sheet"},
        {"form_id": "grown-b", "kind": "grown", "design_id": "d-b",
         "canon_status": "canonical", "governing_reference_id": "sheet"}
    ]);
    let err = store
        .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": id}))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    assert!(
        !root.join("first-light/cast/warden.json").exists(),
        "a refused cast_add wrote a record"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn quarantined_form_without_ruling_is_refused() {
    let (store, root, source) = scaffolded("quarantine");
    let mut id = identity(&source);
    id["forms"] = json!([
        {"form_id": "sheet", "kind": "stage_sheet", "design_id": "warden-ns1",
         "canon_status": "canonical", "governing_reference_id": "sheet"},
        {"form_id": "alt", "kind": "stage_sheet", "design_id": "warden-alt",
         "canon_status": "quarantined", "governing_reference_id": "sheet"}
    ]);
    // single_model with a second canonical-kind form is fine as
    // long as it is quarantined — but it carries no quarantine
    // record, so the refusal must land.
    let err = store
        .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": id}))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn incomplete_or_mismatched_lock_is_refused() {
    let (store, root, source) = scaffolded("lock-refusals");
    store
        .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
        .unwrap();
    let mut no_thumb = lock(&source);
    no_thumb
        .as_object_mut()
        .unwrap()
        .remove("thumbnail_recognizability");
    let err = store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": no_thumb}))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let mut wrong_ref = lock(&source);
    wrong_ref["governing_reference_id"] = json!("other");
    let err = store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": wrong_ref}))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn conflicting_relock_is_refused_identical_relock_stands() {
    let (store, root, source) = scaffolded("relock");
    store
        .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
        .unwrap();
    let first = store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
        .unwrap();
    let again = store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
        .unwrap();
    assert_eq!(first["lock_hash"], again["lock_hash"]);
    let mut changed = lock(&source);
    changed["ruling"] = json!("a different ruling");
    let err = store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": changed}))
        .unwrap_err();
    assert_eq!(err.code, "identity_lock_conflict");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn tampered_source_fails_the_census_closed() {
    let (store, root, source) = scaffolded("tamper");
    store
        .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
        .unwrap();
    store
        .lock_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                               "character_id": "warden", "lock": lock(&source)}))
        .unwrap();
    fs::write(&source, b"tampered").unwrap();
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    assert_eq!(err.code, "canon_unverified");
    let census = err.census.expect("census body rides the refusal");
    assert!(census["unverified"].as_u64().unwrap() > 0);
    assert_eq!(census["verdict"], "review");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unlocked_cast_fails_the_census() {
    let (store, root, source) = scaffolded("unlocked");
    store
        .add_cast(&json!({"envelope": envelope(), "project_id": "first-light",
                              "character_id": "warden", "identity": identity(&source)}))
        .unwrap();
    let err = store
        .canon_census(&json!({"project_id": "first-light"}))
        .unwrap_err();
    assert_eq!(err.code, "canon_unverified");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn missing_project_is_not_found_not_a_crash() {
    let (store, root) = temp_store("missing");
    let err = store
        .inspect_project(&json!({"project_id": "nope"}))
        .unwrap_err();
    assert_eq!(err.code, "not_found");
    let err = store
        .add_cast(&json!({"envelope": envelope(), "project_id": "nope",
                              "character_id": "warden", "identity": json!({})}))
        .unwrap_err();
    assert_eq!(err.code, "not_found");
    let _ = fs::remove_dir_all(&root);
}

// ---------- Rung 3: narrative (NAR-01..03) ----------

fn nar_store(tag: &str) -> (Store, PathBuf) {
    let (store, root) = temp_store(&format!("nar-{tag}"));
    let source = source_file(&root);
    store.create_project(&create_args()).unwrap();
    store
        .define_system(&json!({"envelope": envelope(), "project_id": "first-light",
        "system_id": "core-flags", "kind": "flags",
        "spec": {"flags": [
            {"id": "met-warden", "type": "bool", "initial": false},
            {"id": "trust", "type": "int", "initial": 0, "min": 0, "max": 10}
        ]}}))
        .unwrap();
    store.add_cast(&cast_args(&source)).unwrap();
    (store, root)
}

fn dialogue_args(lines: Value) -> Value {
    json!({"envelope": envelope(), "project_id": "first-light",
               "dialogue_id": "gate-words", "lines": lines})
}

#[test]
fn dialogue_branching_round_trips_unchanged() {
    let (store, _root) = nar_store("t0");
    let lines = json!([
        {"id": "open", "speaker": "warden", "text": "State your errand.",
         "choices": [
             {"label": "Ask about the gate", "target": "gate"},
             {"label": "Leave", "target": "leave"}],
         "effects": [{"flag": "met-warden", "set": true}]},
        {"id": "gate", "speaker": "warden", "text": "It opens for the proven.",
         "conditions": [{"flag": "met-warden", "equals": true}]},
        {"id": "leave", "speaker": "warden", "text": "Then go."}
    ]);
    let body = store
        .author_dialogue(&dialogue_args(lines.clone()))
        .unwrap();
    assert_eq!(body["line_count"], 3);
    let back = store
        .get_dialogue(&json!({"project_id": "first-light",
                                   "dialogue_id": "gate-words"}))
        .unwrap();
    assert_eq!(back["lines"], lines, "the record round-trips unchanged");
}

#[test]
fn adv_dialogue_undeclared_flag_is_refused() {
    let (store, _root) = nar_store("t1");
    let err = store
        .author_dialogue(&dialogue_args(json!([
            {"id": "a", "speaker": "warden", "text": "Hi.",
             "conditions": [{"flag": "never-declared"}]}
        ])))
        .unwrap_err();
    assert_eq!(err.code, "flag_undeclared");
}

#[test]
fn adv_dialogue_unknown_speaker_is_refused() {
    let (store, _root) = nar_store("t2");
    let err = store
        .author_dialogue(&dialogue_args(json!([
            {"id": "a", "speaker": "ghost", "text": "Boo."}
        ])))
        .unwrap_err();
    assert_eq!(err.code, "speaker_unknown");
}

#[test]
fn adv_dialogue_over_line_bound_is_refused() {
    let (store, _root) = nar_store("t3");
    let lines: Vec<Value> = (0..2049)
        .map(|i| json!({"id": format!("l{i}"), "speaker": "warden", "text": "x"}))
        .collect();
    let err = store
        .author_dialogue(&dialogue_args(json!(lines)))
        .unwrap_err();
    assert_eq!(err.code, "bound_exceeded");
}

#[test]
fn adv_dialogue_loose_prose_is_refused() {
    let (store, _root) = nar_store("t4");
    let err = store
        .author_dialogue(&dialogue_args(json!(["just some prose"])))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
}

#[test]
fn reaction_locked_character_takes_a_profile() {
    let (store, root) = nar_store("t5");
    let source = source_file(&root);
    store.lock_cast(&lock_args(&source)).unwrap();
    let body = store
        .set_reaction(&json!({"envelope": envelope(), "project_id": "first-light",
                "character_id": "warden", "emotion": "defiance",
                "posture": "weight back, chin up", "gesture": "hand off the hilt",
                "stance": "feet planted wide"}))
        .unwrap();
    assert_eq!(body["status"], "candidate");
}

#[test]
fn adv_reaction_unlocked_character_is_refused() {
    let (store, _root) = nar_store("t6");
    let err = store
        .set_reaction(&json!({"envelope": envelope(), "project_id": "first-light",
                "character_id": "warden", "emotion": "defiance",
                "posture": "weight back", "gesture": "hand off the hilt",
                "stance": "feet planted"}))
        .unwrap_err();
    assert_eq!(err.code, "identity_unlocked");
}

#[test]
fn adv_reaction_unknown_character_is_refused() {
    let (store, _root) = nar_store("t7");
    let err = store
        .set_reaction(&json!({"envelope": envelope(), "project_id": "first-light",
                "character_id": "nobody", "emotion": "defiance",
                "posture": "weight back", "gesture": "hand off the hilt",
                "stance": "feet planted"}))
        .unwrap_err();
    assert_eq!(err.code, "not_found");
}

#[test]
fn story_two_ending_arc_defines() {
    let (store, _root) = nar_store("t8");
    let body = store
        .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
        "arc_id": "gate-arc",
        "beats": [
            {"id": "arrive", "choices": [
                {"label": "Prove", "target": "proven"},
                {"label": "Turn back", "target": "turned"}]},
            {"id": "proven", "kind": "ending"},
            {"id": "turned", "kind": "ending"}
        ]}))
        .unwrap();
    assert_eq!(body["beat_count"], 3);
}

#[test]
fn adv_story_undeclared_scene_ref_is_refused() {
    let (store, _root) = nar_store("t9");
    let err = store
        .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
                "arc_id": "gate-arc",
                "beats": [{"id": "arrive", "refs": {"scenes": ["no-such-scene"]}}]}))
        .unwrap_err();
    assert_eq!(err.code, "graph_dangling_ref");
}

#[test]
fn adv_story_quest_undeclared_flag_is_refused() {
    let (store, _root) = nar_store("t10");
    let err = store
        .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
                "arc_id": "gate-arc",
                "beats": [{"id": "arrive", "quests": [
                    {"id": "q1", "title": "Prove it", "objective_flag": "nope"}]}]}))
        .unwrap_err();
    assert_eq!(err.code, "flag_undeclared");
}

// ---------- NAR-06: playtest ----------

fn slice_store(tag: &str) -> (Store, PathBuf) {
    let (store, root) = nar_store(tag);
    store
        .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
        "arc_id": "gate-arc",
        "beats": [
            {"id": "arrive", "choices": [
                {"label": "Prove", "target": "proven"},
                {"label": "Turn back", "target": "turned"}]},
            {"id": "proven", "kind": "ending"},
            {"id": "turned", "kind": "ending"}
        ]}))
        .unwrap();
    (store, root)
}

#[test]
fn playtest_slice_reaches_every_ending() {
    let (store, root) = slice_store("pt1");
    let body = store
        .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "gate-arc"}))
        .unwrap();
    assert_eq!(body["playthroughs"], 2);
    assert_eq!(body["endings_reached"], 2);
    assert_eq!(body["endings_unreached"], json!([]));
    assert_eq!(body["bound_hit"], false);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn playtest_twin_reports_the_unreached_ending_by_id() {
    let (store, root) = nar_store("pt2");
    store
        .define_story(&json!({"envelope": envelope(), "project_id": "first-light",
        "arc_id": "gate-arc",
        "beats": [
            {"id": "arrive", "choices": [
                {"label": "Prove", "target": "proven"}]},
            {"id": "proven", "kind": "ending"},
            {"id": "lost", "kind": "ending"}
        ]}))
        .unwrap();
    let body = store
        .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "gate-arc"}))
        .unwrap();
    assert_eq!(body["playthroughs"], 1);
    assert_eq!(body["endings_reached"], 1);
    assert_eq!(body["endings_unreached"], json!(["lost"]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn playtest_two_runs_are_byte_identical() {
    let (store, root) = slice_store("pt3");
    let args = json!({"project_id": "first-light", "graph_ref": "gate-arc"});
    let a = store.generate_playtest(&args).unwrap();
    let b = store.generate_playtest(&args).unwrap();
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn playtest_cyclic_dialogue_terminates() {
    let (store, root) = nar_store("pt4");
    store
        .author_dialogue(&json!({"envelope": envelope(), "project_id": "first-light",
        "dialogue_id": "loop-words",
        "lines": [
            {"id": "a", "speaker": "warden", "text": "Again?",
             "choices": [
                 {"label": "Loop", "target": "b"},
                 {"label": "Stop", "target": "exit"}]},
            {"id": "b", "speaker": "warden", "text": "And again?",
             "choices": [
                 {"label": "Loop", "target": "a"},
                 {"label": "Stop", "target": "exit"}]},
            {"id": "exit", "speaker": "warden", "text": "Done."}
        ]}))
        .unwrap();
    let body = store
        .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "loop-words"}))
        .unwrap();
    assert_eq!(body["playthroughs"], 2, "a->exit and a->b->exit: {body}");
    assert_eq!(body["endings_reached"], 1);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_playtest_oversized_graph_is_refused_before_traversal() {
    let (store, root) = nar_store("pt5");
    // A hand-written record over the node bound (define
    // would never admit it).
    let beats: Vec<Value> = (0..513).map(|i| json!({"id": format!("b{i}")})).collect();
    let record = json!({"record_type": "meister_story_arc",
            "project_id": "first-light", "arc_id": "huge", "beats": beats});
    fs::create_dir_all(root.join("first-light/narrative")).unwrap();
    fs::write(
        root.join("first-light/narrative/huge.json"),
        serde_json::to_string(&record).unwrap(),
    )
    .unwrap();
    let err = store
        .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "huge"}))
        .unwrap_err();
    assert_eq!(err.code, "playtest_bound_exceeded");
    let _ = fs::remove_dir_all(&root);
}

// ---------- FRZ: verdicts, freeze, lifecycle ----------

fn env_id(id: &str) -> Value {
    json!({"record_id": id, "origin_lane": "qompass",
               "content_label": "sfw", "evidence": "frz test"})
}

fn subject_now(store: &Store, project_id: &str, record_id: &str) -> Value {
    let record = store
        .find_record_by_id(project_id, record_id)
        .expect("subject exists");
    json!({"record_id": record_id, "sha256": record_hash(&record)})
}

fn frz_dialogue(store: &Store) {
    store
        .author_dialogue(
            &json!({"envelope": env_id("rec-dlg"), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "open", "speaker": "warden", "text": "State your business."}]}),
        )
        .unwrap();
}

fn verdict_args(pack: &str, ruling: &str, subjects: Value) -> Value {
    json!({"envelope": env_id("rec-verdict"), "project_id": "first-light",
               "pack_id": pack, "decision_ref": "D-TEST",
               "ruling": ruling, "subjects": subjects})
}

#[test]
fn verdict_adopt_freezes_and_thaw_releases() {
    let (bare, bare_root, _bare_src) = scaffolded("frz1-bare");
    assert_eq!(
        bare.inspect_project(&json!({"project_id": "first-light"}))
            .unwrap()["lifecycle"],
        "scaffolded"
    );
    let _ = fs::remove_dir_all(&bare_root);
    let (store, root) = nar_store("frz1");
    frz_dialogue(&store);
    assert_eq!(
        store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap()["lifecycle"],
        "authoring"
    );
    let body = store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-dlg")]),
        ))
        .unwrap();
    assert_eq!(body["subjects"], 1);
    assert_eq!(body["seq"], 1);
    assert_eq!(
        store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap()["lifecycle"],
        "frozen_slice"
    );
    // Frozen: the define path answers frozen_record.
    let err = store
        .author_dialogue(
            &json!({"envelope": env_id("rec-dlg-2"), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "open", "speaker": "warden", "text": "Edited."}]}),
        )
        .unwrap_err();
    assert_eq!(err.code, "frozen_record");
    // Thaw: a later send_back on the same subject.
    store
        .record_verdict(&verdict_args(
            "pack-2",
            "send_back",
            json!([subject_now(&store, "first-light", "rec-dlg")]),
        ))
        .unwrap();
    assert_eq!(
        store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap()["lifecycle"],
        "authoring"
    );
    // Thawed: the define path is back to its normal
    // conflict.
    let err = store
        .author_dialogue(
            &json!({"envelope": env_id("rec-dlg-2"), "project_id": "first-light",
                "dialogue_id": "gate-words",
                "lines": [{"id": "open", "speaker": "warden", "text": "Edited."}]}),
        )
        .unwrap_err();
    assert_eq!(err.code, "conflict");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_verdict_refusals() {
    let (store, root) = nar_store("frz2");
    frz_dialogue(&store);
    // Stale hash: the pack was assembled against a state
    // the record no longer has.
    let err = store
        .record_verdict(&verdict_args(
            "pack-stale",
            "adopt",
            json!([{"record_id": "rec-dlg", "sha256": "0".repeat(64)}]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "verdict_hash_mismatch");
    // Unknown subject.
    let err = store
        .record_verdict(&verdict_args(
            "pack-unknown",
            "adopt",
            json!([{"record_id": "rec-nope", "sha256": "0".repeat(64)}]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "subject_unknown");
    // Empty subject list.
    let err = store
        .record_verdict(&verdict_args("pack-empty", "adopt", json!([])))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    // A ruling outside the enum.
    let err = store
        .record_verdict(&verdict_args(
            "pack-maybe",
            "maybe",
            json!([subject_now(&store, "first-light", "rec-dlg")]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "invalid_input");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn frozen_cast_record_refuses_the_lock() {
    let (store, root) = temp_store("frz3");
    let source = source_file(&root);
    store.create_project(&create_args()).unwrap();
    let mut a = cast_args(&source);
    a["envelope"] = env_id("rec-cast-warden");
    store.add_cast(&a).unwrap();
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-cast-warden")]),
        ))
        .unwrap();
    let err = store.lock_cast(&lock_args(&source)).unwrap_err();
    assert_eq!(err.code, "frozen_record");
    let _ = fs::remove_dir_all(&root);
}

fn census_body(store: &Store) -> Value {
    match store.canon_census(&json!({"project_id": "first-light"})) {
        Ok(body) => body,
        Err(e) => e.census.expect("census body rides the error"),
    }
}

#[test]
fn unit_states_flow_ungated_gated_sealed() {
    let (store, root) = slice_store("frz4");
    let census = census_body(&store);
    assert_eq!(census["counts"]["unit_states"]["ungated"], 1, "{census}");
    store
        .generate_playtest(&json!({"project_id": "first-light",
                                       "graph_ref": "gate-arc"}))
        .unwrap();
    let census = census_body(&store);
    assert_eq!(census["counts"]["unit_states"]["gated"], 1, "{census}");
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-1")]),
        ))
        .unwrap();
    let census = census_body(&store);
    assert_eq!(census["counts"]["unit_states"]["sealed"], 1, "{census}");
    let _ = fs::remove_dir_all(&root);
}

// ---------- EMT: emit ----------

fn emit_store(tag: &str) -> (Store, PathBuf, PathBuf) {
    let (store, root) = nar_store(tag);
    let emit_root = root.join("emit-root");
    fs::create_dir_all(&emit_root).unwrap();
    let store = store.with_emit_root(emit_root.clone());
    (store, root, emit_root)
}

fn freeze_dialogue(store: &Store) {
    frz_dialogue(store);
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(store, "first-light", "rec-dlg")]),
        ))
        .unwrap();
}

fn emit_args(emitter: &str, out_dir: &str, subjects: Value) -> Value {
    json!({"envelope": env_id("rec-emit"), "project_id": "first-light",
               "emitter": emitter, "out_dir": out_dir, "subjects": subjects})
}

fn branching_dialogue(store: &Store) {
    store
        .author_dialogue(
            &json!({"envelope": env_id("rec-dlg2"), "project_id": "first-light",
            "dialogue_id": "gate-words",
            "lines": [
                {"id": "open", "speaker": "warden", "text": "State your errand.",
                 "choices": [
                     {"label": "Ask about the gate", "target": "gate"},
                     {"label": "Leave", "target": "leave"}],
                 "effects": [{"flag": "met-warden", "set": true}]},
                {"id": "gate", "speaker": "warden", "text": "It opens for the proven.",
                 "conditions": [{"flag": "met-warden", "equals": true}]},
                {"id": "leave", "speaker": "warden", "text": "Then go."}
            ]}),
        )
        .unwrap();
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(store, "first-light", "rec-dlg2")]),
        ))
        .unwrap();
}

#[test]
fn renpy_emit_renders_the_project_shape() {
    let (store, _root, emit_root) = emit_store("vn1");
    branching_dialogue(&store);
    let body = store
        .emit(&emit_args("renpy-vn/1", "gate-vn", json!(["rec-dlg2"])))
        .unwrap();
    assert_eq!(body["file_count"], 3);
    let script = fs::read_to_string(emit_root.join("gate-vn/game/script.rpy")).unwrap();
    for needle in [
        "default met_warden = False",
        "label start:",
        "label gate_words_open:",
        "menu:",
        "\"Ask about the gate\":",
        "jump gate_words_gate",
        "$ met_warden = True",
        "if met_warden == True:",
        "label meister_end:",
    ] {
        assert!(
            script.contains(needle),
            "script.rpy missing {needle}:\n{script}"
        );
    }
    let characters = fs::read_to_string(emit_root.join("gate-vn/game/characters.rpy")).unwrap();
    assert!(
        characters.contains("define warden = Character(\"Warden\")"),
        "characters.rpy: {characters}"
    );
    let options = fs::read_to_string(emit_root.join("gate-vn/game/options.rpy")).unwrap();
    assert!(
        options.contains("define config.name ="),
        "options.rpy: {options}"
    );
}

#[test]
fn renpy_emit_twice_is_byte_identical() {
    let (store, _root, emit_root) = emit_store("vn2");
    branching_dialogue(&store);
    store
        .emit(&emit_args("renpy-vn/1", "vn-a", json!(["rec-dlg2"])))
        .unwrap();
    store
        .emit(&emit_args("renpy-vn/1", "vn-b", json!(["rec-dlg2"])))
        .unwrap();
    for rel in ["game/script.rpy", "game/characters.rpy", "game/options.rpy"] {
        let a = fs::read(emit_root.join("vn-a").join(rel)).unwrap();
        let b = fs::read(emit_root.join("vn-b").join(rel)).unwrap();
        assert_eq!(a, b, "{rel} differs between emissions");
    }
}

#[test]
fn lumen_lvn_emit_renders_the_project_shape() {
    let (store, _root, emit_root) = emit_store("lvn1");
    branching_dialogue(&store);
    let body = store
        .emit(&emit_args("lumen-lvn/1", "gate-lvn", json!(["rec-dlg2"])))
        .unwrap();
    assert_eq!(body["file_count"], 1);
    let story = fs::read_to_string(emit_root.join("gate-lvn/story.lvn")).unwrap();
    for needle in [
        "@format lvn-script/1",
        "@title \"First Light\"",
        "f.met_warden: bool = false shared",
        "@actor warden",
        "* gate_words_open | \"gate-words\"",
        "warden \"State your errand.\"",
        "set f.met_warden = true",
        "menu:",
        "\"Ask about the gate\":",
        "jump gate_words_gate",
        "if f.met_warden == true:",
        "jump gate_words_leave",
        "* meister_end",
        "    end",
    ] {
        assert!(
            story.contains(needle),
            "story.lvn missing {needle}:\n{story}"
        );
    }
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn lumen_lvn_emit_twice_is_byte_identical() {
    let (store, _root, emit_root) = emit_store("lvn2");
    branching_dialogue(&store);
    store
        .emit(&emit_args("lumen-lvn/1", "lvn-a", json!(["rec-dlg2"])))
        .unwrap();
    store
        .emit(&emit_args("lumen-lvn/1", "lvn-b", json!(["rec-dlg2"])))
        .unwrap();
    let a = fs::read(emit_root.join("lvn-a/story.lvn")).unwrap();
    let b = fs::read(emit_root.join("lvn-b/story.lvn")).unwrap();
    assert_eq!(a, b, "story.lvn differs between emissions");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn adv_lumen_lvn_emit_refuses_a_non_dialogue_subject() {
    let (store, _root, _emit_root) = emit_store("lvn3");
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-cast-warden")]),
        ))
        .unwrap();
    let err = store
        .emit(&emit_args(
            "lumen-lvn/1",
            "lvn-x",
            json!(["rec-cast-warden"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "subject_kind");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn web_bundle_emit_renders_the_project_shape() {
    let (store, _root, emit_root) = emit_store("web1");
    branching_dialogue(&store);
    let body = store
        .emit(&emit_args("web-bundle/1", "gate-web", json!(["rec-dlg2"])))
        .unwrap();
    assert_eq!(body["file_count"], 2);
    let game = fs::read_to_string(emit_root.join("gate-web/game.js")).unwrap();
    for needle in [
        "emitter web-bundle/1",
        "window.__webvn",
        "\"gate-words\"",
        "\"State your errand.\"",
        "\"Ask about the gate\"",
        "\"met-warden\":false",
        "\"set\":true",
    ] {
        assert!(game.contains(needle), "game.js missing {needle}:\n{game}");
    }
    let level: Value =
        serde_json::from_str(&fs::read_to_string(emit_root.join("gate-web/level.json")).unwrap())
            .unwrap();
    assert_eq!(level["title"], "First Light");
    assert_eq!(level["heroNode"], "Root");
    assert_eq!(level["orbs"].as_array().unwrap().len(), 1);
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn web_bundle_emit_twice_is_byte_identical() {
    let (store, _root, emit_root) = emit_store("web2");
    branching_dialogue(&store);
    store
        .emit(&emit_args("web-bundle/1", "web-a", json!(["rec-dlg2"])))
        .unwrap();
    store
        .emit(&emit_args("web-bundle/1", "web-b", json!(["rec-dlg2"])))
        .unwrap();
    for rel in ["game.js", "level.json"] {
        let a = fs::read(emit_root.join("web-a").join(rel)).unwrap();
        let b = fs::read(emit_root.join("web-b").join(rel)).unwrap();
        assert_eq!(a, b, "{rel} differs between emissions");
    }
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn adv_web_bundle_emit_refuses_a_non_dialogue_subject() {
    let (store, _root, _emit_root) = emit_store("web3");
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-cast-warden")]),
        ))
        .unwrap();
    let err = store
        .emit(&emit_args(
            "web-bundle/1",
            "web-x",
            json!(["rec-cast-warden"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "subject_kind");
    let _ = fs::remove_dir_all(&_root);
}
fn param_inject_spec() -> Value {
    json!({"capabilities": ["create_parameters", "inject_parameters"],
        "custom_parameters": [
            {"parameterName": "ParamBlinkSpeed", "explanation": "blink rate scale",
             "min": 0, "max": 2, "defaultValue": 1}],
        "injections": [
            {"faceFound": true, "mode": "set", "values": [
                {"id": "ParamMouthOpenY", "value": 0.5, "weight": 0.5},
                {"id": "ParamBlinkSpeed", "value": 1.5}]}]})
}

fn freeze_param_inject(store: &Store, system_id: &str, spec: Value) {
    store
        .define_system(&system_args(system_id, "param_inject", spec))
        .unwrap();
    // One verdict pack per system: a pack may be recorded once.
    store
        .record_verdict(
            &json!({"envelope": env_id(&format!("rec-verdict-{system_id}")),
            "project_id": "first-light", "pack_id": format!("pack-{system_id}"),
            "decision_ref": "D-TEST", "ruling": "adopt",
            "subjects": json!([subject_now(store, "first-light", &format!("rec-{system_id}"))])}),
        )
        .unwrap();
}

#[test]
fn param_inject_emit_renders_the_spec_profile() {
    let (store, _root, emit_root) = emit_store("pi1");
    freeze_param_inject(&store, "drive-main", param_inject_spec());
    let body = store
        .emit(&emit_args(
            "param-inject/1",
            "gate-pi",
            json!(["rec-drive-main"]),
        ))
        .unwrap();
    assert_eq!(body["file_count"], 1);
    let raw = fs::read_to_string(emit_root.join("gate-pi/param-inject.json")).unwrap();
    let profile: Value = serde_json::from_str(&raw).unwrap();
    // Round-trip: the emitted file parses back to the same profile.
    assert_eq!(format!("{}\n", canonical_json(&profile)), raw);
    assert_eq!(profile["format"], "param-inject/1");
    assert_eq!(profile["apiName"], "EstateParamInject");
    assert_eq!(profile["apiVersion"], "1.0");
    assert_eq!(profile["transport"]["default_port"], 8001);
    assert_eq!(
        profile["capabilities"],
        json!(["create_parameters", "inject_parameters"])
    );
    let params = profile["parameters"].as_array().unwrap();
    assert_eq!(params.len(), 12, "11 built-ins + 1 custom: {params:?}");
    let angle = &params[0];
    assert_eq!(angle["id"], "ParamAngleX");
    assert_eq!(angle["min"].as_f64(), Some(-30.0));
    assert_eq!(angle["max"].as_f64(), Some(30.0));
    assert_eq!(angle["defaultValue"].as_f64(), Some(0.0));
    let eye = params.iter().find(|p| p["id"] == "ParamEyeLOpen").unwrap();
    assert_eq!(eye["defaultValue"].as_f64(), Some(1.0));
    let custom = params
        .iter()
        .find(|p| p["id"] == "ParamBlinkSpeed")
        .unwrap();
    assert_eq!(custom["builtin"], false);
    assert_eq!(custom["plugin"], "drive-main");
    assert_eq!(custom["max"].as_f64(), Some(2.0));
    assert_eq!(
        profile["custom_parameter_caps"],
        json!({"global": 300, "per_plugin": 100})
    );
    assert_eq!(profile["injection"]["watchdog_ms"], 1000);
    assert_eq!(profile["injection"]["modes"], json!(["set", "add"]));
    assert_eq!(profile["injection"]["weight_min"], 0);
    assert_eq!(profile["injection"]["weight_max"], 1);
    assert_eq!(profile["injection"]["weight_default"], 1);
    assert_eq!(
        profile["injection"]["resolved_format"],
        "estate-faceparams/1"
    );
    let values = &profile["injections"][0]["values"];
    assert_eq!(values[0]["weight"].as_f64(), Some(0.5));
    assert_eq!(
        values[1]["weight"].as_f64(),
        Some(1.0),
        "weight defaults to 1.0"
    );
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn param_inject_emit_twice_is_byte_identical() {
    let (store, _root, emit_root) = emit_store("pi2");
    freeze_param_inject(&store, "drive-main", param_inject_spec());
    store
        .emit(&emit_args(
            "param-inject/1",
            "pi-a",
            json!(["rec-drive-main"]),
        ))
        .unwrap();
    store
        .emit(&emit_args(
            "param-inject/1",
            "pi-b",
            json!(["rec-drive-main"]),
        ))
        .unwrap();
    let a = fs::read(emit_root.join("pi-a/param-inject.json")).unwrap();
    let b = fs::read(emit_root.join("pi-b/param-inject.json")).unwrap();
    assert_eq!(a, b, "param-inject.json differs between emissions");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn adv_param_inject_invalid_name_is_parameter_invalid() {
    let (store, root, _source) = scaffolded("pi-badname");
    let mut spec = param_inject_spec();
    spec["custom_parameters"][0]["parameterName"] = json!("Bad Name!");
    let err = store
        .define_system(&system_args("drive-bad", "param_inject", spec))
        .unwrap_err();
    assert_eq!(err.code, "parameter_invalid");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_param_inject_collision_is_parameter_exists() {
    let (store, _root, _emit_root) = emit_store("pi-collide");
    let mut spec = param_inject_spec();
    spec["custom_parameters"][0]["parameterName"] = json!("ParamAngleX");
    let err = store
        .define_system(&system_args("drive-builtin", "param_inject", spec))
        .unwrap_err();
    assert_eq!(
        err.code, "parameter_exists",
        "built-in collision at define time"
    );
    // Two plugins defining the same custom name pass alone and
    // collide in the combined profile at emit time.
    freeze_param_inject(&store, "drive-a", param_inject_spec());
    freeze_param_inject(&store, "drive-b", param_inject_spec());
    let err = store
        .emit(&emit_args(
            "param-inject/1",
            "pi-x",
            json!(["rec-drive-a", "rec-drive-b"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "parameter_exists");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn adv_param_inject_over_cap_is_parameter_cap_exceeded() {
    let (store, root, _source) = scaffolded("pi-cap");
    let customs: Vec<Value> = (0..101)
        .map(|i| {
            json!({"parameterName": format!("ParamCustom{i}"), "explanation": "cap probe",
                   "min": 0, "max": 1, "defaultValue": 0})
        })
        .collect();
    let err = store
        .define_system(&system_args(
            "drive-cap",
            "param_inject",
            json!({"custom_parameters": customs}),
        ))
        .unwrap_err();
    assert_eq!(err.code, "parameter_cap_exceeded");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_param_inject_unknown_parameter_is_parameter_unknown() {
    let (store, root, _source) = scaffolded("pi-unknown");
    let mut spec = param_inject_spec();
    spec["injections"][0]["values"][0]["id"] = json!("ParamNope");
    let err = store
        .define_system(&system_args("drive-unknown", "param_inject", spec))
        .unwrap_err();
    assert_eq!(err.code, "parameter_unknown");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_param_inject_weight_out_of_range_is_weight_out_of_range() {
    let (store, root, _source) = scaffolded("pi-weight");
    let mut spec = param_inject_spec();
    spec["injections"][0]["values"][0]["weight"] = json!(1.5);
    let err = store
        .define_system(&system_args("drive-weight", "param_inject", spec))
        .unwrap_err();
    assert_eq!(err.code, "weight_out_of_range");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_param_inject_emit_refuses_a_non_param_inject_subject() {
    let (store, _root, _emit_root) = emit_store("pi-kind");
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-cast-warden")]),
        ))
        .unwrap();
    let err = store
        .emit(&emit_args(
            "param-inject/1",
            "pi-x",
            json!(["rec-cast-warden"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "subject_kind");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn adv_renpy_emit_refuses_a_non_dialogue_subject() {
    let (store, _root, _emit_root) = emit_store("vn3");
    // Freeze the cast record and offer it as a subject.
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-cast-warden")]),
        ))
        .unwrap();
    let err = store
        .emit(&emit_args("renpy-vn/1", "vn-x", json!(["rec-cast-warden"])))
        .unwrap_err();
    assert_eq!(err.code, "subject_kind");
}

// ---------- SC1: style-canon/1 (M1 landing) ----------

fn style_canon_fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/style-canon")
        .join(name);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {name}: {e}"))
}

fn define_style_canon(store: &Store, record_id: &str, spec: Value) {
    store
        .define_system(&json!({"envelope": env_id(record_id),
            "project_id": "first-light", "system_id": "style-beat5",
            "kind": "style_canon", "spec": spec}))
        .unwrap();
}

#[test]
fn style_canon_define_freeze_emit_compiles_the_beat5_clip() {
    let (store, _root, emit_root) = emit_store("sc1");
    define_style_canon(&store, "rec-canon", style_canon_fixture("canon-beat5.json"));
    // Emit before the freeze refuses: frozen records only.
    let err = store
        .emit(&emit_args(
            "style-canon-clip/1",
            "canon-out",
            json!(["rec-canon"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "subject_unfrozen");
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-canon")]),
        ))
        .unwrap();
    let body = store
        .emit(&emit_args(
            "style-canon-clip/1",
            "canon-out",
            json!(["rec-canon"]),
        ))
        .unwrap();
    assert_eq!(body["file_count"], 1);
    let text = fs::read_to_string(emit_root.join("canon-out/beat5-11099555.clip.json")).unwrap();
    let clip: Value = serde_json::from_str(&text).unwrap();
    // The landed surface reproduces the C-04 evidence clip's
    // motion exactly: same register hash, channels, keys,
    // values and tangents (the module parity test walks it
    // field by field; here the counts and hash pin it).
    let evidence = style_canon_fixture("clip-beat5.json");
    assert_eq!(clip["rig"], evidence["rig"]);
    assert_eq!(clip["channels"], evidence["channels"]);
    assert_eq!(
        clip["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["keys"].as_array().unwrap().len())
            .sum::<usize>(),
        280
    );
    // A second identical emit is byte-identical.
    store
        .emit(&emit_args(
            "style-canon-clip/1",
            "canon-out",
            json!(["rec-canon"]),
        ))
        .unwrap();
    let again = fs::read_to_string(emit_root.join("canon-out/beat5-11099555.clip.json")).unwrap();
    assert_eq!(text, again);
}

#[test]
fn adv_style_canon_define_refuses_a_malformed_canon_by_name() {
    let (store, _root) = nar_store("sc1-adv");
    // The planted malformed canon of the landing gate: the
    // beat-5 canon with its cycle claimed below the atlas
    // floor (r = 0.24 < 0.30), freeze and all.
    let err = store
        .define_system(&json!({"envelope": env_id("rec-canon-bad"),
            "project_id": "first-light", "system_id": "style-bad",
            "kind": "style_canon",
            "spec": style_canon_fixture("control-cycle-below-floor.json")}))
        .unwrap_err();
    assert_eq!(err.code, "SC1-E-CYCLE-FLOOR");
    assert!(err.message.contains("SC1-E-CYCLE-FLOOR"));
    // And a tampered freeze refuses as a freeze, by name.
    let err = store
        .define_system(&json!({"envelope": env_id("rec-canon-bad2"),
            "project_id": "first-light", "system_id": "style-bad2",
            "kind": "style_canon",
            "spec": style_canon_fixture("control-freeze-mismatch.json")}))
        .unwrap_err();
    assert_eq!(err.code, "SC1-E-FREEZE");
}

#[test]
fn adv_style_canon_emit_refuses_a_non_canon_subject() {
    let (store, _root, _emit_root) = emit_store("sc1-adv2");
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-cast-warden")]),
        ))
        .unwrap();
    let err = store
        .emit(&emit_args(
            "style-canon-clip/1",
            "canon-x",
            json!(["rec-cast-warden"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "subject_kind");
}

#[test]
fn ink_emit_then_parse_reproduces_the_lines() {
    let (store, _root, emit_root) = emit_store("vn4");
    branching_dialogue(&store);
    store
        .emit(&emit_args("ink-json/1", "ink-out", json!(["rec-dlg2"])))
        .unwrap();
    let raw = fs::read_to_string(emit_root.join("ink-out/story.ink.json")).unwrap();
    let doc: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(doc["format"], "meister-ink-json/1");
    assert_eq!(
        doc["variables"]["met-warden"],
        json!({"type": "bool", "initial": false})
    );
    let back = crate::ink::ink_json_to_dialogues(&doc).unwrap();
    assert_eq!(back.len(), 1);
    let original = store
        .get_dialogue(&json!({"project_id": "first-light",
                                  "dialogue_id": "gate-words"}))
        .unwrap();
    assert_eq!(Value::Array(back[0].1.clone()), original["lines"]);
}

#[test]
fn ink_import_authors_a_validated_dialogue() {
    let (store, _root) = nar_store("vn5");
    let record = json!({
        "record_type": "meister_dialogue",
        "dialogue_id": "imported-words",
        "lines": [
            {"id": "a", "speaker": "warden", "text": "From elsewhere.",
             "choices": [{"label": "On", "target": "b"}]},
            {"id": "b", "speaker": "warden", "text": "Arrived."}
        ]
    });
    let doc = crate::ink::dialogues_to_ink_json(&[&record], &json!({})).unwrap();
    let body = store
        .import_ink_dialogue(&json!({"envelope": env_id("rec-imp"),
                "project_id": "first-light", "dialogue_id": "imported-words",
                "ink": doc}))
        .unwrap();
    assert_eq!(body["line_count"], 2);
    let back = store
        .get_dialogue(&json!({"project_id": "first-light",
                                  "dialogue_id": "imported-words"}))
        .unwrap();
    assert_eq!(back["lines"], record["lines"]);
}

#[test]
fn adv_ink_import_refuses_a_dangling_divert() {
    let (store, _root) = nar_store("vn6");
    let doc = json!({
        "format": "meister-ink-json/1", "inkVersion": 21,
        "root": {"knots": {"broken": [
            {"kind": "say", "id": "a", "speaker": "warden", "text": "T.",
             "choices": [{"label": "x", "target": "ghost"}]}]}}
    });
    let err = store
        .import_ink_dialogue(&json!({"envelope": env_id("rec-imp2"),
                "project_id": "first-light", "dialogue_id": "broken", "ink": doc}))
        .unwrap_err();
    assert_eq!(err.code, "ink_dangling_divert");
}

#[test]
fn emit_content_modules_carry_the_frozen_records() {
    let (store, root, emit_root) = emit_store("emt1");
    freeze_dialogue(&store);
    let body = store
        .emit(&emit_args(
            "bevy-rust-content/1",
            "gate-content",
            json!(["rec-dlg"]),
        ))
        .unwrap();
    assert_eq!(body["file_count"], 2, "module + lib.rs: {body}");
    let target = emit_root.join("gate-content");
    let module = fs::read_to_string(target.join("dialogue_gate_words.rs")).unwrap();
    let record = store.find_record_by_id("first-light", "rec-dlg").unwrap();
    let expected = format!(
        "//! Generated by meister_emit (emitter bevy-rust-content/1). Do not edit by hand.\n//! Subject set: {}\n//! Source record: rec-dlg (meister_dialogue), frozen by verdict.\n\n/// The canonical record JSON, exactly as frozen.\npub const DIALOGUE_GATE_WORDS_JSON: &str = \"{}\";\n",
        body["subject_set_hash"].as_str().unwrap(),
        escape_rust_str(&canonical_json(&record)),
    );
    assert_eq!(module, expected);
    let lib = fs::read_to_string(target.join("lib.rs")).unwrap();
    assert!(lib.contains("pub mod dialogue_gate_words;"), "{lib}");
    // The manifest's per-file hashes are the files' hashes.
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(target.join("emit-manifest.json")).unwrap())
            .unwrap();
    for f in manifest["files"].as_array().unwrap() {
        let bytes = fs::read(target.join(f["path"].as_str().unwrap())).unwrap();
        assert_eq!(f["sha256"].as_str().unwrap(), sha256_hex(&bytes));
    }
    // The project now reports the emitted lifecycle.
    assert_eq!(
        store
            .inspect_project(&json!({"project_id": "first-light"}))
            .unwrap()["lifecycle"],
        "emitted"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn emit_twice_is_byte_identical() {
    let (store, root, emit_root) = emit_store("emt2");
    freeze_dialogue(&store);
    let args = emit_args("bevy-rust-content/1", "gate-content", json!(["rec-dlg"]));
    store.emit(&args).unwrap();
    let target = emit_root.join("gate-content");
    let first: Vec<(String, Vec<u8>)> = ["dialogue_gate_words.rs", "lib.rs", "emit-manifest.json"]
        .iter()
        .map(|n| (n.to_string(), fs::read(target.join(n)).unwrap()))
        .collect();
    store.emit(&args).unwrap();
    for (name, bytes) in first {
        assert_eq!(fs::read(target.join(&name)).unwrap(), bytes, "{name}");
    }
    let _ = fs::remove_dir_all(&root);
}

// ---- SYS-11a: recommended-prerequisite edges ----

/// The Floor 12 prerequisite shape (SYS-11 finding 1):
/// floor-12 requires floor-5 and recommends floor-9.
fn floor12_dag(recommend: bool) -> Value {
    let mut floor12 = json!({"id": "floor-12", "requires": ["floor-5"]});
    if recommend {
        floor12["recommends"] = json!(["floor-9"]);
    }
    json!({"nodes": [{"id": "floor-5"}, {"id": "floor-9"}, floor12]})
}

fn freeze_dag(store: &Store, spec: Value) {
    store
        .define_system(&system_args("floor-12-prereqs", "progression_dag", spec))
        .unwrap();
    store
        .record_verdict(&verdict_args(
            "pack-dag",
            "adopt",
            json!([subject_now(store, "first-light", "rec-floor-12-prereqs")]),
        ))
        .unwrap();
}

#[test]
fn sys11a_recommended_edges_validate_and_are_stored() {
    let (store, root, _source) = scaffolded("s11a-v1");
    store
        .define_system(&system_args(
            "floor-12-prereqs",
            "progression_dag",
            floor12_dag(true),
        ))
        .unwrap();
    let record = store
        .find_record_by_id("first-light", "rec-floor-12-prereqs")
        .unwrap();
    assert_eq!(record["spec"]["nodes"][2]["recommends"], json!(["floor-9"]));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sys11a_a_recommended_edge_never_blocks() {
    // b's only incoming edge is recommended, so b is a root
    // (unlocked from the start), and c, required behind b,
    // stays reachable. With explicit roots, a node reached
    // only through a recommended edge is unreachable: advice
    // confers no path.
    let (store, root, _source) = scaffolded("s11a-v2");
    let spec = json!({"nodes": [
        {"id": "a"},
        {"id": "b", "recommends": ["a"]},
        {"id": "c", "requires": ["b"]}
    ]});
    store
        .define_system(&system_args("advice", "progression_dag", spec))
        .unwrap();
    let mut rooted = json!({"roots": ["a"], "nodes": [
        {"id": "a"},
        {"id": "b", "recommends": ["a"]}
    ]});
    let err = store
        .define_system(&system_args("rooted", "progression_dag", rooted.clone()))
        .unwrap_err();
    assert_eq!(err.code, "graph_unreachable", "{}", err.message);
    rooted["nodes"][1]["requires"] = json!(["a"]);
    rooted["nodes"][1]
        .as_object_mut()
        .unwrap()
        .remove("recommends");
    store
        .define_system(&system_args("rooted", "progression_dag", rooted))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sys11a_emit_surfaces_recommended_edges_as_guidance() {
    let (store, root, emit_root) = emit_store("s11a-v3");
    freeze_dag(&store, floor12_dag(true));
    store
        .emit(&emit_args(
            "bevy-rust-content/1",
            "dag",
            json!(["rec-floor-12-prereqs"]),
        ))
        .unwrap();
    let module =
        fs::read_to_string(emit_root.join("dag").join("system_floor_12_prereqs.rs")).unwrap();
    assert!(
            module.ends_with(
                "\n/// Recommended prerequisites, (prerequisite, dependent). Guidance\n/// only: a recommended edge advises and never blocks progression.\npub const SYSTEM_FLOOR_12_PREREQS_RECOMMENDED: &[(&str, &str)] = &[\n    (\"floor-9\", \"floor-12\"),\n];\n"
            ),
            "{module}"
        );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sys11a_hard_edge_only_emit_is_byte_identical_to_pre_amendment() {
    // The expected text is the pre-amendment content_module
    // template verbatim: a hard-edge-only DAG gains nothing.
    let (store, root, emit_root) = emit_store("s11a-v4");
    freeze_dag(&store, floor12_dag(false));
    let body = store
        .emit(&emit_args(
            "bevy-rust-content/1",
            "dag",
            json!(["rec-floor-12-prereqs"]),
        ))
        .unwrap();
    let module =
        fs::read_to_string(emit_root.join("dag").join("system_floor_12_prereqs.rs")).unwrap();
    let record = store
        .find_record_by_id("first-light", "rec-floor-12-prereqs")
        .unwrap();
    let expected = format!(
        "//! Generated by meister_emit (emitter bevy-rust-content/1). Do not edit by hand.\n//! Subject set: {}\n//! Source record: rec-floor-12-prereqs (meister_system), frozen by verdict.\n\n/// The canonical record JSON, exactly as frozen.\npub const SYSTEM_FLOOR_12_PREREQS_JSON: &str = \"{}\";\n",
        body["subject_set_hash"].as_str().unwrap(),
        escape_rust_str(&canonical_json(&record)),
    );
    assert_eq!(module, expected);
    let _ = fs::remove_dir_all(&root);
}

/// Define a DAG that must be refused; the store must be
/// byte-identical afterwards. Returns the refusal code.
fn sys11a_refused(tag: &str, spec: Value) -> &'static str {
    let (store, root, _source) = scaffolded(tag);
    let before = tree(&root);
    let err = store
        .define_system(&system_args("bad-dag", "progression_dag", spec))
        .unwrap_err();
    assert_eq!(tree(&root), before, "a refusal writes nothing");
    let _ = fs::remove_dir_all(&root);
    err.code
}

#[test]
fn adv_sys11a_recommending_an_undeclared_node_is_dangling() {
    let spec = json!({"nodes": [{"id": "a", "recommends": ["ghost"]}]});
    assert_eq!(sys11a_refused("s11a-a1", spec), "graph_dangling_ref");
}

#[test]
fn adv_sys11a_advice_contradicting_a_hard_edge_is_a_cycle() {
    // b requires a; a "recommends" b first: unfollowable.
    let spec = json!({"nodes": [
        {"id": "a", "recommends": ["b"]},
        {"id": "b", "requires": ["a"]}
    ]});
    assert_eq!(sys11a_refused("s11a-a2", spec), "graph_cycle");
    let selfish = json!({"nodes": [{"id": "a", "recommends": ["a"]}]});
    assert_eq!(sys11a_refused("s11a-a2b", selfish), "graph_cycle");
}

#[test]
fn adv_sys11a_an_edge_both_required_and_recommended_is_refused() {
    let spec = json!({"nodes": [
        {"id": "a"},
        {"id": "b", "requires": ["a"], "recommends": ["a"]}
    ]});
    assert_eq!(sys11a_refused("s11a-a3", spec), "invalid_record");
}

#[test]
fn adv_sys11a_malformed_recommends_is_invalid_record() {
    let not_array = json!({"nodes": [{"id": "a"}, {"id": "b", "recommends": "a"}]});
    assert_eq!(sys11a_refused("s11a-a4", not_array), "invalid_record");
    let not_string = json!({"nodes": [{"id": "a"}, {"id": "b", "recommends": [7]}]});
    assert_eq!(sys11a_refused("s11a-a4b", not_string), "invalid_record");
}

#[test]
fn adv_emit_refusals() {
    let (store, root, emit_root) = emit_store("emt3");
    frz_dialogue(&store);
    // Unfrozen subject.
    let err = store
        .emit(&emit_args("bevy-rust-content/1", "x", json!(["rec-dlg"])))
        .unwrap_err();
    assert_eq!(err.code, "subject_unfrozen");
    // Unknown emitter.
    let err = store
        .emit(&emit_args("unity/9", "x", json!(["rec-dlg"])))
        .unwrap_err();
    assert_eq!(err.code, "emitter_unknown");
    // Empty subjects.
    let err = store
        .emit(&emit_args("bevy-rust-content/1", "x", json!([])))
        .unwrap_err();
    assert_eq!(err.code, "subject_empty");
    // Traversal out of the root.
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-dlg")]),
        ))
        .unwrap();
    let err = store
        .emit(&emit_args(
            "bevy-rust-content/1",
            "../escape",
            json!(["rec-dlg"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "emit_path_refused");
    assert!(!emit_root.parent().unwrap().join("escape").exists());
    // A foreign file in the target.
    let target = emit_root.join("occupied");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("foreign.txt"), "not meister's").unwrap();
    let err = store
        .emit(&emit_args(
            "bevy-rust-content/1",
            "occupied",
            json!(["rec-dlg"]),
        ))
        .unwrap_err();
    assert_eq!(err.code, "emit_conflict");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn emit_shell_has_the_estate_shape() {
    let (store, root, emit_root) = emit_store("emt4");
    freeze_dialogue(&store);
    let body = store
        .emit(&emit_args("bevy-shell/1", "gate-shell", json!(["rec-dlg"])))
        .unwrap();
    assert_eq!(body["file_count"], 5, "{body}");
    let target = emit_root.join("gate-shell");
    let cargo = fs::read_to_string(target.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("edition = \"2024\""), "{cargo}");
    assert!(cargo.contains("name = \"first_light\""), "{cargo}");
    let toolchain = fs::read_to_string(target.join("rust-toolchain.toml")).unwrap();
    assert!(toolchain.contains("nightly-2026-10-30"), "{toolchain}");
    let mod_rs = fs::read_to_string(target.join("src/content/mod.rs")).unwrap();
    assert!(mod_rs.contains("pub mod dialogue_gate_words;"), "{mod_rs}");
    assert!(mod_rs.contains("RECORD_COUNT: usize = 1"), "{mod_rs}");
    let main_rs = fs::read_to_string(target.join("src/main.rs")).unwrap();
    assert!(main_rs.contains("#[allow(dead_code)]"), "{main_rs}");
    assert!(target.join("src/content/dialogue_gate_words.rs").exists());
    let _ = fs::remove_dir_all(&root);
}

// ---------- AST: assets ----------

const ASSET_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn ast_store(tag: &str) -> (Store, PathBuf, PathBuf) {
    let (store, root) = temp_store(tag);
    let source = source_file(&root);
    store.create_project(&create_args()).unwrap();
    store.add_cast(&cast_args(&source)).unwrap();
    store.lock_cast(&lock_args(&source)).unwrap();
    (store, root, source)
}

fn full_chain() -> Value {
    json!({
        "canon_references": [{"ref": "sheet", "sha256": ASSET_SHA}],
        "prompt_pair": {"positive": "a warden at a gate", "negative": "blur"},
        "checkpoint": {"name": "wai", "sha256": ASSET_SHA},
        "sampler": {"name": "euler", "steps": 20},
        "conditioning": [],
        "seed": 42,
        "finish_ops": [{"op": "crop"}],
        "final_sha256": ASSET_SHA,
        "verdict": {"ruling": "candidate", "source": "session"},
    })
}

fn intake_args(asset_id: &str, kind: &str) -> Value {
    json!({"envelope": env_id("rec-asset"), "project_id": "first-light",
               "asset_id": asset_id, "sha256": ASSET_SHA, "kind": kind,
               "provenance": {"tool": "wai", "attribution": "verified"}})
}

#[test]
fn intake_one_asset_of_each_kind() {
    let (store, root, _src) = ast_store("ast1");
    for (i, kind) in [
        "still_2d",
        "pixel",
        "animation",
        "model_3d",
        "effect",
        "audio",
        "voice",
        "text",
        "video",
    ]
    .iter()
    .enumerate()
    {
        let body = store
            .asset_intake(&intake_args(&format!("asset-{i}"), kind))
            .unwrap();
        assert_eq!(body["status"], "candidate", "{kind}");
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_intake_refusals() {
    let (store, root, source) = ast_store("ast2");
    // A hash that does not match the bytes.
    let mut a = intake_args("bad-hash", "still_2d");
    a["sha256"] = json!("0".repeat(64));
    a["provenance"]["source_path"] = json!(source.display().to_string());
    let err = store.asset_intake(&a).unwrap_err();
    assert_eq!(err.code, "asset_hash_mismatch");
    // An unknown kind.
    let err = store
        .asset_intake(&intake_args("bad-kind", "hologram"))
        .unwrap_err();
    assert_eq!(err.code, "invalid_record");
    // Provenance missing its tool.
    let mut a = intake_args("no-tool", "pixel");
    a["provenance"] = json!({"attribution": "verified"});
    let err = store.asset_intake(&a).unwrap_err();
    assert_eq!(err.code, "invalid_record");
    // An asset of an undeclared character.
    let mut a = intake_args("ghost-asset", "still_2d");
    a["provenance"]["character_id"] = json!("ghost");
    let err = store.asset_intake(&a).unwrap_err();
    assert_eq!(err.code, "character_unknown");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn chain_complete_reports_true_and_absent_is_typed() {
    let (store, root, _src) = ast_store("ast3");
    let mut a = intake_args("keeper", "still_2d");
    a["chain"] = full_chain();
    store.asset_intake(&a).unwrap();
    let body = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "keeper"}))
        .unwrap();
    assert_eq!(body["chain_complete"], true);
    assert_eq!(body["state"], "candidate");
    store.asset_intake(&intake_args("bare", "pixel")).unwrap();
    let body = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "bare"}))
        .unwrap();
    assert_eq!(body["chain_complete"], false);
    assert_eq!(body["chain_state"], "absent-unverified");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_chain_missing_each_field_is_named() {
    let (store, root, _src) = ast_store("ast4");
    for field in [
        "canon_references",
        "prompt_pair",
        "checkpoint",
        "sampler",
        "conditioning",
        "seed",
        "finish_ops",
        "final_sha256",
    ] {
        let mut chain = full_chain();
        chain.as_object_mut().unwrap().remove(field);
        let mut a = intake_args(&format!("broken-{field}"), "still_2d");
        a["chain"] = chain;
        store.asset_intake(&a).unwrap();
        let err = store
            .asset_chain_get(
                &json!({"project_id": "first-light", "asset_id": format!("broken-{field}")}),
            )
            .unwrap_err();
        assert_eq!(err.code, "chain_incomplete", "{field}");
        assert!(err.message.contains(field), "{field}: {}", err.message);
    }
    // The chain's final hash must be the asset's.
    let mut chain = full_chain();
    chain["final_sha256"] = json!("0".repeat(64));
    let mut a = intake_args("wrong-final", "still_2d");
    a["chain"] = chain;
    store.asset_intake(&a).unwrap();
    let err = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "wrong-final"}))
        .unwrap_err();
    assert_eq!(err.code, "chain_hash_mismatch");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn admission_needs_the_verdict_and_the_drift_measurement() {
    let (store, root, _src) = ast_store("ast5");
    // The chain text claims admission; no verdict stands.
    let mut chain = full_chain();
    chain["verdict"] = json!({"ruling": "admitted", "source": "a note"});
    let mut a = intake_args("hopeful", "still_2d");
    a["chain"] = chain.clone();
    store.asset_intake(&a).unwrap();
    let err = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "hopeful"}))
        .unwrap_err();
    assert_eq!(err.code, "canon_unadopted");
    // Adopt it through a verdict: now admission stands,
    // but there is no drift measurement.
    store
        .record_verdict(&verdict_args(
            "pack-ast",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-asset")]),
        ))
        .unwrap();
    let err = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "hopeful"}))
        .unwrap_err();
    assert_eq!(err.code, "drift_unmeasured");
    // A second asset, adopted with drift attached,
    // reports admitted and complete.
    let mut a2 = intake_args("measured", "still_2d");
    a2["envelope"] = env_id("rec-asset-2");
    a2["chain"] = chain;
    a2["drift"] = json!({"palette_roles": {"hair": "#c33"}, "prompt_conformance": 0.97});
    store.asset_intake(&a2).unwrap();
    store
        .record_verdict(&verdict_args(
            "pack-ast-2",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-asset-2")]),
        ))
        .unwrap();
    let body = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "measured"}))
        .unwrap();
    assert_eq!(body["state"], "admitted");
    assert_eq!(body["chain_complete"], true);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn lock_staleness_fails_the_asset() {
    let (store, root, _src) = ast_store("ast6");
    let mut a = intake_args("warden-sheet", "still_2d");
    a["provenance"]["character_id"] = json!("warden");
    store.asset_intake(&a).unwrap();
    // The standing lock still matches: no refusal.
    store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "warden-sheet"}))
        .unwrap();
    // A different lock stands now (hand-edited, as a
    // re-lock under a new ruling would land it).
    let cast_path = root.join("first-light/cast/warden.json");
    let mut cast: Value = serde_json::from_str(&fs::read_to_string(&cast_path).unwrap()).unwrap();
    cast["identity_lock"]["lock_hash"] = json!("f".repeat(64));
    fs::write(&cast_path, serde_json::to_string_pretty(&cast).unwrap()).unwrap();
    let err = store
        .asset_chain_get(&json!({"project_id": "first-light", "asset_id": "warden-sheet"}))
        .unwrap_err();
    assert_eq!(err.code, "lock_stale");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn custody_frozen_asset_refuses_proposals_and_records_it() {
    let (store, root, _src) = ast_store("ast7");
    let mut chain = full_chain();
    chain["finish_ops"] = json!([{"op": "hand-clean", "human_touched": true}]);
    let mut a = intake_args("touched", "still_2d");
    a["chain"] = chain;
    store.asset_intake(&a).unwrap();
    let err = store.asset_intake(&a).unwrap_err();
    assert_eq!(err.code, "custody_frozen");
    let custody_dir = root.join("first-light/custody");
    let recorded = fs::read_dir(&custody_dir).unwrap().count();
    assert_eq!(recorded, 1, "the refusal is on record");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn route_records_one_handoff_per_media_format() {
    let (store, root, _src) = ast_store("ast8");
    // Every media-map format routes to its owner:
    // media kinds to lumen, voice to eigenstyle.
    let kinds = [
        "still_2d",
        "pixel",
        "animation",
        "model_3d",
        "effect",
        "audio",
        "voice",
        "text",
        "video",
    ];
    for (i, kind) in kinds.iter().enumerate() {
        let asset_id = format!("fmt-{i}");
        store.asset_intake(&intake_args(&asset_id, kind)).unwrap();
        let target = if *kind == "voice" {
            "eigenstyle"
        } else {
            "lumen"
        };
        let body = store
            .asset_route(&json!({"envelope": env_id("rec-route"),
                    "project_id": "first-light", "asset_id": asset_id,
                    "target": target, "purpose": "specialist work"}))
            .unwrap();
        assert_eq!(body["handoff_id"], format!("fmt-{i}-{target}"), "{kind}");
    }
    // Lessons and study routes record too.
    store
        .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "fmt-0",
                "target": "bloch", "purpose": "lesson extraction"}))
        .unwrap();
    store
        .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "fmt-0",
                "target": "fathom", "purpose": "clean-room study"}))
        .unwrap();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_route_refusals() {
    let (store, root, _src) = ast_store("ast9");
    store.asset_intake(&intake_args("one", "still_2d")).unwrap();
    // Unknown target.
    let err = store
        .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "one",
                "target": "nowhere", "purpose": "x"}))
        .unwrap_err();
    assert_eq!(err.code, "invalid_input");
    // Missing asset record.
    let err = store
        .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "ghost",
                "target": "lumen", "purpose": "x"}))
        .unwrap_err();
    assert_eq!(err.code, "record_missing");
    // Fathom claiming the asset itself.
    let err = store
        .asset_route(&json!({"envelope": env_id("rec-route"),
                "project_id": "first-light", "asset_id": "one",
                "target": "fathom", "purpose": "study", "mode": "asset"}))
        .unwrap_err();
    assert_eq!(err.code, "fathom_asset_refused");
    let _ = fs::remove_dir_all(&root);
}

// ---------- AST-06: genesis ledger ----------

fn genesis_arg() -> Value {
    json!({"defaults": {
        "platforms": ["linux", "android"],
        "release_model": "free",
        "outward_reference": "none",
        "language": "en",
        "art_audio_pipeline": "wai + kokoro",
        "accessibility_gate": "estate",
        "packaging": "owned-gradle",
    }})
}

#[test]
fn genesis_block_is_born_inherited_and_read_back() {
    let (store, root) = temp_store("ast10");
    let mut a = create_args();
    a["genesis"] = genesis_arg();
    store.create_project(&a).unwrap();
    let body = store
        .inspect_project(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(body["genesis"]["kind"], "born");
    assert_eq!(body["genesis"]["confirmed"], false);
    assert_eq!(body["genesis"]["defaults"]["packaging"], "owned-gradle");
    assert_eq!(body["genesis"]["record_id"], "genesis-first-light");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn adv_genesis_missing_default_is_named() {
    let (store, root) = temp_store("ast11");
    let mut a = create_args();
    let mut g = genesis_arg();
    g["defaults"].as_object_mut().unwrap().remove("packaging");
    a["genesis"] = g;
    let err = store.create_project(&a).unwrap_err();
    assert_eq!(err.code, "invalid_record");
    assert!(err.message.contains("packaging"), "{}", err.message);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn emit_waits_on_genesis_confirmation() {
    let (store, root) = temp_store("ast12");
    let source = source_file(&root);
    let mut a = create_args();
    a["genesis"] = genesis_arg();
    store.create_project(&a).unwrap();
    store.add_cast(&cast_args(&source)).unwrap();
    store.lock_cast(&lock_args(&source)).unwrap();
    frz_dialogue(&store);
    let emit_root = root.join("emit-root");
    fs::create_dir_all(&emit_root).unwrap();
    let store = store.with_emit_root(emit_root);
    // Freeze the dialogue; the genesis block is still
    // unconfirmed, so emit refuses on the ledger.
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-dlg")]),
        ))
        .unwrap();
    let args = emit_args("bevy-rust-content/1", "out", json!(["rec-dlg"]));
    let err = store.emit(&args).unwrap_err();
    assert_eq!(err.code, "defaults_unconfirmed");
    // Confirm the block as a whole through a verdict.
    store
        .record_verdict(&verdict_args(
            "pack-2",
            "adopt",
            json!([subject_now(&store, "first-light", "genesis-first-light")]),
        ))
        .unwrap();
    let body = store
        .inspect_project(&json!({"project_id": "first-light"}))
        .unwrap();
    assert_eq!(body["genesis"]["confirmed"], true);
    store.emit(&args).unwrap();
    // The ledger moves only through verdicts: a later
    // send_back un-confirms it and emit refuses again.
    store
        .record_verdict(&verdict_args(
            "pack-3",
            "send_back",
            json!([subject_now(&store, "first-light", "genesis-first-light")]),
        ))
        .unwrap();
    let err = store.emit(&args).unwrap_err();
    assert_eq!(err.code, "defaults_unconfirmed");
    let _ = fs::remove_dir_all(&root);
}

// ---------- RPG-01: the Role Playing pack on its live call path ----------

const RPG_PACK: &str = include_str!("../../packs/role_playing/pack.json");

/// A project whose primary genre pack is `primary`, with
/// `secondaries`; its id is `first-light`.
fn genre_scaffolded(name: &str, primary: &str, secondaries: &[&str]) -> (Store, PathBuf) {
    let (store, root) = temp_store(name);
    let mut args = create_args();
    args["genre_pack"] = json!(primary);
    if !secondaries.is_empty() {
        args["secondary_genre_packs"] = json!(secondaries);
    }
    store.create_project(&args).unwrap();
    (store, root)
}

fn pack_args(system_id: &str, pack_kind: &str, spec: Value) -> Value {
    let mut args = system_args(system_id, pack::PACK_SYSTEM_KIND, spec);
    args["pack_kind"] = json!(pack_kind);
    args
}

fn rpg_template(template_id: &str) -> Value {
    let pack: Value = serde_json::from_str(RPG_PACK).unwrap();
    pack["systems_templates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["template_id"] == template_id)
        .unwrap_or_else(|| panic!("template {template_id}"))["spec"]
        .clone()
}

/// A FOE behaviour table (the pack's template) and one FOE on it.
fn with_rpg_foe(name: &str) -> (Store, PathBuf) {
    let (store, root) = genre_scaffolded(name, "role_playing", &[]);
    store
        .define_system(&system_args(
            "wisp-ai",
            "state_machine",
            rpg_template("foe_behaviour"),
        ))
        .unwrap();
    let foe = json!({"display_name": "Wisp", "behaviour": "wisp-ai", "tier": 1,
            "schema_rev": 1});
    store.define_system(&pack_args("wisp", "foe", foe)).unwrap();
    (store, root)
}

/// RPG-01 "Validation: the templates instantiate" — every
/// template of the compiled pack, through the real tools: system
/// templates via `meister_system_define`, floor and region
/// templates (SYS-09 layouts) via `meister_level_compose`.
#[test]
fn every_rpg_template_instantiates_on_an_rpg_project() {
    let (store, root) = genre_scaffolded("rpg-templates", "role_playing", &[]);
    let pack: Value = serde_json::from_str(RPG_PACK).unwrap();
    let templates = pack["systems_templates"].as_array().unwrap();
    assert_eq!(templates.len(), 5);
    let mut levels = 0;
    for t in templates {
        let id = t["template_id"].as_str().unwrap().replace('_', "-");
        let kind = t["system_kind"].as_str().unwrap();
        if kind == pack::LEVEL_TEMPLATE {
            let mut args = level_args(t["spec"].clone());
            args["level_id"] = json!(id);
            store
                .compose_level(&args)
                .unwrap_or_else(|e| panic!("{id}: {e:?}"));
            levels += 1;
        } else {
            store
                .define_system(&system_args(&id, kind, t["spec"].clone()))
                .unwrap_or_else(|e| panic!("{id}: {e:?}"));
        }
    }
    assert_eq!(levels, 2, "a floor and a region template");
    let _ = fs::remove_dir_all(&root);
}

/// RPG-01 "Done when: the pack loads and its validators run on
/// an RPG project" — every kind of the pack, on its live path.
#[test]
fn every_rpg_kind_validates_on_an_rpg_project() {
    let (store, root) = with_rpg_foe("rpg-kinds");
    let records = [
        (
            "wisp-pack",
            "encounter",
            json!({"foes": ["wisp"], "weight": 3, "min_depth": 1, "schema_rev": 1}),
        ),
        (
            "floor-1-table",
            "encounter_table",
            json!({"encounters": ["wisp-pack"], "steps_per_roll": 16, "schema_rev": 1}),
        ),
        (
            "wisp-genesis",
            "enemy_genesis_hook",
            json!({"foe": "wisp", "variant_table": "roguelike:wisp-variants",
                    "schema_rev": 1}),
        ),
        (
            "warden-portraits",
            "portrait_set",
            json!({"character_id": "warden", "expressions": ["calm", "stern"],
                    "schema_rev": 2, "migrated_from": {"schema_rev": 1,
                    "migration": "rev1-to-rev2"}}),
        ),
        (
            "hit-flash",
            "combat_effect",
            json!({"trigger": "on_hit", "hitstop_ms": 60, "schema_rev": 1}),
        ),
        (
            "floor-1-theme",
            "music_cue",
            json!({"midi_asset_id": "theme-1-mid", "loops": true, "schema_rev": 1}),
        ),
        (
            "rev1-to-rev2",
            "data_migration",
            json!({"from_rev": 1, "to_rev": 2, "kinds": ["portrait_set"],
                    "steps": [{"rename": ["faces", "expressions"]}], "reversible": true}),
        ),
    ];
    for (id, kind, spec) in records {
        let body = store
            .define_system(&pack_args(id, kind, spec))
            .unwrap_or_else(|e| panic!("{kind}: {e:?}"));
        assert_eq!(body["kind"], "pack");
        let rec = read_json_file(&root.join(format!("first-light/systems/{id}.json")))
            .unwrap()
            .unwrap();
        assert_eq!(rec["pack_kind"], kind);
        assert_eq!(rec["status"], "candidate");
    }
    let _ = fs::remove_dir_all(&root);
}

/// Selection follows the project: the RPG pack as a secondary
/// selects its kinds just as a primary does.
#[test]
fn a_secondary_role_playing_pack_selects_its_kinds() {
    let (store, root) = genre_scaffolded("rpg-secondary", "puzzle", &["role_playing"]);
    store
        .define_system(&system_args(
            "wisp-ai",
            "state_machine",
            rpg_template("foe_behaviour"),
        ))
        .unwrap();
    let foe = json!({"display_name": "Wisp", "behaviour": "wisp-ai", "tier": 1,
            "schema_rev": 1});
    assert_eq!(
        store.define_system(&pack_args("wisp", "foe", foe)).unwrap()["kind"],
        "pack"
    );
    let _ = fs::remove_dir_all(&root);
}

/// A pack record joins the composed floor: a level's encounter
/// places an RPG encounter table by its system id.
#[test]
fn a_level_places_an_rpg_encounter_table() {
    let (store, root) = with_rpg_foe("rpg-level");
    store
        .define_system(&pack_args(
            "wisp-pack",
            "encounter",
            json!({"foes": ["wisp"], "weight": 1, "schema_rev": 1}),
        ))
        .unwrap();
    store
        .define_system(&pack_args(
            "floor-1-table",
            "encounter_table",
            json!({"encounters": ["wisp-pack"], "steps_per_roll": 16, "schema_rev": 1}),
        ))
        .unwrap();
    let mut layout = rpg_template("region_descent");
    layout["encounters"] = json!([{"id": "e1", "floor_id": "floor-1",
            "chamber": "vault", "system_id": "floor-1-table"}]);
    let body = store.compose_level(&level_args(layout)).unwrap();
    assert_eq!(body["floor_count"], 3);
    let _ = fs::remove_dir_all(&root);
}

/// RPG-01 adversarial: a FOE behaviour table (the pack's own
/// template) with a transition into an undeclared state.
#[test]
fn adv_a_foe_table_with_an_undeclared_state_is_refused() {
    let (store, root) = genre_scaffolded("rpg-undeclared-state", "role_playing", &[]);
    let mut table = rpg_template("foe_behaviour");
    table["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"from": "chase", "to": "berserk"}));
    let before = tree(&root);
    let err = store
        .define_system(&system_args("wisp-ai", "state_machine", table))
        .unwrap_err();
    assert_eq!(err.code, "state_undeclared");
    assert!(err.message.contains("berserk"), "{}", err.message);
    assert_eq!(tree(&root), before, "refusal is pre-mutation");
    let _ = fs::remove_dir_all(&root);
}

/// RPG-01 adversarial: an encounter referencing an undeclared
/// FOE; and a FOE whose behaviour names no behaviour table.
#[test]
fn adv_an_encounter_referencing_an_undeclared_foe_is_refused() {
    let (store, root) = with_rpg_foe("rpg-undeclared-foe");
    let before = tree(&root);
    let enc = json!({"foes": ["wisp", "frost-giant"], "weight": 1, "schema_rev": 1});
    let err = store
        .define_system(&pack_args("giants", "encounter", enc))
        .unwrap_err();
    assert_eq!(err.code, "graph_dangling_ref");
    assert!(err.message.contains("frost-giant"), "{}", err.message);
    let foe = json!({"display_name": "Giant", "behaviour": "giant-ai", "tier": 3,
            "schema_rev": 1});
    let err = store
        .define_system(&pack_args("giant", "foe", foe))
        .unwrap_err();
    assert_eq!(err.code, "graph_dangling_ref");
    assert_eq!(tree(&root), before, "refusals are pre-mutation");
    let _ = fs::remove_dir_all(&root);
}

/// The region template is a SYS-09 shape, so the descent law
/// binds it: a region with a floor skipped by the stairs, or
/// a one-way stair, is refused when instantiated.
#[test]
fn adv_a_region_template_breaking_the_descent_law_is_refused() {
    let (store, root) = genre_scaffolded("rpg-region-law", "role_playing", &[]);
    let before = tree(&root);
    let mut skipped = rpg_template("region_descent");
    skipped["stairs"].as_array_mut().unwrap().pop();
    let err = store.compose_level(&level_args(skipped)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    let mut one_way = rpg_template("region_descent");
    one_way["stairs"][0]["direction"] = json!("down");
    let err = store.compose_level(&level_args(one_way)).unwrap_err();
    assert_eq!(err.code, "descent_violation");
    assert_eq!(tree(&root), before, "refusals are pre-mutation");
    let _ = fs::remove_dir_all(&root);
}

/// Selection is real: a project that did not select the RPG
/// pack cannot author its kinds.
#[test]
fn adv_an_rpg_kind_on_a_project_without_the_pack_is_refused() {
    let (store, root) = genre_scaffolded("rpg-unselected", "puzzle", &["educational"]);
    let before = tree(&root);
    let enc = json!({"foes": [], "weight": 1, "schema_rev": 1});
    let err = store
        .define_system(&pack_args("e", "encounter", enc))
        .unwrap_err();
    assert_eq!(err.code, "pack_kind_not_selected");
    assert_eq!(tree(&root), before, "refusal is pre-mutation");
    let _ = fs::remove_dir_all(&root);
}

/// Carrier misuse: kind pack without pack_kind, pack_kind on a
/// core kind, a record breaking its kind, an unknown pack kind.
#[test]
fn adv_pack_carrier_misuse_is_refused() {
    let (store, root) = with_rpg_foe("rpg-misuse");
    let before = tree(&root);
    let spec = json!({"foes": ["wisp"], "weight": 1, "schema_rev": 1});
    let bare = system_args("e", pack::PACK_SYSTEM_KIND, spec.clone());
    assert_eq!(
        store.define_system(&bare).unwrap_err().code,
        "invalid_input"
    );
    let mut core = system_args("f", "flags", flags_spec());
    core["pack_kind"] = json!("foe");
    assert_eq!(
        store.define_system(&core).unwrap_err().code,
        "invalid_input"
    );
    let mut no_rev = spec.clone();
    no_rev.as_object_mut().unwrap().remove("schema_rev");
    let err = store
        .define_system(&pack_args("e", "encounter", no_rev))
        .unwrap_err();
    assert_eq!(err.code, "record_invalid");
    let err = store
        .define_system(&pack_args("e", "dragon", spec))
        .unwrap_err();
    assert_eq!(err.code, "pack_kind_not_selected");
    assert_eq!(tree(&root), before, "refusals are pre-mutation");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn faceparams_take_define_freeze_emit_compiles_the_planted_clip() {
    let (store, _root, emit_root) = emit_store("fp1");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/faceparams/take-extended.jsonl");
    let take_text = fs::read_to_string(&path).unwrap();
    store
        .define_system(&json!({"envelope": env_id("rec-take"),
            "project_id": "first-light", "system_id": "take-planted",
            "kind": "faceparams_take", "spec": {"take": take_text}}))
        .unwrap();
    store
        .record_verdict(&verdict_args(
            "pack-1",
            "adopt",
            json!([subject_now(&store, "first-light", "rec-take")]),
        ))
        .unwrap();
    let body = store
        .emit(&emit_args(
            "faceparams-clip/1",
            "take-out",
            json!(["rec-take"]),
        ))
        .unwrap();
    // Clip + gesture sidecar.
    assert_eq!(body["file_count"], 2);
    let clip: Value = serde_json::from_str(
        &fs::read_to_string(emit_root.join("take-out/take-planted.clip.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(clip["format"], "torogao-motion-clip/2");
    assert_eq!(clip["channels"].as_array().unwrap().len(), 269);
    let sidecar: Value = serde_json::from_str(
        &fs::read_to_string(emit_root.join("take-out/take-planted.gestures.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sidecar["format"], "estate-faceparams-gestures/1");
    assert_eq!(sidecar["events"].as_array().unwrap().len(), 1);
    assert_eq!(sidecar["events"][0]["type"], "Thumb_Up");
    let _ = fs::remove_dir_all(&_root);
}

#[test]
fn adv_faceparams_take_define_refuses_an_unknown_group_by_name() {
    let (store, _root, _emit_root) = emit_store("fp2");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/faceparams/take-extended.jsonl");
    let mut take_text = fs::read_to_string(&path).unwrap();
    take_text = take_text.replacen("\"pose\"", "\"torso\"", 1);
    let err = store
        .define_system(&json!({"envelope": env_id("rec-take-bad"),
            "project_id": "first-light", "system_id": "take-bad",
            "kind": "faceparams_take", "spec": {"take": take_text}}))
        .unwrap_err();
    assert_eq!(err.code, "unknown_group_id");
    let _ = fs::remove_dir_all(&_root);
}
