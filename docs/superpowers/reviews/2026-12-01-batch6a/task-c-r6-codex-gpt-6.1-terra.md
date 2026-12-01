# Task C round-6 review — 1eef0c2

## Verdict

**REVISE** — 0 High, 3 Medium, 0 Low, 0 Nits.

## Resolution of Round-5 Findings

1. **Cancellation retry loop:** Resolved in the implementation. `ConnectionAborted` is propagated by `read_exact`, `read_to_end`, and `write_all` instead of being automatically retried. The new test reaches the server's post-header hold, but does not establish that the client has entered the body read before cancellation (see Medium 3).
2. **Live Hub provider:** Resolved by inspection. The fixture starts a controlled provider inside `Hub::api_turn`, waits for its start, checks the stop flag, task and database state after ticket creation, then releases and awaits it. The environment prevented executing this fixture.
3. **Unsynchronized stalled poll:** Partially resolved. The channel establishes that the server accepted the request and sent headers, replacing the 80 ms delay. The test still uses a fixed five-second sleep to hold the connection and the signal does not establish the client's read position (Medium 3).

## New Findings

### High

None found.

### Medium

1. **A concurrent tool call can prevent cancellation from being received.** `bins/polyclaved/src/lead_mcp.rs:171` invokes `handle_json_rpc_line` on the only input-reading thread, and its non-wait `tools/call` path performs synchronous HTTP work (`lead_mcp.rs:357-358`). If a client starts `wait_runs`, sends another tool call whose daemon response stalls, then sends `notifications/cancelled`, the reader cannot process the notification until the other HTTP call completes or its 30-second deadline expires. The wait can keep polling or even complete during that interval. Keep the input loop available for cancellation while other calls execute, and add a synchronized stalled non-wait call test.

2. **Closing stdin leaves active waits running until their deadlines.** On EOF or a read/write error, `serve_stdio` breaks out of the input loop (`lead_mcp.rs:159-160`, `174-176`) but never sets the active cancellation flags. The enclosing scoped thread then joins all waits (`lead_mcp.rs:155-226`), which may continue polling for up to 3600 seconds. A disconnected MCP client can thus leave a daemon client process and HTTP polling alive for an hour. Cancel all active waits before leaving the scope and test EOF with a synchronized pending wait.

3. **The post-header regression test can pass without entering the body-read path.** `lead_mcp_tests.rs:97-101` signals immediately after the server writes headers; the client may not yet have read them when the test sends cancellation at lines 514-520. In that schedule the cancellation is observed before `read_exact`, so the test does not reliably guard against the original retry-loop regression. The fixture also uses `thread::sleep(Duration::from_secs(5))` at line 102 to hold the socket, contrary to the standing rule requiring barriers or process exit events for test timing. Synchronize on the client reaching the body read and use a release channel or other event to close the held socket.

### Low

None found.

### Nits

None found.

## Verification Notes

Reviewed the diff from the supplied base `ea0dda8` to `1eef0c2`, the Task C plan, and the changes in `1eef0c2`. The checkout has no local `main` ref, so the supplied base SHA was used for the comparison. Loopback address restrictions, per-request credential reads, and response scrubbing were inspected; no additional security finding was established.

`cargo test --locked -p polyclaved lead_mcp -- --nocapture`: 3 passed, 2 failed in this sandbox. The mock daemon could not bind loopback (`Operation not permitted`); the real-router fixture failed at `TurnRunner::new` with `Invalid("boot identity unavailable")`. Neither network-backed test reached its assertions. Findings are based on code inspection; native CI and a real MCP client were not run. No code files were changed.
