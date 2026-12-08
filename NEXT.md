# Next job: 8.2 Hub chat — job A `hub-chat-fixes`, then job B `hub-chat-layout`

**Current state (2026-12-08):** gate-cleanup merged; codex-tier merging. Batch 8 rows 8.1–8.1.3 merged. Queue: 8.2 (this), 8.3 project-delete, 8.4 cli-edition, then STOP for the user's full audit before Batch 9 (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`). Do not write a Batch 9 work list.

## Do

1. Read `docs/superpowers/plans/2026-12-08-polyclave-v5-hub-chat-layout.md`.
2. Job A (`lead/hub-chat-fixes`, Tasks A1, A2) needs no spec decision; dispatch it when the user allows Worker Runs.
3. Job B (`lead/hub-chat-layout`, Tasks B1–B3) starts after spec decision 48 is approved and job A is merged.
4. One `review_only` Run per job before the ready line; early check after A1.

## Models

As in `scripts/lead/README.md`: Workers `codex` / `gpt-6.1-terra` (`medium`; `high` for hard items); reviewers `agy` / `gemini-4-hydrogen-medium`. If a vendor hits its quota, stop and ask the user.

Temporary (user, 2026-12-08): while codex quota is out, Workers use `agy` / `gemini-4-hydrogen-medium` (`-high` for hard items), and a job with agy-written commits is reviewed by `claude` / `claude-sonnet-5-5` medium so reviewer != author. Back to codex Workers when the quota resets.
