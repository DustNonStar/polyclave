# Batch 6A Task B1 (`dsh`) — Round-1 Independent Review (Gemini 4 Hydrogen High)

Scope: branch `dot/batch6a-dsh`, commit `aa53164` (`feat(dsh): wire host staging, mcp injection, model selection, hub and reviewer`), diff `ccc627b..aa53164`.
Spec: `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6a.md` ("Task B1") and `PLAN-ISSUES.md:3-31` (Step B0 findings and authorized Task B1 test updates).

## Verdict

`APPROVE WITH NITS`

Counts: **High: 0 | Medium: 0 | Low: 2 | Nits: 3**

## Checklist Audit

1. **Secrets & overlay lifecycle (`PASS`, 1 Low)**
   - **No token in argv/logs/events:** `dsh_args_with_patch` (`crates/polyclave-adapters/src/dsh.rs:73-100`), `args_with_effort` (`crates/polyclave-hub/src/cli_provider.rs:175-192`), and `one_shot_cli_args_with_patch` (`bins/polyclaved/src/hub_api.rs:414-433`) pass only `--patch <path>`, never the token. Worker stdout/stderr/event redaction covers `token` (`crates/polyclave-core/src/runner.rs:416,496,545,572,578`); Hub stdout/stderr redaction covers `claim.turn_credential()` (`crates/polyclave-hub/src/cli_provider.rs:478,596,740-743`).
   - **Overlay path & atomic `0600` creation:** Worker uses `state_dir/tmp/dsh-patch-turn-<turn_id>.yml` (`crates/polyclave-adapters/src/lib.rs:156-160`), Hub uses `self.tmp/dsh-patch-turn-<claim.id>.yml` (`crates/polyclave-hub/src/cli_provider.rs:451-452`), and Reviewer uses `<state>/tmp/dsh-oneshot-<uuid>.yml` (`bins/polyclaved/src/hub_api.rs:244-253`). All use `polyclave_os::write_private_file`, which creates the file atomically with `create_new(true)` and `mode(0o600)` on Unix (`crates/polyclave-os/src/unix.rs:121-129`) and `only_current_user` ACL + `CREATE_NEW` on Windows (`crates/polyclave-os/src/windows.rs:683-699`), avoiding any world-readable window.
   - **Cleanup on completion/error/cancellation:** Hub uses an RAII `Cleanup` drop guard constructed before `write_private_file` (`crates/polyclave-hub/src/cli_provider.rs:457,878-888`) plus `terminal()` (`cli_provider.rs:759-763`) and `finish_error()` (`bins/polyclaved/src/hub_api.rs:2391-2393`); Reviewer uses `RemoveFileOnDrop` (`bins/polyclaved/src/hub_api.rs:164-171,234,253`); Worker removes via `remove_turn_files` (`crates/polyclave-core/src/runner.rs:329,685,776-780`) and `TurnRunner::recover` (`crates/polyclave-core/src/recovery.rs:200-203`). See Low #1 for the `step` `Err` path in `runner.rs`.
   - **Isolated `DSH_HOME`:** `prepare_isolated_home` (`crates/polyclave-adapters/src/lib.rs:207-247`) links only `auth.json`, `credentials.json`, and `skills` into `<state_dir>/isolated-homes/dsh` without modifying `~/.dsh`. `DSH_HOME` is set to `isolated_home` in Worker (`dsh.rs:112`), Hub (`cli_provider.rs:506`), and Reviewer (`hub_api.rs:280`).

