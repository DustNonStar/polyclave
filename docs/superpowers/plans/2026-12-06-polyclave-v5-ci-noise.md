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
- [ ] **Step 3b (early-check finding): the privacy scan must still run on every push, docs-only included.** It lives inside the job that `paths-ignore` now skips (`check.yml` line ~56), and `docs/`, `HANDOFF.md` and `handcheck/` are exactly where local paths and long file names have leaked before (LESSONS 35). Move `scripts/privacy-scan.sh` into its own small job or workflow with **no** `paths-ignore` (ubuntu, seconds), keep it named in the merge rule, and show it running on a docs-only push.
- [ ] **Step 4:** commit `ci: skip the gate for docs-only pushes, and say so in the merge rule`.

## Task 2: the two flaky tests

**Impact scan (lesson 44, before writing this Task):** both failures live in existing tests, so this Task is the one place where a test may change. Authorized by name, and nothing else:
- `bins/polyclaved/src/hub_api/tests.rs`: `scm_events_route_to_the_owning_hub_and_wake_it` — the counting assertions may change only if the fix shows that two observations are correct; otherwise the product change keeps them as they are.
- `crates/polyclave-core/tests/worker.rs`: `revision_commit_and_stage_preserves_prior_attempt_changes_with_partial_paths` and the helper at `:694-710` that opens the loopback connection.
- `tests/fixtures/fake_agent.rs` (the fake Worker) — in scope: its `TcpStream::connect` calls at `:75` and `:182` are the shape that must copy the real Worker's launch, and it is the fixture the Windows failure goes through.
- No other test, fixture or assertion is authorized. If the change contradicts one, do not edit it: finish the change, run the full suite, and report every conflict in **one** `PLAN-ISSUES.md` entry (lesson 44), not one per Run.

- [ ] **Step 1: `scm_events_route_to_the_owning_hub_and_wake_it`.** On macOS CI `hub-b` ends with two host observations for one event (`left 2, right 1`); locally it passes every time. Find what records the second one — a second `poll_once`, a wake path that observes again, or an event replayed by the mock — and make the observation idempotent per event id, or prove the second write is correct and say so before touching the assertion. Drive it with a barrier, not a sleep.
- [ ] **Step 2: `revision_commit_and_stage_preserves_prior_attempt_changes_with_partial_paths`.** On `windows-latest` the fake Worker's loopback connect times out with `Os { code: 10060 }`. Fix it at the fake, the way the real Worker connects (lesson 38): a bounded retry with a documented reason, or a listener that is provably ready before the Worker starts — an event, never a longer sleep.
- [ ] **Step 3:** run both tests in a loop (20×) on macOS, and record the Windows result from CI.
- [ ] **Step 4:** commit `test: stop the two flaky failures CI keeps reporting`.

## Task 3: push at milestones, not every commit

- [ ] **Step 1:** in `scripts/lead/README.md`, replace "push after each commit" with: run the gates locally first; push a branch at milestones — after a Task is done and reviewed, and for the final report — not after every small commit.
- [ ] **Step 2:** commit `docs: push a branch at milestones, not on every commit`.
