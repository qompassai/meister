//! Sprite-forge Qompass adaptation gates for meister:
//! M20 sprite-set manifests and M23–M27 map bundles.
//!
//! Happy path: a sprite-set registers with per-action status
//! and reads back exactly; a valid map bundle registers, reads
//! back, exports, and passes its validators as tools.
//! Adversarial: a changed set entry or bundle is a conflict,
//! never an overwrite; an unreachable portal refuses map
//! registration with the point named; a bad action status and
//! an nsfw set are refused; the stored records survive every
//! refused call untouched.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const RIG_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

fn fresh_store() -> PathBuf {
    let seq = STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("meister-map-store-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn fixture_file(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("meister-map-fixture-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("source.txt");
    std::fs::write(&file, b"abc").unwrap();
    file
}

fn rpc(store: &std::path::Path, requests: &[&str]) -> Vec<Value> {
    let bin = env!("CARGO_BIN_EXE_meister");
    let mut child = Command::new(bin)
        .current_dir(std::env::temp_dir())
        .env("MEISTER_PROJECTS_ROOT", store)
        .env("MEISTER_PROFILE", "full")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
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
           "content_label": "sfw", "evidence": "map/set registration test"})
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

fn seeded_store(tag: &str) -> PathBuf {
    let store = fresh_store();
    let source = fixture_file(tag);
    let create = call(
        1,
        "meister_project_create",
        json!({"envelope": envelope("rec-create"),
               "project_id": "sprite-game", "name": "Sprite Game",
               "engine": "bevy", "genre_pack": "platformer"}),
    );
    let resps = rpc(&store, &[&discover(), &create]);
    assert!(!is_error(&resps[1]), "create: {}", resps[1]);
    let add = call(
        1,
        "meister_cast_add",
        json!({"envelope": envelope("rec-cast"),
               "project_id": "sprite-game", "character_id": "ruby",
               "identity": identity(&source)}),
    );
    let resps = rpc(&store, &[&discover(), &add]);
    assert!(!is_error(&resps[1]), "cast_add: {}", resps[1]);
    store
}

fn set_manifest(status: &str, label: &str) -> Value {
    json!({
        "kind": "sprite-set",
        "character_id": "ruby",
        "content_label": label,
        "provenance": "set-level freeze chain fixture",
        "actions": [
            {"action_id": "idle", "status": status,
             "rig_hash": RIG_SHA, "art_hashes": [ABC_SHA],
             "frozen_clip_hashes": [RIG_SHA], "provenance": "idle freeze fixture"},
            {"action_id": "walk", "status": "candidate",
             "rig_hash": RIG_SHA, "art_hashes": [ABC_SHA],
             "frozen_clip_hashes": [], "provenance": "walk freeze fixture"}
        ]
    })
}

#[test]
fn sprite_set_registers_round_trips_and_conflicts_on_change() {
    let store = seeded_store("set");
    let reg = call(
        1,
        "meister_sprite_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-set-1"),
               "manifest": set_manifest("accepted", "sfw")}),
    );
    let resps = rpc(&store, &[&discover(), &reg]);
    assert!(!is_error(&resps[1]), "set register: {}", resps[1]);

    let get = call(
        1,
        "meister_sprite_get",
        json!({"project_id": "sprite-game", "character_id": "ruby"}),
    );
    let resps = rpc(&store, &[&discover(), &get]);
    let body = result_json(&resps[1]);
    assert_eq!(body["manifest"]["kind"], "sprite-set");
    assert_eq!(body["manifest"]["actions"][0]["status"], "accepted");
    assert_eq!(body["manifest"]["actions"][1]["action_id"], "walk");

    // Idempotent re-register.
    let resps = rpc(&store, &[&discover(), &reg]);
    assert!(!is_error(&resps[1]), "idempotent: {}", resps[1]);

    // A changed entry is a conflict, and the original survives.
    let changed = call(
        1,
        "meister_sprite_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-set-2"),
               "manifest": set_manifest("retake", "sfw")}),
    );
    let resps = rpc(&store, &[&discover(), &changed]);
    assert!(
        is_error(&resps[1]),
        "changed set must conflict: {}",
        resps[1]
    );
    let resps = rpc(&store, &[&discover(), &get]);
    assert_eq!(
        result_json(&resps[1])["manifest"]["actions"][0]["status"],
        "accepted"
    );
}

#[test]
fn sprite_set_refuses_bad_status_and_nsfw() {
    let store = seeded_store("set-bad");
    let bad = call(
        1,
        "meister_sprite_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-set-bad"),
               "manifest": set_manifest("shipped", "sfw")}),
    );
    let resps = rpc(&store, &[&discover(), &bad]);
    assert!(is_error(&resps[1]), "bad status must refuse: {}", resps[1]);

    let nsfw = call(
        1,
        "meister_sprite_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-set-nsfw"),
               "manifest": set_manifest("accepted", "nsfw")}),
    );
    let resps = rpc(&store, &[&discover(), &nsfw]);
    assert!(is_error(&resps[1]), "nsfw set must refuse: {}", resps[1]);
    assert!(
        result_json(&resps[1])["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("nsfw"),
        "refusal names nsfw: {}",
        resps[1]
    );
}

