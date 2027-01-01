# Meister — live census, 2026-12-19 (GQ-05 refresh)

All facts read live on primo via read-only `primo-ssh`
commands in the refresh act. No service was started; the
probe below is a short-lived stdio session against the
installed binary, the server's own transport.

## Installed pair (/opt)

- `/opt/meister/bin/meister` — sha256
  `e7c6eeb6f2f52d3a22ede3d5553a12e58cc680d7eda25cf1c60a80be3fd4cc60`,
  mtime 2026-12-15.
- `/opt/meister/specs/server.json` — version 0.7.0 (top
  level and cargo package entry), name `ai.qompass/meister`,
  repository `https://github.com/qompassai/meister`.
- `/opt/meister/specs/agent-card.json` — version 0.7.0,
  registry name `ai.qompass/meister`, invocation
  `/opt/meister/bin/meister` (stdio, protocol era
  2026-07-28, rmcp). Generated 2026-12-11 by gunsmith 0.6.0
  from source commit `91a9680`. Its tool list names only
  the 4 core-profile tools.
- `/opt/meister/config/` — empty.
- The binary ignores unknown arguments (a `--version`
  probe printed `meister: ignoring unknown arg --version`
  and kept serving); version comes from `server/discover`.

## Live probe (modern-era, `_meta` protocol 2026-07-28)

- `server/discover` → serverInfo `meister` **0.7.0**,
  supportedVersions `["2026-07-28"]`, MCP Apps extension
  advertised (`io.modelcontextprotocol/ui`).
- Default profile (= `core`): 4 tools —
  meister_project_inspect, meister_project_list,
  meister_canon_check, meister_lane_check.
- `MEISTER_PROFILE=full`: 38 tools — meister_project_create,
  meister_project_inspect, meister_project_list,
  meister_cast_add, meister_cast_lock, meister_canon_check,
  meister_scene_define, meister_system_define,
  meister_scene_validate, meister_scene_timing_get,
  meister_tables_define, meister_tables_validate,
  meister_tables_export, meister_dialogue_author,
  meister_dialogue_get, meister_dialogue_import_ink,
  meister_reaction_set, meister_story_define,
  meister_level_compose, meister_playtest_generate,
  meister_rating_record, meister_accessibility_check,
  meister_content_summary, meister_asset_intake,
  meister_asset_route, meister_asset_chain_get,
  meister_verdict_record, meister_playtest_define,
  meister_replay_check, meister_defect_record,
  meister_emit, meister_channel_list,
  meister_release_prepare, meister_preflight_run,
  meister_account_register, meister_account_inspect,
  meister_account_verify, meister_lane_check.
  This list is byte-identical in composition to the
  `src/catalog.rs` spec list on main (`93d9ba5`, 38 specs,
  groups 0–10).

## Tree state (primo `~/.GH/Qompass/meister`)

- Checked out: `pax/schisma-tranche2-meister` @ `4aea71b`
  (2026-12-19, "schisma tranche-2: embed proving in
  meister-twine") — committed tonight, no remote contains
  it, not installed. Working tree: `.well-known/agent-card.json`
  and `server.json` modified; `traceback.txt` untracked.
- main @ `93d9ba5` (2026-12-12), in step with origin/main;
  root `Cargo.toml` version 0.7.0, rmcp `=3.8.0`,
  edition 2024.
- `pax/sprite-motion-registration-20261219` @ `fca3df2`
  (pushed to origin): also 38 catalog specs, but adds
  meister_avatar_transfer, meister_sprite_register and
  meister_sprite_get and lacks the tables trio — a
  divergent composition, not the installed surface.
- Canon pin on main: `canon/README.md` tree hash
  `e64fa2bd4a678728ff66015af88607331c945ac984486c3a30ad5e510d1bd154`.
