# Batch 6A Task B1 (`dsh`) — Round-2 Independent Review (Gemini 4 Hydrogen High)

Scope: branch `dot/batch6a-dsh`, commit `5556834` (`fix(dsh): require completed final, clean overlays on every exit, cancel one-shot reviews`), primary diff `15ece07..5556834`, plus interaction re-check across `ccc627b..5556834`.
References: the two round-1 reports in the same directory (`task-b1-r1-*`, Hydrogen and Codex), and `PLAN-ISSUES.md:1-29`.

## Verdict

`APPROVE WITH NITS`

Counts: **High: 0 | Medium: 0 | Low: 0 | Nits: 3**

All six lead-required fixes are implemented cleanly, the Round-1 High/Medium/Low blockers are resolved, and no regressions were introduced to Codex, Claude, or Agy paths.

## Lead Fix Verification

1. **`parse_dsh` strict `final.reason.kind == "completed"` and removal of string blocklist (`PASS`)**
   - `dsh_final_completed` (`crates/polyclave-adapters/src/dsh.rs:130-136`) checks `final_event.get("reason").and_then(|reason| reason.get("kind")).and_then(Value::as_str) == Some("completed")`. `reason: null`, missing `reason`, string `reason`, `{"kind":"error", ...}`, and any unknown `kind` all evaluate to `false` (fail closed).
   - `parse_dsh` (`crates/polyclave-adapters/src/dsh.rs:175-177`) maps `"final"` to `Some(AgentEvent::Finished { success: dsh_final_completed(&v) })`.
   - `dsh_final_failure_text` (`crates/polyclave-adapters/src/dsh.rs:140-147`) extracts `reason.error.message` first, falling back to `text`.
   - `reported_worker_error` (`crates/polyclave-core/src/runner.rs:832-834`) delegates to `polyclave_adapters::dsh_final_completed` and `polyclave_adapters::dsh_final_failure_text`. The old `is_dsh_failure_reason` string blocklist and its duplicate in `runner.rs` are completely removed.
   - **Proving tests:** `parse_dsh_handles_real_headless_json_events` (`crates/polyclave-adapters/tests/worker.rs:1529-1560`) and `reported_worker_error_reads_cli_failures_from_stdout_json` (`crates/polyclave-core/src/runner.rs:953-968`).

2. **PR Gate reviewer and Hub paths succeed for `dsh` only on completed `final` AND exit 0 (`PASS`)**
   - **PR Gate reviewer (`OneShotCliModelProvider`):** `bins/polyclaved/src/hub_api.rs:329-389` tracks `saw_error` and `saw_final_success`. Only `AgentEvent::Finished { success: true }` sets `saw_final_success = true`, while `AgentEvent::Finished { success: false }` sets `saw_error = true`. `success` requires `status.success() && !saw_error && (vendor != Vendor::Dsh || saw_final_success)` (`hub_api.rs:379-380`), and `!success && (vendor == Vendor::Dsh || text.trim().is_empty())` returns `Err(Error::NotStarted)` (`hub_api.rs:387-389`). Streamed `text` plus exit `0` without a completed `final` fails closed.
   - **Hub (`SupervisedCli::execute`):** `crates/polyclave-hub/src/cli_provider.rs:577,700-755` initializes `done = false`, updates `done = success` on `AgentEvent::Finished { success }`, and rejects `if status != 0 || !done` (`cli_provider.rs:738-755`). Fallback `dsh_final_session` and `dsh_final_text` are applied only inside `if success` (`cli_provider.rs:702-725`).
   - **Proving tests:** `one_shot_dsh_review_requires_a_completed_final` (`bins/polyclaved/src/hub_api.rs:2952-3021`, passed in sandbox) and `dsh_hub_requires_a_completed_final_or_fails_closed` (`bins/polyclaved/tests/dsh_hub.rs:210-277`, verified by inspection; blocked in worker sandbox by supervisor spawn).

3. **Worker `step` error path removes turn files (`PASS`)**
   - `TurnRunner::execute` (`crates/polyclave-core/src/runner.rs:351-356`) calls `let _ = self.remove_turn_files(turn);` in the `Err(err)` arm alongside `self.revoke(turn)`.
   - `remove_turn_files` (`crates/polyclave-core/src/runner.rs:779-783`) removes `mcp-turn-<turn>.json`, `dsh-patch-turn-<turn>.yml`, and `turn-<turn>.released`.
   - **Proving test:** `a_turn_that_fails_during_finalization_leaves_no_dsh_overlay` (`crates/polyclave-core/tests/worker.rs:1454-1497`, passed in sandbox), which triggers a failure in `release_present` after the overlay exists and verifies no `dsh-patch-turn-*` or `mcp-turn-*` files remain.

