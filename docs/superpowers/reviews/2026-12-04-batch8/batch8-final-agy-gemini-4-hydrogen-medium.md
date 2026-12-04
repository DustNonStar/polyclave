# Batch 8 Focused Independent Blind Review

**Verdict:** `APPROVE`

**Scope:** `main..HEAD` (`f3b23ef..de044d4`, consolidated Tasks 1–3 at `3bcb093` plus doc/review commits) against `docs/superpowers/plans/2026-12-04-polyclave-v5-batch8.md` (Tasks 1–3, Global Constraints, Review Focus 1–5) and `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` (Decisions 21, 22, and 36).

---

## 1. Verification of Prior Fixes

1. **Task 2 R1 fix (`b167cf4`):**
   - `bins/polyclaved/src/hub_api/tests.rs` updates both `pr_gate_http_reports_same_vendor_refusal` and `pr_gate_tool_reports_same_vendor_refusal` to match `Error::ReviewerVendor(_)` and the model-vendor refusal message (`author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats`), preserving the HTTP `409 Conflict` and tool error assertions.
   - `PLAN-ISSUES.md` records the authorized test updates.
2. **Post-Task-3 fix (`3bcb093`):**
   - `crates/polyclave-hub/src/cli_provider.rs`: `agy_hub_launch_uses_acp_bridge_with_host_tools_only_and_no_disk_config` now inserts `hub-default` with `repo-second` (`second_repo_str`) instead of colliding with `hub-model` on `repo_str` under Task 1's `idx_sessions_one_hub_per_repo` unique index. Recorded in `PLAN-ISSUES.md`.
   - `crates/polyclave-proto/src/dto.rs`: `default_max_revise_rounds()` is aligned from `3` to `2`, matching `MAX_REVISE_ROUNDS = 2` in `crates/polyclave-hub/src/pr_gate.rs` and `unconfigured_settings_return_safe_defaults` in `crates/polyclave-store/src/role_presets.rs`.

---

## 2. Review Focus & Cross-Task Audit (`f3b23ef..3bcb093`)

- **Review Focus 1 (`migration_merges_duplicate_hubs`, Task 1):**
  `merge_project_hubs` in `crates/polyclave-store/src/writer.rs` runs inside the migration transaction for `version <= 10` and bumps `user_version` to `11`. It keeps the oldest Hub (`ORDER BY created_at, id`), deletes `hub_thread_ack` and `hub_provider_threads` for merged-away Hubs, disambiguates colliding `request_id` values in `runs`, `hub_input_requests`, and `remote_dispatches` using `<old_id>:<request_id>` (with numeric suffixing if needed), interrupts any duplicate running non-consult Hub turn, repoints `messages`, `turns`, `tickets`, `runs`, `hub_input_requests`, and `remote_dispatches`, deletes the merged-away `sessions` row, and creates `idx_sessions_one_hub_per_repo`.
- **Review Focus 2 (`concurrent_register_creates_one_hub`, Task 1):**
  `Store::project_hub` in `crates/polyclave-store/src/hub.rs` performs a single write transaction (`SELECT` existing `role='hub'` for `repo_cwd`, else `INSERT OR IGNORE` `builtin-hub` profile, insert session, and append `ChangeTopic::Inbox`). Both `POST /api/sessions` (`register` in `bins/polyclaved/src/routes.rs`) and `mesh_hub_session` (`bins/polyclaved/src/hub_api/http.rs`) route through `project_hub`.
- **Review Focus 3 (`agy_claude_model_is_not_heterogeneous_to_claude_worker`, Task 2):**
  `crates/polyclave-proto/src/model_vendor.rs` defines `ModelVendor`, `model_vendor(cli, model)`, and `is_heterogeneous(a, b)` (`a != b && a != ModelVendor::Other && b != ModelVendor::Other`). `crates/polyclave-hub/src/pr_gate.rs` (`is_distinct_reviewer` and `admit_pr_gate`) computes `author_vendor` via `model_vendor(author_cli, author_model.as_deref().unwrap_or("default"))` and refuses admission with `Error::ReviewerVendor(String)` naming both author and refused reviewer model vendors.
- **Review Focus 4 (`escalation_report_falls_back_after_two_bad_replies`, Task 3):**
  `crates/polyclave-hub/src/pr_gate.rs` sets `MAX_REVISE_ROUNDS = 2`. On reaching the limit, it builds `EscalationReportRequest` (without Worker self-report text) for the first selected reviewer, attempts `write_escalation_report` twice, validates with `valid_escalation_report`, overwrites `author_model_vendor`, `author_model`, and `generated_by = "reviewer"`, and on two failures constructs a valid host fallback marked `generated_by = "host_fallback"` containing all rounds' `review_history` in `what_happened`. `HostReviewerExecutor::write_escalation_report` in `bins/polyclaved/src/hub_api.rs` strips optional markdown code fences and parses/validates the JSON reply.
- **Review Focus 5 (`escalation_report_survives_restart`, Task 3):**
  `crates/polyclave-store/src/stage2.rs` adds `escalation_report_json` and `escalation_route_json` to `pr_gates` (and preserves both in `rebuild_pr_gates`). `record_pr_gate_escalation` persists `status = 'escalated'` along with the serialized report and route, and `pr_gate` enqueues a single `source='host'` Hub message via `store.hub_enqueue_external` containing the gate ID and the four markdown sections (`## What Happened`, `## Why`, `## Options`, `## Recommendation`). `crates/polyclave-hub/src/routing.rs` introduces `route_problem` returning `RouteTarget::Hub` until Batch 11.

No blocking bugs, regressions, cross-task interaction issues, or migration hazards were found.

---

## 3. Non-Blocking Observations

- `PLAN-ISSUES.md` still has an open `[detail, open]` note (`Batch 8 Task 3 — escalation report attempt count`) asking whether escalation report retries should be 2 total attempts (current implementation, matching `escalation_report_falls_back_after_two_bad_replies`) or 3 total attempts (matching `council.rs`). Current behavior satisfies the Task 3 test specification.
- `PLAN-ISSUES.md` has a duplicate bullet for `pr_gate_tool_reports_same_vendor_refusal` under `Batch 8 Task 2 — authorized existing test changes` (cosmetic only).

---

## 4. Targeted Verification Results

All targeted verification commands ran on `de044d4` with zero modifications to code, tests, config, or generated files:

- `cargo fmt --all -- --check`: passed (exit code 0).
- `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`: passed (exit code 0, clean).
- `cargo test --locked -p polyclave-proto -p polyclave-store -p polyclave-hub`: passed (exit code 0):
  - `polyclave-hub` unit tests: 167 passed, 0 failed
  - `polyclave-proto` unit tests: 9 passed, 0 failed; doc-tests: 1 passed, 0 failed
  - `polyclave-store` unit tests: 10 passed, 0 failed; integration tests (`tests/store.rs`): 53 passed, 0 failed
- Targeted `polyclaved` tests (`cargo test --locked -p polyclaved -- <test>`):
  - `hub_api::tests::pr_gate_tool_reports_same_vendor_refusal`: 1 passed, 0 failed
  - `hub_api::tests::pr_gate_http_reports_same_vendor_refusal`: 1 passed, 0 failed
  - `routes::tests::concurrent_register_creates_one_hub`: 1 passed, 0 failed
  - `hub_api::tests::mesh_dispatch_uses_the_project_hub`: 1 passed, 0 failed
