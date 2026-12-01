# Polyclave v5 — batch 6A: full vendor integration (`agy`, `dsh`) and external lead stdio MCP

- **Base:** latest `main`. Batch 5 is closed and live-checked. Original batch 6 Tasks 2–4 (refusal reasons, manual Ticket close, per-repository merge modes, UI & README) are deferred to **batch 6B** (`docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md`) so batch 6B can run on the new 4-vendor + external-lead MCP workflow.
- **Goal:** bring Antigravity (`agy`) and DeepSeek Harness (`dsh`) to full parity with Codex and Claude (Worker + Hub + PR Gate Reviewer), and expose a local stdio MCP server from `polyclaved` so external lead apps (starting with Gemini App) can orchestrate Polyclave directly without shell `curl` loops.
- **Models** (user, 2026-12-01):
  - **Worker (code):** `agy` / Orchestrator Neon (exact model ID verified on host before dispatch) / effort `medium`. Every Worker runs the 5-question adversarial self-review (`docs/LESSONS.md` lesson 18) on its diff before calling `commit_and_stage` and `submit_result`.
  - **Reviewer:** `codex` / `gpt-6.1-terra` / effort `medium`; if Codex hits its spend cap, fall back to `claude` / `claude-sonnet-5-5` / effort `medium`.
- **Dispatch order:**
  - **Task A** (`agy` Hub + Reviewer) and **Task C** (`polyclaved mcp-lead` stdio MCP server) run in parallel from `main`.
  - **Step B0** (`dsh` isolated live probe) runs in parallel by the lead; once B0 confirms `dsh`'s MCP injection and model-selection config keys, **Task B1** (`dsh` full integration) is dispatched.
  - **Task D** is the lead's live check across all three integrations.
