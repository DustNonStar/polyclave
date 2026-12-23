# Stage 0 report, trusted single-repository baseline

2026-12-23 UTC · nine jobs merged, `main` at 4ff36ab5 plus documents · [work list](../superpowers/plans/2026-12-22-stage0-trusted-baseline.md) · [job records](stage0-2026-12-22.md). Stage 1 has not started and waits for the user.

The daemon of the owner's machine runs this code since 2026-12-23 01:26 UTC. A trial with one real Worker and one real review Run followed (job J, baff1233): 1.1 GiB of build output went to the own folder of the Attempt, none to the worktree. The automatic removal after 24 hours is not seen yet.

## What changed

| Job | Result |
|---|---|
| A build cache reclaim | Each Attempt builds in its own host folder. The hourly sweep deletes it 24 hours after the Attempt ended |
| B maintenance effect | Each pass records eligible, done and freed bytes. Work without effect becomes a notice |
| C notification recovery | Each channel keeps its position over a restart. Five sends over about 13 minutes, then recorded as failed |
| D, H, I CI speed | Split test jobs, a guard against tests that match nothing, no wait for the Chrome updater |
| E weekly suggestions | The weekly job is gone, the settings remain |
| F worktree reclaim | A finished worktree goes only if the host proves that the mirror holds all of it |
| G disk limit | Optional. Over it, finished builds go early, then new dispatches are refused |

## Measured

| | Before | After |
|---|---:|---:|
| Whole CI run | about 20 min | 8.5 min (one run) |
| Longest CI job | 1187 s | 505 s |
| Rust tests on the host | 1458 | 1546, 0 failed |
| Browser checks on the host | 46 | 47, 0 failed |

- Trial target of less than 15 minutes with three green runs in a row: met. A test group within 3 minutes: missed, the daemon and catch-all groups take 6 to 8.5 minutes.
- Unreliable tests found and repaired: vendor timeouts in one-shot reviewer tests, the daemon start port on Windows (main 2 of 150 rounds failed, new helper 0 of 450), the fake mcode start, and Git's background maintenance in the reclaim tests (likely cause, not reproduced).
- Bytes freed: 8 MiB per test in the real-path tests with fake CLIs. No build folder of a real Worker is old enough yet, so there is no real figure. Deleted by hand after approval: 76 old folders (162 to 356 GiB free), 27 folders (255 to 408 GiB free) and 5 folders.

## Runs

| Line | Started | Limit |
|---|---:|---:|
| Worker | 24 | 24 |
| Review | 19 | 19 |
| Infrastructure faults | 0 | 3 |
| All | 43 | 43 |

The first limits were 18, 12 and 30. Wasted: two Workers at a wrong effort, one Worker with a Ticket path missing and one review of the wrong commit, all faults of the lead. The independent review asked for changes on five of the nine jobs, B, C, D, F and G, on G twice.

## Not verified

- Automatic removal after a real vendor Run, a real reboot and a real push provider with the new build. Windows only through CI.
- Notices of B, F and G are in the attention list but send no push message. The page does not show the disk limit or failed maintenance and notifications.
- Lists in an open settings window do not redraw after an action. Older than stage 0.

## Open

- Tickets t771ac49e and tedcc7a1f (jobs D and B) stay open. Their work is merged, but the lead moved tests to other files, the patches no longer match and the host refuses to settle or close. Nothing was forced.
- 58 older active tickets, 7 Runs that need review and 1 interrupted, all from before stage 0. Three PR gates wait: 2 for a human approval, 1 escalated.
- 781 worktrees at the time of the count. 743 match a recorded commit or their base, apart from ignored files. 38 differ and most of those are failed Runs. Nothing was deleted from them except build folders. The new build only counts old worktrees and never removes them.

## Decisions for the user

1. Rebuild, sign and restart the daemon. Approved and done on 2026-12-23 UTC. The trial Run is done, see above.
2. Start stage 1, and with what. Confirmed as a candidate on 2026-12-22: wake the external lead by vendor capability, see [D37 §4.1](../superpowers/specs/v5/37-host-autonomous-scheduling.md), with a small Claude Code trial first.
