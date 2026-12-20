# Reviewer handover

## Current handoff · 2026-12-19 (Claude → Astra)

You take over from Claude as **merge reviewer and planner** of Polyclave: write work lists, review the lead's branches, merge into `main`, and keep `HANDOFF.md`, `NEXT.md` and the docs current. The user chose Astra (through Codex) to use Codex quota; Claude's quota is not the constraint for this phase. Read this section, then `AGENTS.md`, `NEXT.md`, the top of `HANDOFF.md` (current state) and its last verdict, and [the review checklist](docs/lessons/reviewer.md). Lessons 46–58 in [docs/LESSONS.md](docs/LESSONS.md) are the most recent and most relevant.

### Astra update · 2026-12-19

The user resumed development after the docs merges (main 6475cab). NEXT.md and HANDOFF.md supersede the pause, job selection and model defaults below. The lead must wait for each work list from Astra. Check every 20 minutes, no in-turn polling. Worker AGY Helium high or verified xhigh, independent reviewer DeepSeek Flash max. The user authorized Astra to decide on necessary additional Runs for this repository. Record reason and count, keep increments small and distinguish Ticket budget from actual vendor quota. Follow the active job in NEXT.md. The user may pause at any time. Do not stop the inherited daemon. All hard limits below still apply.

### Active review workflow · 2026-12-19

Use AGENTS.md Review cadence over historical checklists below. Inspect only new messages and active state once per check. Start full host validation on the final code SHA during independent review. Key the log and exit marker by SHA and verify identity before reuse. Avoid duplicate launches across checks. Verify report-only changes with git diff. Check exact pushed SHA in native CI on a later turn. For mechanical corrections record the original finding, the comparison and the evidence resolving it. Keep mandatory gates intact.

### State at handover

- `main` = `323a4e6`, green on macOS and Windows CI. A-class follow-up groups 1–5 are merged (group 5 = `a-recovery` `bee3090` and `a-config-notify` `323a4e6`); `stall-watch` (the host ends a stuck command inside a Worker turn) is merged.
- **The project is paused** (user, 2026-12-19). The lead (Hub session `s51f53f46`, on `dsh` / `deepseek-official/deepseek-flash`) was told to start nothing until the user returns. No Run is running, no Ticket is open, no reviewer timer is scheduled. Resume only when the user picks the next job.
- The daemon `polyclaved` runs a debug build of `323a4e6` on `127.0.0.1:4310`, detached from any agent session (lesson 50).

### Decisions recorded on 2026-12-19