- **Ticket paths:** `crates`, `bins`, `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `PLAN-ISSUES.md`.
- **Gates:** fmt, clippy `-D warnings`, workspace tests, proto check (if any DTO changes), privacy scan, and native macOS + Windows CI on the merged head.

## Hard rules

Batch 3's Hard rules 1–6 (including standing test-literal authorization) and Batch 5's refusal-reason rule apply unchanged. In addition:
1. **No token on disk for `agy`.** No path, new or old, may write a token-bearing `mcp_config.json` or settings file for `agy`. The bearer token reaches `agy` only inside ACP `session/new` or `session/load`. Never pass `--agent` to `agy` (custom agents incur a 4x quota multiplier in Antigravity CLI 1.5.17+).
2. **No token in MCP stdout/logs for `mcp-lead`.** `polyclaved mcp-lead` reads `local-auth.token` on each request from the state directory and never echoes it into tool results, stderr, or logs.
3. **Existing tests:** change them only where a Task names the exact test, and record each change in `PLAN-ISSUES.md` with old and new assertions.
4. **Worker self-review before commit:** every Worker prompt includes the 5-question adversarial self-review (`docs/LESSONS.md` lesson 18) prior to `commit_and_stage` + `submit_result`, and separates offline-verified items from real-environment items in its summary.

## Task A — `agy` over ACP for the Hub and the PR Gate reviewer (from Batch 6 Task 1)

Commit `feat(agy): run hub sessions and pr gate reviews over acp`.

Do:
1. **Bridge modes** (`crates/polyclave-adapters/src/acp.rs`):
   - Make `BridgeOptions.mcp_url` optional (without it, `session/new` and `session/load` send `mcpServers: []`).
   - Add a permission policy argument to `BridgeOptions`:
     - `worker` (current behaviour): allow once, otherwise cancel.
     - `host_tools_only`: allow once only when the request's tool call belongs to the host MCP server; cancel everything else (including `agy`'s own file and terminal tools).
     - `deny_all`: cancel every request.
   - Verify the exact `session/request_permission` payload shape for a host MCP tool call via a real `agy acp` probe and pin it in the fake-agy fixture; if the payload does not identify the server, fail closed (`host_tools_only` behaves as `deny_all`) and record why in `PLAN-ISSUES.md`.
2. **Hub sessions on `agy`** (`crates/polyclave-hub/src/cli_provider.rs`, `bins/polyclaved/src/hub_api.rs:2051`, `crates/polyclave-store/src/hub.rs:465,711`):
   - Wire `agy_cli` into `hub_api.rs` and `hub.rs` alongside `codex_cli` and `claude_cli`.
   - Replace print mode (`agy -p ... --settings <config>`) with `polyclaved __agy-acp-bridge`: host MCP URL, turn token via `POLYCLAVE_MCP_TOKEN`, `host_tools_only` policy, `--gemini-dir` set to the Hub's isolated home, and scratch dir as cwd.
   - Stop writing the MCP config file for `Vendor::Agy` (`cli_provider.rs:460` keeps only `Vendor::Claude`).
   - Resume uses `session/load` with the stored native thread id.
3. **PR Gate reviewer on `agy`** (`bins/polyclaved/src/hub_api.rs:2318-2325`):
   - `reviewer_cli_name` returns `agy` for `Vendor::Agy`.
   - `OneShotCliModelProvider` runs `agy` through the bridge with no MCP server, `deny_all` policy, `--gemini-dir` set to the reviewer's isolated home, and the read-only review worktree as cwd; parses `text` events into the reply.
   - `check_available` succeeds when the `agy` binary resolves; model ids pass through unchanged.
4. **Bridge review leftovers** (`docs/superpowers/reviews/2026-12-01-batch5/agy-acp-adapter-agy-claude-sonnet-5-5.md`):
   - **N1:** fake `agy` sends a non-permission request (`fs/read_text_file`); assert `-32601` reply.
   - **N2:** delete print-mode `agy_worker` and `agy_args` in `crates/polyclave-adapters/src/agy.rs` and tests exercising only them (authorized removal; list each deleted test in `PLAN-ISSUES.md`).
   - **N2:** `parse_agy` reads a `step_update` whose `DONE` step carries only final `text`.
5. **Tests:**
   - Hub provider argv/env for `agy` (bridge arg, no `-p`, no settings file, no token in argv, no `--agent`).
   - One-shot reviewer for `agy` (available when binary resolves; fake bridge reply parses into `ReviewOutcome`).
   - Bridge policies: `host_tools_only` allows host tool and cancels `agy` edit; `deny_all` cancels both; `worker` unchanged.
   - Authorized test edit: `bins/polyclaved/src/hub_api/tests.rs:2444` (`check_available` for `Agy` and `Dsh`) — `Agy` is available when a fake `agy` binary resolves; keep `Dsh` and API-profile assertions intact.

## Task B — DeepSeek Harness (`dsh`) probe and full integration

### Step B0 — Isolated live probe (lead, on host)
Before dispatching Task B1, run a read-only / canary probe under an empty isolated `DSH_HOME` (never `~/.dsh`) to determine:
1. How `dsh` registers an HTTP MCP server with a bearer header (config file, `--patch`, or ACP), verified with a canary MCP server (`docs/LESSONS.md` lesson 22).
2. Which config key / `--patch` overlay selects the model for `dsh --profile headless`.
3. The exact JSONL event shapes emitted by `dsh --profile headless --json`.

Record findings in `PLAN-ISSUES.md` and lock the Task B1 spec from those verified facts.

### Task B1 — `dsh` Worker, Hub, and PR Gate Reviewer
Commit `feat(dsh): wire host staging, mcp injection, model selection, hub and reviewer`.

Do (exact flags/keys pinned from Step B0):
1. **Vendor capability matrix** (`docs/LESSONS.md` lesson 21): audit every `Vendor::Dsh` / `"dsh"` site (`crates/polyclave-adapters/src/dsh.rs`, `crates/polyclave-adapters/src/mcp.rs`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-hub/src/cli_provider.rs`, `bins/polyclaved/src/hub_api.rs`, `crates/polyclave-store/src/hub.rs`) and add a matrix test asserting all four vendors (`Codex`, `Claude`, `Agy`, `Dsh`).
2. **Worker (`dsh.rs`, `runner.rs`, `mcp.rs`)**:
   - Inject `ctx.mcp_url` and bearer token using the verified B0 mechanism without leaking into argv or user `~/.dsh`.
   - Enable `commit_and_stage` host staging for `Vendor::Dsh` (`uses_host_staging` and SQL `can_stage` list).
   - Support model selection via the verified B0 `--patch` / isolated config mechanism and lift `Error::DshModelUnsupported` when supported.
3. **Hub & PR Gate Reviewer (`cli_provider.rs`, `hub_api.rs`, `hub.rs`)**:
   - Wire `dsh_cli` Hub sessions with host-only MCP access (read-only scratch cwd, isolated `DSH_HOME`).
   - Wire `OneShotCliModelProvider` and `check_available` for `Vendor::Dsh`.
4. **Tests:**
   - Strict fake `dsh` asserting real `--help` flags, MCP injection, model overlay, and `commit_and_stage` + `submit_result` R1 path.
   - Hub and one-shot reviewer tests for `dsh`.
   - Authorized test edit: `bins/polyclaved/src/hub_api/tests.rs:2444,2461` (`check_available` for `Dsh`) and `crates/polyclave-core/tests/worker.rs:1165` (`uses_host_staging` matrix for `Dsh`) — record both in `PLAN-ISSUES.md`.

