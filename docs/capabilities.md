# Capability doc — meister

- **Server:** meister 0.7.0 (`ai.qompass/meister`)
- **Implementation:** rmcp
- **Protocol era:** 2026-07-28
- **Transport:** stdio
- **Installed profile (the header fact this doc is organised around):**
  - The installed build serves **one profile per launch**, selected by the `MEISTER_PROFILE` environment variable (`src/catalog.rs`, `PROFILES`).
  - The bare invocation from `/opt/meister/specs/server.json` and the agent card — `/opt/meister/bin/meister`, no environment — launches the **core** profile: 4 read-only tools (`meister_lane_check`, `meister_project_list`, `meister_project_inspect`, `meister_canon_check`).
  - The card declares nine profiles: `core`, `canon`, `systems`, `narrative`, `assets`, `qa`, `release`, `niflheim-floor` (a bundle), and `full` ("Every tool. For conformance and audit only.").
  - §3 covers the **full live list**: the 35 tools served under `MEISTER_PROFILE=full`, probed live.
- **Surface of record:**
  - The installed server at `/opt/meister/bin/meister` (version 0.7.0, live probe 2026-12-11)
  - This repo's source — with one divergence, named in §6: the installed build is the MCP Apps lineage (`pax/meister-apps-20261209` @ `91a9680`); `main` @ `6e27ded` carries three additional `meister_tables_*` tools in a tenth, `tables`, profile that the installed build does not serve.
- **Evidence rule:** every claim below traces to a live probe of the installed server (2026-12-11) or to source in this tree — file named where it matters.
- **Scope:** this doc is descriptive and prescriptive only; it changes no code.

---

## Format spec — the fixed section set for every fleet capability doc

