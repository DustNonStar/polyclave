# Batch 6B Task 3 Blind Review

**Branch:** `dot/batch6b-task3` (`3ccbf7c..e7ba62b`)
**Scope:** Per-repository merge modes (`human` / `direct` / `by_risk`), Decision-18 high-risk rules, `PrGateStatus::AwaitingChecks`, safety floor evaluation, observer auto-merge, and atomic Ticket auto-close.
**Verdict:** **APPROVE WITH NITS**

---

## Summary

The implementation of Batch 6B Task 3 across `polyclave-proto`, `polyclave-store`, `polyclave-hub`, `polyclaved`, and `apps/polyclave-app/ui/src/generated/proto.ts` is well-structured and adheres closely to `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md` (Task 3 and Decision 18).

Key strengths:
- **Schema & validation:** `repo_scm_settings` uses the live-schema `ALTER TABLE` pattern without bumping `user_version`, `rebuild_pr_gates` preserves all columns including `status_detail` while adding `'awaiting_checks'` to the `status` CHECK constraint, and `PUT /api/settings/repo-scm` validates `merge_mode` and `extra_sensitive_paths` with explicit refusal messages.
- **Decision-18 risk rules:** `repository_high_risk_reason` in `crates/polyclave-hub/src/pr_gate.rs` reads changed paths from the authoritative mirror (`review_plan`), checks `git ls-tree -z <base> -- :(literal)<path>` in the mirror for modified/deleted existing test files, checks `extra_sensitive_paths` prefixes, and preserves `req.is_high_risk` / `host_high_risk_reason` (Hub can raise risk, never lower it).
- **Safety floor & `AwaitingChecks`:** `auto_merge_checked_gate` and `merge_or_arm_approved_gate` enforce exact-SHA reviewer approvals, empty `scope_violations`, unpaused host state, and CI completeness (requiring at least one observer poll when GitHub reports zero check runs). `DesignatedMerger` ignores `merge_mode`, and `LocalOnly` stays in `AwaitingHumanApproval`.
- **Atomic Ticket auto-close:** `Store::auto_close_ticket_if_settled` and the closed-ticket guard in `Store::create_pr_gate_with_policy` both execute inside serialized `self.write(...)` transactions, preventing TOCTOU races between closing a Ticket and opening a new PR gate. `close_settled_ticket` is wired into `pr_gate.rs`, `scm_observer.rs`, and `bins/polyclaved/src/hub_api.rs` (local gate merge) and enqueues the expected Hub notice.
- **Windows compatibility:** No macOS-only imports/symbols leak without `#[cfg(target_os = "macos")]`, no multi-segment `.join("a/b")` literals were added, and `extra_sensitive_paths` explicitly rejects backslashes and drive-letter prefixes.

---

## Findings

### Medium

1. **Observer `poll_once()` aborts the poll tick if `auto_merge_checked_gate` returns `Err` (and `SingleAccount` non-mergeable fallback omits `status_detail`/notice)**
   - **Locations:** `crates/polyclave-hub/src/scm_observer.rs` (`poll_once`, around lines 391–403) and `crates/polyclave-hub/src/pr_gate.rs` (`merge_or_arm_approved_gate`, around lines 2585–2600).
   - **Detail:** When an `AwaitingChecks` gate passes CI and enters `merge_or_arm_approved_gate` with `actor = "host:auto"`, if `scm_policy == SingleAccount` and `!is_immediately_mergeable(merge_state)` (e.g., `DIRTY` or `BLOCKED`), `merge_or_arm_approved_gate` resets the gate to `AwaitingHumanApproval` via `set_pr_gate_status` (without setting `status_detail` or enqueuing a Hub notice) and returns `Err(Error::Http { status: 409, ... })`. Because `poll_once()` propagates `?` on `auto_merge_checked_gate(...).await?`, a single unmergeable PR (or transient GitHub error in `get_pr_state` / `merge_immediately` / `arm_and_enable`) aborts `poll_once()` before saving the cursor for that gate or polling any remaining gates in that tick. (Subsequent ticks recover because the gate was moved out of `AwaitingChecks`.)
   - **Suggestion:** For `actor == "host:auto"`, transition to `AwaitingHumanApproval` with `await_human_approval_with_detail` and a Hub notice when the PR is not immediately mergeable, or handle/log `Err` per-gate in `poll_once()` so one gate does not abort the rest of the poll loop.

### Minor / Nits

2. **`paused` gates treated as settled in `auto_close_ticket_if_settled`**
   - **Location:** `crates/polyclave-store/src/hub.rs` (`auto_close_ticket_if_settled`, lines 95–110).
   - **Detail:** The SQL predicate `status NOT IN ('merged','failed','escalated','scope_violation','paused')` treats `paused` PR gates as non-blocking for Ticket auto-close. If a Ticket has one `merged` gate and another `paused` gate, the Ticket will auto-close to `done` while the paused gate still exists. Consider whether `paused` should keep the Ticket open until resolved.

3. **`LocalOnly` merge mode behavior vs. Decision 18 text**
   - **Locations:** `crates/polyclave-hub/src/pr_gate.rs` (`automatic_merge_allowed`, lines 28–39; `execute_admitted_pr_gate`, lines 2061–2071).
   - **Detail:** `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md` (Decision 18) mentions `local_only` alongside `single-account` and `strict`, whereas the implementation keeps `LocalOnly` in `AwaitingHumanApproval` (matching the Task 3 review scope). Worth tracking if `local_only` auto-merge is intended for a follow-up.

4. **Defensive fallback in `auto_merge_checked_gate` when `!approved`**
   - **Location:** `crates/polyclave-hub/src/pr_gate.rs` (`auto_merge_checked_gate`, lines 2200–2221).
   - **Detail:** If `!approved` were ever reached on an `AwaitingChecks` gate, `auto_merge_checked_gate` returns `Ok(gate.clone())` (leaving it in `AwaitingChecks`) rather than falling back to `AwaitingHumanApproval`. Currently unreachable because `ReviewMode::Off` returns early before `AwaitingChecks`.

---

## Verification

### Passed in sandbox
- `cargo fmt --all -- --check`: **passed** (exit 0).
- `cargo clippy --locked --workspace --all-targets -- -D warnings`: **passed** (exit 0).
- `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`: **passed** (exit 0, generated TypeScript bindings match).
- `cargo test --locked -p polyclave-store`: **passed** (10 unit tests + 49 integration tests = 59 passed, 0 failed).
- `cargo test --locked -p polyclave-hub`: **passed** (148 unit tests passed, 0 failed), including `repository_modes_route_reviewed_low_and_sensitive_paths`, `observer_merges_only_after_pending_check_passes_or_no_checks`, `automatic_gate_falls_back_on_failed_checks_and_waits_for_pending`, `observed_merge_closes_settled_ticket`, and `merged_gate_keeps_ticket_open_for_other_runs_and_gates`.
- `cargo test --locked -p polyclaved --bin polyclaved repo_scm`: **passed** (2 passed, 0 failed).
- `cargo test --locked -p polyclaved --bin polyclaved local_gate_merge_closes_settled_ticket`: **passed** (1 passed, 0 failed).

### Requires host execution
- Full `polyclaved` test suite (including socket-binding and integration binaries such as `cancel_staging`).
- Windows native CI build and test run (for cross-platform verification).
