# Next job: batch 5 — Hub opens gates by itself, refusals say why, gate hardening, UI follow-ups, README refresh

The work list is `docs/superpowers/plans/2026-12-01-polyclave-v5-batch5.md`. P0 batch 4 is closed and live-checked; see the last sections of `HANDOFF.md`.

1. Task 1: the Hub's `run_pr_gate` tool accepts just a Run id; ticket and gate refusals carry their cause.
2. Task 2: harden gate state against retries and races (no second merger comment, observer escalations stick, closed PRs while reviewing, per-Run auto-gate lock).
3. Task 3: UI follow-ups (in-place confirm, gate-mode line, refusal texts, settings edge cases, a stronger settings test).
4. Task 4: refresh both READMEs (gate modes, sandboxing, adapter limits, R1 failure path).
5. Task 5: a live check by the lead (the Hub opens a gate itself; designated merger end to end with the user's second account).

Dispatch order:
- Tasks 1 and 2 run in parallel from `main`.
- Task 3 runs after Task 1.
- Task 4 runs last.

Workers: Polyclave Runs (`codex` / `gpt-6.1-terra` / `medium`). Reviewer: `claude` / `claude-sonnet-5-5` / `medium`.
