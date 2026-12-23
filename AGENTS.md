# How agents work on Polyclave

**Current handoff, 2026-12-23.** Read [NEXT.md](NEXT.md) for the active authorization and the [lead handover](docs/handoff/lead-handover-2026-12-23.md) for the lead. The [v5 design](docs/superpowers/specs/v5/README.md) defines the product target. Runtime roles and future Fast Track permissions do not change the branch, review or merge rules for this repository. The [role notes](docs/lessons/README.md) summarize the checks relevant to your role. Use the [tradeoff guide](docs/superpowers/specs/v5/23-review-tradeoffs.md) to distinguish required fixes, optional improvements and evidence gaps.

Several agents build this project. The user relays messages between them by hand. These rules keep each message short and make the work safe to hand from one agent to another.

## Roles

- **User:** decides direction, relays messages between agents, and approves anything destructive.
- **Lead (the Polyclave Hub session of this project):** plans the work, decides detail-level questions, writes the work lists, and gets the code written by dispatching Worker Runs on a job branch (see "The lead's branch flow" below). It works on this machine, in the project's local git; GitHub is optional (user, 2026-12-07: a project may never be pushed to GitHub). Its model is the user's choice. Its branch reports and progress go in `HANDOFF.md`; `REVIEWER.md` holds the merge reviewer's handover. The name "Dot" and the `dot/` branch prefix are retired (user, 2026-12-07).
- **Merge reviewer (one user-designated session on the local machine, see `REVIEWER.md`):** reviews a lead branch when the lead posts `ready for merge review: lead/<job> @ <sha>` (automatic since 2026-12-07; no separate request from the user needed): code, CI or host checks, and a browser check of the page at 1440 and 375 px for UI items. Merges it into `main` if it passes and deletes the merged branches. Only the merge reviewer merges into `main`.
- **Change of 2026-12-23 (user).** No model holds the merge reviewer role any more. The independent Reviewer Run judges the code. The designated external lead does the delivery steps of the merge reviewer below, only with the merge checklist of the [lead handover](docs/handoff/lead-handover-2026-12-23.md), until the host can merge by itself. All gates stay: review, host gate, exact-head CI, privacy scan. Workers, Reviewers and Managers never push or merge.
- **Local implementer (DeepSeek, Gemini or any other agent, optional):** works in the local checkout when the user gives it a job. It saves the reviewer's messages into the repository, writes the code and tests, runs the hand checks, and pushes `main`. Implementers take turns: only one works in the checkout at a time.

## GitHub MCP and RunPod

This repository policy replaces the blanket GitHub MCP ban in past work lists. **Never use RunPod** through MCP, API, CLI, browser or delegation, including read-only checks, tests and probes.

GitHub MCP reads are allowed for the assigned work in `DustNonStar/polyclave`, including files, commits, diffs, CI results, issues and PRs. Confirm the repository and requested operation before each call. No account-wide searches or unrelated repositories.

| Role | Read scope | Write scope |
|---|---|---|
| Worker and independent Reviewer Run | Current project | Read-only by default. No push or merge. |
| Manager | Assigned project only | Only actions explicitly delegated for that project. No merge. |
| Hub / lead | Current project | Only authorized job operations under the lead branch flow. No main writes or merges. |
| User-designated merge reviewer | Current project | Only authorized delivery operations under the existing gates. Only this role may merge to main. Held by the designated external lead since 2026-12-23. |

Comments, approvals, CI reruns, ref changes and merges are writes. Tests and probes must use fixtures for writes. Keep the existing push channel, privacy scan, CI, pause and approval rules. A connector does not grant a role or authorize an action. Keep Run isolation intact. If the scoped tool is unavailable or the target cannot be verified, report the gap. Never import a personal MCP profile to enable access.

Include this text in every lead and downstream dispatch, narrowing it further for the job as needed.

> Never use RunPod by any means. Use GitHub MCP only for assigned work in DustNonStar/polyclave. Read only unless the role and job both authorize the specific write under AGENTS.md. No live writes in tests or probes.

## Files

