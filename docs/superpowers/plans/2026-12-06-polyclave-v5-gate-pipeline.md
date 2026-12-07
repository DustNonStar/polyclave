# Polyclave v5 — the gate pipeline: from a Worker result to a reviewed PR, without an agent touching GitHub

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** decision 43 — every Worker result goes heterogeneous review → fix rounds (at most two, then the lead) → the host pushes, opens the PR and watches CI → the gate stops at `awaiting_human_approval`; the merge reviewer checks the diff, the CI and the UI at 1440 and 375, approves, and the host merges. No agent sandbox ever holds GitHub credentials.

**Order:** after `worker-sandbox` (its reviewers need loopback and test runs inside the sandbox). Split into three jobs that each merge on their own: `gate-review` → `gate-local` → `gate-cleanup`.

## Global Constraints

- One commit per Task, with the tests it names. No new dependency.
- No auto-merge in this job. The switch is the user's, later, once the pipeline has run cleanly.
- The host's own credentials do the pushing and merging; nothing here hands a token to a sandbox.
- Timing in tests from events, never sleeps.
- Every job branch is `lead/<job>`.
- Workers cannot run `test_hub`, loopback-bind or nested `sandbox-exec` tests; the host runs them.
- Each job gets one Reviewer Run before its ready line.

---

## Job A: `gate-review` (first: it unblocks every later review)

Branch: `lead/gate-review`

### Task A1 (was Task 1): write down how far the PR gate already goes, before changing it

- [ ] **Step 1:** read `crates/polyclave-hub/src/pr_gate.rs`, the gate routes and the review modes against decision 43. The gate is per Run (`polyclave/<runId>`), while a job is several Tasks on one `lead/<job>` branch.
- [ ] **Step 2:** write a `detail` item in `PLAN-ISSUES.md` with the gap, two options (a gate per Task, or one gate for the job branch), the cost of each and a recommendation, before any code.
- [ ] **Step 3: acceptance (real-path).** `PLAN-ISSUES.md` records exact `file:line` references from `crates/polyclave-hub/src/pr_gate.rs`, the gate routes and the review modes, both options with their costs, and a recommendation before any implementation commit.
- [ ] **Step 4:** commit `docs: where the pr gate stops short of the job's flow`.

### Task A2 (new, user decision 2026-12-07): review-only Runs must be able to report

Today a review-only Attempt with no commit cannot `submit_result` (refused), so the reviewer's verdict is lost, and the lead cannot read any Run's report: `get_run_diff` on a Run with no result only says "no result or observed SHA".

- [ ] **Step 1:** allow a review Run to submit a report without a commit (or write it to a host-owned report path outside the repository).
- [ ] **Step 2:** add a read-only host tool to the Hub that returns a Run's status, Attempt status, end reason, the Worker's final report text and the review verdict.
- [ ] **Step 3: acceptance (real-path).** A fake review Worker through the real dispatch path submits a report with no commit, and a Hub turn on a non-dsh fake CLI reads that report and verdict through the new tool.
- [ ] **Step 4:** commit `feat(hub): let review-only runs submit reports and expose run reports`.

### Task A3 (was Task 1b, user decision 2026-12-06): what a review must show

No PR gate has been opened since 2026-12-02: `hub-home-migrate` reached merge review with only "host verified" status checks, and the defect the merge reviewer found — the migration running on **every** Hub turn — was invisible in the diff, because it came from an unchanged caller (`hub_api.rs:2541`) plus a safety rule from the job before it.