- Every fleet MCP server carries one capability doc in its repo's docs, following this exact section set, in this order:
  - **0. Header**
    - Server name, version, registry name, implementation, protocol era, transport
    - The surface of record (installed binary / card / specs) and the date of the probe the doc rests on
    - Example:
    ```markdown
    # Capability doc — meister

    - **Server:** meister 0.7.0 (`ai.qompass/meister`)
    - **Implementation:** rmcp
    - **Protocol era:** 2026-07-28
    - **Transport:** stdio
    - **Surface of record:** the installed server at `/opt/meister/bin/meister` (probe date 2026-12-11)
    ```
  - **1. Instructions**
    - The server's `instructions` string, drafted to the surveyed pattern (see the fleet instructions survey)
    - First line ≤ 250 chars carrying the key rule (some clients show only the first 250 chars of a deferred server's first line)
    - Call rules paired with skip rules
    - Failure behaviour stated
    - Total ≤ 2,048 chars (the known client truncation ceiling)
    - The doc prints the string verbatim and its two counts
    - Example (excerpt — the string as entered, first and last lines shown):
    ```json
    "instructions": "Use meister for SFW game project state — projects, cast and canon, scenes, dialogue, playtest, verdicts, release: lane-check first, author only through meister's tools, and never reconstruct project state from files alone.\n…\nProject and record ids are exact strings as meister_project_list and the authoring tools return them. If an id does not resolve, list again; never invent or approximate an id."
    ```
  - **2. Capability declarations**
    - Field by field, alphabetical (completions, experimental, extensions, logging, prompts, resources, tools)
    - Current declaration (from a live discover/probe or the code)
    - Recommended declaration
    - The behaviour that backs it — or why it stays undeclared
    - No recommended declaration without the behaviour that backs it
    - Example (one field, entered as meister enters it):
    ```json
    "resources": {}
    ```
    - Example (the field's doc entry):
    ```markdown
    - **Current:** declared `{}`
    - **Recommended:** keep `{}`
    - **Why:** `list_resources` returns exactly one resource and `read_resource` renders it from live state; no `subscribe` (no update notifications exist) and no `listChanged` (the list is static per build).
    ```
  - **3. Per-tool annotations**
    - A table over *every* tool from a live `tools/list`
    - The four hints (readOnly, destructive, idempotent, openWorld)
    - Current value (or "unset → spec default") and recommended value
    - Each justified by what the tool does in code
    - The meaning of each hint, with its spec citation
    - Example (one tool's row, and the profile it comes from):
    ```markdown
    | meister_project_list | T | F | T | F | List projects, bounded, with a continuation cursor. |
    ```
    ```json
    "annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
    ```
  - **4. Completions candidates**
    - Which prompt arguments / resource-template variables should complete, and from which server-held set
    - If no surface exists where completions apply, the doc says so plainly, with the evidence
    - Example (the exchange a candidate would serve):
    ```json
    → { "method": "completion/complete",
        "params": {
          "ref": { "type": "ref/prompt", "name": "recall" },
          "argument": { "name": "note", "value": "dec" } } }

    ← { "result": { "completion": {
          "values": ["decisions.md", "december-walk.md"],
          "total": 2, "hasMore": false } } }
    ```
    - Example (the no-surface verdict, as meister's doc states it):
    ```markdown
    - **Verdict: none.** Live probes return `-32601` for `prompts/list` and `resources/templates/list`, and the single resource is a fixed URI with no template variables — there is no argument surface a `completion/complete` handler could serve.
    ```
  - **5. Structured-output candidates**
    - Which tools should declare `outputSchema` and return `structuredContent` (schema shape sketched for the top candidates)
    - Which stay text, and why
    - Example (one candidate's declaration):
    ```json
    "outputSchema": { "type": "object", "properties": { "projects": { "type": "array", "items": { "type": "object" } }, "count": { "type": "integer" }, "next_cursor": { "type": ["string", "null"] } }, "required": ["projects", "count", "next_cursor"] }
    ```
  - **6. Gaps summary**
    - The delta between current and recommended, ordered by value
    - The implementation backlog this doc creates
    - Example (one gap entry):
    ```markdown
    - **1. `outputSchema` declared on 35 of 35 tools, `structuredContent` returned by none.**
      - The declaration exists; the emission doesn't.
      - Fix: set `structured_content` in the one `text_result` wrapper in `src/server.rs`. One site, no per-tool work.
    ```

---

## 1. Instructions

- **Current state: none.**
  - A live `server/discover` against the installed server (both the bare `core` launch and `MEISTER_PROFILE=full`) returns `supportedVersions`, `capabilities`, and `serverInfo` — no `instructions`.
  - In source, `get_info` (`src/server.rs`, `impl ServerHandler for MeisterServer`) builds server info, protocol version, and capabilities only; no instructions are set anywhere in the tree.
- **Counts:** 1,821 chars total; first line 222 chars.
- **Cite:** [MCP schema — `instructions` on the discover/initialize result](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter:**

```json
"instructions": "Use meister for SFW game project state — projects, cast and canon, scenes, dialogue, playtest, verdicts, release: lane-check first, author only through meister's tools, and never reconstruct project state from files alone.\nMeister serves one profile per launch (MEISTER_PROFILE); a bare launch serves core — meister_lane_check, meister_project_list, meister_project_inspect, meister_canon_check. A group_not_loaded refusal names the profiles that carry the tool: relaunch with one of them; it is not an unknown tool.\nEvery record-carrying call passes the lane gate before the profile check and before the store: NSFW or unclassified input is refused with a typed lane code, and nothing is written. Preview a doubtful envelope with meister_lane_check first: it returns the gate's verdict and stores nothing.\nList and inspect before you create or author; run meister_canon_check after authoring changes and pass its state_hash back as prior_state_hash so a changed project answers census_stale instead of a stale pass.\nRecord verdicts only through meister_verdict_record: it records Owner rulings, it never authors them, and meister_canon_check declares no visual PASS — the Owner's eye is the verdict.\nDo not call meister for work that is not SFW game project state. Specialist work stays with its owner — lumen (media), eigenstyle (voice style), bloch (lessons), fathom (clean-room study) — reached through meister_asset_route; meister re-implements nothing.\nRead every refusal by name — the lane codes, census_stale, group_not_loaded, preflight_refused, emit_path_refused — and stop: a refusal is the gate working, not an error to route around.\nProject and record ids are exact strings as meister_project_list and the authoring tools return them. If an id does not resolve, list again; never invent or approximate an id."
```

- **Drafting notes** — each rule forced by the live surface or the dispatch code:
  - The profile rule is the string's second paragraph because it is meister's most surprising behaviour: `tools/list` carries only the launched profile's tools (`src/server.rs` header, dispatch rule 4), and an out-of-profile call returns the typed `group_not_loaded` error naming the carrier profiles — never `unknown tool`.
  - The lane-gate order is dispatch rule 2 and 4 in `src/server.rs`: for a record-carrying tool the lane gate runs first, before the profile check and before the store is resolved, so refused input never learns which profile carries a tool and nothing is written.
  - The census rule is the tool's own contract: `meister_canon_check` records the `state_hash` it ran against and answers `census_stale` when a `prior_state_hash` no longer matches.

## 2. Capability declarations

- **Source:** the live `server/discover` result (installed server, 2026-12-11; identical under `core` and `full`).
- **Current declarations, as returned:**

```json
"capabilities": {
  "extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } },
  "resources": {},
  "tools": {}
}
```

- **Net:**
  - The declared set is honest — every declaration is backed live (see the fields below).
  - Two capability-class gaps sit outside this object: the missing `instructions` (§1), which the era carries on the discover result, and the `-32601` answers to `prompts/list` and `resources/templates/list` (the `prompts` field below, and §6 gap 3).

### completions

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - No surface exists for completions to attach to: live `prompts/list` and `resources/templates/list` answer `-32601` (method not found), and the single resource is a fixed URI with no template variables (see §4).
  - Declaring it would promise a handler with nothing to complete.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (only if a surface existed — meister enters nothing):

```json
"completions": {}
```

### experimental

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server offers no experimental, non-standard capability.
  - Everything it does is in the era's core surface or the one declared extension.
- **Cite:** [MCP schema — `experimental` capability map](https://modelcontextprotocol.io/specification/2026-07-28/schema)
- **What you enter** (meister enters nothing):

```json
"experimental": {}
```

### extensions

- **Current:** `io.modelcontextprotocol/ui` with `mimeTypes: ["text/html;profile=mcp-app"]`
- **Recommended:** keep, unchanged
- **Why:**
  - Backed in code: `src/app.rs` serves the project-canon board as the `ui://meister/project-canon-board` resource, and `get_info` inserts the extension settings (`src/server.rs`).
  - Verified live: the resource is in `resources/list` under both probed profiles, and `meister_project_inspect`'s tool definition carries the `_meta.ui.resourceUri` link.
- **Cite:** [MCP — Extensions overview](https://modelcontextprotocol.io/extensions/overview)
- **What you enter:**

```json
"extensions": { "io.modelcontextprotocol/ui": { "mimeTypes": ["text/html;profile=mcp-app"] } }
```

### logging

- **Current:** undeclared
- **Recommended:** stay undeclared
- **Why:**
  - The server emits no `notifications/message`; the probe captured an empty stderr in normal serving.
  - Logging is also deprecated in the 2026-07-28 era.
  - Nothing to declare.
- **Cite:** [MCP — Logging](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/logging)
- **What you enter** (meister enters nothing):

```json
"logging": {}
```

### prompts

- **Current:** undeclared
- **Recommended:** stay undeclared — but fix the probe answer (see the second bullet)
- **Why:**
  - The server defines no prompts: `get_info` enables only tools and resources (`src/server.rs`), and no prompt definitions exist in the tree.
  - Its guidance to callers belongs in `instructions` (§1), not in prompt templates it does not have.
  - The defect is in the answer, not the declaration: live `prompts/list` returns `-32601` (method not found) instead of an empty list, and `resources/templates/list` does the same — a client probing politely gets an error where the era expects `[]`. That is §6 gap 3.
- **Cite:** [MCP — Prompts](https://modelcontextprotocol.io/specification/2026-07-28/server/prompts)
- **What you enter** (meister enters nothing):

```json
"prompts": { "listChanged": false }
```

### resources

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed: `list_resources` returns exactly one resource (the Apps board) and `read_resource` renders it from live state under the caller's profile; any other URI is a typed refusal (`src/server.rs`).
  - No `subscribe` — no resource-update notifications exist.
  - No `listChanged` — the list is one static entry per build; both flags correctly absent.
- **Cite:** [MCP — Resources](https://modelcontextprotocol.io/specification/2026-07-28/server/resources)
- **What you enter:**

```json
"resources": {}
```

### tools

- **Current:** declared `{}`
- **Recommended:** keep `{}`
- **Why:**
  - Backed: tools are served from compiled-in catalog definitions (`catalog::tool_definitions(profile)` in `src/server.rs`), filtered to the launched profile.
  - No `listChanged` — the tool list cannot change within a launch, so the flag's absence is accurate; a different profile is a different launch, not a list change.
- **Cite:** [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter:**

```json
"tools": {}
```

## 3. Per-tool annotations

- **Source:** live `tools/list` against the installed server under `MEISTER_PROFILE=full` — **35 tools**, and every one carries all four hints explicitly; meister sets annotations from birth.
  - The bare `core` launch serves 4 of the 35 (`meister_lane_check`, `meister_project_list`, `meister_project_inspect`, `meister_canon_check`) with the same annotation values.
- **In source:** three helpers in `src/catalog.rs`:
  - `read_ann()` = readOnly T / destructive F / idempotent T / openWorld F
  - `read_open_ann()` = T / F / T / **T**
  - `write_ann()` = F / F / F / F
  - Plus one per-tool custom profile: `meister_playtest_generate` (F / F / **T** / F), justified in its row.
- **Defaults:** "spec default" never applies, because nothing is unset.
- **Cite:** [MCP — Tools (annotations)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
- **What you enter — the read profile:**

```json
"annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }
```

- **What you enter — the read-open profile:**

```json
"annotations": { "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true }
```

- **What you enter — the write profile:**

```json
"annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }
```

- **What each hint means** (spec wording, [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)):
  - **`readOnlyHint`** — if true, the tool does not modify its environment.
    - Default when omitted: **false**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`destructiveHint`** — if true, the tool may perform destructive updates to its environment; if false, the tool performs only additive updates.
    - Meaningful only when `readOnlyHint` is false.
    - Default when omitted: **true**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`idempotentHint`** — if true, calling the tool repeatedly with the same arguments will have no additional effect on its environment.
    - Meaningful only when `readOnlyHint` is false.
    - Default when omitted: **false**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **`openWorldHint`** — if true, the tool may interact with an "open world" of external entities; if false, the tool's domain of interaction is closed.
    - The schema's own example: the world of a web search tool is open, whereas that of a memory tool is not.
    - Default when omitted: **true**.
    - Cite: [MCP schema — `ToolAnnotations`](https://modelcontextprotocol.io/specification/2026-07-28/schema)
  - **Standing caveat (the schema's own note):** all annotation properties are *hints* — they are not guaranteed to faithfully describe tool behaviour, and clients should never make tool-use decisions based on annotations received from untrusted servers.
    - Cite: [MCP — Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

### Reads (closed world)

- **Verdict:** the current profile is correct for all thirteen; no change recommended.
- **Why:** each is a pure read or pure computation over server-held state, with no side effects — so readOnly T, destructive F, idempotent T, openWorld F is exact.

| Tool | readOnly | destructive | idempotent | openWorld | Justification (from the tool definitions and handlers) |
|---|---|---|---|---|---|
| meister_lane_check | T | F | T | F | Runs the lane gate over a candidate envelope and returns its verdict; the tool definition states it stores nothing. |
| meister_project_list | T | F | T | F | Bounded list (limit defaults to 25, maximum 100) with a continuation cursor. |
| meister_project_inspect | T | F | T | F | One project record; cast and canon counts computed from the record set at read time. Also carries the `_meta.ui` board link (not an annotation concern). |
| meister_canon_check | T | F | T | F | The canon census: every claim recomputed from its source artifact and SHA-256; an unverified claim fails the census closed. Computes and returns; records nothing. |
| meister_scene_validate | T | F | T | F | Validates an authored scene record; malformed shapes are typed refusals, and a stage block earns the STAGE embeddedness verdict in the same return. |
| meister_scene_timing_get | T | F | T | F | Reads a scene's timing reference as a `meister-timing-map/1` document (audio reference, resolved path, SHA-256, marker map). |
| meister_dialogue_get | T | F | T | F | Reads one authored dialogue record with its branching and continuity effects. |
| meister_accessibility_check | T | F | T | F | Checks accessibility surfaces: photosafety flash and transition-rate hard limits, colour-vision-safe palettes, subtitle and text-scaling contracts. |
| meister_content_summary | T | F | T | F | Reads a project's plain-language content summary with its content tags. |
| meister_asset_chain_get | T | F | T | F | Inspects one asset's keeper chain: governing reference, candidate history, gate reference. |
| meister_replay_check | T | F | T | F | Checks a deterministic replay against its recorded hash; divergence is reported, nothing is written. |
| meister_channel_list | T | F | T | F | Lists the compiled-in SFW channel-target registry: platforms, content-policy notes, automation class, handoff executor. |
| meister_account_inspect | T | F | T | F | Inspects a channel account record: scopes, expiry, last-verified time. References and status only, never credential values. |

### Reads (open world)

- **Verdict:** both correct; the openWorld T is earned, not decorative.
- **Why:** each probes the credential store outside the server's own record set (a `pass` entry's presence, per `probe_credential` in `src/store.rs`) — an external entity by the schema's own example — while writing nothing.

| Tool | readOnly | destructive | idempotent | openWorld | Justification |
|---|---|---|---|---|---|
| meister_preflight_run | T | F | T | **T** | Runs the publish preflight for one channel (REL-05 in `src/store.rs`): channel auth state from credential probes plus the release-eligibility predicate; the verdict and every reason ride the return body. Writes nothing — the writing sibling is `meister_release_prepare`. |
| meister_account_verify | T | F | T | **T** | Runs the channel's verification probe for one account: `pass_entry_present` / `pass_entry_missing`; channels with no probe get an honest `verification_unsupported` refusal, never an invented token flow. |

### Writes

- **Verdict:** of the twenty writes, the blanket `write_ann()` profile (F / F / F / F) is right for eighteen, the one custom profile (`meister_playtest_generate`) is exact, and one — `meister_emit` — needs the correction in its row.
- **Why the blanket profile holds:** the store's define/record handlers refuse duplicates by name (`already exists` — projects, characters, systems, scenes, levels, dialogues, reactions, story arcs, assets in `src/store.rs`), so every write is additive-only and a blind retry is a refusal, not a no-op — destructive F and idempotent F are both load-bearing.
- **The exception** is the bolded row.

| Tool | readOnly | destructive | idempotent | openWorld | Justification |
|---|---|---|---|---|---|
| meister_project_create | F | F | F | F | Creates a project with estate conventions and its genre pipeline pack selected at birth; a duplicate project id is refused. Keep current. |
| meister_cast_add | F | F | F | F | Adds a character identity record, born candidate and lane-stamped; duplicates refused. Keep current. |
| meister_cast_lock | F | F | F | F | Identity-locks a character at intake (silhouette, palette, proportions, thumbnail recognisability) — a status transition on the record, no stored data deleted or overwritten. Keep current. |
| meister_scene_define | F | F | F | F | Defines a scene graph record (nodes, dialogue links, composition, optional stage block); duplicates refused. Keep current. |
| meister_system_define | F | F | F | F | Defines a game-systems record (schedule, flags, progression DAG, economy, state machine, minigame) as a validated bounded record. Keep current. |
| meister_dialogue_author | F | F | F | F | Authors dialogue as structured game data — lines, speakers, choices, conditions — never loose prose. Keep current. |
| meister_dialogue_import_ink | F | F | F | F | Imports one dialogue from an ink-JSON interchange document (`meister-ink-json/1`) through the same validation as `meister_dialogue_author`. Keep current. |
| meister_reaction_set | F | F | F | F | Sets a character's whole-body reaction profile for an emotion; a duplicate (character, emotion) pair is refused. Keep current. |
| meister_story_define | F | F | F | F | Defines a story arc record: beats, quests and objectives, character arcs, branching endings. Keep current. |
| meister_level_compose | F | F | F | F | Composes a level record: layout, triggers, schedules, progression gates, minigame placement. Keep current. |
| meister_playtest_generate | F | F | **T** | F | The custom profile, and it is exact: the traversal is deterministic and stores no playtest record, but a successful run gates an ungated unit (`mark_unit_gated`, FRZ-03 in `src/store.rs`) — so readOnly F is honest — and once gated, a repeat has no additional effect, so idempotent T is honest. Keep current. |
| meister_playtest_define | F | F | F | F | Defines a scripted playthrough: half validation, half adversarial, by construction. Keep current. |
| meister_rating_record | F | F | F | F | Records rating metadata under one scheme (ESRB, PEGI, IARC) with its content descriptors. Keep current. |
| meister_asset_intake | F | F | F | F | Intakes one media artifact: hash, provenance (including art-tool provenance), routing record; duplicates refused. Keep current. |
| meister_asset_route | F | F | F | F | Records a handoff of one asset to its owning specialist (lumen, eigenstyle, bloch, fathom). Additive record. Keep current. |
| meister_verdict_record | F | F | F | F | Records an Owner ruling on a numbered verdict pack, subjects pinned by record id and current hash. The server records rulings; it never authors them. Keep current. |
| meister_defect_record | F | F | F | F | Records a defect tied to authored project state, so a failure names the record it belongs to. Keep current. |
| meister_emit | F | **F → T** | F | F | Emits frozen records into an emit-root directory: generated files plus a manifest. A re-emit of the same emitter and subject set **replaces its own generated files** in the target (manifest-gated in `src/store.rs`; a target holding foreign files is refused with `emit_conflict`) — replacing files on disk is an overwrite, the spec's own example of a destructive update, even bounded to generated output. Idempotent stays F: the first emit creates the target, which is an effect a repeat does not have. |
| meister_release_prepare | F | F | F | F | Prepares a channel handoff record (REL-06): runs the same preflight as `meister_preflight_run` and refuses with its reasons when the preflight would refuse; a duplicate handoff id is refused (`conflict`). Additive. Keep current. |
| meister_account_register | F | F | F | F | Registers a channel account by credential **reference** only — channel, identity, kind, and where the value lives (a `pass` path or Secure Vault entry). Values are never accepted, stored, or returned. Keep current. |

- **openWorld F is correct for the remaining 33:** meister interacts only with its own record store, emit root, and compiled-in channel registry, never with an external or open set of entities.

## 4. Completions candidates

- **Verdict: none — plainly, with the evidence.**
- **Why:**
  - Completions attach to prompt arguments and resource-template variables.
  - Live probes of the installed server return `-32601` (method not found) for both `prompts/list` and `resources/templates/list`.
  - The single resource is a fixed URI (`ui://meister/project-canon-board`) with no template variables.
  - There is no argument surface a `completion/complete` handler could serve, so the `completions` capability stays undeclared (§2).
- **The near-misses worth recording:**
  - `project_id` arguments across the surface are chosen from a server-held set (the ids `meister_project_list` returns), and `channel` arguments from the registry `meister_channel_list` returns — both *look* like completions candidates.
  - But completions do not apply to tool arguments — only to prompt arguments and resource-template variables.
  - If meister ever grows prompts (e.g. an "author" prompt taking a project argument), that argument becomes the first real candidate, completing from the project list.
  - Until then: nothing to build.
- **Cite:** [MCP — Completion](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/completion)
- **What you enter** (the exchange shape, for when a surface exists — meister serves none today):

```json
→ { "method": "completion/complete",
    "params": {
      "ref": { "type": "ref/prompt", "name": "recall" },
      "argument": { "name": "note", "value": "dec" } } }

← { "result": { "completion": {
      "values": ["decisions.md", "december-walk.md"],
      "total": 2, "hasMore": false } } }
```

## 5. Structured-output candidates

- **The finding inverts bloch's:**
  - Every one of the 35 tools **declares** an `outputSchema` (compiled into each catalog spec's `output` in `src/catalog.rs`).
  - **None returns `structuredContent`.**
- **In source:** every result passes through `text_result` (`src/server.rs`), which builds a `CallToolResult` from a single text content block and never sets `structured_content` — success and error alike.
- **Verified live:** `meister_project_list`, `meister_lane_check`, and `meister_channel_list` calls return `content` text only, with no `structuredContent` key — and the text payload already matches the declared schema (e.g. `meister_lane_check`'s `{verdict, refusal_code, reason}` is exactly its declared `outputSchema`).
- **Recommendation:** emit `structuredContent` — the schemas and the payload discipline already exist; the emission is what lets clients validate and consume the payload as data instead of re-parsing text.
- **Cite:** [MCP — Tools (`outputSchema` / `structuredContent`)](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)

- **Candidate 1 — every tool, via the one wrapper** (the fix is a single site, so the candidate list is about order of verification, not order of implementation)
  - `text_result` is the only constructor; setting `structured_content = Some(value)` there covers all 35 tools at once.
  - The top candidates to verify first are the core four, because every launch serves them.
  - **What you enter** (the payload `meister_project_list` already produces as text, as its `structuredContent`):

```json
"structuredContent": { "projects": [], "count": 0, "next_cursor": null }
```

- **Candidate 2 — meister_canon_check** (the census is the project's health record; clients should not have to parse it out of text)
  - Its declared schema, already in `tools/list` — **what you enter** (as the tool's existing declaration; the gap is only the matching emission):

```json
"outputSchema": { "type": "object", "properties": { "project_id": { "type": "string" }, "state_hash": { "type": "string" }, "stale": { "type": "boolean" }, "checked": { "type": "integer" }, "unverified": { "type": "integer" }, "verdict": { "type": "string" }, "counts": { "type": "object" }, "checks": { "type": "array", "items": { "type": "object" } }, "failures": { "type": "array", "items": { "type": "string" } } }, "required": ["project_id", "state_hash", "stale", "checked", "unverified", "verdict", "counts", "checks", "failures"] }
```

- **Candidate 3 — meister_lane_check** (the gate's verdict is consumed programmatically by every caller that pre-flights an envelope)
  - **What you enter** (the declared schema; live text already conforms to it):

```json
"outputSchema": { "type": "object", "properties": { "verdict": { "type": "string", "enum": ["allow", "refuse"] }, "refusal_code": { "type": ["string", "null"], "enum": ["lane_mismatch", "lane_unclassified", null] }, "reason": { "type": "string" } }, "required": ["verdict", "refusal_code", "reason"] }
```

- **Candidate 4 — meister_verdict_record / meister_emit** (the receipts: a ruling's pin and an emit's manifest summary are the values callers chain on)
  - **What you enter** (verdict receipt, as declared):

```json
"outputSchema": { "type": "object", "properties": { "pack_id": { "type": "string" }, "ruling": { "type": "string" }, "subjects": { "type": "integer" } }, "required": ["pack_id", "ruling", "subjects"] }
```

- **What stays text: error results, deliberately.**
  - A refusal is a sentence with a name (the lane codes, `census_stale`, `group_not_loaded`, `preflight_refused`, `emit_conflict`).
  - The typed `code` already rides inside the error body as data, and the `isError` flag carries the machine-readable part.
  - Forcing the prose reason into a schema would spend the fleet's schema budget where no client needs machine shape.

## 6. Gaps summary — the backlog this doc creates, ordered by value

- **1. `outputSchema` declared on 35 of 35 tools, `structuredContent` returned by none.**
  - The highest-leverage gap, and the mirror image of bloch's: there the emission existed without the declaration; here the declaration exists without the emission.
  - A client that validates `structuredContent` against the declared schema gets nothing to validate — every payload arrives as text it must re-parse, even though the payload already conforms (verified live on three tools, §5).
  - Fix: set `structured_content` in the one `text_result` wrapper in `src/server.rs`. One site, no per-tool work, no surface change.
- **2. No `instructions`.**
  - Every client session currently meets meister as a bare tool list for whichever profile was launched.
  - The non-obvious rules (one profile per launch and the `group_not_loaded` relaunch, lane-gate-first ordering, census staleness, verdicts recorded never authored) are exactly what the field exists to carry.
  - Fix: set the §1 string in `get_info`. One string, no surface change.
- **3. `prompts/list` and `resources/templates/list` answer `-32601` instead of empty lists.**
  - Both capabilities are honestly undeclared (§2), but the era's polite probe gets a method-not-found error where an empty list is the expected answer — the same defect class recorded on several fleet siblings.
  - Fix: implement the two list handlers returning `[]` in the `ServerHandler` impl.
- **4. One destructive write is annotated non-destructive.**
  - `meister_emit` carries the blanket write profile's destructiveHint F, but a re-emit replaces its own generated files in the target directory (§3).
  - A client applying the spec's defaults-plus-hints logic cannot tell it apart from the additive writes.
  - Fix: a per-tool annotation override for `meister_emit` (destructive T), beside its catalog spec.
- **5. DIVERGENCE — `main` and the installed build serve different surfaces.**
  - `main` @ `6e27ded` carries 38 catalog specs: the 35 live tools plus `meister_tables_define`, `meister_tables_validate`, and `meister_tables_export` in a tenth, `tables`, profile the installed 0.7.0 (apps lineage, `pax/meister-apps-20261209` @ `91a9680`) does not serve and the agent card does not declare.
  - This doc governs by the live installed surface throughout; a rebuild from `main` would change the served surface and the card would need regeneration in the same act.
  - Fix: none in this doc — landing or retiring the tables lineage is an Owner act; the doc records the divergence so no reader mistakes `main`'s catalog for the installed server.
- **Everything else probed needs no work:**
  - The capability declarations
  - The extensions declaration
  - The remaining 34 tools' annotations — including `meister_playtest_generate`'s custom profile, which source verification showed to be exact
  - The absence of completions and prompts
