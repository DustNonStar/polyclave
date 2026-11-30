# Task 2 round 2 review (claude-sonnet-5-5)

**Verdict: APPROVE.** All round-1 should-fix items are resolved. The secrets note is deferred. No blocking defects found. Cargo was not run; this is a static review.

## Round-1 findings

1. **Blocked override hid safety verdicts: resolved.**
   - `crates/polyclave-core/src/runs.rs:779-781` computes `safety = writer == Possible || branch == Unreadable`.
   - `runs.rs:787` only applies the blocked override when `current.is_none() && !safety`, so `Interrupted` ("mirror check failed") and the "writer may still have access" warning survive.
   - Tests in `crates/polyclave-core/tests/recovery.rs`: `blocked_report_does_not_mask_unreadable_mirror` and `blocked_report_does_not_mask_possible_writer`. Both assert the exact status and detail.
2. **Stale blocked report from an earlier turn: resolved.**
   - `blocked_reason` (`runs.rs:26-31`) filters on `turn_id`.
   - `verdict` takes `turn: Option<i64>` (`runs.rs:770-774`). The runner passes `Some(turn)` at `runner.rs:300` and `runner.rs:706-708`. Recovery passes `None` (`recovery.rs:121`), which resolves to the attempt's latest turn (`runs.rs:789-796`).
   - Test `earlier_blocked_report_does_not_decide_later_turn` (`recovery.rs`) asserts the later turn is not settled as "worker blocked". It also asserts that the evidence still carries the full reason.
3. **Secrets filtered only by token match: deferred (note only).**
   - `mcp.rs:288` still rejects only a reason that contains the token. No broader secret scan was added.
   - Acceptable as a note. It is the same level as the other free-text fields in `mcp.rs`.
4. **chars vs bytes: resolved.** `mcp.rs:288` uses `reason.chars().count() > 4000`. Test `blocked_reason_counts_unicode_characters` covers 4000 and 4001 two-byte characters.
5. **Blocked row stored after an accepted result: resolved.**
   - `mcp.rs:299-300` checks for an accepted result first and returns "Rejected: a result was already accepted" as an `isError` result.
   - The check and the insert run in the same `store.write` closure, so there is no race.
   - Test `blocked_report_after_accepted_result_is_rejected` asserts the error and that zero blocked rows exist.
6. **Duplicated SQL: resolved for the verdict and evidence paths.**
   - The blocked-reason query is now the single helper `blocked_reason`, used by `verdict` and `evidence_for_run` (`runs.rs:641`).
   - The `EXISTS` checks in `mcp.rs` are different queries, so there is no duplication.
7. **Loose invalid-argument test: resolved.**
   - It now asserts `body.get("error").is_some()` (`tests/mcp.rs`, in `blocked_report_validates_reason_and_allows_only_one_per_turn`).
   - `mcp.rs:289` returns `CallError::Invalid`; the host gate should confirm it maps to a JSON-RPC error when it runs the test.
   - The change is documented in `PLAN-ISSUES.md`.

## Pre-existing test changes

- Between `97bf953` and `HEAD`, no pre-existing test assertion was removed or weakened.
  - The only removed lines under `crates/*/tests` and `tests/fixtures` are in `tests/fixtures/fake_agent.rs` (a fixture, not a test). It moved the "Fixture: no receipt" early return and the `rpc` helper in the opt-in refactor.
  - The tightened assertion in `tests/mcp.rs` belongs to a Task 2 test, not a pre-existing one.
- `RunEvidenceDto` literals gain `blocked_reason: None`. This is the authorized change.
- Please confirm that the fixture refactor keeps existing callers behaving the same. The opt-in is inactive by default, as the plan requires.

## New defects and nits

- **Nit:** the evidence DTO calls `blocked_reason(db, attempt, None)` (`runs.rs:641`), which returns the latest blocked report across all turns.
  - A Run later settled by another turn can therefore still display a stale blocked reason in its evidence.
  - The new test pins this behavior and the full text is kept as the plan says, so this is consciously accepted.
  - A short comment would help.
- **Nit:** `verdict` with `turn = None` and no turns returns no reason. That is correct and the code is safe.
- No other defects found. Recovery and the live path agree on the same turn scoping.
