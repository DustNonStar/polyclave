# Polyclave v5 — run-cleanup: a finished Run leaves no build output, and a full disk stops dispatch

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** the state volume filled to 6.8 GB free of 926 GB because `worktrees/` held 567 GB — 336 Run worktrees, never cleaned, each with its own Cargo `target/` of 6–8 GB. This job makes a finished Run cost what its sources cost, and makes a nearly full disk refuse new Runs instead of failing them halfway.

**Design decision (the merge reviewer, 2026-12-06):** clean up **after each Run**, not one shared `CARGO_TARGET_DIR`. Runs that execute at the same time would block on the shared target lock, so a shared directory trades disk for contention.

## Global Constraints

- One commit per Task, with the tests it names. No new dependency.
- **Never follow a symlink**; delete only inside that Run's own worktree; never touch `.git`, sources, commits or handcheck files.
- A Run that may still be revised (`needs_review`, or a gate waiting for a revise round) keeps its output until it is final.
- Timing in tests from events, never sleeps.
- **Acceptance through the real path:** a fake Run through `spawn_supervised` that builds a fake `target/` in its worktree.

## Task 1: clean up a finished Run's build output

- [ ] **Step 1: failing test.** A Run through `spawn_supervised` whose Worker creates `target/debug/x` (and `node_modules/`, and any `dist/` the work list names) inside its worktree: when the Run reaches `done`, `target/` and `node_modules/` are gone and every source file, `.git` and the commit are still there, and the bytes freed are logged once.
- [ ] **Step 2 (corrected after the Worker's block):** the Run statuses are `pending`, `running`, `done`, `interrupted`, `failed`, `needs_review` (`crates/polyclave-proto/src/dto.rs:171`); `cancelled` and `superseded` are **Attempt** statuses, not Run statuses. A `done` Run is also the input to a PR-gate revise round (`crates/polyclave-core/src/runs.rs:659,762`), so it may still need its build output. Sweep a Run's worktree only when:
  - the Run is `failed` or `interrupted`; or
  - **not on `done` completion at all.** At the moment a Run settles `done` its gate may not exist yet: `runner.rs:702-711` settles the Run and calls its completion sink, while `bins/polyclaved/src/hub_api.rs:1204-1206` schedules gate handling asynchronously, and `hub_api.rs:1957-1975` can create an open gate afterwards. "`done` and no gate" is therefore a **transient** state at completion, and a sweep there would delete output a revise round is about to need.
  Instead, a `done` Run's output is swept when its **gate is closed** — `Merged` or `Failed`, the two closed states of `PrGateStatus` (`crates/polyclave-proto/src/dto.rs:598-614`; there is no `Rejected`) — from the gate's own finalization path, not from Run completion.
  Keep `needs_review`, `pending`, `running` and any `done` Run whose gate is still open. Delete with `symlink_metadata` checks so a symlink inside the worktree is unlinked, never followed. Nothing outside `worktrees/<run>-<attempt>/`.
- [ ] **Step 3: failing test.** A `needs_review` Run keeps its `target/`; a `done` Run keeps it at completion even when no gate exists yet, and a gate opened afterwards can still revise (build) from it; the worktree is swept only when the gate reaches `Merged` or `Failed`.
- [ ] **Step 4:** on daemon startup, sweep worktrees whose Run is `failed` or `interrupted`, or whose gate is already `Merged` or `Failed` — never a `done` Run whose gate is still open and never one with no gate at all. Test: a `failed` Run and a merged-gate `done` Run are cleaned at boot; a `needs_review` one and a `done` one with an open gate are not.
- [ ] **Step 5:** commit `feat(daemon): a finished run leaves no build output`.
- **Files for Tasks 1 and 1b:** the runner and run state (`crates/polyclave-core`), and the two places a gate closes — `crates/polyclave-hub/src/scm_observer.rs:359-365` marks a gate `Merged` inside `ScmObserver::poll_once` (`:390-402` finalizes an automatic merge), while a gate reaches `Failed` in `crates/polyclave-hub/src/pr_gate.rs` (`scm_observer.rs:252-253` skips an already-`Failed` gate and never sets it) — plus the daemon start-up and routes (`bins/polyclaved`) and their tests. Nothing else.

### Task 1b: a done Run whose result is final without a gate (merge review finding)

The predicate above cleans nothing that has no gate — and that is the case that filled the disk: at the time of the merge review 225 of 248 `done` Runs had no gate and no resolution, because no PR gate has opened since 2026-12-02. Without this, the disk fills again before gate-pipeline lands.

- [ ] **Step 1: a `done` Run is also swept when its result is final without a gate** — its result commit is **reachable from the mirror's main**, or it already carries a `resolution` set earlier (a Run resolved while it was `needs_review` and then settled `done`). Note `resolve_run` refuses a `done` Run (`crates/polyclave-core/src/runs.rs:1335-1342`: Accept/Fail/AllowRetry only for `NeedsReview` or `Interrupted`), so this is decided by the startup scan and by the mirror, not by resolving a finished Run.
- [ ] **Step 2: the startup scan** also sweeps `done` Runs with no open gate whose result is final by that rule.
- [ ] **Step 3:** no age rule in this job. If one is wanted for unresolved `done` Runs later, it is a separate rule (for example older than 7 days) with its own log line saying what it swept and why — written into the work list before it is coded.
- [ ] **Step 4: failing tests.** A `done` Run without a gate keeps `target/` at completion; a `done` Run whose commit is reachable from the mirror's main is swept at startup; a `done` Run that carries a `resolution` from an earlier `needs_review` is swept at startup; a `done` Run with an open gate is not swept, and a gate opened after completion still builds from its output.
- [ ] **Step 5:** commit `fix(daemon): sweep a done run when its result is final without a gate`.

## Task 2: a full disk refuses a dispatch

- [ ] **Step 1: failing test.** With free space stubbed below the threshold, `POST /api/runs` is refused with a clear error naming the threshold and the free space, and a host notice is posted to the lead session. Above the threshold the dispatch proceeds.
- [ ] **Step 2:** the threshold defaults to 20 GB, configurable through the settings the daemon already reads; one definition, traced like lesson 45 requires.
- [ ] **Step 3:** commit `feat(daemon): refuse a dispatch when the disk is nearly full`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- Report the freed bytes on this machine after the first real Run under the new code, and the free space before and after.
