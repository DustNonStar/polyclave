# Task C round-4 review — 4fb8362

Verdict: **REVISE**

## High

None found.

## Medium

1. **Cancellation cannot interrupt a stalled HTTP poll.** `bins/polyclaved/src/lead_mcp_tools.rs:541-564` checks the cancellation flag before calling the synchronous HTTP request, but does not pass it into that request. A daemon that accepts a connection and stalls can delay the cancellation response for the 30-second per-poll timeout (`lead_http.rs:9`), or the remaining overall deadline if shorter. If that poll returns a settled Run after cancellation, `all_settled` can return success without another cancellation check (`lead_mcp_tools.rs:565-613`). The concurrent test uses a promptly responding daemon, so it does not cover either case. Make an in-flight poll interruptible, check cancellation before reporting success, and test cancellation while a controlled server is holding a poll open.

2. **The real-router test still does not exercise the required live-turn and dispatch flow.** `bins/polyclaved/src/lead_mcp_tests.rs:572-578` directly claims and authorizes a store row; there is no controlled Hub provider executing a live turn whose cancellation could be observed. Lines 601-625 insert an already failed Run directly, and lines 655-659 never call `dispatch_run`. The test now checks the exact stored turn status and zero queued messages, and exercises get/wait and restoration, but it cannot establish that ticket creation leaves an actual running provider untouched or that dispatch and subsequent wait work through the real router. The credential changes also occur across separate `run_rpc` sessions (lines 704-750), rather than across calls in one stdio session as Task C requires. Add a controlled live turn and a real-router dispatch-to-wait flow, and rotate credentials during one open stdio session.

## Low

None found.

## Nits

None found.

## Round-3 disposition

- Medium 1: the read loop now spawns waits, handles cancellation notifications and can answer concurrent ping; the new test covers a responsive poll. In-flight cancellation remains incomplete as described above.
- Medium 2: real mirror, exact stored turn identity/status, queue count, list/create/list/get/wait/extend, 401 redaction and restored authentication are covered in the added test. Live execution, dispatch and same-session rotation remain open as above.
- Medium 3: `review_mode` advertises and validates the four `ReviewMode` values before HTTP; the invalid-argument request count includes `bogus`.
- Medium 4: the per-poll timeout is distinguished from the overall deadline and the retry test uses a shorter injected poll timeout.
- Medium 5: header and trailer names share tchar validation; prohibited value controls are rejected, with parser tests for malformed fields.

## Checks and limits

Reviewed commit `4fb8362`, the round-3 review and Task C plan. `cargo test --locked -p polyclaved lead_mcp -- --nocapture`: 3 passed, 2 failed in this sandbox. The mock test could not bind loopback (`Operation not permitted`); the real-router test stopped at `TurnRunner::new` with `Invalid("boot identity unavailable")`. Therefore the network-backed tests and their new assertions were not executed here. The parser and stdio protocol tests passed. Native CI and a real external MCP client were not run. No code, test or config files were changed.
