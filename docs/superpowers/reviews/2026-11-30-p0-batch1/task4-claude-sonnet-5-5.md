Verdict: CHANGES REQUESTED

Reviewer: claude-sonnet-5-5. Commit reviewed: 495c156 "fix(hub,ui): never arm auto-merge for review-off gates and fix the approval copy". I read the diff and the surrounding code. I did not run any build or test (see the last section).

The core behaviour is correct. I found no path that arms auto-merge for a review-off gate. The findings concern the robustness of the approve-then-revert sequence, missing tests, and a misleading test label. There is no blocking correctness bug, but I am requesting changes because of S1 and S2.

## Blocking

None.

## Should-fix

**S1. The approval is recorded before the review-off refusal, and the revert is not failure-safe.**
`crates/polyclave-hub/src/pr_gate.rs:1509` calls `store.approve_pr_gate`, which sets `status='approved'` (`crates/polyclave-store/src/stage2.rs:872`). The review-off refusal is at `pr_gate.rs:1562-1572`, after a `get_pr_state` call and a possible `get_pr_merge_state_status` call to GitHub.
- State left behind: only `status`. The store's `approve_pr_gate` writes nothing else (no approved SHA, no `approved_at`, no `remote_intent`, no armed bit). `set_pr_gate_status(AwaitingHumanApproval)` (`stage2.rs:721-738`) restores the original state exactly. No notice is enqueued on this path.
- Later arming: `reconcile_auto_merge` (`pr_gate.rs:1785`) only walks `armed_pr_gates()`. An `approved` gate with armed=0 is never touched, so reconcile cannot arm it. `arm_auto_merge` needs status `Approved` and is only called from `arm_and_enable`, which this path skips.
- Weak points, both in the new code:
  1. Line 1563 uses `.map_err(map_store_err)?`. The sibling revert branches (about 1517, 1531, 1556) use `let _ =`. If this write fails, the gate stays `approved` and the function returns a store error. `store.approve_pr_gate` requires `AwaitingHumanApproval` (`stage2.rs:869`), so the person can then never approve again. A process crash between 1509 and 1563 has the same result. The existing branches share the crash exposure, but the new branch makes it a normal-path state: every blocked PR on a review-off gate passes through `approved`.
  2. `publish_pr_gate` runs on both writes, so SSE clients see `approved` for the length of the GitHub round trips, then `awaiting_human_approval`, on every Approve click for a blocked PR.
- Is the per-gate lock held throughout? Yes. `guard` is taken at line 1501 and is released only on return (explicit `drop` on some paths, scope exit on the new branch). The `review_mode` read at 1502 is inside the lock.
- Is checking first safer? Yes. Fix: for `review_mode == Some("off")`, load the gate with `store.pr_gate(gate_id)`, check status, head and `pr_number` there, call `get_pr_state`, compute `merge_state`, and call `store.approve_pr_gate` only when `is_immediately_mergeable`. Otherwise return the 409 with no ledger write. Reviewed gates keep the current order. If that reorder is judged too invasive, the minimum is to make line 1563 best-effort (`let _ =`, or log) so the 409 is still returned when the revert fails, plus a test.

**S2. Missing tests for the stated risk and some work-list cases.**
- `off_approval_only_merges_when_immediately_mergeable` (`pr_gate.rs:2801`) never approves a second time after a 409. "approve again when it is" is the user-facing promise, and S1 is the risk that breaks it. Add: BLOCKED, 409, set `merge_status` to CLEAN, approve again, expect `Merged`.
- The unknown merge state (`None`, message prints `unknown`) is not tested.
- `reviewed_and_legacy_gates_still_arm_when_blocked` (`pr_gate.rs:2842`) creates the "legacy" row with `create_pr_gate_with_review_mode(.., None)`, an explicit NULL insert, not an old-schema row. It does show NULL behaves as before. No store test asserts that opening a pre-column database adds `review_mode`, keeps rows, gives NULL for old rows, and is idempotent on a second open. The changed fixture at `crates/polyclave-store/tests/store.rs:1453` exercises the ALTER only implicitly. Add a small store test.
- No HTTP-level test that `POST /pr-gates/{id}/approve` returns 409 with the exact message. The mapping is right by reading (item 4 below) but only the hub level is covered.

## Nit