- [ ] **Step 1:** every Worker result goes through the Reviewer before the branch is reported for merge review, as row 8.1.3 already says. A "done and verified" status check is not a review and must not be reported as one.
- [ ] **Step 2:** the Reviewer's instructions require, and the report shows, three things:
  - **callers**: for each changed function, who calls it and how often — per turn, per Run, once at startup — with `file:line`, including callers outside the diff;
  - **safety constraints**: the change checked against the constraints of the current job **and** of recently merged jobs in the same area (the work list names them; for `hub-home-migrate` that is worker-sandbox's "nothing a Worker writes reaches the Hub home");
  - **frequency claims**: for "once", "idempotent" or "copy", what happens on the second, tenth and hundredth call in production — not only in the test.
- [ ] **Step 3:** the Reviewer receives the work list and the relevant spec decisions, not only the diff.
- [ ] **Step 4: acceptance (real-path).** A test that the Reviewer prompt the host builds contains these requirements, and a test that a gate whose review report lacks the callers section is refused (or sent back for revision).
- [ ] **Step 5:** commit `feat(hub): a review must show its callers and its frequency`.

---

## Job B: `gate-local` (after Job A `gate-review` merges)

Branch: `lead/gate-local`

### Task B1 (was Task 2): the gate runs the checks and stops for a human

- [ ] **Step 1: failing test.** A gate on a branch runs `cargo fmt --all -- --check`, clippy, `cargo test --locked --workspace` and the protocol check, plus `tsc`, `npm run build` and `npm run test:browser` when the diff touches the UI, records each result on the gate, and stops at `awaiting_human_approval` even when every one passed.
- [ ] **Step 2:** implement, reusing the commands the CI workflow runs so the two cannot drift; a failure keeps the gate where it is and names the command.
- [ ] **Step 3:** the fix rounds: at most two review rounds, the third escalates to the lead with the diff and the findings.
- [ ] **Step 4: acceptance (real-path).** Through the real gate execution path on a branch, the gate runs the CI-aligned check commands, records each result on the gate, stops at `awaiting_human_approval` when all pass, names the failing command on failure, and escalates on the third review round.
- [ ] **Step 5:** commit `feat(hub): the gate runs the checks and waits for a human`.

### Task B2 (was Task 1c, user decision 2026-12-07): a project with no GitHub works end to end

- [ ] **Step 1:** support a `local_only` gate without a PR (a branch and its checks), where host-run checks stand in for CI with output recorded.
- [ ] **Step 2:** keep the Reviewer required; the human merge review happens locally and the host merges into `main` locally, with no push, no force-push, and no remote branch deletion.
- [ ] **Step 3:** the merge moves the job branch, so a lead without a shell no longer needs someone to fast-forward `lead/<job>`.
- [ ] **Step 4: acceptance (real-path).** A `local_only` project with no remote goes from a Worker result to merged `main`, and the gate history shows the checks, the review and the approval.
- [ ] **Step 5:** commit `feat(hub): support local_only gates without github`.

---

## Job C: `gate-cleanup` (after Job B `gate-local` merges)

Branch: `lead/gate-cleanup`

### Task C1 (was Task 1d, user decision 2026-12-07): branches are deleted once the merge is confirmed

- [ ] **Step 1:** on every confirmed merge the host deletes `polyclave/<runId>` in the project and `agent/<runId>/a<n>` in the mirror.
- [ ] **Step 2:** one-time cleanup of existing `polyclave/*` (about 140): delete when the Run is failed or interrupted, or when `git cherry main <branch>` prints only `-` lines; keep and report anything else; never delete a branch checked out in a worktree.
- [ ] **Step 3: acceptance (real-path).** Test both through the real path on a scratch repository: a merged Run's branch and mirror ref disappear; an unmerged branch survives and is reported; a checked-out branch survives.
- [ ] **Step 4:** commit `feat(hub): delete merged run branches and mirror refs`.

### Task C2: also prune the mirror's `refs/bases/<runId>` for deleted Runs

- [ ] **Step 1:** apply the same confirmed-merge and one-time cleanup rules to the mirror's `refs/bases/<runId>` for deleted Runs (never prune a ref for an unmerged or checked-out Run).
- [ ] **Step 2: acceptance (real-path).** Through the real path on a scratch repository, `refs/bases/<runId>` is pruned for deleted Runs while unmerged and checked-out Runs' refs survive.
- [ ] **Step 3:** commit `feat(hub): prune mirror refs/bases for deleted runs`.
