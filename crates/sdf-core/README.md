# sdf-core

Exact analytic SDF/CSG kernel.
**Mechanism only** — this crate contains no game content and no
engine dependency. Zero external dependencies (std only).

Landed under the own-SDF-tooling commission (2026-12-05) by Owner
ruling: "Land sdf-core as a shared-core crate (meister-hosted, like
canon-core)". Commission record:
`own-sdf-tooling-20261205/` (PART-A-SPIKE.md, PART-A-PLAN.md,
T1–T6 reports). The `.mcsg` importer is donor-interchange only:
nothing modelled under MagicaCSG's noncommercial demo licence
ships, regardless of what reads the file.

## Model

- **Spec documents** — a JSON tree of exact primitives (sphere,
  box, rounded box, capsule, capped cylinder, torus, plane),
  transforms (translate / rotate / uniform scale / mirror), CSG
  and polynomial smooth blends with material propagation,
  tapered polyline and Bézier strokes, revolve, domain
  repetition, and finite arrays.
- **Freeze hash** — SHA-256 over the canonical serialization of
  the spec. A spec's hash is its identity; the T1 regression pins
  the strokes-spec hash (`76738d09…ab42cd`) across all changes.
- **Mesher** — surface nets: welded, manifold output with
  gradient normals and world-space box-projection UVs (no
  authored-UV claim).

## Surfaces (dual-usability)

- Library: `eval` / `gradient` / `normal`, `mesh`, the spec,
  census, GLB, PNG and render modules, and the `.mcsg` mapping
  (`parse_document` / `map_document`). Unmapped donor strokes are
  reported with a named reason, never silently dropped.
- CLI (identical results): `sdf-core hash <spec.json>`,
  `sdf-core eval <spec.json> <x> <y> <z>`,
  `sdf-core mesh <spec.json> [flags]` (one-line census),
  `sdf-core export <spec.json> <out.glb>`,
  `sdf-core import-mcsg <file.mcsg> <out.spec.json>`,
  `sdf-core render <spec.json> <out.png> [flags]`.

## Consumption

Bundled whole into torogao and lumen independently (the canon-core
bundled-copy pattern): the copy is vendored, never edited in place;
semantic changes land here, in the crate of record, and copies are
re-vendored. Neither engine is a dependency of this crate or of the
other.
