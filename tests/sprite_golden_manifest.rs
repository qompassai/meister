//! Golden-manifest fixture (G-38): pin the sprite-motion
//! registration manifest's exact shape on the meister side.
//!
//! The golden file `tests/fixtures/sprite-motion-golden-manifest.json`
//! is the canonical manifest produced by sprite-motion's
//! `Registration::to_value`: it is checked into BOTH this repo and
//! the sprite-motion repo (each org's own tree carries its own
//! copy — engine separation doctrine; no cross-repo dependency).
//! The sprite-motion-side test asserts the current `Registration`
//! still serializes to its copy; this test asserts meister still
//! accepts the fixture and returns it unchanged, so a field drift
//! on either side fails a test at commit time instead of at
//! rebuild time.
//!
//! Validation: register the golden manifest through the real
//! server, read it back byte-equal (as a JSON value). Adversarial:
//! the fixture's field set is pinned exactly — a renamed or
//! dropped field in the fixture itself fails the shape test.

//! Sprite-motion registry-store integration: the DESIGN §7
//! manifest entry persisted on the meister spine, driven through
//! the real server over stdio. Half validation, half adversarial.
//!
//! Validation: register → get round-trips the manifest exactly;
//! the registration moves the project state hash while the canon
//! census stays clean; an identical re-register is idempotent;
//! the tools answer `group_not_loaded` outside their profile.
//! Adversarial: an nsfw-labelled manifest is refused by name and
//! writes nothing; an unknown character is refused; malformed
//! manifests (wrong kind, non-canonical hash, empty entry) are
//! refused; a changed re-register is a conflict, never an
//! overwrite, and the stored entry survives it untouched.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

/// SHA-256 of the fixture bytes \`abc\` (FIPS 180-4 example vector).
const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

fn fresh_store() -> PathBuf {
    let seq = STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("meister-sprite-store-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn fixture_file(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "meister-sprite-fixture-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("source.txt");
    std::fs::write(&file, b"abc").unwrap();
    file
}

fn rpc_profile(profile: Option<&str>, store: &std::path::Path, requests: &[&str]) -> Vec<Value> {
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
    let mut resps: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    resps.sort_by_key(|r| r["id"].as_i64().unwrap_or(i64::MAX));
    resps
}

fn rpc(store: &std::path::Path, requests: &[&str]) -> Vec<Value> {
    rpc_profile(Some("full"), store, requests)
}

fn discover() -> String {
    format!(r#"{{"jsonrpc":"2.0","id":0,"method":"server/discover","params":{{{META}}}}}"#)
}

fn request(id: i64, method: &str, params: Value) -> String {
    let mut params = params;
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}});
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn call(id: i64, tool: &str, args: Value) -> String {
    request(id, "tools/call", json!({"name": tool, "arguments": args}))
}

fn result_json(resp: &Value) -> Value {
    let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    serde_json::from_str(text).unwrap_or(Value::Null)
}

fn is_error(resp: &Value) -> bool {
    resp["result"]["isError"] == json!(true)
}

fn envelope(record_id: &str) -> Value {
    json!({"record_id": record_id, "origin_lane": "qompass",
           "content_label": "sfw", "evidence": "sprite registration test"})
}

fn identity(source: &std::path::Path) -> Value {
    let p = source.display().to_string();
    json!({
        "display_name": "Ruby",
        "role": "sprite-motion test character",
        "model_scheme": "single_model",
        "governing_references": [
            {"id": "sheet", "kind": "sprite_sheet", "path": p, "sha256": ABC_SHA,
             "status": "canonical", "source": "sprite fixture"}
        ],
        "appearance_references": [
            {"id": "sheet-view", "path": p, "sha256": ABC_SHA, "source": "sprite fixture"}
        ],
        "rig_references": [
            {"id": "rig", "path": p, "sha256": ABC_SHA, "source": "sprite fixture"}
        ],
        "forms": [
            {"form_id": "sheet", "kind": "stage_sheet", "design_id": "ruby-ns1",
             "canon_status": "canonical", "governing_reference_id": "sheet"}
        ],
        "media_chain": [
            {"path": p, "snapshot_id": "snap-1", "sha256": ABC_SHA,
             "status": "candidate", "verdict": "pending"}
        ],
        "quarantined_variants": []
    })
}

fn golden_manifest() -> Value {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/sprite-motion-golden-manifest.json"
    ))
    .expect("golden manifest fixture must exist");
    serde_json::from_str(&text).expect("golden manifest fixture must parse")
}

/// A store holding project `sprite-game` with cast member `ruby`.
fn seeded_store(tag: &str) -> PathBuf {
    let store = fresh_store();
    let source = fixture_file(tag);
    let create = call(
        1,
        "meister_project_create",
        json!({"envelope": envelope("rec-sprite-create"),
               "project_id": "sprite-game", "name": "Sprite Game",
               "engine": "bevy", "genre_pack": "platformer"}),
    );
    let resps = rpc(&store, &[&discover(), &create]);
    assert!(!is_error(&resps[1]), "create: {}", resps[1]);
    let add = call(
        1,
        "meister_cast_add",
        json!({"envelope": envelope("rec-sprite-cast"),
               "project_id": "sprite-game", "character_id": "ruby",
               "identity": identity(&source)}),
    );
    let resps = rpc(&store, &[&discover(), &add]);
    assert!(!is_error(&resps[1]), "cast_add: {}", resps[1]);
    store
}

fn register_call(record_id: &str, manifest: &Value) -> String {
    call(
        1,
        "meister_sprite_register",
        json!({"envelope": envelope(record_id),
               "project_id": "sprite-game", "manifest": manifest}),
    )
}

fn get_call() -> String {
    call(
        1,
        "meister_sprite_get",
        json!({"project_id": "sprite-game", "character_id": "ruby"}),
    )
}

// ---------- golden fixture ----------

#[test]
fn golden_manifest_field_set_is_exact() {
    let golden = golden_manifest();
    let obj = golden.as_object().expect("golden manifest is an object");
    let mut keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "art_hashes",
            "character_id",
            "content_label",
            "frozen_clip_hashes",
            "kind",
            "provenance",
            "rig_hash"
        ],
        "golden manifest field set drifted"
    );
    assert_eq!(golden["kind"], "sprite-motion");
    assert_eq!(golden["content_label"], "sfw");
}

#[test]
fn golden_manifest_registers_and_round_trips() {
    let store = seeded_store("golden");
    let want = golden_manifest();
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-golden-1", &want)],
    );
    assert!(!is_error(&resps[1]), "register golden: {}", resps[1]);
    let resps = rpc(&store, &[&discover(), &get_call()]);
    assert!(!is_error(&resps[1]), "get golden: {}", resps[1]);
    let got = result_json(&resps[1]);
    assert_eq!(
        got["manifest"], want,
        "meister must return the golden manifest unchanged"
    );
}
