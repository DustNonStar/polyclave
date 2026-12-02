# Blind Code Review: `c6278ea` (`feat(mcp): support persistent local lead setup and ticket close`)

- **Branch:** `dot/mcp-lead-annotations` (diff `1759ea2..c6278ea`)
- **Reviewer:** Antigravity (Gemini 4 Hydrogen Medium)
- **Verdict:** **APPROVE WITH NITS**

## Summary

Commit `c6278ea` adds persistent local CLI device token issuance (`polyclaved mcp-setup`), `POLYCLAVE_TOKEN` credential resolution with response/error redaction in `lead_http.rs`, the `close_ticket` MCP tool, and a reduced `wait_runs` default timeout of `15` seconds (`DEFAULT_WAIT_TIMEOUT_SECS = 15`). The authorization boundaries cleanly separate local loopback CLI devices from remote Tailscale-paired devices while preserving strict token-to-peer-identity binding.

---

## Checklist Verification

### 1. Security & Authorization Boundaries

- **Loopback CLI vs. Remote Paired Devices (`bins/polyclaved/src/auth.rs`, `bins/polyclaved/src/hub_api/http.rs`):**
  - `AuthenticatedDeviceId(pub String, pub bool)` records `(device_id, peer_identity.is_some())`.
  - In `auth::require`, non-loopback requests (`Host != 127.0.0.1:<port>`) without `Tailscale-User-Login` or a store are rejected with `403 Forbidden`.
  - Requests with `Tailscale-User-Login` (`peer_identity: Some(peer)`) authenticate via `Store::verify_device_token(&token, Some(peer))`. In `crates/polyclave-store/src/stage3.rs`, `peer_owned.as_deref() != expected_peer.as_deref()` guarantees that a local CLI token (`peer_identity IS NULL`) can never authenticate a request carrying `Tailscale-User-Login`, and a remote paired token cannot authenticate without its matching `Tailscale-User-Login`.
  - Loopback requests without `Tailscale-User-Login` (`peer_identity: None`) check the owner token (`local-auth.token`) first (leaving `AuthenticatedDeviceId` absent), then fall back to `Store::verify_device_token(&token, None)`, which inserts `AuthenticatedDeviceId(id, false)`.
  - Both `close_ticket` and `extend_ticket` in `bins/polyclaved/src/hub_api/http.rs` check `if device.is_some_and(|d| d.0 .1)` and reject remote paired devices with `403 Forbidden` (`"Owner token required"`), while permitting both the owner token and local loopback CLI devices.
  - Existing SSE device-revocation handling in `bins/polyclaved/src/routes.rs` (`device.map(|Extension(d)| d.0)`) remains intact.
- **Credential Resolution & Redaction (`bins/polyclaved/src/lead_http.rs`):**
  - `resolve_credential(state_dir, env_token)` gives precedence to `POLYCLAVE_TOKEN` when present and non-empty after `.trim()`, falling back to `local-auth.token` when unset or whitespace-only.
  - `daemon_request_with_deadline` applies `scrub_text` to transport/timeout errors (`DaemonError::TimedOut`, `DaemonError::Other`) and raw HTTP response bodies, and applies `scrub_json_value` recursively (keys and string values) to both non-2xx JSON error payloads and 2xx JSON responses.

### 2. MCP Tool Schema & Implementation

- **`close_ticket` (`bins/polyclaved/src/lead_mcp_tools.rs`, `bins/polyclaved/src/hub_api/http.rs`):**
  - Schema defines `required: ["ticket_id", "status"]`, `ticket_id: string`, and `status: string` with `enum: ["done", "cancelled"]`.
  - Annotations are `{ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false }`, matching other ticket/run orchestration tools (`idempotentHint: false` accurately reflects that `Store::close_ticket` refuses already-closed tickets).
  - Dispatch validates `ticket_id` via `required_id` (ASCII alphanumeric, `-`, `_` only, preventing path traversal) and `status` via `required_enum`, then sends `POST /api/tickets/{id}/close` with `{"status": status}` to `close_ticket` (`CloseTicket` with `#[serde(deny_unknown_fields)]`).
