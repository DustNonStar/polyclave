# Polyclave v5 — 8.4b CLI edition: onboarding tools & attention (`lead/cli-onboarding-tools`)

**Goal:** make first-run project onboarding, policy setup, and Run/PR-gate attention reachable from `mcp-lead` without a browser or desktop window, with optional OS notifications (spec decision 46, Gaps 3 & 4).

**Spec:** `PLAN-ISSUES.md` ("CLI edition: two editions on one daemon", spec decision 46). This is Job 2 of 3 for 8.4 (`8.4a cli-daemon-lifecycle` merged `277a961` → **8.4b `cli-onboarding-tools`** → `8.4c cli-setup-and-package`), followed by STOP for the pre-Batch-9 full audit.

- **Base:** latest `main` (`277a961`), on `lead/cli-onboarding-tools`. Tasks run in order (`O1 -> O2 -> O3`), each on top of the previous.
- **Dispatch:** each Task is one Worker Run (`codex` / `gpt-6.1-terra`; O1 `medium`, O2 `high`, O3 `medium`); one `review_only` Run for the job (`claude` / `claude-sonnet-5-5`, `medium`). Paste the fixed block from `scripts/lead/README.md` ("A Run") into every Run. One Ticket for the whole job, **6 Runs** (3 Tasks, 1 review, 2 fixes).
- **Ticket paths:** `bins/polyclaved/src`, `bins/polyclaved/tests`, `crates/polyclave-os/src` (only if a cross-platform opt-in notification helper is needed), `PLAN-ISSUES.md`.
- **Gates:** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; `bash scripts/privacy-scan.sh` prints `clean`; native macOS and Windows CI.

## Global constraints

- No new dependencies. No schema or proto changes.
- Reuse existing daemon HTTP routes directly (`POST/GET /api/sessions`, `GET/PUT /api/settings/hidden-projects`, `GET/PUT /api/settings/review-policy`, `GET/PUT /api/settings/repo-scm`, `GET /api/attention`, `GET /api/pr-gates`) so CLI validation matches the UI.
- No test goes into `bins/polyclaved/src/hub_api/tests.rs` (size limit); new unit tests go in `bins/polyclaved/src/lead_mcp_tests.rs` (or a new module beside it) and real-path integration tests in `bins/polyclaved/tests/cli_onboarding.rs`.
- Never print, log, or include auth tokens or credentials in tool results or OS notifications.
- Never put secret-shaped literals in any added line.
- Every new test must fail on `main @ 277a961` (explain how in the report).
- Loopback integration tests in `bins/polyclaved/tests/cli_onboarding.rs` are host-only when the Worker sandbox blocks loopback binding (per `AGENTS.md` rule 10); run all sandbox-runnable unit tests, `fmt`, and `clippy` in the sandbox and list host-only tests in the report.

### Up-front test authorizations (AGENTS.md rule 4)

- None expected (`lead_mcp_tests.rs` asserts `names.contains(...)`, not an exact tool count). If an existing test enumerates the exact `mcp-lead` tool list and breaks, stop and report before editing it.

---

### Task O1 (`medium`): project onboarding and policy MCP lead tools

Commit `feat(mcp-lead): add project onboarding and policy tools`.

- Add 7 tools to `lead_tool_list()` and `dispatch_tool()` in `bins/polyclaved/src/lead_mcp_tools.rs` (each with explicit MCP `annotations` — `readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint` — and strict input validation):
  1. `register_project` (`repo_cwd`, optional `title`, optional `profile_id` / `model`) → `POST /api/sessions` (exact same repo validation as the UI).
  2. `list_projects` (optional `include_hidden: bool`, default `true`) → combines `GET /api/sessions` and `GET /api/settings/hidden-projects` into a structured list (`repo_cwd`, `hub_session_id`, `hidden`, `session_count`).
  3. `set_project_hidden` (`repo_cwd`, `hidden: bool`) → `PUT /api/settings/hidden-projects` (match `save_hidden_project` in `bins/polyclaved/src/hub_api/http.rs`).
  4. `get_review_policy` → `GET /api/settings/review-policy`.
  5. `set_review_policy` → `PUT /api/settings/review-policy` (match `save_review_policy` schema/validation).
  6. `get_repo_scm` (optional `repo_slug` filter) → `GET /api/settings/repo-scm`.
  7. `set_repo_scm` → `PUT /api/settings/repo-scm` (match `save_repo_scm_setting` schema/validation).
