# Stage 0: trusted baseline

2026-12-22 · base: the docs commit that adds this file · authorized by the user on 2026-12-22. Design: [D13](../specs/v5/13-storage.md), [D43 §8](../specs/v5/43-resource-management.md), [D52 §8](../specs/v5/52-evidence-and-efficiency.md), [roadmap](v5/58-roadmap.md). Stage 1 must not start until the user accepts the stage 0 report.

## Rules for every job

- One branch `lead/<job>` from the latest `main`, one commit per Task, [AGENTS.md](../../../AGENTS.md) review cadence. Two jobs may run at once only when they touch no common files.
- Each job names a test that drives the real path and fails without the fix. Evidence states what ran on fakes and what did not.
- Never delete, skip or loosen a test. A changed test already in `main` is named in the commit body with the reason. The review checks the old version of such a test against the new code where the test is in its own file.
- No change to user data. Tests never touch the real state directory or historical worktrees.
- No new dependency unless a Task below names it. Never use RunPod by any means.

## Budget (trial values, D19)

Planned Tasks N = 12. Worker 24, review 19, infrastructure faults 3, tidying 0 in this stage. Overall limit 43 started Runs. The first limits were 18, 12 and 30. The user approved the raise on 2026-12-22 and lets the lead raise Run limits itself from now on. The lead records each raise with its reason, and each count, in HANDOFF.md. Ticket `max_runs` is a per-ticket guard, not permission to exceed these limits.

| Job | Tasks | Depends on |
|---|---:|---|
| A `s0-cache-reclaim` | 2 | none |
| B `s0-maintenance-effect` | 2 | A |
| C `s0-notify-recovery` | 2 | none |
| D `s0-ci-speed` | 2 | none, starts when a job slot is free |
| E `s0-remove-weekly-suggestions` | 1 | B, C |
| F `s0-worktree-reclaim` | 2 | A, B |
| G `s0-disk-limit` | 1 | F |
| H `s0-ci-split` | 1 | G |
| I `s0-ci-chrome-updater` | 1 | H |
| J `s0-trial` | 1 | I, restart of the daemon |

Inventory of versions, open tickets and unfinished actions is read-only lead work without a Run.

## Job A · reclaim real build output

Today a Worker's Cargo output lands in the worktree's `target/`. Nothing registers it, and `CacheOwner::matches` refuses any folder with entries beyond the listed files, so the sweep frees nothing.

**A1 · `fix(core): give each Attempt a host-owned build directory`**

- Create one private build directory per Attempt outside the worktree, keyed by Run and Attempt, before the vendor process starts. It survives between turns of that Attempt.
- Set `CARGO_TARGET_DIR` to it for every writable Worker on all five vendors. Allow writes to exactly this directory in each vendor's sandbox and add nothing wider. Review-only Runs keep their per-turn scratch target.
- Register it in `cache-owners` as a whole-directory cache, a separate and explicit kind of receipt. Existing exact-content receipts keep their behavior. Never adopt an existing directory.
- If the directory cannot be created or registered, refuse the launch with a clear reason.

**A2 · `fix(core): sweep whole host-owned build directories`**

- The hourly sweep claims a whole-directory receipt only when the directory identity matches, the Attempt is finished for 24 hours and no writer may remain. Quarantine by rename, then delete recursively without following links. A restart finishes an interrupted deletion.
- A replaced directory, a link in place of the root, or an unknown sibling is kept. Old `target/` folders in worktrees stay untouched.
- Return eligible count, removed count, kept reasons and measured allocated bytes, for job B.
- **Real-path test:** start an Attempt through `spawn_supervised` with a `/bin/sh` wrapper that `exec`s a differently named fake CLI. The fake writes nested files under `$CARGO_TARGET_DIR`. Finish, age the Run, call the production sweep entry, and assert that the bytes are gone while the worktree, an unregistered `target/` and a sibling directory stay.

Paths: `crates/polyclave-core/`, `crates/polyclave-adapters/`, `crates/polyclave-os/`, `bins/polyclaved/tests/`.

## Job B · record what maintenance achieved

**B1 · `feat(store): keep the last result of each maintenance job`** One small table, one row per job: due, started, finished, eligible, done, effect, unit, reason, consecutive ineffective count. Idempotent migration. Failure to read a value is unknown, never zero.

**B2 · `feat(daemon): schedule by the ledger and report ineffective maintenance`** The cache sweep uses the record. Due time comes from the last finished run, not process uptime. Two consecutive windows with eligible work and no effect raise one notice, closed on recovery. A failed sweep no longer reports completion with zero bytes.

**Real-path test:** 72 eligible items and zero bytes freed raise exactly one notice across a daemon restart. A window without eligible items raises none.

## Job C · notifications survive a restart

