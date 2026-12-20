# selftest-core

Game self-test protocol + mechanics-declaration contract.
**Mechanism only** — this crate contains no game content and no
engine dependency.

Landed under the craft-anything adoption programme, item 4
(2026-12-05), from plan rows 7–8
(`craft-anything-review-20261205/PLAN.md`). It implements the
protocol/contract artefacts only; it does **not** implement the
Check stage (fathom-side, held for the Owner's charter ruling,
adoption item 3 §6). A later Check stage consumes the two formats
below as inputs beside fixture runs.

## Formats

- **`mechanics.json` — format `mechanics/1`.** Written by the
  builder. Each declared mechanic names how it is evidenced; a
  mechanic is measured by the self-test only when it names a
  `self_test_check` id.
- **`self-test.json` — format `self-test/1`.** Emitted by the built
  game run with `--self-test`. Carries raw evidence (player
  start/end/distance, actions performed, HUD drawn + elements) plus
  per-check claims. The validator recomputes movement from the raw
  evidence; a claim the evidence contradicts is Failed.
- **Report — format `selftest-report/1`.** Itemized per-obligation
  and per-mechanic outcomes (`DISCHARGED` / `FAILED` / `OPEN`).
  Never a likeness scalar, never a percentage. An unmeasured
  declared mechanic stays `OPEN` mechanically — fail-closed.

## Surfaces (dual-usability)

- Library: `parse_mechanics`, `parse_self_test`, `validate`,
  `validate_self_test`, `render_text`.
- CLI (identical verdicts): `selftest-core validate --mechanics M
  --self-test S [--json]`, `selftest-core check-selftest
  --self-test S [--json]`, `selftest-core formats`.
  Exit 0 = complete, 1 = open/failed items remain, 2 = parse error.

## Reference producer

`examples/fixture_game.rs` is a minimal game implementing the
producer end (`--self-test`, `--write-mechanics`). Its
`--broken-movement` flag is the planted control: movement disabled,
validator must flag it.

## Consumption

Bundled whole into torogao and lumen independently (the canon-core
bundled-copy pattern): the copy is vendored, never edited in place;
semantic changes land here, in the crate of record, and copies are
re-vendored. Neither engine is a dependency of this crate or of the
other.
