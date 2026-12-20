# physics-core

Estate shared-core physics layer over rapier3d 0.36.
**Mechanism only** — this crate contains no game content and no
engine dependency. Bundled whole into torogao and lumen
independently (canon-core pattern); neither engine is a dependency
of this crate or of the other. Consumers supply their own adapter
(e.g. an ECS adapter mapping entities to stable ids).

## Contract

- `rapier3d = =0.36.1`, default features off, features
  `[std, dim3, f32, enhanced-determinism]` — enhanced determinism
  is a contract term, not an option.
- Canonical insertion order by stable entity id: spawns, joints,
  and despawns are queued (`queue_spawn` / `queue_joint` /
  `queue_despawn`) and applied by `flush()` in sorted stable-id
  order (despawns, then bodies, then joints), so the world state
  is independent of the caller's arrival order. Duplicate live-id
  spawns are dropped and counted, never an update channel.
- `step()` flushes and advances one fixed 1/60 step; no variable
  timestep is exposed.
- Readback by id: `body_state(id)`, `collect_state()`, and
  `state_hash()` (FNV-1a over the collected state) for
  determinism checks; diagnostics via `insertion_order()`,
  `dropped_spawns()`, `dropped_joints()`.

## Provenance

Built and battery-verified in the Rapier integration-layer lane
(2026-12-06): canonical/ordered and canonical/scrambled runs
bit-identical across repeats and across hosts, ordering-off and
perturbation controls tripped as designed. Landed here under
decision 43 (Owner ruling, 2026-12-06) on branch
`pax/physics-core-20261206`; crate sources carried byte-identical
from the lane seat (see `rapier-spike-20261206/INTEGRATION-LAYER.md`
in the Pax workspace records). The f64 variant is unbuilt — only
if a consumer needs it.
