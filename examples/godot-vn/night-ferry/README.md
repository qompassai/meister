# Night Ferry — Dialogic pipeline trial title

An original SFW micro visual novel built to prove the meister
Dialogic-on-Godot VN pipeline end to end (see
`docs/GODOT-VN-PIPELINE.md`). Mara, keeper of the night ferry, and
Tomo, a passenger who missed the last train, wait out the fog: two
timelines, one choice, two branch routes that merge.

Layout:

- `timelines/intro.dtl`, `timelines/fog.dtl` — story text (canon).
- `characters/Mara.dch`, `characters/Tomo.dch` — characters.
- `main.gd` — calls `Dialogic.start("intro")`; Dialogic adds its
  default VN layout.
- `probe/probe.gd` — verification autoload; inert unless the game is
  launched with `--trial-probe` (then it self-plays, logs events,
  `--probe-choice=N` picks the branch, `--probe-shot=path` saves one
  screenshot, exit 0 on timeline end).
- `export_presets.cfg` — `Linux` and `Android` presets.
- No `addons/` in the repo copy: install the pinned Dialogic with
  `scripts/godot-vn/install-dialogic.sh`.
