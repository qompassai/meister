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
  `d83a5c1a9d030b3f96d89d3413002d535cc683750067c69489898de0082cc758`
- the Fixture Faye exemplar registry's canon hash:
  `a505cf0d1918ee011fea576c8602de04c950703b67afcc663d0df98a030884ce`
- the palette witness numbers (on-model coverage 1.0; R/B
  channel-swapped coverage 0.1667, verdict DRIFT FLAGGED).

`demo-canon.json` in this directory is the only canon data in
this repository: a parity-fixture registry (schema
`canon-registry/1`) holding the app's Fixture Faye. Canon data
is lane-local by ruling (2026-12-02): real SFW canon entries
are authored in this lane's own registry files, never copied
from another lane's store.

Statistic version bundled: canon-core 0.1.0 — the original
palette-coverage statistic. A strengthened statistic
(per-colour presence / histogram distance) was ruled by the
Owner on 2026-12-02 and lands in the crate of record and the
app as a parity pair; this copy's parity update follows from
that lane.