- **Tests (`bins/polyclaved/src/lead_mcp_tests.rs` or sibling module):**
  - Mock-daemon tests verifying `tools/list` annotations and `tools/call` for all 7 tools (happy paths, input validation failures, and daemon 4xx error passthrough with token scrubbing).
  - Fails on `main @ 277a961` because none of these 7 tools exist.

### Task O2 (`high`): structured attention in `wait_runs` and opt-in OS notifications

Commit `feat(mcp-lead): surface attention items in wait_runs and add opt-in OS notifications`.

- Enrich `wait_runs` in `bins/polyclaved/src/lead_mcp_tools.rs` with an `attention` array (preserving existing `completed` and `runs` fields unchanged):
  - Flag any waited Run in `needs_review`, unresolved `failed`, `interrupted`, or still `pending`/`running` when `timeout_secs` elapses (explicitly noting elapsed wait — no silent waits).
  - Fetch `GET /api/pr-gates` (filtered to the waited `run_ids`) and flag any gate in `awaiting_human_approval`, `scope_violation`, `escalated`, or unresolved `failed`. If `GET /api/pr-gates` returns `404` or is unavailable (older daemon or mock tests that only stub run routes), degrade gracefully (no gate attention added; never fail `wait_runs`).
  - Each attention item carries `{ kind, id, run_id, status, summary }` (token-scrubbed, concise, actionable).
- Add read-only `list_attention` tool backed by `GET /api/attention` so a CLI user can check pending attention items at any time.
- Add opt-in OS notification when `wait_runs` returns non-empty `attention` (enabled only via `notify: true` argument on `wait_runs` or `POLYCLAVE_CLI_NOTIFY=1`; default off):
  - Pass safe, scrubbed summary text (only counts/IDs/statuses — never tokens, diffs, or untrusted repo content) via argv (never interpolating text into a shell or AppleScript source string; on macOS pass title/message as `osascript` `on run argv` arguments).
  - Fail-soft on unsupported OS or notifier error (never fails `wait_runs`; include `notified: bool` in response when `notify` is enabled). Provide a test seam (injectable notifier function) so notification behavior is unit-tested without popping real desktop alerts.
- **Tests (`bins/polyclaved/src/lead_mcp_tests.rs` or sibling module):**
  - `wait_runs` emits structured `attention` entries for `needs_review`, unresolved `failed`, timeout while still running, and a PR gate in `awaiting_human_approval`, and emits `attention: []` for a clean `done` Run with no open gate.
  - `list_attention` proxies `GET /api/attention` with token scrubbing.
  - Opt-in notifier fires only when enabled and `attention` is non-empty, passes safe scrubbed summary, and degrades cleanly on notifier error without failing `wait_runs`.
  - Fails on `main @ 277a961` because `wait_runs` has no `attention` field and `list_attention` does not exist.

### Task O3 (`medium`): real-path stdio `mcp-lead` onboarding acceptance test

Commit `test(mcp-lead): exercise UI-less onboarding, policy setup, dispatch and attention over stdio`.

- New `bins/polyclaved/tests/cli_onboarding.rs` driving the real `polyclaved mcp-lead` binary over stdio against a clean scratch `POLYCLAVE_STATE_DIR`, ephemeral `POLYCLAVE_PORT`, and a real scratch git repo — with **no manual daemon start** (using 8.4a's autostart) and **no browser**:
  1. `initialize` + `register_project` (asserts Hub session created) → `list_projects` (visible) → `set_project_hidden` (`true`, then `false`, verifying state changes in `list_projects`).
  2. `get_review_policy` / `set_review_policy` and `get_repo_scm` / `set_repo_scm` (assert persisted values read back).
  3. `create_ticket` → `list_attention` → `dispatch_run` (using a cross-platform fake CLI or a Run that settles cleanly on both macOS and Windows CI) → `wait_runs` asserting structured `attention` output.
  4. Assert `polyclaved status` reports the autostarted daemon running and `polyclaved stop` stops and cleans it up.
- Must work cleanly on both macOS and Windows CI (avoid Unix-only `#!/bin/sh` scripts in the test harness on Windows).
- Fails on `main @ 277a961` because `register_project` and the other onboarding/policy/attention tools do not exist.