## Task C — External lead local stdio MCP server (`polyclaved mcp-lead`)

Commit `feat(daemon): add stdio mcp-lead server for external lead clients`.

Do:
1. **Subcommand entry** (`bins/polyclaved/src/main.rs:24-34`):
   - Add `polyclaved mcp-lead` (alongside the existing supervisor and `__agy-acp-bridge` subcommands) running a JSON-RPC 2.0 MCP server over `stdin`/`stdout` (newline-delimited JSON-RPC, supporting `initialize`, `notifications/initialized`, `tools/list`, `tools/call`, and returning `-32601` for unknown methods).
   - Reads the daemon base URL from `POLYCLAVE_DAEMON_URL` (default `http://127.0.0.1:4310`) and re-reads `<state_dir>/local-auth.token` on **every** HTTP call so daemon restarts require zero client reconfiguration.
   - Never prints or returns the bearer token in responses, errors, or stderr.
2. **Lead tool set** (new module `bins/polyclaved/src/lead_mcp.rs`):
   - `list_sessions`: `GET /api/sessions`
   - `create_ticket`: creates a basis message on the Hub session (cancelling the Hub turn if needed, or using a dedicated basis message), then `POST /api/sessions/{sid}/tickets` with `{title, goal, allowed_paths, forbidden_actions, acceptance_criteria, max_runs}`
   - `extend_ticket`: `POST /api/tickets/{id}/extend`
   - `dispatch_run`: `POST /api/runs` (`hub_session_id`, `request_id`, `ticket_id`, `vendor`, `model`, `reasoning_effort`, `repo_cwd`, `base_branch`, `instructions`)
   - `get_run`: `GET /api/runs/{id}`
   - `wait_runs`: waits until all listed `run_ids` leave `pending` / `running` (or `timeout_secs` elapses, default 300 s, max 3600 s), polling the daemon cleanly with token re-read and returning each run's final `{id, status, result_sha, detail}`
   - `resolve_run`: `POST /api/runs/{id}/resolve` (`decision`, `note`, optional `seen_sha`)
   - `open_pr_gate`: `POST /api/pr-gates/{run_id}/run`
   - `get_pr_gate`: `GET /api/pr-gates/{id}` (plus optional diff summary)
   - `approve_pr_gate`: `POST /api/pr-gates/{id}/approve` (`expected_sha`)
3. **Clear refusal propagation**: non-2xx daemon responses return MCP `isError: true` with the daemon's HTTP status and error message (stripped of any token).
4. **Tests:**
   - Unit / integration tests driving `lead_mcp` over in-memory stdio pipes against a real in-process Axum daemon router: `initialize` + `tools/list`, `list_sessions` + `create_ticket` + `dispatch_run` + `wait_runs`, token rotation across calls (file updated mid-session and next tool call succeeds), refusal `isError: true` with no token leak, and unknown method `-32601`.

## Task D — Live check (lead, on host)

1. **`agy` Hub & Reviewer & sandbox**:
   - Switch scratch Hub session to `agy` profile; verify host tool succeeds and file edit is cancelled.
   - Run an `agy` PR Gate reviewer on scratch repo.
   - Dispatch an `agy` Worker asked to write outside its worktree (`/tmp/polyclave-hc/batch6a/outside.txt`) and into `.git`; record whether `agy --sandbox` blocks both (if either succeeds, open a `direction` item in `PLAN-ISSUES.md`).
2. **`dsh` canary & R1**:
   - Dispatch a `dsh` Worker on scratch repo; verify canary MCP isolation, `commit_and_stage`, `submit_result`, and R1 `done`.
   - Run a `dsh` PR Gate reviewer on scratch repo.
3. **Gemini App via `polyclaved mcp-lead`**:
   - Register `polyclaved mcp-lead` as a local stdio MCP server and verify `list_sessions`, `create_ticket`, `dispatch_run`, and `wait_runs` end to end without `curl`.
4. **Record** all results in `HANDOFF.md`.

## Done means

- All gates are green on every Task and on the merged head, including native macOS and Windows CI.
- Each Task has completed Worker 5-question self-review and independent cross-vendor review (`codex` / `gpt-6.1-terra` / `medium`, fallback `claude` / `claude-sonnet-5-5` / `medium`).
- Task D live checks are run and recorded in `HANDOFF.md`.
- Next up: **Batch 6B** (`docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md` Tasks 2–4, plus README updates covering `agy`, `dsh`, `mcp-lead`, and merge modes).
