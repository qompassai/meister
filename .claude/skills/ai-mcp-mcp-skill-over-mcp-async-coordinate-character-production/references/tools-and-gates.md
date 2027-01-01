# Tools and gates of record

- Server: meister (qompassai), `src/production.rs`; catalog 45 -> 51
  (systems served-set 13 -> 19). Records at
  `productions/<production_id>.json`.
- Graph tools: `meister_production_create`,
  `meister_production_branch_submit` (`comparison_required`,
  `single_writer` refusals), `meister_production_review`,
  `meister_production_resume`.
- Fit tools: `meister_production_compare` (Pass/Fail/NotRun,
  weakest_crop, held_out; 64 per production),
  `meister_production_fit_review` (6-item checklist; approval requires
  rounds >= 3, all-Pass latest checklist, no Fail/NotRun comparison,
  every branch compared, held-out pass; blockers named).
- Landing gate: production tests green under the broker, including
  fit_review_cannot_approve_with_a_fail_or_a_not_run_outstanding and
  the round-three held-out happy path; the 12 full-suite failures are
  two standing baselines reproduced on the pristine base (agent-card
  staleness, missing tweego on the proving host), none in this landing.