2. **Launch shape & YAML safety (`PASS`, 1 Low)**
   - **Launcher flag ordering:** `--profile headless [--patch <overlay>]` precedes all headless app flags (`--json`, `--permission-mode`, `--approval-policy`, `--add-dir`, `--session-id`, `-`) in Worker (`dsh.rs:78-99`), Hub (`cli_provider.rs:176-191`), and Reviewer (`hub_api.rs:415-432`).
   - **Overlay structure:** `render_dsh_patch_yaml` (`dsh.rs:26-65`) emits `- id: agent-default-model` with `provider: deepseek-official` and `model`, and top-level `- insert:` (without `id:`) containing `id: mcp-polyclave`, `name: '@deepseek-ai/dsh-mcp-client'`, `transport: streamable-http`, `serverName: polyclave`, `url`, `headers.Authorization`, `startupTimeoutMs: 5000`, `failOnStartupError: true` — matching Step B0 (`PLAN-ISSUES.md:24-29`).
   - **YAML quoting/escaping:** `yaml_quote` (`dsh.rs:13-18`) rejects all control characters (`char::is_control`) and formats via `serde_json::to_string`, preventing YAML structure injection via URL, token, or model strings. See Low #2 for `"default"`/`""` model normalization in `dsh_worker`.

3. **Permission modes (`PASS`)**
   - **Worker:** `--permission-mode workspace-write` (`dsh.rs:85-86`) and `DSH_PERMISSION_MODE=workspace-write` (`dsh.rs:113`).
   - **Hub:** `--permission-mode read-only` (`cli_provider.rs:182-183`) and `DSH_PERMISSION_MODE=read-only` (`cli_provider.rs:507`), `cwd` = `<state>/hub-read-only` verified disjoint from repo (`cli_provider.rs:444-450`).
   - **PR Gate Reviewer:** `--permission-mode read-only` (`hub_api.rs:424-425`), `DSH_PERMISSION_MODE=read-only` (`hub_api.rs:281`), `env_remove("POLYCLAVE_MCP_TOKEN")` (`hub_api.rs:282`), and no MCP server (`render_dsh_patch_yaml(None, ...)` at `hub_api.rs:239`, or no `--patch` when `"default"`).

4. **R1 host staging (`PASS`)**
   - `uses_host_staging` (`crates/polyclave-core/src/runs.rs:943-945`) delegates to `vendor_capabilities(vendor).uses_host_staging`, which is `true` for `Vendor::Dsh` (`crates/polyclave-adapters/src/lib.rs:78`).
   - `active()` in `crates/polyclave-adapters/src/mcp.rs:464-488` derives `can_stage` from `crate::vendor_capabilities(v).uses_host_staging` instead of a hardcoded SQL `IN (...)` list, keeping Rust and SQL in sync.
   - `dsh_worker_end_to_end_stages_and_submits_with_strict_fake` (`crates/polyclave-core/tests/worker.rs:1292-1446`) covers strict flag ordering, `0600` overlay, `DSH_PERMISSION_MODE`, `DSH_HOME`, `commit_and_stage`, `submit_result`, R1 `RunStatus::Done`, mirror tip SHA, token redaction, and `state/tmp` cleanup.

5. **`parse_dsh` event parsing (`PASS`, 1 Nit)**
   - Matches real JSONL events (`crates/polyclave-adapters/src/dsh.rs:140-218`): `session` (`sessionId`, fallback `session_id`, non-empty), `thinking` (non-empty `text`), `text` (non-empty `text`), `status`/`tool_call`/`tool_result` (returns `None`; counted as activity in `cli_provider.rs:634-639`), `final` (`Finished { success: !is_error }`), and `error` (`Finished { success: false }`). Unknown event types return `None` and are never upgraded to success.
   - `Hub` (`cli_provider.rs:642-652,697-722`) and `OneShotCliModelProvider` (`hub_api.rs:296-300,320-327,338`) handle `final`-only session/text fallback only when `Finished { success: true }` and fail closed on `Finished { success: false }` or non-zero exit.

