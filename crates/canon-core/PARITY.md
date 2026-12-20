# canon-core — parity contract with the Canon-Lock app

The fleet core (`canon-core`, this crate) and the Canon-Lock app
(`qompassai/canon-lock`, `src/lib/canon-core.ts`) are two
implementations of ONE mechanism. A verdict must mean the same
thing in both. This file is the contract: the semantics both
implementations share, and the fixture battery both must
reproduce. **Any change to these semantics lands in both
implementations in the same act, with this battery re-run — or it
does not land.** (Placement ruling 2026-12-02 15:41 PT: mechanism
in the shared layer; the app remains the public surface.)

## Shared semantics

- **Extraction.** Pixels bucketed by `(r>>4, g>>4, b>>4)`,
  insertion-ordered, stably sorted by pixel count descending.
  Buckets are kept until the kept set has at least `max_colors`
  entries (default 6) AND covers at least 0.90 of all pixels;
  hard cap 24. A kept colour is its bucket's average RGB. Image
  format is sniffed from content, never from the file extension.
- **Palette coverage.** The fraction of the candidate's EXTRACTED
  palette mass whose colour lies within RGB distance 64 of some
  bible palette colour. (Denominator: extracted mass, not all
  pixels — the 2026-11-30 extractor fix.)
- **Palette presence** (2026-12-02 strengthening). The fraction
  of bible palette colours for which SOME candidate palette colour
  lies within RGB distance 64. Unweighted: it counts a dropped
  bible colour whatever its mass, which is exactly the absence
  mass-weighted coverage cannot see.
- **Histogram distance** (2026-12-02 strengthening). Total
  variation distance (half the L1 distance) between the
  candidate's and the REFERENCE's colour distributions over the
  extraction quantisation buckets — each palette entry's hex
  re-quantised to its bucket (exact: the hex is its bucket's
  average and lies inside the bucket's cell), fractions normalised
  by each side's extracted mass. No tolerance ball: mass that
  moved buckets counts in full. Summed over bucket keys in sorted
  order so both implementations produce the identical float.
- **Deterministic checks.** `dimensions` (pass: identical size;
  warn: aspect differs by < 0.02; fail: otherwise),
  `alpha` (pass: equal transparency presence; warn: differs),
  `palette-coverage` (pass ≥ 0.70; warn ≥ 0.45; fail < 0.45),
  `palette-presence` (pass ≥ 0.80; warn ≥ 0.55; fail < 0.55),
  `histogram-distance` (pass ≤ 0.60; warn ≤ 0.80; fail > 0.80;
  needs reference facts — in the fleet core's palette-only mode it
  is emitted at `info` as not-run, like `dimensions`/`alpha`).
- **Verdict aggregation.** Any fail → `DRIFT FLAGGED`; else any
  warn → `REVIEW`; else `ON-MODEL`. Severity: fail = high,
  warn = medium, pass = low, info = info.
- **Fleet-core extension (report-only).** When no reference image
  is supplied, `dimensions`/`alpha`/`histogram-distance` are
  emitted at `info` with detail "not run — no reference image
  available on this host", and the candidate's measured palette
  is emitted as an `info` finding. None affects the verdict. The
  app always has its reference loaded, so the extension never
  fires there.
- **Canon hash.** `canon-lock-entry/1` domain string; SHA-256
  over the newline-joined fields named in `entry_canon_hash`
  (character, keeper primary + secondary pins, bible traits,
  amendment count). Amendments chain: each records the previous
  and new canon hash; an amendment without an authorization
  (ruling) reference is refused and mutates nothing.

## Fixture battery (both implementations must reproduce)

Measured 2026-12-02: app values from the extractor-fix record of
2026-11-30 (post-fix, deployed build); core values from
`canon-lock` 0.1.0 on the same inputs.

| Case | App | Core | Verdict |
|---|---|---|---|
| Wrenna keeper vs attempt-1 bible (10 colours) | 1.0000 | 1.0000 | ON-MODEL |
| Wrenna keeper vs attempt-2 bible (6 colours) | 0.9346 | 0.9346 | ON-MODEL |
| Wrenna drifted variant vs attempt-2 bible | 0.9554 | 0.9554 | ON-MODEL (named limitation: sub-1%-mass local drift is below the mass-coverage floor) |
| Faye on-model vs FIXTURE_BIBLE | 1.0000 | 1.0000 | ON-MODEL |
| Faye drifted vs FIXTURE_BIBLE | 0.0878 | 0.0878 | DRIFT FLAGGED |
| Painterly spread control (synthetic) | pass / twin 0.33 fail | pass / twin fail | as app |

The core additionally carries the battery as unit tests
(`cargo test`): flat-on-palette identity, the painterly spread
control, amendment refusal without mutation, amendment chaining.

### Strengthened-statistic battery (2026-12-02)

Coverage / presence / histogram distance, candidate vs the named
bible with the keeper (or Faye reference) as reference. Re-measured
2026-12-02 on the strengthened builds: **bit-exact between the two
implementations on every value, and extracted palettes bit-exact
on every witness image** (12 cases).

| Case | Coverage | Presence | Histogram | Verdict |
|---|---|---|---|---|
| Wrenna keeper vs attempt-1 bible | 1.0000 | 1.0000 | 0.0000 | ON-MODEL |
| Wrenna keeper vs attempt-2 bible | 0.9346 | 1.0000 | 0.0000 | ON-MODEL |
| Wrenna drifted variant vs attempt-2 bible | 0.9554 | 1.0000 | 0.0377 | ON-MODEL (limitation persists, now quantified: the drift moves 0.0377 of bucket mass) |
| Wrenna hair-band recolour vs attempt-2 bible | 0.6318 | 0.8333 | 0.4478 | REVIEW |
| Faye reference vs FIXTURE_BIBLE | 1.0000 | 0.8333 | 0.0000 | ON-MODEL |
| Faye on-model vs FIXTURE_BIBLE | 1.0000 | 0.8333 | 0.0000 | ON-MODEL |
| Faye drifted vs FIXTURE_BIBLE | 0.0878 | 0.3333 | 0.9122 | DRIFT FLAGGED |
| Wrenna keeper vs fleet bible | 1.0000 | 1.0000 | 0.0000 | ON-MODEL |
| Wrenna channel swap vs fleet bible | 0.6335 | 0.4167 | 0.9017 | DRIFT FLAGGED |
| Wrenna hair-band recolour vs fleet bible | 0.6620 | 0.5833 | 0.4478 | REVIEW (two warns) |
| Wrenna mass-recolour plant (46.12% of pixels) vs fleet bible | 0.9237 | 1.0000 | 0.7026 | REVIEW |
| Prima keeper vs fleet bible | 1.0000 | 1.0000 | 0.0000 | ON-MODEL |
| Prima channel swap vs fleet bible | 1.0000 | 1.0000 | 0.7559 | REVIEW |

Unit controls for the new terms: core — dropped-colour presence
(coverage 1.0, presence 5/6), achromatic channel swap (coverage
pass, histogram warn-or-worse); app canon control blocks 3c/3d —
presence on-model 1.00 / dropped 0.83 / drifted 0.33 FAIL,
histogram identical 0.0000 / drifted 0.7500 WARN.

## Measured envelope — OLD statistic (fleet palettes, 2026-12-02, superseded)

Against full extracted palettes: identity 1.0 for all 20
registered keepers; a 46%-of-pixels hair-band recolour lands at
0.662 (REVIEW); a global channel swap lands 0.59–0.63 (REVIEW)
except on achromatic-dominant palettes, where it is invisible
(Prima: coverage unchanged). Against top-6 signature palettes
the same plants land in the same verdict classes. Reading:
the palette layer is a tripwire — `DRIFT FLAGGED` is a hard
stop, `REVIEW` routes to the trait legs / Owner's eye, and
`ON-MODEL` means "no gross colour departure", never "traits
verified". Strengthening the statistic (per-colour presence,
histogram distance) is a parity-pair change: it alters what a
verdict means on the public app too, so it needs an Owner
ruling and a joint landing.

