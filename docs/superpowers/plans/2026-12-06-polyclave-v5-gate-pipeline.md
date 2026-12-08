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

Decision (merge reviewer, 2026-12-07): option 2 of the resolved A1 item in `PLAN-ISSUES.md`.

Branch: `lead/gate-local`

### Task B1 (was Task 2): one gate for the job branch, with host-run checks

- [ ] **Step 1: failing tests.** Write failing tests covering:
  - `run_pr_gate` (`bins/polyclaved/src/hub_api/tools.rs:143-194`), `POST /api/pr-gates/{id}/run` (`bins/polyclaved/src/hub_api/http.rs:176,1409-1455`), and `open_pr_gate` (`bins/polyclaved/src/lead_mcp_tools.rs:395,448-494`) targeting a job branch `lead/<job>` and base `main` across multiple Tasks' Runs, rejecting a second active gate for the same job branch;
  - auto-offered gates (`offer_pr_gate_for_done_locked`, `bins/polyclaved/src/hub_api.rs:1910-1988`) passing `work_list` to the Reviewer on every job-branch gate (deferred gate-review item 5);
  - refusing any `base..lead/<job>` range exceeding the 24-chunk `reviewable_diff` limit (`crates/polyclave-hub/src/pr_gate.rs:1607-1618`) with a message naming both the chunk count and `24`, never reviewing in part;
  - AI review and up to two fix rounds running *before* any push or PR, and escalating to the lead with the diff and findings on the third `Revise` round;
  - host-run CI-aligned checks (`cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, protocol check, UI checks when UI files are touched, and `scripts/privacy-scan.sh`) recorded on the gate, failing with the failing command name, and stopping at `awaiting_human_approval` when all pass.
- [ ] **Step 2: job-branch gate keying and range targeting.** Update `pr_gates` (`crates/polyclave-store/src/stage2.rs:197,777-789`), `pr_gate_defaults` (`bins/polyclaved/src/hub_api.rs:2053-2120`), and `prepare_pr_gate_run` (`hub_api.rs:2123-2271`) so a gate can target a job branch `lead/<job>` against `main` (`base..lead/<job>` across all Tasks' Runs) rather than only a single `polyclave/<runId>`. Key job-branch gates by `(ticket_id, job_branch)` (with `run_id` optional/nullable or the initiating Run) and enforce at most one active gate per job branch. Ensure `work_list` is populated for every job-branch gate, including auto-offered ones (`offer_pr_gate_for_done_locked`).
- [ ] **Step 3: 24-chunk refusal and review-before-push ordering.** In `execute_admitted_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:1401`), refuse any range over the 24-chunk `reviewable_diff` limit (`1607-1618`, `2083-2092`) with a clear error naming the chunk count and the 24-chunk limit; never review part of a range. Reorder execution so AI review and fix rounds (`MAX_REVISE_ROUNDS = 2` at `pr_gate.rs:27,1945`; third round escalates to the lead with diff and findings) run *before* `push_verified_sha` (`1626-1655`) and `open_or_find_pr` (`1657-1673`). Each fix round dispatches a Worker Run based on `lead/<job>` and advances `lead/<job>` only by fast-forward to its verified result.
- [ ] **Step 4: host-run CI-aligned checks.** After review passes (and before stopping at `awaiting_human_approval`), run the CI-aligned check commands on the host, reusing the CI workflow's exact commands so the two cannot drift: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, the protocol check (`git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` after regeneration), `tsc --noEmit`, `npm run build`, and `npm run test:browser` under `apps/polyclave-app/ui` (when the range touches `apps/polyclave-app/ui`), and `scripts/privacy-scan.sh`. Run all checks without network and without GitHub credentials. Record each result (command, exit status, bounded output) on the gate; a failure keeps the gate where it is and names the failing command. Even when every check passes, stop at `awaiting_human_approval`.
- [ ] **Step 5: acceptance (real-path).** Through the real gate execution path on a scratch repository with a `lead/<job>` branch containing two commits from two Runs: the whole `main..lead/<job>` range is reviewed (with `work_list`), the CI-aligned checks run and are recorded on the gate, a failing check keeps the gate and names its command, an over-24-chunk range is refused with chunk count and limit, the third review round escalates to the lead, and an all-pass gate stops at `awaiting_human_approval`.
- [ ] **Step 6:** commit `feat(hub): the gate runs the checks and waits for a human`.

### Task B2 (was Task 1c, user decision 2026-12-07): a project with no GitHub works end to end

- [ ] **Step 1: failing test.** On a `local_only` scratch repository with no remote and a `lead/<job>` branch with Worker commits, approving the gate merges `lead/<job>` into `main` locally by fast-forward only, refuses non-fast-forward or dirty-worktree moves with a clear message, updates `lead/<job>` without touching remote refs, and leaves gate history showing checks, review(s), and approval.
- [ ] **Step 2: local-only fast-forward merge.** Replace `approve_local_pr_gate` (`bins/polyclaved/src/hub_api.rs:1728-1783`, which today only fast-forwards `polyclave/<runId>` via `publish_result_branch` at `:1754`) so approving a `local_only` job-branch gate merges `lead/<job>` into `main` locally by fast-forward only (refuse with a clear message if not a fast-forward; never rebase, never force), with no push, no force-push, and no remote branch deletion.
- [ ] **Step 3: job-branch move and worktree safety.** Move `lead/<job>` as part of the local merge so a lead without a shell no longer needs anyone to fast-forward `lead/<job>`. Never move a branch that is checked out in a worktree with uncommitted changes, and never touch the shared checkout's working tree beyond what a clean fast-forward of the checked-out branch (`main` or `lead/<job>`) requires. Keep the Reviewer required; ensure the gate history records the host-run checks, review(s), and approval.
- [ ] **Step 4: acceptance (real-path).** A `local_only` project with no remote goes end-to-end from Worker results on `lead/<job>` to a local fast-forward merge into `main`, and the gate history shows the checks, the review, and the approval with zero pushes.
- [ ] **Step 5:** commit `feat(hub): support local_only gates without github`.

### Task B3: review-report follow-ups (deferred from `gate-review`, Run `r75e321ae`)

- [ ] **Step 1: failing tests.** Write failing tests for all four deferred review-report items:
  - **Item 11:** a test of the `"get_run"` Hub tool arm (`bins/polyclaved/src/hub_api/tools.rs`) that would fail if it ran synchronous SQLite reads on the async runtime (e.g. holding a runtime-blocking check, not a plain `yield_now` join);
  - **Item 6:** resending `submit_result` with a different report on an already-accepted `sha` receipt returns a `"different result"` refusal (or identical receipt only when unchanged) so a report is never silently dropped or replaced;
  - **Item 8:** the review-only verdict path and `classify_run` share one helper function with matching edge-case behaviour;
  - **Item 10:** `get_run` returns `null` (or explicit `"running"`) for `end_reason` on a still-running Attempt rather than a stale value.
- [ ] **Step 2: implement the four fixes.**
  - Wrap the `"get_run"` arm's ~10 synchronous SQLite reads in `blocking(..)` like its neighbouring Hub tools.
  - Enforce report comparison on `submit_result` receipt reuse so a differing report on an already-accepted `sha` is refused with `"different result"`.
  - Extract and call one shared `classify_run` helper from both the regular and review-only verdict paths.
  - Return `null` (or `"running"`) for `end_reason` in `get_run` while an Attempt is still running.
- [ ] **Step 3: acceptance.** All new unit tests pass, and the existing real-path `review_only_run_dispatches_submits_report_and_hub_reads_via_get_run` test still passes.
- [ ] **Step 4:** commit `fix(hub): review report follow-ups from gate-review`.

#### Not done / later job

- Per-Run `polyclave/<runId>` gates still push before review and keep today's `MergeMode` routing (guarded by `a_pause_between_approval_and_arming_never_reaches_github`, `unverified_revise_result_escalates_instead_of_reaching_review`, `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced`, `out_of_scope_revise_escalates_with_a_hub_notice_and_pushes_nothing`, and `repository_modes_route_reviewed_low_and_sensitive_paths`). Retire per-Run gates or move them to the job-branch order once job-branch gates are in use.
- GitHub push and PR opening for job-branch gates is a later job (B1 stops at `awaiting_human_approval` with no push or PR; B2 adds `local_only` local merge).
- `gate-sandbox` (Job B2, 3 Tasks): job-branch host checks run inside the `worker-sandbox` OS profile (network denied, `$HOME` and credential stores unreadable, only the disposable worktree and check cache writable), default-on where the cached `sandbox-exec` probe succeeds (off with `NO_SANDBOX_REASON` elsewhere), using per-project prerequisites (failing if a branch removes a prerequisite present at base) and the sandbox-compatible CI-aligned subset (leaving full `cargo test --locked --workspace` and `npm run test:browser` to the host gate and CI).

---

## Job B2: `gate-sandbox` (after Job B `gate-local` merges)

Decision (merge reviewer, 2026-12-07/08): closes gate-local review finding 2; job-branch host checks stay off until this lands.

Branch: `lead/gate-sandbox`

### Task S1: host checks run under the worker-sandbox profile

- [ ] **Step 1: failing tests.** Write failing tests for:
  - running host checks under the `worker-sandbox` OS profile (`MacosSeatbeltIsolation` in `crates/polyclave-adapters/src/claude.rs`, reused via its builder without weakening it for Worker Runs): network denied (no outbound or inbound sockets, loopback included unless a check provably needs it — say which), the real home directory, keychains and credential stores (e.g. `~/.ssh`, `~/.config/gh`, `~/.git-credentials`, `~/.netrc`, `~/Library/Keychains`) unreadable, writable only the disposable check worktree, the shared per-project check cache (`CARGO_TARGET_DIR` under the Polyclave cache) and a per-check temp dir, and `HOME` pointing at a scratch dir;
  - platforms where no sandbox is available (Windows, Linux without one): host checks do not run and the gate records `"host checks not run: no sandbox on this platform"`.
- [ ] **Step 2: reuse the `worker-sandbox` profile builder.** Find the `MacosSeatbeltIsolation` profile builder in `crates/polyclave-os` / `crates/polyclave-adapters` and reuse it for host checks — do not weaken it for Worker Runs. Enforce the host-check confinement (network denied, real home and credential stores unreadable, writable only the disposable check worktree, shared per-project `CARGO_TARGET_DIR` check cache and per-check temp dir, `HOME` at a scratch dir), and on platforms without a sandbox skip host checks with `"host checks not run: no sandbox on this platform"`.
- [ ] **Step 3: acceptance (real-path, run on the host).** Through `execute_admitted_pr_gate` on a scratch repo with host checks enabled: a check command that tries to open a TCP socket and a check that tries to read a planted fake credential file in the real-home position both fail with a recorded reason, and an ordinary cheap check passes and can write to the shared cache.
- [ ] **Step 4:** commit `feat(hub): run host checks in the worker sandbox`.

### Task S2: resume hardening

- [ ] **Step 1: failing tests.** Write failing tests for `start_pr_gate_locked` covering: wrong Ticket, wrong project (`repo_cwd`), unknown `resume_gate_id`, and a per-Run gate id → all refused with a clear message (never falling through to `admit_pr_gate`); matching id → resumes.
- [ ] **Step 2: harden resume matching.** Update `start_pr_gate_locked`'s resume path (which currently checks only id, kind, status and `head_sha`) so it also checks that the gate's Ticket and project (`repo_cwd`) match the request, and refuses a `resume_gate_id` that does not match with a clear message instead of falling through to `admit_pr_gate`.
- [ ] **Step 3: acceptance (real-path).** All resume tests (wrong Ticket, wrong project, unknown id, per-Run gate id refused; matching id resumes) pass through `start_pr_gate_locked`.
- [ ] **Step 4:** commit `fix(hub): a gate resume must match its ticket and project`.

### Task S3: the host-checks default

- [ ] **Step 1: failing tests.** Write failing tests through `execute_admitted_pr_gate` for the default host-checks setting on a sandbox-capable host and on the no-sandbox path.
- [ ] **Step 2: decide and apply the default.** Once S1's real-path test passes on the host, default the per-project setting ON where the sandbox is available (macOS), and keep it OFF with the recorded reason elsewhere; or, if a reason against turning it on remains, write it down here and keep it off. Keep the setting unavailable to Workers, Hub tools and lead tools.
- [ ] **Step 3: acceptance (real-path).** A test through `execute_admitted_pr_gate` for the default on a sandbox-capable host and for the no-sandbox path passes.
- [ ] **Step 4:** commit `feat(hub): host checks on by default where the sandbox is proven`.

- **Review:** one `review_only` Run (`claude` `claude-sonnet-5-5`, medium) on the whole job range before the ready line.

---

## Job C: `gate-cleanup` (after `gate-sandbox` merges)

Branch: `lead/gate-cleanup`

### Task C1 (was Task 1d, user decision 2026-12-07): branches are deleted once the merge is confirmed

- [x] **Step 1:** on every confirmed merge the host deletes `polyclave/<runId>` in the project and `agent/<runId>/a<n>` in the mirror.
- [x] **Step 2:** one-time cleanup of existing `polyclave/*` (about 140): delete when the Run is failed or interrupted, or when `git cherry main <branch>` prints only `-` lines; keep and report anything else; never delete a branch checked out in a worktree.
- [x] **Step 3: acceptance (real-path).** Test both through the real path on a scratch repository: a merged Run's branch and mirror ref disappear; an unmerged branch survives and is reported; a checked-out branch survives.
- [x] **Step 4:** commit `feat(hub): delete merged run branches and mirror refs`.

### Task C2: also prune the mirror's `refs/bases/<runId>` for deleted Runs

- [x] **Step 1:** apply the same confirmed-merge and one-time cleanup rules to the mirror's `refs/bases/<runId>` for deleted Runs (never prune a ref for an unmerged or checked-out Run).
- [x] **Step 2: acceptance (real-path).** Through the real path on a scratch repository, `refs/bases/<runId>` is pruned for deleted Runs while unmerged and checked-out Runs' refs survive.
- [x] **Step 3:** commit `feat(hub): prune mirror refs/bases for deleted runs`.

### Task C3: sweep stale `polyclave-check-*` scratch dirs at daemon start

- [x] **Step 1:** at daemon start, sweep stale `polyclave-check-*` scratch directories from the temp directory (they leak if the daemon is killed with `SIGKILL` while a sandboxed host check is running).

#### Deferred from `gate-sandbox` (small follow-ups)

- Move the sandbox probe (`host_check_sandbox_available`) from `polyclave-store` into `polyclave-os`: moving the probe to polyclave-os needs a store→os dependency and test moves; left for the audit.
- [x] Warm up the sandbox probe via `spawn_blocking` at daemon startup instead of probing on the first check/setting call.
- Redesign `detect_sandbox_denial` around structured sandbox signals rather than stderr substring matching (deferred to the audit).
- [x] List all removed prerequisites in one check output instead of stopping at the first missing prerequisite.
