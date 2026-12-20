# avatar-transfer-core

Clean-room re-authoring of the avatar-to-avatar data transfer
capability (Owner ruling 2026-12-19, decision-walk D13): copy a
configured avatar's transforms, component values, materials and
blendshape weights from one base onto another, reconciling the two
hierarchies by path and by unique name, and adapting animation
controllers to the target's node paths.

The behaviour is specified by `SPEC.md` in this repository — an
estate restatement derived from the recovered specification of the
original tool (decompile census: hatch
`~/workspace/gumroad-extraction-decisions-20261209/RUN2-DAYZUKE-DECOMPILE-CENSUS-20261210.md`).
The implementation was written from the spec, not ported from the
decompiled code; the original's trial/licensing machinery is
excluded by the ruling.

Engine-neutral core: an arena model of avatar hierarchies,
components, meshes, clips and controllers, plus the transfer
pipeline (`transfer()`), the humanoid-mapping autofix, and the
armature-scale diagnosis. Host integration (scene graph and asset
database bindings for torogao/lumen/ardor) is a separate, later
step.

Gate: `cargo test` — a full fixture-pair transfer with
hand-computed expectations (`tests/gate.rs`) plus focused rule
tests (`tests/rules.rs`); `cargo clippy --all-targets` clean.
Lane record: hatch `~/workspace/dayzuke-dat-adapt-20261219/RECORD.md`.
