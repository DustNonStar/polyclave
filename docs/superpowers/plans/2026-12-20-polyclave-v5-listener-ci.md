# m02-host-grants · macOS CI blocker

Linked repair only on the existing lead/m02-host-grants branch. Keep tf5e271a8 open. Its scope excludes core, so use a separate repair Ticket with three Runs (one Worker, independent review and a reserve). Scope only crates/polyclave-core/tests/stall_watch.rs. Follow AGENTS.md review cadence. Never call RunPod or GitHub MCP tools in any test, probe or check. No live vendor checks or login access. Synthetic fixtures only. Stop only processes you started.

## Task 1 · Establish the failing phase and fix the fixture if demonstrated

Commit: test(core): stabilize macOS idle listener completion through TurnRunner

CI 50584987482 attempts 2 and 3 on fb1ffbf failed idle_macos_tcp_listener_survives_beyond_limit_via_turn_runner at stall_watch.rs:1329. Readiness, survival check and stop reply succeeded, join timed out after 15 seconds. Local host passed. First attempt failed separately in UI, then UI passed. No further blind retries.

Trace the fixture through TurnRunner, correction launches, FIFOs, child exit and persisted evidence. Establish cause with deterministic synthetic evidence where possible. Check whether re-entry can wait forever on a one-use gate. Preserve real supervision, listener beyond threshold, stop reply, successful exit, no false stop and all assertions. Do not raise deadlines, sleep, skip, weaken, serialize the suite or alter production. Name the changed main test and reason in commit body. If unproven, provide bounded, non-sensitive phase diagnostics on failure and explicitly report residual uncertainty. If a product defect needs other paths, report evidence and stop. Run focused locked stall_watch tests, fmt and scan from job base. Record sandbox limits. No CI, push or merge.

## Task 2 · Independent verification

Send final SHA for parallel host checks. Independent dsh Flash max review_only checks the repair range and interactions with the original candidate, preserves the previous grant review, verifies no weakened tests or ungrounded claims. Bounded targeted checks only. Return separate fenced report headed "### Listener CI repair" with full SHA, IDs, evidence and remaining limitations. Astra will fast-forward the existing branch and revalidate both platforms before either Ticket settles.

## Superseding scope after ra674e7a2 · 2026-12-20

The fixture-only mandate cannot change. Supersede te6231f0d (one failed Run, no published result) with one linked repair Ticket, limit 4, only crates/polyclave-core/src/stall.rs and crates/polyclave-core/tests/stall_watch.rs. Keep tf5e271a8 open. Same restrictions and models. Two chained Workers, full independent repair review and one reserve.

1. fix(core): require continuous stop eligibility after listener protection

   In stall.rs retain a deterministic synthetic poll regression. Listening and its protected ancestors must not accrue stop time. After the listener closes or disappears, any newly eligible target needs its own full continuous eligible interval before stop or warning. Cover transitions before and after threshold, including an unrelated continuously eligible sibling. Merely clearing the window when selection returns None after threshold misses early transitions and mixed chains. Keep CPU, progress, network, identity, shutdown and once-only conditions. No extra OS probes, model calls, sleeps or increased deadlines. Check both false-stop prevention and eventual stop of genuine stalls.

2. test(core): stabilize macOS idle listener completion through TurnRunner

   Apply the original fixture task above on Task 1. Reuse permitted diff evidence from ra674e7a2 if available, do not rely on an unpublished commit. Keep re-entry bounded without masking a failed first turn. No raw logs or user metadata in diagnostics. Preserve every acceptance assertion. The false-stop trace and one-use gate are plausible contributors, not yet proof of the CI root cause. Name changed main tests and reason in commit bodies. Post early and final SHAs. Review both commits against this base. Follow AGENTS.md, cumulative scan from 72f7ba2, concise fenced report.
