---
name: ai-mcp-mcp-skill-async-develop-meister
description: >-
  Work on Meister, the Qompass lane's game-maker MCP server
  (ai.qompass/meister): project spine above lumen — scaffold, canon,
  authored content, media handoff, playtest and release handoff for Qompass
  titles as structured game data with provenance, behind a decide()-class
  gate on canonical writes. Use when editing meister code, docs or tests,
  adding or changing a meister tool, checking its bundled canon-core
  parity, syncing its version surfaces (Cargo.toml / server.json /
  agent-card), or deciding whether a capability belongs in meister,
  lumen, phlow or slipway. Trigger keywords: meister, ai.qompass/meister,
  game maker, project spine, canon gate, meister-console.
allowed-tools: Read Grep Glob Bash Write Edit
compatibility: Requires the primo mirror of qompassai/meister and the Rust toolchain; canonical writes pass the server's decide()-class gate.
metadata:
  origin_lane: qompassai
  content_label: sfw
---

# Meister — the game-maker MCP

Meister is the project spine above lumen: one maker surface for
building games end to end (teaching games, the puzzle line,
narrative games, future Qompass titles). It is an authoring and
project-state server — **not** a runtime/orchestration replacement
for phlow, **not** a media engine (that is lumen), **not** a
publishing surface (that is slipway). Repo: `qompassai/meister`,
primo mirror `~/.GH/Qompass/meister`. Rust on rmcp, MCP modern era
only (2026-07-28), fleet rmcp pin `=3.8.0`.

## Lane law (Bloch, absolute)

- Meister is the Qompass counterpart to the NTRanch lane's maker MCP.
  The pair share a spine and a shape and **nothing else crosses**:
  no content, no records, no canon data.
- Meister skills and records carry this lane's mechanism only. Canon *data*
  is lane-local by ruling; the bundled `canon/demo-canon.json` is a
  synthetic fixture (single fixture entry), never a fleet record.
- Canonical writes pass a decide()-class gate before they land;
  a refused write leaves state byte-identical.

## Placement test (before adding anything)

1. Holds authored project state across sessions, or enforces a
   canon/lane decision? → meister.
2. Media generation/conversion, deterministic evaluation? → lumen
   (meister routes the work and records the handoff).
3. One-shot, stateless, no enforcement need? → a skill, not a tool.
4. Release/publish act? → slipway / the title's publish skill.

## Bundled canon-core parity

Meister bundles a vendored `canon-core` copy at
`crates/canon-core/` (plain path dependency — not a workspace
member, so the root test run does **not** execute the crate's own
unit tests; the parity gate in `tests/canon_parity.rs` is the
binding check). Parity discipline:

- The pin of record is the tree hash in `canon/README.md` and
  `crates/canon-core/PARITY.md`. Current pin (strengthened
  statistic, landed 2026-12-02): tree hash
  `e64fa2bd4a678728ff66015af88607331c945ac984486c3a30ad5e510d1bd154`
  (re-read on main, 2026-12-19), superseding
  `d83a5c1a…` — the superseded pin stays visible in the README,
  struck as superseded, never silently replaced.
- A parity update changes exactly: `PARITY.md`, `src/lib.rs`,
  `src/main.rs` in the vendored crate, the parity gate, and
  `canon/README.md`. `Cargo.toml` of the vendored crate and the
  host's `Cargo.lock` do not move when the crate version/deps are
  unchanged.
- Verify from a pristine export of the landed main, not a working
  tree: vendored tree hashes to the pin, registry fixture sha256
  unchanged, `--locked` suite green, and the CLI battery through
  the host's own bundled copy (verify → on-model ON-MODEL →
  channel-swapped DRIFT FLAGGED → amend without a ruling refuses,
  exit 3, registry byte-identical after).
- Never edit the vendored copy in place to "fix" it — it is a copy
  of the crate of record; fixes land there first and re-vendor.

## Version surfaces

Version of record lives in the root `Cargo.toml` and must agree
with both `server.json` version fields and
`.well-known/agent-card.json`. Development register (SemVer 0.x)
until the Owner crosses registers — gates green + public surface
stable across two consecutive releases + Owner ruling, all three.
A version move is a repo landing only; crates.io / MCP Registry
republication needs its own Owner authorization
(see `ai-mcp-mcp-skill-async-verify-publish` for the surface-sync procedure).

## Working rules

- Primo mirrors are parked on side branches with untracked files —
  never build or measure in the mirror. Work in a fresh worktree or
  clone off the live remote head, verify the head via the GitHub
  API first, and land via the Git Data API (non-force, read-back).
- State the expected suite arithmetic **before** the after-change
  run (baseline at the landed head, plus the named delta), then
  count mechanically. A clean result without its positive control
  in the same session is UNVERIFIED.
- `meister-console` is the hand surface over meister's own MCP
  (dual-usability: every capability drivable through code and by
  hand); a tool only one surface can drive is incomplete.


## Tool census — the installed surface (live probe, 2026-12-19)

Meister serves one profile per launch (`MEISTER_PROFILE`,
default `core`). The profile decides what `tools/list`
carries, so a tool count without its profile is meaningless:

- **`core` (default): 4 tools, all read-only** —
  `meister_lane_check`, `meister_project_list`,
  `meister_project_inspect`, `meister_canon_check`.
