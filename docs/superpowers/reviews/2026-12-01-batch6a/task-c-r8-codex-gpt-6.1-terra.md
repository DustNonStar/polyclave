# Task C round-8 review — 062eaec

## Verdict

**APPROVE WITH NITS** — 0 High, 0 Medium, 1 Low, 0 Nits.

## Resolution of Round-7 Findings

The worker and wait-thread write errors now record the first error, set shutdown, cancel registered requests and wake the event loop even while stdin remains open. The FIFO worker checks shutdown before starting the next queued call, and scoped workers are joined before the error is returned. This addresses the reported hang and queued-work problem for the observed failure path. The new test exercises a held wait and broken writer, although its queued-mutation coverage has a synchronization gap described below. A request already dispatched to the daemon cannot be rolled back by cancelling its client connection.

## New Findings

### High

None found.

### Medium

None found.

### Low

1. **The broken-pipe test does not establish that the mutation was queued.** In `bins/polyclaved/src/lead_mcp_tests.rs:705`–`:716`, sending `list_sessions` and `extend_ticket` to the input channel only makes those lines available to the detached reader; it does not wait for the event loop to enqueue the mutation in `tool_rx`. The first call can complete and fail its write before the second line is processed, so the assertion at `:727` can pass without testing the worker's queued-work shutdown check. Synchronize the test on the mutation being enqueued while the first call is held, then release the first call and assert that the queued mutation never reaches the daemon. This is a test coverage limitation, not a demonstrated production failure.

### Nits

None found.

## Verification Notes

Reviewed `git diff ea0dda8..HEAD` and commit `062eaec`, including cancellation and shutdown ordering, loopback-only connections, authentication re-read and response redaction. No additional security issue was established by inspection. The broken-pipe regression uses a body-read signal and a held response for the active wait; its subsecond assertion is a wall-clock bound and may be sensitive to heavily loaded hosts.

`cargo test --locked -p polyclaved lead_mcp -- --nocapture`: 3 passed, 2 failed during fixture setup. The mock daemon could not bind loopback (`Operation not permitted`); the real-router fixture failed with `Invalid("boot identity unavailable")`. Neither integration test reached its assertions, including the new broken-pipe case. Native CI and a real MCP client were not run. No code files were changed.
