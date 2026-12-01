# Next job: batch 6 — agy everywhere over ACP, refusal and test debt, merge modes, Ticket closing, UI nits

The work list is `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md`. Batch 5 is closed and live-checked, including the designated merger end to end; see the last sections of `HANDOFF.md`.

1. Task 1: Hub sessions and PR Gate reviews run on agy over the ACP bridge (permission policies per mode, no token on disk), plus the bridge review leftovers.
2. Task 2: the remaining refusals get reasons (profile switch, ticket tool), one Ticket budget constant, a route to close a Ticket by hand, gate notices after a lost race, and the batch 5 test debt (flaky SCM routing test, completion sink count).
3. Task 3: per-repository merge modes (human, direct, by risk) with a safety floor and new risk rules, and Tickets that close themselves after the merge (spec decision 18).
4. Task 4: settings hints that do not guess, profile switch errors, a Ticket close button and the merge mode choice in the UI; README for agy over ACP, the sandbox decision and merge modes.
5. Task 5: a live check by the lead (agy Hub, agy reviewer, agy sandbox writes, the three merge modes, closing the 20 stale Tickets).

Dispatch order:
- Tasks 1 and 2 run in parallel from `main`.
- Task 3 runs after Task 2 is merged.
- Task 4 runs after Tasks 1–3 are merged.

Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`). Reviewer: `agy` / `claude-sonnet-5-5-medium` / `medium`.
