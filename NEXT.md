# Next job: Batch 6B/7 post-merge live check or Batch 8 planning

**Current state (2026-12-02):**
- Batch 6B (Tasks 1–4, Vendor Quota `/api/usage`, and `mcp-lead` out-of-the-box polish) and Batch 7A–7D (repository git author for Worker commits, `GET /api/runs/wait` long polling, `source='host'` PR Gate notices, and dispatch overlap/scope warnings) plus CI fixes are merged to `main` (`714b608`).
- Native macOS and Windows GitHub Actions CI are green on `main` (`check #205`).
- The local `polyclaved` daemon has been rebuilt from `main`, and all 42 historical `active` Tickets have been closed (`40` `done`, `2` `cancelled`, `0` `active` remaining).

## Candidate next steps

1. **Optional live check & cleanup (Batch 6B Task 5):**
   - Run `polyclaved mcp-setup` (if not yet run) and reconnect the `polyclave` MCP server so the lead picks up `close_ticket` and long-polling `wait_runs`.
   - Smoke-test the rebuilt UI and daemon (`/api/usage`, Ticket close Second Tap, mobile `#notice`, and host-author Worker commits).
   - Delete the merged remote `origin/dot/batch7` branch and local stage branches when ready.
2. **Plan Batch 8 from open items in `PLAN-ISSUES.md`:**
   - `[direction, open]` Polyclave Runs are invisible in the vendors' own apps
   - `[direction, open]` Polyclave's own development bypasses the Hub and the PR Gate
   - `[detail, open]` Workers cannot run the full gates, so the lead runs them by hand
   - `[detail, open]` Ticket `allowed_paths` are copied by hand and go wrong
   - `[detail, open]` Splitting Tasks and ordering parallel work are done by hand

## Models (user, 2026-12-02; all models default to `medium` effort unless the user specifies otherwise)

- Workers: `codex` / `gpt-6.1-terra` / effort `medium` (run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before committing).
- Reviewers: `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id). If a vendor hits its quota, stop and ask the user.

Ask the user before dispatching.