**C1 · `fix(store,hub): persist notification progress per channel`** The cursor advances for a channel only after the provider accepts. Retries are bounded with backoff, one bad event cannot block later ones forever, and a given-up event stays visible as failed. A trimmed journal reports the gap. A new channel starts at its creation time. Delivery may repeat and carries a stable key.

**C2 · `fix(daemon): resume notifications from the saved position`** The dispatcher starts from the stored cursor instead of `MAX(seq)`.

**Real-path test:** with a local HTTP receiver, write an attention event, stop the daemon before delivery, restart, and receive it. A receiver that fails first and then accepts gets the event. Revoked or disabled channels receive nothing.

Paths: `crates/polyclave-hub/src/notify.rs`, `crates/polyclave-store/`, `bins/polyclaved/`, `crates/polyclave-proto/`, `apps/polyclave-app/ui/src/generated/`.

## Job D · CI time and honest test counts

**D1 · `ci: shorten the check job without dropping tests`** Measure per-binary time first. Split work across jobs or use nextest partitions, keep `cargo test --doc`, and prove that the union of tests equals the unsplit list on both platforms. Trial targets: each job under 15 minutes, three consecutive green runs, no test group over three minutes. Missing a target is reported with data. Never remove tests to reach it.

**D2 · `fix(gate): fail a named test check that ran nothing`** The filtered protocol test at `pr_gate.rs` and in `check.yml` must fail when zero tests match. This is a potential risk. No occurrence is on record. Store the parsed counts with the check. Empty targets in a workspace run stay valid.

## Job E · remove the weekly suggestion job

One Run, commit `refactor: remove the weekly suggestion job`. The user approved the removal (D28 §7). It starts after job B, because both change `bins/polyclaved/src/hub_api/http.rs`.

- Remove what creates suggestions: the seven day scheduler, `distill_if_due`, `distill_local_suggestions`, the manual `POST /evolution/distill` route and its button.
- Keep what reads stored rows. An older database may hold suggestions, and an applied one still changes the Hub prompt, so listing and rollback stay, shown only when rows exist. Applying a new one goes away together with its creation. No table is dropped and no row is deleted.
- Keep local skills, the community draft and `redact_text`. They share the module and the settings section but are not part of the weekly job.
- Tests in `main` that cover only the removed creation may be deleted. The commit body names each one with this line as the reason. Assertions about skills, drafts, redaction, reading and rollback stay.
- **Real-path test:** a daemon on a database with an applied and a proposed row starts, creates no new row, lists both, and rolls back the applied one. In the browser the settings page works at 1440 and 375 px with and without rows.

**Second commit of the same Run, `test(daemon): give the stalled reviewer fakes time to start`.** `mcode_one_shot_reviewer_times_out_and_reaps_process_group` and `agy_one_shot_reviewer_times_out_and_cancels_stalled_child` time out after 250 ms, and on a slow macOS CI host the fake has not started by then, so its PID file is missing. The time limit of the fixture may change. Every assertion stays, including the elapsed bound, the timeout result and the proof that the processes are gone.

Paths: `bins/polyclaved/`, `crates/polyclave-hub/`, `crates/polyclave-store/`, `crates/polyclave-proto/`, `apps/polyclave-app/ui/`, `DESIGN.md`.

## Job F · reclaim finished worktrees

After job B, one Run with two commits.

**F1 · `feat(core): prove a finished worktree is recoverable`** A check that changes nothing. A worktree is recoverable only when the Run is finished, no writer may remain, the result commit is present and complete in the host mirror or an ancestor of the target branch, and every file in the worktree is either identical to that commit or proven build output. Any other file, also an ignored one, any difference and any read error mean unproven, with the reason. Links are compared as links and never followed.

**F2 · `feat(core): remove recoverable worktrees after their retention`** The D13 periods: 24 hours after the proof for a finished Ticket, 7 days for failed, interrupted and cancelled work. The hourly maintenance pass removes with the same quarantine, identity check and restart rules as job A, writes its own maintenance row, and checks the proof again right before the move. The database rows, the mirror and the logs stay.

- **Existing worktrees are not touched.** Only Attempts created after this version are eligible. The others are counted and listed as "needs approval". The user decides about that list separately, as with the caches.
- Resume, revision, review and project deletion must keep working after a removal, or keep the worktree. Name each reader of `worktree_path`.
- **Real-path test:** a finished Attempt made through `spawn_supervised` is removed after its period, and its result checks out again from the mirror in a clean folder. An untracked file, an uncommitted change, a missing mirror commit, a possible writer, a younger Run and an older Attempt each keep the worktree.

Paths: `crates/polyclave-core/`, `crates/polyclave-store/`, `crates/polyclave-os/`, `bins/polyclaved/`.

## Job G · disk limit, trial

After job F, one Run, commit `feat(storage): enforce a user-set disk limit`. The smallest useful part of D13.

