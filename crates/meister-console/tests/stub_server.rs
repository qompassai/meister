//! Client framing tests against a stub server: a tiny shell
//! script that speaks just enough modern-era JSON-RPC to prove
//! the client spawns, discovers, frames, matches ids, surfaces
//! tool bodies, and relays tool errors — without meister
//! itself. The live end-to-end proof against the real server
//! is the hand-drive control in the rewrite record.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

#[path = "../src/client.rs"]
mod client;

use client::{ConsoleError, ServerLaunch, StdioClient};
use serde_json::json;

const STUB: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id": *\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *server/discover*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"_meta":{"io.modelcontextprotocol/serverInfo":{"name":"stub-server","version":"9.9"}}}}\n' "$id"
      ;;
    *fail_tool*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"code\\":\\"lane_refused\\",\\"message\\":\\"stub refusal\\"}"}],"isError":true}}\n' "$id"
      ;;
    *tools/call*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"echo\\":true}"}],"isError":false}}\n' "$id"
      ;;
    *tools/list*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo_tool"}]}}\n' "$id"
      ;;
  esac
done
"#;

fn stub_client() -> (StdioClient, PathBuf) {
    let dir = std::env::temp_dir().join(format!("meister-console-stub-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("stub-server.sh");
    let mut file = std::fs::File::create(&script).unwrap();
    file.write_all(STUB.as_bytes()).unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    (
        StdioClient::new(ServerLaunch {
            binary: script,
            env: vec![],
        }),
        dir,
    )
}

#[test]
fn discover_call_and_error_relay_against_the_stub() {
    let (mut client, dir) = stub_client();
    client.ensure_started().unwrap();
    assert_eq!(
        client.server_info.as_ref().unwrap(),
        &("stub-server".to_string(), "9.9".to_string())
    );
    let tools = client.list_tools().unwrap();
    assert_eq!(tools[0]["name"], json!("echo_tool"));
    let body = client.call_tool("echo_tool", json!({"x": 1})).unwrap();
    assert_eq!(body, json!({"echo": true}));
    match client.call_tool("fail_tool", json!({})) {
        Err(ConsoleError::Tool(body)) => {
            assert_eq!(body["code"], json!("lane_refused"));
        }
        other => panic!("expected a relayed tool error, got {other:?}"),
    }
    drop(client);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_server_binary_is_a_spawn_error() {
    let mut client = StdioClient::new(ServerLaunch {
        binary: PathBuf::from("/nonexistent/meister-server"),
        env: vec![],
    });
    match client.ensure_started() {
        Err(ConsoleError::Spawn(_)) => {}
        other => panic!("expected a spawn error, got {other:?}"),
    }
}
