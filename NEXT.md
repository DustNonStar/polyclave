# Next job: Batch 8 — one Hub per project, model-vendor heterogeneity, revise limit two with the reviewer's report

**Current state (2026-12-04):**
- Batches 6B and 7A–7D are merged to `main`; native macOS and Windows CI are green (`check #205`).
- The user recorded spec decisions 21–26 on 2026-12-03 and 27–40 on 2026-12-04 (design phase, managers per model vendor, decision owners, problem routing, milestone audits, project identity, AI contributors, manager model floors, Hub compaction and notebook). Section 4.7 of the spec turns them into tables, tools and flows. The order of the remaining work is in `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`.

## Do

1. Read `docs/superpowers/plans/2026-12-04-polyclave-v5-batch8.md`, including "Lead decisions" and "Review Focus".
2. Ask the user before dispatching. Tasks 1 and 2 may run in parallel; Task 3 after Task 2 is merged; then Task 4, the live check.
3. Batch 9 has no open user questions (manager floors are spec decision 39). MiniMax is deferred to the last stage.
4. Optional, from the last job: Batch 6B Task 5 live check (`polyclaved mcp-setup`, `/api/usage`, Ticket close, mobile `#notice`) and deleting the merged `origin/dot/batch7` branch.

## Models (user, 2026-12-02 and 2026-12-04)

- Workers: `codex` / `gpt-6.1-terra` / effort `medium` (run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before committing).
- Reviewers: `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id). If a vendor hits its quota, stop and ask the user.
- Managers (from batch 9): effort `high` by default (spec decision 28). Defaults and floors (spec decision 39): OpenAI Sol (at least Luna), Anthropic Opus (Fable, Opus or Sonnet; Haiku is below the floor), Google Neon (Carbon or Neon; Hydrogen is below the floor), DeepSeek flash (flash or pro).
- Every AI adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38, `AGENTS.md` rule 6).
