# Active · Stage 0 trusted baseline · 2026-12-22

The user ended the design review and resumed development on 2026-12-22. **Only stage 0 is authorized.** Follow the [stage 0 work list](docs/superpowers/plans/2026-12-22-stage0-trusted-baseline.md) and the [roadmap](docs/superpowers/plans/v5/58-roadmap.md). When stage 0 is finished, report and stop. Stage 1 needs the user's confirmation.

**Stage 0 is finished (2026-12-23 UTC).** See the [report](docs/handoff/stage0-report-2026-12-22.md). No job is active. Wait for the user.

Claude is the planner, development manager and merge reviewer. Record: [HANDOFF.md](HANDOFF.md), [REVIEWER.md](REVIEWER.md). Decisions: [D11](docs/superpowers/specs/v5/11-decisions.md).

## Models (user, 2026-12-22)

- Worker: `claude` / `claude-sonnet-5-6`, effort `medium` as the user set it.
- Independent review: `agy` / `gemini-helium-high`, effort `high`, `review_only=true`.
- The AGY account had about 5% of its weekly quota left. When it is exhausted, pause reviews and tell the user, who switches the account. Never switch vendor, model or account without the user.

## Rules in force

- Order: real build cache reclaim, maintenance effect, notification recovery, CI time. Then the rest of the work list. Small jobs that merge on their own.
- Code is written by Polyclave Runs. Independent review, exact-head CI on macOS and Windows, privacy scan and merge gates stay unchanged.
- The lead checks progress every 20 minutes and decides ordinary rework, dispatch, CI reruns and raises of the Run budget (user, 2026-12-22). It records each raise and its reason in HANDOFF.md.
- Historical caches: list and ownership check only. Deletion needs separate approval from the user.
- CI and test-time numbers are trial targets, never a reason to remove tests.
- Do not build on parts that are about to be replaced. Reopen the design only for a major architecture problem.
- Never use RunPod by any means.

Previous work lists remain available with `git show 886b9c8:NEXT.md`. They carry no current authorization.
