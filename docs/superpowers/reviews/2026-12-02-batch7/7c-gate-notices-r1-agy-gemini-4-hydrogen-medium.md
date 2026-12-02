# Blind Code Review: Batch 7c — Host PR Gate Notices (`21513a1`)

- **Target commit:** `21513a1` (`70c99d6..21513a1`) on `dot/batch7c-gate-notices`
- **Reviewer:** Antigravity (`agy` / Gemini 4 Hydrogen Medium)
- **Date:** 2026-12-02
- **Verdict:** **PASS (Approve)** — No blocking or non-blocking defects found in the commit.

## 1. Scope & Diff Inspection

Inspected `git show 21513a1` and the touched files:

- `crates/polyclave-hub/src/pr_gate.rs:1003-1007`: Updated `enqueue_hub_notice` from `store.hub_enqueue(hub_id, intent, text)` to `store.hub_enqueue_external(hub_id, intent, text)`. All 19 `enqueue_hub_notice` call sites in `crates/polyclave-hub/src/pr_gate.rs` (including `close_settled_ticket`, `escalate`, auto-merge warnings, and pause reconciliation) now route through the host observation channel (`source='host'`, `metadata_json = {"kind": "scm_observation"}`).
- `crates/polyclave-hub/src/pr_gate.rs:2992-3049`: Added `gate_escalation_and_ticket_close_are_host_observations`, which exercises both `escalate` and `close_settled_ticket` and verifies:
  - `notice.source == "host"`
  - `notice.metadata == Some(json!({"kind": polyclave_store::HOST_OBSERVATION_KIND}))`
  - `crate::provider::prompt_text(&notice)` prefixes `[host observation, not from the user] `
  - Both `store.hub_ticket(...)` (`Error::ConflictError`) and `store.hub_ticket_precise(...)` (`Error::TicketMessageNotFound`) reject the notices as Ticket bases.
- `bins/polyclaved/src/hub_api.rs`: Updated all 4 host-generated PR gate notices in `Hub` from `.hub_enqueue(...)` to `.hub_enqueue_external(...)`:
  - `bins/polyclaved/src/hub_api.rs:1714` (`pr_gate:{gate_id}:local_approved`)
  - `bins/polyclaved/src/hub_api.rs:1774` (`pr_gate:{gate_id}:failed`)
  - `bins/polyclaved/src/hub_api.rs:1896` (`pr_gate_offer:{id}`)
  - `bins/polyclaved/src/hub_api.rs:1937` (`pr_gate_auto_failed:{id}`)
- `PLAN-ISSUES.md:561-563`: Marked `Host gate notices still reach the Hub as source='user'` as `[detail, resolved]` with an accurate resolution note.

## 2. Call-Site Audit (`hub_enqueue` vs `hub_enqueue_external`)

Searched all `hub_enqueue` and `enqueue_hub_notice` occurrences across `crates/` and `bins/`:

- **User-authored input preserved:** `bins/polyclaved/src/hub_api/http.rs:566` (`store.hub_enqueue(&session, &input.request_id, &input.text)`) remains untouched as `source='user'`.
- **Missed PR gate notices:** None found. Every `enqueue_hub_notice` call in `crates/polyclave-hub/src/pr_gate.rs` and every `pr_gate*` notice in `bins/polyclaved/src/hub_api.rs` now uses `hub_enqueue_external`.
- **Other `hub_enqueue` call sites (out of PR-gate scope):**
  - `bins/polyclaved/src/hub_api.rs:1214` is inside `#[cfg(test)]` helper `spawn_test_live_turn`.
  - `crates/polyclave-hub/src/council.rs:539` (`council:{id}:awaiting`) is a council escalation notice, outside the PR-gate scope of this commit.

## 3. Test Execution (under `agy` macOS Seatbelt profile)

### Required Checks
- `cargo test -p polyclave-hub pr_gate`: **77 passed, 0 failed, 0 ignored** (83 filtered out) in 7.69s. Includes `pr_gate::tests::gate_escalation_and_ticket_close_are_host_observations`.
- `cargo test -p polyclaved offer_recovery`: **1 passed, 0 failed, 0 ignored** in unit tests (`src/main.rs`, 132 filtered out) in 0.36s; integration binaries `tests/cancel_staging.rs` (0 passed, 1 filtered out) and `tests/dsh_hub.rs` (0 passed, 2 filtered out).

### Additional Regression Checks
- `cargo test -p polyclave-hub` (full crate): **160 passed, 0 failed, 0 ignored** in 7.18s (doc-tests: 0). No hub tests were broken by `source='host'` on gate notices.
- `cargo test -p polyclaved gate_offer`: **2 passed, 0 failed, 0 ignored** (`unverified_done_run_has_no_gate_offer`, `done_gate_offer_is_idempotent_and_disabled_by_default`, 131 filtered out) in 0.37s.
- `cargo test -p polyclaved` (full crate): Timed out/stalled in `stage2_host_executors_tests` (`agy_one_shot_reviewer_times_out_and_cancels_stalled_child` and `cancelling_a_one_shot_dsh_review_kills_it_and_removes_the_overlay`) under the nested Seatbelt environment and was cancelled. Three `hub_api::tests` failures were observed and verified unrelated to `21513a1`:
  - `pr_gate_revision_turns_a_verified_run_into_a_new_attempt_with_its_own_receipt` and `completion_sink_offers_gate_once_per_settled_run`: both failed at `run_turn` with `status: NeedsReview, detail: Some("a writer may still have access to the old Attempt")` due to the `agy` Seatbelt sandbox environment.
  - `pr_gate_is_async_enforces_i1_recovers_stalled_and_merges_clean_pr`: failed at `bins/polyclaved/src/hub_api/tests.rs:6131` with `Refused("cannot open a PR gate for a closed ticket")` after the earlier merge at line 6111 auto-closed the ticket (pre-existing behavior, unrelated to `source='host'`).

### Verification on `16bb529`
- `cargo test -p polyclaved pr_gate_is_async_enforces_i1_recovers_stalled_and_merges_clean_pr` (under `agy` macOS Seatbelt profile on `16bb529`): **1 passed, 0 failed, 0 ignored** (`hub_api::tests::pr_gate_is_async_enforces_i1_recovers_stalled_and_merges_clean_pr`, 133 filtered out) in 0.66s; integration binaries `tests/cancel_staging.rs` (0 passed, 1 filtered out) and `tests/dsh_hub.rs` (0 passed, 2 filtered out). Confirmed the stalled gate recovery test fix passes on `16bb529`.
