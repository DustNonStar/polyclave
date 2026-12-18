# A-class follow-up group 3 · `a-stop-evidence`: unconfirmed stops isolate the Attempt, bounded waits, retention

**Why (user, 2026-12-18: "开始第 3 组").** Step 1 of the development order in `NEXT.md`. A-class follow-up group 3 from `docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md`: "优先修复与验收" item 3 and rows R66 (交付、清理与存储), S5b-C11, S5b-C14, S3-C07, R19, S4-C35 (进程、登录和盲审). Tracking keys and acceptance come from `docs/superpowers/plans/v5/57-tracks.csv` and `57-members.csv`. The review's links point at main `ff32a8d`; line numbers below are for main `09fab38`. Locate code by function name where they drift.

**The rule for the whole job.** When the host cannot confirm that a process tree or a Git write has stopped, the result is "unknown", never "stopped" and never a plain failure. Unknown freezes only the affected Attempt's workspace (no reuse, no verification on it, no deletion) through the existing quarantine path (`WriterCheck::Possible`, `crates/polyclave-core/src/classify.rs`, `runner.rs` `settle`, `recovery.rs`). Normal completion and unrelated projects carry on. A wait that cannot be confirmed ends after a bound and hands off to that isolation; it never waits forever.

**Starting point.** main `09fab38`.
- `crates/polyclave-os/src/lib.rs` ~263–284: `StopUnconfirmed` and `is_stop_unconfirmed` exist, and `spawn_supervised` returns it when it cannot reap a broken wrapper (~405–412). Nothing outside `polyclave-os` calls `is_stop_unconfirmed`.
- `crates/polyclave-core/src/runner.rs` ~739–741: `spawn_supervised` `Err(_)` becomes `Exit::error("worker supervisor did not become ready")`, which drops the unconfirmed evidence (S5b-C14). The same file's later stop paths (`wrapper.cancel()`, `wait()`, `kill_and_wait()`, ~765–775 and the settle at ~1118–1240) need the same check.
- `crates/polyclave-os/src/unix.rs` ~200–274: `drain_owned_group` / `drain` report "command stop unconfirmed", but the Git staging path in `crates/polyclave-core/src/runs.rs` (the `map_err` ~1745–1755 that turns any Git error into `Error::Invalid("Host could not stage this Attempt")`) treats it as an ordinary failure (S5b-C11).
- `crates/polyclave-core/src/recovery.rs` ~40–74: startup recovery already classifies `WriterCheck::Possible`; external Git writes without stop evidence do not reach it (R19).
- `crates/polyclave-store/src/project_delete.rs` `live_work` ~75–95: retention keys on `t.writer_check='possible' AND r.status='needs_review'`, so an older generation that may still write is no longer retained once the current Run's status changes (R66).
- `crates/polyclave-hub/src/cli_provider.rs` ~1475–1560 (Hub turn reader and stop) and `bins/polyclaved/src/hub_api/one_shot.rs` ~139–178, 251–305 (one-shot reviewers and council seats): a handle that cannot be confirmed is joined without a bound (S3-C07, S4-C35). Both map `spawn_supervised` errors to `Error::NotStarted`, losing the unconfirmed evidence.

## Dispatch

New Ticket, budget 5 Runs (three Workers, one review, one fix). Workers `agy` / `gemini-4-neon-medium` / `medium`. Review `dsh` / `deepseek-official/deepseek-flash` / `max`, `review_only`. Branch `lead/a-stop-evidence` from main `09fab38`. Workers run the host-run checks they can while coding; the host gate stays independent. Send the early check line after Task 1; post the ready line when macOS and Windows CI are green. Every Gemini commit carries the Gemini co-author line from AGENTS.md rule 6. Never call any RunPod or GitHub MCP tool.

### Task 1 · S5b-C14 + S5b-C11 — unconfirmed stops reach the Attempt

Commit: `fix(core): carry unconfirmed supervisor and Git stops into Attempt isolation`

