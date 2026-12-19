# Follow-up · `stall-watch`: the host ends a stuck command inside a Worker turn

**Why (user, 2026-12-18: "这里我们是不是应该优化一下宿主，让宿主来监控一下进程是否都正常", then "自动结束卡住命令").** During `a-stop-evidence`, Worker Run refbdb6e6 hung for about an hour twice: its own `cargo test --workspace` stopped in a test binary at 0% CPU (`acp_bridge` `reviewer_refuses_edit_without_cancelling_turn_and_submits_review`, then `worker` `worker_cancels_without_correction_and_removes_only_turn_files`), and the agy turn waited on that command forever. The host noticed nothing; the merge reviewer found it by hand and stopped the processes with the user's OK. Decision S7-C08 is revised (`docs/superpowers/specs/v5/11-decisions.md`, `07-scheduling.md` "诊断要看证据"): the host ends the stuck command automatically, under narrow conditions. Tracking key S7-C08 (M03), with the A-class loose gaps (`NEXT.md` step 1).

**The rule.** A Worker turn is stuck only when all four hold, continuously, for longer than a configurable limit (default 10 minutes):
1. no new agent event or output from the CLI;
2. no file change in the Attempt's worktree (outside `target/`);
3. the processes that appeared after the turn's baseline use almost no CPU (summed CPU time grows less than a small named threshold over the window);
4. none of those processes is waiting on a host-visible network connection or a Polyclave lock.

Then the host ends only the deepest process of the newest descendant chain (the stuck command, for example a test binary), never the CLI, the supervisor, the ACP bridge or the Run. The CLI gets the command's failure back and continues; uncommitted changes stay. Each action is recorded (Run, turn, command line with private paths redacted, pid, how long it was stuck) and sent to the lead as a host message. Silence alone or low CPU alone never ends anything. No model heartbeat is added.

**Starting point.** main after `a-stop-evidence` merges. The Hub already has the building blocks in `crates/polyclave-hub/src/cli_provider.rs` ~1000–1130: `OsLivenessProbe` (baseline of the turn's own processes by pid at the first line, then `polyclave_os::scope_children`, `scope_subtree`, `tree_cpu_time`) and `Liveness`. Worker turns run through `crates/polyclave-core/src/runner.rs` with the same supervisor and turn scope marker (`TURN_SCOPE_ENV`). Reuse the sampling; do not copy it.

## Dispatch

New Ticket, budget 4 Runs (two Workers, one review, one fix). Workers and review per `NEXT.md` "Models". Branch `lead/stall-watch` from the latest main. Workers run only the tests they add or touch, never the whole workspace (the host gate runs the full suite). Early check line after Task 1; ready line when macOS and Windows CI are green. Never call any RunPod or GitHub MCP tool.

### Task 1 · detect a stuck Worker command and end only it

Commit: `feat(core): end a stuck command inside a Worker turn`

Allowed paths: `crates/polyclave-os/src/lib.rs`, `crates/polyclave-os/src/unix.rs`, `crates/polyclave-os/src/windows.rs`, `crates/polyclave-os/tests/**`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/src/lib.rs`, a new `crates/polyclave-core/src/stall.rs`, `crates/polyclave-core/tests/**`, `crates/polyclave-hub/src/cli_provider.rs` (only to move the shared probe into `polyclave-os` or `polyclave-core`), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Move or share the liveness sampling so Worker turns use the same baseline and tree sampling as Hub turns.
2. Add the four-condition watch to Worker turns, with the limit and CPU threshold as named constants and a host setting for the limit (Task 2 exposes it). Pick the target as the deepest process of the newest chain created after the baseline; end it with the platform's group-safe stop for that process only.
3. Record the action as a turn event and send one host message to the lead's Hub session.

**Acceptance through the real path.** Through `spawn_supervised` with a `/bin/sh` wrapper that `exec`s a differently named fake CLI (AGENTS.md delivery rule 2): the fake CLI starts a child command that sleeps at 0% CPU and holds its output; with a short test limit the host ends that child only, the fake CLI sees the failure, writes a file and finishes the turn normally, and the record names the child. Negative cases in the same file: a child that burns CPU (a busy loop) and a turn whose CLI keeps printing are not touched past the limit; a turn that writes files is not touched. The positive test fails (hangs, with its own outer timeout) on main. Windows runs the same test through CI where the platform allows; say which parts are Unix-only.

### Task 2 · setting and visibility

Commit: `feat(daemon): stall limit setting and stuck-command records`

Allowed paths: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs` and its test modules, `crates/polyclave-store/src/**` (one settings key and the record table or event kind), `crates/polyclave-store/tests/**`, `crates/polyclave-proto/src/dto.rs`, `apps/polyclave-app/ui/src/generated/proto.ts` (generated only), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. A host setting for the stall limit (minutes; 0 turns the automatic stop off and keeps only the record and the lead message), validated like the other settings.
2. `get_run` and the Run's events show each stuck-command record.

**Acceptance.** A settings test (valid, invalid, 0 = record only) and a `get_run` test showing a record through the HTTP entry. No UI change in this job beyond the generated protocol file.

### Not in this job

Hub turns already have their own liveness (`hub-turn-liveness`); leave their behaviour unchanged except for sharing code. One-shot reviewers and council seats are covered by `a-stop-evidence` Task 3 bounds. A per-command time limit inside each vendor CLI is out of scope.