**N1. Misleading label and header in the new browser test (confirmed).** `apps/polyclave-app/ui/tests/review-off-approval.mjs:72` prints `'needs you approval first ' + width + 'x' + height + ' ok'`. It was cloned from `tests/needs-you-approval-first.mjs:72`, which prints the identical line, so a log reader cannot tell which test passed, and the text names the wrong test. The header comment (lines 1-3) is also copied and describes the Needs you entry rather than the review-off copy. Fix: line 72 becomes `console.log('review-off approval card ' + width + 'x' + height + ' ok');` and the header becomes "Offline browser check: a gate with no reviews (AI review off) shows the review-off approval explanation, at 1440 and on a 375 px phone."

**N2. The browser test has no negative case.** It only proves the review-off text for `reviews: []`. Add a second fixture gate with one review and assert `Reviewers approved this exact commit.` is shown and the review-off text is absent. This covers "only when the gate has no reviews". Keep it in the new file, since existing test files must not be edited.

**N3. A future rebuild of `pr_gates` would drop the column.** `rebuild_pr_gates` (`stage2.rs:52-84`) creates a table without `review_mode` and copies an explicit column list. It currently runs before the ALTER (`stage2.rs:33-43`), so it is safe. Add a comment there: any later rebuild must carry `review_mode`, or review-off gates would silently go back to arming.

**N4. Missing-gate error path changed slightly.** `pr_gate_review_mode` (`stage2.rs:648-657`) uses `query_row`, so an unknown gate id now fails at that call with the raw no-rows error rather than at `gate_state`. Both go through `map_store_err`; confirm the resulting HTTP status for an unknown id is unchanged.

## Answers to the review questions

1. approve_pr_gate: see S1.
2. Other routes to `enablePullRequestAutoMerge`: `enable_auto_merge` is called only from `arm_and_enable` (`pr_gate.rs:1674`), which is called only from `approve_pr_gate` (line 1574), and review-off gates return at 1562 first. `reconcile_auto_merge` never calls enable; it only confirms, disables or disarms. `run_pr_gate` returns at about 1173-1190 for `ReviewMode::Off` before any arming. Pause and resume re-enter via `approve_pr_gate`, so the guard applies.
3. Column: `stage2.rs:36-43` checks `pragma_table_info` and adds `review_mode TEXT` with no `user_version` change, idempotently. Old rows are NULL and the check is `== Some("off")`, so NULL keeps the old behaviour. Admission (`pr_gate.rs:862-876`) stores `serde_json::to_value(mode)` as a string. `ReviewMode` is `rename_all = "snake_case"` (`crates/polyclave-proto/src/dto.rs:41-43`), so `Off` is `"off"`, and the test at about 2811 asserts it.
4. HTTP and UI: `map_page_err` (`bins/polyclaved/src/hub_api/http.rs:730-733`) maps `Error::Http { status, detail }` to that status with the detail as the message, giving 409 with `GitHub reports this PR is not mergeable yet (<state>); approve again when it is`, matching the work list. `inspector.ts:473` picks the review-off key when `active.reviews.length` is 0, else the existing key. The existing English keys are unchanged (the diff only adds lines). The zh-CN entry is at `i18n.ts:832` and the `zhCN` type forces it. `reviews.length === 0` is a stand-in for review-off; it holds today because a reviewed gate has reviews before it reaches `awaiting_human_approval`. Exposing `review_mode` on `PrGateDto` would be more direct but changes the protocol.
5. Tests: the only existing-test change is the explicit column list at `crates/polyclave-store/tests/store.rs:1453`, which is authorized and documented in `PLAN-ISSUES.md`. The hub fake was extended (`merge_status` field, `merge_pull_request` now records `"merge"`, `merge_state_status` is returned); defaults keep old values, but the new `"merge"` op could affect other tests that read `scm.ops()`; I did not run them. New tests cover CLEAN, BLOCKED and BEHIND for off, plus reviewed and NULL arming, but not the gaps in S2. The label problem is N1.

## What I could not verify

- I ran no `cargo test`, Clippy, UI typecheck or `pnpm test:browser`. Everything above is from reading the diff and the code it touches.
- Whether existing hub tests that inspect `scm.ops()` still pass after `merge_pull_request` began recording `"merge"`.
- Rerun and resume entry points beyond a search for callers of `arm_and_enable` and `enable_auto_merge`. I did not confirm whether a rerun makes a new gate (fresh `review_mode` at admission) or reuses the old row.
- Real GitHub `mergeStateStatus` values (`BLOCKED`, `BEHIND`, `UNKNOWN`, `DIRTY`) and the real merge path, which the fake SCM cannot exercise.
- Native macOS and Windows CI status for this commit.
- The HTTP status for an unknown gate id (N4).
