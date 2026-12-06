//! End-to-end tests for the tables layer (the CastleDB-shape
//! data-table layer, crates/tables-core) driven against the real
//! meister binary over stdio: create a project, define the trial
//! tables, validate them, export twice and compare digests, and
//! confirm the planted controls are refused. Half validation, half
//! adversarial, per the estate test split. Harness shape follows
//! tests/conformance.rs.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

fn fresh_store() -> PathBuf {
    let seq = STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "meister-tables-e2e-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn rpc_profile(
    profile: Option<&str>,
    store: &std::path::Path,
    requests: &[&str],
) -> Vec<serde_json::Value> {
    let bin = env!("CARGO_BIN_EXE_meister");
    let mut command = Command::new(bin);
    command
        .current_dir(std::env::temp_dir())
        .env("MEISTER_PROJECTS_ROOT", store)
        .env_remove("MEISTER_PROFILE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    if let Some(profile) = profile {
        command.env("MEISTER_PROFILE", profile);
    }
    let mut child = command.spawn().unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        for req in requests {
            writeln!(stdin, "{req}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "server exit: {:?}", out.status);
    let mut resps: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    resps.sort_by_key(|r| r["id"].as_i64().unwrap_or(i64::MAX));
    resps
}

fn rpc_store(store: &std::path::Path, requests: &[&str]) -> Vec<serde_json::Value> {
    rpc_profile(Some("full"), store, requests)
}

/// One call in its own session: rmcp dispatches pipelined requests
/// concurrently, so dependent steps must not share a session.
fn step(store: &std::path::Path, req: &str) -> serde_json::Value {
    let resps = rpc_store(store, &[&discover(), req]);
    resps.into_iter().nth(1).unwrap()
}

fn discover() -> String {
    format!(r#"{{"jsonrpc":"2.0","id":0,"method":"server/discover","params":{{{META}}}}}"#)
}

fn request(id: i64, method: &str, params: serde_json::Value) -> String {
    let mut params = params;
    params["_meta"] = serde_json::json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}});
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        .to_string()
}

fn call(id: i64, tool: &str, args: serde_json::Value) -> String {
    request(
        id,
        "tools/call",
        serde_json::json!({"name": tool, "arguments": args}),
    )
}

fn result_text(resp: &serde_json::Value) -> String {
    resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

fn result_json(resp: &serde_json::Value) -> serde_json::Value {
    serde_json::from_str(&result_text(resp)).unwrap()
}

fn is_error(resp: &serde_json::Value) -> bool {
    resp["result"]["isError"] == serde_json::json!(true)
}

fn envelope() -> serde_json::Value {
    serde_json::json!({"record_id": "rec-tables-e2e", "origin_lane": "qompass",
                       "content_label": "sfw", "evidence": "tables e2e test"})
}

fn trial_doc() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../crates/tables-core/examples/trial-tables.json"
    ))
    .unwrap()
}

fn create_project(id: i64) -> String {
    call(
        id,
        "meister_project_create",
        serde_json::json!({"envelope": envelope(), "project_id": "p1",
                           "name": "Trial Keep", "engine": "godot",
                           "genre_pack": "puzzle"}),
    )
}

fn define(id: i64, tables_id: &str, doc: serde_json::Value) -> String {
    call(
        id,
        "meister_tables_define",
        serde_json::json!({"envelope": envelope(), "project_id": "p1",
                           "tables_id": tables_id, "tables": doc}),
    )
}

// ---------- validation ----------

