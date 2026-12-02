# Blind Code Review: Batch 7b — `GET /api/runs/wait` and Lead Long Polling

- **Commit:** `3e37bfe` (`c151706..3e37bfe`)
- **Branch:** `dot/batch7b-runs-wait`
- **Reviewer:** Gemini 4 Hydrogen (Medium)
- **Scope:** `bins/polyclaved/src/routes.rs`, `bins/polyclaved/src/lead_mcp_tools.rs`, `bins/polyclaved/src/lead_mcp_tests.rs`

## Verdict

**Changes requested (minor/medium issues found).** The core long-poll endpoint and MCP client fallback are clean, well-scoped, and pass all targeted tests, but there is a client-vs-server deadline race when `remaining` is clamped to `1` second, an unhandled `RecvError::Closed` busy-loop risk in `runs_wait`, and a few missing test cases.

---

## Test Verification

Executed under the `agy` macOS Seatbelt profile:

1. `cargo test -p polyclaved runs_wait`
   - **Result:** Passed (`2 passed; 0 failed; 0 ignored; 0 measured; 130 filtered out; finished in 1.04s`)
   - Covered: `routes::tests::runs_wait_validates_and_reports_missing`, `routes::tests::runs_wait_settled_transition_and_timeout`
   - Integration binaries (`tests/cancel_staging.rs`, `tests/dsh_hub.rs`): `0` matching tests run (`0 passed; 0 failed`).

2. `cargo test -p polyclaved lead_mcp`
   - **Result:** Passed (`12 passed; 0 failed; 0 ignored; 0 measured; 120 filtered out; finished in 1.66s`)
   - Covered: all 12 `lead_mcp_tests::*` tests including `lead_mcp_tests::lead_mcp_wait_runs_uses_long_poll_and_falls_back_on_404`.
   - Integration binaries (`tests/cancel_staging.rs`, `tests/dsh_hub.rs`): `0` matching tests run (`0 passed; 0 failed`).

---

## Findings

### 1. [Medium] Client socket deadline races ahead of server `timeout=1` (`bins/polyclaved/src/lead_mcp_tools.rs:704-723`)

In `wait_runs_long_poll`:
```rust
let remaining = deadline
    .saturating_duration_since(Instant::now())
    .as_secs()
    .clamp(1, 300);
let path = format!("/api/runs/wait?ids={ids}&timeout={remaining}");
let response = match daemon_request_with_deadline(
    config.port,
    &config.state_dir,
    "GET",
    &path,
    None,
    deadline,
    Some(cancel),
)
```
- When `parsed.timeout_secs == 1` (or when `< 1.999s` remains on the final loop iteration), `remaining` is clamped to `1` second, while `deadline` is `< 1s` (e.g., `0.999s` or `0.4s`) away.
- Because the server receives the HTTP request slightly after `deadline` was computed, `runs_wait`'s `timeout=1` expires *after* `DeadlineStream` (`bins/polyclaved/src/lead_http.rs:221`) hits `Instant::now() >= self.deadline`.
- The client aborts the socket with `DaemonError::TimedOut`, hits `Err(DaemonError::TimedOut(_)) => continue` (`bins/polyclaved/src/lead_mcp_tools.rs:720`), sees `Instant::now() >= deadline` at line 693, and returns `"status": "unknown", "detail": "deadline exceeded before poll"` instead of the actual run status (`"pending"` / `"running"` or a late settle) that `/api/runs/{id}` polling would have captured.
- **Recommendation:** Give `daemon_request_with_deadline` a small grace buffer beyond the server's `remaining` timeout (e.g., `(Instant::now() + Duration::from_secs(remaining + 2)).min(deadline + Duration::from_secs(2))`) or cap `remaining` strictly below the remaining client budget when `>= 2s` remain and fall back to `/api/runs/{id}` for `< 1s` remaining.

### 2. [Low] `RecvError::Closed` on `app.stream` would busy-spin `runs_wait` (`bins/polyclaved/src/routes.rs:263-267`)

In `runs_wait`:
```rust
tokio::select! {
    _ = tokio::time::sleep_until(deadline) => {},
    _ = ticks.tick() => {},
    _ = changes.recv() => {},
}
```
- Ignoring `RecvError::Lagged(_)` is good: it immediately re-queries `app.runs.get(&id)` from SQLite and catches up on missed transitions.
- However, if `changes.recv()` ever returns `Err(broadcast::error::RecvError::Closed)` (e.g., if all senders are dropped in a test or during shutdown), `changes.recv()` resolves immediately on every iteration, turning `runs_wait` into a tight CPU/SQLite busy loop until `deadline` expires.
- **Recommendation:** Track `let mut stream_open = true;`, match `res = changes.recv(), if stream_open => if matches!(res, Err(broadcast::error::RecvError::Closed)) { stream_open = false; }`, so `ticks.tick()` and `sleep_until(deadline)` continue cleanly without spinning.

### 3. [Low] `tokio::time::interval` fires an immediate tick on iteration 1 (`bins/polyclaved/src/routes.rs:237`)

- `tokio::time::interval(Duration::from_millis(500))` fires its first tick immediately, causing one redundant immediate re-query of SQLite before the 500ms cadence begins.
- **Recommendation:** Use `tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_millis(500), Duration::from_millis(500))`.

### 4. [Info] Security & Auth Middleware Coverage

- `GET /runs/wait` is registered in `api` (`bins/polyclaved/src/routes.rs:44`) before `.layer(middleware::from_fn_with_state(auth, auth::require))` (`bins/polyclaved/src/routes.rs:59`) and nested under `/api`.
- It inherits full `auth::require` enforcement (`Host` header / Tailscale peer identity check, `Origin` check, and `Bearer` token verification).
- Static route `/runs/wait` is placed alongside `/runs/{id}` and resolves unambiguously to `runs_wait` in Axum's router.
- Input validation bounds `ids` to `1..=64` unique `r[0-9a-f]{8}` IDs and `timeout` to `1..=300` seconds, preventing unbounded queries or long-held connections.

### 5. [Info] `PLAN-ISSUES.md` Resolution

- `PLAN-ISSUES.md:1080-1088` (`## [detail, open] An external lead can only poll for Run completion`) directly proposed `GET /api/runs/wait?ids=…&timeout=…` and backing `wait_runs`.
- This commit implements that proposal (plus 404 fallback for older daemons); `PLAN-ISSUES.md:1080` remains `[detail, open]` and can be marked `[detail, resolved]` by the reviewer/lead upon merge.

### 6. [Info] Test Coverage Gaps

The added unit tests verify the core happy paths, 404 fallback, and basic validation, but leave a few edge cases untested:
- **`bins/polyclaved/src/routes.rs`**:
  - Duplicate IDs (`?ids=r00000001,r00000001`) and malformed IDs (`?ids=bad`, `?ids=R00000001`) returning `400 Bad Request`.
  - Unauthenticated request to `/api/runs/wait` rejected by `auth::require`.
  - Instant wake-up via `app.stream.send(...)` (distinct from the 500ms tick fallback).
  - Partial settle (one run `done`, one run `pending` -> returns immediately with both).
- **`bins/polyclaved/src/lead_mcp_tests.rs`**:
  - Duplicate IDs or `> 64` IDs in `dispatch_wait_runs` falling back to `/api/runs/{id}` polling (`wait_runs_long_poll` returning `Ok(None)`).
  - Multi-run partial settle where the first `/api/runs/wait` settles one run and the subsequent `/api/runs/wait` only queries the remaining active IDs.
  - Non-empty `missing_ids` returning `Err("Runs not found: ...")`.
