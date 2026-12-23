# Active · Stage 1 single-repository delivery · 2026-12-23 UTC

The user accepted the [stage 0 report](docs/handoff/stage0-report-2026-12-22.md) and started stage 1 on 2026-12-22 (local date), beginning with the trial that wakes the external lead. **Only stage 1 is authorized.** Follow the [stage 1 work list](docs/superpowers/plans/2026-12-23-stage1-single-repo-delivery.md) and the [roadmap](docs/superpowers/plans/v5/58-roadmap.md). When stage 1 is finished, report and stop. Stage 2 needs the user's confirmation.

**Paused since 2026-12-23** after job C, until the user starts the new lead. The external lead moves from Claude to AGY Neon (`gemini-4-neon-medium`). It starts with the [lead handover](docs/handoff/lead-handover-2026-12-23.md). No model holds a merge reviewer role any more: the Reviewer Run judges the code, and the lead merges with the checklist in the handover until the host can do it. Record: [HANDOFF.md](HANDOFF.md). Decisions: [D11](docs/superpowers/specs/v5/11-decisions.md).

## Models (user, 2026-12-22, on trial)

- Worker, two on trial: `codex` / `gpt-6.3-astra` and `claude` / `claude-opus-5-6`, both effort `medium`. Use Opus first, and Astra when the 5-hour Claude quota is used up (this switch is approved). Record per Run: result, rework, findings of the review, time.
- Independent review, on trial: `agy` / `gemini-4-neon-medium`, effort `medium`, `review_only=true`. Every review also covers simplicity, see the [reviewer notes](docs/lessons/reviewer.md).
- Before: Worker `claude` / `claude-sonnet-5-6` medium, review `agy` / `gemini-helium-high` high.
- When a quota is exhausted, pause that role and tell the user. Never switch vendor, model or account without the user.

## Rules in force

- Order: the work list. Small jobs that merge on their own.
- Code is written by Polyclave Runs. Independent review, exact-head CI on macOS and Windows, privacy scan and merge gates stay unchanged.
- The lead is woken by background waiters and decides ordinary rework, dispatch, CI reruns, small trial Runs and raises of the Run budget (user, 2026-12-22). It records each raise and its reason in HANDOFF.md.
- Build caches stay until the disk is low, then one cleanup with the approval of the user. Other deletions need a separate approval too.
- CI and test-time numbers are trial targets, never a reason to remove tests.
- Do not build on parts that are about to be replaced. Reopen the design only for a major architecture problem.
- Never use RunPod by any means.

Previous work lists remain available with `git show 886b9c8:NEXT.md`. They carry no current authorization.