#[test]
fn tables_run_end_to_end_over_the_wire() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let defined = result_json(&step(&store, &define(2, "trial", trial_doc())));
    assert_eq!(defined["valid"], serde_json::json!(true), "define: {defined:?}");
    assert_eq!(defined["sheets"], serde_json::json!(2));
    assert_eq!(defined["rows"], serde_json::json!(5));
    let validated = result_json(&step(
        &store,
        &call(
            3,
            "meister_tables_validate",
            serde_json::json!({"project_id": "p1", "tables_id": "trial"}),
        ),
    ));
    assert_eq!(validated["valid"], serde_json::json!(true), "validate: {validated:?}");
    // Twin-run determinism over the wire: identical digest, identical
    // export document.
    let export_call = |id: i64| {
        call(
            id,
            "meister_tables_export",
            serde_json::json!({"envelope": envelope(), "project_id": "p1",
                               "tables_id": "trial"}),
        )
    };
    let first_resp = step(&store, &export_call(4));
    assert!(!is_error(&first_resp), "export 1: {first_resp:?}");
    let first = result_json(&first_resp);
    let second = result_json(&step(&store, &export_call(5)));
    assert_eq!(first["sha256"], second["sha256"], "twin-run digests differ");
    assert_eq!(first["export"], second["export"], "twin-run exports differ");
    assert_eq!(
        first["export"]["format"],
        serde_json::json!("meister-tables-export/1")
    );
    assert_eq!(
        first["export"]["sheets"]["enemies"]["rows"][0]["id"],
        serde_json::json!("dock_rat")
    );
    // The export record on disk carries the same digest.
    let record_path = store
        .join("p1")
        .join("tables")
        .join("trial.export.json");
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&record_path).unwrap()).unwrap();
    assert_eq!(record["sha256"], first["sha256"]);
    assert_eq!(record["record_type"], serde_json::json!("meister_tables_export"));
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn tables_tools_serve_on_tables_and_full_but_not_systems_or_core() {
    let store = fresh_store();
    let list = request(1, "tools/list", serde_json::json!({}));
    for (profile, want) in [
        ("tables", true),
        ("full", true),
        ("systems", false),
        ("core", false),
    ] {
        let resps = rpc_profile(Some(profile), &store, &[&discover(), &list]);
        let tools = resps[1]["result"]["tools"].as_array().unwrap();
        let has = tools
            .iter()
            .any(|t| t["name"] == serde_json::json!("meister_tables_define"));
        assert_eq!(has, want, "profile {profile}: tables_define served = {has}");
    }
    let _ = std::fs::remove_dir_all(&store);
}

// ---------- adversarial ----------

#[test]
fn adv_dangling_reference_define_is_refused_and_stores_nothing() {
    let store = fresh_store();
    let mut doc = trial_doc();
    doc["data"]["enemies"][0]["drop"] = serde_json::json!("ghost_item");
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let def = step(&store, &define(2, "broken", doc));
    assert!(is_error(&def), "dangling define answered: {def:?}");
    let text = result_text(&def);
    assert!(text.contains("dangling_ref"), "named code in: {text}");
    // Nothing stored: the follow-up validate finds no such tables.
    let val = step(
        &store,
        &call(
            3,
            "meister_tables_validate",
            serde_json::json!({"project_id": "p1", "tables_id": "broken"}),
        ),
    );
    assert!(is_error(&val), "validate of refused define: {val:?}");
    assert!(
        result_text(&val).contains("not_found"),
        "validate text: {}",
        result_text(&val)
    );
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn adv_type_violation_define_is_refused() {
    let store = fresh_store();
    let mut doc = trial_doc();
    doc["data"]["enemies"][0]["hp"] = serde_json::json!("six");
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let def = step(&store, &define(2, "broken", doc));
    assert!(is_error(&def), "type-violation define answered: {def:?}");
    let text = result_text(&def);
    assert!(text.contains("type_mismatch"), "named code in: {text}");
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn adv_second_define_of_same_id_is_a_conflict() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let def1 = step(&store, &define(2, "trial", trial_doc()));
    assert!(!is_error(&def1), "first define: {def1:?}");
    let def2 = step(&store, &define(3, "trial", trial_doc()));
    assert!(is_error(&def2), "second define answered: {def2:?}");
    assert!(
        result_text(&def2).contains("conflict"),
        "second define text: {}",
        result_text(&def2)
    );
    let _ = std::fs::remove_dir_all(&store);
}
