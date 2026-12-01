# Task C round-5 review — 2a6ce08

Verdict: **REVISE**

## High

None found.

## Medium

1. **Cancellation can spin forever after response headers.** `bins/polyclaved/src/lead_http.rs:184-188` represents cancellation as `io::ErrorKind::Interrupted`. The response body paths use `read_exact` and `read_to_end` (`lead_http.rs:393-406`), which automatically retry `Interrupted`; `write_all` does the same (`lead_http.rs:295-297`). Once the flag is set, `next_slice` always returns `Interrupted` before checking the deadline, so a poll cancelled while waiting for a declared response body can spin indefinitely and never return `-32800`. The new `r_hold` case stalls before headers, where `fill_buf` propagates the error, so it does not cover this path. Use a non-retrying cancellation error or explicitly propagate cancellation through all I/O loops, and test a server that sends headers then holds the body open.

2. **The real-router fixture still does not run a live Hub provider.** `bins/polyclaved/src/lead_mcp_tests.rs:649-655` directly claims and authorizes a database turn, as in round 4; no controlled provider is executing and no cancellation can be observed. The assertions at lines 730-750 verify the claimed row and queue, but cannot establish that ticket creation leaves a running provider untouched. The dispatch, get, wait, refusal and restoration flow is now exercised in one stdio session. Add a controlled provider that signals when its turn is running and records cancellation, then verify it remains active after ticket creation.

3. **The stalled-poll test does not synchronize with the stalled socket.** `bins/polyclaved/src/lead_mcp_tests.rs:499-514` sleeps for 80 ms before cancelling. On a loaded machine cancellation may arrive before the request reaches `r_hold`, so the test can pass without exercising an in-flight poll. It also conflicts with the standing rule that test timing use barriers or process exit events, never fixed sleeps. Signal from the mock once it has accepted the `r_hold` request and wait for that signal before cancelling.

## Low

None found.

## Nits

None found.

## Round-4 disposition

- Medium 1: 50 ms read/write slices, cancellation checks after polls and before settled results, and a stalled pre-header socket test were added. Body and write helper retries leave the cancellation defect above.
- Medium 2: the real-router dispatch-to-wait sequence, 401 refusal and restored authentication share one stdio session, and mock credential rotation also occurs in one session. The live-provider requirement remains open.

## Checks and limits

Reviewed `2a6ce08`, the round-4 review and Task C plan. `cargo test --locked -p polyclaved lead_mcp -- --nocapture`: 3 passed, 2 failed in this sandbox; the mock could not bind loopback (`Operation not permitted`), and the real-router fixture stopped at `TurnRunner::new` (`Invalid("boot identity unavailable")`). Thus neither network-backed test ran to its new assertions. The cancellation issue is based on inspection of Rust I/O retry semantics and the call paths. Native CI and a real external MCP client were not run. No code, test or config files were changed.