6. **Vendor capability matrix (`PASS`)**
   - `ALL_VENDORS` and `vendor_capabilities` (`crates/polyclave-adapters/src/lib.rs:24-84`) cover `Codex`, `Claude`, `Agy`, `Dsh`, tested by `vendor_capabilities_matrix_covers_all_four_vendors` (`crates/polyclave-adapters/tests/worker.rs:1311-1371`).
   - Host staging + MCP `tools/list` matrix (`all_four_vendors_host_staging_and_mcp_can_stage_matrix`, `crates/polyclave-core/tests/worker.rs:1219-1288`), Worker effort matrix (`crates/polyclave-core/src/runner.rs:935-948`), Hub effort/args matrix (`crates/polyclave-hub/src/cli_provider.rs:894-930,933-1040`), and daemon reviewer/profile matrix (`vendor_daemon_reviewer_and_profile_matrix_covers_all_four_vendors`, `bins/polyclaved/src/hub_api.rs:2848-2868`) cover all four vendors.
   - Store and council wiring (`crates/polyclave-store/src/hub.rs:465,713,770`; `bins/polyclaved/src/hub_api.rs:1226-1230,1256-1261,2191-2199`) wire `dsh_cli` and `Vendor::Dsh` consistently.

7. **Tests are the contract (`PASS`)**
   - Every modified existing test matches `PLAN-ISSUES.md:3-18` and `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6a.md:79`:
     - `worker_reasoning_effort_preserves_existing_arguments` (`crates/polyclave-adapters/tests/worker.rs:50-100`)
     - `dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused` and `REAL_DSH_HEADLESS_OPTIONS` / `STRICT_FAKE_DSH` (`crates/polyclave-adapters/tests/worker.rs:783-856,874-986`)
     - `an_agy_worker_gets_commit_and_stage_but_dsh_does_not` (`crates/polyclave-core/tests/worker.rs:1165`)
     - `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile` (`bins/polyclaved/src/hub_api/tests.rs:2433,2443,2460,2479-2480`)
   - Original test names are preserved; no tests are weakened, skipped, renamed, or deleted; no fixed sleeps were added.

8. **Recovery scope (`PASS`)**
   - `crates/polyclave-core/src/recovery.rs:200-203` cleans up stale `dsh-patch-turn-<id>.yml` overlays in `TurnRunner::recover()` only after classifying stale turns (same lifecycle as `mcp-turn-<id>.json`).
   - `crates/polyclave-core/tests/recovery.rs:794-806` (`recover_removes_stale_dsh_patch_overlay`) verifies that stale `dsh-patch-turn-<id>.yml` overlays are removed on recovery. Both changes are within Task B1 scope and justified.

## Findings

1. **Low — Worker `step` error path skips `remove_turn_files` (`crates/polyclave-core/src/runner.rs:351-375`)**
   - When `step` returns `Err(err)` after `run_process` has written `dsh-patch-turn-<turn>.yml` (e.g., if `release_present` at `:289`, `runs.verdict` at `:307`, or `settle` at `:684` fails), the `Err(err)` arm revokes the MCP token (`mcp_revoked=1`) and marks the turn `interrupted`, but does not call `let _ = self.remove_turn_files(turn);`. The `0600` token-bearing overlay remains in `state_dir/tmp/` until the next `TurnRunner::recover()` (pre-existing behavior shared with `mcp-turn-<turn>.json`).

2. **Low — `dsh_worker` does not normalize `"default"` or empty `ctx.model` (`crates/polyclave-adapters/src/dsh.rs:34-44,104`)**
   - Both `SupervisedCli` (`crates/polyclave-hub/src/cli_provider.rs:467-468`) and `OneShotCliModelProvider` (`bins/polyclaved/src/hub_api.rs:236-237`) treat `""` (whitespace) and `"default"` as `None` so `agent-default-model` is omitted. `dsh_worker` passes `ctx.model` directly to `render_dsh_patch_yaml`: if a Worker `RunRequest` or `RolePreset` sets `model: Some("default")` or `Some("")`, `dsh_worker` either emits `model: "default"` under `agent-default-model` or fails prelaunch with `Error::Invalid`.

