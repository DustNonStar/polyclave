# Next job: Batch 9 — manager foundation, model floors, long sessions (compaction, notebook, Hub fallback), wider permissions, and deep-research runtime

**Current state (2026-12-04):**
- Batch 8 (Tasks 1–4) is merged to `main` (`cb4747a`, handoff & live check `215862d`), native macOS and Windows CI are green (`check #211`), remote `lead/batch8` is deleted, and local SQLite is at `PRAGMA user_version = 11`.
- Spec decisions 27, 28, 39, 40 and section 4.7 are settled with no open user questions before Batch 9.

## Do

1. Read `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md`, including "Lead decisions" and "Review Focus".
2. Ask the user before dispatching. Tasks 1 and 2 may run in parallel; Task 3 after Task 1 is merged; then Task 4, the live check.
3. Optional carryover: Batch 6B Task 5 live check (`polyclaved mcp-setup`, `/api/usage`, Ticket close, mobile `#notice`) and deleting the merged `origin/lead/batch7` branch.

## Models (user, 2026-12-02 and 2026-12-04)

- Workers (user, 2026-12-07): `codex` / `gpt-6.1-terra` / effort `medium`; run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before `commit_and_stage`. If codex hits its quota, stop and ask the user; do not switch vendors on your own.
- Reviewers (user, 2026-12-07): `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id). If a vendor hits its quota, stop and ask the user.
- Managers (from batch 9): effort `high` by default (spec decision 28). Defaults and floors (spec decision 39): OpenAI Sol (at least Luna), Anthropic Opus (Fable, Opus or Sonnet; Haiku is below the floor), Google Neon (Carbon or Neon; Hydrogen is below the floor), DeepSeek flash (flash or pro).
- Every AI adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38, `AGENTS.md` rule 6).
