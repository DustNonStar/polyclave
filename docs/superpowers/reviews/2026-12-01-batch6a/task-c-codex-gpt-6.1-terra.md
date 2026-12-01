# Task C review — d2f25b0

Verdict: **REVISE**

## High

1. **JSON escaping bypasses credential redaction.** `bins/polyclaved/src/lead_http.rs:28-36` replaces the literal credential in the raw response before parsing JSON. A response containing the token with even one character represented as a JSON Unicode escape does not match; parsing decodes it and `bins/polyclaved/src/lead_mcp.rs:187-189` serializes the resulting value into MCP output with the token intact. Scrub decoded values recursively as well as raw error text, and test escaped tokens in successful responses and errors.

2. **Ticket creation can interrupt an unrelated Hub turn and run the basis as a new turn.** `bins/polyclaved/src/lead_mcp_tools.rs:339-352` enqueues a real Hub message, whose handler kicks the Hub (`bins/polyclaved/src/hub_api/http.rs:459-465`), then blindly cancels whichever turn is active. If a pre-existing turn is active it is cancelled, while the queued basis message can subsequently start; if the new turn has not registered yet, cancel returns 409 and is ignored. Use a dedicated non-dispatching basis operation or a synchronized safe protocol; exercise an already-busy Hub and the enqueue/cancel race against the actual router.

## Medium

1. **Malformed chunk framing can panic the server.** `bins/polyclaved/src/lead_http.rs:122-132` adds 2 to an untrusted parsed `usize` without checked arithmetic. A chunk size of `ffffffffffffffff` on a 64-bit target overflows, then either panics on addition or reaches an out-of-bounds slice. It also skips two bytes without checking CRLF and accepts a zero chunk without its terminating framing. Reject malformed and overflowing chunks without panicking.

2. **HTTP framing and timeout semantics are incomplete.** `bins/polyclaved/src/lead_http.rs:70-74,85-104` reads until connection close, ignores Content-Length, and accepts any status line whose second whitespace-separated field parses as a number. A peer that sends a complete Content-Length response but keeps the connection open causes a 30-second timeout; a truncated body that happens to be valid JSON is accepted. Conflicting lengths, invalid status versions, and malformed headers are not rejected. Read and validate HTTP framing and bound response size; add malformed, truncated, keep-alive, and chunked tests.

3. **The stdio server cannot process requests or cancellation during a wait.** `bins/polyclaved/src/lead_mcp.rs:133-147` handles each call synchronously, and `bins/polyclaved/src/lead_mcp_tools.rs:459-495` blocks for up to an hour. A ping, another tool call, or cancellation notification behind `wait_runs` cannot be processed until it completes. Each sequential HTTP call has a 30-second timeout and the deadline is checked only after a full sweep, so `timeout_secs` can be exceeded by many minutes for a large list or slow daemon. Make waiting interruptible and enforce the deadline during each request and iteration.

4. **Invalid JSON-RPC requests are silently dropped or treated as valid.** `bins/polyclaved/src/lead_mcp.rs:164-166` drops any parsed value without an `id`, including invalid requests such as `{}` or `[]`, instead of returning -32600; it also never validates `jsonrpc`, the method shape, or ID type. A request with a wrong or missing version can execute a mutating tool. Validate the envelope before distinguishing valid notifications; test malformed objects, arrays, IDs, versions, and parameter shapes.

5. **Tests do not use the specified real router or validate request contracts.** `bins/polyclaved/src/lead_mcp_tests.rs:16-80,164-205` implements a permissive mock that ignores request bodies, and only exercises six tool paths. It cannot detect mismatched serialization, actual message dispatch/cancellation, routing, PR gate or resolve contracts. Task C explicitly requires an in-process Axum router. Add real-router integration coverage for the required flow and contract assertions for all 11 tools, including refusal and rotation; retain hostile transport tests separately.

## Low

1. **Path validation permits encoded separators and control characters.** `bins/polyclaved/src/lead_mcp_tools.rs:511-519` blocks literal separators and whitespace but permits `%2f`, `%2e%2e`, percent escapes, and non-whitespace control characters. Axum decodes path parameters, so this does not establish that the ID received by the route is a safe single segment. Restrict IDs to the actual identifier alphabet or reject percent encoding and control characters; test all four ID fields.

2. **Invalid optional arguments are silently changed.** `bins/polyclaved/src/lead_mcp_tools.rs:363-375,448-457` replaces malformed forbidden actions or acceptance criteria with empty arrays and invalid timeout values with defaults or clamps. In particular, silently removing forbidden actions changes the requested mandate. Validate types and limits before posting the basis message, and return a clear error rather than altering the requested scope.

## Nits

- `bins/polyclaved/src/lead_mcp_tools.rs:162-175,265-270` exposes only some fields accepted by `RunPrGateBody` (`bins/polyclaved/src/hub_api/http.rs:1022-1031`), so callers cannot supply branch, head SHA, title, body, or risk override through this tool. Clarify whether that restriction is intentional.

## Scope and checks

Reviewed the five requested files at `d2f25b0` against the routes and Task C plan. `http_json_call` connects directly to IPv4 127.0.0.1 regardless of URL host, and the URL parser accepts only localhost or 127.0.0.1; no remote token destination was identified. Credentials are reread for each HTTP call. The listed endpoint paths and basic request field names match the corresponding route handlers; the limitations above affect their behavior. The review is static; no native CI, live daemon, or external MCP client was run. The existing tests use a fake TCP server, not a real Axum router.
