# Polyclave v5 — the gate pipeline: from a Worker result to a reviewed PR, without an agent touching GitHub

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** decision 43 — every Worker result goes heterogeneous review → fix rounds (at most two, then the lead) → the host pushes, opens the PR and watches CI → the gate stops at `awaiting_human_approval`; the merge reviewer checks the diff, the CI and the UI at 1440 and 375, approves, and the host merges. No agent sandbox ever holds GitHub credentials.

**Order:** after `worker-sandbox` (its reviewers need loopback and test runs inside the sandbox).

## Global Constraints

- One commit per Task, with the tests it names. No new dependency.
- No auto-merge in this job. The switch is the user's, later, once the pipeline has run cleanly.
- The host's own credentials do the pushing and merging; nothing here hands a token to a sandbox.
- Timing in tests from events, never sleeps.

## Task 1: write down how far the PR gate already goes, before changing it

- [ ] **Step 1:** read the existing gate (`crates/polyclave-hub/src/pr_gate.rs`, the gate routes, the review modes) against decision 43. It is per Run (`polyclave/<runId>`), while a job here is several Tasks on one `dot/<job>` branch.
- [ ] **Step 2:** write a `detail` item in `PLAN-ISSUES.md`: the gap, the two options — a gate per Task, or one gate for the job branch — with the cost of each, and a recommendation. Do not code before this is written.
- [ ] **Step 3:** commit `docs: where the pr gate stops short of the job's flow`.

## Task 1b: what a review must show (user decision, 2026-12-06)

No PR gate has been opened since 2026-12-02: `hub-home-migrate` reached merge review with only "host verified" status checks, and the defect the merge reviewer found — the migration running on **every** Hub turn — was invisible in the diff, because it came from an unchanged caller (`hub_api.rs:2541`) plus a safety rule from the job before it.

- [ ] **Step 1: every Worker result goes through the Reviewer before the branch is reported for merge review**, as row 8.1.3 already says. A "done and verified" status check is not a review and must not be reported as one.
- [ ] **Step 2: the Reviewer's instructions require, and the report shows, three things:**
  - **callers**: for each changed function, who calls it and how often — per turn, per Run, once at startup — with `file:line`, including callers outside the diff;
  - **safety constraints**: the change checked against the constraints of the current job **and** of recently merged jobs in the same area (the work list names them; for `hub-home-migrate` that is worker-sandbox's "nothing a Worker writes reaches the Hub home");
  - **frequency claims**: for "once", "idempotent" or "copy", what happens on the second, tenth and hundredth call in production — not only in the test.
- [ ] **Step 3: the Reviewer receives the work list and the relevant spec decisions**, not only the diff.
- [ ] **Step 4: acceptance.** A test that the Reviewer prompt the host builds contains these requirements, and a test that a gate whose review report lacks the callers section is refused (or sent back for revision).
- [ ] **Step 5:** commit `feat(hub): a review must show its callers and its frequency`.

## Task 2: the gate runs the gates and stops for a human

- [ ] **Step 1: failing test.** A gate on a branch runs `cargo fmt --all -- --check`, clippy, `cargo test --locked --workspace` and the protocol check, plus `tsc`, `npm run build` and `npm run test:browser` when the diff touches the UI, records each result on the gate, and stops at `awaiting_human_approval` even when every one passed.
- [ ] **Step 2:** implement, reusing the commands the CI workflow runs so the two cannot drift; a failure keeps the gate where it is and names the command.
- [ ] **Step 3:** the fix rounds: at most two review rounds, the third escalates to the lead with the diff and the findings.
- [ ] **Step 4:** commit `feat(hub): the gate runs the checks and waits for a human`.
