# Review: P0 batch 3 Part 1b (`git diff HEAD^ HEAD`)

**Verdict: revise** (one important defect; the rest is nits). I could not run cargo, so this is a read-only review.

## Findings

1. **Important: an all-excluded range is approved with no review.** `crates/polyclave-hub/src/pr_gate.rs:1590-1640`.
   - Failure case: a range that changes only a lockfile, `generated/` files or binaries gives a plan with `chunks == []`. `coverage()` passes, because the excluded paths equal the full path set.
   - The per-seat loop then makes no `run_review` call. `outcomes` is empty, so the verdict is `Approve` with empty `comments`. The gate posts a GitHub approval and records a review row with an empty-chunk receipt.
   - A lockfile change is high risk and gets two reviewers. With this bug, both would approve unseen.
   - Fix: treat an empty `chunks` as `review_coverage` or a human escalation, or send one reviewer call that carries only the overview. Add a test for a lockfile-only range.
2. **Nit: the reviewer prompt ignores `chunk_count == 1`.** `bins/polyclaved/src/hub_api.rs:435`. It always says "The range has 1 parts; this is part 1". This is harmless but untidy. The `format!` literal also breaks rustfmt indentation.
3. **Nit: the one retry only covers a reply that is bad or incomplete.** `hub_api.rs:446-481`. A provider `Err` from `complete` returns immediately via `?`. Plan item 6 names only a mismatch or unparsable JSON, so this is acceptable as written.
4. **Nit: `parse_review_outcome` runs on the raw reply after the fence-stripping parse.** `hub_api.rs:473`. A reply that passes the stripped parse but fails `parse_review_outcome` is retried. That is fine, but it parses the reply twice.
5. **Nit: the coverage receipt is built once per round, not once per seat.** `pr_gate.rs:1551-1565`. All seats share one receipt from one plan, which is correct. The "forged plan with a dropped path" test calls `coverage()` directly, so the escalation path in the gate loop is not exercised end to end.
6. **Nit: the in-loop `review_plan` at `pr_gate.rs:1551` does not check `too_large`.** `reviewable_diff` at `:1791` covers the revise path and the executor no longer refuses a range. It is worth confirming that every path that changes `current_head` re-runs that check.

## Checks against the part

| Item | Evidence | Result |
|---|---|---|
| 5. Per-chunk requests and prompt | `ReviewWorktreeRequest` fields are set at `pr_gate.rs:1596-1612`. The executor no longer computes a diff (`hub_api.rs:419-425`). The prompt is at `hub_api.rs:432`. `REVIEWER_SYSTEM_PROMPT` now requires `files`. | OK, apart from nit 2 |
| 6. `files` echo, normalization, one retry, `Error::ReviewCoverage` | `execute_review_chunk` at `hub_api.rs:430-482` and `review_file_path` at `pr_gate.rs:95`. The gate escalates `review_coverage` naming the chunk. `http.rs:537` maps the error to 409. | OK |
| 7. Seat aggregation | `pr_gate.rs:1614-1640`. Any `revise` gives `revise`. Headings are `### Part k/n: files`, and one chunk has no heading. | OK, but see finding 1 for the empty case |
| 8. Receipt, union check, `coverage_json`, DTO | `coverage()` at `pr_gate.rs:51`. The column is added in `stage2.rs` with a live-schema `ALTER`, with no `user_version` bump. `coverage` is read and written through the store. `PrReviewDto.coverage` is typed (`dto.rs`), exported (`lib.rs`) and in `proto.ts`. | OK |
| Scope | No UI change beyond the generated `proto.ts`. No Task 2 content. No new dependency in the diff. | OK |
| Existing tests | `store.rs` changes add only `coverage: None` to two `NewPrReview` literals, plus the `review()` helper. Both are listed in `PLAN-ISSUES.md`. No assertion, input or expected value changed. The `PLAN-ISSUES.md` entry sits directly after the previous item with no blank line. That is cosmetic. | OK |
| Secrets and raw responses | The receipt holds only SHAs, repo-relative paths, byte counts and sha256 values. Review text carries no local paths. | OK |
| New tests | `reviewer_retries_missing_files_once_and_accepts_normalized_coverage`, `reviewer_rejects_two_incomplete_replies`, `chunk_verdicts_are_aggregated_into_one_seat_review`, `coverage_failure_escalates_without_recording_a_review`, and the store round-trip test. The two reviewer tests use a real `execute_review_chunk` with a scripted provider, and both check that all replies were consumed. | Adequate, with the gap in finding 1 |

## Part 1a nits

- **Non-UTF-8 paths:** handled by `review_plan_rejects_non_utf8_paths` (`pr_gate.rs:4897`). OK.
- **`generated` file name:** `review_plan_multiline_parts_and_generated_filename` checks that a file named `generated` is not excluded and that `generated/` directory segments are. OK.
- **Extra tests:** present, including multiline parts and the labels.
- **Early stop for 1b:** the single-seat aggregation test and the coverage-failure test cover it.
- **For Part 2b:** the `store.ts` `scm_policy` literal, the policy wiring, the HTTP tests and the `local_only` reason assertion are Part 2 items. They are not in this diff, which is correct. I did not check them.
