Verdict: CHANGES REQUESTED

# Review: p0 batch 1, Task 2 (daemon startup never waits on the Keychain)

Reviewer: claude-sonnet-5-5. Range: `0cef097..87a0df3` (no local `main` ref exists in this worktree, so I used the plan commit as the base). Changed files: `bins/polyclaved/src/main.rs`, `bins/polyclaved/src/routes.rs`.

The production change is right: the Keychain read is off the startup path. The new test does not prove that, and the `abort()` call adds a risk the plan did not ask for.

## Blocking

1. **The test would pass on the old `main.rs` ordering.** `routes.rs:529-552` builds the router from `fixture()` and calls `app.oneshot(...)`. It never calls `serve()`. It only shows that `tokio::spawn` of a future parked on a oneshot does not block the test task. `start_observer_in_background` (`main.rs:138-142`) is a one-line `tokio::spawn` wrapper. If `main.rs:103-106` is reverted to `hub.try_start_scm_observer_from_keychain().await;`, this test stays green.
   - It uses `Bearer test-only` against a fixture router, not the token `serve()` writes.
   - The fixture does not exercise the hub, the token file or `axum::serve`.
   - **Fix:** move the startup tail of `serve()` into a function that takes the observer start as an injected future, for example `async fn run_api(api, state, store, runs, runner, stream, hub, observer_start: impl Future<Output=()> + Send + 'static)`. Production passes `async move { observer_hub.try_start_scm_observer_from_keychain().await }`.
   - The test passes a future that sends on `started_tx` and then awaits `release_rx`. It binds `127.0.0.1:0` and runs the function in a task.
   - It waits on `started_rx`, reads `state/local-auth.token` (which must exist while the start is still blocked), and sends `GET /api/runs` over a real socket with `Authorization: Bearer <token>`. It asserts 200, then sends `release_tx` and shuts down.
   - On the old ordering the observer future is awaited inline before the token write and before `axum::serve`, so the token file never appears and the request never connects. Wrap the wait and the request in `tokio::time::timeout` of a few seconds so the failure is an assertion, not a hung CI job. Ordering comes from the barriers; the timeout is only a failure bound.

## Should-fix

1. **`observer_start.abort()` before `stop_hub.close()` (`main.rs:129`) is unnecessary and riskier than a graceful stop.**
   - `Hub::close()` already handles an observer that has not started. It calls `shutdown.cancel()` first (`hub_api.rs:1391`), and `start_scm_observer` re-checks `is_closed()` after taking the `observer` lock and returns without spawning (`hub_api.rs:772-774`). A start that finished earlier is stopped at `hub_api.rs:1392-1395`.
   - No half-started observer or leaked task is possible: there is no `.await` between `spawn` and `*slot = Some(..)` (`hub_api.rs:777-778`). The mutex guard is released on abort.
   - The real risk is that abort can cancel the task inside `reconcile_auto_merge(scm.clone()).await` (`hub_api.rs:804`), cutting the settlement partway. An aborted `spawn_blocking` read keeps running, because `abort` cannot cancel it. The runtime's 5-second `shutdown_timeout` at `main.rs:36` covers that.
   - **Fix:** delete `observer_start.abort()`. `close()` is enough. If you want to wait for the task, await the handle after `close()` under a short `tokio::time::timeout`, and abort only on timeout.
2. **The ordering guarantee in the comment is gone.** `hub_api.rs:801-803` says reconciliation settles "before the host accepts new work". The API is now served while reconciliation may be running or waiting on the Keychain. That is what the plan asked for, but the comment is false and nobody has recorded whether early gate approvals racing with `reconcile_auto_merge` (`pr_gate.rs:1787`) are safe.
   - **Fix:** update the comment at `hub_api.rs:801`. Add a note to `HANDOFF.md` or `PLAN-ISSUES.md` that reconcile now races with early requests. Check that the two paths are idempotent against each other.

## Nit

1. **Early returns detach the task.** `remove_if_present(&token_file)?` (`main.rs:113`) and `write_private_file(...)?` (`main.rs:114`) can return after the spawn at `main.rs:103-106`. The `JoinHandle` is dropped and `stop_hub.close()` never runs on that path. The other hub tasks started at `main.rs:107-109` already behave this way, so it is not a regression. Moving the spawn to after the token write (just before `axum::serve`) avoids it and matches the commit title, "after serving".
2. **Wrapper name.** `start_observer_in_background` takes any future, so the name overstates what it does. It goes away if the injection fix above is used.

## Other startup steps that can block on the Keychain

I found none left in `serve()`'s startup path.
- `read_provider_credential` is called at `hub_api.rs:783-784` (the observer, now backgrounded), `hub_api/http.rs:1282` (a request handler) and `pr_gate.rs:229` (gate execution). The cached variant is called at `adapters/lib.rs:374` and `api_provider.rs:28`. None of these run before `axum::serve`.
- `Hub::new` (`hub_api.rs:675-720`) reads no credentials. It calls `load_or_create_mesh_key(&state)`, which I did not open; I assume it reads a file.
- `start_notification_dispatcher`, `start_mesh_heartbeat` and `start_evolution_scheduler` show no credential reads. I only grepped part of the heartbeat and scheduler code.

## What I could not verify

- I did not run `cargo test`, Clippy or CI, so I do not know the build or test state.
- I did not run the new test against the old ordering. The claim in Blocking 1 comes from reading the code.
- I did not read the body of `reconcile_auto_merge`, so I cannot say whether a mid-run abort leaves gates inconsistent or whether it is safe to run alongside early approvals.
- I did not open `load_or_create_mesh_key` or the full `router()` wiring. I did not see `hub: Some(..)` in the part of `fixture()` that I read.
- I did not test a real macOS Keychain prompt.
