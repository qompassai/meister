# scripts/style-canon/

`style_canon.py` is the originals-audit C-04 (2026-11-30) reference
implementation of style-canon/1 — loader, classifier (proposal
only), grammar→clip compiler, clip evaluator, canonizer — carried
verbatim from the commission folder when the format landed in
Meister (host-gap plan item M1, 2026-12-01).

It is **not** the landed surface. The surface of record is Rust:
`src/style_canon.rs`, reached through `meister_system_define`
(kind `style_canon`) and the `style-canon-clip/1` emitter on
`meister_emit`. This script is kept for two named purposes:

- the parity battery's cross-check: the Rust compiler's output is
  compared channel-by-channel, key-by-key against this compiler's
  evidence clip (`tests/fixtures/style-canon/clip-beat5.json`,
  file sha256 `101248d8625fee…`, clip freeze `cc2853798692…`);
- the subcommands the spine surface deliberately does not grow:
  `canonize` (atlas sources → canon) and `propose` (classification
  proposals) are authoring-side acts, and `evaluate` / `autocorr`
  are the round-trip measurement instruments of the C-04 gate.
  Classification stays a proposal everywhere: locking is an
  Owner/agent disposition act, never a tool's.

The format document is `docs/STYLE-CANON-1.md` (frozen at /1).
