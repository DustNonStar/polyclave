# Batch 6A Task A (`agy`) + Task B1 (`dsh`) Merge — Independent Review (Gemini 4 Hydrogen High)

Scope: merge commit `fd97563` on `dot/batch6a-dsh-v2`, merging Task B1 (`dot/batch6a-dsh`, head `169d1cc`) onto Task A (`213fcf2`), plus `PLAN-ISSUES.md:3-15` ("merging Task B1 (`dsh`) onto Task A (`agy`)").
Inspected diffs against both parents (`213fcf2..fd97563` and `169d1cc..fd97563`) and against merge base `ccc627b` across all six conflicted files: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-store/src/hub.rs`, `crates/polyclave-adapters/tests/worker.rs`, and `PLAN-ISSUES.md` (as well as verifying that all 12 non-conflicting Task B1 files match `169d1cc` and no other Task A files were altered).

## Verdict

`APPROVE WITH NITS`

Counts: **High: 0 | Medium: 0 | Low: 0 | Nits: 3**

All Task A (`agy` over ACP) and Task B1 (`dsh` Worker, Hub, and PR Gate reviewer) behaviours are preserved intact across the merge, the refactored `CliOutputCollector::push_line` is semantically equivalent to B1's inline loop without affecting Codex, Claude, or Agy parsing, and all test edits match the authorized changes recorded in `PLAN-ISSUES.md`.

## Checklist Verification

1. **Completeness — Task A and Task B1 behaviours preserved (`PASS`)**
   - **Task A (`agy` over ACP):**
     - Early return to `run_agy_one_shot` in `OneShotCliModelProvider::complete`: `bins/polyclaved/src/hub_api.rs:388-399`.
     - `PermissionPolicy::HostToolsOnly` with `strict_resume: true` for Hub in `SupervisedCli::prepare_launch`: `crates/polyclave-hub/src/cli_provider.rs:530-548`; `PermissionPolicy::DenyAll` with `mcp_url: None` and `CancelBridgeOnDrop` for one-shot reviewer in `run_agy_one_shot`: `bins/polyclaved/src/hub_api.rs:220-283`.
     - No `agy` MCP config file on disk: `crates/polyclave-hub/src/cli_provider.rs:474-476` and `bins/polyclaved/src/hub_api.rs:243` both remove stale `mcp_config.json`, and `crates/polyclave-hub/src/cli_provider.rs:459-485` writes no `mcp-turn-*.json` for `Vendor::Agy`.
     - `reviewer_cli_name(Vendor::Agy)` returns `Some("agy")`: `bins/polyclaved/src/hub_api.rs:758`.
     - `HostReviewerExecutor::check_available` resolves via `override_for` / `resolve_cli`: `bins/polyclaved/src/hub_api.rs:686-699, 771-780` (and `resolve_provider` passes `override_for` to `OneShotCliModelProvider::from_vendor_with_executable` at `bins/polyclaved/src/hub_api.rs:739-748`).
     - `agy_cli` Hub session kind, council participant resolution, built-in profile, and usage mapping: `bins/polyclaved/src/hub_api.rs:1487-1491, 2457-2471` and `crates/polyclave-store/src/hub.rs:474, 722, 782`.
   - **Task B1 (`dsh` Worker, Hub, and PR Gate reviewer):**
     - `dsh` model-only `--patch` overlay and `KillReviewOnDrop` (`take_and_kill`, child slot published before stdin write, `cancelled` check, `drop(guard)`): `bins/polyclaved/src/hub_api.rs:298-322, 400-540, 614-633`.
     - Completed-`final` rule in both PR Gate reviewer (`bins/polyclaved/src/hub_api.rs:480-540`: `saw_error`, `saw_final_success`, `dsh_final_text` fallback gated on `AgentEvent::Finished { success: true }`, `status.success() && !saw_error && (vendor != Vendor::Dsh || saw_final_success)`, and `!success && (vendor == Vendor::Dsh || text.trim().is_empty())`) and Hub `CliOutputCollector` (`crates/polyclave-hub/src/cli_provider.rs:672, 760-770, 817-838, 856`: `done` starts `false`, `dsh_final_session`/`dsh_final_text` applied only when `success`, `finish` fails closed on `status != 0 || !self.done`).
     - `dsh` missing-thread (`error.message` and `final.text`), activity (`thinking`/`text`/`tool_call`/`tool_result`), and usage (`final`) handling: `crates/polyclave-hub/src/cli_provider.rs:711-724, 745-759, 780-787`.
     - `terminal` (and `finish_error`) removing `dsh-patch-turn-*.yml` and `mcp-turn-*.json`: `crates/polyclave-hub/src/cli_provider.rs:661-665` and `bins/polyclaved/src/hub_api.rs:2661-2665`.
     - Model normalization via `dsh_model_override`: `crates/polyclave-adapters/src/dsh.rs:106, 151-155`, `crates/polyclave-hub/src/cli_provider.rs:480`, and `bins/polyclaved/src/hub_api.rs:402`.
     - No `POLYCLAVE_MCP_TOKEN` in `dsh` environment: `crates/polyclave-adapters/src/dsh.rs:114-118`, `crates/polyclave-hub/src/cli_provider.rs:514-520`, and `bins/polyclaved/src/hub_api.rs:457-461`.
     - `dsh_cli` Hub session kind, council participant resolution, built-in profile, and usage mapping: `bins/polyclaved/src/hub_api.rs:1492-1496, 2457-2471` and `crates/polyclave-store/src/hub.rs:474, 723, 780`.
     - Non-conflicting B1 files (`bins/polyclaved/tests/dsh_hub.rs`, `crates/polyclave-adapters/src/dsh.rs`, `crates/polyclave-adapters/src/mcp.rs`, `crates/polyclave-core/src/{recovery,runner,runs}.rs`, `crates/polyclave-core/tests/{recovery,worker}.rs`) have empty diffs against `169d1cc`, and `crates/polyclave-adapters/src/lib.rs` differs from `169d1cc` only by Task A's N2 removal of `agy_args`/`agy_worker` re-exports (`crates/polyclave-adapters/src/lib.rs:9`).

2. **`CliOutputCollector::push_line` equivalence and isolation (`PASS`)**
   - `CliOutputCollector::push_line` (`crates/polyclave-hub/src/cli_provider.rs:692-842`) preserves B1's per-line scoping of `dsh_final_session` and `dsh_final_text` (`cli_provider.rs:708-709`) so values never leak across lines.
   - `dsh_final_session`, `dsh_final_text`, and `final.text` missing-thread detection (`cli_provider.rs:719-724, 760-770`) are guarded by `self.vendor == Vendor::Dsh`.
   - Adding `|| v["message"].as_str().is_some_and(is_missing_thread_text)` on `v["type"] == "error"` (`cli_provider.rs:715`), `"thinking" | "text" | "tool_call" | "tool_result"` in `saw_activity` (`cli_provider.rs:752-755`), and `"final"` in usage extraction (`cli_provider.rs:782`) matches `169d1cc` and does not affect Codex (`thread.started`/`item.*`/`turn.completed`/`error`), Claude (`system`/`assistant`/`stream_event`/`result`), or Agy (ACP bridge emits `"event"` payloads, never `"type"`, and `CliOutputCollector::finish` retains Task A's `self.vendor != Vendor::Agy` guard on `stderr_text` at `cli_provider.rs:853`).

3. **Test edits and test preservation (`PASS`)**
   - `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile` (`bins/polyclaved/src/hub_api/tests.rs:2431-2512`): keeps Task A's `host_missing`/`host_with_agy` structure, adds `(Vendor::Dsh, dir.path().join("missing-dsh"))` overrides to both so `Dsh` still refuses where Task A expected, and preserves B1's final fake-`dsh` check via `host_missing.with_cli_override(Vendor::Dsh, fake_dsh)`.
   - `agy_reviewer_availability_and_cli_name_work_without_loopback` (`bins/polyclaved/src/hub_api.rs:2961-3008`): updates `reviewer_cli_name(Vendor::Dsh)` to `Some("dsh")`, adds `(Vendor::Dsh, dir.path().join("missing-dsh"))` to `host_missing` (still asserting `Err(Error::Credential)`), and updates `host_ok.check_available(&spec(Vendor::Dsh))` to `.unwrap()`.
   - `vendor_daemon_reviewer_and_profile_matrix_covers_all_four_vendors` (`bins/polyclaved/src/hub_api.rs:3489-3504`): updates `(Vendor::Agy, None)` to `(Vendor::Agy, Some("agy"))` and asserts `profiles.iter().any(|p| p["kind"] == cap.hub_provider_kind)` for all four vendors.
   - No other pre-existing test changed in the merge; `crates/polyclave-adapters/tests/worker.rs:46-110, 489-604` retains both Task A's ACP updates and Task B1's `--patch` / no-token updates; Task B1's `hub_api.rs` tests (`bins/polyclaved/src/hub_api.rs:3328-3700`) and all Task A tests (`bins/polyclaved/src/hub_api.rs:2961-3326`, `crates/polyclave-hub/src/cli_provider.rs:1159-1309, 1572-1909`, `crates/polyclave-store/src/hub.rs:864-900`) are intact.

4. **Dead code, duplicate helpers, and unreachable arms (`PASS`)**
   - No dead code, duplicated logic, or compiler/Clippy warnings were introduced by the merge; `cargo clippy --locked -p polyclaved -p polyclave-hub -p polyclave-store -p polyclave-adapters -p polyclave-core --all-targets -- -D warnings` passes with exit 0.

## Nits

1. **Unreachable `None` fallback branches after `reviewer_cli_name` covers all four vendors (`bins/polyclaved/src/hub_api.rs:739-761, 1522-1530`)**
   - `reviewer_cli_name(vendor)` now returns `Some(...)` for all four `Vendor` variants (`Codex`, `Claude`, `Agy`, `Dsh`), so `Err(Error::Credential)` at `hub_api.rs:749` and `Err(Error::Profile)` at `hub_api.rs:1529` are unreachable unless a future vendor has no CLI. Keeping `Option<&'static str>` avoids rewriting the existing test assertions (`reviewer_cli_name(vendor), Some(...)`).
