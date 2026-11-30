# M2 — the Ren'Py pure-VN genre pipeline: build + trial record

Commission: Matt, 2026-11-30 (VN walk VN-2 + the build-ahead
doctrine) — build the meister Ren'Py VN pipeline (adaptation
plan item M2) now, with the theodolite T1 stanza
re-verification as its opening gate and the VN-2 ink-JSON
interchange built as part of it, proven by a trial title.
Branch `pax/m2-renpy-vn-pipeline-20261130`, local commits only.
(Worktree note: the VN-4 Twine lane's commit `d983e9d` landed
on this branch mid-session from the shared primo worktree; it
touches none of M2's files, the full suite passes on the
combined tree, and the M2 commit stacks on top of it.)

Bloch: `origin_lane: qompassai · content_label: sfw mechanism`
throughout; the trial title is original SFW content written
for this gate.

## 1. Opening gate — T1 (theodolite Ren'Py stanza re-verification)

The pre-existing `renpy-language-server` stanza (landed
2026-11-09, B8) re-verified under the cured protocol against
the **live** bridge config (`~/.local/share/theodolite/bridge.toml`,
sha256 `5d82c40d…`, byte-identical to the repo fixture) with the
programme's own gate driver (`gate.py` sha256 `3ebd81cb…`):

- baseline (clean `.rpy`): **0** diagnostics
- planted control (jump to an undefined label): **1** —
  `renpy-language-server.unknown-label`, "Unknown label
  'nowhere_label'."
- clean control: **0**
- fresh-file trigger (indentation defect): **1** —
  `renpy-language-server.indentation`, "Indentation is 2
  spaces, expected 4."
- pin readback: actual == expected == `renpy-language-server
  0.2.1`, alive; bridge-reported config hash == live file hash.

**GATE PASS** (log: primo
`~/.local/share/pax/m2-renpy-20261130/t1-gate.log`).

Claim scope, established by a raw-LSP probe before the gate
(probe + results in the same lane dir): this server's
diagnostics are the *semantic* classes — unknown label,
indentation, and kin. Pure syntax breakage (unterminated
string, unclosed parenthesis, malformed `$` python, duplicate
label) publishes **nothing**; the first gate attempt used
exactly those shapes and correctly failed its controls. The
stanza's evidence is therefore: navigation/semantic checking
serves through the bridge; syntax checking does not ride this
route — Ren'Py's own `lint` (used in §3) is the syntax gate.
No theodolite change was needed or made; the stanza stands as
landed.

Ren'Py SDK state on primo: the system package
(`/usr/bin/renpy`, 8.6.1.26111705+unofficial) serves lint and
compile; distribution needs the official SDK (see §3).

## 2. What was built

**Emitter `renpy-vn/1`** (`meister_emit`): frozen dialogue
records → a runnable Ren'Py project.

