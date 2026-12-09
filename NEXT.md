# Next job: 8.4b cli-onboarding-tools — `lead/cli-onboarding-tools`

**Current state (2026-12-09):** 8.4a cli-daemon-lifecycle merged (`277a961`), live daemon restarted (`polyclaved status --json` verified). Queue: **8.4b `cli-onboarding-tools`** (this) → 8.4c `cli-setup-and-package`, then **STOP** for the user's full audit before Batch 9 (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`). Do not write a Batch 9 work list.

## Do

1. Read spec decision 46 (`PLAN-ISSUES.md`) and `docs/superpowers/plans/2026-12-09-polyclave-v5-cli-onboarding-tools.md`.
2. One Ticket for 8.4b (6 Runs, paths in the work list). Tasks `O1 -> O2 -> O3` in order, each on the previous Task's result.
3. Early check after O1 or O2; one `review_only` Run (`claude` / `claude-sonnet-5-5` `medium`) across the whole job range before the ready line.

## Models

Lead: Hub session `s51f53f46` on `agy-cli` / `gemini-4-neon-medium` (user, 2026-12-08).

As in `scripts/lead/README.md`: Workers `codex` / `gpt-6.1-terra` (`medium`; `high` for hard items); reviewers `claude` / `claude-sonnet-5-5` (`medium`). If a vendor hits its quota, stop and ask the user.
