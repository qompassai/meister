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

/// SHA-256 of the fixture bytes `abc` (FIPS 180-4 example vector).
const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const RIG_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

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

fn error_code(resp: &Value) -> String {
    result_json(resp)["error"]["code"]
        .as_str()
        .unwrap_or("")
        .to_string()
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

fn manifest(label: &str) -> Value {
    json!({
        "kind": "sprite-motion",
        "character_id": "ruby",
        "rig_hash": RIG_SHA,
        "art_hashes": [ABC_SHA],
        "frozen_clip_hashes": [RIG_SHA],
        "content_label": label,
        "provenance": "freeze chain: candidate run clip; quantum 1/1024; spec hash fixture",
    })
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

fn lock_call(source: &std::path::Path) -> String {
    let p = source.display().to_string();
    let sourced = |description: &str| {
        json!({"description": description, "source_artifact": p,
               "source_sha256": ABC_SHA})
    };
    let lock = json!({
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
            "evidence": "sprite fixture", "source_artifact": p,
            "source_sha256": ABC_SHA
        },
        "ruling": "sprite registration test lock"
    });
    call(
        1,
        "meister_cast_lock",
        json!({"envelope": envelope("rec-sprite-lock"),
               "project_id": "sprite-game", "character_id": "ruby",
               "lock": lock}),
    )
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

fn sprite_path(store: &std::path::Path) -> PathBuf {
    store.join("sprite-game/sprites/ruby.json")
}

// ---------- validation ----------

#[test]
fn register_then_get_round_trips_the_manifest() {
    let store = seeded_store("roundtrip");
    let want = manifest("sfw");
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-1", &want)],
    );
    assert!(!is_error(&resps[1]), "register: {}", resps[1]);
    let body = result_json(&resps[1]);
    assert_eq!(body["character_id"], "ruby");
    assert_eq!(body["status"], "candidate");
    assert!(sprite_path(&store).is_file(), "record file must exist");

    let resps = rpc(&store, &[&discover(), &get_call()]);
    assert!(!is_error(&resps[1]), "get: {}", resps[1]);
    let got = result_json(&resps[1]);
    assert_eq!(got["manifest"], want, "manifest must round-trip exactly");
    assert_eq!(got["status"], "candidate");
}

#[test]
fn registration_moves_state_hash_and_census_stays_clean() {
    let store = seeded_store("census");
    // The census requires the character identity-locked before
    // detail work (D-1410); lock first so the baseline is clean.
    let source = fixture_file("census");
    let resps = rpc(&store, &[&discover(), &lock_call(&source)]);
    assert!(!is_error(&resps[1]), "cast_lock: {}", resps[1]);
    let census = |store: &std::path::Path| {
        let c = call(
            1,
            "meister_canon_check",
            json!({"project_id": "sprite-game"}),
        );
        let resps = rpc(store, &[&discover(), &c]);
        assert!(!is_error(&resps[1]), "census: {}", resps[1]);
        result_json(&resps[1])
    };
    let before = census(&store);
    let resps = rpc(
        &store,
        &[
            &discover(),
            &register_call("rec-sprite-reg-2", &manifest("sfw")),
        ],
    );
    assert!(!is_error(&resps[1]), "register: {}", resps[1]);
    let after = census(&store);
    assert_ne!(
        before["state_hash"], after["state_hash"],
        "the sprite record must be covered by the project state hash"
    );
    assert_eq!(after["unverified"], 0, "census stays clean: {after}");
    assert_eq!(after["verdict"], "pass");
}

#[test]
fn identical_reregister_is_idempotent() {
    let store = seeded_store("idem");
    let want = manifest("sfw");
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-3a", &want)],
    );
    assert!(!is_error(&resps[1]), "first register: {}", resps[1]);
    let bytes_before = std::fs::read(sprite_path(&store)).unwrap();
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-3b", &want)],
    );
    assert!(!is_error(&resps[1]), "second register: {}", resps[1]);
    let bytes_after = std::fs::read(sprite_path(&store)).unwrap();
    assert_eq!(bytes_before, bytes_after, "record must not be rewritten");
}

#[test]
fn sprite_tools_are_group_not_loaded_in_core_profile() {
    let store = seeded_store("profile");
    let resps = rpc_profile(Some("core"), &store, &[&discover(), &get_call()]);
    assert!(is_error(&resps[1]), "get in core profile: {}", resps[1]);
    assert_eq!(error_code(&resps[1]), "group_not_loaded");
}

// ---------- adversarial ----------

#[test]
fn nsfw_manifest_is_refused_and_writes_nothing() {
    let store = seeded_store("nsfw");
    let resps = rpc(
        &store,
        &[
            &discover(),
            &register_call("rec-sprite-reg-4", &manifest("nsfw")),
        ],
    );
    assert!(is_error(&resps[1]), "register nsfw: {}", resps[1]);
    assert_eq!(error_code(&resps[1]), "lane_mismatch");
    assert!(
        !sprite_path(&store).exists(),
        "a refused call writes nothing"
    );
}

#[test]
fn unknown_character_is_refused() {
    let store = seeded_store("unknown");
    let mut m = manifest("sfw");
    m["character_id"] = json!("ghost");
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-5", &m)],
    );
    assert!(is_error(&resps[1]), "register ghost: {}", resps[1]);
    assert_eq!(error_code(&resps[1]), "character_unknown");
    assert!(
        !store.join("sprite-game/sprites").exists(),
        "a refused call writes nothing"
    );
}

#[test]
fn malformed_manifests_are_refused() {
    let store = seeded_store("malformed");
    // Wrong kind.
    let mut m = manifest("sfw");
    m["kind"] = json!("asset");
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-6a", &m)],
    );
    assert!(is_error(&resps[1]), "wrong kind: {}", resps[1]);
    // Uppercase (non-canonical) hash.
    let mut m = manifest("sfw");
    m["rig_hash"] = json!(RIG_SHA.to_uppercase());
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-6b", &m)],
    );
    assert!(is_error(&resps[1]), "uppercase hash: {}", resps[1]);
    // Entry registering nothing.
    let mut m = manifest("sfw");
    m["art_hashes"] = json!([]);
    m["frozen_clip_hashes"] = json!([]);
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-6c", &m)],
    );
    assert!(is_error(&resps[1]), "empty entry: {}", resps[1]);
    assert!(!sprite_path(&store).exists(), "refusals write nothing");
}

#[test]
fn changed_reregister_is_a_conflict_and_the_entry_survives() {
    let store = seeded_store("conflict");
    let want = manifest("sfw");
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-7a", &want)],
    );
    assert!(!is_error(&resps[1]), "register: {}", resps[1]);
    let mut changed = manifest("sfw");
    changed["frozen_clip_hashes"] = json!([ABC_SHA]);
    let resps = rpc(
        &store,
        &[&discover(), &register_call("rec-sprite-reg-7b", &changed)],
    );
    assert!(is_error(&resps[1]), "changed register: {}", resps[1]);
    assert_eq!(error_code(&resps[1]), "conflict");
    let resps = rpc(&store, &[&discover(), &get_call()]);
    assert!(!is_error(&resps[1]), "get: {}", resps[1]);
    assert_eq!(
        result_json(&resps[1])["manifest"],
        want,
        "the original entry survives the refused overwrite"
    );
}
