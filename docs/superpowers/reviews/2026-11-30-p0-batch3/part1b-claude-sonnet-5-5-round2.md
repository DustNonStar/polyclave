# Part 1b round 2 review (claude-sonnet-5-5)

Verdict: approve with nits

Reviewed `git diff HEAD^ HEAD` (4cd2483). Nothing was run; the host runs the gates.

## Item status

1. **Lockfile-only range approved unseen: resolved.**
   - `crates/polyclave-hub/src/pr_gate.rs:1014-1016`: `reviewable_diff` escalates `review_coverage` with the lead's exact message when `plan.chunks.is_empty()`.
   - `reviewable_diff` is called before any push. The call is at `pr_gate.rs:1450`, guarded by `review_mode != Some(ReviewMode::Off)` at `:1449`, so Off is unaffected.
   - `pr_gate.rs:95-126`: `aggregate_review_outcomes` returns `Error::ReviewCoverage` on an empty outcome list. It is wired in at `:1654` via `.map_err(|e| (0, e))`.
   - Tests added: `empty_seat_outcomes_are_not_an_approval` (`:4772`) and `excluded_only_ranges_require_human_review_unless_off` (`:4780`).
   - The second test runs both modes. Reviewed mode escalates, pushes nothing, records no review, makes no `run_review` call, opens no PR and records the message. Off mode pushes once and reaches `AwaitingHumanApproval`.
2. **Single-chunk prompt wording: resolved.** `bins/polyclaved/src/hub_api.rs:433-440` now says "The range has one part." when `chunk_count == 1`, and keeps the "N parts; this is part i" wording otherwise.
3. **Dropped-path check through the gate loop: resolved.** `dropped_path_in_plan_escalates_through_gate_loop` (`pr_gate.rs:~4849`) runs `run_pr_gate` and asserts `Escalated`, no reviews, no submitted GitHub review and the "does not cover every changed file" message. That message comes from the gate loop at `pr_gate.rs:1588-1596`.
4. **Every `current_head` change re-checks `too_large`: confirmed, no code change needed.** There are only two assignments.
   - `pr_gate.rs:1408` (the bounce path) is followed by `reviewable_diff` at `:1450`, before the push.
   - `pr_gate.rs:1856` (the revise path) is preceded by `reviewable_diff` on `new_head` at `:1804`, before the push.
   - The fix round neither changed nor documented this. It is correct as is.

## Existing tests

The diff only adds tests and adds no lines to existing ones. The only removed lines are the inlined aggregation, which moved verbatim into `aggregate_review_outcomes`. No existing assertion, input or expected value changed.

## Findings

- **nit** `PLAN-ISSUES.md`: the fix commit does not touch it (`git diff HEAD^ HEAD --stat` lists only two files). The brief asks that it record the changes. The new decision should be logged: an empty-chunk plan now escalates in reviewed modes. So should the new `Error::ReviewCoverage` seat guard.
- **nit** `pr_gate.rs:1014`: the empty-chunk escalation also covers a range with no changed files at all, not only an all-excluded one. The message "every changed file is excluded" is then slightly wrong. It also escalates where a reviewed no-diff range may previously have passed. If existing tests use an empty range in a reviewed mode, the host gate will show it; I could not run them.
- **nit** `pr_gate.rs:1588`: the coverage failure from `coverage()` still fires after the push and PR open. The new test does not assert the pushed count, so it does not pin that behaviour. This is not a regression. Failures that `review_plan` can predict are only caught pre-push.
- **nit** `pr_gate.rs:~4860`: the test's direct `coverage()` assert re-checks setup rather than the gate. It is harmless and works as a precondition guard.

No important defects found.
