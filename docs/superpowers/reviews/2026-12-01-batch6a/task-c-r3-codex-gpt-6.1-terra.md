# Task C round-3 review — cec0980

Verdict: **REVISE**

## High

None found.

## Medium

1. **A wait still blocks the entire MCP connection and cannot be cancelled.** `bins/polyclaved/src/lead_mcp.rs:133-147,259` handles each request synchronously before reading the next line; `lead_mcp_tools.rs:496-563` may poll or sleep for up to an hour. A client sending another request or cancellation notification while `wait_runs` is active cannot have it processed until the wait finishes. The absolute socket deadline fixes the trickling-peer overrun, but does not fix the interruptibility and subsequent-request portion of round-2 Medium 1. Run waits independently of the read loop and handle cancellation, with a test sending a second request and cancellation during a pending wait.

2. **The real-router test does not establish the required live-turn or end-to-end contracts.** `lead_mcp_tests.rs:429-435` inserts and authorizes a claim directly in the store; no Hub provider or live turn is running. The checks at lines 481-492 only count running rows and do not verify that no extra message was queued or that a real turn remains uncancelled. The real router is only used for list, create, extend and 401 (lines 461-530): Task C explicitly requires dispatch, wait and credential rotation across calls against that router. Those paths are exercised only against the fake TCP server. Exercise an actually running controlled Hub turn, assert its identity and queue state, and cover the plan's router flow and rotation without external vendors.

3. **`review_mode` enum violations still reach HTTP.** `lead_mcp_tools.rs:331-333` accepts any nonempty string and advertises a plain string at lines 169-175, while the route expects `ReviewMode` (`crates/polyclave-proto/src/dto.rs:43-47`). For example `review_mode: "bogus"` makes a POST rather than failing locally, contrary to round-2 Medium 3's enum validation requirement. Advertise and validate the actual supported values and include this case in the zero-HTTP assertion.

4. **A per-request timeout prematurely ends longer waits.** `lead_mcp_tools.rs:508-521` caps each poll at 30 seconds but treats every `TimedOut` as expiration of the entire wait. With the default 300-second wait, a single stalled poll at second 30 returns `completed: false` even though 270 seconds remain; the requested timeout has not elapsed. Distinguish a poll deadline from the overall deadline and retry or report an actual request error as appropriate; test a poll timeout with time left on the overall budget.

5. **Trailer syntax validation still accepts malformed fields.** `lead_http.rs:337-352,459` trims whitespace from a field name and never validates field-value control characters. Consequently `Name : value` and `Name: value\x01` are accepted as trailers despite invalid HTTP field syntax. Reject whitespace before the colon and prohibited control bytes in values, and add malformed-trailer tests.

## Low

None found.

## Nits

None found.

## Round-2 disposition

- Medium 1: absolute deadlines now span connect, writes and reads; timeout returns a partial result, and a trickling-peer regression test exists. Interruptibility and the separate poll timeout remain as above.
- Medium 2: the in-process router, 401 refusal, fake-server rotation, invalid-argument call count, trickling peer, and framing tests were added. Live-turn and required real-router flow coverage remain incomplete as above.
- Medium 3: most specified optional fields now reject null and invalid types or enums before HTTP; `review_mode` remains unvalidated as above.
- Medium 4: structured `params` is checked before notification classification, returning -32600 for scalar or null parameters.
- Medium 5: Transfer-Encoding accepts only a single exact `chunked` coding, and trailer bytes are bounded; trailer syntax is still incomplete as above.
- Low 1: per-position latest results are retained and unpolled IDs are represented as unknown on timeout.
- The earlier restricted PR-gate interface is now described as intentional in its tool description.

## Checks and limits

Reviewed the exact commit, round-2 review and Task C plan statically. `cargo test --locked -p polyclaved lead_mcp -- --nocapture`: 3 passed, 2 failed in this sandbox. The mock test could not bind loopback (`Operation not permitted`); the real-router test stopped earlier because `TurnRunner::new` returned `Invalid("boot identity unavailable")`. Thus the network and real-router assertions were not verified here. No native CI, real daemon or external MCP client was run. No code, test or config files were changed.