| File | Written by | What it holds |
|---|---|---|
| `AGENTS.md` | reviewer (saved by the implementer) | these standing rules |
| `REVIEWER.md` | reviewer | the reviewer's handover notes |
| `NEXT.md` | reviewer (saved by the implementer) | the one job to do now |
| `docs/superpowers/plans/*.md` | reviewer (saved by the implementer) | work lists: items, commit messages, tests |
| `docs/superpowers/specs/*.md` | reviewer, from user decisions | the design. Direction changes need the user. |
| `HANDOFF.md` | implementer, append only; the merge reviewer rotates it | an archive index, the current state, and the current and last merged jobs in full: progress lines, implementer reports and the reviewer's verdicts (newest at the end) |
| `docs/handoff/<phase>-<dates>.md` | merge reviewer | older HANDOFF sections, moved verbatim, one file per phase (user, 2026-12-16) |
| `PLAN-ISSUES.md` | implementer; resolved by the reviewer or the user | conflicts and questions |
| `DESIGN.md` | implementer, in the same commit as the UI change | the page's design system |
| `handcheck/<job>/` | implementer | hand-check screenshots and measurements, committed with the report |
| `scripts/privacy-scan.sh` | — | must pass before every push |
| `scripts/lead/` | lead | the lead playbook (`README.md`) and the host gate and wait scripts |

## The lead's branch flow (the default since 2026-11-26; renamed 2026-12-07)

