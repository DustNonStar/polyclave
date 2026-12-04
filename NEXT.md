# Next job: Batch 8 — one Hub per project, the manager escalation loop, Hub-reviewed councils

**Current state (2026-12-04):**
- Batches 6B and 7A–7D are merged to `main`; native macOS and Windows CI are green (`check #205`).
- On 2026-12-03 the user recorded spec decisions 21–26 (`7f17e42`). The order of the remaining work is in `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`.

## Do

1. Read `docs/superpowers/plans/2026-12-04-polyclave-v5-batch8.md`, including its "Lead decisions" and "Review Focus".
2. Ask the user before dispatching. Then dispatch Task 1; after it is merged, Tasks 2 and 3 (Task 3 rebases onto Task 2 for the migration number); then Task 4, the live check.
3. Optional, from the last job: Batch 6B Task 5 live check (`polyclaved mcp-setup`, `/api/usage`, Ticket close, mobile `#notice`) and deleting the merged `origin/dot/batch7` branch.

## Models (user, 2026-12-02; all models default to `medium` effort unless the user specifies otherwise)

- Workers: `codex` / `gpt-6.1-terra` / effort `medium` (run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before committing).
- Reviewers: `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id). If a vendor hits its quota, stop and ask the user.
