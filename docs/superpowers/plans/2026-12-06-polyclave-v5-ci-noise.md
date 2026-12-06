# Polyclave v5 — CI noise: stop mailing the user about work in progress

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** the user got about twenty "CI failed" e-mails in a day while `main` was green every time. Three sources: real failures on pushed work-in-progress, two known flaky tests, and a full macOS + Windows run on every push, docs-only ones included.

**Order:** right after `hub-turn-liveness` merges, before `hub-secretary-loop`.

## Global Constraints

- One commit per Task, with the tests it names. No new dependency.
- Never weaken an assertion; a flaky test is fixed, not relaxed.
- Timing in tests comes from barriers and events, never from sleeps (`AGENTS.md` rule 4).
- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, and the UI suite where it applies.
- **Acceptance through the real path (user rule 2, 2026-12-06):** every Task names a check that exercises production, not an inner helper — Task 1 by two real pushes (one docs-only, one code) and the runs they do or do not start; Task 2 by the tests themselves, run in a loop here and on the platform where they failed; Task 3 by the playbook text the next job actually follows.
- **Early check (user rule 3):** after Task 1 is on the branch, the lead tells the user `early check ready: dot/ci-noise @ <sha>` with the two pushes to try, and the merge reviewer runs it before Task 2 starts.

## Task 1: docs-only pushes skip CI

- [ ] **Step 1:** in `.github/workflows/check.yml`, add a `paths-ignore` for `docs/**`, `HANDOFF.md`, `PLAN-ISSUES.md`, `NEXT.md`, `REVIEWER.md`, `DESIGN.md` and `handcheck/**` on `push` and `pull_request`, keeping `branches: [main, 'dot/**']`.
- [ ] **Step 2:** the merge rule must still hold, and it is now: *the branch head is green, or every commit after the last green commit touches only ignored paths*. Write exactly that sentence in `AGENTS.md` (the user approved this wording) and in `scripts/lead/README.md`.
- [ ] **Step 3:** prove it — push a docs-only commit and show no run was created, then push a one-line code commit and show a run was. Record both in `HANDOFF.md`.
- [ ] **Step 4:** commit `ci: skip the gate for docs-only pushes, and say so in the merge rule`.

## Task 2: the two flaky tests

- [ ] **Step 1: `scm_events_route_to_the_owning_hub_and_wake_it`** (`bins/polyclaved/src/hub_api/tests.rs:2865`). On macOS CI `hub-b` ends with two host observations for one event (`left 2, right 1`); locally it passes every time. Find what records the second one — a second `poll_once`, a wake path that observes again, or an event replayed by the mock — and make the observation idempotent per event id (or prove the second write is correct and fix the assertion's premise). Drive it with a barrier, not a sleep.
- [ ] **Step 2: `revision_commit_and_stage_preserves_prior_attempt_changes_with_partial_paths`** (`crates/polyclave-core/tests/worker.rs:704`). On `windows-latest` the fake worker's loopback connect times out with `Os { code: 10060 }`. Give the fake worker a bounded retry with a documented reason (a Windows connect to a listening socket can lose the first SYN on a loaded runner), or make the listener ready before the worker starts — an event, not a longer sleep.
- [ ] **Step 3:** run both tests in a loop (20×) on macOS, and record the Windows result from CI.
- [ ] **Step 4:** commit `test: stop the two flaky failures CI keeps reporting`.

## Task 3: push at milestones, not every commit

- [ ] **Step 1:** in `scripts/lead/README.md`, replace "push after each commit" with: run the gates locally first; push a branch at milestones — after a Task is done and reviewed, and for the final report — not after every small commit.
- [ ] **Step 2:** commit `docs: push a branch at milestones, not on every commit`.
