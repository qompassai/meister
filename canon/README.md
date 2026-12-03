# Canon-Lock bundled copy — SFW side

`crates/canon-core/` is a bundled, byte-identical copy of the
Canon-Lock fleet core (mechanism only — this crate contains no
character content), prepared as the SFW bundle in
`canon-lock-fleet-20261202/sfw-bundle/` and landed 2026-12-02
under the Owner's ruling of the same day. Consumption follows
the estate's bundled-copy discipline (the cinematic-core
pattern): the copy is vendored whole and never edited in place.
Semantic changes land in the crate of record and in the
Canon-Lock app in the same act — the parity contract is
`crates/canon-core/PARITY.md` — and this copy is then
re-vendored with its pins updated.

Parity gates live in `tests/canon_parity.rs` and pin:

- the vendored crate's tree hash (PINS method):
  `e64fa2bd4a678728ff66015af88607331c945ac984486c3a30ad5e510d1bd154`
- the Fixture Faye exemplar registry's canon hash:
  `a505cf0d1918ee011fea576c8602de04c950703b67afcc663d0df98a030884ce`
- the palette witness numbers (on-model coverage 1.0; R/B
  channel-swapped coverage 0.1667, verdict DRIFT FLAGGED) and
  the strengthened-term witnesses (swapped presence 0.1667,
  swapped histogram distance 1.0; dropped-colour presence
  0.8333 at coverage 1.0; achromatic channel swap — coverage
  0.9 pass, presence 0.75 warn, histogram 0.65 warn, verdict
  REVIEW).

`demo-canon.json` in this directory is the only canon data in
this repository: a parity-fixture registry (schema
`canon-registry/1`) holding the app's Fixture Faye. Canon data
is lane-local by ruling (2026-12-02): real SFW canon entries
are authored in this lane's own registry files, never copied
from another lane's store.

Statistic version bundled: canon-core 0.1.0 — the strengthened
statistic (palette coverage + per-colour palette presence +
histogram distance). The strengthened statistic was ruled by
the Owner on 2026-12-02, landed in the crate of record and the
app as a parity pair the same day, and this copy was brought
to parity in the follow-on parity update (2026-12-02),
superseding the original landing's coverage-only copy (tree
hash `d83a5c1a…`).
