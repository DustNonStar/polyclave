# Batch 8 Task 3 Independent Code Review

**Commit range:** `925fa05..905f8b28bd147fac5b32940092c5c83264435b31`
**Plan reference:** `docs/superpowers/plans/2026-12-04-polyclave-v5-batch8.md` (Global Constraints, Lead decisions 4-5, Review Focus 4-5, Task 3)
**Reviewer:** Gemini 4 Hydrogen (Medium) (`agy`)

## Verdict: APPROVE

Task 3 meets all plan requirements, Global Constraints, Lead decisions 4-5, and Review Focus 4-5. There are no blocking issues in the Task 3 diff. Two non-blocking observations are noted below (one open `PLAN-ISSUES.md` detail item on retry count vs `council.rs`, and one pre-existing `cli_provider.rs` test failure from Task 1's unique Hub index).

---

## Checklist Verification

1. **Proto & TypeScript generation (`crates/polyclave-proto/src/dto.rs`, `crates/polyclave-proto/src/lib.rs`, `apps/polyclave-app/ui/src/generated/proto.ts`)**
   - `EscalationOption` (`label`, `meaning`, `pros`, `cons`), `EscalationReport` (`what_happened`, `why`, `options`, `recommendation`, `author_model_vendor`, `author_model`, `generated_by`), `RouteTarget` (`Manager { session_id, reason }`, `Hub { session_id }`), and `PrGateDto` (`escalation_report: Option<EscalationReport>`, `escalation_route: Option<RouteTarget>`) match the plan.
   - `apps/polyclave-app/ui/src/generated/proto.ts` is regenerated and matches `ts-rs` output (`generated_types_match_source_control` passes; `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` is clean).

2. **Problem routing (`crates/polyclave-hub/src/routing.rs`, `crates/polyclave-hub/src/lib.rs`)**
   - `route_problem(store, project_repo, hub_session_id, decision_ids, worker)` returns `RouteTarget::Hub { session_id: hub_session_id.to_owned() }`.
   - Doc comment documents the batch 11 order (primary owner -> secondary owner -> priority list, skipping the Worker's model vendor and unavailable quota -> Hub).
   - Unit test `route_problem_returns_hub_until_batch_11` passes.

3. **Revise limit two & defaults (`crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-store/src/role_presets.rs`, `bins/polyclaved/src/hub_api/http.rs`)**
   - `MAX_REVISE_ROUNDS = 2` in `crates/polyclave-hub/src/pr_gate.rs`, while `req.max_revise_rounds.unwrap_or(MAX_REVISE_ROUNDS).clamp(1, 10)` preserves custom policy values `1..=10`.
   - Unconfigured defaults in `crates/polyclave-store/src/role_presets.rs` (`CREATE TABLE`, `ensure_column`, `get_review_policy` fallback) and `bins/polyclaved/src/hub_api/http.rs` (`save_review_policy`) are updated to `2`.
   - `unconfigured_settings_return_safe_defaults` in `crates/polyclave-store/src/role_presets.rs` was updated from `3` to `2` and recorded in `PLAN-ISSUES.md` as authorized by Task 3 Step 4.
   - *Minor note:* `default_max_revise_rounds()` in `crates/polyclave-proto/src/dto.rs` (used as serde default on `ReviewPolicyDto`) still returns `3`; non-blocking since `ReviewPolicyDto` is serialized by the store/host with the stored `max_revise_rounds`.

4. **Review Focus 4 — Escalation report retries and fallback (`crates/polyclave-hub/src/pr_gate.rs`)**
   - `execute_admitted_pr_gate` calls `ReviewerExecutor::write_escalation_report` up to 2 times (`for _ in 0..2`). Invalid or errored replies fall back to `generated_by: "host_fallback"` with `what_happened` joining every round's comments (`review_history.join("\n---\n")`) and `author_model_vendor` / `author_model` stamped from the first selected reviewer's `ReviewerSpec`.
   - `revise_limit_is_two` (3 reviews, 2 revise rounds, `generated_by == "reviewer"`, author fields stamped) and `escalation_report_falls_back_after_two_bad_replies` (`generated_by == "host_fallback"`, all 3 rounds' comments present in `what_happened`) both pass.
   - *Open detail item in `PLAN-ISSUES.md`:* The author documented the boundary between 2 total attempts (`0..2`, matching `escalation_report_falls_back_after_two_bad_replies`) and 3 total attempts (`0..=MAX_SCHEMA_RETRIES` in `crates/polyclave-hub/src/council.rs`).

5. **Review Focus 5 — SQLite persistence across restart (`crates/polyclave-store/src/stage2.rs`)**
   - `stage2::upgrade` idempotently adds `escalation_report_json` and `escalation_route_json` to `pr_gates`, and `rebuild_pr_gates` preserves both columns.
   - `load_pr_gate` decodes both JSON columns; `Store::record_pr_gate_escalation` persists `status='escalated'` and both JSON columns atomically.
   - `escalation_report_survives_restart` reopens the store via `Store::open` and verifies both `escalation_report` and `escalation_route` survive.

6. **Host reviewer executor & data boundary (`bins/polyclaved/src/hub_api.rs`)**
   - `HostReviewerExecutor::write_escalation_report` sends a system prompt treating all supplied content as untrusted data and a user prompt containing only `gate_id`, `base_sha`, `head_sha`, `range_overview`, `review_history`, and `ticket_goal` (no Worker self-report text).
   - Strips optional markdown code fences, parses the 4 report fields, validates with `valid_escalation_report`, and stamps `author_model_vendor`, `author_model`, and `generated_by: "reviewer"` on the host side.

7. **Hub notice (`crates/polyclave-hub/src/pr_gate.rs`)**
   - Uses `deps.store.hub_enqueue_external` (`source='host'`) when `record_pr_gate_escalation` records the escalation, including the gate id and all four headings (`## What Happened`, `## Why`, `## Options`, `## Recommendation`).
   - `escalation_routes_through_route_problem` verifies the queued `source='host'` message and all four headings.

8. **Windows compatibility**
   - No `std::os::unix` or unguarded macOS-only APIs added; paths in new tests use `.join(...)` segment by segment.

---

## Verification Summary

### Verified directly in this review
- `cargo fmt --all -- --check`: passed (exit 0).
- `cargo clippy --locked -p polyclave-proto -p polyclave-store -p polyclave-hub --all-targets -- -D warnings`: passed (exit 0).
- `cargo test --locked -p polyclave-proto`: passed (9 unit tests + 1 doc-test passed, 0 failed).
- `cargo test --locked -p polyclave-store`: passed (10 unit tests + 53 integration tests in `tests/store.rs` passed, 0 failed).
- `cargo test --locked -p polyclave-hub --lib`: 166 passed, 1 failed (`cli_provider::tests::agy_hub_launch_uses_acp_bridge_with_host_tools_only_and_no_disk_config` panicked at `crates/polyclave-hub/src/cli_provider.rs:1207:14` with `ConflictError` because it inserts two `'hub'` sessions for the same `repo_cwd`, colliding with Task 1's `idx_sessions_one_hub_per_repo` unique index; pre-existing on `925fa05` and unrelated to Task 3). All `pr_gate::tests` and `routing::tests` passed.
- `cargo test --locked -p polyclaved --bin polyclaved review_policy`: passed (4 passed, 0 failed, 132 filtered out).
- `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`: passed (exit 0).

### Requires host / CI execution
- Full workspace test suite (`cargo test --locked --workspace`) and full `polyclaved` clippy/test run.
- UI checks (`tsc --noEmit` and `npm run build` under `apps/polyclave-app/ui`, as `node_modules` is not installed in this worktree).
- Native macOS and Windows CI on the merged head, plus live `HostReviewerExecutor::write_escalation_report` execution against a real/fake provider.
