//! The MCP Apps protocol proof (SEP-1865) for the project +
//! canon census board.
//!
//! A scripted client drives the real binary over stdio through
//! two sessions against a fixture store holding one project:
//! - Session A declares `io.modelcontextprotocol/ui`: discover
//!   must advertise the extension back, the board must be listable
//!   and readable as a `ui://` resource with the Apps MIME type,
//!   and `meister_project_inspect`'s definition must carry the
//!   `_meta.ui.resourceUri` link.
//! - Session B withholds the extension: `meister_project_list`
//!   must return byte-identical text — the App is an enhancement,
//!   never the only path.
//!
//! Plus adversarial reads: an unknown `ui://` URI is a typed
//! refusal, a URI-less read is refused at the guard, and the
//! fixture project's markup-carrying name cannot break out of
//! the board's embedded JSON block.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static STORE_SEQ: AtomicU64 = AtomicU64::new(0);

const BOARD_URI: &str = "ui://meister/project-canon-board";
const HOSTILE_NAME: &str = "Alpha </script><script>alert(1)</script>";

fn fresh_store() -> PathBuf {
    let seq = STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("meister-apps-store-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn meta(client_capabilities: Value) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "meister-apps-test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": client_capabilities,
    })
}

fn apps_caps() -> Value {
    json!({"extensions": {"io.modelcontextprotocol/ui": {"mimeTypes": ["text/html;profile=mcp-app"]}}})
}

fn frame(id: i64, method: &str, params: Value, caps: &Value) -> String {
    let mut params = params;
    params["_meta"] = meta(caps.clone());
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

/// One batch session under profile `full` against `store`: all
/// requests are written, stdin closes, responses correlate by id.
fn session(store: &std::path::Path, requests: &[String]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_meister"))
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

fn envelope() -> Value {
    json!({"record_id": "rec-apps-1", "origin_lane": "qompass",
           "content_label": "sfw", "evidence": "apps protocol proof"})
}

/// Build the fixture: one project whose name carries markup.
fn build_fixture(store: &std::path::Path) {
    let caps = json!({});
    let create = frame(
        1,
        "tools/call",
        json!({"name": "meister_project_create", "arguments": {
            "envelope": envelope(), "project_id": "alpha", "name": HOSTILE_NAME,
            "engine": "bevy", "genre_pack": "puzzle"}}),
        &caps,
    );
    let discover = frame(0, "server/discover", json!({}), &caps);
    let resps = session(store, &[discover, create]);
    let text = resps[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(
        text.contains("\"project_id\":\"alpha\""),
        "fixture create failed: {text}"
    );
}

fn call_list(id: i64, caps: &Value) -> String {
    frame(
        id,
        "tools/call",
        json!({"name": "meister_project_list", "arguments": {"limit": 100}}),
        caps,
    )
}

#[test]
fn apps_session_negotiates_fetches_and_falls_back() {
    let store = fresh_store();
    build_fixture(&store);
    let caps_a = apps_caps();
    let caps_b = json!({});

    // Session A — negotiated.
    let resps_a = session(
        &store,
        &[
            frame(0, "server/discover", json!({}), &caps_a),
            frame(1, "tools/list", json!({}), &caps_a),
            frame(2, "resources/list", json!({}), &caps_a),
            frame(3, "resources/read", json!({"uri": BOARD_URI}), &caps_a),
            call_list(4, &caps_a),
        ],
    );
    // Discover advertises the extension back.
    let discover = serde_json::to_string(&resps_a[0]).unwrap();
    assert!(
        discover.contains("io.modelcontextprotocol/ui"),
        "discover lacks the ui extension: {discover}"
    );
    assert!(
        discover.contains("text/html;profile=mcp-app"),
        "discover lacks the apps mime type: {discover}"
    );
    assert!(
        discover.contains("\"resources\""),
        "discover lacks resources capability: {discover}"
    );
    // The backing tool's definition carries the link.
    let tools = resps_a[1]["result"]["tools"].as_array().unwrap();
    let inspect = tools
        .iter()
        .find(|t| t["name"] == "meister_project_inspect")
        .expect("inspect tool listed");
    assert_eq!(inspect["_meta"]["ui"]["resourceUri"], BOARD_URI);
    // Exactly one resource, with the Apps shape.
    let resources = resps_a[2]["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 1, "resources: {resources:?}");
    assert_eq!(resources[0]["uri"], BOARD_URI);
    assert_eq!(resources[0]["mimeType"], "text/html;profile=mcp-app");
    let csp = &resources[0]["_meta"]["ui"]["csp"];
    for key in [
        "connectDomains",
        "resourceDomains",
        "frameDomains",
        "baseUriDomains",
    ] {
        assert_eq!(csp[key], json!([]), "{key}");
    }
    assert_eq!(resources[0]["_meta"]["ui"]["permissions"], json!({}));
    // The read renders the fixture project, markup escaped.
    let contents = resps_a[3]["result"]["contents"].as_array().unwrap();
    assert_eq!(contents.len(), 1);
    assert_eq!(contents[0]["uri"], BOARD_URI);
    assert_eq!(contents[0]["mimeType"], "text/html;profile=mcp-app");
    let html = contents[0]["text"].as_str().unwrap();
    assert!(html.contains("id=\"board-data\""), "payload block missing");
    assert!(html.contains("alpha"), "fixture project missing: {html}");
    assert_eq!(
        html.matches("</script>").count(),
        2,
        "markup payload closed the embedded block"
    );
    assert!(html.contains("\\u003c/script>"), "payload `<` not escaped");

    // Session B — unnegotiated: byte-identical text result.
    let resps_b = session(
        &store,
        &[
            frame(0, "server/discover", json!({}), &caps_b),
            call_list(4, &caps_b),
        ],
    );
    let text_a = &resps_a[4]["result"]["content"][0]["text"];
    let text_b = &resps_b[1]["result"]["content"][0]["text"];
    assert_eq!(text_a, text_b, "text result differs across negotiation");
    let parsed: Value = serde_json::from_str(text_a.as_str().unwrap()).unwrap();
    assert_eq!(parsed["count"], 1);
    assert_eq!(parsed["projects"][0]["project_id"], "alpha");
}

#[test]
fn unknown_resource_read_is_a_typed_refusal() {
    let store = fresh_store();
    let caps = apps_caps();
    let resps = session(
        &store,
        &[
            frame(0, "server/discover", json!({}), &caps),
            frame(
                1,
                "resources/read",
                json!({"uri": "ui://meister/nope"}),
                &caps,
            ),
        ],
    );
    assert_eq!(resps[1]["error"]["code"], -32602, "resp: {}", resps[1]);
    assert!(
        resps[1]["error"]["message"]
            .as_str()
            .unwrap_or("")
            .contains("ui://meister/nope"),
        "refusal must name the URI: {}",
        resps[1]
    );
}

#[test]
fn read_without_uri_is_refused_at_the_guard() {
    let store = fresh_store();
    let caps = apps_caps();
    let resps = session(
        &store,
        &[
            frame(0, "server/discover", json!({}), &caps),
            frame(1, "resources/read", json!({}), &caps),
        ],
    );
    assert_eq!(resps[1]["error"]["code"], -32602, "resp: {}", resps[1]);
    assert_eq!(
        resps[1]["error"]["message"], "resources/read requires a uri",
        "resp: {}",
        resps[1]
    );
}
