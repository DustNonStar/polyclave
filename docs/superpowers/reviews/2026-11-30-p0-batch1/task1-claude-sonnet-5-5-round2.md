Verdict: PASS

Round 2 review of Task 1 (main..HEAD = f90580a, cc74674). Static review only. `cargo test` could not run in this sandbox: it fails with "Operation not permitted" writing dep info, in both the in-tree and a temp target dir. I did not run the new tests. The author or CI should run `cargo test -p polyclave-core -p polyclave-adapters` before merge.

## Round-1 findings

1. **(blocking) No test drove the live settle path: resolved.**
   - `crates/polyclave-core/tests/worker.rs:125` adds `live_settle_respects_worker_completion_receipt`. It runs the real runner through `run()` and covers `complete=false`, omitted and `true`.
   - For `false` it asserts `needs_review`, the detail `worker reported the work incomplete`, `result_sha` None and `accepted_attempt_id` None (worker.rs:159-163).
   - For the other two it asserts `done`, `result_sha == tip` and `accepted_attempt_id` Some (worker.rs:153-156).
   - It also checks `observed_sha == mirror tip` (worker.rs:151).
   - The production path is `runner.rs:706` (settle) calling `runs.rs:761` (`verdict`). The write at `runner.rs:742-751` maps a non-Done verdict to `accepted_attempt_id` NULL.
2. **(should-fix) `accepted_attempt_id` NULL asserted only on recovery: resolved.** It is now asserted on the live path (worker.rs:163) and on recovery (`tests/recovery.rs`, `assert_eq!(result.accepted_attempt_id, None)`).
3. **Explicit JSON `null` for `complete` was rejected: resolved.**
   - `Option<bool>` with `#[serde(default)]` (`mcp.rs:510-511`) accepts null.
   - `crates/polyclave-adapters/tests/mcp.rs:~140-150` asserts null is accepted (`isError` false) and that the stored payload has no `complete` key.
   - Non-booleans (`"false"`, `0`, `[]`, `{}`) are rejected with nothing accepted (`tests/mcp.rs:~106-113`).
4. **Misleading rejection message: resolved.** A non-boolean `complete` fails `decode::<Submit>` and returns the generic `Rejected: invalid submission` (`mcp.rs:195-197`). That message is accurate, and no complete-specific text remains.
5. **(nit) Test placement in `tests/mcp.rs`: consciously acceptable.** It is a new test in the existing adapter MCP test file, next to the other `submit_result` tests. This matches the plan's "Tests (new)" and is not an edit to an existing test.

## Fake agent compatibility (`tests/fixtures/fake_agent.rs:96-100`)

Backward compatible. The `complete` key is added only when an input line starts with `Fixture complete: `.

- A grep of the repo finds that label only in the new worker.rs test.
- The new worker instruction text begins "Pass complete: false…". That does not match the line-prefix `field()` (fake_agent.rs:124), so existing callers still send the original 3-field receipt.
- `parse::<bool>().unwrap()` would panic on trailing whitespace or a non-bool. Only the new test uses the label, so this is not an issue today.

## Pre-existing tests

The diff against the pre-f90580a base has one removed line in `tests/`: the fake_agent receipt line, replaced by the equivalent builder. No existing test assertions were removed or changed. The `tests/mcp.rs` diff adds only a blank line and the new test.

## Behaviour checked in the implementation

- `runs.rs:761-777` is the single verdict entry point, used by live settle (`runner.rs:300`, `:706`) and recovery (`recovery.rs:121`).
  - It downgrades only when the R1 verdict is `Done` and `json_type($.complete) == 'false'`.
  - A JSON `true`, absent or null `complete` leaves `done` unchanged.
  - `observed_sha` is preserved from `classify_run`.
- The new detail differs from `RETRYABLE_DETAIL`, so it does not trigger the correction loop (`runner.rs:301-302`).
- The manual accept path is untouched and is exercised by the recovery test: after `resolve_seen(Accept, Some(tip))` the status is `done`, `result_sha == tip`, and the `polyclave/<id>` branch is synced.
- The schema (`mcp.rs:610-611`) and worker instruction (`runner.rs:255`) match the plan wording.

## New defects

None blocking.

- Nit: `Submit.complete` (`mcp.rs:510`) has no doc comment, unlike its sibling `not_done`.
