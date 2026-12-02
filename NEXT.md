# Next job: batch 6A — full vendor integration (`agy`, `dsh`) and external lead stdio MCP

The work list is `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6a.md`. Batch 5 is closed and live-checked; original batch 6 Tasks 2–4 (refusal reasons, manual Ticket close, per-repository merge modes, UI & README) are deferred to **batch 6B** (`docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md`) so they can run on the new 4-vendor + external-lead MCP workflow.

1. Task A (from Batch 6 Task 1): Hub sessions and PR Gate reviews run on `agy` over the ACP bridge (permission policies per mode, no token on disk), plus bridge review leftovers.
2. Task B: isolated live probe for `dsh` (Step B0), then full `dsh` Worker (host staging + MCP injection + model selection), Hub, and PR Gate Reviewer integration (Task B1).
3. Task C: local stdio MCP server (`polyclaved mcp-lead`) so Gemini App and other external lead clients can orchestrate Polyclave directly (including `wait_runs`).
4. Task D: live check by the lead (`agy` Hub/Reviewer/sandbox, `dsh` canary/R1/Reviewer, Gemini App via `polyclaved mcp-lead`).

Dispatch order:
- Task A, Task C, and Step B0 (`dsh` probe) run in parallel from `main`.
- Task B1 runs after Step B0 locks `dsh`'s MCP and model config keys.
- Task D runs after Tasks A–C are merged and the daemon is rebuilt.

Models (user, 2026-12-01):
- Workers (user, 2026-12-01, from Task D): `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id) (must run 5-question adversarial self-review before committing).
- Reviewers (user, 2026-12-01, from Task D): `claude` / `claude-sonnet-5-5` / effort `medium`. If it hits its quota, stop and ask the user.
