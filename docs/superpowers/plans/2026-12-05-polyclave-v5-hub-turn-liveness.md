# Polyclave v5 — hub turn liveness: a turn ends when it stops working, not when it has been quiet

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** replace the hub-hygiene Task 4 time budgets with an activity check, per spec decision 41: no wall-clock ceiling, a 10-minute quiet threshold before the host starts looking, a 15-minute no-activity limit, and four independent signals that count as work.

**Why now:** turn 928 recorded a commit and was then killed by `Hub turn idle for 300 s` with no reply. A Hub turn is silent while `cargo build`, `cargo test`, a CI wait and the lead's own `wait_runs` (default 300 s, up to 3600 s) run, so the idle budget ends healthy turns; the 5400 s ceiling ends long ones.

## Global Constraints

- Only the Hub CLI turn changes. Worker turns, Runs, attempts and corrections keep their own bounds.
- One commit per Task, with the tests the Task names. No new dependency.
- Never write a local user path, token or secret into the repository, the log or a commit message.
- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `npx tsc --noEmit`, `npm run build`, `npm run test:browser` in `apps/polyclave-app/ui`.
- Timing in tests comes from events, never from a fixed sleep (`AGENTS.md` rule 4). The probe interval and the clock are injectable.
- Every process probe is implemented for macOS and Windows in `polyclave-os`, and Unix-only tests are gated.

## Lead decisions

1. **The clock.** `TurnBudgets { quiet: Duration, limit: Duration, interval: Duration }`, defaults 10 min / 15 min / 60 s, from `POLYCLAVE_HUB_TURN_QUIET_SECS` and `POLYCLAVE_HUB_TURN_LIMIT_SECS`. `POLYCLAVE_HUB_TURN_IDLE_SECS` and `POLYCLAVE_HUB_TURN_MAX_SECS` are removed and named in the report.
2. **What counts as activity.** Any of: an output line; an MCP request carrying this turn's token since the last check; a descendant process of `POLYCLAVE_TURN_SCOPE` other than this turn's own MCP server children; an increase in the CPU time of the turn's process tree. The first two are cheap and exact; the last two are the reason a build or a test keeps a turn alive.
3. **MCP activity is recorded by the daemon**, keyed by the turn the token belongs to, on every authenticated request. `wait_runs` polls through `polyclaved mcp-lead`, so it refreshes by itself.
4. **The MCP server child is excluded** from the "has a running child" signal, because it lives for the whole turn; only the turn's own long-lived MCP children are excluded, by executable and argv, not by being first.
5. **The stop message is the host's**, through the existing notification path: `Stopped after 15 min with no activity (no output, no tool call, no running command). Send a message to continue.`
6. **The UI shows work time and quiet time** on the live turn, with a Stop control that uses the existing cancel path. No new endpoint unless the cancel path already exists without one.

## Task 1: the liveness decision, with an injectable probe and clock

**Files:** `crates/polyclave-hub/src/cli_provider.rs` (the read loop and `TurnBudgets`), `crates/polyclave-hub/src/lib.rs` (the error), tests in the same files.

- [ ] **Step 1: failing tests.** A `Liveness` struct takes `now: FnMut() -> Instant` and a probe trait; each case asserts the decision, not the wall clock:
  - silent, CPU busy → keeps running past the quiet threshold and the limit;
  - silent, MCP call in flight → keeps running;
  - silent, a child command running → keeps running;
  - silent, only the MCP server child and flat CPU → stopped exactly at the limit with the message from Lead decision 5;
  - process exits → the turn ends at once with the exit reason, not a timeout.
- [ ] **Step 2:** run them; they fail.
- [ ] **Step 3:** implement `Liveness` and wire `collect_cli_lines`: remove the ceiling, keep the 25 ms poll, and evaluate the probe only after `quiet` has elapsed, then every `interval`.
- [ ] **Step 4:** the error carries the quiet and limit numbers; `Error::TurnTimeout { idle, budget }` becomes `Error::TurnStalled { quiet, limit }` with the message above, and `pr_gate.rs`/`http.rs` map it.
- [ ] **Step 5: the four hub-hygiene tests move with the budgets.** `crates/polyclave-hub/src/cli_provider.rs` currently carries `turn_budgets_default_and_invalid_env_fallback`, `streaming_cli_beyond_idle_budget_completes`, `silent_cli_fails_at_idle_budget` and `endless_streaming_cli_fails_at_max_ceiling`, which assert `TurnBudgets { idle, max }`. Removing those fields breaks the compile, so this Task rewrites them in the same commit: the defaults/overrides case asserts the new field names, the streaming case keeps proving that a CLI emitting lines completes, the silent case becomes "silent with a flat probe stops at the limit" driven by the injected clock (no real waiting), and the ceiling case becomes "a silent CLI is not stopped before `limit`". Nothing is deleted without that replacement. (Task 5 existed for this and is withdrawn — a branch must compile at every commit.)
- [ ] **Step 6:** commit `feat(hub): end a hub turn by activity, not by a wall clock`.

## Task 2: the probes in polyclave-os

**Files:** `crates/polyclave-os/src/unix.rs`, `crates/polyclave-os/src/windows.rs`, `crates/polyclave-os/src/lib.rs`, tests beside each.

