# Task C round-2 review — c54c8c9

Verdict: **REVISE**

## High

None found.

## Medium

1. **The request timeout is an inactivity timeout, not a deadline; waiting remains blocking.** `bins/polyclaved/src/lead_http.rs:39-40,104-108,122-129` applies the same timeout separately to connect, writes and each socket read, with a minimum of 50 ms. A peer that sends a byte before each read timeout can keep a request alive indefinitely; even without trickling, separate operations can exceed the remaining wait budget. `bins/polyclaved/src/lead_mcp_tools.rs:502-517` therefore does not enforce the `wait_runs` deadline. A read timeout also propagates as a tool error instead of the promised timeout result. `bins/polyclaved/src/lead_mcp.rs:133-147` still handles calls synchronously, so a wait blocks later requests and cancellation. Use an absolute deadline across the entire request and make waiting interruptible; test a slow/trickling peer and subsequent requests.

2. **The required real-router integration and contract coverage is still missing.** `bins/polyclaved/src/lead_mcp_tests.rs:16-80,184-335` uses a fake TCP server and a direct Store test, not the in-process Axum router required by Task C. It never exercises `basis_only` through the real route with a busy Hub, nor the real ticket/dispatch/resolve/PR-gate contracts. The test claiming invalid optional parameter rejection at lines 265-267 and 284-287 calls `list_tickets` with undeclared arguments; `lead_mcp_tools.rs:220-222` ignores them and makes an HTTP request, whose mock 404 happens to produce `isError`. Assert that invalid calls make no HTTP request, and exercise the mandated router flow, rotation and refusal, plus all tool contracts. The new tests also omit escaped-token JSON, overflow and invalid chunk delimiters, keep-alive, deadline and broad ID/type cases.

3. **Optional PR-gate arguments bypass validation.** `bins/polyclaved/src/lead_mcp_tools.rs:273-283` forwards `hub_session_id`, `repo_slug`, `review_mode`, and `reviewers` without checking their declared types or reviewer fields. For example, `reviewers: 123` issues a POST instead of failing before HTTP. Other optional values accept explicit `null` as absent despite schemas specifying non-null types, and `reasoning_effort` accepts arbitrary nonempty strings despite its enum (`lines 442-449`). Validate supplied values against the advertised schema before any HTTP call.

4. **JSON-RPC envelope validation still permits invalid parameter shapes.** `bins/polyclaved/src/lead_mcp.rs:197-220` checks method and ID but never validates `params` before classifying notifications or dispatching other methods. For example, `{"jsonrpc":"2.0","id":1,"method":"ping","params":42}` succeeds, and the corresponding invalid notification is silently dropped. Validate the envelope's structured parameter shape before notification handling and return -32600 for invalid envelopes as requested.

5. **HTTP transfer coding and trailers are not fully validated or bounded.** `bins/polyclaved/src/lead_http.rs:170-173` treats any value containing `chunked` as chunked, including `notchunked` or an invalid coding order; unsupported transfer codings fall through to close-delimited reading. Trailer lines at `lines 298-312` have only a per-line bound, with no aggregate bound or header syntax validation, so arbitrarily many trailers can consume time and malformed trailers are accepted. Parse the coding list exactly, reject unsupported or invalid framing, and apply an aggregate trailer limit and validation.

## Low

1. **A partial timeout sweep discards collected run results.** `bins/polyclaved/src/lead_mcp_tools.rs:499-540` replaces `last_results` only after a complete sweep. If the deadline expires partway through the first sweep, the response contains an empty `runs` array even after some runs were retrieved; in later sweeps it returns stale results. Preserve per-ID latest results and represent IDs not yet retrieved explicitly.

## Nits

- The round-1 PR-gate field exposure question remains: `open_pr_gate` advertises only a subset of the route's optional fields. Clarify whether the restricted interface is intentional.

## Resolved or partially resolved

- The basis request now uses `basis_only: true`, the route skips `hub.kick`, and `hub_record_basis` inserts an unqueued message. Static inspection finds no enqueue/cancel of the active turn in this path; the requested busy-Hub real-router test remains missing.
- IDs interpolated into daemon paths use the ASCII alphanumeric, hyphen and underscore whitelist, including each `wait_runs` ID.
- Successful and non-2xx JSON values are recursively scrubbed, including keys, after parsing; raw text is also scrubbed. Escaped-token behavior lacks regression tests.
- Content-Length reads are exact and bounded, conflicting lengths and chunked plus Content-Length are rejected, and chunk sizes and delimiters are checked. The framing and deadline limitations above remain.
- Invalid versions, method shapes, ID types and non-object top-level values now receive -32600, but parameter envelope validation remains incomplete.

## Checks and limits

Reviewed the exact commit and Task C plan statically. `cargo test --locked -p polyclaved lead_mcp -- --nocapture` ran five tests: four passed; the mock-server test failed at TCP bind with `Operation not permitted` in this sandbox. No native CI, live daemon, browser, or external MCP client was run. No code, test, or config files were changed for this review.