Allowed paths: `crates/polyclave-os/src/lib.rs`, `crates/polyclave-os/src/unix.rs`, `crates/polyclave-os/src/windows.rs`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/src/runs.rs`, `crates/polyclave-core/src/mirror.rs`, `crates/polyclave-core/src/stage.rs`, `crates/polyclave-core/src/worktree.rs`, `crates/polyclave-core/src/classify.rs`, `crates/polyclave-core/src/lib.rs`, `crates/polyclave-core/tests/**`, `crates/polyclave-os/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. In `runner.rs`, when `spawn_supervised`, `cancel`, `wait` or `kill_and_wait` fails with `is_stop_unconfirmed`, settle the turn with `WriterCheck::Possible` (Attempt quarantined, workspace frozen) instead of a plain error. Other start failures keep their current behaviour. On Windows the Job object confirmation follows the same rule.
2. Give the Git command path a typed "stop unconfirmed" error (from `unix.rs` `drain`) and, in `runs.rs`, turn it into the same persistent quarantine of that Attempt rather than `Error::Invalid`. An ordinary Git failure stays an ordinary failure.
3. A quarantined Attempt is never reused, verified or deleted until recovery confirms the writer is gone. Other Attempts and projects are unaffected.

**Acceptance through the real path.** Through `spawn_supervised` with a `/bin/sh` wrapper that `exec`s a differently named binary and leaves a long-lived helper child that ignores the stop (AGENTS.md delivery rule 2), show that the Run ends with the Attempt quarantined (`writer_check='possible'`), not "error" and not "completed", and that a second Run in another project completes normally. A second test drives a Git staging write whose stop cannot be confirmed and shows persistent quarantine. Both fail on main `09fab38`. Name every existing test changed in the commit body with the reason.

### Task 2 · R19 + R66 — one isolation record across entries, and retention that follows it

Commit: `fix(core,store): isolate unconfirmed external Git writes and keep their retention`

Allowed paths: `crates/polyclave-core/src/recovery.rs`, `crates/polyclave-core/src/runs.rs`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-store/src/project_delete.rs`, `crates/polyclave-store/src/lib.rs`, `crates/polyclave-store/tests/**`, `crates/polyclave-core/tests/**`, `bins/polyclaved/src/hub_api.rs` and its test modules (project delete entry only), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. External Git writes that the host started and cannot confirm stopped feed the same isolation record as Task 1, so startup recovery (`recovery.rs`) sees them.
2. `project_delete.rs` `live_work` retains the workspace while any generation of the project still has `writer_check='possible'` that recovery has not cleared, whatever the current Run's status is. Clearing happens only when recovery confirms the writer is gone. Retention of unrelated projects does not change.

**Acceptance through the real path.** Joint test with Task 1 (as the review asks for R19, S5b-C11 and R66): an older Attempt left with an unconfirmed writer, then the Run moves on (redispatch or accept), then project delete is requested through the production delete entry: the old workspace is retained and the delete reports it as retained. After recovery confirms the writer is gone, delete proceeds. Fails on main `09fab38`. Name every existing test changed in the commit body with the reason.

### Task 3 · S3-C07 + S4-C35 — bounded waits for Hub turns and one-shots

Commit: `fix(hub,daemon): bound unconfirmable waits in Hub turns and one-shots`

Allowed paths: `crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-hub/src/lib.rs`, the `cli_provider.rs` test modules, `bins/polyclaved/src/hub_api/one_shot.rs`, `bins/polyclaved/src/hub_api.rs` and its test modules (one-shot and Hub turn stop only), `crates/polyclave-os/src/lib.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. A Hub turn reader or stop whose handle cannot be confirmed waits at most a fixed bound (name it as a constant; process exit events and barriers decide normal timing, AGENTS.md rule 4), then records the turn as stop-unknown, hands the process identity to isolation recovery, and returns. It does not claim the process stopped.
2. One-shot reviewers and council seats (`one_shot.rs`) follow the same rule; keep the unconfirmed evidence instead of mapping it to `Error::NotStarted`.
3. Ordinary output and ordinary cancellation keep today's behaviour; other projects' turns and one-shots keep running.

**Acceptance through the real path.** Through `spawn_supervised` with the wrapper-plus-helper CLI shape that holds stdout open and ignores the stop: a Hub turn and a one-shot each return within the bound with stop-unknown recorded, and a concurrent turn in another project completes. Both fail (hang) on main `09fab38`; give the test its own outer timeout so a regression fails instead of hanging CI. Name every existing test changed in the commit body with the reason.

### Not in this job

A-class group 5 and the loose gaps; the M02 tool safety floor; any UI change. Windows behaviour is covered by CI; say in the report which paths were exercised only on macOS.