- One optional setting, the total for managed worktrees, build directories and caches. Unset means today's behavior.
- The maintenance pass measures allocated bytes. Hard links count once, a failed measurement is unknown and never zero.
- Over the limit, finished build directories may go before 24 hours, oldest first, down to a trial 90 % of the limit. Worktrees keep their periods. Then new dispatches are refused with the numbers and the reason, next to the existing free space check. Running work, stop, review and cleanup go on.
- Only an API and a daemon setting now. The storage page stays deferred.
- **Real-path test:** a low limit triggers the production sweep, frees real bytes and lets the next dispatch through. With only protected data left the dispatch is refused.

Paths: `crates/polyclave-core/`, `crates/polyclave-store/`, `crates/polyclave-proto/`, `bins/polyclaved/`, `apps/polyclave-app/ui/src/generated/`.

## Job H · split the slowest CI job

After job G, one Run, commit `ci: test the hub crate in its own job`. Approved by the user on 2026-12-22.

- "Rust tests, all but polyclaved" took 499 to 687 s on Windows. The `polyclave-hub` library tests alone took 216 s of 687 s.
- Move `polyclave-hub` into its own job on both systems. The three Rust test jobs together must run exactly what `cargo test --locked --workspace` runs: the catch-all job excludes only the two packages that have their own job, so new packages need no list. A misspelled or renamed package must fail and not match nothing. The job that names it with `-p` does that already.
- Keep the job id `check`, the cache rules, the timeouts and every other job. The new job builds the UI only if the package needs it.
- Trial target: the longest job below 8 minutes in a normal run. Report the measured times, also if they miss it.
- Known and not part of this job: the macOS browser checks usually take 4 to 8 minutes and once took 11.

- `ci_aligned_host_checks_match_github_workflows` in main pins the exact pair of test commands. Extend the pair to the exact set of three and repeat every mutation for the new half. It must stay as strict as today.

Paths: `.github/workflows/check.yml`, `crates/polyclave-hub/src/pr_gate/tests/workflow_checks.rs`.

## Job I · no Chrome updater in the macOS browser checks

After job H, one Run, commit `ci: remove the Chrome updater before the macOS browser checks`.

- Found on 2026-12-22 with Playwright's own log on macOS runners. After a test has closed Chrome, the updater that this Chrome started still holds its output open, and Playwright waits for it: 10 to 60 s often, 300 s at worst. The browser step took 294 to 700 s.
- Measured on a temporary branch: without `GoogleUpdater.app` inside the Chrome of the runner, four full rounds took 185, 185, 241 and 249 s, each with all 47 checks. Playwright's own Chromium was no way out, its download did not finish in 20 minutes.
- Add one macOS-only step before the browser checks that removes `GoogleUpdater.app` from `/Applications/Google Chrome.app` on the runner. A Chrome without it is no error. The browser checks, their channel and their count stay as they are. Never do this on a user's machine: not in a script of the repository, not in the host gate.
- `ci_aligned_host_checks_match_github_workflows` reads every `run:` line. Accept exactly this preparation line there and nothing similar, with a mutation that proves it.

Paths: `.github/workflows/check.yml`, `crates/polyclave-hub/src/pr_gate/tests/workflow_checks.rs`.

## Job J · trial of the new build with one real Run

Approved by the user on 2026-12-23 UTC, after the restart of the daemon. One Run, commit `fix(storage): skip the second walk once the limit is gone`.

- Purpose: see on a real vendor Run that the build output lands in the Attempt's own host folder and is registered, and that the worktree gets no `target/`. The lead checks this from outside.
- The task itself is the open nit of re2a82086: `enforce_disk_limit` walks a second time although the limit was cleared during the trim, and a failure of that walk is recorded although no limit is active. Read the limit again before the second walk and skip it if there is none.
- Test: a limit cleared after the first removal causes no second walk. Red without the fix.

Paths: `crates/polyclave-core/src/runs/disk.rs`, `crates/polyclave-core/src/runs/tests/disk.rs`.

## Historical caches

The lead prepares a list of the old `target/` folders with ownership checks. Nothing is deleted until the user approves that list separately. Approved and done by the lead on 2026-12-22, see [HANDOFF.md](../../../HANDOFF.md). No job may adopt or delete those folders.

## Stage 0 report

Bytes freed by a real Attempt, notices raised and missed, CI times per job before and after, test totals, Runs used per budget line, open actions, and what remains unverified. Then stop.

Stage 1 candidates to list in the report. Listing them starts nothing, the user decides after the report:

- Wake the external lead by vendor capability, confirmed as a candidate by the user on 2026-12-22, see [D37 §4.1](../specs/v5/37-host-autonomous-scheduling.md). The host stores the pending item first and then wakes the client if it can. Clients without an entry, such as the Gemini App, only get a notification. The first step is a small trial with Claude Code.
