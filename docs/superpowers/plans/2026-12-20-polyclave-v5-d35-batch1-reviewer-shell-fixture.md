# D35 Batch 1: Fix macOS Reviewer Shell Fixture & Deterministic Redactor Tail Tests

- **Date**: 2026-12-20
- **Controller**: Gemini App Neon (External Lead)
- **Design basis**: [D35 §3](../../specs/v5/35-external-reviewer.md), [open-follow-ups-2026-12-20.md](../../../handoff/open-follow-ups-2026-12-20.md)
- **Base**: `main` (post-`f0b29aa`)
- **Allowed paths**: `crates/polyclave-core/tests/worker.rs`

## Problem summary

`review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback` in `crates/polyclave-core/tests/worker.rs` failed intermittently on macOS CI (check `50604254887` at `3a0e4c0`, MCode emitted `loopback=denie` instead of `loopback=denied`).

Root cause:
1. Each turn creates a fresh random hex MCP token (`Uuid::new_v4().simple()`). `Redactor::push` buffers any trailing suffix that matches a prefix of that token (such as a trailing `d` when the token starts with `d`).
2. `TurnRunner`'s stdout reader only sets `pending_end = true` on `AgentEvent::Finished { success: true }`, and only flushes `answer.finish(&stdout_secrets)` on EOF when `code == 0 && !cancel` (emitting the flushed tail as a subsequent `AgentEvent::TextDelta`).
3. The fake vendor wrappers in `review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback` emit only a text frame and exit `0` without emitting each vendor's native success frame, so any turn whose random token starts with `d` drops the trailing `d`.
4. Even with a native success frame, the flushed tail arrives in a second `AgentEvent::TextDelta`, while the test currently checks `events.iter().any(|t| t == &expected)` (assuming a single unsplit delta) across multiple turns without per-turn boundaries.

## Tasks

### Task 1: Fix fake vendor wrappers and per-turn reassembly in `review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback`
1. Update the fake vendor wrappers in `review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback` to emit each vendor's genuine native success frame (matching `crates/polyclave-adapters` parsers) right after the text frame:
   - `claude` (`parse_claude`): `{"type":"result","subtype":"success","is_error":false}`
   - `agy` / `mcode` (`parse_agy`): `{"event":"result","result":{"status":"OK"}}`
   - `dsh` (`parse_dsh`): `{"type":"final","sessionId":"fake-shell-dsh","reason":{"kind":"completed"}}`
2. Reassemble `AgentEvent::TextDelta` **per single turn** (delimited by `AgentEvent::Finished { .. }` or turn boundary, never concatenating across retries/corrections) and assert that at least one complete single-turn text for each vendor equals `expected` (preserving the exact `expected` string with `loopback=denied`).
3. Preserve all existing assertions unchanged:
   - `CARGO_TARGET_DIR` outside worktree and writable
   - worktree write denied (`!wt.join("shell-worktree-probe.txt").exists()`, `!wt.join("target").exists()`, `git status --porcelain` empty)
   - `.git` dir and `.git` pointer write denied
   - blocked loopback listener untouched (`WouldBlock`)
   - per-turn scratch cleanup (`state/tmp/worker-*` empty)

### Task 2: Add deterministic synthetic-prefix tail release & fail-closed tests in `crates/polyclave-core/tests/worker.rs`
Without weakening `Redactor` or relaxing prefix matching, add deterministic tests exercising the real `TurnRunner` stdout pipeline using the turn's actual `POLYCLAVE_MCP_TOKEN` prefix (e.g. `token[:1]` and `token[:3]`) so the trailing bytes **always** trigger `Redactor` prefix buffering:
1. **Positive test (release on clean completion)**: A fake wrapper emits text ending in `token[:1]` (and a case ending in `token[:3]`), emits a genuine native success frame (`{"type":"turn.completed"}` for Codex), and exits `0`. Verify:
   - The buffered short tail is flushed on EOF + exit `0` (may arrive as a second `TextDelta`).
   - Reassembling `TextDelta` for a single turn recovers the exact expected string including the trailing prefix characters.
   - No full token or secret leaks into events or ledger.
2. **Negative tests (fail-closed — undecided tail MUST NOT be released)**:
   - **Missing success frame**: Fake emits text ending in `token[:3]` (and `token[:1]`) and exits `0` without a native success frame -> buffered tail is NOT emitted.
   - **Non-zero exit**: Fake emits text ending in `token[:3]`, emits a native success frame, and exits non-zero -> buffered tail is NOT emitted.
   - **Cancelled turn**: Fake emits text ending in `token[:3]`, emits a native success frame, signals a loopback barrier so `runner.cancel(&run.id)` cancels the turn before exit -> buffered tail is NOT emitted.

## Hard rules & acceptance criteria

- Do **not** weaken existing tests or relax `Redactor` / prefix matching.
- Do **not** modify production code (`crates/polyclave-core/src/runner.rs` or `crates/polyclave-adapters/`). Stay strictly inside `crates/polyclave-core/tests/worker.rs`.
- In the commit message body, explicitly name `review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback` and explain why it was modified (per `AGENTS.md` rule 4).
- Run targeted tests on macOS:
  - `cargo test -p polyclave-core --test worker review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback -- --nocapture`
  - Run all newly added deterministic redactor-tail tests.
  - `cargo test -p polyclave-core --test worker` (full `worker` integration suite)
  - `cargo clippy -p polyclave-core --tests -- -D warnings`
  - `cargo fmt --all -- --check`
