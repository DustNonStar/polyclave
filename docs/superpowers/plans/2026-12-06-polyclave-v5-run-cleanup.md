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

## Task 1: sweep build caches, with an O(1) predicate and no lock across a filesystem walk

The design, in full. Earlier drafts in this file's history are superseded; this section is the only rule.

**Predicate: O(1), from the database only, checked under `RunManager.gate`:**
- the Run is not in the runner's active set and has no `running` Attempt; and
- the Run is `failed` / `interrupted`, or the Run's `updated_at` is more than 6 h ago.

No file mtime walk at all. A gate build later is protected by gate-pipeline's own guard; until then gates do not run.

**Delete: rename under the lock, remove outside it.**
1. Background only: once at startup **after** the HTTP server listens, then hourly (`spawn_blocking`). Never inside `schedule` / `schedule_revision`.
2. Read candidate rows and the active-id snapshot with no locks held.
3. Per candidate: take `gate` briefly, re-check the predicate, and `rename` each existing top-level `target` / `node_modules` / `dist` (`symlink_metadata` first; a symlink is just unlinked) to `.polyclave-swept-<name>-<unix_ts>` in the same worktree. O(1) syscalls, then release `gate`.
4. Outside every lock: sum bytes and `remove_dir_all` the renamed entries. Also remove any leftover `.polyclave-swept-*` from an earlier crash.
5. Log once per sweep: duration, worktrees swept, total bytes. Errors logged, never returned to a caller.

**Dispatch guard:** in `schedule` / `schedule_revision`, only a free-space check of the state volume (`statvfs` / `GetDiskFreeSpaceExW`; one default, 20 GB, configurable). Below it, refuse with a reason naming free bytes and the threshold. No sweep call there.

**Tests** (existing ones unchanged unless named here): keep `idle_worktree_removes_only_root_build_caches` as it is; predicate test from database states (running Attempt kept, `failed` swept at once, `done` older than 6 h swept, `done` newer kept); the rename-then-remove leaves no `.polyclave-swept-*`; a `schedule` call completes while a sweep holds a barrier between steps 3 and 4 (barrier, not sleep); low-disk refusal through the real dispatch path with the free-space probe stubbed; keep `bins/polyclaved/tests/startup_sweep.rs` (real daemon) and make it wait for the background sweep through a log line or a barrier.

**Files:** `crates/polyclave-core` (runner, runs, worktree), `bins/polyclaved` (startup, dispatch route) and their tests. Nothing under `crates/polyclave-hub`.

## Task 2: a full disk refuses a dispatch

- [ ] **Step 1: failing test.** With free space stubbed below the threshold, `POST /api/runs` is refused with a clear error naming the threshold and the free space, and a host notice is posted to the lead session. Above the threshold the dispatch proceeds.
- [ ] **Step 2:** the threshold defaults to 20 GB, configurable through the settings the daemon already reads; one definition, traced like lesson 45 requires.
- [ ] **Step 3:** commit `feat(daemon): refuse a dispatch when the disk is nearly full`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- Report the freed bytes on this machine after the first real Run under the new code, and the free space before and after.
