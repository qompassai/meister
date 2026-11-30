# Meister Godot-VN pipeline — Dialogic 2 on Godot

**Status:** BUILT (trial-proven). Commissioned by the VN-1 ruling
(2026-11-30, Matt) as amended the same morning — meister works with
Godot and its tooling for VN production, built ahead of a title under
the build-ahead doctrine and proven by a trial title. Source review:
`~/workspace/vn-methods-review-20261130/REVIEW.md` §4.3/§6 (VN-1).
Host posture: slipway profile `profiles/godot.md` (Godot 4.7.2,
templates installed). **Bloch:** SFW mechanism.

## Shape

The pipeline is the second meister VN pipeline (Ren'Py/M2 is first).
It is VN-scoped: it amends the M3 "no Godot pipeline" posture for VN
titles only. A Godot-VN title still bypasses the shared animation
core and carries a `core_waiver` in its host declaration, per the
slipway Godot profile.

```
canon story data (meister)
      │  emission (per title; hand-authoring in the Dialogic
      │  editor is NOT canon — same rule as Ren'Py)
      ▼
title repo:  timelines/*.dtl   characters/*.dch   project.godot
      │  scripts/godot-vn/validate.sh   (gate)
      │  scripts/godot-vn/export.sh     (slipway Godot route)
      ▼
Linux / Android export
```

## The pin

Dialogic is self-described **Alpha**; code may change at any release.
It is therefore pinned per the estate's pin discipline, never floated:

- **Dialogic 2.0-alpha-20** (2026-07-21), commit
  `e301e1bb5e62e6de22c6b7748c4372d0570bb4a7`, release-zip sha256 in
  `scripts/godot-vn/dialogic-pin.env`. Alpha-20 is the release that
  fixes Godot 4.7 breakage; its `plugin.cfg` states the floor
  **Godot 4.5+** (4.6+ recommended). Estate Godot 4.7.2 satisfies it.
- `install-dialogic.sh` fetches the zip once into the pin cache
  (`~/.local/share/pax/dialogic-pins/`), verifies sha256 on every
  install, and copies `addons/dialogic` into the title project. The
  addon is never vendored into a title repo.
- A pin bump is a pipeline event: re-run the full gate on the trial
  title and record the outcome before any title follows.

## Story data shape

- **Timelines are `.dtl` text** — one event per line, indentation
  (one inferred unit per file) carries branch structure. Text events
  are `Name: text` or `Name (portrait): text`; choices are `- text`
  lines whose indented block is the branch; flow is `label name` /
  `jump label` / `jump timeline/label`. This is the emission target
  for canon story data and the form meister authors directly for
  trial-scale work.
- **Characters are `.dch`** — Godot text-serialized
  `DialogicCharacter` resources (JSON-dialect with `Color(...)` /
  `Vector2(...)` literals). Identifier = file stem unless overridden;
  speakers in `.dtl` resolve by identifier or display name.
- **Registration is data, not magic:** Dialogic resolves identifiers
  at runtime from `dialogic/directories/{dch,dtl}_directory` project
  settings, which are written **only by the editor** (the runtime
  never rescans). A project that was never editor-imported therefore
  exports broken. The pipeline's import step exists for this reason,
  and the validator checks registration explicitly.

## Tooling (`scripts/godot-vn/`)

| Tool | Job |
|---|---|
| `install-dialogic.sh` | Fetch + hash-verify + install the pinned addon into a project. |
| `validate.sh` | The gate: headless editor import → static layer → engine layer. |
| `validate.py` | Static layer (stdlib Python): project wiring, `.dch` shape, `.dtl` indentation/labels/jumps/speakers, directory registration. This layer is the authority for unknown speakers — Dialogic auto-creates them at runtime. |
| `probe_validate.gd` | Engine layer: loads every `.dtl`/`.dch` through Dialogic's own format loaders in game mode (no editor, no rescan) and resolves each identifier the way `Dialogic.start()` will. |
| `export.sh` | Slipway Godot route: headless import + `--export-release <preset>`. Android proof builds use a build-local debug keystore; release signing stays with the estate ceremony / `slipway_sign`. |

## Trial title

`examples/godot-vn/night-ferry/` — *Night Ferry*, an original SFW
micro-VN: two characters (Mara, Tomo), two timelines (`intro`,
`fog`), one choice branching to a same-timeline label and to a label
in the second timeline, both branches merging. Its `probe/probe.gd`
autoload is the verification harness: inert unless launched with
`--trial-probe`, it self-plays the export, logs every event, and
quits 0 on timeline end. The trial report (friction, verdicts,
improve/add/relegate) lives in the VN review dir:
`~/workspace/vn-methods-review-20261130/TRIAL-REPORT.md`.

## Follow-ons named, not built

- Promoting validation/export to meister MCP tools (the scripts are
  the contract; the MCP surface is a separate commission).
- Canon → `.dtl` emission from meister story data (rides M2's
  story-data schema and the VN-2 ink-JSON interchange).
- Portrait staging in the trial (characters currently join without
  portrait art; the layout's default portrait stands in).
