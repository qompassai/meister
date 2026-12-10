//! The MCP Apps surface (SEP-1865, `io.modelcontextprotocol/ui`).
//!
//! One read-only App: the project + canon census board. The server
//! advertises the Apps extension in its capabilities, declares the
//! board as an ordinary `ui://` resource carrying the Apps MIME
//! type, and links it from `meister_project_inspect` via the tool
//! definition's `_meta.ui.resourceUri`. The HTML is a single
//! self-contained file (no external origins — the resource's
//! `_meta.ui.csp` allows none) rendered at read time from the live
//! store: `meister_project_list` for the project roll, and per
//! project the same bodies `meister_project_inspect`,
//! `meister_canon_check`, and — only where the live profile serves
//! it — `meister_content_summary` compute, plus defect and verdict
//! tallies read from the store. The board renders whatever profile
//! is live: a section whose backing tool is not served by the
//! launched profile is named as not served, never fabricated.
//!
//! Graceful degradation is structural, not a fallback path: the
//! backing tools keep returning their complete answers as ordinary
//! text whether or not the client declared the extension. The App
//! is an enhancement for hosts that render it, never the only path
//! to the data. Bound on a resource read: it reads the on-disk
//! store only — it spawns no sessions and runs no tools with side
//! effects (the canon census is a pure recomputation).

use rmcp::model::{MetaObject, Resource};
use serde_json::{Map, Value, json};

use crate::catalog::{self, Profile};
use crate::store::Store;

/// The Apps extension identifier (SEP-1865).
pub const UI_EXTENSION_ID: &str = "io.modelcontextprotocol/ui";

/// The one Apps resource this server serves.
pub const BOARD_URI: &str = "ui://meister/project-canon-board";

/// The Apps profile MIME type the board is served as.
pub const APP_MIME_TYPE: &str = "text/html;profile=mcp-app";

/// The primary backing tool: its definition carries the link.
pub const BACKING_TOOL: &str = "meister_project_inspect";

/// The settings object advertised for the extension: the MIME
/// types this server can serve as Apps.
pub fn extension_settings() -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert(
        "mimeTypes".to_string(),
        json!(["text/html;profile=mcp-app"]),
    );
    settings
}

/// The resource-level `_meta` for the board: the Apps `ui` object.
/// The page is fully self-contained, so the CSP allows no external
/// origins of any kind and no host permissions are requested.
pub fn resource_ui_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert(
        "ui".to_string(),
        json!({
            "csp": {
                "connectDomains": [],
                "resourceDomains": [],
                "frameDomains": [],
                "baseUriDomains": [],
            },
            "permissions": {},
        }),
    );
    meta
}

/// The tool-level `_meta` linking a tool to its App resource.
pub fn tool_ui_meta() -> MetaObject {
    let mut meta = MetaObject::new();
    meta.insert("ui".to_string(), json!({"resourceUri": BOARD_URI}));
    meta
}

/// The board as a listable resource.
pub fn board_resource() -> Resource {
    let mut resource = Resource::new(BOARD_URI, "project-canon-board");
    resource.title = Some("Project + canon census board".to_string());
    resource.description = Some(
        "Meister's projects rendered as an MCP App: each project with its \
         canon-check status, cast and scene counts, and defect and verdict \
         tallies, computed at read time. The same data is available as \
         ordinary text from meister_project_list, meister_project_inspect, \
         meister_canon_check, and meister_content_summary."
            .to_string(),
    );
    resource.mime_type = Some(APP_MIME_TYPE.to_string());
    resource.meta = Some(resource_ui_meta());
    resource
}

/// True when the live profile serves the named catalog tool.
fn serves(profile: &Profile, tool: &str) -> bool {
    catalog::spec_named(tool).is_some_and(|spec| profile.serves(&spec))
}

/// One project's board entry, from the live store reads. A read
/// that fails is rendered as its typed error, never suppressed:
/// disagreements are the board's content.
fn project_entry(store: &Store, profile: &Profile, project_id: &str) -> Value {
    let mut entry = json!({"project_id": project_id});
    match store.inspect_project(&json!({"project_id": project_id})) {
        Ok(body) => entry["inspect"] = body,
        Err(e) => entry["inspect_error"] = json!({"code": e.code, "message": e.message}),
    }
    if serves(profile, "meister_canon_check") {
        entry["canon_check"] = match store.canon_census(&json!({"project_id": project_id})) {
            Ok(body) => json!({"status": "verified", "census": body}),
            Err(e) => json!({
                "status": e.code,
                "message": e.message,
                "census": e.census,
            }),
        };
    } else {
        entry["canon_check"] = json!({"status": "not_served_by_profile"});
    }
    if serves(profile, "meister_content_summary") {
        entry["content_summary"] = match store.content_summary(&json!({"project_id": project_id})) {
            Ok(body) => body,
            Err(e) => json!({"error": {"code": e.code, "message": e.message}}),
        };
    } else {
        entry["content_summary"] = json!({"status": "not_served_by_profile"});
    }
    match store.board_tallies(project_id) {
        Ok(tallies) => entry["tallies"] = tallies,
        Err(e) => entry["tallies_error"] = json!({"code": e.code, "message": e.message}),
    }
    entry
}

/// The board payload: a fresh snapshot of the store under the live
/// profile, taken at read time.
pub fn board_payload(profile: &Profile) -> Result<Value, String> {
    let store = Store::from_env();
    let list = store
        .list_projects(&json!({"limit": 100}))
        .map_err(|e| format!("{}: {}", e.code, e.message))?;
    let mut projects = Vec::new();
    if let Some(items) = list["projects"].as_array() {
        for item in items {
            if let Some(id) = item["project_id"].as_str() {
                projects.push(project_entry(&store, profile, id));
            }
        }
    }
    Ok(json!({
        "profile": profile.name,
        "project_count": projects.len(),
        "projects": projects,
        "generated_by": "meister project-canon-board (MCP Apps)",
    }))
}