2. **Test-constructor style asymmetry (`bins/polyclaved/src/hub_api.rs:329-337, 667-684` vs `bins/polyclaved/src/hub_api/tests.rs:2445-2509`)**
   - `OneShotCliModelProvider::from_vendor_with_bin` (`#[cfg(test)]`) is a one-line wrapper over `from_vendor_with_executable` retained for B1's appended tests, while Task A's tests call `from_vendor_with_executable` directly; similarly, `HostReviewerExecutor` is built via struct literal in `hub_api/tests.rs:2445-2460` and mutated via `.with_cli_override(...)` at `hub_api/tests.rs:2509`. Both are clean delegating forms with no duplicated logic.
3. **Omitted B1 comment on `CliOutputCollector::done` (`crates/polyclave-hub/src/cli_provider.rs:672`)**
   - Moving `done` into `CliOutputCollector` omitted B1's inline rationale comment explaining that `dsh` can exit zero on an incomplete turn without a terminal event.

## Verification Ledger

- **Checks run in review sandbox (with a temporary `--target-dir`):**
  - `cargo fmt --all -- --check` — passed (exit 0).
  - `git diff --check 213fcf2 fd97563` and `git diff --check 169d1cc fd97563` — passed (exit 0, no whitespace or conflict-marker issues).
  - `cargo clippy --locked -p polyclaved -p polyclave-hub -p polyclave-store -p polyclave-adapters -p polyclave-core --all-targets -- -D warnings` — passed (exit 0). (Workspace-wide `cargo clippy` hit sandbox `PermissionDenied` on `apps/polyclave-app/src-tauri/build.rs` icon directory creation.)
  - `cargo test --locked -p polyclave-store -- provider_inventory_tests` — 2/2 passed (7 filtered out).
  - `cargo test --locked -p polyclave-adapters --test worker -- --skip seatbelt` — 18/18 non-seatbelt tests passed (5 seatbelt tests filtered out).
  - `cargo test --locked -p polyclave-hub --lib -- cli_provider::` — 10/10 passed (129 filtered out).
  - `cargo test --locked -p polyclaved --bin polyclaved -- stage2_host_executors_tests host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile` — 13/13 passed (96 filtered out).
