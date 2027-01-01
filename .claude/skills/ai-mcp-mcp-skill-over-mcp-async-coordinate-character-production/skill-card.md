# Skill Card: ai-mcp-mcp-skill-over-mcp-async-coordinate-character-production

## Description: Character-production coordination and fitting review for meister productions

This skill is ready for use within the user's project.

## Owner — the user

### License/Terms of Use: Apache-2.0

## Use Case: Run a four-branch character production with a single-writer slot, evidence-bound submission, review-only approval, and a fit review that cannot approve over a Fail or NotRun.

## Requirements / Dependencies:

- The landed tools named in SKILL.md, at the versions recorded in references/tools-and-gates.md
- Caller-supplied reference material (meshes, drawing sets, pattern specs) — never fabricated

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** An unexamined comparison treated as passed

**Mitigation:** NotRun blocks approval exactly as Fail does, and is named in the answer.

**Risk:** Fit approved on tuned views only

**Mitigation:** A passed held-out view is a hard approval condition.

## Reference(s):

- [references/tools-and-gates.md](references/tools-and-gates.md)
- [references/touch-map.md](references/touch-map.md)
- [references/provenance.md](references/provenance.md)

## Skill Output:

**Output Type(s):** production records, comparison records, fit review rounds with named blockers

**Output Format:** measured reports, frozen spec records, and MCP tool calls as named in SKILL.md

## Evaluation Summary:

Benchmark verdict: UNBENCHMARKED — evals/evals.json carries the eval set of record; no graded runs exist yet.

## Signature Status: UNSIGNED — no signature is attached. Project skill signing waits for the project root ceremony; this card records status only.
