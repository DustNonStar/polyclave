# Active · Stage 2 autonomous stage progression · 2026-12-23 UTC

The user accepted Stage 1's code deliverables with two carryover integration obligations (see below), approved the 11-doc stage-review/retrospective design update (`60035002`) and Stage 1 lessons retrospective (`22f5373f`), authorized rebuilding and restarting `polyclaved` (`22f5373f`, running as `local.polyclave.stage2.22f5373f`), and **authorized autonomous progression through Stage 2 completion**. Follow the [stage 2 work list](docs/superpowers/plans/2026-12-23-stage2-autonomous-progression.md) and the [roadmap](docs/superpowers/plans/v5/58-roadmap.md). When Stage 2 is finished, run the independent stage review (D28 §8), complete the Stage 2 retrospective (D15), generate the full Stage 2 report, and **stop** for user confirmation before Stage 3.

External lead: AGY Neon (`gemini-4-neon-medium`, `external_hub`, epoch 4). No model holds a merge reviewer role: the independent Reviewer Run judges each job, and the lead merges strictly per the [lead handover](docs/handoff/lead-handover-2026-12-23.md) checklist while migrating toward Polyclave's own host delivery (`JobBranch`) where ready. Record: [HANDOFF.md](HANDOFF.md). Decisions: [D11](docs/superpowers/specs/v5/11-decisions.md).

## Stage 1 Carryover Obligations (remain open until live-verified)

1. **Five consecutive real development tickets delivered via `JobBranch` without manual merge**: Stage 1 Job L (`ab058924`) seeded Worker/Reviewer ledger rows and live `polyclave.sqlite` has 0 `job_branch` gates. Verify using real Stage 2 development tickets (no throwaway fake tasks).
2. **Production wiring of `verify_stage_combination()`, `requires_full_gate_on_combined_sha`, and `StructuredFailureReceipt`**: Closed in Job S2-A.

## Models (user, 2026-12-23)

- **Hub / External Lead**: `agy` / `gemini-4-neon-medium`, effort `medium`.
- **Worker**: `claude` / `claude-opus-5-6` (`medium`) first; switch automatically to `codex` / `gpt-6.3-astra` (`medium`) when Claude's 5-hour quota is exhausted, and switch back when reset.
- **Independent Task Reviewer**: `agy` / `gemini-4-neon-medium`, effort `medium`, `review_only=true`. Every review also checks simplicity, production call-chain reachability, and real-vs-simulated evidence boundaries ([reviewer notes](docs/lessons/reviewer.md)).
- **Independent Stage Reviewer (D28 §8)**: `codex` / `gpt-6.3-astra`, effort `medium`, fresh read-only session (heterogeneous relative to Hub; blind initial verdict before Hub summary).
- Record per Run: model, actual consumption/duration, rework, review findings, and failure causes.

## Rules in force

- Order: the Stage 2 work list. Small jobs that merge on their own; local Run concurrency cap is `3`.
- Code is written by Polyclave Runs. Independent review, exact-head CI on macOS and Windows, privacy scan, and merge gates stay unchanged.
- End every stage with the fixed sequence: independent stage review (D28 §8) -> necessary rework -> stage retrospective & `docs/LESSONS.md` / `docs/lessons/` update (D15) -> final stage report -> **stop**.
- Ordinary technical decisions, rework, CI reruns, and Run budget raises are handled by the lead and recorded in `HANDOFF.md`; direction changes, permission expansion, destructive actions, or out-of-budget work require user approval.
- Never use RunPod by any means. Use GitHub MCP only for assigned work in `DustNonStar/polyclave`. Read only unless the role and job both authorize the specific write under `AGENTS.md`. No live writes in tests or probes.
