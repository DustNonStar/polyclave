# Lead playbook (on the user's machine)

This file is for the agent the user makes **lead** (主控). The lead plans each batch, dispatches the work through Polyclave Runs on this Mac, runs the host gates, reviews, merges into `main`, and runs the live checks. It is the "merge reviewer" of `AGENTS.md`, plus planning and dispatch. Read `AGENTS.md`, `NEXT.md` and the active work list first.

## Standing rules from the user

- **Language:** reply to the user in Chinese. Repository docs, commit messages and Worker prompts stay in English.
- **Who writes what:** work is done by Polyclave Runs, not by the lead's own editor. The lead writes code itself only when a Worker cannot, for example when an adapter is broken. When it does, it says so in `HANDOFF.md`.
- **Models** (user, 2026-12-05; all models default to `medium` effort unless the user specifies otherwise):
  - lead (Hub): `dsh` profile `dsh-cli`, model `default`, which is `deepseek-official/deepseek-flash` in the dsh headless profile;
  - code (Worker): `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id; leave `reasoning_effort` empty). Run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before `commit_and_stage`;
  - review: `dsh` / `deepseek-official/deepseek-flash` / effort `medium`. Every review Run, including PR Gate reviewers. Reviewers must not write local absolute paths, `file://` links, Windows user-profile path literals, or long `task-`-prefixed filenames into reports (the privacy scan rejects them, `docs/LESSONS.md` lesson 35).

  If a vendor hits its spend cap beyond the configured fallback, stop and ask the user before switching vendors.
- **Secrets:** never ask for, read, print or repeat a token, API key or password. Do not read keychain secret values.
- **The lead as secretary (spec decision 42, becomes complete with `hub-secretary-loop`).** From the next turn: dispatch, report briefly and **end the turn** — do not wait for Runs inside a turn; the worker receipt wakes the lead. Until the secretary loop's item 1 merges, a new turn still needs the session's Runs to be quiet, so this helps between Runs. Once that job and `gate-pipeline` land, the lead stops running `gate.sh`, pushing and watching CI altogether: every result goes through the gate, and the host pushes, opens the PR and waits.
- **Push at milestones (spec decision 43).** Run the gates locally first, then push a branch when a Task is done and reviewed, and for the final report — not after every small commit. A docs-only push is skipped by Rust CI (the privacy scan still runs on every push); the merge rule is: the branch head is green, or every commit after the last green commit touches only ignored paths, and the privacy scan passes on every push.
- **Small jobs (user, 2026-12-06).** A job is 2–3 Tasks that can merge on their own; split by platform or layer when that keeps each piece shippable (the Unix probe first, Windows as a follow-up, is the model). Merge each job before starting the next one that depends on it.
- **Acceptance through the real path.** Every work list names at least one test that drives the production path end to end — for process work through `spawn_supervised` with a `/bin/sh` wrapper that `exec`s a differently named binary and long-lived helper children, for UI a browser test of the real interaction — and the review Run checks it fails without the fix.
- **Early check, without blocking.** After the first one or two Tasks are on the branch, send `early check ready: <branch> @ <sha>, what to try` with the steps **and keep going with the next Task**; do not wait for an answer. The merge reviewer checks in parallel; a problem they find is fixed on the same branch as part of the current or next Task (no rebase, no force-push). Wait only on `stop`, or when the problem would change the design of the remaining Tasks.
- **Never sleep or poll CI inside a turn.** Push, say in one line what you are waiting for, and end the turn. Check CI at the start of the next turn — a Worker receipt, a host notice or a user message starts it. A turn that runs `sleep 480; gh run list …` keeps the user's and the reviewer's messages in the queue and out of the conversation, which is exactly what the secretary loop exists to stop.
- **Leave the shared checkout on `main`.** When a job is done — merged, reported, or handed back — the shared working copy at the repository root must be on `main`, because the merge reviewer fast-forwards it. Gate a branch in a separate worktree (`scripts/lead/gate.sh` already does), and switch back to `main` before the final report.
- **Privacy:** the repository is public. Run `scripts/privacy-scan.sh` before every push; it must print `clean`. Docs never contain local user paths, account names, e-mails or private repository names.
- **Git:**
  - never push with `--force`;
  - only the lead merges into `main`;
  - code, test, UI or CI changes go through a `dot/<job>` branch and native macOS and Windows CI before a fast-forward merge;
  - docs-only changes (plans, `NEXT.md`, `HANDOFF.md`, `PLAN-ISSUES.md`, specs, reviews, `docs/LESSONS.md`) go straight to `main` after a clean privacy scan.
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

   The instructions name the work list Task, the commit message, the gates to run inside the sandbox, and "commit with `commit_and_stage`".
4. **Wait** with `scripts/lead/wait.sh <run>...`. `done` means the host verified the commit (R1). `needs_review` carries the Worker's blocked reason in `detail` (`GET /api/runs/{id}`).
5. **Fetch the result.** Worker commits are on `polyclave/<runId>` in the repository's mirror under `mirrors/`. Run `git fetch <mirror> polyclave/<runId>`, then branch from `FETCH_HEAD`.
6. **Review.** Dispatch one review Run with the reviewer model. Its instructions:
   - give the commit range;
   - say "review only, do not change files";
   - name what to check;
   - ask it to write the review to `docs/superpowers/reviews/<date>-<batch>/<task>-<model>.md` and commit it.

   Fix rounds go back to a Codex Run with the review findings. Keep re-review scope tiered:
   - **Task-level re-review (Round 2+):** review the full scope of *that task's* changes (not just the narrow fix diff, and without expanding to unrelated tasks)—verify that every finding from the prior round was properly fixed AND that neither the fix commits nor the resulting task code introduced new bugs, regressions, or edge-case failures.
   - **Batch-level full-branch review (on demand):** run once after consolidating multiple tasks onto `dot/<job>` only when there are unreviewed cross-task follow-up fixes or when a unified full-workspace gate check is still needed.
7. **Gates.** Run `scripts/lead/gate.sh <branch> <name>`. Every line must be OK, and the failed count must be 0. Then do the hand check from `AGENTS.md` for UI work, at 1440 and 375 in the browser.

## Merging

1. Create `dot/<job>` from the latest `main` with the Worker and review commits.
2. Append the `HANDOFF.md` report in the `AGENTS.md` format, committed as `chore: <job>`.
3. Reset the commit author to the project account: `git rebase -q --exec 'git commit -q --amend --no-edit --reset-author' main`. The Worker placeholder e-mail fails the privacy scan.
4. Run `scripts/privacy-scan.sh`, then **push at a milestone** — when a Task is done and reviewed, or for the final report — never after every small commit. Docs-only pushes start only the privacy scan, which must pass every time; they start no matrix run.
5. Watch native CI: `gh run list -b <branch>`, then `gh run watch <id> --exit-status`.
6. When the merge rule holds (the branch head is green, or every commit after the last green commit touches only ignored paths, and the privacy scan passes on every push):
   1. run `git merge --ff-only` on `main`;
   2. push `main`;
   3. delete the branch locally and on origin;
   4. remove its gate worktree and target dir.
7. Close what is finished:
   - a Run left in `needs_review` whose work landed: `POST /api/runs/{id}/resolve {decision, note}`;
   - Tickets: from batch 6, `POST /api/tickets/{id}/close`.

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
