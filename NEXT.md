# Paused · Stage 2 complete, awaiting user confirmation before Stage 3 · 2026-12-23 UTC

Stage 2 (`autonomous stage progression`) code, rework wave (R1–R6, closing all P0/P1 blockers from `r72321411` and `r37a8e3d3`), targeted incremental re-review (`r249d3ef2`, `VERDICT: APPROVE WITH NITS`), live daemon rebuild/sign/restart (`aefeb0e9`, PID `91137`, port `4310`), live F16 checks, and the Stage 2 D15 lessons retrospective (`14e5c596`) are complete on `main`. **Stop here and wait for explicit user confirmation before entering Stage 3.**

External lead: AGY Neon (`gemini-4-neon-medium`, `external_hub`, epoch 4). Protected design branch `wip/stage2-design-freeze` (`74e8b0c1`, 21 Codex design docs) remains separate and untouched. Record: [HANDOFF.md](HANDOFF.md). Decisions: [D11](docs/superpowers/specs/v5/11-decisions.md).

## Carryover Obligations & Open Gaps Entering Stage 3

1. **F15 — Five consecutive real development tickets delivered via `JobBranch` without manual merge**: Remains **`0/5`** (`EvidenceGap`). Real attempt `g39c25c2d` escalated cleanly on `pr_gate.rs:3245` high-risk 2-seat heterogeneity while Codex `review_only=true` is offline. Required before enabling unsupervised autonomous progression; never use fake tickets.
2. **Stage 1 Carryover 2 (`verify_stage_combination()`, `requires_full_gate_on_combined_sha`, `StructuredFailureReceipt`)**: **Closed as `Integrated`** by R1 (`a4533def`, real Run mirror materialization + full registered `project_checks` enforcement + observer receipt updates) and R6 (`aefeb0e9`, stale-request guard), superseding the premature S2-A closure note.
3. **Engine-Ready Stage 2 modules to wire in Stage 3**: `run_telemetry.rs` (attach to real Run lifecycle + persistence), `collect_stage_report_from_store`, `StageReviewPlan::blind_initial_view()`, `DurableAlert`, lazy 6h archive / 15m compaction, and UI digest submission for F10.
4. **Infrastructure tech debt**: Diagnose Codex `review_only=true` sandbox connection error (`rd1545827`, `r0ae1b474`, `r2311fb75`) without weakening sandbox isolation, and separate infra/transport failures from model output correction loops.
5. **Stage 3 experiment candidate**: Controlled quota-efficiency comparison between interactive Claude Code CLI and Polyclave non-interactive `sdk-cli` (`claude -p`) per `anthropics/claude-code#97074` (same task, model, effort; comparing tokens, cache, 5h/weekly quota windows, and qualified delivery cost; no fixed 1.8x multiplier assumed).

## Models (user, 2026-12-23)

- **Hub / External Lead**: `agy` / `gemini-4-neon-medium`, effort `medium`.
- **Worker**: `claude` / `claude-opus-5-6` (`medium`) first; switch automatically to `codex` / `gpt-6.3-astra` (`medium`) when Claude's 5-hour quota is exhausted, and switch back when reset.
- **Independent Task Reviewer**: `agy` / `gemini-4-neon-medium`, effort `medium`, `review_only=true`. Every review also checks simplicity, production call-chain reachability, and real-vs-simulated evidence boundaries ([reviewer notes](docs/lessons/reviewer.md)).
- **Independent Stage Reviewer (D28 §8)**: `codex` / `gpt-6.3-astra`, effort `medium`, fresh read-only session (heterogeneous relative to Hub; blind initial verdict before Hub summary; fallback to authorized heterogeneous model if Codex `review_only` infra fault persists).
- Record per Run: model, actual consumption/duration, rework, review findings, and failure causes.

## Rules in force

- **PAUSED**: Do not dispatch Stage 3 work until the user confirms direction, design freeze merge (`wip/stage2-design-freeze`), and Stage 3 entry.
- Code is written by Polyclave Runs. Independent review, exact-head CI on macOS and Windows, privacy scan, and merge gates stay unchanged; local Run concurrency cap is `3`.
- End every stage with the fixed sequence: independent stage review (D28 §8) -> necessary rework -> stage retrospective & `docs/LESSONS.md` / `docs/lessons/` update (D15) -> final stage report -> **stop**.
- Never use RunPod by any means. Use GitHub MCP only for assigned work in `DustNonStar/polyclave`. Read only unless the role and job both authorize the specific write under `AGENTS.md`. No live writes in tests or probes.
