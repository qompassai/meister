# style-canon/1 — SPEC (FROZEN, C-04, 2026-11-30)

> BLOCH: origin_lane=ntranch, content_label=nsfw.
> Status: **FROZEN at /1** by Commission C-04. Changes require a /2 (or a
> dated amendment record naming the field and the reason); consumers must
> refuse a document whose `format` is not exactly `style-canon/1`.

> **Landing amendment (2026-12-01, host-gap plan item M1 — a dated
> amendment record, not a spec change; no field is added, removed, or
> redefined).** This document now lives in qompassai/meister, the
> spine named as the format's home. Meister's surface of record is
> `src/style_canon.rs`: a canon rides `meister_system_define` as the
> core system kind `style_canon` (the record's `spec` is the canon
> document, validated under §5's loader law with the SC1 refusal
> codes), and the §7 compiler is the `style-canon-clip/1` emitter on
> `meister_emit` (frozen canon records in, `torogao-motion-clip/2`
> documents out). §8's "no meister code consumes it yet" is therefore
> superseded for the loader and the compiler; Meister still does not
> *evaluate* clips — evaluation remains torogao/lumen's, per §8. The
> C-04 Python implementation is carried verbatim at
> `scripts/style-canon/style_canon.py` as the reference the Rust
> surface's parity battery cross-checks against, and the C-04 gate
> corpus (the locked beat-5 canon, its evidence clip, the nine
> corrupted-canon controls, and the planted-cadence set) is the
> fixture set at `tests/fixtures/style-canon/`. Landing record:
> `records/style-canon/meister_style_canon.json`.

## 1. Purpose

`style-canon/1` is the machine-readable style artefact the animation-style
axis lacked (GAP-MATRIX Axis 6, step 4): the fields the animation-grammar
atlas already measures, carried as **loadable data** — not prose in a
brief — for lumen / torogao / meister to consume, and as the compiler
input that turns a locked style into `torogao-motion-clip/2` keys and
Hermite tangents (Axis 6, step 6). A canon is a *measurement contract
plus a performance*: what the reference's grammar measured, and the
per-channel performance terms that reproduce that grammar on a named
rig register.

Grammar transfers; characters, designs, frames and assets never do
(atlas Tier A law). A canon contains no pixels and no source assets.

## 2. Document shape (JSON, UTF-8)

Top-level fields — **all required unless marked optional; unknown
top-level fields are refused** (fail-closed, §5):

| Field | Type | Meaning |
|---|---|---|
| `format` | string | Exactly `style-canon/1`. |
| `canon_id` | string | Stable id, e.g. `beat5-11099555`. |
| `origin_lane` / `content_label` | string | Bloch labels, carried from birth. |
| `source` | object | `{kind: "atlas-clip", ref_id, atlas: "ATLAS.md path or id"}` — the measured reference this canon locks. |
| `source_hashes` | object | sha256 of every source artefact the canon was derived from (canon pin). |
| `measurement` | object | §3 — the atlas measurements, verbatim class. |
| `camera` | object | §3.2 — camera class; **never a zoom claim**. |
| `face_arc` | object \| null | §3.3 — ordered expression-coupling beats, or `null` when the atlas read is NOT READABLE. Never estimated. |
| `must_survive` | string | The one element that must survive recreation (atlas spirit-spec field). Non-empty. |
| `signature_motion` | string | Atlas spirit-spec signature-motion line. |
| `performance` | object | §4 — frames/fps + per-channel performance terms over a named rig register. |
| `classification` | object | §6 — a **proposal only**, or a disposition record. |
| `freeze` | object | `{sha256, frozen_by, date}` — sha256 over the canonical JSON of the document minus `freeze` (keys sorted, `separators=(",",":")`, UTF-8). |

## 3. Measurement fields (what the atlas measures — no more)

### 3.1 `measurement`
`duration_s`, `source_fps`, `source_frames`, `width`, `height`,
`mean_abs_diff`, `peak_diff`, `motion_centroid_mean` [x,y],
`cycle_s` (number|null), `cycle_r` (number|null).

**Cycle law (atlas §3):** a dominant cycle is reported only at
**r ≥ 0.30**. If `cycle_r < 0.30`, `cycle_s` MUST be `null`. A document
claiming a cycle below the floor is malformed (`SC1-E-CYCLE-FLOOR`).
On long-form sources the cycle is the action's bounce rate, not a file
loop; `loop` (below) is a separate, explicit claim.

### 3.2 `camera`
`{class, shift_median_px, shift_p90_px, consistency}` where `class` ∈
`static | pan | shake/handheld | slow drift / mixed` (the atlas §4
classes, verbatim). **Zoom is not measurable by the atlas method and is
never claimed**: the presence of any `zoom` key anywhere inside
`camera` is malformed (`SC1-E-ZOOM-CLAIM`). Where the numeric class and
the visual read disagree, the visual read governs and the disagreement
is recorded in the optional `visual_override` string.

### 3.3 `face_arc` (expression-coupling beats)
`{readable: true, stages: [{f_code, at_frac, aperture_band:[lo,hi],
fy_band:[lo,hi], note}]}` — stages in arc order, F-codes in the estate
FACE-STATES language (F-01..F-12), bands transcribed from the shot
plan / face-state canon, not invented by the loader. If no sampled beat
has a readable face, `face_arc` MUST be `null` (atlas §5: NOT READABLE
beats estimating). A stage carrying `estimated: true` is malformed
(`SC1-E-FACE-ESTIMATED`).