3. **Nit — `final.reason` blocklist duplication (`crates/polyclave-adapters/src/dsh.rs:123-138` and `crates/polyclave-core/src/runner.rs:832-847`)**
   - `is_dsh_failure_reason` in `dsh.rs` is duplicated inline in `reported_worker_error` in `runner.rs` and relies on a failure-keyword blocklist (`error`, `failed`, `aborted`, `cancelled`, `timeout`, `interrupted`, etc.) rather than a positive completion allowlist (`completed`, etc.). An unrecognized failure `reason` (e.g. `max_turns` with exit `0`) would yield `Finished { success: true }`. Sharing one helper in `polyclave-adapters` would avoid drift.

4. **Nit — `OneShotCliModelProvider` inherits parent process env (`bins/polyclaved/src/hub_api.rs:264-285`)**
   - Unlike `SupervisedCli` and `dsh_worker`, `OneShotCliModelProvider::complete` does not clear env via `base_environment()`, relying on explicit `.env("DSH_HOME", ...)` / `.env("DSH_PERMISSION_MODE", "read-only")` / `.env_remove("POLYCLAVE_MCP_TOKEN")`. (Pre-existing pattern shared with `Codex` and `Claude`.)

5. **Nit — `POLYCLAVE_MCP_TOKEN` exported in env for `dsh` (`crates/polyclave-adapters/src/dsh.rs:114`, `crates/polyclave-hub/src/cli_provider.rs:508`)**
   - `dsh` authenticates MCP via `Authorization: Bearer <token>` in the `--patch` YAML rather than `POLYCLAVE_MCP_TOKEN`. Keeping `POLYCLAVE_MCP_TOKEN` in env is harmless and redacted from stdout/stderr, though unnecessary for `dsh`.

## Verification Ledger

- **Passed in review sandbox:**
  - `cargo fmt --all -- --check` — passed (exit 0).
  - `cargo clippy --locked -p polyclave-adapters -p polyclave-core -p polyclave-hub -p polyclave-store -p polyclaved --all-targets -- -D warnings` — passed (exit 0).
  - `cargo test --locked -p polyclave-adapters -- --skip seatbelt` — 9/9 `acp_bridge`, 11/11 `mcp`, 17/17 non-seatbelt `worker` tests passed (5 seatbelt tests skipped/blocked by nested `sandbox-exec` in worker sandbox).
  - `cargo test --locked -p polyclave-core --lib`, `--test git`, `--test recovery` — 5/5 lib, 9/9 `git`, 21/21 `recovery` passed.
  - `cargo test --locked -p polyclave-store` — 8/8 lib, 36/36 `store` passed.
  - `cargo test --locked -p polyclave-hub --lib` — 85/85 non-network tests passed (50 loopback/HTTP mock tests failed due to sandbox network restriction).
  - `cargo test --locked -p polyclaved` (targeted Dsh unit tests) — `one_shot_cli_provider_dsh_uses_read_only_and_model_only_patch`, `vendor_daemon_reviewer_and_profile_matrix_covers_all_four_vendors`, `council_participants_include_a_dsh_manager`, and `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile` passed (4/4).
- **Blocked by worker sandbox (must remain verified on host/CI):**
  - `polyclave-app` build script (`apps/polyclave-app/src-tauri/build.rs:22` `PermissionDenied` in sandbox).
  - `polyclave-core --test worker` (`dsh_worker_end_to_end_stages_and_submits_with_strict_fake` and `all_four_vendors_host_staging_and_mcp_can_stage_matrix`, which bind loopback HTTP and invoke Python `urllib` / `polyclaved` supervisor).
  - `polyclaved --test dsh_hub` (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, which spawns `polyclaved` supervisor).
  - Real `dsh` binary / live CI execution (only offline fake-`dsh` fixtures were inspected/executed here; Step B0 host probe facts in `PLAN-ISSUES.md:20-31` were used as ground truth).
