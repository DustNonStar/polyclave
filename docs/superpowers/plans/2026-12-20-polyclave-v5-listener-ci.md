# m02-host-grants · macOS CI blocker

Linked repair only on the existing lead/m02-host-grants branch. Keep tf5e271a8 open. Its scope excludes core, so use a separate repair Ticket with three Runs (one Worker, independent review and a reserve). Scope only crates/polyclave-core/tests/stall_watch.rs. Follow AGENTS.md review cadence. Never call RunPod or GitHub MCP tools in any test, probe or check. No live vendor checks or login access. Synthetic fixtures only. Stop only processes you started.

## Task 1 · Establish the failing phase and fix the fixture if demonstrated

Commit: test(core): stabilize macOS idle listener completion through TurnRunner

CI 50584987482 attempts 2 and 3 on fb1ffbf failed idle_macos_tcp_listener_survives_beyond_limit_via_turn_runner at stall_watch.rs:1329. Readiness, survival check and stop reply succeeded, join timed out after 15 seconds. Local host passed. First attempt failed separately in UI, then UI passed. No further blind retries.

Trace the fixture through TurnRunner, correction launches, FIFOs, child exit and persisted evidence. Establish cause with deterministic synthetic evidence where possible. Check whether re-entry can wait forever on a one-use gate. Preserve real supervision, listener beyond threshold, stop reply, successful exit, no false stop and all assertions. Do not raise deadlines, sleep, skip, weaken, serialize the suite or alter production. Name the changed main test and reason in commit body. If unproven, provide bounded, non-sensitive phase diagnostics on failure and explicitly report residual uncertainty. If a product defect needs other paths, report evidence and stop. Run focused locked stall_watch tests, fmt and scan from job base. Record sandbox limits. No CI, push or merge.

## Task 2 · Independent verification

Send final SHA for parallel host checks. Independent dsh Flash max review_only checks the repair range and interactions with the original candidate, preserves the previous grant review, verifies no weakened tests or ungrounded claims. Bounded targeted checks only. Return separate fenced report headed "### Listener CI repair" with full SHA, IDs, evidence and remaining limitations. Astra will fast-forward the existing branch and revalidate both platforms before either Ticket settles.