1. The lead writes the job (work list and `NEXT.md` if useful) and has it done on a new branch `lead/<job>` from the latest `main`, one commit per item, with the commit messages from the work list. The lead never pushes to `main`, never force-pushes, and never edits another agent's branch. To rebuild a branch on a newer `main`, port the diff (cherry-pick); never copy whole files.
2. For v5, native macOS and Windows Rust CI checks format, Clippy with warnings denied, workspace tests, and generated protocol check; a separate Ubuntu workflow runs the privacy scan on every push. The merge rule is: the branch head is green, or every commit after the last green commit touches only ignored paths, and the privacy scan passes on every push. For a project without GitHub, the host-run checks take the place of CI. Fix red checks on the same branch before reporting success.
3. The lead appends its report to `HANDOFF.md` on the branch (the report format below; "Hand check" says what the merge reviewer must look at in the browser, item by item), switches the shared checkout back to `main`, and posts the ready line.
4. The merge reviewer reads the diff, checks CI, runs the page in a browser at 1440 and 375 px for every UI item, and either merges into `main` (fast-forward or rebase, keeping the lead's commits) and appends a short verdict to `HANDOFF.md`, or reports what must change, which the lead fixes on the same branch. On each merge the merge reviewer also rotates `HANDOFF.md`: job sections older than the last merged job move verbatim into `docs/handoff/<phase>-<dates>.md` (one file per phase, named by phase, then dates), and the archive index and current-state block at the top of `HANDOFF.md` are updated. Nothing else in a moved section changes.
5. **Branches are deleted once the merge is confirmed** (user, 2026-12-07): the job branch on the remote and locally, superseded branches of the same job, and the Run result branches (`polyclave/<runId>`) whose work is in `main`.
6. The rules below for tests, dependencies, privacy and conflicts apply to the lead exactly as to any implementer. The lead never claims a visual result it has not seen.

## The loop with a local implementer

1. The reviewer writes a message to the implementer with up to three parts:
   - **Verdict:** the review of the last job.
   - **Files:** new or replaced files given as full text, each under its path (usually `NEXT.md`, sometimes a work list or a fix to a doc).
   - **Do:** usually "Do NEXT.md".

   The user pastes this message to the implementer, together with: "Read AGENTS.md, then follow the reviewer's message below."
2. **The implementer saves the message first:**
   - Append the Verdict to `HANDOFF.md`, verbatim, under its own heading.
   - Write each file in Files exactly as given.
   - Commit only those paths as `docs: reviewer message <date>`.
   - Then do the job in `NEXT.md`.
3. At the end, the implementer:
   - commits the report and the screenshots;
   - runs `scripts/privacy-scan.sh`;
   - pushes `main`;
   - stops.
4. The user tells the reviewer the job is done. The reviewer reads the branch on GitHub (the commits, the CI run, `HANDOFF.md`, `handcheck/<job>/`) and writes the next message.
5. Questions in `PLAN-ISSUES.md` marked `detail` are answered by the reviewer. Questions marked `direction` go to the user.

## Delivery rules (user, 2026-12-06; applies to every job from `ci-noise` on)

0. **Never sleep or poll CI inside a turn.** Push, say what you are waiting for, and end the turn; check CI when the next turn starts. A `sleep` before `gh run list` holds everyone else's messages in the queue.

1. **Small jobs.** A job is 2–3 Tasks that can merge on their own, split by platform or layer when that keeps each piece shippable (the Unix probe first, Windows as a follow-up job, is the model). Merge each job before starting the next one that depends on it.
2. **Acceptance through the real path.** Every work list names at least one test that exercises the production path end to end, not only the inner function. For process work that means through `spawn_supervised`, with a CLI launched the way real vendors launch: a `/bin/sh` wrapper that `exec`s a differently named binary, with long-lived helper children. For UI it means a browser test of the real interaction. The review Run must check that this test exists and would fail without the fix.
3. **Early check, without blocking.** When the first working slice is on the branch — usually after the first one or two Tasks — send `early check ready: <branch> @ <sha>, what to try` with the steps that exercise it, **and keep going with the next Task in the same plan**; do not wait for an answer. The merge reviewer checks in parallel. If they find a problem, fix it on the same branch as part of the current or next Task (no rebase, no force-push). Stop and wait only when the reply says `stop`, or when the problem changes the design of the Tasks still to come.

## Review cadence · 2026-12-19

This replaces earlier per-Task full workspace instructions for this repository. It changes no product permissions, budget defaults or protected gates.

- **Worker per Task.** Run formatting, relevant locked package checks and targeted regressions including the real entry path. Record red/green evidence, exact commands, passed and blocked tests, and scan the cumulative range from the job base before handoff. A filtered run matching zero tests proves nothing. Flag oversize files early. Never weaken existing tests.
- **Lead at final code SHA.** Send the base, candidate SHA and Run IDs immediately. Dispatch one independent review of the full job diff, including callers and test changes. The Reviewer runs only relevant bounded checks. Use a 120 s limit per optional probe where supported. If reliable cancellation is unavailable, leave hang-prone checks to the host. Report the gap and continue static review. Never repeat the full workspace suite inside a review sandbox.
- **Merge reviewer in parallel.** Start one isolated host gate on that candidate while review runs. Record SHA, log, exit and totals. Run `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings` and `cargo test --locked --workspace --no-fail-fast`. Reuse a passing result only for the same code with verified report-only differences. Retest changed code or tests. Keep required UI, generated protocol, privacy and exact-head native CI gates. Do not merge while required evidence is missing.
- **Rework.** The merge reviewer may verify a purely mechanical correction after independent review without a second model when the sole finding concerns packaging, documentation, formatting or verbatim test relocation. Compare before/after, platform guards, discovery, assertions and production diff. Record proof and original verdict. Never convert REQUEST CHANGES to a model approval. If behavior, test meaning, permissions, coverage or a mandatory gate is affected or uncertain, obtain independent re-review of the affected task and interactions. Broaden for cross-task changes.

## Standing rules for implementers

1. **Before you start, read:**
   - `NEXT.md` and the work list it names;
   - the top of `HANDOFF.md` (current state and archive index) and its end, which holds the latest verdict; older reports are in `docs/handoff/`;
   - any open item in `PLAN-ISSUES.md`.

   For v5, apply the Rust spec, current work list and recorded owner decisions. Preserve R1 and R3 through the authoritative mirror. v5 replaces whole-session freeze with Attempt isolation. The legacy Node archive was removed in `01c8645` (recoverable from `01c8645^`); all active runtime and test gates are Rust + Tauri v2.
2. **Branch and commits.**
   - Work on the branch `NEXT.md` names.
   - Make one commit per item, with the message the work list gives.
   - Stage explicit paths with `git add <paths>`. Never use `git commit -a` or `git add -A`.
3. **For v5, follow the Review cadence above.** When protocol types or UI files change, also check `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` and run `tsc --noEmit`, `npm run build`, and `npm run test:browser` under `apps/polyclave-app/ui`.
4. **Tests are the contract** (loosened by the user, 2026-12-08).
   - Never delete or skip a test, and never loosen an assertion so that the code passes.
   - A test written in the same job (not yet in `main`) may change freely.
   - A test already in `main` may change only when the commit body names the test and gives the reason. The job's review Run checks every such change for weakening.
   - Timing in tests comes from barriers or process exit events, never from fixed sleeps.
5. **Limits.**
   - Add dependencies only when the active plan authorizes them; keep Rust dependencies in `Cargo.toml` and `Cargo.lock`.
   - The page makes no external requests.
   - Do not change `docs/`, `AGENTS.md`, `REVIEWER.md` or `NEXT.md`. The one exception is saving a reviewer message verbatim, as step 2 of the loop says.
6. **Pushing.**
   - **AI attribution.** AI attribution (`Co-authored-by:` / "Generated with …") from any AI agent is allowed; private paths, secrets, and personal email addresses remain prohibited by `scripts/privacy-scan.sh`.
   - **Every AI credits itself (spec decision 38).** Each AI agent that writes or co-writes a commit (Claude, Gemini, ChatGPT/Codex, DeepSeek or any other) adds its own `Co-authored-by: <name> <address>` trailer, using its vendor's official identity. Never invent an address; if you do not know your vendor's official one, use the name only in the commit body and say so in the report. Known identities (user, 2026-12-15): Claude and Codex use the noreply address their own tools put in the trailer (Anthropic's and OpenAI's); Gemini, through any Google entry point (Antigravity, Gemini CLI), `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`, Google's official GitHub app account; DeepSeek has none, so name only.
   - Push only the branch `main` (plain `git push origin main`; never `--force`).
   - Push only at the end of a job, or when you stop for a `PLAN-ISSUES.md` item.
   - Before pushing, run `scripts/privacy-scan.sh`. It must print `clean`. If it finds something, fix it with a new commit, never by rewriting history, and run it again.
   - Never push with `--force`. Never push other branches or tags. Never open or merge pull requests.
   - Never run the real `codex` CLI unless the work list says so.
7. **When to stop** (user, 2026-12-08). Stop only when:
   - a change would weaken an assertion already in `main`;
   - the work needs paths outside the Ticket's allowed paths, or a dependency the plan does not authorize;
   - a `direction` question comes up.

   For any other ambiguity, take the safer reading, write it in the report, and continue. When you do stop:
   - Write it in `PLAN-ISSUES.md` using the four-part structure:
     1) what happened and exact evidence (`command`, `output`, `file:line`);
     2) why it happened and whether it exposes an overlooked design assumption;
     3) for `direction` items, 2–3 concrete options explaining what each means, its pros, cons, and trade-offs;
     4) the recommended option aligned with the project's current goal and why.
   - Mark it `detail` or `direction`.
   - Commit it, push (or leave on branch per `NEXT.md`), and stop. Do not work around it.
