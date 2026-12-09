# Next job: 8.3 project-delete — `lead/project-delete`

**Current state (2026-12-08):** 8.2 merged (job A hub-chat-fixes 91dae1b, job B hub-chat-layout 708fefc). Queue: 8.3 (this), 8.4 cli-edition, then STOP for the user's full audit before Batch 9 (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`). Do not write a Batch 9 work list.

## Do

1. Read spec decision 49 and `docs/superpowers/plans/2026-12-08-polyclave-v5-project-delete.md`.
2. One Ticket for the job (6 Runs, the paths in the work list). Tasks D1 -> D2 -> D3 in order, each on the previous Task's result.
3. Early check after D1 or D2; one `review_only` Run before the ready line.
4. Hand check includes deleting `p0b3-bash`, `p0b3-gh` and `p0b4-free` through the UI after the merge.

## Models

Lead: Hub session s51f53f46 on `agy-cli` / `gemini-4-neon-medium` (user, 2026-12-08).


As in `scripts/lead/README.md`: Workers `codex` / `gpt-6.1-terra` (`medium`; `high` for hard items); reviewers `claude` / `claude-sonnet-5-5` (`medium`). If a vendor hits its quota, stop and ask the user.