4. **One-shot review cancellation kills child and removes overlay promptly (`PASS`)**
   - `KillReviewOnDrop` (`bins/polyclaved/src/hub_api.rs:170-185`) atomically stores `cancelled = true` (`Release`), calls `take_and_kill(&self.child)`, and removes `self.overlay`. `take_and_kill` (`hub_api.rs:188-194`) takes `Option<Child>` out of the `Mutex` before calling `child.kill()` and `child.wait()`, preventing double-kill or double-wait against normal completion at `hub_api.rs:371-375`.
   - `OneShotCliModelProvider::complete` (`bins/polyclaved/src/hub_api.rs:251-386`) constructs `guard` immediately after writing the `0600` overlay, publishes `Some(child)` into `slot` before checking `cancelled.load(Acquire)` (`hub_api.rs:319-323`) and before writing stdin, and drops `guard` on completion, error, or future abort. If dropped while `stdin.write_all` or stdout reading is blocked, `child.kill()` closes the pipes so `spawn_blocking` unblocks and exits.
   - **Codex/Claude compatibility:** `patch_path` is `None` for non-`Dsh` vendors (`hub_api.rs:251-270`), `saw_final_success` is gated on `vendor != Vendor::Dsh` (`hub_api.rs:380`), and `!success && (vendor == Vendor::Dsh || text.trim().is_empty())` preserves existing Codex/Claude reply semantics (`hub_api.rs:387`).
   - **Proving test:** `cancelling_a_one_shot_dsh_review_kills_it_and_removes_the_overlay` (`bins/polyclaved/src/hub_api.rs:3025-3114`, passed in sandbox), synchronized via `broadcast` event delivery (`ProviderEvent::Text`) and a `mkfifo` gate with zero fixed sleeps.

5. **`dsh_worker` normalizes empty, whitespace, and `default` models (`PASS`)**
   - `dsh_model_override` (`crates/polyclave-adapters/src/dsh.rs:151-155`) trims the model and filters out empty strings and `"default"`.
   - Shared across `dsh_worker` (`dsh.rs:106`), `SupervisedCli::execute` (`crates/polyclave-hub/src/cli_provider.rs:469`), and `OneShotCliModelProvider::complete` (`bins/polyclaved/src/hub_api.rs:251`).
   - **Proving test:** `dsh_worker_normalizes_blank_and_default_models_to_no_model_entry` (`crates/polyclave-adapters/tests/worker.rs:1384-1445`, passed in sandbox).

6. **`POLYCLAVE_MCP_TOKEN` removed from `dsh` Worker and Hub env; other vendors unchanged (`PASS`)**
   - `dsh_worker` (`crates/polyclave-adapters/src/dsh.rs:114-119`) and `SupervisedCli::execute` (`crates/polyclave-hub/src/cli_provider.rs:503-509`) set only `DSH_HOME` and `DSH_PERMISSION_MODE`; `OneShotCliModelProvider::complete` (`bins/polyclaved/src/hub_api.rs:306-310`) calls `.env_remove("POLYCLAVE_MCP_TOKEN")`.
   - Codex (`crates/polyclave-adapters/src/codex.rs:101`, `crates/polyclave-hub/src/cli_provider.rs:480`), Agy (`crates/polyclave-adapters/src/agy.rs:70,108`, `crates/polyclave-hub/src/cli_provider.rs:501`), and Claude (`crates/polyclave-adapters/src/claude.rs:410-416`, `crates/polyclave-hub/src/cli_provider.rs:482-497`) remain unchanged.
   - **Proving tests:** `agy_and_dsh_worker_reject_overlapping_write_roots_and_prepare_env` (`crates/polyclave-adapters/tests/worker.rs:613-628`), `dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused` (`crates/polyclave-adapters/tests/worker.rs:931-934`), `one_shot_cli_provider_dsh_uses_read_only_and_model_only_patch` (`bins/polyclaved/src/hub_api.rs:2823,2872`), `dsh_worker_end_to_end_stages_and_submits_with_strict_fake` (`crates/polyclave-core/tests/worker.rs:1311`), and `dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl` (`bins/polyclaved/tests/dsh_hub.rs:111`).

## Contract, Hygiene, and `ccc627b..5556834` Interaction Checks

