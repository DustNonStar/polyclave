# Polyclave v5 — hub-readonly-tools: the read-only view a Hub needs, as host tools

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** the lead runs on dsh today because dsh can use a shell. A Hub on any other vendor gets only the host MCP tools, so it cannot see a `dot/` branch, a CI result or a Run diff — the user tried an agy lead for five minutes and it could not work (its `get_run_diff` came back refused with no reason). This job gives every Hub vendor the same read-only view as host tools, so the lead can move to another vendor later.

## Global Constraints

- One commit per Task with its tests. No new dependency.
- **Read-only**: none of these tools writes a file, a branch or a CI setting, and none of them hands a credential to a sandbox.
- Every tool answers with a bounded payload and says when it truncated.
- **Acceptance through the real path:** a Hub turn on a **non-dsh vendor** (a fake CLI launched the way the real one is) uses the new tools to read a `dot/` branch commit and a CI result.

## Task 1: the four read-only tools, and why `get_run_diff` refused

- [ ] **Step 1: find out why `get_run_diff` refused the agy lead.** Reproduce it against a Hub turn on a fake non-dsh CLI (`bins/polyclaved/src/hub_api/tools.rs:399` is the handler; `polyclave_core`'s scope call is where it decides). Write the cause in the commit body. If it is a capability gate on the vendor or profile rather than a bug, say so and fix the message; a refusal with no reason is the defect either way.
- [ ] **Step 2: failing tests first**, one per tool:
  - `list_branch_commits { branch }` — commits on that branch that are not on `main`, with sha, subject and author date, newest first, capped;
  - `read_branch_file { branch | sha, path, start_line, end_line }` — text at that revision, refusing a path outside the repository and saying when the file is binary or truncated;
  - `branch_ci_runs { branch }` — the branch's CI runs with per-job results (name, conclusion, duration) and, for a failed job, a bounded excerpt of its failing log lines;
  - `get_run_diff` fixed — for a Run whose result is on a `dot/` branch as well as a merged one.
- [ ] **Step 3:** implement them over what the host already has:
  - **commits and file text** come from the local mirrors under the state directory — no network;
  - **CI** comes from the PR gate's `GitHubScmClient` (`crates/polyclave-hub/src/scm.rs`, the check-run type is `CheckRunInfo` at `:201`, the PR call at `:1230`). That client has **no** branch-runs and **no** job-log endpoint today (there is no `gh run view` implementation anywhere: an early draft of this plan said there was — wrong). Extend that client with the two Actions endpoints it lacks — list runs for a branch (`/repos/{owner}/{repo}/actions/runs?branch=`) and a bounded job-log excerpt (`/repos/{owner}/{repo}/actions/jobs/{id}/logs`) — using the same transport, token and error type. **Do not add a second HTTP client and do not shell out to `gh`.**
  Every tool must work when the caller is not dsh.
- [ ] **Step 4:** advertise them in the tool list (`bins/polyclaved/src/hub_api/tools.rs:657` is where the list is built) with descriptions that say they are read-only.
- [ ] **Step 5:** commit `feat(hub): the lead reads branches, files, CI and run diffs on any vendor`.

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
