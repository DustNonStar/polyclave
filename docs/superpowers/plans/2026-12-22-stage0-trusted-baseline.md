# Stage 0: trusted baseline

2026-12-22 · base: the docs commit that adds this file · authorized by the user on 2026-12-22. Design: [D13](../specs/v5/13-storage.md), [D43 §8](../specs/v5/43-resource-management.md), [D52 §8](../specs/v5/52-evidence-and-efficiency.md), [roadmap](v5/58-roadmap.md). Stage 1 must not start until the user accepts the stage 0 report.

## Rules for every job

- One branch `lead/<job>` from the latest `main`, one commit per Task, [AGENTS.md](../../../AGENTS.md) review cadence. Two jobs may run at once only when they touch no common files.
- Each job names a test that drives the real path and fails without the fix. Evidence states what ran on fakes and what did not.
- Never delete, skip or loosen a test. A changed test already in `main` is named in the commit body with the reason. The review checks the old version of such a test against the new code where the test is in its own file.
- No change to user data. Tests never touch the real state directory or historical worktrees.
- No new dependency unless a Task below names it. Never use RunPod by any means.

## Budget (trial values, D19)

Planned Tasks N = 12. Worker 18, review 12, infrastructure faults 3, tidying 0 in this stage. Overall limit 30 started Runs. The lead records each count in HANDOFF.md. Ticket `max_runs` is a per-ticket guard, not permission to exceed these limits.

| Job | Tasks | Depends on |
|---|---:|---|
| A `s0-cache-reclaim` | 2 | none |
| B `s0-maintenance-effect` | 2 | A |
| C `s0-notify-recovery` | 2 | none |
| D `s0-ci-speed` | 2 | none, starts when a job slot is free |
| E `s0-remove-weekly-suggestions` | 1 | B, C |
| F `s0-worktree-reclaim` | 2 | A, B |
| G `s0-disk-limit` | 1 | F |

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

## Jobs E, F, G

- **E · `refactor: remove the weekly suggestion job`** Approved by the user. First list callers, API, settings and stored rows. Keep old databases readable.
- **F1 · `feat(core): prove a finished worktree is recoverable`**, **F2 · `feat(core): remove recoverable worktrees after their retention`** Follow the D13 periods. Uncommitted or unproven work is kept.
- **G · `feat(storage): enforce a user-set disk limit`** Trial of D13's limit and reservation. Details follow after F.

E, F and G get their paths and tests in this file before dispatch.

## Historical caches

The lead prepares a list of the old `target/` folders with ownership checks. Nothing is deleted until the user approves that list separately. Approved and done by the lead on 2026-12-22, see [HANDOFF.md](../../../HANDOFF.md). No job may adopt or delete those folders.

## Stage 0 report

Bytes freed by a real Attempt, notices raised and missed, CI times per job before and after, test totals, Runs used per budget line, open actions, and what remains unverified. Then stop.
