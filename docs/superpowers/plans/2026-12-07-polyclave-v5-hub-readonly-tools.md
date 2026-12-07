# Polyclave v5 — hub-readonly-tools: the read-only view a Hub needs, as host tools

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** the lead runs on dsh today because dsh can use a shell. A Hub on any other vendor gets only the host MCP tools, so it cannot see a `dot/` branch, a CI result or a Run diff — the user tried an agy lead for five minutes and it could not work (its `get_run_diff` came back refused with no reason). This job gives every Hub vendor the same read-only view as host tools, so the lead can move to another vendor later.

## Global Constraints

- One commit per Task with its tests. No new dependency.
- **Read-only**: none of these tools writes a file, a branch or a CI setting, and none of them hands a credential to a sandbox.
- Every tool answers with a bounded payload and says when it truncated.
- **Acceptance through the real path:** a Hub turn on a **non-dsh vendor** (a fake CLI launched the way the real one is) uses the new tools to read a `dot/` branch commit and a CI result.

## Task 1: the four read-only tools, and why `get_run_diff` refused

**Data source (user decision 2026-12-07): GitHub REST through the existing SCM client** (`crates/polyclave-hub/src/scm.rs`, bot token from the keychain). No new git cache, no fetch, no refs to prune, nothing written. One source for branches, files and CI keeps the lead's view identical to what the merge reviewer sees; the lead dispatches over the network anyway, so offline does not matter. The host mirror holds only Run base shas and agent refs (`crates/polyclave-core/src/mirror.rs:183-232,37-42,336-348`), so it cannot answer for a `dot/` branch — do not try.

Scope, GET only, bounded output, tokens redacted with the client's existing redaction:
- [ ] **`list_branches { prefix }`** — branches whose name starts with the prefix (for example `dot/`), each with its head sha.
- [ ] **`branch_commits { branch, base? }`** — `GET /repos/{o}/{r}/compare/{base}...{head}`: commits (sha, subject, author name) and the changed files with their +/- counts. `base` defaults to the repository's default branch.
- [ ] **`read_branch_file { branch, path }`** — `GET /contents/{path}?ref=`: text only, size cap, refuse binary, refuse a path outside the repository.
- [ ] **`branch_ci_runs { branch }`** — `/actions/runs?head_sha=` plus `/actions/runs/{id}/jobs`: per-job name, conclusion and duration; for a failed job a bounded excerpt of its log (last N lines matching `error`, `panicked`, `FAILED`).
- [ ] **The repository** (owner/name) comes from the project's configured GitHub remote. If the SCM client is not configured, every tool returns a clear "GitHub not connected" error — never a fallback to a shell.
- [ ] **`get_run_diff` must always say why it refused.** The agy lead's call came back refused with no reason, and the code maps several different `RunManager` errors onto one policy refusal (`crates/polyclave-hub/src/repo_tools.rs:180-185`, `crates/polyclave-core/src/runs.rs:1469-1481`), so the cause cannot be recovered from the record afterwards — which is itself the defect. Do this instead of guessing the incident: enumerate every condition on that path that produces a refusal, make each one carry its own specific reason, and add a test per condition. If the turn's log happens to hold the refused call, cite it in the commit body; if not, say plainly that the record was lost and that the fix is "no refusal without a reason".
- [ ] **Tests:** a fake GitHub HTTP server, following the pattern the SCM tests already use, for each tool including the 404 and not-configured paths.
- [ ] **The tool lists a Hub vendor is allowed to call.** `crates/polyclave-hub/src/cli_provider.rs:22-39` defines `HUB_TOOLS` and `CENTRAL_TOOLS`, and `:143-154` builds Claude's `--allowedTools` from them; `bins/polyclaved/src/hub_api/tests.rs:6068-6090` asserts both declared lists. Add the four tools there, and update that assertion to include them — **that change is authorized by this Task** (an assertion about the declared list is not a behavioural test being weakened).
- [ ] **Files for Task 1:** `bins/polyclaved/src/hub_api/tools.rs` (the handlers and the advertised list), `bins/polyclaved/src/hub_api/tests.rs` (its tests), `crates/polyclave-hub/src/scm.rs` (the REST endpoints and their tests), `crates/polyclave-hub/src/cli_provider.rs` (the allowed-tool lists), `crates/polyclave-hub/src/repo_tools.rs` (the refusal mapping, `:180-185`), and **`crates/polyclave-core/src/runs.rs`** — `:1469-1481` returns one `ConflictError` for a repository mismatch, a missing result or observed SHA and every `review_diff` failure, discarding the underlying error, so an accurate reason cannot be produced from outside it. Widening the signature of `attempt_git` (`:992`, `pub(crate)`) or plumbing the `review_diff` error through is in scope for this reason. Nothing else.
- [ ] **Commit** `feat(hub): the lead reads branches, files, ci and run diffs on any vendor`.

## Task 2: the Claude Hub is allowed to work

- [ ] **Step 1: failing test.** A `claude-cli` Hub turn is started with `--max-turns` at the configured limit (a sane bound, not 8) and can name an explicit model from the profile.
- [ ] **Step 2:** raise the limit to a configurable value with a sane default, and let the `claude-cli` profile offer explicit models — at least `claude-opus-5-5` — instead of only `default`.
- [ ] **Step 3:** commit `feat(adapters): a claude hub turn can run long enough and pick a model`.

## Task 3: acceptance on a non-dsh vendor

- [ ] **Step 1: failing test.** A Hub turn whose CLI is a fake non-dsh vendor calls `list_branch_commits` and `branch_ci_runs` for a `dot/` branch that exists in the scratch state and asserts both answers carry the expected sha and job conclusion; the same turn calls `read_branch_file` on a file that only that branch has.
- [ ] **Step 2:** commit `test(hub): a non-dsh hub turn reads a branch and its ci`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- One hand check: a real Hub turn on a scratch daemon calling each of the four tools and pasting their answers into the report.