- **`wait_runs` Default Timeout (`bins/polyclaved/src/lead_mcp_tools.rs`):**
  - `DEFAULT_WAIT_TIMEOUT_SECS` is updated from `300` to `15`, matching the `inputSchema` description (`"Max seconds to wait (1-3600, default 15)."`).
- **`polyclaved mcp-setup` & Local CLI Token Issuance (`bins/polyclaved/src/main.rs`, `bins/polyclaved/src/lead_mcp.rs`, `crates/polyclave-store/src/stage3.rs`):**
  - `bins/polyclaved/src/main.rs` dispatches `mcp-setup` to `lead_mcp::mcp_setup_main(&args[1..])` before calling `lock_host(&state)?`, so `mcp-setup` succeeds while `polyclaved` is running.
  - `Store::issue_local_cli_device_token` creates a short-lived `ClientKind::Cli` pairing ticket and immediately exchanges it with `peer_identity: None`, storing only the SHA-256 token hash in `paired_devices`.

---

## Findings by Severity

### Critical / High / Medium
None.

### Low / Nits

1. **Opaque tuple field access in `AuthenticatedDeviceId` (`bins/polyclaved/src/auth.rs`, `bins/polyclaved/src/hub_api/http.rs`):**
   - `AuthenticatedDeviceId(pub String, pub bool)` forces callers to write `d.0 .1` to test whether a request came from a remote peer.
   - **Recommendation:** Use a named field struct (e.g., `pub struct AuthenticatedDeviceId { pub id: String, pub is_remote: bool }`) or add a `pub fn is_remote(&self) -> bool` method to make authorization checks self-documenting.

2. **Redundant `.trim()` in `daemon_request_with_deadline` (`bins/polyclaved/src/lead_http.rs`):**
   - `resolve_credential` already returns a trimmed, non-empty `String`, making `let cred = raw_cred.trim();` at the call site redundant.

3. **`mcp-setup` CLI ergonomics and test coverage (`bins/polyclaved/src/lead_mcp.rs`):**
   - Passing `--help` or `-h` to `polyclaved mcp-setup` hits the catch-all `_` arm and exits with `1` rather than handling help explicitly (unlike `lead_mcp_main`, which exits `2`).
   - `mcp_setup_main` emits `{"command": command, "args": ["mcp-lead"], "env": {"POLYCLAVE_TOKEN": token}}` without propagating non-default `POLYCLAVE_STATE_DIR` or `POLYCLAVE_PORT` if set in the environment.
   - There is no direct unit test for `mcp_setup_main` argument parsing or JSON output formatting (though `Store::issue_local_cli_device_token` is tested in `crates/polyclave-store/tests/store.rs`).
   - **Recommendation:** Handle `--help`/`-h` explicitly in `mcp_setup_main` and consider a small unit test for `mcp_setup_main` flag parsing/output.

---

## Verification Results

All requested checks passed on the reviewed revision (`c6278ea`):

- `cargo fmt --all -- --check`: **PASS** (exit 0)
- `cargo clippy --locked -p polyclave-store -p polyclaved --all-targets -- -D warnings`: **PASS** (exit 0, 0 warnings)
- `cargo test --locked -p polyclave-store --test store`: **PASS** (45 passed, 0 failed)
- `cargo test --locked -p polyclaved lead_tool_list_sets_mcp_annotations`: **PASS** (1 passed, 0 failed)
- Targeted new `polyclaved` tests (`wait_runs_defaults_to_fifteen_seconds`, `close_ticket_rejects_invalid_arguments_before_dispatch`, `credential_selection_and_redaction_use_the_active_token`, `close_ticket_dispatches_status_to_daemon`, `local_cli_can_extend_and_close_but_remote_device_cannot`): **PASS** (5 passed, 0 failed)