fn bundle(exit_x: u32) -> Value {
    let mut data = vec![2u32; 24];
    for x in 0..6 {
        data[x] = 1;
        data[18 + x] = 1;
    }
    for y in 0..4 {
        data[y * 6] = 1;
        data[y * 6 + 5] = 1;
    }
    json!({
        "kind": "meister-map-bundle/1",
        "id": "test-room",
        "tile_width": 16, "tile_height": 16,
        "width": 6, "height": 4,
        "tilesets": [{"name": "base", "first_gid": 1, "tile_count": 4,
                      "tile_width": 16, "tile_height": 16}],
        "layers": [{"name": "ground", "kind": "tile", "data": data}],
        "props": [],
        "portals": [{"id": "exit", "x": exit_x, "y": 2, "target": "next"}],
        "spawns": [{"id": "start", "x": 1, "y": 1}],
        "blocking_gids": [1],
        "chunks": []
    })
}

#[test]
fn map_bundle_registers_round_trips_and_conflicts_on_change() {
    let store = seeded_store("map");
    let reg = call(
        1,
        "meister_map_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-map-1"),
               "bundle": bundle(4)}),
    );
    let resps = rpc(&store, &[&discover(), &reg]);
    assert!(!is_error(&resps[1]), "map register: {}", resps[1]);
    assert_eq!(result_json(&resps[1])["map_id"], "test-room");

    let get = call(
        1,
        "meister_map_get",
        json!({"project_id": "sprite-game", "map_id": "test-room"}),
    );
    let resps = rpc(&store, &[&discover(), &get]);
    assert_eq!(result_json(&resps[1])["bundle"]["portals"][0]["x"], 4);

    let resps = rpc(&store, &[&discover(), &reg]);
    assert!(!is_error(&resps[1]), "idempotent: {}", resps[1]);

    let changed = call(
        1,
        "meister_map_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-map-2"),
               "bundle": bundle(3)}),
    );
    let resps = rpc(&store, &[&discover(), &changed]);
    assert!(
        is_error(&resps[1]),
        "changed bundle must conflict: {}",
        resps[1]
    );
    let resps = rpc(&store, &[&discover(), &get]);
    assert_eq!(result_json(&resps[1])["bundle"]["portals"][0]["x"], 4);
}

#[test]
fn map_registration_refuses_an_unreachable_portal() {
    let store = seeded_store("map-bad");
    // Portal on a wall cell (0,0 is a border wall) — blocked point.
    let reg = call(
        1,
        "meister_map_register",
        json!({"project_id": "sprite-game",
               "envelope": envelope("rec-map-bad"),
               "bundle": bundle(0)}),
    );
    let resps = rpc(&store, &[&discover(), &reg]);
    assert!(
        is_error(&resps[1]),
        "blocked portal must refuse: {}",
        resps[1]
    );

    // And the check tool names the problem without registering.
    let check = call(1, "meister_map_check", json!({"bundle": bundle(0)}));
    let resps = rpc(&store, &[&discover(), &check]);
    assert!(!is_error(&resps[1]), "check: {}", resps[1]);
    let body = result_json(&resps[1]);
    assert_eq!(body["nav"]["blocked_points"][0], "exit");
}

#[test]
fn map_tools_export_autotile_and_extract() {
    let store = seeded_store("map-tools");
    let exp = call(
        1,
        "meister_map_export",
        json!({"bundle": bundle(4), "format": "godot"}),
    );
    let resps = rpc(&store, &[&discover(), &exp]);
    assert!(!is_error(&resps[1]), "export: {}", resps[1]);
    let body = result_json(&resps[1]);
    assert!(
        body["content"]
            .as_str()
            .unwrap_or("")
            .contains("map_width = 6")
    );
    assert!(
        body["unexported_classes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "nav grid"),
        "export names unexported classes: {body}"
    );

    let auto = call(
        1,
        "meister_map_autotile",
        json!({"kind": "blob47", "first_gid": 100}),
    );
    let resps = rpc(&store, &[&discover(), &auto]);
    let body = result_json(&resps[1]);
    assert_eq!(body["entries"].as_array().unwrap().len(), 47);
    assert_eq!(body["seam_proof"]["seam_failures"], 0);

    // 4x2 painting of 2x2 cells: one red cell, rest empty.
    let mut rgba = [0u8; 8 * 4 * 4];
    for y in 0..2 {
        for x in 0..2 {
            let i = ((y * 8 + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    let hex: String = rgba.iter().map(|b| format!("{b:02x}")).collect();
    let ext = call(
        1,
        "meister_map_extract",
        json!({"width": 8, "height": 4, "rgba_hex": hex, "cell": 2, "mode": "tiles"}),
    );
    let resps = rpc(&store, &[&discover(), &ext]);
    assert!(!is_error(&resps[1]), "extract: {}", resps[1]);
    assert_eq!(result_json(&resps[1])["tiles"].as_array().unwrap().len(), 2);
}
