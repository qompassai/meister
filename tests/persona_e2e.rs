//! End-to-end tests for the persona authoring layer
//! (crates/persona-core) driven against the real meister
//! binary over stdio: define a persona-emotion/1 spec, bake a
//! passage against it, and confirm the planted controls are
//! refused. Half validation, half adversarial. Harness shape
//! follows tests/tables_e2e.rs.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

fn fresh_store() -> PathBuf {
    let seq = STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("meister-persona-e2e-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn rpc_store(store: &std::path::Path, requests: &[&str]) -> Vec<serde_json::Value> {
    let bin = env!("CARGO_BIN_EXE_meister");
    let mut command = Command::new(bin);
    command
        .current_dir(std::env::temp_dir())
        .env("MEISTER_PROJECTS_ROOT", store)
        .env("MEISTER_PROFILE", "full")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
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
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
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
    serde_json::json!({"record_id": "rec-persona-e2e", "origin_lane": "qompass",
                       "content_label": "sfw", "evidence": "persona e2e test"})
}

fn default_spec() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../crates/persona-core/examples/default-persona.json"
    ))
    .unwrap()
}

fn create_project(id: i64) -> String {
    call(
        id,
        "meister_project_create",
        serde_json::json!({"envelope": envelope(), "project_id": "p1",
                           "name": "Persona Keep", "engine": "godot",
                           "genre_pack": "puzzle"}),
    )
}

fn define(id: i64, persona_id: &str, spec: serde_json::Value) -> String {
    call(
        id,
        "meister_persona_define",
        serde_json::json!({"envelope": envelope(), "project_id": "p1",
                           "persona_id": persona_id, "spec": spec}),
    )
}

fn bake(id: i64, bake_id: &str, text: &str, tokens: serde_json::Value) -> String {
    call(
        id,
        "meister_persona_bake",
        serde_json::json!({"envelope": envelope(), "project_id": "p1",
                           "persona_id": "host", "bake_id": bake_id,
                           "text": text, "tokens": tokens}),
    )
}

fn good_tokens() -> serde_json::Value {
    serde_json::json!([{"text": "hi", "whitespace": "", "phonemes": "hA",
                        "start_seconds": 0.0, "duration_seconds": 0.2}])
}

// ---------- validation ----------

#[test]
fn persona_define_and_bake_end_to_end_over_the_wire() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let defined = result_json(&step(&store, &define(2, "host", default_spec())));
    assert_eq!(
        defined["valid"],
        serde_json::json!(true),
        "define: {defined:?}"
    );
    assert_eq!(defined["tags"], serde_json::json!(17));
    let sha = defined["sha256"].as_str().unwrap().to_string();
    assert_eq!(sha.len(), 64);

    let baked = result_json(&step(
        &store,
        &bake(3, "b1", "[EMOTION:😊]hi", good_tokens()),
    ));
    assert_eq!(baked["frames"], serde_json::json!(2), "bake: {baked:?}");
    assert_eq!(baked["events"], serde_json::json!(1));
    assert_eq!(baked["spec_sha256"], serde_json::json!(sha));

    // The frozen bake record on disk carries the same identity.
    let record: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(store.join("p1/persona/b1.bake.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(record["format"], serde_json::json!("persona-bake/1"));
    assert_eq!(record["bake"]["spec_sha256"], serde_json::json!(sha));
    assert_eq!(
        record["bake"]["frames"][0]["face"],
        serde_json::json!("estate-faceparams/1")
    );
    assert_eq!(
        record["bake"]["events"][0]["expression"],
        serde_json::json!("happy")
    );
    let _ = std::fs::remove_dir_all(&store);
}

// ---------- adversarial ----------

#[test]
fn adv_define_with_unknown_tag_is_refused_and_stores_nothing() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let mut spec = default_spec();
    spec["tags"] = serde_json::json!([
        {"tag": "🚀", "expression": "rocket", "motion_group": "Excited"}
    ]);
    let refused = step(&store, &define(2, "host", spec));
    assert!(is_error(&refused), "define should refuse: {refused:?}");
    assert!(
        result_text(&refused).contains("spec_unknown_tag"),
        "refusal names its code: {refused:?}"
    );
    assert!(!store.join("p1/persona/host.json").exists());
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn adv_bake_with_unknown_runtime_tag_is_refused() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let defined = step(&store, &define(2, "host", default_spec()));
    assert!(!is_error(&defined), "define: {defined:?}");
    let refused = step(&store, &bake(3, "b1", "[EMOTION:🚀]hi", good_tokens()));
    assert!(is_error(&refused), "bake should refuse: {refused:?}");
    assert!(
        result_text(&refused).contains("unknown_tag"),
        "refusal names its code: {refused:?}"
    );
    assert!(!store.join("p1/persona/b1.bake.json").exists());
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn adv_bake_with_negative_duration_is_refused() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let defined = step(&store, &define(2, "host", default_spec()));
    assert!(!is_error(&defined), "define: {defined:?}");
    let tokens = serde_json::json!([{"text": "hi", "whitespace": "", "phonemes": "hA",
                                     "start_seconds": 0.0, "duration_seconds": -0.2}]);
    let refused = step(&store, &bake(3, "b1", "hi", tokens));
    assert!(is_error(&refused), "bake should refuse: {refused:?}");
    assert!(
        result_text(&refused).contains("token_time"),
        "refusal names its code: {refused:?}"
    );
    let _ = std::fs::remove_dir_all(&store);
}

#[test]
fn adv_bake_against_undefined_persona_is_not_found() {
    let store = fresh_store();
    let created = step(&store, &create_project(1));
    assert!(!is_error(&created), "create: {created:?}");
    let refused = step(&store, &bake(2, "b1", "hi", good_tokens()));
    assert!(is_error(&refused), "bake should refuse: {refused:?}");
    let _ = std::fs::remove_dir_all(&store);
}
