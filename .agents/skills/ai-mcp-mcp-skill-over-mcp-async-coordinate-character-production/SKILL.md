---
name: ai-mcp-mcp-skill-over-mcp-async-coordinate-character-production
description: >-
  Coordinate a character production in meister as a four-branch graph (head, body, hair, garments) with fitting review: parallel proposals, a single writer slot claimed on submission, matched comparison evidence required, approval only through review, paired-view fit comparisons with weakest-crop and held-out marks, and a fit review that cannot approve while any Fail or NotRun stands. Use when a game character is produced across specialists or a fit must be reviewed to a standard. Trigger keywords: meister_production_create, meister_production_branch_submit, meister_production_review, meister_production_compare, meister_production_fit_review.
compatibility: Requires the meister MCP server serving the meister_production_* tools (the production graph of record is meister's src/production.rs).
metadata:
  content_label: sfw
  covers_tools:
    - meister_production_create
    - meister_production_compare
    - meister_production_fit_review
  generated_from: character-production adaptation landings, 2026-12-25
---

# Coordinate a character production (meister)

Registered skill **SK-0725** (SFW mirror, own text). The graph of record
is meister's `src/production.rs` (group 3 / systems profile; catalog
45 → 51 with this landing), an independent implementation in meister's
own idiom extending its shotplan patterns. Records persist at
`productions/<production_id>.json` under the store root.

## The production graph

Tools: `meister_production_create`, `meister_production_branch_submit`,
`meister_production_review`, `meister_production_resume`.

- Four branches — `head`, `body`, `hair`, `garments` — start
  `NotStarted`, no writer.
- Submission requires an `artefact_ref` **and** the matched
  `comparison_ref` as evidence (`comparison_required` otherwise), and
  submitting claims the single writer slot. A concurrent write is
  refused `single_writer`, naming the active writer; the refused call
  writes nothing.
- `meister_production_review` is the only route to `Approved`. Either
  decision releases the writer slot; a Reject returns the branch to
  `NotStarted`. The production is Approved when all four branches are.
- `meister_production_resume` returns the saved record exactly as it
  stands on disk.

## The fitting review instruments

Tools: `meister_production_compare`, `meister_production_fit_review`.

- A comparison records a branch's `fit_preview_ref` against its
  `review_sheet_ref`, a result (`Pass` | `Fail` | `NotRun`), an optional
  `weakest_crop` flag naming the weakest crop, and a `held_out` mark for
  a view the fitting was not tuned against. Bounded at 64 comparisons
  per production.
- A fit review runs rounds over a 6-item checklist with an evidence
  reference. The fit is `Approved` only when **all** hold: rounds ≥ 3;
  the latest checklist is all `Pass`; no recorded comparison is `Fail`
  or `NotRun`; every branch carries a comparison; a held-out view has
  passed. Every blocking item is named in the answer — checklist items
  by index, comparisons by index and branch, missing branches, the
  held-out check, the round count. A `NotRun` blocks exactly as a `Fail`
  does: unexamined is not passed.

## The consistency ladder — when references stop being enough

Identity durability has rungs: keeper reference, baseline-plus-delta
prompting, control structure, then a trained per-character model.
Two parts of this section restate standing law; the thresholds are
the addition.

**Restated law (not new):** identity is locked at intake against
the keeper record and no production step re-derives it; examination
is the fit-review machinery above, and unexamined is not passed.

**The climb thresholds (new).** Train a per-character model when
any one of these holds:

- the character is planned to recur across **200 or more** delivered
  images;
- **4 or more** distinct locked identities must share scenes on a
  continuing basis;
- one rendering style must hold across **every** subject in a
  production line.

Below all three, stay on the keeper reference with baseline-plus-
delta prompting — training below threshold buys durability the
production never spends, and an unneeded model is one more artefact
to govern. Where a style model is trained, it is a **separate**
model: one model per character, one for the style, never one
artefact carrying both.

**Composite, don't co-generate.** A scene holding 2 or more locked
identities is produced per character and composited. Co-generating
identities in one pass splits the reference budget across them and
drifts all of them at once; compositing keeps each identity on its
own full budget and makes a drift attributable to one branch.

**Identity in motion is judged by full frame sweep.** Sample the
clip at ~2 fps and check every sampled frame against the baseline
enumeration. First-frame/last-frame checks are not evidence: they
pass mid-clip drift, which is where identity actually fails.

## Key-level QA routes to the shape-key review pass

Branch fits are this skill's artefact class. A single facial
shape key is not: key-level QA runs the **fresh-context shape-key
review pass** in the lumen sprite-to-3D factory skill
(`~/workspace/custom-skills/ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d/references/SHAPEKEY-REVIEW.md` + `~/workspace/custom-skills/ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d/scripts/shapekey_review.py`
there; adopted 2026-12-27, FacialForge C2) — a fresh-context
reviewer, a protected-state guard over everything but the target
key's coordinates, three-state verdicts, at most 3 rounds with a
read-only final round, under the anatomy contract (C3) that skill
also carries. Do not substitute a fit review for it, or it for a
fit review: a production whose head branch carries new `Fac_`
keys needs both, each on its own artefact class.

## Procedure

1. Create the production; specialists propose in parallel.
2. Submit each branch with artefact + matched comparison; respect the
   writer slot — a `single_writer` refusal means wait, not retry.
3. Review each branch; only review approves.
4. Record comparisons as fit work proceeds, flagging the weakest crop
   and marking held-out views honestly.
5. Run fit reviews from round 1; expect blockers to be named. Close the
   fit only at a round ≥3 with the full condition set green.

## Limits, stated plainly

Comparisons carry references and results only — these tools perform no
image measurement, and any visual verdict remains the user's eye. The
agent card and the deployed binary are regenerated/deployed by their own
acts, not by this workflow.

## Guardrails

- Preconditions: a production exists (or is created first) with its four branches — head, body, hair, garments — and every comparison carries its reference and result.
- Forbidden: approving a fit while any comparison stands Fail or NotRun; submitting into a held writer slot (a single_writer refusal means wait, not retry); co-generating two identities in one pass — multi-character scenes are produced per character and composited; substituting a fit review for the shape-key review pass, or it for a fit review.
- Stop conditions: any branch comparison is Fail or NotRun, rounds < 3, or no held-out view has passed — approval stops; the blocking comparison is named by index and branch and fit_status stays NotRun until a real result replaces it.
- Owner-escalation acts: any visual verdict is the Owner's eye; comparisons carry references and results only and perform no image measurement.

## Outputs

- Artefacts: the production graph state: branch submissions, review decisions, paired-view fit comparisons with weakest-crop and held-out marks, and the fit-review verdict.
- Homes: the meister production store, read back through the meister_production_* tools; this skill writes nothing of its own.
- Formats: the meister production tools' own result shapes, with comparison indices, branches and statuses quoted exactly as returned.
- Verification: approval is mechanical: rounds >= 3, an all-Pass checklist, no Fail/NotRun comparison, a comparison on every branch, and a held-out pass — all read back from the graph.
- Failure output: the blocking state named by index and branch (Fail / NotRun / missing held-out); no approval is issued on an incomplete graph.