8. **Unfinished work.** Finished work that you cannot commit to `main` yet goes on a local branch `wip/<item>`. Commit it there and never push it. Say in `PLAN-ISSUES.md` that it exists.
9. **Progress lines.** After each commit, append one progress line to `HANDOFF.md` under the job's heading: `- <sha> <message> — targeted tests: N passed, blocked checks listed separately`. If you run out of quota, the next agent continues from that line.
10. **"Complete" means** (user, 2026-12-08) the code is committed and every check that can run in the sandbox has passed. List the tests that only the host can run (loopback, nested `sandbox-exec`, `test_hub`, boot identity, CI). They do not make a Run incomplete.
11. **Self-review & honest verification.** Run a self-review pass on your diff before handing back, and explicitly separate in `HANDOFF.md` what was verified only with offline fakes/mocks from what remains unverified in real environments.
12. **Cleanup.** Stop every host, fake codex and browser you start, and say so in the report.

## Network actions in the Gemini App (one push approval per job)

In the Gemini App, two kinds of call stop the work for the user's approval:

- a shell command run with `RequiresNetworkAccess=true` (the network card);
- an MCP call marked destructive. The built-in git MCP marks `git_push` as destructive, so each `git_push` asks once.

The shell sandbox cannot read `~/.ssh` and must not be given it: the user's private keys stay out of every folder Gemini is connected to. The git MCP runs outside the sandbox and uses the system's own SSH, so pushes go through it.

