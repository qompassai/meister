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
- **Deterministic checks.** `dimensions` (pass: identical size;
  warn: aspect differs by < 0.02; fail: otherwise),
  `alpha` (pass: equal transparency presence; warn: differs),
  `palette-coverage` (pass ≥ 0.70; warn ≥ 0.45; fail < 0.45).
- **Verdict aggregation.** Any fail → `DRIFT FLAGGED`; else any
  warn → `REVIEW`; else `ON-MODEL`. Severity: fail = high,
  warn = medium, pass = low, info = info.
- **Fleet-core extension (report-only).** When no reference image
  is supplied, `dimensions`/`alpha` are emitted at `info` with
  detail "not run — no reference image available on this host",
  and the candidate's measured palette is emitted as an `info`
  finding. Neither affects the verdict. The app always has its
  reference loaded, so the extension never fires there.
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

## Measured envelope (fleet palettes, 2026-12-02)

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
