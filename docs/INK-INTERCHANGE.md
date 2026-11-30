# ink-JSON interchange — profile `meister-ink-json/1`

VN-2, ruled 2026-11-30 (Matt): meister story data has an
ink-JSON interchange — an emitter/reader pair under this spec —
so branching narrative can move between estate tools and
outside ink tooling without canon ever living in `.ink`.
Implemented in `src/ink.rs`; emitted by `meister_emit` with
emitter `ink-json/1`; read back by `meister_dialogue_import_ink`.

## The canon rule

Meister records are canon. An interchange document is a
transport: it is produced from frozen records and consumed
through the same validation as hand authoring
(`meister_dialogue_author`'s rules — speakers resolve to cast,
flags are declared, choice targets resolve). Nothing about a
project's state is ever read *from* an interchange document
except the dialogue lines it carries.

## Document shape

```json
{
  "inkVersion": 21,
  "format": "meister-ink-json/1",
  "root": {
    "knots": {
      "<dialogue_id>": [ <item>, ... ]
    }
  },
  "variables": {
    "<flag_id>": { "type": "bool|int", "initial": <scalar> }
  },
  "listDefs": {}
}
```

The shape is modelled on ink's compiled JSON — a versioned
root, one knot per dialogue, diverts for choices, variables
for story flags. `variables` carries every flag the document's
knots name in conditions or effects, with its declared type
and initial value from the project's `flags` systems; it is
descriptive (import validates flags against the receiving
project's own declarations, never against this map).

## Items

One item per dialogue line:

```json
{ "kind": "say", "id": "<line_id>", "speaker": "<cast_id>",
  "text": "...",
  "choices":     [ { "label": "...", "target": "<line_id>" } ],
  "conditions":  [ { "flag": "<flag_id>", "equals": <scalar> } ],
  "effects":     [ { "flag": "<flag_id>", "set": <scalar> } ],
  "prerequisites": [ "<line_id>" ] }
```

Only `kind`, `id`, `speaker`, and `text` are required; the
optional fields appear exactly when the authored line carries
them. The mapping is deliberately near-isomorphic — the item
is the line verbatim plus `kind` — so a round trip
dialogue → ink-JSON → dialogue reproduces the authored lines
exactly, field for field. That equality is the interchange's
standing gate (unit tests in `src/ink.rs` and `src/store.rs`,
plus the M2 trial's cross-project round trip).

Divert scope in v1: a choice target names a line of the same
knot (the same dialogue), matching the dialogue record's own
rule. Cross-dialogue diverts are a future profile revision,
not a silent extension.

## Refusals

The reader refuses by name, never by dropping data:

| Code | Meaning |
|---|---|
| `ink_format_unsupported` | `format` is not `meister-ink-json/1`, or `inkVersion` is not 21 |
| `ink_invalid` | Structural breakage: no knots object, a non-object item, a `say` item missing `id`/`speaker`/`text` |
| `ink_item_unsupported` | An item `kind` outside the profile |
| `ink_dangling_divert` | A choice target that is not a line of its knot |
| `ink_knot_unknown` | Import asked for a knot the document does not hold |

Import-side, authoring validation then applies unchanged
(`speaker_unknown`, `flag_undeclared`, `graph_dangling_ref`,
bounds) — an imported dialogue is an authored dialogue.

## UNVERIFIED

Byte-level acceptance of this profile by inkle's own tooling
(inklecate, Inky) is **UNVERIFIED**. The profile borrows ink's
vocabulary and versioning, but no inklecate pass has been run
against it; that settles at the first real exchange with
outside ink tooling, and the `format` string is the migration
handle when it does. Until then the honest claim is: the
estate's own emitter/reader pair round-trips losslessly under
mechanical gate, in a shape designed to make an
inklecate-conformance pass a translation rather than a
redesign.