- **Authorized test changes:** `agy_and_dsh_worker_reject_overlapping_write_roots_and_prepare_env` (`crates/polyclave-adapters/tests/worker.rs:622-624`) changed only the `dsh_cmd` `POLYCLAVE_MCP_TOKEN` assertion, matching `PLAN-ISSUES.md:3-11` while keeping the `agy` assertion intact. All other modified pre-existing tests across `ccc627b..5556834` match `PLAN-ISSUES.md:13-29`.
- **Test integrity:** No other pre-existing test was weakened, renamed, skipped, or deleted. No fixed sleeps were added in `ccc627b..5556834`.
- **Token isolation:** Across Worker, Hub, and Reviewer, the `dsh` token is written only into `0600` `--patch` YAML overlays (`write_private_file`) and never appears in `argv`, environment variables, logs, or events (`crates/polyclave-core/src/runner.rs:419,499,575-582,841-887`; `crates/polyclave-hub/src/cli_provider.rs:476,599,742-746`).
- **`git diff ccc627b..5556834 --check`:** passed (exit 0).

## Nits

1. **Non-sticky `done` flag and missing-thread check on `final` error text (`crates/polyclave-hub/src/cli_provider.rs:620-625,700-701`)**
   - In `SupervisedCli::execute`, `done = success;` would flip back to `true` if a `Finished { success: false }` (`error`) event were followed by a `Finished { success: true }` event, unlike `OneShotCliModelProvider`'s sticky `saw_error` flag. Also `:620-625` checks `v["text"]` rather than `dsh_final_failure_text(&v)` for `is_missing_thread_text`.
2. **Short-circuiting in `remove_turn_files` (`crates/polyclave-core/src/runner.rs:779-783`)**
   - `remove(&tmp_config_path)?` runs before `remove(&tmp_dsh_patch_path)?`. If removing an earlier file ever returned a non-`NotFound` error, later files would be skipped. Unlikely in practice because `tmp_config_path` is host-created, and `NotFound` returns `Ok(())`.
3. **Cancel check after `cmd.spawn()` (`bins/polyclaved/src/hub_api.rs:314-323`)**
   - If the future is dropped before the `spawn_blocking` closure starts, `cmd.spawn()` still executes once before `cancelled.load(Acquire)` triggers `take_and_kill(&slot)`. Checking `cancelled` before `cmd.spawn()` would avoid spawning at all when pre-cancelled.

## Verification Ledger

- **Passed in review sandbox (using `--target-dir` in `/tmp`):**
  - `cargo fmt --all -- --check` — passed (exit 0).
  - `cargo clippy --locked -p polyclave-adapters -p polyclave-core -p polyclave-hub -p polyclave-store -p polyclaved --all-targets -- -D warnings` — passed (exit 0).
  - `cargo test --locked -p polyclave-adapters -- --skip seatbelt` — 9/9 `acp_bridge`, 11/11 `mcp`, 18/18 non-seatbelt `worker` tests passed (5 seatbelt tests skipped).
  - `cargo test --locked -p polyclave-core --lib` — 5/5 passed.
  - `cargo test --locked -p polyclave-core --test git` — 9/9 passed.
  - `cargo test --locked -p polyclave-core --test recovery` — 21/21 passed.
  - `cargo test --locked -p polyclave-core --test worker a_turn_that_fails_during_finalization_leaves_no_dsh_overlay` — 1/1 passed.
  - `cargo test --locked -p polyclave-store` — 8/8 lib, 36/36 `store` passed.
  - `cargo test --locked -p polyclave-hub --lib` — 85/85 non-network tests passed (50 loopback/HTTP mock tests failed due to sandbox network restriction).
  - `cargo test --locked -p polyclaved --bin polyclaved` — 88/101 passed (including `one_shot_dsh_review_requires_a_completed_final`, `cancelling_a_one_shot_dsh_review_kills_it_and_removes_the_overlay`, `one_shot_cli_provider_dsh_uses_read_only_and_model_only_patch`, `one_shot_cli_provider_and_cli_council_participants_work`, `one_shot_cli_args_passes_reasoning_effort_for_codex_and_claude`, `vendor_daemon_reviewer_and_profile_matrix_covers_all_four_vendors`, `council_participants_include_a_dsh_manager`, and `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile`; 13 loopback/subprocess-build tests failed due to sandbox restrictions).
- **Blocked by worker sandbox (must remain verified on host/CI):**
  - `cargo test --locked -p polyclave-core --test worker dsh_worker_end_to_end_stages_and_submits_with_strict_fake` (failed with `NeedsReview` / `"a writer may still have access to the old Attempt"` due to sandbox restrictions on loopback HTTP / supervisor execution).
  - `cargo test --locked -p polyclaved --test dsh_hub` (2 tests failed with `Error::Transport` due to sandbox restrictions on `polyclaved` supervisor spawn).
  - Live `dsh` CLI / native macOS & Windows CI execution.