So, when you run in the Gemini App:

1. **Local work: shell with `RequiresNetworkAccess=false`.** Edit files, run `scripts/privacy-scan.sh`, and run `git status`, `git diff`, `git log`, `git add` and `git commit` as shell commands with network access off. These need no approval. Do not use the git MCP for them.
2. **Push: one `git_push` call at the end of the job.** After the privacy scan prints `clean`, push `main` with the git MCP's `git_push`, called once, with `destructiveHint` true. The user confirms it once. Do not push through the shell, and never ask the user to connect `~/.ssh` or any other key folder.
3. **Push rejected?** If `git_push` fails because the remote moved ahead, stop and tell the user. Do not pull, merge or rebase on your own.
4. **No other network work in the shell.** Never set `RequiresNetworkAccess=true` for `git fetch`, `git pull`, `git clone`, `gh`, `curl`, `wget`, `npx`, `npm install`, `pip install` or `brew`. If a job truly needs one of them, say which command and why, and ask the user once before you run it.
5. **GitHub and Polyclave: use their MCP servers.** Use the `github` MCP within the [role limits](#github-mcp-and-runpod), including CI reads. Push via the built-in git MCP under step 2. Use the `polyclave` MCP for tickets, runs, sessions and the PR gate.
6. **Keep Rust and npm offline.** Run `cargo` with `--offline` added to the commands in the standing rules, for example `cargo test --locked --offline --workspace`. Do not run `npm install`; use the `node_modules` already in the checkout. If a crate or package is missing, stop and ask the user to fetch it.
7. **A tool is blocked?** Tell the user exactly which step is left (the file and the text to add, or the command), and continue after the user says it is done. Do not try variants of the same command one after another.

## Hand checks

- **Where to run them.** Run every hand-check fixture (scratch repos, host state, fake-codex files) under `/tmp/polyclave-hc/<job>/`, never under your home directory. Paths in screenshots then carry no user name.
- **Screenshots.**
  - Save them to `handcheck/<job>/` in the checkout as JPEG at quality 70 or lower. On macOS, `sips -s format jpeg -s formatOptions 70 in.png --out out.jpg` does this.
  - Keep each file under 300 KB, and about 15 files per job at most.
  - Name each file after the item and what it shows, for example `item3-phone-confirm.jpg`.
  - Commit them together with the report.
- **Measurements.** Put the numbers you measured (overflow checks, element sizes, request bodies) in `handcheck/<job>/measurements.md`.
- **Report the screen.** Report only what a screenshot or a command output shows, and name the file. If what you see differs from what the work list asked for, say so. Do not describe the work list instead of the screen. The reviewer compares every claim with the screenshot.
- **Sizes.** Check the desktop at 1440 px and the phone at 375 × 812, unless `NEXT.md` says otherwise.
- **Overflow check.** At 375, for every component you add or change, check that no element has `scrollWidth > clientWidth` with visible overflow. Look at the component's edges in the screenshot, even when the work list does not ask for it.
- **Fake codex.**
  - The turn numbers in `FAKE_CODEX_SCRIPT` count every turn on the host, not per session (the count is stored in `<script>.counter`). Order the script by the order the turns will start.
  - Pass the fake codex as an absolute path.
  - Put `{}` in `<user-codex>/auth.json`.

## Report format (append to `HANDOFF.md`)

```
## <job title from NEXT.md>

Commits: <sha message> per line.
Tests: exact branch head, native CI results, and workspace summary. Any test you changed, and the work-list line that allowed it.
Hand check: what you saw, each with its file in handcheck/<job>/.
Issues: PLAN-ISSUES.md items opened or resolved.
Cleanup: processes stopped, ports closed.
Privacy scan: its last line.
Not done: anything left, and why.
```

Commit the report and `handcheck/<job>/` as `NEXT.md` says (usually `chore: <job>`). Then run the privacy scan, push `main`, and stop.
