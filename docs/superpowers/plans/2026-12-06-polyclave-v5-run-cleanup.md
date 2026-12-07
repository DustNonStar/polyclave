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

## Task 1: sweep build caches from worktrees nobody is building in

`target/`, `node_modules/` and a named `dist/` are **build caches**: deleting them never loses work, and a later revise round or gate build only rebuilds, more slowly. So the rule does not need to know whether a Run is final. It only needs to know that nobody is building here right now.

- [ ] **Step 1: the rule.** Sweep a Run's worktree build output when **all** of these hold, checked at sweep time:
  - the Run has no running Attempt;
  - the worktree has not been written for at least **6 hours** — or the Run is `failed`/`interrupted`, which sweeps at once.

  **There is no gate condition at all.** Six hours without a write is the evidence that no build, review or revise round is running; asking which gate state means "building" is exactly the lifecycle question this rule exists to avoid. Nothing else gates it: no `done`-completion hook, no gate-finalization hook, no resolution check, no gate lookup.
- [ ] **Step 1b: exactly three paths are removed**, and only at the top of the Run's own worktree: `target/`, `node_modules/`, and `dist/` (the directory at the worktree root, not a `dist/` nested deeper — a nested one may be fixture data).
- [ ] **Step 2: when it runs.** At daemon startup, then every hour, and once before each dispatch.
- [ ] **Step 3: how it deletes.** Only inside `worktrees/<run>-<attempt>/`; never follow a symlink (`symlink_metadata`, then unlink the link itself); never touch `.git`, sources or commits; log the bytes freed per worktree.
- [ ] **Step 4: tests, written first.**
  - a Run with a running Attempt keeps `target/`;
  - an idle `failed` Run loses it immediately;
  - an idle `done` Run older than 6 h loses it;
  - a `done` Run newer than 6 h keeps it;
  - a gate opened after a sweep still builds — the cache is rebuilt, the work is intact;
  - a symlink inside the worktree is unlinked, its target untouched.
- [ ] **Step 5: real-path acceptance.** Drive the daemon's startup sweep on a scratch state dir that holds one worktree per case above, and assert the outcomes.
- [ ] **Step 6:** commit `feat(daemon): sweep build caches from idle run worktrees`.
- **Files:** `crates/polyclave-core` (runner and the sweep), `bins/polyclaved` (startup, the hourly tick, the pre-dispatch call, the free-space refusal), `crates/polyclave-store` only if a query is needed, and their tests. **No changes in `crates/polyclave-hub`** — no hook in `scm_observer.rs` or `pr_gate.rs`.

## Task 2: a full disk refuses a dispatch

- [ ] **Step 1: failing test.** With free space stubbed below the threshold, `POST /api/runs` is refused with a clear error naming the threshold and the free space, and a host notice is posted to the lead session. Above the threshold the dispatch proceeds.
- [ ] **Step 2:** the threshold defaults to 20 GB, configurable through the settings the daemon already reads; one definition, traced like lesson 45 requires.
- [ ] **Step 3:** commit `feat(daemon): refuse a dispatch when the disk is nearly full`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- Report the freed bytes on this machine after the first real Run under the new code, and the free space before and after.
