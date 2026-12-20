# m02-host-grants · Verify the host tool surface for Hub and Manager

[D03](../specs/v5/03-tools.md). At ad45a49 a boolean maps every non-Hub caller to Manager, and CLI grants and host declarations are compared only by a test using sets. Enforce exact role and inventory checks for the Polyclave host service. This covers only that service. Vendor built-ins, user/project MCP discovery and actual post-launch verification of external CLIs remain open. Do not disable working vendors based on this partial inventory.

## Dispatch

One Ticket, four Runs from the main commit containing this plan. Allowed paths only: bins/polyclaved/src/hub_api.rs, bins/polyclaved/src/hub_api/tools.rs, bins/polyclaved/src/hub_api/http.rs, bins/polyclaved/src/hub_api/host_grants.rs (new, tests may live here). Two chained agy / gemini-helium-high / high Workers. Early check after Task 1. Send final SHA immediately for parallel host checks. One independent dsh / deepseek-official/deepseek-flash / max review_only on the entire diff. One reserve for necessary fixes. Apply AGENTS.md Review cadence. Targeted locked tests and fmt per Task, scan from job base. No reviewer workspace suite. Optional probes bounded to 120 seconds, defer unsafe-to-bound probes. Name any changed main tests and reason per rule 4. No dependencies or changes to grants, protocol, docs, login, personal configuration or services. No push, merge or polling. Never call RunPod or GitHub MCP tools in any test, probe or check. Synthetic local fixtures only. Stop only processes started by the test.

## Task 1 · Check the role and host catalog

Commit: fix(daemon): validate Hub and Manager host tool grants before dispatch

Use a shared checked role representation accepting only exact hub and manager. Compare host tool_list declarations to HUB_TOOLS plus CENTRAL_TOOLS for Hub, HUB_TOOLS alone for Manager. Reject duplicates, empty or malformed names, extras and missing entries before exposing any tools. Preserve existing schemas, privileges and caller scope. Use the checked grant in both call_tool and tool, avoiding repeated construction of JSON schemas in the per-call path. Cache only immutable static declarations if useful, never caller authorization. Exercise an unknown role through production dispatch with a synthetic caller and a harmless local read that would otherwise succeed. Test corrupt catalogs and valid role parity. Do not conflate a matching name on another service with a host grant.

## Task 2 · Align the advertised surfaces

Commit: fix(daemon): check host grants before Hub API requests and MCP listing

Apply the same checked grant when producing the real HTTP MCP tools/list response and before api_turn sends its first HubRequest. Fail closed on invalid role or catalog without exposing credentials, sending a task, invoking tools or fabricating an empty successful response. Preserve existing transport, revocation, turn cleanup and valid Manager and Hub behavior. Test through actual authenticated local router and a recording fake API provider. Include Manager exclusion of central actions and a negative case proving zero provider calls on invalid scope. Reuse existing fixtures, no live external calls. Check startup and per-call costs with deterministic tests, no model round trips.

Report base, Run IDs, exact head, red/green commands, evidence limits and cleanup in a concise fenced HANDOFF block headed "## m02-host-grants — Hub and Manager host tool grants" with ready for merge review: lead/m02-host-grants @ <sha>.
