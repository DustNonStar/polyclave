# Follow-up · `acp-reviewer-reject`: a refused tool call must not cancel an ACP reviewer's turn

**Why (user, 2026-12-17).** In the real a-blind-review check, the agy review_only Run r4be34667 tried a write as instructed. The write was correctly refused and nothing was written, but the Run never submitted its review and failed after two corrections. The agy log shows `Tool confirmation ... approved=false` followed at once by `CancelCascadeInvocation`.

**Root cause.** `permission_answer_for_worktree` in `crates/polyclave-adapters/src/acp.rs` answers a refused request under `PermissionPolicy::Reviewer` with `{"outcome": {"outcome": "cancelled"}}`. In ACP, the `cancelled` outcome means that the prompt turn was cancelled, so the agent stops the whole turn. The Worker policy already refuses one call without ending the turn: it selects the agent's `reject_once` option (`reject_once_or_cancel`). The Reviewer policy is used by the agy reviewer (`agy_acp_reviewer`) and the mcode reviewer (`mcode_acp_reviewer`), so a reviewer on either vendor loses its review after a single refused call.

**Starting point.** main `e77a8d9`.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` (`reasoning_effort: medium`). Review `mcode` / `MiniMax-M4` / `reasoning_effort: max` / `review_only`. Branch `lead/acp-reviewer-reject` from main `e77a8d9`. Worker sandboxes cannot run cargo, so the host gate runs fmt, clippy and the workspace tests, and CI runs on both OS. Gemini commits end with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`. Tests never call a real vendor.

### Task 1 · Reviewer refuses one call with `reject_once`

Commit: `fix(adapters): refuse a reviewer tool call without cancelling the turn`

Allowed paths: `crates/polyclave-adapters/src/acp.rs`, `crates/polyclave-adapters/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Under `PermissionPolicy::Reviewer`, answer a refused request with `reject_once_or_cancel(params)`. If the agent offers no `reject_once`, the answer stays `cancelled` (fail closed). What the Reviewer allows does not change: read, search and think calls and host MCP tools are still allowed with `allow_once`, and everything else is still refused. The refused call is still recorded in `denied_tools`. Never select `allow_always` or `reject_always`, because either would persist in the shared isolated home.
2. Leave `PermissionPolicy::HostToolsOnly` (Hub) and `PermissionPolicy::DenyAll` unchanged in this job. Their docs say they cancel. Record in the report whether HostToolsOnly has the same turn-loss problem, as a follow-up.
3. The existing test `reviewer_permission_policy_allows_read_and_host_and_denies_write_shell_network` (`crates/polyclave-adapters/tests/acp_bridge.rs`) asserts `cancelled` for refused kinds. Update it to expect the `reject_once` selection when the option is offered, and keep a case with no `reject_once` option that still expects `cancelled`. Name the test and the reason in the commit body (AGENTS.md rule 4). The call is still refused, so this is not a weaker test.
4. **Acceptance through the real path.** Drive a fake ACP agent through the bridge (`crates/polyclave-adapters/tests/acp_bridge.rs` already has fake-agent harnesses; the mcode fixture `tests/fixtures/mcode/mcode-acp-runtime.py` is another model). The fake must be launched the way real vendors are, by a `/bin/sh` wrapper that `exec`s a differently named program. Under the Reviewer policy, the fake asks permission for an `edit`, receives the refusal, and then keeps going: it calls the host `submit_result` tool, or ends the turn normally with its review text. Assert three things: the turn completes, the review or result reaches the host, and the denied tool is reported. The fake must not create or change any file. The test fails on main `e77a8d9`, where the turn is cancelled.

**Review.** One `review_only` Run by `mcode` / `MiniMax-M4` / `max`, scoped to `e77a8d9..<head>`. Check that the acceptance test exists, goes through the production bridge, and would fail without the fix, and that no allowance widened.

**Checks.** Host gate: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `scripts/privacy-scan.sh`. CI must be green on macOS and Windows. After the merge, and with the user's OK, the merge reviewer repeats the real agy review_only write probe. The probe passes when the write is refused and the Run still submits its report.