- [ ] **Step 1: failing tests.** `scope_children(marker)` returns the processes carrying the marker minus the caller, its ancestors and the excluded MCP children (argv match); `tree_cpu_time(marker)` returns a monotonically non-decreasing sum for that set; both are empty or zero for an unknown marker and never error.
- [ ] **Step 2:** implement on macOS (`KERN_PROCARGS2` for env, `PROC_PIDTASKINFO` for CPU), Linux (`/proc/<pid>/environ`, `/proc/<pid>/stat`) and Windows (the existing job object plus `GetProcessTimes`, or the toolhelp snapshot the file already uses). A probe that cannot read a process skips it.
- [ ] **Step 3:** commit `feat(os): report the processes and CPU time of a turn scope`.

## Task 3: MCP activity per turn

**Files:** `bins/polyclaved/src/lead_mcp_tools.rs` (or the MCP request path it uses), `crates/polyclave-store` (one timestamp per turn, or an in-memory map keyed by turn and token), tests.

- [ ] **Step 1: failing test.** An MCP request with a turn's token updates that turn's `last_mcp_at`; a request with an unknown token does not; the value is readable by the turn's liveness check.
- [ ] **Step 2:** implement; keep it cheap (one `UPDATE` per request at most, no read per request).
- [ ] **Step 3:** commit `feat(daemon): record the last MCP activity of a hub turn`.

## Task 4: the UI's live-turn line

**Files:** `apps/polyclave-app/ui/src/views/chat.ts`, `apps/polyclave-app/ui/src/i18n.ts`, `apps/polyclave-app/ui/src/styles/chat.css`, `apps/polyclave-app/ui/tests/hub-hygiene.mjs` or a new `turn-liveness.mjs` in both languages.

- [ ] **Step 1: failing browser test.** A running turn shows "working for 3 min · last activity 12 s ago" and a Stop button; pressing Stop calls the cancel path; when the turn ends the line disappears. Both languages, 1440 and 375.
- [ ] **Step 2:** implement with the existing `turn` fields; no new polling loop (the SSE stream already carries turn changes).
- [ ] **Step 3:** commit `feat(ui): show a live hub turn's work time, quiet time and a stop control`.

## Task 5: withdrawn

The four hub-hygiene budget tests cannot survive without the fields Task 1 removes, so their rewrite moved into Task 1's Step 5 rather than leaving the branch uncompilable between two commits. The `HANDOFF.md` note it owed — “hub-hygiene Task 4, `POLYCLAVE_HUB_TURN_IDLE_SECS`/`MAX_SECS`, replaced by spec decision 41” — moves with it to the report at the end of the branch.

## Task 6: let a Worker manage the processes it started

**Why:** the first Run of this branch hung ~50 minutes. The Worker's Seatbelt profile allows `(allow signal (target self))`, so a test process inside a Worker cannot signal the fake CLI it started; `kill_and_wait_child` ignored the failed `SIGKILL` and blocked in `wait_for_exit_without_reaping` (a `waitid` with no deadline), and the test waited forever. Reproduced by the merge reviewer on `main`: plain run 0.34 s, with `POLYCLAVE_TURN_SCOPE` set 0.34 s, with `(deny signal)(allow signal (target same-sandbox))` 0.34 s, with `(allow signal (target self))` hangs. The user's decision: a Worker may manage the processes it starts.

**Files:** `crates/polyclave-adapters/src/claude.rs` (the profile at `:327`), `crates/polyclave-os/src/unix.rs` (`kill_tree`, `kill_and_wait_child`, `wait_for_exit_without_reaping`), tests beside both; `PLAN-ISSUES.md` if the second test cannot be fixed.

- [ ] **Step 1: failing test for the profile.** Whatever test pins the profile text must assert `(allow signal (target same-sandbox))`; if none exists, add one that renders the profile and asserts the line and that `(allow signal (target self))` is gone. State which work-list line allows the change: Task 6 of this list, on the user's decision recorded above.
- [ ] **Step 2: failing test for the refused signal.** Drive `kill_and_wait_child` against a child that refuses `SIGKILL` (a fake that the sandbox lets us create: a child whose own signal is denied to us, or a probe that reports EPERM) and assert it returns within the bound with the failure reported rather than blocking. No real sleeps: the wait is bounded and the test takes the bound as a parameter.
- [ ] **Step 3: the profile.** `(allow signal (target same-sandbox))`: a sandboxed process may signal its own children; another instance of the same profile (another Worker) and any unsandboxed process (the daemon, the user's applications) are still refused with `EPERM`.
- [ ] **Step 4: no hang when a signal is refused.** Check the result of `kill` / `killpg`; on `EPERM` log one line and return instead of waiting. Bound `wait_for_exit_without_reaping` (5 s) so a child that cannot be killed is reported, never waited on forever.
- [ ] **Step 5: the two tests that were skipped.** `agy_one_shot_reviewer_times_out_and_cancels_stalled_child` and `cancelling_a_one_shot_dsh_review_kills_it_and_removes_the_overlay` must run unfiltered inside a Worker and pass. Do not skip them again. If the second still fails, put its cause in `PLAN-ISSUES.md` instead of skipping it.
- [ ] **Step 6:** commit `fix(adapters,os): let a worker signal its own children and never wait on a refused kill`.

## Verification before the review Run

- `cargo test --locked --workspace` with and without `POLYCLAVE_TURN_SCOPE` set in the environment (the marker case is what hid the acp bridge defect).
- The full UI suite; the browser screenshots at 1440 and 375 under `handcheck/hub-turn-liveness/`.
- A live check on the desktop window: a turn that runs `sleep 700 && echo done` stays alive past 10 minutes and finishes; a turn killed with `kill -STOP` on its CLI stops at 15 minutes with the message.
