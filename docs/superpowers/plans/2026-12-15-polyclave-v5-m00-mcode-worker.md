# M00 · `m00-mcode-worker`: MiniMax-M4 as a coding Worker through `mcode acp`

**Decision (user, 2026-12-15).** "M4 的能力可以对标 deepseek flash 了，所有的角色都可以做了": MiniMax-M4 may take every role DeepSeek Flash takes (Worker, Reviewer, Hub/lead, Manager, PR Gate reviewer, council seat). Spec 31 records it. The roles come in two small jobs: this job (Worker), then `m00-mcode-hub` (Hub, PR Gate reviewer, council seat; outline at the end, detailed after this job merges).

**Starting point.** `m00-mcode-acp` merged (`94edb8e`, fix `829a6c3`): `mcode acp` runs behind the host ACP bridge with `MINIMAX_DATA_DIR` set to `isolated-homes/mcode`, the user is signed in there, and a real `review_only` Run on MiniMax-M4 returned a valid verdict (`r94bb7395`). Dispatch refuses mcode unless `review_only` is true (`crates/polyclave-core/src/runs.rs`, `bins/polyclaved/src/lead_mcp_tools.rs`), the runner calls only `mcode_acp_reviewer`, and the mcode Seatbelt profile keeps the worktree read-only.

## Tasks

New Ticket, budget 6 Runs (three Workers, two reviews, one fix). Workers `agy` / `gemini-4-hydrogen-medium`. Reviews, both `review_only` over the whole branch: `claude` / `claude-sonnet-5-5` (`medium`), and `mcode` / `MiniMax-M4` as a second reviewer. Compare the two verdicts in the report. Branch `lead/m00-mcode-worker` from the latest `main`, or Run result branches when the lead shell cannot create it. Workers never run the real `mcode`, never read `~/.minimax` or `~/.minimax-code`, and never run the installer. No new dependencies. No codex. Gemini commits end with the AGENTS.md co-author line.

The daemon must run a build at or after `829a6c3` for the mcode review Run.

### Task 1 · split the hub_api test file

Commit: `test(hub): split the hub_api tests before the file reaches the size limit`

Allowed paths: `bins/polyclaved/src/hub_api.rs` (module lines only), `bins/polyclaved/src/hub_api/tests.rs`, new test module files under `bins/polyclaved/src/hub_api/`, `HANDOFF.md`.

`bins/polyclaved/src/hub_api/tests.rs` is 399,875 bytes; `scripts/privacy-scan.sh` fails any file over 400,000 bytes, so Task 3 cannot add a test there. Move one coherent group of tests (for example the agy, dsh and mcode vendor tests, with the helpers only they use) into a new sibling module. Move code only: no test is renamed, changed, removed or skipped, and shared helpers stay where both modules can reach them. Record the `cargo test -p polyclaved --bin polyclaved` count before and after in the report; it must be the same. Each resulting file stays under 300,000 bytes.

### Task 2 · an mcode Worker command and Worker sandbox profile

Commit: `feat(adapters): drive mcode acp as a coding Worker`

Allowed paths: `crates/polyclave-adapters/src/mcode.rs`, `crates/polyclave-adapters/src/claude.rs` (the mcode profile only), `crates/polyclave-adapters/src/lib.rs` (re-exports only), `crates/polyclave-adapters/tests/worker.rs`, `crates/polyclave-adapters/tests/acp_bridge.rs`, `crates/polyclave-adapters/tests/fixtures/mcode/`, `HANDOFF.md`.

1. Add `mcode_acp_worker(ctx, bridge, isolation)` beside `mcode_acp_reviewer`, shaped like `agy_acp_worker`: `PermissionPolicy::Worker`, the staging tmp dir as an added dir, `ctx.thread` passed as the resume id, the same data dir, sign-in check, `.mcp.json` refusal, environment and host-MCP injection as the Reviewer. Share the common setup; do not copy it.
2. The Seatbelt profile tells the two roles apart. Worker: the worktree is writable (its `.git` stays denied, as for every vendor), plus the data dir, staging tmp, scratch and the launcher's `.mcode-active` directory (`mcode_active_dir`, `829a6c3`). Reviewer: unchanged; every existing Reviewer profile test passes as it is. `~/.minimax` stays denied for both.
3. Document in `mcode.rs` which role gets which writes.

**Acceptance.** A real `sandbox-exec` test for the Worker profile: writes to the worktree, the data dir and `.mcode-active` succeed; writes to `.git`, the install root and `~/.minimax` fail, and reading `~/.minimax` fails. A bridge test with the fake mcode: a write permission request is allowed once under the Worker policy and still denied under the Reviewer policy. Each test must fail if its rule is removed.

### Task 3 · dispatch mcode Worker Runs

Commit: `feat(hub): allow mcode as a coding Worker`

Allowed paths: `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/src/runs.rs`, `crates/polyclave-core/tests/worker.rs`, `bins/polyclaved/src/lead_mcp_tools.rs`, the hub_api test modules from Task 1, `crates/polyclave-adapters/tests/fixtures/mcode/`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. The runner launches `mcode_acp_worker` for a Run that is not `review_only` and `mcode_acp_reviewer` for one that is.
2. Remove the "mcode only for `review_only`" refusal in `runs.rs` and `lead_mcp_tools.rs`. mcode Workers deliver through host staging like agy (`uses_host_staging` is already true).
3. The test `mcode_non_review_dispatch_is_refused_and_creates_no_run` is in `main` and encodes the old rule. Replace it with a test that a non-review mcode dispatch creates a Run on the Worker command. The commit body names the old test and gives the reason: the user's decision of 2026-12-15 above. No other existing assertion changes.

**Acceptance through the real path.** A `hub_api` test dispatches a Worker Run to the fake mcode, the way real vendors launch: a `/bin/sh` wrapper that `exec`s a differently named script and leaves a long-lived helper child. The fake edits a file in the worktree and calls `submit_result`. The Run reaches `done` with a result commit holding that edit, inside the Ticket's allowed paths. The `review_only` mcode test still passes. Every wait has a deadline. The test must fail without step 1 or step 2.

### Task 4 · real check (merge reviewer, host)

After the merge: rebuild and restart the daemon, then one real Worker Run on MiniMax-M4 with a one-file change the merge reviewer chooses (for example a doc wording fix), under its own Ticket. Record the model, wall time, corrections, the result commit, and any write the sandbox refused, in `HANDOFF.md` and spec 31. MiniMax quota needs no separate approval (user, 2026-12-15).

## Next job (outline) · `m00-mcode-hub`

Detailed after this job merges, from what Task 4 shows.

- mcode as a CLI Hub provider (lead and Manager): the ACP bridge with `PermissionPolicy::HostToolsOnly`, as the agy Hub does (`crates/polyclave-hub/src/cli_provider.rs`, today `Vendor::Mcode => return Err(Error::Profile)`); a `mcode_cli` provider profile the user can pick; native session resume through ACP `session/load` or `session/resume`, else host-context continuation.
- mcode as a one-shot PR Gate reviewer (`DenyAll`, as `agy_one_shot_reviewer`) and as a council seat.
- The UI lets the user choose mcode wherever it lets them choose dsh.
- Skills sync (evolution) stays off for mcode until its skills format is known.

## Not in this job

- Hub, Manager, PR Gate reviewer and council seat (next job).
- MiniMax Code native history import (M10).
- Changes to `minimax::run_text`, the agy unified-login fix, and mcode's dependence on Homebrew Node.
