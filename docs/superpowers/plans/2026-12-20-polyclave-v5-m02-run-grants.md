# m02-run-grants · Validate Run-side host tools

[D03](../specs/v5/03-tools.md). At 9219189 active() can select a turn without a Run and a boolean fallback treats any mode other than consult as writable for catalog construction. Calls without an Attempt already reject inside call(). Do not claim an observed unauthorized write. Separate the worker endpoint from Hub and Manager and check the actual Polyclave host inventory against the intended role before exposing or executing tools. Vendor-internal tools and external discovery still require separate verification.

## Dispatch

One Ticket from main containing this plan, four Runs. Paths only crates/polyclave-adapters/src/mcp.rs, crates/polyclave-adapters/src/mcp/grants.rs (optional new module) and crates/polyclave-adapters/tests/mcp.rs. Two chained agy / gemini-helium-high / high Workers, early check then continue. Send final code SHA immediately for parallel host validation. Independent dsh / deepseek-official/deepseek-flash / max review_only on both tasks. One reserve. No substitutions. Follow AGENTS.md review cadence. Targeted locked tests and fmt per Task, cumulative privacy scan from job base. Reviewer limited to relevant bounded checks (120s per optional probe), no reviewer workspace suite. Never call RunPod or GitHub MCP tools in any test, probe or check. Synthetic local fixtures only. No live vendor launches outside Runs, login access, new dependencies, service changes, pushes, merge or polling. Stop only your own test processes.

## Task 1 · Scope

Commit: fix(adapters): require a valid Run scope at the Worker MCP endpoint

Resolve the exact supported Run mode and current attempt before initialization, listing or calling. Reject Hub, Manager, missing or mismatched Run/Attempt and unknown modes at this endpoint. Preserve existing session, host, revocation, generation and status checks, redaction and valid start, correction, retry, worker_chat and consult behavior. Check real callers before tightening. Preserve the existing empty nested review consult policy. Use the authenticated production router with synthetic ledger fixtures to show a pre-fix listing from a live wrong-role turn, then rejection, no effects, and positive controls. No new schema.

## Task 2 · Catalog

Commit: fix(adapters): verify the Worker MCP catalog against the active grant

Use one validated grant for listing and dispatch, checked against explicit expectations for ordinary, staging-capable, review-only and consult roles. Preserve all existing names, descriptions, strict schemas, required report versus SHA, reviewer blindness, vendor staging restrictions and public helper compatibility. Fail closed on missing, extra, duplicate or malformed names and inconsistent role capabilities. Cache only immutable catalog data. Recheck live caller rights per request. Test drift deterministically plus actual list and direct calls, including after revocation. Keep code and fixtures concise, reuse existing tests. No new model calls. Name changed main tests and reasons in commit bodies, no weakening.

Report exact head, base, Run IDs, evidence and gaps, cleanup in a concise fenced HANDOFF report headed "## m02-run-grants — Worker and Reviewer host tool grants" and ready for merge review: lead/m02-run-grants @ <sha>.
