# Blind Code Review: MCP Tool Annotations (`polyclaved mcp-lead`)

- **Commit:** `9b4567e` (`feat(daemon): add MCP tool annotations to polyclaved mcp-lead`)
- **Files Reviewed:**
  - `bins/polyclaved/src/lead_mcp_tools.rs`
  - `bins/polyclaved/src/lead_mcp_tests.rs`
- **Cross-checked against:**
  - `bins/polyclaved/src/lead_mcp.rs`
  - `bins/polyclaved/src/hub_api/http.rs`
  - `bins/polyclaved/src/routes.rs`
  - `crates/polyclave-core/src/runs.rs`
  - `crates/polyclave-hub/src/pr_gate.rs`
- **Verdict:** **APPROVE WITH NITS**

---

## Summary

Commit `9b4567e` adds MCP `2025-06-18` `ToolAnnotations` (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) to all 11 tools in `lead_tool_list()` (`bins/polyclaved/src/lead_mcp_tools.rs`) and adds a unit test `lead_tool_list_sets_mcp_annotations` (`bins/polyclaved/src/lead_mcp_tests.rs`).

The annotation values on all 11 tools accurately reflect their backend semantics and confirmation boundaries, including marking `approve_pr_gate` as `destructiveHint: true` and `openWorldHint: true`. Formatting, Clippy (`-D warnings`), and the targeted unit tests pass cleanly. The only gaps are minor test-coverage omissions in `lead_tool_list_sets_mcp_annotations` (it does not assert `idempotentHint`, `openWorldHint`, or the exact annotation key set).

---

## 1. MCP `ToolAnnotations` Correctness (MCP 2025-06-18)

`lead_mcp.rs` negotiates `protocolVersion: "2025-06-18"` and returns `lead_tool_list()` directly in `tools/list`. All 11 tools in `bins/polyclaved/src/lead_mcp_tools.rs` specify all four boolean hints:

| Tool | `readOnlyHint` | `destructiveHint` | `idempotentHint` | `openWorldHint` | Assessment |
|---|---|---|---|---|---|
| `list_sessions` | `true` | `false` | `true` | `false` | Accurate (`GET /api/sessions`) |
| `list_tickets` | `true` | `false` | `true` | `false` | Accurate (`GET /api/tickets`) |
| `get_run` | `true` | `false` | `true` | `false` | Accurate (`GET /api/runs/{id}`) |
| `wait_runs` | `true` | `false` | `true` | `false` | Accurate (polls `GET /api/runs/{id}`) |
| `get_pr_gate` | `true` | `false` | `true` | `false` | Accurate (`GET /api/pr-gates/{gate_id}` & `/diff`) |
| `create_ticket` | `false` | `false` | `false` | `false` | Accurate (fresh `lead-ticket-<uuid>` basis message + ticket) |
| `extend_ticket` | `false` | `false` | `false` | `false` | Accurate (additive `add_runs` increment per call) |
| `dispatch_run` | `false` | `false` | `false` | `false` | Accurate (auto-generates `lead-run-<uuid>` if `request_id` omitted) |
| `resolve_run` | `false` | `false` | `false` | `false` | Accurate (state transition + run memory; repeat calls conflict) |
| `open_pr_gate` | `false` | `false` | `false` | `true` | Accurate (pushes branch / opens PR / invokes external reviewers) |
| `approve_pr_gate` | `false` | `true` | `false` | `true` | Accurate (arms GitHub auto-merge or pings designated merger) |

---

## 2. Security & Confirmation Boundary Analysis

