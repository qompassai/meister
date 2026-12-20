# tables-core — meister's data-table layer

Typed static game-data tables for Meister: schema-typed sheets
in one diffable JSON document (`meister-tables/1`), references
between sheets checked for integrity, and a deterministic export
(`meister-tables-export/1`) that game code consumes.

Clean-room shape after CastleDB (ISC, `ncannasse/castle` —
licence confirmed from the repository's own LICENSE detection,
2026-12-06): the *shape* — typed sheets, cross-sheet references,
one git-diffable text document, an editor surface and a code
surface — is taken; no CastleDB code, assets, or file format are
used. The document grammar is estate-authored (see `src/lib.rs`).

Dual usability, per the estate doctrine:

- **By hand:** the document is plain JSON with sorted keys; a
  human edits sheets and rows in any text editor (a sheet-grid UI
  is a future surface over the same document, not a new format).
- **Through code:** the `tables-core` CLI (`validate`, `export`,
  `consume`) and the library API drive the same document to
  surgical precision — validation is total (every violation is
  reported with a stable typed code), and the export is canonical:
  sheets keyed by name, rows sorted by id, keys sorted,
  byte-identical across runs and across source row order.

Meister serves this layer over MCP as `meister_tables_define`,
`meister_tables_validate`, and `meister_tables_export` (Group 3,
systems profile); the store validates at define time, so a
dangling reference or a type violation can never enter a project.

MECHANISM ONLY — this crate contains no game content. The one
worked example (`examples/trial-tables.json`, a five-row
items/enemies pair for a trial title) is a fixture, not canon.
