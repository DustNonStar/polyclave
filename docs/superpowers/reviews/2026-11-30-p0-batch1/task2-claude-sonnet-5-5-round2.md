Verdict: PASS

Round 2 review of Task 2 (0cef097..160849e). I read the diff and the surrounding code. I did not run the tests.

## Round-1 findings

1. **Blocking: test never exercised the real ordering. Resolved, with one gap (see N1).**
   - The startup tail is now a real function, `serve_startup_tail` (`bins/polyclaved/src/main.rs:133`). It takes the observer start as an injected future (`main.rs:122` shows `serve()` wiring in the real keychain start).
   - The test (`bins/polyclaved/src/routes.rs:534`) calls it with a real `TcpListener`. It reads the token the function wrote to `local-auth.token`, then sends a raw HTTP request with `Authorization: Bearer <token>` to `/api/runs`. The request goes through the real auth layer and `axum::serve`. It asserts `HTTP/1.1 200` while the observer future is still parked on a oneshot. The release happens only after the response (`routes.rs:582`).
   - **Would it fail if the observer start were awaited inline before the token write?** Yes, and it would fail rather than hang.
     - Suppose the tail did `observer_start.await` before `write_private_file` (`main.rs:144`).
     - `started_rx` would still fire, because the future runs.
     - The `make_app` closure would never be called, so `fixture_tx` would never send.
     - `timeout(5s, fixture_rx)` at `routes.rs:569` would panic with `Elapsed`.
     - Every await in the test has a 5s timeout, so a regression can't wedge the suite.
   - Awaiting it inline anywhere before `axum::serve` fails the same way.

2. **Should-fix: `observer_start.abort()` before `close()`. Resolved.**
   - No abort of the observer remains. The `mcp.abort()` at `main.rs:129` is pre-existing, for the MCP task.
   - Shutdown runs `stop_hub.close()` (`main.rs:125`). `close()` cancels the lifecycle and stops the observer with `send(true)` and `await` (`hub_api.rs:1391-1395`).
   - The start-versus-close race is handled. `start_scm_observer` takes the observer slot lock and checks `is_closed()` before spawning (`hub_api.rs:767-776`). An observer that starts late after `close()` therefore does not leak.

3. **Should-fix: false hub_api.rs comment and unrecorded race. Resolved.**
   - The comment now says "concurrently with early requests" (`hub_api.rs:802-803`).
   - `PLAN-ISSUES.md:479-481` records the race. I checked its citations:
     - `approve_pr_gate` takes `auto_merge_locks().lock(gate_id)` at `pr_gate.rs:1519`.
     - `reconcile_auto_merge` takes the same per-gate lock and re-reads the gate at `pr_gate.rs:1794-1795`.
     - The lock registry is at `pr_gate.rs:773-775`.
     - The `hub_api.rs:804` citation is the reconcile call.
   - The analysis is sound, including the point that the initial armed-gate list can miss a gate armed after it was read.

4. **Nit: early returns detach the spawned task. Resolved.**
   - `tokio::spawn(observer_start)` now sits after the token write, the app construction and the println (`main.rs:147`). Every `?` in the tail comes before it. The only fallible step after it is `axum::serve`.
   - If `axum::serve` errors, the observer keeps running until process exit, because `serve()` does not call `close()` on that path. That was true before this change, so I am not flagging it.

5. **Nit: wrapper name. Consciously deferred, acceptable.**
   - `serve_startup_tail` is accurate enough. Nothing needs to change.

## New observations (none blocking)

- **N1 (gap, non-blocking):**
  - The test covers `serve_startup_tail`, not `serve()`. If someone moved `try_start_scm_observer_from_keychain().await` back inline in `serve()` before the tail call, the test would still pass.
  - The current wiring is correct (`main.rs:122`). Closing the gap would need a larger refactor of `serve()`. I consider it acceptable.
- **N2:** The other starters (`start_notification_dispatcher`, `start_mesh_heartbeat`, `start_evolution_scheduler`) still run inline before the token write (`main.rs:103-105`). That is the same as before this change and is out of scope for Task 2.
- **N3:** The removed `let port = api.local_addr()?.port();` in `serve()` is replaced by the same call inside the tail. The port is used only after the tail starts, so nothing breaks.

## Pre-existing tests

The only change to existing test code is in `routes.rs`. `fixture()` now delegates to `fixture_with_auth("test-only".into(), 4310)` (`routes.rs:494-498`), which is behaviour-identical. No test body or assertion was modified or removed. The new test is purely additive.
