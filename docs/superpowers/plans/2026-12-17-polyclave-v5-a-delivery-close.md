# A-class follow-up · `a-delivery-close`: atomic settlement, ticket close and delivered state

**Why (user, 2026-12-17).** A-class follow-up group 2 from `docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md`: "优先修复与验收" item 2, "哪些变化发生在合并之后", and rows R57, R58, S2-C19, R56 in "交付、清理与存储". Tracking keys and acceptance come from `docs/superpowers/plans/v5/57-tracks.csv` and `57-members.csv`.

**Starting point.** main `8a6a72b`. The integration merge `7dcdfac` left `checkpoint_delivery` in `crates/polyclave-store/src/stage2/settlement.rs` with only test callers. `crates/polyclave-hub/src/pr_gate.rs` ~6414–6425 (remote merge) and `crates/polyclave-hub/src/scm_observer.rs` ~541–566 write the terminal state and the settlement log separately. Ticket close (`crates/polyclave-store/src/hub.rs` ~1008–1081, `bins/polyclaved/src/hub_api.rs` ~1233–1262, 1338) does not check actual delivered members and the designated-merger exception the same way the automatic chain does (`crates/polyclave-store/src/stage2.rs` ~2134–2160). A local-only publish shows as "merged" in the UI (`apps/polyclave-app/ui/src/views/inspector.ts` ~483–514; `pr_gate.rs` ~6308–6343, 6385–6412; `stage2.rs` ~2317–2322). Remote JobBranch is not yet open and is out of scope.

## Dispatch

New Ticket, budget 5 Runs (three Workers, one review, one fix). Workers `agy` / `gemini-4-hydrogen-medium` / medium. Review `mcode` / `MiniMax-M4` (set explicitly; mcode "default" is M3.1-Flash), `reasoning_effort: high`, `review_only`. Branch `lead/a-delivery-close` from main `8a6a72b`. Worker sandboxes cannot run cargo: the host gate runs fmt and checks; send the early check line after Task 1; post the ready line when macOS and Windows CI are green. Every commit carries the Gemini co-author line from AGENTS.md rule 6.

### Task 1 · R57 — atomic settlement and idempotent recovery

Commit: `fix(hub): make gate settlement and recovery atomic and idempotent`

Allowed paths: `crates/polyclave-store/src/stage2/settlement.rs`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/src/lib.rs`, `crates/polyclave-store/tests/store.rs`, `crates/polyclave-hub/src/settlement.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/scm_observer.rs`, `crates/polyclave-hub/src/pr_gate/tests.rs`, `crates/polyclave-core/src/mirror.rs`, `crates/polyclave-core/src/runs.rs`, `bins/polyclaved/src/hub_api.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Put the real landed proof and the pending settlement in one transaction: give `checkpoint_delivery` a production caller on the hosted merge paths (`pr_gate.rs` remote merge and `scm_observer.rs` observation) instead of writing the terminal state and settlement log separately.
2. Freeze the original approver identity and candidate, also on the local fast-forward recovery path (`begin_local_job_merge` / `reconcile_local`). Keep both sides' receipts, approval and exception evidence; do not just revert to one original branch.
3. Interrupted recovery must redo only missing steps and never merge again. Preserve merger anomaly/exceptions and existing approval records.

**Acceptance through the real path.** At least one test drives a gate from approval to settlement through a production entry (not the store function alone) with an interruption between landing and settlement, and shows recovery completes once without a second merge. Add a test for freezing the original approver identity and candidate on the local fast-forward recovery path. Both must fail on main `8a6a72b`. Name every existing test changed in the commit body with the reason.

### Task 2 · R58 + S2-C19 — ticket close checks delivered members and merger exception

Commit: `fix(hub): unify ticket close with delivered members and merger exceptions`

Allowed paths: `crates/polyclave-store/src/hub.rs`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/tests/store.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, the hub_api test modules, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Ticket close (`store/src/hub.rs` ~1008–1081, `hub_api.rs` ~1233–1262, 1338) must check the actual delivered members and the designated-merger exception the same way the automatic chain does (`stage2.rs` ~2134–2160).
2. A legal local fast-forward after local rework closes normally; a designated-merger exception cannot be closed through the plain entry. Remote JobBranch is out of scope.

**Acceptance through the real path.** One ticket-close test for each: legal local fast-forward closes; merger exception refused. Each must fail on main `8a6a72b`. Name every existing test changed in the commit body with the reason.

### Task 3 · R56 — show the real local publish state in the UI

Commit: `fix(ui): show local branch publication and integration truthfully`

Allowed paths: `apps/polyclave-app/ui/src/views/inspector.ts`, `apps/polyclave-app/ui/src/i18n.ts`, `apps/polyclave-app/ui/src/state/store.ts`, `apps/polyclave-app/ui/tests/**`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-proto/src/dto.rs`, `bins/polyclaved/src/hub_api.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. A local-only publish shows as "merged" in the UI (`inspector.ts` ~483–514; `pr_gate.rs` ~6308–6343, 6385–6412; `stage2.rs` ~2317–2322). Show the real state: publication is not integration; a local merge is integration; preserve manual acceptance.
2. UI item: add a browser test of the real interaction; hand check at 1440 and 375.

**Acceptance.** A browser test shows a local-only publish is not reported as merged and a real local integration is; the test fails on main `8a6a72b`. No UI assertions weakened.

### Not in this job

Remote JobBranch; other A-class groups; the merge reviewer's hand check at 1440 and 375 is reported with the ready line.
