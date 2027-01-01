# Changelog

## Unreleased

- UI reference corpus landing (2026-12-31): Group 11 — new module `src/uiref.rs` with six tools in the new `uiref` profile: `meister_uiref_list_types` (the closed screen-type taxonomy — 8 categories, 29 types — the facet lists, and the live corpus counts), `meister_uiref_search_sets` and `meister_uiref_search_screens` (folded free text plus conjunctive facets; unrecognised facet values are excluded from the filter, reported in `not_understood`, and answered with a `did_you_mean` suggestion only where a genuinely close match exists), `meister_uiref_get_set` and `meister_uiref_get_screen`, and `meister_uiref_enrol_set` (record-carrying; the set is validated whole before anything is written, so a refusal leaves the corpus byte-identical). The corpus is a sibling record family at `<store root>/uiref.json` (format `meister-uiref/1`); reads serve the crate-root seed (`uiref.json`: 13 estate sets, 76 screens, 3 clips; taxonomy `uiref-taxonomy.json`) until the first enrolment writes the file. Media is address-only: resolution addresses derive from each record's SHA-256, nothing is hosted, generated, or transcoded, and `media_present` reports file existence as it finds it. The six tools carry their own argument discipline — an undeclared argument is refused by name with the accepted set, a wrong-typed argument by name — scoped to these tools. Catalog 68 -> 74 specs; surface pins moved in the same act (E-20): the catalog count assertions and group range, the conformance full-surface count, and the EFLO profile list. A saved per-user library is NOT ADAPTED, on this tree's own evidence: dispatch is stateless, the served protocol carries no caller identity to key one on, and the server holds credential references, never values (group 10's rule).

- Character-production landing (2026-12-25): the character-production coordination graph and the fitting review instruments — new module `src/production.rs` with six tools in Group 3 / the systems profile: `meister_production_create` (a production of four specialist branches — head, body, hair, garments — all NotStarted), `meister_production_branch_submit` (per-branch submission for approval with the matched comparison reference attached as evidence, no comparison no submission; submitting claims the single writer slot and a concurrent submission from another branch is refused by name as `single_writer`), `meister_production_review` (the only route to a branch Approved; either decision releases the writer slot, a Reject returns the branch to NotStarted; the production is Approved when all four branches are), `meister_production_resume` (returns the saved production record exactly as it stands on disk), `meister_production_compare` (paired-view comparison records — fit preview against review sheet — with Pass/Fail/NotRun results, weakest-crop flagging and held-out-view marking), and `meister_production_fit_review` (6-item checklist rounds; the fit is Approved only at rounds >= 3 with the latest checklist all Pass, no comparison Fail or NotRun outstanding, a comparison recorded for every branch, and a held-out view passed — the shotplan review law applied to character fits, blocking items named). Productions persist as records under the store root (`productions/`) through the store's plan/mutate/atomic-write patterns. Catalog 45 -> 51 specs; surface pins moved in the same act (E-20): catalog count assertions, systems served-set 13 -> 19, niflheim-floor 21 -> 27, conformance full-surface count and SYSTEMS_OWN, and the EFLO full-profile row (45 -> 51). Gate: the new module's eight tests cover the four-branch end-to-end run, the by-name single-writer refusal, approval-only-via-review with comparison evidence, exact resume reproduction across a reopened store, weakest-crop flagging, and the fit-review Fail/NotRun refusals plus the round-3 happy path. Standing baseline unchanged: the six `manifest_agreement` card failures reproduce identically on pristine main `cbc72e4` (the agent card predates the shotplan landing) and are not touched by this landing.

- Shotplan landing (2026-12-25): the anime production workflow spine (Production workflow adapted from anime-studio by seeconever (MIT)) — new module `src/shotplan.rs` with four tools in Group 3 / the systems profile: `meister_shotplan_create` (production with fps default 24 and identity blocks of exactly 6 lines + exactly 5 hex palette colours, malformed blocks refused by name), `meister_shotplan_shots_set` (shot table; routes LayeredCode/SpecTimeline/Stage3D only, any other route refused by name as `NoRouteForShot`; hold spans contiguous from frame 0 and summing exactly to round(seconds x fps), refused with the arithmetic shown), `meister_shotplan_step_advance` (nine steps in order, no skipping; gate steps 3/4/5 require an artefact reference + gate note and record a GateRecord; step 9 refused — the review tool's act only), and `meister_shotplan_review` (13-item checklist rounds with weakest list and evidence strip; Approved only at rounds >= 3 with zero Fail and zero NotRun in the latest round, blocking items named). Productions persist as records under the store root (`shotplans/`) through the store's plan/mutate/atomic-write patterns; `store.rs` gains only `pub(crate)` visibility on the helpers shotplan reuses. Catalog 41 -> 45 specs; surface pins moved in the same act (E-20): catalog count assertions, systems served-set 9 -> 13, niflheim-floor 17 -> 21, conformance full-surface count and the EFLO full-profile row (41 -> 45).

- Sprite-motion registration landing (2026-12-21): branch `pax/sprite-motion-registration-20261219` (@ `fca3df2`) landed on main — the DESIGN §7 sprite registry family (`meister_sprite_register` / `meister_sprite_get`: rig, art, and frozen-clip hashes on the project spine; a changed re-registration is a conflict, never an overwrite) and the avatar-transfer fold (`meister_avatar_transfer` over the folded in-tree `crates/avatar-transfer-core`). Catalog 38 → 41 specs, all three in Group 7 / the assets profile (the assets profile declaration on main already named them, so its served-set size is unchanged at 10). Surface pins moved in the same act (E-20): the catalog count assertions, the conformance full-surface count, and the EFLO full-profile row (38 → 41). Merge resolutions of record: `RECORD_DIRS` gains both `tables` (main) and `sprites` (branch); the root `Cargo.toml` gains the branch's `[workspace]` with `avatar-transfer-core` as the sole added member and the four pre-existing path-dep crates (canon-core, cinematic-core, schisma, tables-core) excluded, preserving their standalone status; `Cargo.lock` regenerated (additions only). Gate on the landed tree: clippy clean under `-D warnings`; suite 428 passed / 6 failed, the six being the standing `twine_proving` `toolchain_missing` baseline (no tweego binary on the proving host), unchanged from main. Pre-existing fmt drift on main (config_file.rs, store.rs, canon_parity.rs, tables_e2e.rs) is untouched by this landing. The deployed /opt binary is redeployed from this tree.

- Fleet shape cure (2026-12-11): agent card invocation now names the installed member `/opt/meister/bin/meister` (was `~/.local/bin/meister`, all occurrences incl. supportedInterfaces); README gains the fleet header-kit badges (License, crates.io, MCP Registry). The manifest-agreement test pinned the old invocation string in two assertions; its expectations move with the card (`tests/manifest_agreement.rs`). No server code change.

- style-canon/1 landed in the spine (host-gap plan item M1, 2026-12-01; format frozen by originals-audit C-04, whose gate met at parity with the artefacts local to the commission folder — this is the repo landing C-04 did not claim). Shape, per the spine's own conventions: a canon is a record kind, not a tool — `meister_system_define` gains the one fixed kind value `style_canon` (the record's `spec` is the canon document, validated fail-closed under the SC1 loader law in the new `src/style_canon.rs`, freeze included), and the grammar→clip compiler is an emitter, `style-canon-clip/1` on `meister_emit`, emitting `torogao-motion-clip/2` from frozen canon records. The catalog stays at 35 tools; the pack invariant holds. The freeze canonicalisation is Python-exact (zero-padded float exponents) so this surface and the C-04 Python reference verify each other's freezes. Gate corpus: `tests/fixtures/style-canon/` (the locked beat-5 canon, its evidence clip, the nine corrupted-canon controls, the planted-cadence set, the E1–E8 result JSONs). Parity re-run against the landed surface: loader refusals 9/9 by name in-process and over the wire, compiled channels exactly equal to the C-04 evidence clip (25 channels, 280 keys), planted cadence 30 f at r=0.698, round-trip cycle exact (25 f = 0.4167 s, r=0.746), E1–E8 verdict-identical 8/8 with E4/E6 carried UNVALIDATED by name (never passes — the estate still has no face/landmark instrument that passes the atlas plausibility floors). The C-04 Python implementation is carried verbatim at `scripts/style-canon/` as the reference implementation; `canonize`/`propose`/`evaluate` stay authoring-side there, by design. Suite: 375 passed / 0 failed. Record: `records/style-canon/meister_style_canon.json`.
- MCP Apps surface (SEP-1865, Tranche 5 of the fleet rollout): one read-only `ui://meister/project-canon-board` resource — projects with canon-check status, cast/scene counts, and defect and verdict tallies, rendered at read time from `meister_project_inspect`, `meister_canon_check`, and `meister_content_summary` (the last only where the live profile serves it). The server advertises `io.modelcontextprotocol/ui` (`mimeTypes: ["text/html;profile=mcp-app"]`), enables resources, and forwards `resources/list`/`resources/read` through the era guard (URI-less reads refused at the guard, `-32602`); `meister_project_inspect`'s definition carries `_meta.ui.resourceUri`. CSP allows no external origins and no host permissions; backing tools' text results are byte-identical with/without negotiation (proven by `tests/apps.rs`). Additive only — no tool conversion.

- `crates/meister-console`: meister's hand surface (dual-usability rewrite #2, census M4) — a console over meister's own MCP on the fleet TUI pattern: a typed facade stdio client of the same server (no forked logic, no second write path), full-screen and line modes sharing one command grammar, covering the project / cast / systems / narrative workflows and the Rung 8 release path. The hand-drive control (project create -> cast lock -> accessibility -> verified-account preflight PASS -> slipway handoff, all through the console's line mode) is recorded in the rewrite record.

- Rungs 6 and 8 landed — the last twelve catalog seams are real (dual-usability census M1, Owner-ruled 2026-12-01). Group 6: `meister_rating_record` (QA-01; ESRB/PEGI/IARC tables from each scheme's primary source, one rating per scheme, undefined descriptors refused), `meister_accessibility_check` (QA-03; WCAG 2.3.1 flash-rate limit over declared scene rates, deuteranopia palette simulation per Machado et al. 2009, subtitle contract), `meister_content_summary` (QA-02; computed from project state, declared tags contradicting the rating fail `summary_inconsistent`), and the QA-04 `release_eligible` predicate. Group 8: `meister_playtest_define` (QA-05; half validation / half adversarial by construction, `split_unbalanced`), `meister_replay_check` (QA-06; both hashes reported on divergence, `replay_missing`), `meister_defect_record` (QA-07; `state_ref` must resolve), and QA-08 screenshot specs on `meister_verdict_record` (specs must name a declared scene and one of its declared cameras). Groups 9–10: `meister_channel_list` (REL-01/02; 13 channels, the five pipeline channels verified against primary documentation 2026-12-01, the rest honestly `unverified`), `meister_account_register`/`meister_account_inspect` (REL-03; references only — a credential value is refused as `credential_value_refused`, never stored), `meister_account_verify` (REL-04; pass-entry existence probe, `verification_unsupported` where no probe exists), `meister_preflight_run` (REL-05; verified auth AND QA-04 eligibility), `meister_release_prepare` (REL-06; slipway handoff record, refuses with the preflight's reasons). Catalog honesty marker: every spec carries a `seam` flag and a seam's served definition carries `_meta: {"seam": true, "rung": N}`; the marker landed first with the twelve marked, then cleared per tool as each became real — the pinned seam set is now empty and a conformance assertion guards the wire. Suite: 365 passed / 0 failed (baseline 347 before the marker).

- Render-chunk stage contract (OpenToonz walk Item 12, Owner-ruled 2026-12-01): new `src/render.rs` contract module and `meister-render` operator CLI. A render task (`meister-render-task/1`) names a frozen artefact by SHA-256 freeze hash plus a frame range; the queue document (`meister-render-queue/1`) splits it into frame-range chunks with per-chunk status as data; a failed chunk is re-dispatchable alone, with completed chunks' recorded results immutable (proven byte-identical across a planted failure + re-dispatch in the primo trial, `docs/RENDER-CHUNKS.md`). Freeze hash verified before enqueue and before every dispatch; chunk tiling census-checked; dispatch runs one chunk as a named, guarded job under a per-chunk wall budget with a job-guards STATUS.md. No new MCP tools; the contract is the stage the future render queue formalizes around.

## 0.7.0 — 2026-11-30

- Three new VN pipelines landed on main in one day (Owner VN decisions, 2026-11-30): VN-4 Twine (new `meister-twine` CLI binary, host shell, SugarCube re-pinned 2.30.0 -> 2.37.3 as its own hashed artifact; trial title in-tree), VN-1 Dialogic-on-Godot (Dialogic 2 pinned tooling; trial title *Night Ferry*), and M2 Ren'Py (emitter `renpy-vn/1`) with the VN-2 ink-JSON interchange (emitter `ink-json/1`, tool `meister_dialogue_import_ink`; catalog 33 -> 34 tools; trial title *The Lantern Keeper*).
- Host-declaration stack A17-A20 (Owner ruling 2026-11-30 09:26 PT): host-declaration canon fact and host enum gains `fyrox` (A17), canon property inheritance (A18), the adapt-vs-host principle (A19), and the Tyrano host adoption (A20, VN-5).

## 0.6.1 — 2026-11-27

- crates.io README fix: the 0.6.0 publish's registry metadata carried the README filename instead of its content, so crates.io rendered the literal text "README.md" and the MCP Registry ownership check could not find the `mcp-name:` marker. This patch re-publishes with the README content carried correctly. No code or tool-surface change.

## 0.6.0 — 2026-11-27

- Published to crates.io as `meister` 0.6.0 and to the MCP Registry as `ai.qompass/meister` 0.6.0; server.json gains the cargo package entry (`meister` 0.6.0, stdio) and the README gains the `mcp-name: ai.qompass/meister` ownership marker.

- M2 — the Ren'Py pure-VN genre pipeline (2026-11-30,
  branch `pax/m2-renpy-vn-pipeline-20261130`): emitter
  `renpy-vn/1` (frozen dialogues -> a runnable Ren'Py
  project), emitter `ink-json/1` and the tool
  `meister_dialogue_import_ink` (the VN-2 ink-JSON
  interchange, `docs/INK-INTERCHANGE.md`). Catalog 33 -> 34
  tools. Proven by the trial title *The Lantern Keeper*
  (records/m2-renpy-vn/M2-RECORD.md). The theodolite T1
  Ren'Py stanza re-verification gate passed as the build's
  opening gate.


- `two_model` form kind renamed `adult` -> `grown` (decision D12,
  Owner-ruled 2026-11-17). No stored-record migration: no live
  store carries the kind. PATH-TO-1.0 amended in the same pass
  (SYS-11a/b Rung 5 tasks; V1-01 title of record: Time Waits:
  Gear Game) and the COMPLIANCE S3 `niflheim-floor` EFLO waiver
  recorded as granted.

## 0.5.0 — 2026-11-17

- Rung 4 — asset routing and media (branch
  `pax/rung4-assets-20261116`, stacked on the Rung 3
  branch; unmerged and unpublished — the version names
  the branch state GATE-4 verified).
- Group 7 is real. `meister_asset_intake`: one media
  artifact from the nine-kind media map, its declared
  SHA-256 verified against the bytes when provenance
  names a source path, art-tool provenance required, and
  attribution recorded as verified or unverifiable —
  marked, never repeated as fact. An asset of a locked
  character records the standing lock hash.
- `meister_asset_chain_get` judges keeper chains: a
  missing chain is the typed state absent-unverified; an
  incomplete chain is refused naming the first missing
  field (`chain_incomplete` — the rung's published gate);
  the chain's final hash must equal the asset's.
  Admission is derived from the verdict chain (a chain
  claiming admission without a standing adoption is
  `canon_unadopted`; an admitted asset without a drift
  measurement is `drift_unmeasured`); a stale character
  lock is `lock_stale`; a human-touched finish node makes
  the asset custody-frozen, and re-intake against it is
  refused with the refusal recorded verbatim. No tool
  declares a visual pass.
- `meister_asset_route` records handoffs to lumen,
  eigenstyle, bloch, and fathom (spec-only: a route
  claiming the asset itself is `fathom_asset_refused`).
  The conformance run routes every media-map format.
- The genesis defaults ledger (AST-06): a project may be
  born with the seven defaults under a block of kind born
  or adopted, confirmed as a block through
  `meister_verdict_record` and read back through
  `meister_project_inspect`; emit refuses an unconfirmed
  block (`defaults_unconfirmed`). The ledger is
  append-only — it moves only through verdicts.
- AST-07 (the lumen-lane graduation amendments) is not
  Meister code and was not done in this lane; it is
  recorded as outstanding in COMPLIANCE.md §10.
- Twenty-one of 33 tools are live; twelve seams remain.

## 0.4.0 — 2026-11-17

- Rung 3 — narrative authoring, freeze, and emit (branch
  `pax/rung3-narrative-freeze-emit-20261116`; unmerged and
  unpublished — the version names the branch state GATE-3
  verified).
- Groups 4–5 are real: `meister_dialogue_author` /
  `meister_dialogue_get` (structured dialogue: bounded
  lines, declared-flag conditions and effects, resolving
  choice targets), `meister_reaction_set` (whole-body
  reaction profiles on identity-locked cast),
  `meister_story_define` (beats and quests with resolving
  references), and the narrative half of
  `meister_level_compose` (per-chamber scene/dialogue
  composition and encounters under the descent law).
- `meister_playtest_generate`: deterministic, bounded
  traversal of a dialogue or story graph — distinct
  root-to-ending playthroughs, endings reached, and
  endings never reached by id; two runs byte-identical.
- The census judges narrative now: sanitization hits
  against a project's out-of-band denylist and cast
  differentiation collisions are counted claims, and unit
  states (ungated / gated / sealed) are counted.
- Freeze: `meister_verdict_record` (new tool) records an
  Owner ruling on a verdict pack, every subject pinned by
  record id and current canonical hash. A record standing
  adopted refuses every edit path (`frozen_record`) until
  a later verdict thaws it. Project lifecycle is derived
  at read: scaffolded / authoring / frozen_slice /
  emitted.
- Emit: `meister_emit` (new tool) emits frozen records
  under a configured emit root — `bevy-rust-content/1`
  (one generated Rust module per record) and
  `bevy-shell/1` (a fresh edition-2024 shell on the estate
  nightly pin) — with an emit manifest carrying one
  SHA-256 per file; a second identical emit is
  byte-identical, and foreign files in a target are
  refused. EMT-04 compiled a frozen slice of Niflheim
  Floor 12 both ways.
- EFLO: narrative measures 2,166 of the 2,500-token
  budget; the niflheim-floor bundle measures 2,918 (over
  by 418 now that it carries freeze and emit) — a waiver
  for the bundle is requested in COMPLIANCE.md §3 and
  stands as an Owner decision. Eighteen of 33 tools are
  live; fifteen seams remain.

## 0.3.0 — 2026-11-17

- Rung 2 — EFLO profiles, the store guarantees, and systems
  authoring (branch `pax/rung2-systems-profiles-20261116`;
  unmerged and unpublished — the version names the branch
  state GATE-2 verified).
- EFLO: surface profiles selected at launch by
  `MEISTER_PROFILE` (core, canon, systems, narrative, assets,
  qa, release, the niflheim-floor bundle, and full for audit).
  `tools/list` serves the launched profile; a call outside it
  answers `group_not_loaded` after the lane gate, naming the
  profiles that carry the tool. The agent card carries one
  invocation entry per profile. EFLO.md measures every
  profile with a real tokenizer: niflheim-floor is 2,436 of
  the 2,500-token budget; full is audit-only and over, with
  the waiver recorded in COMPLIANCE.md §3.
- Store guarantees: a cross-process advisory lock serializes
  mutations across server processes (`store_busy` after a
  10 s bound, nothing written); the census carries a state
  hash and reports staleness against a caller-presented pin
  (`census_stale`); reference integrity (`canon_orphan`) and
  per-project record-id uniqueness (`record_id_duplicate`)
  are counted census claims.
- Group 3 is real: `meister_system_define` validates flags,
  state machines, progression DAGs, economies, schedules,
  and minigames over a shared bounded graph validator;
  `meister_scene_define` and `meister_scene_validate` cover
  scene graphs; `meister_level_compose` composes levels
  structurally under the descent law (D-1659) — entry points
  and doors are first-class, stairs pair adjacent floors in
  both directions — while narrative fields refuse
  `not_implemented_until_rung3` until Rung 3. Eleven of 31
  tools are live; twenty seams remain.
- SYS-10: a 51-fixture malformed-input corpus
  (`tests/fixtures/malformed/`), every fixture refused with
  its expected typed code and the store byte-identical.
- SYS-11: Niflheim Floor 12 authored end to end through the
  tools in a throwaway store (census 14/0). Two shape gaps
  are recorded for a later rung: recommended prerequisites
  are inexpressible in a progression DAG, and level chambers
  do not reference scene records.

## 0.2.0 — 2026-11-16

- Rung 1 — Scaffolding and canon (D-1660). Groups 1–2 are real
  implementations over an on-disk record store (`src/store.rs`):
  the root is `MEISTER_PROJECTS_ROOT`, else
  `$XDG_DATA_HOME/meister/projects`, else
  `$HOME/.local/share/meister/projects`. Records are JSON,
  written atomically after full validation — a refused call
  writes nothing. Seven of 31 tools are now live (the six
  Group 1–2 tools plus `meister_lane_check`); 24 seams remain.
- Group 1: project create/inspect/list. Genre pack selected at
  birth (the thirteen categories), optional secondary packs,
  and standing canon facts carried from birth, each naming its
  source artifact and that artifact's SHA-256.
- Group 2: cast identity records encoding the estate's canon
  governance (the Light Show model): governing references named
  inside the record; `two_model` means exactly one canonical
  base and one canonical adult form, every further design
  quarantined or superseded with a reason and a ruling
  reference; media enters through a keeper chain (born
  `candidate`; `admitted` only with a recorded verdict).
  Identity locks are hard gates in the record (D-1410):
  silhouette, palette, face/body proportions, and thumbnail
  recognisability, each sourced; a conflicting relock is
  refused, an identical relock stands.
- The canon census is server-side (`meister_canon_check`): every
  claim is recomputed from its source artifact and SHA-256
  (D-713). Any unverified claim fails the census closed with
  the full census in the error body — never a bare pass, never
  absorbed.
- SHA-256 is computed in-crate (`src/hash.rs`, FIPS 180-4,
  test-vector-verified): the fleet dependency set gains nothing
  for a hash.
- Gate (verdict pack `meister-rung1-gate-20261116`): a fresh
  Niflheim project (role-playing pack, bevy) scaffolded through
  the tools; the Delver and the Oathwarden cast from their live
  scene-branch material and identity-locked; canon carrying the
  descent structure (D-1659), the background embeddedness bar
  (D-1658), and Niflheim-teaches-Rust; census 44 checked / 0
  unverified. Adversarial probes: an unrecognisable-thumbnail
  lock refused; a tampered source failed the census closed.
- EFLO: served tools/list re-measured like-for-like (compact
  tools array): 24,283 B at Rung 0 → 25,706 B at Rung 1
  (+1,423 B, +5.9%), the delta entirely Group 1–2 schema
  growth. The waiver stays open; see COMPLIANCE §3.
- Bloch promotion records for the five tools whose served
  definitions changed under `records/rung1/`
  (`meister_project_list` is unchanged byte-for-byte and has
  none, on purpose).

## 0.1.0 — 2026-11-16

- Rung 0 — Birth (plan of record: README.md, D-1603/D-1604). The
  rmcp skeleton answers discovery in the MCP modern era only
  (2026-07-28, rmcp 3.8.0 fleet pin, toolchain nightly-2026-10-30)
  with the full tool surface as typed seams: 31 tools — three per
  README tool group (groups 1–10) plus the one live tool.
- The lane gate is live from this first commit: every
  record-carrying input is an envelope (`origin_lane`,
  `content_label`, `evidence`); only qompass + sfw proceeds.
  NSFW and other-lane input is refused `lane_mismatch`,
  unclassifiable input `lane_unclassified`, both typed and before
  any mutation. `meister_lane_check` exposes the gate's verdict
  without storing anything.
- Agent card corrected to spec-valid A2A v1.0.1 the same day
  (D-1607): the MCP interface is declared as a custom-binding
  entry in `supportedInterfaces`; the removed-in-1.0
  `stateTransitionHistory` field is dropped.
- Bloch birth records for all 31 schemas under `records/birth/`
  (bloch outcome-record envelope; see records/README.md).
- Agent card at `.well-known/agent-card.json` (A2A v1.0.1 shape):
  the fleet pilot for cards as canonical capability manifests
  (D-1605). The card declares no A2A endpoint — Meister is an MCP
  server over stdio — and carries its invocation facts in the
  qompass.ai MCP-interface extension. `server.json` and the card
  agree on name/version/title; `tests/manifest_agreement.rs`
  holds that invariant.
- Repo skills under `skills/` (build-and-gate, lane-law,
  tool-surface, genre-packs); build wiring in `docs/BUILDING.md`
  and the `justfile`, including SCIP index regeneration
  (generated, never committed).
- Gates at birth: cargo test 33 passed / 0 failed (21 unit,
  10 stdio conformance, 2 manifest agreement); clippy
  `--all-targets -D warnings` clean; fmt clean. Client-tolerance
  matrix (Inspector / rose / phlow) not yet run — named as not
  run in COMPLIANCE.md, not claimed.
