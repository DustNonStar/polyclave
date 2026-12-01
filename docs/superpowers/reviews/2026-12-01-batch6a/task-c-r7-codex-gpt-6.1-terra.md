# Task C round-7 review — e1341f3

## Verdict

**REVISE** — 0 High, 1 Medium, 0 Low, 0 Nits.

## Resolution of Round-6 Findings

1. **Reader blocked by a non-wait call:** Resolved for HTTP stalls. The FIFO worker performs non-wait calls separately, while the reader handles cancellation; the synchronized test covers cancelling both a concurrent wait and the stalled tool.
2. **Active waits on stdin EOF:** Resolved for EOF and read errors: shutdown sets the active flags before joining the scoped threads. The new EOF test holds a 3600-second wait in the body-read path. Worker-side output errors remain unhandled (Medium 1).
3. **Post-header test synchronization:** Resolved. The client hook signals immediately before selecting the body-reading path, and the server holds the body with a condition variable rather than a fixed sleep. The regression test reaches the body-reading operation even if cancellation arrives before its first read.

## New Findings

### High

None found.

### Medium

1. **Worker reply write failures do not shut down active requests.** Both the non-wait worker and wait threads discard `write_reply` errors (`bins/polyclaved/src/lead_mcp.rs:211`, `:261`). If the client closes its stdout read end while keeping stdin open, a tool reply can fail with a broken pipe, but the reader remains blocked in `read_line` and the shutdown at lines 267–274 is never reached. Other active waits can continue polling for up to 3600 seconds, and queued non-wait calls can still execute mutations even though their replies cannot be delivered. Propagate worker output failures to a shutdown mechanism that can unblock or terminate the reader and cancel active and queued work; add a deterministic failing-writer test with stdin held open and a pending wait.

### Low

None found.

### Nits

None found.

## Verification Notes

Reviewed `git diff ea0dda8..HEAD`, the Task C plan, and commit `e1341f3`, including the loopback address, per-request authentication and response redaction paths. No additional security finding was established by inspection.

`cargo test --locked -p polyclaved lead_mcp -- --nocapture`: 3 passed and 2 failed due to environment restrictions. The mock daemon could not bind loopback (`Operation not permitted`); the real-router fixture failed during setup with `Invalid("boot identity unavailable")`. Neither reached its assertions. Native CI and a real MCP client were not run. No code files were changed.
