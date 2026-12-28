# persona-core

Meister's persona authoring core (VTuber grill item 5): the
`persona-emotion/1` frozen spec, the VBridger phoneme bake, and
the ARKit-52 → VBridger parameter mapper, all emitting
`estate-faceparams/1`-shaped frames.

- `data/persona-tables.json` — the phoneme poses and emotion map,
  machine-extracted from ITEM5-SPEC.json (the spec of record);
  never retyped.
- `examples/default-persona.json` — the default full
  persona-emotion/1 document (all 17 closed tags, hold 3.0 s,
  neutral `neutral`/`Talking`).
- `tests/gates.rs` — the spec's oracles as tests, half adversarial.

Mechanism source: elevenyellow/handcrafted-persona-engine
@ a709b18b. Licence evidence: no LICENSE or NOTICE file exists
anywhere in that tree (full-tree search, 2026-12-28); the take is
made under the Owner's no-licence standard (no recorded licence
treated as unrestricted use). Persona *data* is not here —
protocol and mapper only. Voice turns (SPEC §C) are not here:
meister runs no live audio path.