- `game/script.rpy` — one label per line
  (`<dialogue>_<line>`, ids sanitised to Ren'Py identifiers,
  collisions refused as `label_collision`), explicit jumps
  everywhere (no fallthrough ambiguity), `menu:` for choices,
  conditions as `if <flag> == <value>:` guards, effects as
  `$ <flag> = <value>`, story flags as `default`s taken from
  the project's `flags` systems (undeclared flag at emit time
  refuses as `flag_undeclared`; Python-name collisions refuse
  as `flag_name_collision`). Dialogues play in dialogue-id
  order; the last line of the last dialogue jumps to
  `meister_end`, which returns. Text is escaped for Ren'Py
  (`"`, `\`, and the text-tag openers `[`/`{` doubled).
- `game/characters.rpy` — one `Character` per speaker, display
  name from the cast record's canon identity.
- `game/options.rpy` — `config.name` from the project record,
  `config.version`, `build.name`.
- Non-dialogue subjects refuse as `subject_kind`; the existing
  emit law (frozen-only, emit-root confinement, manifest with
  per-file SHA-256, byte-identical re-emission) applies
  unchanged.

**Emitter `ink-json/1` + tool `meister_dialogue_import_ink`**
(VN-2): the interchange pair under `docs/INK-INTERCHANGE.md`
(profile `meister-ink-json/1`, `src/ink.rs`). Export renders
one `story.ink.json` from frozen dialogues; import authors the
named knot into a project through `meister_dialogue_author`'s
own validation. Round-trip law: dialogue → ink-JSON →
dialogue reproduces the authored lines field-for-field.

**Surface counts**: catalog 33 → 34 tools; narrative profile
11 → 12; `niflheim-floor` 15 → 16. Plan-of-record assertions
updated in `src/catalog.rs`, `tests/conformance.rs`,
`tests/eflo_measure.rs` in the same change. EFLO: the `full`
profile now measures 29,278 bytes / ≈6,596 tokens — still over
the fleet budget under the standing waiver posture (COMPLIANCE
§3); the new tool's description is written tight for that
reason.

**Gates**: `cargo test` **243 passed / 0 failed** across all
suites (+10 new tests: 4 ink unit tests, 6 store tests;
catalog/conformance/eflo plan-of-record expectations updated
in the same change); clippy
`--all-targets` clean; `cargo fmt --check` clean. New tests
include the planted controls the verifier clause requires:
non-dialogue subject refusal, dangling-divert refusal on
import, foreign-format refusal, unknown item-kind refusal,
emit-twice byte-identity.

## 3. Trial title — *The Lantern Keeper*

A small original SFW VN (two cast, two dialogues, five + two
lines, one two-way branch, one flag-gated line, two story
flags — one bool, one int) built end-to-end through the real
MCP surface by a driver script (primo
`~/.local/share/pax/m2-renpy-20261130/trial_driver.py`):
project create (engine `renpy`, pack `narrative`) → cast add
×2 → flags system → dialogue author ×2 → verdict adopt
(hash-pinned subjects) → `renpy-vn/1` emit → `ink-json/1`
emit → import of both knots into a second project →
`dialogue_get` comparison: **lines identical, both dialogues**.

Emission hashes: `script.rpy` sha256 `82d57a1f…`,
`characters.rpy` `b7596794…`, `options.rpy` `061368a5…`,
`story.ink.json` `6731b069…`.

Build route (the pipeline's export leg):

1. `renpy . lint` (system SDK 8.6.1): **clean** — 7 dialogue
   blocks, 1 menu, 0 images, 0 screens, no errors. (Noise in
   the log is the Arch package failing to cache its own
   library `.rpyc` under `/usr/lib`; it does not touch the
   project and lint completes.)
2. `renpy . compile`: all three `.rpyc` produced.
3. `distribute` with the system package **fails for every
   package**: the distributor unconditionally adds the
   mac-universal binary (`distribute.rpy` `add_python()`),
   and the Arch package ships only `lib/py3-linux-x86_64`.
   Recorded as an SDK-packaging limitation, not a project
   defect.
4. `distribute` with the official SDK **8.6.2.26112614** (the
   estate's pin-study SDK, copied into the lane dir):
   **all five packages built** — pc.zip `32cc25e6…`,
   linux.tar.bz2 `39c085ed…`, mac.zip `d3be0534…`, win.zip
   `c514f7d5…`, market.zip `6fa3242d…`.
5. The Linux distribution **runs**: extracted and launched
   under Xvfb; screenshots verify rendering —
   `shot-menu.png` `3755627c…` (Mara's opening line),
   `shot-b.png` `21d5a055…` (Theo's line), `shot-c.png`
   `045773b7…` (the branch menu: "Ask about the lamp / Ask
   about the keeper"). Frame class: **finished** (the actual
   distributed build, at viewing size).

Slipway handoff shape: meister's release group hands channel
artifacts to slipway unchanged — a VN title's artifact set is
the distribution packages above (desktop) plus, for Android,
a RAPT build. **UNVERIFIED, carried from the plan**: Ren'Py
titles' F-Droid route and the S3 RAPT slipway profile are not
established by this lane; they settle at the first store-bound
title's gate, exactly as plan §8/§12 already record. This
lane's build/export proof is desktop-complete.

## 4. Trial verdict — what the pipeline did well, what fought
## back, what to improve / add / relegate

**Did well**

- The spine held: structured authoring validation caught
  nothing in the trial because the driver wrote valid data —
  but the *shape* (speakers resolve to cast, flags declared
  before use, choice targets resolve at author time) meant
  the emitted script needed no repair pass at all. Lint was
  clean on the first emission.
- Freeze-then-emit with hash-pinned verdict subjects made the
  trial reproducible: same records, byte-identical project.
- The ink round trip across projects was lossless on the
  first attempt, including choices, conditions, and effects.

**Fought back**

- Choice branches **reconverge by authored order**: after a
  branch target line, flow continues to the next authored
  line. In the trial this read naturally; in a longer work an
  author will want a line to *end* a dialogue or jump
  explicitly. (Improvement 1.)
- The emitter sequences dialogues by id — there is no
  story-level ordering/flow surface yet (story records exist
  but the emitter does not consume them). A multi-scene title
  would feel this immediately. (Improvement 2.)
- No staging surface: no backgrounds, sprites, music, or
  scene directives exist in the dialogue record shape, so the
  trial renders on Ren'Py's black default. The pipeline is
  honestly text-complete and presentation-empty.
  (Improvement 3 — the big one for title quality.)
- Distribution depends on which SDK is installed: the system
  package cannot distribute at all (§3.3). The pipeline's
  build record should pin the official SDK as *the* build
  SDK. (Improvement 4 — process, applied in this record.)
- `trust` (int flag) is set by effects but never read by any
  condition in the trial — the pipeline has no coverage
  report that would flag a write-only flag. (Improvement 5.)

**Improve / add / relegate**

1. *Improve*: a line-level flow override (`next` naming a line
   or `end`) in the dialogue shape + emitter, so branches can
   diverge without reconverging.
2. *Add*: story-record consumption — the emitter takes a
   frozen story arc and sequences its dialogues by beat order,
   with beat choices becoming inter-dialogue jumps.
3. *Add*: a staging vocabulary (background/sprite/music cues
   on lines, resolved through group-7 asset records) — the
   difference between a text skeleton and a title. Sequence
   after Improvement 2; needs its own design pass.
4. *Add*: a `renpy` build profile note for slipway (S3's
   Ren'Py leg): official SDK pin, lint → compile → distribute
   as the gate sequence, RAPT + F-Droid evidence as the
   profile's first-title gate.
5. *Add*: a flag-coverage readout (declared / read / written /
   write-only) in the playtest generator's remit.
6. *Relegate*: nothing in M2 earns relegation yet. The
   candidate to watch is `ink-json/1` as an *emitter* (vs a
   plain export verb): it rides the freeze law, which is the
   right default, but if interchange documents are ever wanted
   for unfrozen drafts, the emitter is the wrong home and a
   draft export should be added instead of loosening emit.

## 5. Hand-off checklist

Assets/portraits/backdrops/clips/audio that must land with
this feature: **none** — M2 is engine-side machinery; the
trial title is deliberately asset-free (its cast reference
files are text fixtures in the lane dir, not shipped art).
What landed: the two emitters, the import tool, the spec,
this record, and the trial evidence tree (primo
`~/.local/share/pax/m2-renpy-20261130/` — gate log, drivers,
trial store, emissions, screenshots; the Linux distribution
tarball is kept, the other four packages are regenerable and
were removed with the lane's SDK copy at close-out; all five
hashes are recorded in §3).
