//! The avatar-transfer adapter, exercised through the real meister
//! binary over stdio. The fixture (`tests/fixtures/avatar_pair.json`)
//! and every expectation below are the shared conformance set: the
//! same fixture bytes and the same assertions run against ardor's
//! in-tree copy of the core, proving the two makers carry the same
//! capability. Expectations are hand-derived from the core's
//! SPEC.md (see crates/avatar-transfer-core/tests/document.rs for
//! the derivation).

use std::io::Write;
use std::process::{Command, Stdio};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

fn rpc_profile(profile: &str, requests: &[&str]) -> Vec<serde_json::Value> {
    let bin = env!("CARGO_BIN_EXE_meister");
    let mut child = Command::new(bin)
        .env("MEISTER_PROFILE", profile)
        .env(
            "MEISTER_PROJECTS_ROOT",
            std::env::temp_dir().join("meister-avatar-test"),
        )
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
    let mut resps: Vec<serde_json::Value> = String::from_utf8(out.stdout)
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

fn call(id: i64, tool: &str, args: serde_json::Value) -> String {
    let params = serde_json::json!({
        "name": tool,
        "arguments": args,
        "_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": {"name": "meister-test", "version": "0"},
            "io.modelcontextprotocol/clientCapabilities": {}
        }
    });
    serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params})
        .to_string()
}

fn result_json(resp: &serde_json::Value) -> serde_json::Value {
    let text = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    serde_json::from_str(text).unwrap()
}

fn fixture() -> serde_json::Value {
    serde_json::from_str(include_str!("fixtures/avatar_pair.json"))
        .expect("the conformance fixture parses")
}

/// The shared conformance assertions, identical in ardor's suite.
fn assert_shared_conformance(body: &serde_json::Value) {
    let report = &body["report"];
    assert_eq!(report["transforms_copied"], serde_json::json!(6));
    assert_eq!(report["components_copied"], serde_json::json!(3));
    assert_eq!(report["components_removed"], serde_json::json!(0));
    assert_eq!(report["renderers_updated"], serde_json::json!(2));
    assert_eq!(report["blendshape_weights_copied"], serde_json::json!(2));
    assert_eq!(report["missing_removed"], serde_json::json!(0));
    assert_eq!(report["missing_counted"], serde_json::json!(0));
    assert_eq!(
        report["created_nodes"],
        serde_json::json!(["Anim", "Armature", "Cap"])
    );
    assert_eq!(report["deleted_nodes"], serde_json::json!(["Junk"]));
    assert_eq!(
        report["produced_assets"],
        serde_json::json!([
            "Assets/AvatarDataTransfer/TgtAvatar/wave_ADT.anim",
            "Assets/AvatarDataTransfer/TgtAvatar/FX_ADT.controller"
        ])
    );
    assert_eq!(
        report["scale_diagnosis"],
        serde_json::json!({ "source_scale_x": 1.0, "target_scale_x": 100.0, "ratio": 100.0 })
    );
    let target = &body["target"];
    assert_eq!(target["nodes"][4], serde_json::Value::Null);
    let body_node = target["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == serde_json::json!("Body"))
        .expect("Body present");
    assert_eq!(
        body_node["components"][0]["blend_weights"],
        serde_json::json!([20.0, 80.0])
    );
    assert_eq!(
        body_node["components"][0]["materials"],
        serde_json::json!([7])
    );
}

#[test]
fn avatar_transfer_served_in_assets_and_full_profiles() {
    for profile in ["assets", "full"] {
        let call = call(1, "meister_avatar_transfer", fixture());
        let resps = rpc_profile(profile, &[&discover(), &call]);
        let resp = &resps[1];
        assert_eq!(
            resp["result"]["isError"],
            serde_json::json!(false),
            "{profile} call failed: {resp}"
        );
        assert_shared_conformance(&result_json(resp));
    }
}

#[test]
fn avatar_transfer_is_not_loaded_in_the_core_profile() {
    let call = call(1, "meister_avatar_transfer", fixture());
    let resps = rpc_profile("core", &[&discover(), &call]);
    let body = result_json(&resps[1]);
    assert_eq!(body["error"]["code"], serde_json::json!("group_not_loaded"));
}

#[test]
fn malformed_document_is_a_typed_error_not_a_panic() {
    let mut doc = fixture();
    doc["source"]["nodes"][0]["bogus"] = serde_json::json!(1);
    let call = call(1, "meister_avatar_transfer", doc);
    let resps = rpc_profile("full", &[&discover(), &call]);
    let resp = &resps[1];
    assert_eq!(resp["result"]["isError"], serde_json::json!(true));
    let body = result_json(resp);
    assert_eq!(body["error"]["code"], serde_json::json!("document_invalid"));
}