- **`approve_pr_gate`:** Properly marked `readOnlyHint: false`, `destructiveHint: true`, `idempotentHint: false`, `openWorldHint: true`. In `crates/polyclave-hub/src/pr_gate.rs`, `approve_pr_gate` either arms GitHub auto-merge for `expected_head_sha` or posts an approval comment pinging the designated merger, which can trigger an irreversible merge on an external repository. Setting `destructiveHint: true` ensures MCP clients prompt for confirmation before invoking it.
- **`open_pr_gate`:** Properly marked `openWorldHint: true` and `destructiveHint: false`. It interacts with external SCM/LLM providers (pushing a branch and opening/updating a PR), but does not merge or delete branches.
- **`dispatch_run`:** Properly marked `destructiveHint: false` and `idempotentHint: false`. Workers execute inside isolated Attempt worktrees under Ticket `allowed_paths` and sandboxed isolation, so they cannot directly mutate protected branches. Because `request_id` is optional and defaults to a fresh UUID, `idempotentHint: false` is the safe, accurate setting. (`openWorldHint: false` is reasonable for local daemon orchestration, though Workers do call external LLM providers—noted as informational only.)
- **`resolve_run`:** Properly marked `destructiveHint: false` and `idempotentHint: false`. While `decision: "fail"` is an irreversible terminal transition on the Run record (`crates/polyclave-core/src/runs.rs`), it only updates local Run state and memory without destroying repository or external state.
- **`create_ticket` / `extend_ticket`:** Properly marked `readOnlyHint: false`, `destructiveHint: false`, `idempotentHint: false`, `openWorldHint: false`. `create_ticket` uses `basis_only: true` and never interrupts an active Hub turn; `extend_ticket` is additive and owner-token gated on the daemon HTTP side.

---

## 3. Findings

### Minor

1. **`lead_tool_list_sets_mcp_annotations` does not assert `idempotentHint` or `openWorldHint`** (`bins/polyclaved/src/lead_mcp_tests.rs#L1053-L1116`)
   - **What:** The new unit test checks that all 11 tools have an `annotations` object and asserts `readOnlyHint` and `destructiveHint` for each group, but never asserts `idempotentHint` or `openWorldHint`, nor does it check that no unexpected annotation keys are present.
   - **Impact:** A regression flipping `openWorldHint` on `open_pr_gate`/`approve_pr_gate` to `false` or flipping `idempotentHint` on read-only tools to `false` would pass CI undetected.
   - **Recommendation:** Assert `idempotentHint` and `openWorldHint` (and optionally `ann.len() == 4`) for every tool in `lead_tool_list_sets_mcp_annotations`.

### Nit / Informational

2. **No wire-level assertion of `annotations` in `tools/list` JSON-RPC response** (`bins/polyclaved/src/lead_mcp_tests.rs#L221-L270`)
   - **What:** `stdio_protocol_handles_initialize_list_unknown_invalid_and_parse_error` checks `tools/list` for a subset of tool names but does not verify that `annotations` survive serialization over stdio. (`lead_mcp.rs` passes `lead_tool_list()` straight through, so this is low-risk.)
   - **Recommendation:** Optionally assert in `stdio_protocol_handles_initialize_list_unknown_invalid_and_parse_error` that `tools[0]["annotations"]` is present as an object.

3. **`dispatch_run` `openWorldHint: false` interpretation** (`bins/polyclaved/src/lead_mcp_tools.rs#L127-L132`)
   - **What:** `dispatch_run` is marked `openWorldHint: false` (consistent with local daemon orchestration and sandboxed Worker execution), even though Worker CLIs call external LLM APIs. No change required unless the team prefers `openWorldHint: true` for all LLM-invoking tools.

---

## 4. Cross-Platform Compatibility & Verification

- **Cross-platform:** `9b4567e` touches only JSON schema literals and a pure-Rust unit test; there are no platform-specific imports, path-separator assumptions, or timing-dependent sleeps.
- **Checks run during review:**
  - `cargo fmt --all -- --check` — passed (exit 0)
  - `cargo clippy --locked -p polyclaved --all-targets -- -D warnings` — passed (exit 0)
  - `cargo test -p polyclaved --locked lead_tool_list_sets_mcp_annotations` — passed (1 passed, 0 failed)
  - `cargo test -p polyclaved --locked stdio_protocol_handles_initialize_list_unknown_invalid_and_parse_error` — passed (1 passed, 0 failed)
