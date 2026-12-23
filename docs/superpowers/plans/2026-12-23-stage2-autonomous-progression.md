# Stage 2 work list, autonomous stage progression

2026-12-23 UTC · Stage 2 authorized by the user on 2026-12-23 after Astra's Stage 1 independent review and Stage 1 retrospective (`22f5373f`). Design: [58-roadmap.md](v5/58-roadmap.md), [D14](../specs/v5/14-memory.md), [D15](../specs/v5/15-memory-curation.md), [D16](../specs/v5/16-memory-retrieval.md), [D19](../specs/v5/19-budget.md), [D28 §8](../specs/v5/28-review-sampling.md), [D37](../specs/v5/37-host-autonomous-scheduling.md), [D49](../specs/v5/49-model-collaboration.md), [D50](../specs/v5/50-durable-execution.md), [D52](../specs/v5/52-evidence-and-efficiency.md). Stage 3 needs the user's confirmation.

Rules as in Stage 1: small jobs that merge on their own, Runs through Polyclave, independent task review (`agy / gemini-4-neon-medium`), host gate, exact-head CI on macOS and Windows, privacy scan. Prefer Polyclave's own host delivery (`JobBranch` gate, `push_branch`, `get_ci_status`) where ready, while preserving all repository approval, review, and CI gates.

## Stage 1 Carryover Obligations (tracked until live-verified)

1. **Five consecutive real development tickets delivered via `JobBranch` without manual merge**: Stage 1 Job L (`ab058924`) proved real `polyclaved` + SQLite + Git plumbing with seeded Worker/Reviewer rows, and live `polyclave.sqlite` currently has 0 `job_branch` gates. Verify across upcoming real Stage 2 tickets without creating throwaway features.
2. **Production wiring of `verify_stage_combination()` + `requires_full_gate_on_combined_sha` + `StructuredFailureReceipt`**: Implemented in Job I (`beb0bf9c`) with unit/integration tests only and zero production callers. Wired in Job S2-A below.

## Order

| Job | Runs | Needs |
|---|---:|---|
| S2-A `s2-stage-delivery-wiring` | 2 | none (closes Stage 1 Carryover 2) |
| S2-B `s2-stage-review-and-retro` | 2–3 | S2-A |
| S2-C `s2-notifications-and-manager` | 2–3 | S2-A |
| S2-D `s2-long-hub-notepad-and-workflows` | to be planned | S2-B, S2-C |
| S2-E `s2-stage-report-and-health` | to be planned | S2-D |
| Stage 2 end: Astra independent stage review (D28 §8) -> rework -> Stage 2 retrospective (D15) -> Stage 2 report & STOP | 1–3 | S2-E |

## Job S2-A · s2-stage-delivery-wiring

Wire Job I's `stage_delivery::verify_stage_combination()`, `requires_full_gate_on_combined_sha`, and `StructuredFailureReceipt` into the production `pr_gate` and `polyclaved` HTTP delivery path so multi-ticket stage branches and per-ticket delivery targets verify the real combined tree, enforce full-gate execution on the combined SHA, and persist/return structured failure receipts on conflict, moved target, scope violation, or check/review failure.

**S2-A1 `feat(gate): wire stage combination verifier and structured failure receipts into pr_gate`**

- In `crates/polyclave-hub/src/pr_gate.rs` (and a dedicated helper `crates/polyclave-hub/src/pr_gate/stage_combination.rs` to keep `pr_gate.rs` clean) + `crates/polyclave-store/src/stage2.rs`:
  - Add a production entry point in `pr_gate` (`verify_and_record_stage_combination` / `PrGateStageTarget`) that calls `crate::stage_delivery::verify_stage_combination()` against the real repository for either `DeliveryTarget::PerTicketMain` or `DeliveryTarget::StageBranch`.
  - When `result.requires_full_gate_on_combined_sha` is `true`, enforce that the gate binds review and host checks to the exact `combined_head_sha` (refusing approval/promotion if full gate evidence is only on an individual pre-combination SHA or a stale tree).
  - Persist the latest `StructuredFailureReceipt` JSON on PR gate escalation/refusal (e.g. nullable `failure_receipt_json` column on `pr_gates` with backwards-compatible SQLite migration in `stage2.rs`, keeping `all_project_tables_are_classified_and_deleted` green if any table is added) and populate it on `TargetMoved`, `MergeConflict`, `ScopeViolation`, `HostCheckFailed`, `ReviewBlocked`, and `PolicyRefused`.
- Real-path tests in a new file `crates/polyclave-hub/src/pr_gate/tests/stage_combination.rs` (wired with 1 line in `pr_gate/tests.rs` — keep `pr_gate/tests.rs` under 400,000 bytes!):
  - Stage branch with 2 ticket candidates calls `verify_stage_combination()`, requires full gate on `combined_head_sha`, refuses approval when only an individual ticket SHA was checked, and allows approval once full gate passes on `combined_head_sha`.
  - Conflict or moved target persists a `StructuredFailureReceipt` with `FailureCategory::MergeConflict` / `TargetMoved`, `affected_paths` or `expected_sha`/`observed_sha`, and leaves repo refs untouched.
- Paths: `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/`, `crates/polyclave-hub/src/stage_delivery.rs`.

**S2-A2 `feat(daemon): expose stage combination verification and structured failure receipts over HTTP`**

- In `bins/polyclaved/src/hub_api.rs` and `bins/polyclaved/src/hub_api/http.rs`:
  - Add `POST /api/pr-gates/stage-combination` (behind local auth + `can_manage_ticket()`, `#[serde(deny_unknown_fields)]`) accepting `{ repo_cwd, target, candidates }` and invoking S2-A1's `pr_gate` stage-combination verifier, returning `200` with `StageCombinationResult` (`combined_head_sha`, `combined_tree_sha`, `requires_full_gate_on_combined_sha`) or `409` with the `StructuredFailureReceipt` JSON body on conflict/moved target.
  - Expose `GET /api/pr-gates/{id}/failure-receipt` (behind local auth) returning the persisted `StructuredFailureReceipt` (or `null` when none), without altering `generated/proto.ts` unless needed.
- Real-path HTTP tests in a new file `bins/polyclaved/src/hub_api/tests/stage_combination.rs` (wired with 1 line in `bins/polyclaved/src/hub_api/tests.rs` — keep `tests.rs` under 400,000 bytes!):
  - `POST /api/pr-gates/stage-combination` verifies 2-ticket stage combination end-to-end, returns `requires_full_gate_on_combined_sha: true`, returns `409` with `StructuredFailureReceipt` on conflict or moved target, and enforces auth/owner checks.
  - `GET /api/pr-gates/{id}/failure-receipt` returns persisted failure receipt after a refusal/escalation.
- Paths: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api/tests/`.

## Budget, trial limits (Stage 2)

| Line | Limit |
|---|---:|
| Worker | 35 |
| Review (task + stage) | 25 |
| Infrastructure faults | 4 |
| All | 64 |

The lead raises a limit itself if needed and records the reason in `HANDOFF.md`. Stage review reserves 1 full review + up to 2 incremental re-reviews per D19.