### 3.4 Hold economy (derived, recorded, not re-measured)
`measurement.hold_economy` (optional object):
`{class: "held"|"mixed"|"full-cadence", basis}` where the class is
derived at canonize time from the measured cycle + mean diff and the
basis string names the derivation. It is a recorded derivation, never
a measurement claim.

## 4. `performance` — the compilable performance

`{rig: {name, model, channels: [..register order..]}, target_fps,
frames, loop: bool, channels: { <channel>: <term> }}`

The channel set MUST cover the rig register exactly (missing or extra
channels are malformed, `SC1-E-REGISTER`). Terms are the
`atlas-spirit-spec/1` performance terms of record (BQ-6,
`atlas_convert.py` semantics, reproduced exactly):

- `const` — fixed value.
- `anchors` — `[[frame, value], …]` cosine-interpolated (before the
  first anchor → first value; after the last → last value).
- `cycles` — summed sinusoids `{amp, period (frames), phase,
  amp_progress?: [m0,m1]}`; amplitude scales linearly with beat
  progress when `amp_progress` is present.
- `base` — constant offset under cycles.
- `derived_roll` — the ganged fy driver: `roll = clamp((fy_ref −
  fy(f)) / fy_scale)` over the cosine-interpolated `fy_anchors` track,
  plus its own optional `cycles`. (Rig-mapping convention of record:
  EyeOpen IS aperture; brow negative = lowered; MouthForm negative =
  slack — the pilot's resolved conventions, BQ-6 §1.)
- `clamp` — `[lo, hi]`, applied last.

`period_frames` consistency: when `measurement.cycle_s` is non-null,
`round(cycle_s × target_fps)` must equal the performance's declared
`cycle_frames` within ±1 frame (`SC1-E-PERIOD-MISMATCH`).

## 5. Refusal behaviour — fail-closed, named errors

The loader (`style_canon.py load`) refuses malformed input by raising
`CanonError` with one of these codes; it never repairs, defaults, or
partially loads:

| Code | Condition |
|---|---|
| `SC1-E-FORMAT` | `format` ≠ `style-canon/1` |
| `SC1-E-MISSING-FIELD:<name>` | a required field is absent |
| `SC1-E-UNKNOWN-FIELD:<name>` | an unknown top-level field is present |
| `SC1-E-TYPE:<field>` | a field has the wrong JSON type |
| `SC1-E-CYCLE-FLOOR` | cycle claimed with r < 0.30, or cycle_s set while cycle_r is null |
| `SC1-E-CAMERA-CLASS` | camera class outside the atlas enum |
| `SC1-E-ZOOM-CLAIM` | a `zoom` key inside `camera` |
| `SC1-E-FACE-ESTIMATED` | a face stage marked estimated, or face_arc non-null with `readable` ≠ true |
| `SC1-E-PERIOD-MISMATCH` | declared cycle_frames disagrees with cycle_s × target_fps by > 1 frame |
| `SC1-E-REGISTER` | performance channels ≠ rig register (missing/extra named) |
| `SC1-E-MUST-SURVIVE` | `must_survive` empty |
| `SC1-E-RANGE` | frames ≤ 0, target_fps ≤ 0, or a band with lo > hi |
| `SC1-E-CLASSIFICATION-LOCKED` | classification claims `locked` without a disposition record (`disposed_by` + `date`) |
| `SC1-E-FREEZE` | freeze sha256 does not match the document |

## 6. Classification — proposal only

`classification: {status: "PROPOSED", family: <cadence-family skill
name>|null, basis: [rules fired], disposed_by: null}`.

The tool **proposes**; it never locks. A canon may carry a locked
classification only when a disposition record exists
(`status: "LOCKED", disposed_by, date, ruling`) — that act belongs to
the Owner/agent, never to the classifier. The compiler does not read
`classification` at all: classification can never silently change a
compiled clip.

## 7. Compilation to torogao-motion-clip/2

`style_canon.py compile CANON --out CLIP.json`:

- One clip channel per rig channel: `target {kind:"parameter",
  name:<channel>, property:"value"}`, scalar values.
- **Key placement (deterministic):** frames {0, frames−1} ∪ anchor
  frames ∪ anchor-segment midpoints ∪, for cycle-bearing channels, a
  grid of `max(2, round(min_period/4))` frames. Sorted, deduplicated.
- **Values** are the exact term evaluation at each key frame;
  **tangents** are the analytic-rate frame derivatives estimated by
  central difference of the term function at ±0.5 frame (forward/
  backward difference at the ends), emitted as Hermite
  `in_tangent`/`out_tangent` (frame-derivative form, per the clip/2
  evaluator of record). All keys `interp:"cubic"` except the final
  key, which is `"step"` (the corpus convention).
- Header: `format:"torogao-motion-clip/2"`, `name`, rational `rate`
  from `target_fps`, integer `range`, `loop` range iff
  `performance.loop`, `rig` = sha256 of the register JSON (a clip
  names its register by hash, per DESIGN §2.1), an `op_log` naming
  this compiler + the canon's freeze hash as provenance, and a
  `freeze` block (canonical-JSON sha256, band `tier2-1e-6`).
- **Determinism:** pure function of the canon document — no clocks in
  the artefact except the recorded freeze date string supplied by the
  caller via `--date`; twin runs on the same inputs are byte-identical.

## 8. Consumers (hand-off contract)

- **torogao / lumen:** load the compiled clip/2 with the existing
  evaluator of record (`torogao-format motion_clip_eval`); load the
  canon itself for style queries (cadence, camera, must-survive).
- **meister:** may carry a canon as a title's style record; no meister
  code consumes it yet (named in the C-04 record's hand-off).
- Any consumer that cannot honour a field must refuse by the §5 code,
  not silently drop it.
