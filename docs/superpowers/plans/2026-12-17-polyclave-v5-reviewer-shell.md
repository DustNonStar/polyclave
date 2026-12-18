# Follow-up · `reviewer-shell`: a read-only review may run existing checks, with network like Workers

**Why (user, 2026-12-17).** The design says a read-only review runs existing checks (24-verification §2). The audit item S3-C27 asked only that writes are refused. But a-blind-review (b59de54) shut the reviewer tools completely: claude gets `--tools Read,Glob,Grep` with `Bash` disallowed, the agy and mcode `PermissionPolicy::Reviewer` refuses `execute` and `fetch`, and dsh's shell refuses to run because it wants its own sandbox inside Seatbelt. In the real agy check rb0e7d363, the reviewer had to list cargo fmt, clippy, the tests and the privacy scan as skipped. The user decided (spec 22 and 24, 2026-12-17) that reviewers run commands and get the same network as Workers, while the worktree and `.git` stay read-only.

**What already holds.** The reviewer Seatbelt profile (`verified_reviewer_command_for`, `crates/polyclave-adapters/src/claude.rs`) keeps the worktree read-only and denies writes to `<worktree>/.git`. It allows writes to `staging/polyclave-tmp` and the turn scratch, and it already allows outbound 80, 443 and 53, plus the host MCP port (`allow_network: true`). A reviewer gets no dev ports. Without verified external isolation, claude, agy, dsh and mcode refuse a review_only launch. All of this stays.

**Starting point.** main `43684b2` or later.

## Dispatch

New Ticket, budget 4 Runs: two Workers, one review, one fix. Worker `agy` / `gemini-4-neon-medium` (`reasoning_effort: medium`). Review `mcode` / `MiniMax-M4` / `reasoning_effort: max` / `review_only`. Branch `lead/reviewer-shell` from the latest main. Worker sandboxes cannot run cargo, so the host gate runs fmt, clippy and the workspace tests, and CI runs on both OS. Gemini commits end with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`. Tests never call a real vendor.

### Task 1 · Reviewers may run commands and fetch, writes stay refused

Commit: `feat(adapters): let review_only Runs run commands and use the network`

Allowed paths: `crates/polyclave-adapters/src/**`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-adapters/tests/**`, `crates/polyclave-core/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. **claude reviewer** (`claude_reviewer_args`): add `Bash`, `WebFetch` and `WebSearch` to `--tools` and `--allowedTools`. Take `Bash` out of `--disallowedTools`, and keep `Edit,Write,MultiEdit,NotebookEdit` there. `--permission-mode` stays `default`, never `plan` and never bypass.
2. **agy and mcode** (`PermissionPolicy::Reviewer`, `crates/polyclave-adapters/src/acp.rs`): also allow `execute` and `fetch` with `allow_once`. Keep refusing `edit`, `delete` and `move` with `reject_once_or_cancel`, and refuse a missing or unknown kind. A command that writes into the worktree or `.git` is stopped by Seatbelt, not by the policy. Never select `allow_always` or `reject_always`.
3. **dsh reviewer**: dsh refuses to run a shell under `read-only` when it cannot start its own sandbox backend, and nested `sandbox-exec` is not permitted inside Seatbelt. Find the dsh setting that runs commands under the outer, host-verified Seatbelt instead. dsh Workers already run under Seatbelt, so check how their shell works. Use it only on the Seatbelt reviewer path. If dsh has no such setting, keep dsh read-only, write the gap in the report, and do not weaken the outer isolation.
4. **codex**: the codex reviewer keeps its native `sandbox_mode="read-only"`, which blocks build output. Do not change codex in this job. Write in the report what codex would need, for example `workspace-write` with writable roots limited to the private build directory, as a follow-up.
5. **Private build directory.** Every review_only launch gets `CARGO_TARGET_DIR` and `TMPDIR` (and `TMP`, `TEMP`) set to directories under the turn's own writable scratch (`staging/polyclave-tmp` or the turn scratch). The worktree's own `target/` is never written. Nothing outside the existing writable roots becomes writable. The runner's existing cleanup removes the directory with the turn.
6. **Acceptance through the real path.** Extend the host-only Seatbelt test `review_only_real_path_wrapper_blocks_worktree_and_git_writes_while_worker_writes` (`crates/polyclave-core/tests/worker.rs`), or add one beside it. A reviewer fake, launched by a `/bin/sh` wrapper that `exec`s a differently named program, runs a shell command that:
   - writes a file under `$CARGO_TARGET_DIR` (must succeed);
   - writes into the worktree root and into `.git` (both must fail);
   - connects to a loopback listener the test opens on a port outside the reviewer's allowed ports (must fail).
   The test asserts the outcome of each step and that the worktree is unchanged. Add adapter tests for each vendor's reviewer arguments and policy answers: claude `--tools` includes `Bash`, agy and mcode allow `execute` and `fetch` and refuse `edit`, `delete` and `move`. Add a profile test that the reviewer profile still has the outbound 443 rule and the `.git` write deny. These tests must fail on main.
7. Existing tests in main that assert the old reviewer tools may change only to the new expectation. Each one is named in the commit body with its reason (AGENTS.md rule 4). Keep every assertion about worktree and `.git` writes, fail-closed launch and `allow_always`.

### Task 2 · Tell the reviewer it may run existing checks

Commit: `feat(core): tell a review_only Run it may run existing checks`

Allowed paths: `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/tests/**`, `HANDOFF.md`.

1. The review_only start prompt (`worker_instructions`) keeps "do not modify or commit files" and the `submit_result` and `report_blocked` rules. It adds: the review may run the repository's existing checks and read public documentation online; build output goes to `$CARGO_TARGET_DIR` and the temporary directory; the report lists each check run, with its command and result, and each check that could not run, with the reason.
2. The correction prompts do not change.
3. Update `review_only` prompt tests and add one for the new sentence. Any changed main test is named in the commit body.

**Review.** One `review_only` Run by `mcode` / `MiniMax-M4` / `max`, scoped from the base to `<head>`. Check five things:
- The Seatbelt acceptance test exists, goes through the production launch, and would fail without the change.
- Worktree and `.git` writes are still refused on every vendor.
- No reviewer selects `allow_always`.
- Normal Workers, Hub and one-shot PR Gate or council launches are unchanged.
- No main test was weakened.

**Checks.** Host gate: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `scripts/privacy-scan.sh`. CI must be green on macOS and Windows. After the merge, and with the user's OK, the merge reviewer runs one real review_only Run each on claude, agy and dsh. Each must run `cargo fmt --all -- --check` (or another quick existing check) and report its result, while a write into the worktree is still refused.
