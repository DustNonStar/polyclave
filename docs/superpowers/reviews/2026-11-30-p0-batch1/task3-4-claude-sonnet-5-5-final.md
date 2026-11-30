Verdict: PASS

Final review of Tasks 3 and 4 (f760d2f..33e4c63 over 0cef097). Static review only: `cargo test` could not run in this sandbox (`Operation not permitted` writing `target/debug/deps/*.d`), so no test was executed by me.

## Earlier findings: resolved

- Task 3 round 2 (blocking, Hub tool vs tools.rs): resolved. `run_pr_gate` in `bins/polyclaved/src/hub_api/tools.rs:118` propagates `Err` from admission. `crates/polyclave-hub/src/pr_gate.rs:~846-853` returns `Error::ReviewerVendor`. `bins/polyclaved/src/hub_api/http.rs:61-63` returns `isError:true` with the variant's text for that variant only. All other errors keep "Tool request refused" (`http.rs:64-66`). Tests: `pr_gate_tool_reports_same_vendor_refusal` and `pr_gate_mcp_reports_same_vendor_refusal_as_tool_error` in `bins/polyclaved/src/hub_api/tests.rs`. The decision is in `PLAN-ISSUES.md` ("MCP reviewer-vendor refusal").
- Task 3 HTTP: `http.rs:509-513` maps `ReviewerVendor` to 409 with the exact reason. Covered by `pr_gate_http_reports_same_vendor_refusal`.
- Task 4 S1: `approve_pr_gate` (`pr_gate.rs:1498-1556`) takes the per-gate lock first (`:1504`). For `review_mode == "off"` it checks status, armed, head and pr_number (`:1512-1519`), then the GitHub head (`:1525`) and merge state (`:1528-1546`), all before `store.approve_pr_gate` (`:1548`). A refusal writes and publishes nothing. The guard is passed into `merge_immediately` and held throughout. Reviewed and NULL gates follow the unchanged path (`:1557` onward).
- Task 4 S2: tests present.
  - BLOCKED/BEHIND give 409 and CLEAN merges: `off_approval_only_merges_when_immediately_mergeable`.
  - BLOCKED then CLEAN, with change_log unchanged on refusal: `off_blocked_can_be_approved_after_becoming_clean`.
  - Unknown state gives 409 "(unknown)": `off_unknown_merge_state_keeps_gate_waiting`.
  - Reviewed and legacy gates still arm when BLOCKED: `reviewed_and_legacy_gates_still_arm_when_blocked`.
  - Store: `review_mode_column_upgrade_preserves_old_rows_and_is_idempotent` (`crates/polyclave-store/tests/store.rs:1490`) drops the column, keeps the old row NULL and reopens twice.
  - HTTP: `approve_off_blocked_and_unknown_gate_http_status` asserts 409 with the exact message and that no node is enabled. The unknown id also returns 409, which matches the pre-Task-4 mapping (`NotFound` becomes `Policy` in `map_store_err`, `pr_gate.rs:565-573`).
- N1/N2: `apps/polyclave-app/ui/tests/review-off-approval.mjs` has a label and header, a reviewed negative case that asserts the off copy is absent, and 1440 and 375 widths. It is wired into `package.json` `test:browser`.
- N3: the comment is at `crates/polyclave-store/src/stage2.rs:52`.

## Weakened tests

None beyond the authorizations in `PLAN-ISSUES.md`.
- The identical-vendor and distinct-effort expectations changed, and the full PR gate test variant changed.
- The store fixture now uses an explicit column list (`store.rs:1453`).
- `RacingScm` gained a `merge_status` field and records a "merge" op. This only adds a recorded op, so existing `ops()` assertions could be affected only where a merge happens. I could not run them to confirm.

## Defects found: none blocking

Races with `reconcile_auto_merge` (`pr_gate.rs:1825`): none. It handles only armed gates and takes the same per-gate lock. Review-off approval never arms, so the two cannot overlap.

Error mapping: off-path refusals (`Policy`, `Http 409`) match the existing mapping. A definite or indefinite merge failure returns the gate to `AwaitingHumanApproval` (`merge_immediately`, `:1651-1670`).

Observations, non-blocking:
1. `pr_gate.rs:1500` checks pause before taking the lock, so a pause committing between the check and the merge call is not caught. The reviewed `merge_immediately` path has the same exposure, so this is pre-existing and not made worse.
2. `apps/polyclave-app/ui/src/views/inspector.ts:473` decides the review-off copy from `reviews.length == 0`, because the gate DTO has no `review_mode`. A legacy NULL-mode gate with no reviews would show the review-off text, although its approval still arms. Low impact. Exposing `review_mode` in the DTO would be cleaner.
3. In the off path, a `get_pr_merge_state_status` error is swallowed into "(unknown)" (`:1534-1537`). The result is a safe 409, but the cause is hidden.