## Measured envelope — strengthened statistic (2026-12-02)

Owner ruling 2026-12-02 17:03 PT commissioned the strengthening;
it landed the same day in both implementations (app commit
`5c773959` on qompassai/canon-lock main; fleet core in this
crate). Thresholds were derived from the fleet evidence BEFORE
the implementations were tuned: presence pass ≥ 0.80 because an
authored bible can list a colour the reference art never uses
(Faye's bible against her own reference: presence 0.8333 — 1.0 is
unattainable there); histogram pass ≤ 0.60 / fail > 0.80 because
legitimate same-character stills redistribute up to ~0.59 of
bucket mass (Sloane keeper chain, 11 stills vs her primary:
0.2685–0.5921) while channel swaps displace 0.7559–0.9017.

Fleet identity under the new statistic: **20/20 keepers
ON-MODEL** vs their own canon (palette-only mode; presence 1.0
and coverage 1.0 on every keeper of record). Extended sweep over
all 29 pinned keeper artefacts: 28/29 ON-MODEL — Sadie's END
frame reads presence 0.7917 (REVIEW): a different frame of the
same scene legitimately drops minor bible colours. That is the
statistic's known character, recorded, not tuned away.

Planted drift under the new statistic: the previously invisible
Prima channel swap is now SEEN — histogram 0.7559, REVIEW (warn
band, not FLAG: her mass sits near the grey axis, where a swap
displaces fewer buckets than on saturated art; Wrenna's swap at
0.9017 with presence 0.4167 is DRIFT FLAGGED). The 46% hair-band
recolour stays REVIEW but now on two corroborating warns
(coverage 0.6620 + presence 0.5833). A fresh 46.12%-of-pixels
mass-recolour plant that coverage passes at 0.9237 is caught by
the histogram term alone (0.7026, REVIEW). The sub-1%-mass
drifted Wrenna variant still passes (histogram 0.0377) — the
floor of the palette layer is now a measured number instead of
an unknown, and remains a named limitation: `ON-MODEL` still
means "no gross colour departure", never "traits verified".
