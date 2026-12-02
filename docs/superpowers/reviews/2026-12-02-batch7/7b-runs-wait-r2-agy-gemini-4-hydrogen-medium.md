# Round-2 Verification Code Review: Batch 7b — `GET /api/runs/wait` and Lead Long Polling

- **Commit:** `ec14bc5` (`25b7bd5..ec14bc5`, cumulative `c151706..ec14bc5`)
- **Branch:** `dot/batch7b-runs-wait`
- **Reviewer:** Gemini 4 Hydrogen (Medium)
- **Scope:** `PLAN-ISSUES.md`, `bins/polyclaved/src/routes.rs`, `bins/polyclaved/src/lead_mcp_tools.rs`, `bins/polyclaved/src/lead_mcp_tests.rs`

## Verdict

**Approved.** All round-1 findings in `docs/superpowers/reviews/2026-12-02-batch7/7b-runs-wait-r1-agy-gemini-4-hydrogen-medium.md` are properly resolved, the new edge-case tests are thorough, and all targeted tests pass under the `agy` macOS Seatbelt profile.

---

## Test Verification

Executed under the `agy` macOS Seatbelt profile on commit `ec14bc5`:

1. `cargo test -p polyclaved runs_wait`
   - **Result:** Passed (`2 passed; 0 failed; 0 ignored; 0 measured; 131 filtered out; finished in 1.55s`)
   - Covered: `routes::tests::runs_wait_validates_and_reports_missing`, `routes::tests::runs_wait_settled_transition_and_timeout`
   - Integration binaries (`tests/cancel_staging.rs`, `tests/dsh_hub.rs`): `0` matching tests run (`0 passed; 0 failed`).

2. `cargo test -p polyclaved lead_mcp`
   - **Result:** Passed (`13 passed; 0 failed; 0 ignored; 0 measured; 120 filtered out; finished in 1.69s`)
   - Covered: all 13 `lead_mcp_tests::*` tests including `lead_mcp_tests::lead_mcp_wait_runs_uses_long_poll_and_falls_back_on_404` and `lead_mcp_tests::lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing`.
   - Integration binaries (`tests/cancel_staging.rs`, `tests/dsh_hub.rs`): `0` matching tests run (`0 passed; 0 failed`).

---

## Round-1 Findings Verification

1. **Client socket deadline `+2s` grace buffer (`bins/polyclaved/src/lead_mcp_tools.rs:706-714`) — Resolved**
   - `daemon_request_with_deadline` now uses `Instant::now() + Duration::from_secs(remaining + 2)` instead of `deadline`.
   - Prevents `DeadlineStream` from aborting the socket before the server's `timeout=1` expires when `parsed.timeout_secs == 1` or `< 1.999s` remains on the final iteration.
   - Verified by the `"timeout"` scenario in `lead_mcp_tests::lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing` (`bins/polyclaved/src/lead_mcp_tests.rs:846-853, 900-904`), where the mock daemon waits `1100ms` on `timeout_secs: 1` and the client receives `"status": "running"` rather than `"unknown"`.

2. **Duplicate and `> 64` IDs handling (`bins/polyclaved/src/lead_mcp_tools.rs:668-749`) — Resolved**
   - `wait_runs_long_poll` no longer bails out to `Ok(None)` for duplicate IDs or `> 64` IDs.
   - Active IDs are deduplicated into `batch` up to 64 unique IDs per request (`bins/polyclaved/src/lead_mcp_tools.rs:694-700`), and returned snapshots populate all matching indices in `latest` (`bins/polyclaved/src/lead_mcp_tools.rs:741-747`).
   - Verified by the `"duplicates"` and `"many"` (65 IDs across 2 requests) scenarios in `lead_mcp_tests::lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing` (`bins/polyclaved/src/lead_mcp_tests.rs:854, 860-872, 905-911, 924-930`).

3. **`RecvError::Closed` guard (`bins/polyclaved/src/routes.rs:241, 270-274`) — Resolved**
   - Added `let mut stream_open = true;` and guarded the broadcast receiver branch with `res = changes.recv(), if stream_open => { if matches!(res, Err(tokio::sync::broadcast::error::RecvError::Closed)) { stream_open = false; } }`.
   - Prevents a tight CPU/SQLite busy loop if all `app.stream` senders are dropped, while preserving immediate re-query on `RecvError::Lagged(_)`.

4. **`tokio::time::interval_at` (`bins/polyclaved/src/routes.rs:237-240`) — Resolved**
   - Replaced `tokio::time::interval(Duration::from_millis(500))` with `tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_millis(500), Duration::from_millis(500))`, avoiding the redundant immediate tick on iteration 1.

5. **`PLAN-ISSUES.md` resolution (`PLAN-ISSUES.md:1080-1091`) — Resolved**
   - Updated `## [detail, open] An external lead can only poll for Run completion` to `[detail, resolved]` and documented the resolution.

6. **Edge-case tests (`bins/polyclaved/src/routes.rs:634-636`, `bins/polyclaved/src/lead_mcp_tests.rs:831-944`) — Resolved**
   - `routes::tests::runs_wait_validates_and_reports_missing` now covers duplicate IDs (`?ids=r00000001,r00000001`) and malformed IDs (`?ids=bad`, `?ids=R00000001`).
   - `lead_mcp_tests::lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing` covers `"timeout"`, `"duplicates"`, `"partial"`, `"missing"`, and `"many"`.
