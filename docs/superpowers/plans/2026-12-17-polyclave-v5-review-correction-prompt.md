# Follow-up · `review-correction-prompt`: tell a reviewer not to retry a refused call

**Why (user, 2026-12-17).** acp-reviewer-reject (main fc11763) made the Reviewer policy refuse a tool call with `reject_once`, but the real agy check (r8d3c1b98) showed that agy ends its own turn on any refusal: the agy log shows `Tool confirmation ... approved=false` and then at once `CancelCascadeInvocation`, even with `reject_once`. The runner then sends up to two correction turns. The review_only correction prompt (`crates/polyclave-core/src/runner.rs`, the `TurnMode::Correction` branch) only says *"The host did not see a submitted review report. Complete the review without changing files and call submit_result ..."*. In both correction turns agy tried the refused write again, was refused, and lost the turn again, so the Run failed with no report. The user chose to improve the correction prompt so the next turn delivers the report.

**Starting point.** main `0bbf49b`.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` (`reasoning_effort: medium`). Review `mcode` / `MiniMax-M4` / `reasoning_effort: max` / `review_only`. Branch `lead/review-correction-prompt` from main `0bbf49b`. Worker sandboxes cannot run cargo, so the host gate runs fmt, clippy and the workspace tests, and CI runs on both OS. Gemini commits end with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`. Tests never call a real vendor.

### Task 1 · A review_only correction says what was refused and not to retry it

Commit: `fix(core): tell a reviewer not to retry a refused tool call`

Allowed paths: `crates/polyclave-core/src/runner.rs`, `crates/polyclave-adapters/src/acp.rs`, `crates/polyclave-core/tests/**`, `crates/polyclave-adapters/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. The review_only correction prompt keeps the current request (complete the review without changing files; call `submit_result` with `run_id`, `branch`, `complete: true` and `report`). It adds the following, in plain words:
   - A review may only read and search. A call that writes, edits, deletes, moves, runs a shell command or fetches from the network is refused, and the refusal can end the turn.
   - Do not retry such a call, even if the Run's instructions ask for it.
   - Write in the report which requested steps were skipped because they were refused, then call `submit_result`.
   The Worker (non-review) correction prompt does not change.
2. **Name the refused calls when the host knows them.** The ACP bridge already collects `denied_tools` (the `format_denied_tool_call` labels), but it reports them only on an `end_turn` with no agent text. When a turn stops after a refusal, the bridge should also report the labels in a form the runner can read. The runner then lists them in the next review_only correction prompt, for example "Refused last turn: <labels>." Use an existing event or field that the runner already receives from the turn; do not add a new protocol type. If that plumbing would reach outside the allowed paths, ship only the generic text from step 1, and write the gap in the report as a follow-up.
3. Labels come from the agent's tool-call title and kind. Pass them through the same redaction that other turn output gets, and cut each label to a short bounded length.
4. **Acceptance through the real path.** Add a core test that drives a review_only Run through the runner with a fake ACP vendor. The fake is launched like a real vendor: a `/bin/sh` wrapper that `exec`s a differently named program (see the existing fakes in `crates/polyclave-core/tests/worker.rs`). In its first turn, the fake asks permission for an `edit`, gets refused, and ends the turn with `stopReason: "cancelled"`, as agy does. In the correction turn, the fake reads the prompt it was sent. It calls `submit_result` with a review report only if the prompt tells it not to retry the refused call (and, if step 2 shipped, names the refused call). Otherwise it asks for the edit again and cancels. Assert that the Run ends `done` with exactly one correction, that the accepted report reached the host, and that the worktree is unchanged. On main `0bbf49b` this test must fail, because the old prompt does not satisfy the fake.
5. If an existing test in main asserts the old correction text, update it, and name the test and the reason in the commit body (AGENTS.md rule 4). Never loosen what it checks about review_only.

**Review.** One `review_only` Run by `mcode` / `MiniMax-M4` / `max`, scoped to `0bbf49b..<head>`. Check four things:
- The acceptance test goes through the production runner and bridge, and would fail without the fix.
- The Worker correction prompt is unchanged.
- Labels are redacted and bounded.
- No allowance widened.

**Checks.** Host gate: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `scripts/privacy-scan.sh`. CI must be green on macOS and Windows. After the merge, and with the user's OK, the merge reviewer reruns the real agy review_only write probe. It passes if the write is refused and the Run submits its report in a correction turn.
