# Vendored copy — schisma (GQ-08, 2026-12-19)

In-tree vendored copy of the schisma crate, per the engine-separation
doctrine (each org carries its own copy in its own tree; the
sprite-motion-core pattern). Source of record: Qompass/schisma,
`crate/` at commit `f6458f1526e314013cbe6e677f8af7e400331b76`. Payload (`Cargo.toml`, `src/`,
`tests/`) is byte-identical to the source at vendoring time —
SHA-256 manifest verified in the vendoring act (record: hatch
`~/workspace/night-20261219/sections/GQ07-10.md`). The source tree's
`Cargo.lock` and `rust-toolchain.toml` were not copied: the host
tree's lock and toolchain govern. Zero dependencies is a load-bearing
property of this crate — do not add a `[dependencies]` section to
its `Cargo.toml` without an Owner ruling. Copies in the two orgs
must stay bit-equal to each other and to the source of record;
divergence is cured by re-vendoring, not by local edits.