/// Render the board HTML from a live snapshot.
pub fn render_board(profile: &Profile) -> Result<String, String> {
    let payload = board_payload(profile)?;
    Ok(embed_payload(&payload))
}

/// Embed a JSON payload in the page. The payload rides in a
/// `application/json` script block; `<` is escaped so a project
/// name or reason string can never close the block early.
fn embed_payload(payload: &Value) -> String {
    let raw = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
    let safe = raw.replace('<', "\\u003c");
    PAGE.replace("__BOARD_PAYLOAD__", &safe)
}

const PAGE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Meister — project + canon board</title>
<style>
  body { font-family: system-ui, sans-serif; margin: 1rem; color: #1a1a1a; }
  h1 { font-size: 1.15rem; margin: 0 0 .25rem; }
  .sub { color: #555; font-size: .85rem; margin-bottom: .75rem; }
  table { border-collapse: collapse; width: 100%; font-size: .85rem; }
  th, td { border-bottom: 1px solid #ddd; text-align: left; padding: .3rem .45rem; vertical-align: top; }
  .ok { color: #146c2e; }
  .bad { color: #b3261e; }
  .muted { color: #666; font-size: .8rem; }
</style>
</head>
<body>
<h1>Project + canon board</h1>
<div class="sub" id="sub">Loading board…</div>
<table>
  <thead><tr><th>Project</th><th>Status</th><th>Canon</th><th>Cast</th><th>Scenes</th><th>Defects</th><th>Verdicts</th></tr></thead>
  <tbody id="projects"></tbody>
</table>
<script type="application/json" id="board-data">__BOARD_PAYLOAD__</script>
<script>
"use strict";
function esc(s) {
  return String(s == null ? "" : s).replace(/[&<>"']/g, function (c) {
    return {"&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;"}[c];
  });
}
function render(payload) {
  document.getElementById("sub").textContent =
    payload.project_count + " project(s) · profile " + (payload.profile || "");
  var rows = "";
  (payload.projects || []).forEach(function (p) {
    var ins = p.inspect || {};
    var canon = p.canon_check || {};
    var tallies = p.tallies || {};
    var canonText = canon.status || "";
    var canonClass = canon.status === "verified" ? "ok" : (canon.status === "not_served_by_profile" ? "muted" : "bad");
    rows += "<tr><td>" + esc(ins.name || p.project_id) + "<div class=\"muted\">" + esc(p.project_id) + "</div></td>" +
      "<td>" + esc(ins.status || "") + "</td>" +
      "<td class=\"" + canonClass + "\">" + esc(canonText) + "</td>" +
      "<td>" + esc(ins.cast_count != null ? ins.cast_count : "") + "</td>" +
      "<td>" + esc(tallies.scene_count != null ? tallies.scene_count : "") + "</td>" +
      "<td>" + esc(tallies.defect_count != null ? tallies.defect_count : "") + "</td>" +
      "<td>" + esc(tallies.verdict_count != null ? tallies.verdict_count : "") + "</td></tr>";
  });
  document.getElementById("projects").innerHTML = rows;
}
var payload = JSON.parse(document.getElementById("board-data").textContent);
render(payload);
if (window.parent !== window) {
  var nextId = 1;
  var pending = {};
  window.addEventListener("message", function (event) {
    var msg = event.data;
    if (!msg || msg.jsonrpc !== "2.0") { return; }
    if (msg.id != null && pending[msg.id]) {
      var done = pending[msg.id];
      delete pending[msg.id];
      done(msg);
    }
  });
  function send(method, params) {
    return new Promise(function (resolve) {
      var id = nextId++;
      pending[id] = resolve;
      window.parent.postMessage({jsonrpc: "2.0", id: id, method: method, params: params}, "*");
    });
  }
  (async function () {
    try {
      await send("ui/initialize", {protocolVersion: "2026-01-26", appInfo: {name: "meister-project-canon-board", version: "1"}, appCapabilities: {}});
      window.parent.postMessage({jsonrpc: "2.0", method: "ui/notifications/initialized", params: {}}, "*");
      var result = await send("tools/call", {name: "meister_project_list", arguments: {limit: 100}});
      if (result && result.result) { /* embedded snapshot stands; refresh is host-shaped */ }
    } catch (e) { /* keep the embedded snapshot */ }
  })();
}
</script>
</body>
</html>
"##;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_settings_name_the_apps_mime_type() {
        assert_eq!(
            extension_settings()["mimeTypes"],
            json!(["text/html;profile=mcp-app"])
        );
    }

    #[test]
    fn board_resource_carries_the_apps_shape() {
        let resource = board_resource();
        assert_eq!(resource.uri, BOARD_URI);
        assert_eq!(resource.mime_type.as_deref(), Some(APP_MIME_TYPE));
        let meta = resource.meta.expect("resource meta");
        let csp = &meta["ui"]["csp"];
        for key in [
            "connectDomains",
            "resourceDomains",
            "frameDomains",
            "baseUriDomains",
        ] {
            assert_eq!(csp[key], json!([]), "{key}");
        }
        assert_eq!(meta["ui"]["permissions"], json!({}));
    }

    #[test]
    fn payload_cannot_close_the_script_block() {
        let payload = json!({"projects": [{"project_id": "x", "inspect": {"name": "</script><script>alert(1)</script>"}}]});
        let page = embed_payload(&payload);
        assert_eq!(page.matches("</script>").count(), 2);
        assert!(page.contains("\\u003c/script>"));
    }
}