- **`full`: 38 tools** — the whole catalog below. The other
  base profiles (`canon`, `systems`, `tables`, `narrative`,
  `assets`, `qa`, `release`) each serve core plus their own
  group tools; `niflheim-floor` bundles core+systems+narrative.

The 38-tool catalog, by group (group numbers and membership
from `src/catalog.rs` on main; the full-profile list below
was served verbatim by the installed binary in the
2026-12-19 probe — see `references/live-census-20261219.md`):

- Group 0 (lane gate): `meister_lane_check`
- Group 1 (projects): `meister_project_create`,
  `meister_project_inspect`, `meister_project_list`
- Group 2 (cast & canon): `meister_cast_add`,
  `meister_cast_lock`, `meister_canon_check`
- Group 3 (systems, scenes, tables): `meister_scene_define`,
  `meister_system_define`, `meister_scene_validate`,
  `meister_scene_timing_get`, `meister_tables_define`,
  `meister_tables_validate`, `meister_tables_export`
- Group 4 (dialogue): `meister_dialogue_author`,
  `meister_dialogue_get`, `meister_dialogue_import_ink`,
  `meister_reaction_set`
- Group 5 (story & playtest generation): `meister_story_define`,
  `meister_level_compose`, `meister_playtest_generate`,
  `meister_emit`
- Group 6 (ratings & content): `meister_rating_record`,
  `meister_accessibility_check`, `meister_content_summary`
- Group 7 (assets): `meister_asset_intake`,
  `meister_asset_route`, `meister_asset_chain_get`
- Group 8 (verdicts & QA): `meister_verdict_record`,
  `meister_playtest_define`, `meister_replay_check`,
  `meister_defect_record`
- Group 9 (release): `meister_channel_list`,
  `meister_release_prepare`, `meister_preflight_run`
- Group 10 (accounts): `meister_account_register`,
  `meister_account_inspect`, `meister_account_verify`

Not installed: the sprite-registration branch
(`pax/sprite-motion-registration-20261219` @ `fca3df2`,
pushed to origin) also totals 38 tools but with a different
composition — it adds `meister_avatar_transfer`,
`meister_sprite_register` and `meister_sprite_get` and does
not carry the tables trio. Do not cite its tools as the
installed surface.

## Install of record (/opt) — refreshed 2026-12-19

The surface of record is the /opt install on primo:
`/opt/meister/bin/meister` (sha256
`e7c6eeb6f2f52d3a22ede3d5553a12e58cc680d7eda25cf1c60a80be3fd4cc60`,
binary dated 2026-12-15). Verified 2026-12-19 by a live
modern-era probe (`server/discover` + `tools/list` with the
2026-07-28 `_meta`) against the installed binary:
`serverInfo` reports **0.7.0**; the default (core) profile
serves the 4 core tools and `MEISTER_PROFILE=full` serves
the 38 tools censused above. The installed specs pair
agrees: `/opt/meister/specs/server.json` **0.7.0** (top
level and package entry) and
`/opt/meister/specs/agent-card.json` **0.7.0**. The binary
has no `--version` flag — it warns on and ignores unknown
arguments and serves stdio; take the version from discover
or the specs pair, never from a CLI flag.

The agent card's own tool list names only the 4 core tools:
it was generated 2026-12-11 (gunsmith 0.6.0, source commit
`91a9680`) and enumerates the default profile, not the full
catalog. Cite the card for identity, invocation and version;
cite the census above (or a fresh full-profile probe) for
the tool surface. The superseded 2026-12-08 note (4 tools /
0.5.0 / sha256 `caee2924…` / main `2e377da9`) described the
core profile of the previous install and is retired in
full — the 4-tool count was never the whole surface, only
the default profile's.

Meister ships no config artefacts in the install;
`/opt/meister/config/` stands empty (verified 2026-12-19).

Branch divergence, one line: the mirror checkout
(primo `~/.GH/Qompass/meister`) sits on
`pax/schisma-tranche2-meister` @ `4aea71b` (schisma
tranche-2 proving for `meister-twine`, committed
2026-12-19, unpushed, not installed), with the card and
`server.json` modified in the working tree and an
untracked `traceback.txt`; main is `93d9ba5` and its
catalog matches the installed full surface exactly.

## Guardrails

- Preconditions: the placement test has been run (the capability belongs in meister, not lumen, phlow, or slipway) and the installed surface census in this skill is not stale for the claim being made.
- Forbidden: canonical writes outside the gate; treating meister as a runtime/orchestration replacement for phlow, a media engine, or a publishing surface; landing from the parked mirror checkout.
- Stop conditions: bundled canon-core parity fails, or a version surface (Cargo.toml / server.json / agent-card) disagrees with the tree — stop and name the divergence.
- Owner-escalation acts: register-crossing republication (crates.io / Registry) and gate-policy changes stay the Owner's acts.

## Outputs

- Artefacts: code, docs, and test changes in the meister tree, with version surfaces synced in the same change.
- Homes: a fresh clone or the mirror read via git plumbing; the mirror checkout itself is parked (see the divergence note in this skill).
- Formats: Rust (rmcp `=3.8.0`, modern era only) and the repo's existing doc shapes.
- Verification: the repo's test suite plus a live `tools/list` probe of the installed binary where a surface claim is made.
- Failure output: the failing test, parity check, or probe verbatim, naming the surface it came from.
