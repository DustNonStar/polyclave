# Next job: Batch 9 — manager foundation, model floors, long sessions (compaction, notebook, Hub fallback), wider permissions, and deep-research runtime

**Current state (2026-12-04):**
- Batch 8 (Tasks 1–4) is merged to `main` (`cb4747a`, handoff & live check `215862d`), native macOS and Windows CI are green (`check #211`), remote `dot/batch8` is deleted, and local SQLite is at `PRAGMA user_version = 11`.
- Spec decisions 27, 28, 39, 40 and section 4.7 are settled with no open user questions before Batch 9.

## Do

1. Read `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md`, including "Lead decisions" and "Review Focus".
2. Ask the user before dispatching. Tasks 1 and 2 may run in parallel; Task 3 after Task 1 is merged; then Task 4, the live check.
3. Optional carryover: Batch 6B Task 5 live check (`polyclaved mcp-setup`, `/api/usage`, Ticket close, mobile `#notice`) and deleting the merged `origin/dot/batch7` branch.

## Models (user, 2026-12-02, 2026-12-04, 2026-12-07 and 2026-12-08)

- Workers (user, 2026-12-08): `codex` / `gpt-6.1-terra`, effort `medium`; `high` for hard items. (History: Workers were `agy` `gemini-4-hydrogen-medium` / `-high` through `gate-sandbox` and Task C1-C3 of `gate-cleanup`.) Run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before `commit_and_stage`. Worker instructions say: do the whole Run; `test_hub`, loopback-bind and nested `sandbox-exec` tests run on the host, not in the sandbox. If a vendor hits its quota, stop and ask the user; never switch vendors on your own.
- Reviewers (user, 2026-12-08, later the same day): `agy` / `gemini-4-hydrogen-medium` (Google; differs from the codex Workers, so reviewer != author holds): one `review_only` Run (`dispatch_task` with `review_only: true`) per code job on the whole job range before the ready line; docs-only jobs are exempt. The review checks correctness, callers and frequency, that the real-path test exists and fails without the fix, that tests are not weakened, and safety. The report must contain `## Callers`, `## Safety constraints` and `## Frequency claims` (checked by the host: `missing_sections`, `valid_review`), plus `## Findings` (required by the instructions), and end with a single `VERDICT:` line (`APPROVE` / `APPROVE WITH NITS` / `REQUEST CHANGES`). The lead reads the report and verdict itself with the Hub tool `get_run` (since `gate-review` merged). Findings go to a Worker fix Run, and the ready line names the review Run and its verdict. If the Reviewer's vendor hits its quota, stop and ask the user; never switch vendors on your own. The PR gate's default review vendor is not configurable yet; it should follow the Reviewer choice once it is. (History: reviewers were `dsh` `deepseek-official/deepseek-flash` through `gate-review`, then `codex` `gpt-6.1-terra` in `gate-local`; `codex` `gpt-6.2-sol` was chosen but never ran due to quota, and `claude` `claude-sonnet-5-5` reviewed `gate-sandbox` through `codex-tier`; `agy` `gemini-4-hydrogen-medium` replaces it after `codex-tier`.)
- Lead (user, 2026-12-07): Claude Code `claude-cli` / `claude-opus-5-5`.
- Managers (from batch 9): effort `high` by default (spec decision 28). Defaults and floors (spec decision 39): OpenAI Sol (at least Luna), Anthropic Opus (Fable, Opus or Sonnet; Haiku is below the floor), Google Neon (Carbon or Neon; Hydrogen is below the floor), DeepSeek flash (flash or pro).
- Every AI adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38, `AGENTS.md` rule 6).
