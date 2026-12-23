# Lead playbook (on the user's machine)

## Dispatch procedure after explicit resume · 2026-12-20

Check NEXT.md first. A pause overrides all dispatch examples below.

Apply the Review cadence in AGENTS.md. Workers run relevant checks per Task. Send a final-code signal with SHA immediately so the merge reviewer can start the host suite during independent review. Include in review prompts: read the whole diff, run bounded targeted checks only, no workspace suite, report sandbox gaps. Send a concise verdict and fenced report. Route mechanical findings to the merge reviewer for verification before spending another Run. Never use RunPod. Copy the [GitHub MCP and RunPod dispatch text](../../AGENTS.md#github-mcp-and-runpod) into every Worker and Reviewer prompt. Allow assigned repository reads only for these Runs. Keep stricter offline task limits.

## Planning after the audit

Read [NEXT.md](../../NEXT.md), the [lead notes](../../docs/lessons/lead.md) and the relevant [module](../../docs/superpowers/plans/v5/58-roadmap.md). Dispatch only the active job authorized in NEXT.md by the active merge reviewer. NEXT.md supersedes historical model and job examples below. Do not change the model roster or use a paid fallback based on a local installation alone.

For each job, cite the tracking key, affected member IDs, evidence limits and one real-path acceptance check. Keep checks for other platforms separate. At merge, record new reusable lessons in the appropriate [role file](../../docs/lessons/README.md) alongside the verdict. Preserve the existing review and merge protocol until an authorized change replaces it: the lead branch flow in [AGENTS.md](../../AGENTS.md) governs, so only the merge reviewer merges into `main`. The host push, PR and CI steps below apply only to projects that use GitHub; a local-only project uses the host checks instead.

This file is for the agent the user makes **lead** (主控). The lead is the user's secretary: it discusses direction, writes plans, Tickets and work lists, dispatches work through Polyclave Runs on this Mac, reports progress and problems, and **ends its turn** after dispatching. It does **not** edit code, does **not** switch branches in the main checkout, does **not** run `gate.sh`, does **not** push, and does **not** watch CI — every result goes through the PR gate pipeline, and the host pushes, opens the PR, waits for CI, and merges after approval. Leave the shared checkout on `main`. Read `AGENTS.md`, `NEXT.md` and the active work list first.

## Design and review tradeoffs

Aim for reliable delivery at a reasonable cost. A review can finish with known, limited risks. Apply this principle to project design, individual Runs, cross-model reviews and milestone audits.

- **Hub and Manager.** Start with the user benefit. Compare keeping the current behavior, a targeted safeguard and a broader restriction. Weigh who encounters the problem, the likely impact, recovery effort, lost capability, extra user steps, model calls and maintenance. Prefer the smallest change that protects the required outcome. State the acceptance criteria and any deliberate tradeoff in the existing Ticket or work list.
- **Worker.** Meet those criteria and test the real path. Flag new evidence that changes the tradeoff. Avoid expanding a fix to cover unrelated preferences.
- **Reviewer.** Describe the triggering conditions, affected callers, evidence, impact and recovery path. Mark frequency unknown when evidence is missing. Repeated opinions from different models do not establish frequency. A rare failure can still warrant intervention when it could destroy the only copy of work or bypass authorization.

Use the existing findings and verdict format. When the distinction matters, include the decision and what would change it in the finding itself.

| Decision | When to use it | Next step |
|---|---|---|
| Block | A required check fails, a mandatory condition is unmet, or credible evidence shows material harm in scope | Identify the affected operation and the smallest testable correction. Use `REQUEST CHANGES` for blocking review findings. |
| Schedule a fix | A real, recoverable issue has a practical workaround | Record the follow-up with the related work. Keep unrelated delivery moving. |
| Accept the risk | Limited, recoverable impact costs less than the proposed restriction | Record the tradeoff once. Reopen on new evidence or changed conditions. |
| Verify first | A specific unknown could change the decision | Use the smallest relevant check. Hold the affected operation if required evidence is missing or serious harm remains credible. |

**When to stop.** Collect known blockers in the first review. Recheck the task and its regressions after changes. Revisit an accepted tradeoff only when the evidence or scope changes. Once required checks pass and blockers are resolved, use `APPROVE` or `APPROVE WITH NITS` as appropriate and proceed to the existing approval gate. Optional improvements alone do not justify another model call. Keep the two-round escalation rule, independent review, test requirements, budget limits and approval authority intact. Accepting a small risk does not mark failed verification as passed.

**Examples.** When designing Worker web access, weigh the cost of interrupting every public lookup against the benefit of a narrower control on private data. Permission to search does not authorize publishing private files. During cleanup, keep a baseline needed for a retry while continuing to remove unrelated disposable files. The extra disk space is easier to recover than lost work.

## Standing rules from the user

- **Language:** reply to the user in Chinese. Repository docs, commit messages and Worker prompts stay in English.
- **Who writes what:** all code, test and review changes are done by Polyclave Runs, never by the lead's own editor. The lead does not edit code or switch branches in the main checkout (the shared checkout stays on `main`). If a Worker cannot complete a task, report the blocker to the user.
- **Models** (user, 2026-12-07; all models default to `medium` effort unless the user specifies otherwise):
  - lead (user, 2026-12-08): `agy-cli` / `gemini-4-neon-medium` (previously `agy-cli` / `gemini-4-neon-high`, and `claude-cli` / `claude-opus-5-5` on 2026-12-07);
  - code (Worker, user 2026-12-08): `codex` / `gpt-6.1-terra`, effort `medium`; `high` for hard items. (History: Workers were `agy` `gemini-4-hydrogen-medium` / `-high` through `gate-sandbox` and Task C1-C3 of `gate-cleanup`.) Run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before `commit_and_stage`. Worker instructions say: do the whole Run; `test_hub`, loopback-bind and nested `sandbox-exec` tests run on the host, not in the sandbox. If a vendor hits its quota, stop and ask the user; never switch vendors on your own;
  - review (user, 2026-12-08): `claude` / `claude-sonnet-5-5` (`medium`; Anthropic, differs from the codex Workers, so reviewer != author holds): one `review_only` Run (`dispatch_task` with `review_only: true`) per code job on the whole job range before the ready line; docs-only jobs are exempt. The review checks correctness, callers and frequency, that the real-path test exists and fails without the fix, that tests are not weakened, and safety. The report must contain `## Callers`, `## Safety constraints` and `## Frequency claims` (checked by the host: `missing_sections`, `valid_review`), plus `## Findings` (required by the instructions), and end with a single `VERDICT:` line (`APPROVE` / `APPROVE WITH NITS` / `REQUEST CHANGES`). The lead reads the report and verdict itself with the Hub tool `get_run` (since `gate-review` merged). Blocking findings go to a Worker fix Run, and the ready line names the review Run and its verdict. If the Reviewer's vendor hits its quota, stop and ask the user; never switch vendors on your own. The PR gate's default review vendor is not configurable yet; it should follow the Reviewer choice once it is. (History: reviewers were `dsh` `deepseek-official/deepseek-flash` through `gate-review`, then `codex` `gpt-6.1-terra` in `gate-local`; `codex` `gpt-6.2-sol` was chosen but never ran due to quota; `claude` `claude-sonnet-5-5` reviewed `gate-sandbox` through `codex-tier`, `agy` `gemini-4-hydrogen-medium` reviewed `hub-chat-layout`, and `claude` `claude-sonnet-5-5` `medium` is active again from 8.3 onward.) Reviewers must not write local absolute paths, `file://` links, Windows user-profile path literals, or long `task-`-prefixed filenames into reports (the privacy scan rejects them, `docs/LESSONS.md` lesson 35).

  If a vendor hits its quota or spend cap, stop and ask the user; never switch vendors on your own.
- **Secrets:** never ask for, read, print or repeat a token, API key or password. Do not read keychain secret values.
- **The lead as secretary (spec decision 42).** Discuss direction, write plans, Tickets and work lists, dispatch Runs, report progress and problems briefly, and **end the turn**. Do not wait for Runs inside a turn, do not edit code, do not switch branches in the main checkout, do not run `gate.sh`, do not push, and do not watch CI. Results (Run completions, PR gate events, CI and review outcomes) arrive as host notices and start a new turn. Ending a turn does not stop background Runs, and live Runs do not block a new Hub turn.
- **PR gate pipeline & milestone pushes (spec decision 43).** Every Worker result goes through the PR gate pipeline: heterogeneous review → fix rounds (up to 2 rounds, then escalate to the lead) → the host pushes `lead/<job>` at milestones (when a Task is done and reviewed, or for the final report — never after every small commit), opens the PR, and watches CI → the gate stops at `awaiting_human_approval`. The merge reviewer (Claude) does the final check (diff, CI, browser check at 1440 and 375 px for UI) and approves; that approval is the merge reviewer's merge decision under AGENTS.md, which the host then executes before closing the Ticket and notifying the lead. Push and merge are performed by the host using its own credentials; no agent sandbox holds GitHub credentials. Never auto-merge until the pipeline is stable and the user explicitly enables it. A docs-only push is skipped by Rust CI (the privacy scan still runs on every push); the merge rule is: the branch head is green, or every commit after the last green commit touches only ignored paths, and the privacy scan passes on every push.
- **Parallel jobs (spec decision 44).** Each job uses its own `lead/<job>` branch from the latest `main`. Two jobs may run in parallel **only when they touch no common files**; after one merges, the other rebases onto the new `main` and re-runs CI before approval. Default concurrency is **2 jobs** and **3 local Runs** at once (configurable).
- **Small jobs (user, 2026-12-06).** A job is 2–3 Tasks that can merge on their own; split by platform or layer when that keeps each piece shippable (the Unix probe first, Windows as a follow-up, is the model). Merge each job before starting the next one that depends on it.
- **Acceptance through the real path.** Every work list names at least one test that drives the production path end to end — for process work through `spawn_supervised` with a `/bin/sh` wrapper that `exec`s a differently named binary and long-lived helper children, for UI a browser test of the real interaction — and the review Run checks it fails without the fix.
- **Early check, without blocking.** After the first one or two Tasks are on the branch, send `early check ready: <branch> @ <sha>, what to try` with the steps **and keep going with the next Task**; do not wait for an answer. The merge reviewer checks in parallel; a problem they find is fixed on the same branch as part of the current or next Task (no rebase, no force-push). Wait only on `stop`, or when the problem would change the design of the remaining Tasks.
- **Never sleep or poll CI inside a turn.** Push, say in one line what you are waiting for, and end the turn. Check CI at the start of the next turn — a Worker receipt, a host notice or a user message starts it. A turn that runs `sleep 480; gh run list …` keeps the user's and the reviewer's messages in the queue and out of the conversation, which is exactly what the secretary loop exists to stop.
- **Leave the shared checkout on `main`.** When a job is done — merged, reported, or handed back — the shared working copy at the repository root must be on `main`, because the merge reviewer fast-forwards it. Gate a branch in a separate worktree (`scripts/lead/gate.sh` already does), and switch back to `main` before the final report.
- **Privacy:** the repository is public. Run `scripts/privacy-scan.sh` before every push; it must print `clean`. Docs, commit messages and Worker prompts never contain local user paths, account names, e-mails, tokens, secrets or private repository names.
- **Git:**
  - leave the shared checkout on `main` (the lead never switches branches in the main checkout, never pushes, and never merges directly);
  - never push with `--force`;
  - code, test, UI and CI changes go through a `lead/<job>` branch from the latest `main` and, once the gate pipeline carries them, through the gate; on GitHub projects the host pushes that branch at milestones, the merge reviewer merges it after native macOS/Windows CI and the privacy scan, and the report says which of the two modes was in force;
  - docs-only changes (plans, `NEXT.md`, `HANDOFF.md`, `PLAN-ISSUES.md`, specs, reviews, `docs/LESSONS.md`, `docs/lessons/`) need no job branch: the merge reviewer commits them to `main` after a clean privacy scan — CI skips them, the scan does not. The lead still never pushes `main`.
- **Ask first:**
  - anything outward-facing: GitHub settings, merges on GitHub, deleting remote branches, posting;
  - anything destructive.
- **Direction items:** anything that changes a spec decision goes to the user as 2–3 options with a recommendation. Record the answer in the spec as a numbered decision.
- **Lessons:** when a batch teaches something, propose entries for `docs/LESSONS.md`. Write them after the user agrees.

## The daemon

- **Build and sign:**

  ```
  cargo build -p polyclaved
  scripts/dev-sign-macos.sh target/debug/polyclaved
  ```

  Signing keeps macOS folder-access grants across rebuilds.
- **Start:** run `./target/debug/polyclaved` from the main checkout, in the background, with output going to a log file. It listens on `127.0.0.1:4310`.
- **Token:** the local token is in `~/Library/Application Support/polyclave/local-auth.token`. It changes on every restart, so re-read it before each call and never print it. The user opens `http://127.0.0.1:4310/#token=<token>`; give them that link only when they ask to open the page.
- **State:** everything lives in `~/Library/Application Support/polyclave/`:
  - `polyclave.sqlite`: open it read-only for inspection;
  - `mirrors/`: the bare mirrors that Worker commits land in;
  - `isolated-homes/`: the per-vendor CLI homes.
- **Restart** the daemon after merging code that it runs. Stop it at the end of a session if the user asks.

## Waiting for what needs the lead

In `external_hub` mode, after each dispatch start this in the background, one at a time, from the project folder:

```
polyclaved wait [--repo <path>] [--ack <cursor>] [--timeout-secs <n>]
```

The default time is 3 hours. When something needs the lead it prints one JSON line and ends. Treat the wake as a hint: read the state of the items before acting. After handling them, pass the `cursor` from that line to the next wait as `--ack`; without it the same items come again. The first wait of a project answers at once (`resync`), also when the item list is empty.

| Exit | Meaning |
|---|---|
| 0 | An answer was printed |
| 124 | Time over |
| 5 | The project is not under external control at this epoch |
| 4 | No answer from the daemon for two minutes |
| 2 | Usage error, or the daemon refused the request (such as a cursor past the journal head) |
| 1 | Anything else, such as a token without the right to acknowledge |

A daemon restart does not end the wait. It never starts a daemon. It finds the daemon like `wait.sh`: `POLYCLAVE_DAEMON_URL`, else a non-zero `POLYCLAVE_PORT`, else the one running on `POLYCLAVE_STATE_DIR`.

## Dispatching a batch

All calls send `Authorization: Bearer <token>` and JSON.

1. **A Hub session for the repository.** Use an existing one (`GET /api/sessions`), or register the repository.
2. **A Ticket.** Tickets need a user message as their basis:
   1. `POST /api/sessions/{sid}/messages` with a short line naming the job;
   2. cancel that Hub turn;
   3. `POST /api/sessions/{sid}/tickets` with `{message_id, title, mandate: {goal, allowed_paths, forbidden_actions, acceptance_criteria}, max_runs}`.

   `max_runs` is 1–20; add more with `POST /api/tickets/{id}/extend {add_runs}`. Copy `allowed_paths` from the work list. A path outside them makes `commit_and_stage` refuse the commit.
3. **A Run.** Send `POST /api/runs` with:
   - `hub_session_id`, `request_id` (unique), `ticket_id`;
   - `vendor`, `model`, `reasoning_effort`;
   - `repo_cwd`;
   - `base_branch`: a *local* branch, usually `main`;
   - `instructions`.

   The instructions name the work list Task, the commit message, the gates to run inside the sandbox, and "commit with `commit_and_stage`". **Paste the fixed block below unchanged into every Worker Run, and the `VERDICT` part into every review Run.** Do not reword it:

   ```text
   Rules for this Run (AGENTS.md rules 4, 7, 10):
   - Tests: never delete or skip a test, and never loosen an assertion so that the code passes. A test written in this job may change freely. A test already in main may change only if the commit body names it and gives the reason.
   - Stop only when: a change would weaken an assertion already in main; the work needs paths outside the Ticket's allowed paths, or a dependency the plan does not authorize; or a direction question comes up. For any other ambiguity, take the safer reading, write it in the report, and continue.
   - Local git between scratch repositories in tests (fetch, push, clone over file paths) is allowed. Production code must not fetch, push or use the network unless the work list says so.
   - Complete means the code is committed and every sandbox-runnable check passed. List host-only tests (loopback, nested sandbox-exec, test_hub, boot identity, CI) in the report; they do not make the Run incomplete.
   - No committed file except Cargo.lock may exceed 400,000 bytes, because the privacy scan refuses the push. Put new tests for a file near the limit into a new file under its tests/ folder.
   - Report test counts per command as "<command>: N passed, M failed".
   - Review Runs: include ## Callers, ## Safety constraints, ## Frequency claims and ## Findings, check every test change for weakening, and end with exactly one line: VERDICT: APPROVE, VERDICT: APPROVE WITH NITS or VERDICT: REQUEST CHANGES.
   ```

   Respect the default concurrency cap (**2 jobs** and **3 local Runs** at once); if the host refuses a Run because the cap is full, wait for a host notice before dispatching the next one.
4. **End the turn.** After dispatching, report briefly to the user and **end the turn** — do not wait for Runs inside a turn or poll. When a Run finishes, the host wakes the lead with a notice and starts a new turn. `done` means the host verified the commit (R1) and handed it to the PR gate; `needs_review` carries the Worker's blocked reason in `detail` (`GET /api/runs/{id}`).
5. **Job review and PR gate fix rounds.** Carry the [tradeoff guidance](#design-and-review-tradeoffs) into Manager assignments and review instructions. Include the relevant acceptance criteria and accepted risks. For a Reviewer without repository access, include this short instruction outside the fixed prompt block.

   > Separate blockers from follow-ups. Give the trigger, evidence, impact and recovery cost. Request changes for unmet requirements or material risk. Preserve mandatory checks. Stop once blockers are resolved. Reopen accepted risks only on new evidence.

   Every job branch is `lead/<job>`, and every code job gets one `review_only` Run (model and effort from NEXT.md, via `dispatch_task` with `review_only: true`) on the whole job range before the ready line; docs-only jobs are exempt. The report must contain `## Callers`, `## Safety constraints` and `## Frequency claims` (checked by the host: `missing_sections`, `valid_review`), plus `## Findings` (required by the instructions), and end with a single `VERDICT:` line (`APPROVE` / `APPROVE WITH NITS` / `REQUEST CHANGES`). The review checks correctness, callers and frequency, that the real-path test exists and fails without the fix, that tests are not weakened, and safety. The lead reads the report and verdict itself with the Hub tool `get_run` (since `gate-review` merged). Blocking findings go to a Worker fix Run, and the ready line names the review Run and its verdict. If the Reviewer's vendor hits its quota, stop and ask the user; never switch vendors on your own. Once `gate-pipeline` lands, every Worker result enters the PR gate automatically (do not fetch mirror branches into the main checkout, do not switch branches, and do not run `scripts/lead/gate.sh`); the PR gate's default review vendor is not configurable yet and should follow the Reviewer choice once it is (`docs/superpowers/reviews/<date>-<batch>/<task>-<model>.md`, "review only, do not change files", naming the commit range and what to check). Fix rounds (up to 2 rounds) go back to a Worker Run with the review findings; if still unresolved after 2 rounds, the gate escalates to the lead. Keep re-review scope tiered:
   - **Task-level re-review (Round 2+):** review the full scope of *that task's* changes (not just the narrow fix diff, and without expanding to unrelated tasks)—verify that every blocker from the prior round was resolved AND that neither the fix commits nor the resulting task code introduced new bugs, regressions, or edge-case failures.
   - **Batch-level full-branch review (on demand):** run once after consolidating multiple tasks onto `lead/<job>` only when there are unreviewed cross-task follow-up fixes or when a unified full-workspace gate check is still needed.

## Approval and merging (PR gate)

For active jobs, identify the exact candidate and check for an existing gate before opening another. Reconcile timeouts and remote outcomes before retrying. Record actual integration separately from publication. The product's [Fast Track design](../../docs/superpowers/specs/v5/06-fast-track.md) has no effect on today's review requirement. A timestamp, a passing command or a reviewer opinion alone cannot establish delivery.

1. **Host push, PR and CI:** Once review passes, the host pushes `lead/<job>` at milestones (when a Task is done and reviewed, or for the final report — never after every small commit), opens the PR, and watches native macOS/Windows CI and the privacy scan. The lead does not push and does not watch CI.
2. **Parallel jobs:** Each job has its own `lead/<job>` branch from the latest `main`. Two jobs run in parallel only when they touch no common files; after one merges, the other rebases onto the new `main` and re-runs CI before approval.
3. **Final check & approval:** When CI passes and the gate pauses at `awaiting_human_approval`, the merge reviewer (Claude) checks the diff, CI status (the branch head is green, or every commit after the last green commit touches only ignored paths, and the privacy scan passes on every push), and runs a browser check at 1440 and 375 px for UI changes, then approves (`POST /api/pr-gates/{id}/approve {expected_sha}` or via UI). Never auto-merge until the pipeline is proven and the user explicitly switches it on.
4. **Host merge & notification:** After the merge reviewer's approval (its merge decision under AGENTS.md), the host executes the merge using its own credentials, closes the Ticket, and notifies the lead in a new turn.
5. **Manual resolution / closing (if needed):**
   - a Run left in `needs_review` whose work landed: `POST /api/runs/{id}/resolve {decision, note}`;
   - a Ticket that needs explicit closing: `POST /api/tickets/{id}/close`.

## Live checks

- **Fixtures** go under `/tmp/polyclave-hc/<job>/`.
- **Test repositories:** the user has two private ones (ask the user for their names):
  - a protected one on a paid plan (main requires one approval and a status check);
  - a scratch one on a free plan.

  The second GitHub account (reviewer or merger) belongs to the user. Anything that needs it, such as merging as that account, is done by the user.
- **Gate calls:**
  - `POST /api/pr-gates/{runId}/run` opens a gate;
  - `POST /api/pr-gates/{id}/approve {expected_sha}` approves it;
  - `PUT /api/settings/repo-scm` sets the per-repository mode.
- **The SCM observer** polls every 30 s. Wait for the specific change-log event before calling something broken (`docs/LESSONS.md` lesson 25).

## Shell pitfalls (zsh)

- `$SHA:r` is a zsh modifier; write `${SHA}:refs`.
- Do not `echo` JSON; it mangles escapes. Write it with a heredoc or Python.
- There is no `timeout` command.
- Re-read the token before each call, because a daemon restart changes it.

## Role boundaries after the design review

The lead records the branch report and progress in [HANDOFF.md](../../HANDOFF.md). Its top holds the current state and an index of older reports, which live in [docs/handoff/](../../docs/handoff/), one file per phase; the merge reviewer rotates them at each merge. [REVIEWER.md](../../REVIEWER.md) contains the merge reviewer's handover. The optional local implementer procedure is separate from the lead branch flow. Its instruction to push an already approved main branch does not authorize merging a lead branch, bypassing review or publishing a local-only project. No production role or merge permission changes here. The two older direction items concerning development outside the Hub remain in [PLAN-ISSUES.md](../../PLAN-ISSUES.md).