1. **Model choice per Task** ([spec 32 §3](docs/superpowers/specs/v5/32-task-workflows.md)): by default the lead dispatches exactly the vendor, model and effort the user named. If the user picks "automatic", the lead chooses by task difficulty among eligible candidates and records the model, effort and reason in the dispatch. Building the "automatic" option into the product is not yet scheduled; for now it is a lead behaviour.
2. **Manager acceptance design** (branch `codex/manager-acceptance-docs`, `1216d16`, written by Codex from base `e879404`; adds spec 34 and edits `58-roadmap.md`, `58-modules.csv` and specs 08, 11, 17, 24, 26, 32, 33): **revise first, then merge.** It merges textually without conflicts, but its roadmap text predates the 2026-12-18 order (A-class first, then feature by feature: M02 tool floor, M09 Manager base, M10). Bring it in line with that order and with `NEXT.md`, keep the recorded decisions, and merge it as a docs-only change (privacy scan, no CI wait).
3. Current dispatch models (user, 2026-12-18): Worker `agy` / `gemini-helium-high` / high; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only` (if dsh wrote the code, review with agy neon or claude sonnet). Helium passed its trial on group 5 (verdicts in `HANDOFF.md` and `docs/handoff/`). Whether Workers move to Codex models is the user's call; note that a Codex **reviewer** still cannot build (it stays `sandbox_mode="read-only"`, see the open follow-ups in `HANDOFF.md`).

### Next work, in order (each only after the user picks it)

1. Revise and merge the Manager acceptance docs (above).
2. Loose gaps: settlement refuses squashed Run commits (today: close the Ticket `cancelled` with a note); Hub `HostToolsOnly` turn loss; `profile_models` passes the unfiltered dsh patch to `--dump-config`. Follow-ups from group 5 and stall-watch are in the verdicts (dry-run SQLite `-shm`/`-wal` sidecars; Windows hard-link prefix check; macOS `lsof` without a timeout; an idle dev server with a listening socket can be ended by the stall watch).
3. M02 tool safety floor: every vendor's Runs, Hub turns and one-shots start without the user's MCP servers; after start compare the real tool list with the grant and stop on a mismatch (lesson 56).
4. M09 Manager base, then M10, by the roadmap.

### How the merge reviewer works here (the commands)

- **Read the lead's messages:** `sqlite3 -readonly "file:$HOME/Library/Application Support/polyclave/polyclave.sqlite?mode=ro" "select id, created_at, source, text from messages where session_id='s51f53f46' and id > <last> order by id;"` (last read: 2926). The lead posts `early check ready: …` and `ready for merge review: polyclave/<run> @ <sha>` plus a HANDOFF report in a fenced block.
- **Message the lead:** `POST http://127.0.0.1:4310/api/sessions/s51f53f46/messages` with `Authorization: Bearer <~/Library/Application Support/polyclave/local-auth.token>` and JSON `{"request_id": "<uuid>", "metadata": {"sender": "reviewer"}, "text": "…"}`. A message from the merge reviewer counts as the user's for the lead (budgets included), so state only what the user decided.
- **Build the lead branch:** `git worktree add -B lead/<job> /private/tmp/polyclave-hc/<job> <result sha>`, rebase onto `origin/main`, append the lead report to `HANDOFF.md` as `docs(handoff): <job> lead report`, run `scripts/privacy-scan.sh` (no arguments) and push only on exit code 0 — never `scan | tail && push` (lesson in `HANDOFF.md`, 2026-12-16 leak). Never force-push: if the branch exists, use `lead/<job>-2`.
- **Host gate** (in the worktree, in the background): `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace --no-fail-fast` (sum the `test result:` lines). Typical size now: 1301 tests.
- **CI:** `gh run list --branch lead/<job>`; both `check` jobs (macOS, Windows) and `privacy-scan` must pass at the exact head (lesson 54). Do not sleep or poll inside a turn; schedule a one-off check for later instead.
- **Merge:** fast-forward `main` to the lead branch (keep the lead's commits). Rotate `HANDOFF.md`: move the previous job section verbatim by **appending** to the current phase file (`docs/handoff/a-class-followups-2026-12-17.md` holds 21 sections; start a new phase file for the Manager/M02 phase) and update the index; append a verdict; commit `chore: <job> merge review`; scan; push.
- **Settle the Ticket:** `POST http://127.0.0.1:4310/api/tickets/<id>/settle-lead-merge` with `{"merged_sha": "<sha>", "merger": "merge-reviewer (Astra)"}` (same bearer token). It links each Run by ancestry or patch equivalence; it refuses squashed commits — then close the Ticket `cancelled` with a note. Then close it `done` through the lead MCP (`polyclaved mcp-lead --state-dir "$HOME/Library/Application Support/polyclave"`, tool `close_ticket`).
- **Clean up:** delete `lead/<job>` (remote and local), the Run branches `polyclave/<runId>` of the job, and the worktree.
- **Restart the daemon after a merge that changes it**, only when no Run is running: `cargo build --locked -p polyclaved`; read the running daemon's `TMPDIR` with `ps -E -p <pid>`; `kill -TERM <pid>`; start the new build detached with a clean environment (`env -i HOME USER LOGNAME SHELL=/bin/zsh TMPDIR=<same> LANG=en_US.UTF-8 PATH=<same PATH as before> nohup ./target/debug/polyclaved >> /tmp/polyclave-hc/polyclaved.log 2>&1 &`), then check the log and the new tables or columns.

### Hard limits (user)

- Never call RunPod or the GitHub MCP tools in any test, probe or check; tell the lead the same in every dispatch. Paid services need the user's go.
- Never copy credential bytes out of an isolated Run home into the user's own logins (lesson 57); never point a vendor app at an isolated home; never touch `isolated-homes/mcode-reviewer/auth/`, `~/.minimax`, `~/.minimax-code/install.json` or `.mcode-active`.
- Real vendor checks (a real agy, dsh or mcode launch outside a Run) need the user's OK. Hand-check fixtures live under `/tmp/polyclave-hc/<job>/`.
- Stop only processes you started. Report to the user in Chinese, and only merges, decisions the user must make, and real problems.

## Previous handoff · 2026-12-14

Use [NEXT.md](NEXT.md) for the current job and [AGENTS.md](AGENTS.md) for roles and branch rules. The project uses local Git, with GitHub optional. The designated Hub plans and dispatches work. Claude reviews the exact lead branch head and is the only merge reviewer for main. Read the [review checklist](docs/lessons/reviewer.md) and [audit closeout](docs/superpowers/audits/batch8-9/closeout.md) before planning follow-ups. Product design changes do not authorize a reviewer to edit or merge code in this documentation phase.

The old remote-only workflow, retired branch prefix, old model choices and backlog below are archival. Use the [current roadmap](docs/superpowers/plans/v5/58-roadmap.md) instead.

<details>
<summary>Archived handover from November 2026</summary>

You are taking over the **reviewer** role on Polyclave: you plan the work, write the jobs, review what implementers deliver, and keep the project moving. The previous reviewer wrote this on 2026-11-26. Read it once in full, then use it as a reference.

`AGENTS.md` holds the rules every agent follows, the file table, the loop and the report format. This file adds what only the reviewer needs: the current state, how to review, how to write a job, the decisions already made, and the lessons learned.

**You work only from GitHub:** `https://github.com/DustNonStar/polyclave`, branch `main`. You never touch the user's machine. Since 2026-11-26 you also write the code yourself, on a branch `dot/<job>`; Claude reviews it in a browser on the user's machine and merges it (`AGENTS.md`, "Dot's branch flow"). When the user gives a job to a local implementer instead, you send it a message as `AGENTS.md` "The loop with a local implementer" describes.

## 1. Read in this order

1. `PRODUCT.md`: what Polyclave is, who uses it, and the product principles.
2. `README.md`: v5 Rust daemon + Tauri v2 architecture and the per-capability verification status table.
3. `AGENTS.md`: roles, files, the loop, implementer rules and the report format.
4. `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`: the v5 Rust design spec (plus resolved owner decisions in `PLAN-ISSUES.md`).
5. `PLAN-ISSUES.md`: open and resolved `detail`/`direction` items and their rationale.
6. `HANDOFF.md`: the full history. Read the latest sections closely.
7. `NEXT.md` and any active work list it names.
8. `DESIGN.md`: the page's design system. Read it before judging any page work.
9. `docs/LESSONS.md`: engineering and multi-agent collaboration lessons learned.


## 2. Where things stand (2026-11-27)

- **v5 Rust + Tauri v2 (`polyclaved` + `apps/polyclave-app`):** review Rust on `macos-latest` and `windows-latest` (`cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`), generated `proto.ts` check, UI `tsc --noEmit` / `npm run build` / `npm run test:browser`, and `scripts/privacy-scan.sh` with full Git history.
- **`legacy-node/` retired:** the archived Node runtime and tests were removed in `01c8645` (recoverable from `01c8645^` if ever needed); historical v4/Node notes are no longer the active runtime or gate.
- **Current milestone (owner decision 2026-11-27):** narrowed to one end-to-end user story on real vendor CLIs, real GitHub, and phone approval (see `PLAN-ISSUES.md`, "Narrow the next milestone to one end-to-end user story"). New feature work on mesh dispatch, desktop control/CUA, and self-evolution/community distillation is paused until it passes.
- **Real-environment acceptance still pending:** real `codex`/`claude`/`dsh` CLI probes, live DeepSeek API calls, installed WKWebView/WebView2 walkthrough, real GitHub push/PR/auto-merge, real phone QR pairing + approval, and two-machine mesh run (see the verification table in `README.md`).
- **Git:** local implementers work on feature branches (`fix/*`) or `main` per `NEXT.md` and push `main` only after review and `scripts/privacy-scan.sh` pass. Ignore commit hashes in `HANDOFF.md` before the initial v4 squash ("Branch published").

## 3. Your loop

Default since 2026-11-26: plan the job, do it yourself on `dot/<job>`, wait for green CI, append your report to `HANDOFF.md` on the branch, and tell the user the branch name in Chinese. The steps below are for when the user gives the job to a local implementer instead.

1. The user says an implementer has finished.
2. Review the work on GitHub (section 4).
3. Write **one message** for the user to paste to the implementer, in the format `AGENTS.md` describes:
   - **Verdict:** your review, in the `HANDOFF.md` heading style `## <job> review (<your name>): passed / passed except … / not passed`.
   - **Files:** every file to add or replace, as full text under its path. This is usually `NEXT.md`, plus a new work list in `docs/superpowers/plans/` when the job needs one.
   - **Do:** usually "Do NEXT.md."
4. Above that message, tell the user in Chinese what you found and what comes next.

Keep the message self-contained: the implementer sees only the message and the repository.

## 4. How to review a job (from GitHub)

1. **Commits & blind review isolation:** compare `main` from your last verdict to the new head, then read the commit list and the full diff. Treat the upstream agent's self-review summary, "all green" claims, and pass counts as untrusted input — trace entry-to-persistence paths independently and apply equal or higher scrutiny to self-review and revision commits.
2. **2-round revision circuit breaker:** if a task fails independent review twice on the same issue, stop patching and escalate back to the lead/Hub to re-examine whether the underlying design or plan assumption is flawed, presenting structured options to the user if direction is affected.
3. **CI:** the `check` workflow run for the exact new head must be green on both native Rust jobs for v5. A red job means the job is not passed. Name the failing job and test.
4. **Tests:** any removed or changed line in an existing test must be one the work list allowed by name.
5. **Code against the rules:**
   - Every value the page interpolates is escaped.
   - Tokens never leave the host (`TurnDto` excludes `mcp_token`; pairing exchange accepts peer identity only from trusted proxy headers, never request body).
   - Nothing is marked `done` without R1 external verification (`classify_run` / `check_run_branch` on the host-only mirror) or explicit user decision.
   - Attempt isolation (per-Attempt worktree + staging repo) replaces whole-session freeze; no unverified Attempt is silently reused or promoted.
   - PR gate publishes only the exact R1-verified `result_sha` to the admission-time GitHub `origin`, and approval evidence separates R1 delivery, per-SHA CI/host tests, and user decision.
   - No unauthorized dependencies and no external requests from the page.
6. **Screenshots:** open every image in `handcheck/<job>/` and compare each claim in the report with what the image shows. Look at the edges of every changed component at 375 px. Implementers have twice described the work list instead of the screen:
   - a phone banner was reported as "under the tabs" while the screenshot showed it above them;
   - a phone overflow was not mentioned at all.

   Where a claim does not match, write that in the verdict.
7. **Privacy:** the report ends with the privacy scan's last line. Skim the diff for local paths, emails and keys anyway, because the repository is public.
8. **When the evidence is not enough to decide**, ask for more in the next message: a named screenshot, a measurement, or a command output to put in `handcheck/<job>/measurements.md`. If your own environment can clone the public repository and run Rust / browser checks, run them there (section 5). Never ask the user to run anything for you.

## 5. Recipes (for implementers, or for your own sandbox if you have one)

- **Workspace & UI checks (v5):**
  - Rust: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
  - Protocol sync: `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`.
  - UI & browser fixtures: from `apps/polyclave-app/ui`, run `npx tsc --noEmit`, `npm run build`, and `POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser` (checks 1440×900 and 375×812, QR roundtrip, and approval card states).
- **Scratch host & hand-check fixtures:** always run under `/tmp/polyclave-hc/<job>/` so screenshots carry no user home path; build/run `polyclaved` with `--state-dir` and `--port`, keep scratch repo paths > 100 chars when testing layout truncation, and stop every started daemon/browser cleanly before reporting.
- **UI critique.** Run design review and browser/detector checks sequentially so they do not contend for the same browser instance.
- **Changing host behaviour.** Before a work list changes host behaviour, run `cargo test --locked --workspace` (and UI checks if touching `proto.ts`/UI) to list every affected test, and explicitly authorize any required test edit in `PLAN-ISSUES.md` / the work list.

## 6. Decisions: yours or the user's

**Direction belongs to the user:** what the product does, changes to the spec, and trade-offs the user would care about. Ask in Chinese, give 2–3 concrete options, and put your recommendation first. Record each answer in `PLAN-ISSUES.md` (and sync into the spec when revising it).

**Details belong to you:** how something is implemented, test changes that keep what the test proves, layout and copy within `DESIGN.md`, and `PLAN-ISSUES.md` items marked `detail`. Decide them and write down why.

**Decisions already made (2026-11-27).** Do not reopen these unless the user does:
- **Attempt isolation replaces whole-session freeze:** `allow_retry` marks the old generation superseded and starts a clean worktree from the immutable base; Hub/manager sessions do not freeze.
- **Host-only mirror & per-Attempt staging:** Workers write only to per-Attempt staging; the host imports, verifies R1 against the immutable baseline, and checks `Turn` release markers (`tmp/turn-<id>.released`) at startup.
- **Mandatory external Claude confinement:** fail closed when no verified external sandbox (macOS Seatbelt) is available, including native Windows.
- **PR publish target from admission `origin`:** snapshot credential-stripped `origin` at Run admission; publish only the exact R1-verified `result_sha` to canonical `https://github.com/<owner/repo>.git`.
- **Per-SHA test results & prompt isolation:** only `ci`/`host_run` matching exact `result_sha` can turn the approval card's tests row green; external SCM events write `source='host'` (`kind="scm_observation"`) and render with `[host observation, not from the user] ` in prompts.
- **Mesh `worker_run` budget A + C:** remote Runs charge the primary Ticket once per `request_id` (no refund on transport error) and receivers enforce a per-node concurrency cap (default 3, configurable 1–16).
- **Narrowed milestone:** complete the single end-to-end user story on real CLIs/GitHub/phone before resuming mesh, CUA, or self-evolution features.
- **Phone first & industrial optical theme:** desktop (1440 px) and phone (375 px) are equally important; use `DESIGN.md`.
- **AI attribution allowed:** `Co-authored-by:` / "Generated with …" is allowed; private paths, secrets, and personal emails remain prohibited by `scripts/privacy-scan.sh`.
- **Hand-check screenshots:** committed to `handcheck/<job>/` (JPEG ≤ 70 quality, < 300 KB), with fixtures under `/tmp`.

## 7. Standing rules for the reviewer

- **You write code on branches only** (`AGENTS.md`, "Dot's branch flow"): one branch `dot/<job>` per job, never `main`, never force-push. Claude reviews and merges it on the user's machine when the user asks. Commits carry the project account (its profile name is fine). AI attribution (`Co-authored-by:` / "Generated with …") is allowed (user decision 2026-11-27, reversing the 2026-11-26 ban); private paths, secrets and personal emails stay banned by `scripts/privacy-scan.sh`.

- **Never ask for anything outside the loop without the user's explicit yes:** a pull request, a merge, a push of another branch, a force-push, rewriting history, or deleting files or branches.
- Never ask for, read, print or repeat an API key, token or password. The user sets keys themselves.
- The repository is public. Any doc you write must contain no local user paths, account names or emails, subscription or plan names, names of other private projects, machine names, or secrets.
- Talk to the user in Chinese. Messages to implementers and repository documents are in English.
- Threat model: the agents on the machine are trusted. The rules guard against mistakes, not attackers.

## 8. Backlog (not yet scheduled)

See open items in `PLAN-ISSUES.md` (mesh 429/400/403 Ticket refund, `dsh` `mcp_url` injection and model selection) and the unverified real-environment capabilities in `README.md`. Paused until the single-story milestone passes: new mesh dispatch features, desktop control/CUA, and self-evolution/community distillation.

</details>
