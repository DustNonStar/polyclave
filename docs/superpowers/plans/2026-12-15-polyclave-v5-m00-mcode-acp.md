# M00 · `m00-mcode-acp`: MiniMax-M4 as a read-only Reviewer through `mcode acp`

**Goal.** Let Polyclave dispatch a `review_only` Run to MiniMax-M4 through the MiniMax Code CLI's ACP entry (`mcode acp`), the way `agy acp` runs today. Reviewer only. Worker, Hub and Manager roles stay off (spec 31, M09: read-only capability first).

**Why now.** `m00-mmx-text` (merged `2ec0ddb`) gives a text-only path, but a long review on it hits two limits: a non-streaming `mmx` request fails after 300 s, and no tools means the model cannot read the repository. On 2026-12-15 M4 passed the blind [C1 eval](../evals/2026-12-08-c1-cleanup-bug.md) in the MiniMax Code desktop app, with read-only tools in an isolated repo. A Polyclave Reviewer needs the same shape: a session with tools, the host MCP server, and nothing else.

## Facts known on 2026-12-15 (from the installed app bundle, no inference sent)

- MiniMax Code 3.1.26 refers to a CLI `mcode` with an interactive TUI, `mcode exec` (`--mode standard|lightweight`) and `mcode acp`. The app's public CLI installer URL is `https://filecdn.minimax.chat/public/install.sh`; the remote launcher path is `.minimax/packages/app-server-daemon/bin/mcode`.
- The local runtime reads the session's project `.mcp.json`, and the desktop, TUI, `mcode exec` and `mcode acp` share this behaviour. A Reviewer must not load the repository's own `.mcp.json` or the user's `~/.minimax/mcp.json`; only the host MCP server is allowed.
- User state lives under `~/.minimax/` (`auth/`, `sessions/`, `config.yaml`, `mcp.json`, `bin/`). `mcode` is not on `PATH` on this machine yet.

## Prerequisites (before any Worker Run)

- **P1 (user).** Install `mcode` with the official installer, and sign it in to the MiniMax subscription with its own supported login. Nobody else runs the installer or handles the login.
- **P2 (merge reviewer, no inference).** On the host, record in spec 31 under "mcode 入口核对":
  - `mcode --version`, and the full `mcode acp --help` and `mcode exec --help` output;
  - how to choose the model and reasoning level;
  - how to point the CLI at an isolated home or config directory, and whether login works from that directory without copying credentials (as agy's `--gemini-dir`);
  - how to stop project and user MCP config from loading;
  - whether ACP `session/new` accepts `mcpServers`;
  - the ACP methods it implements (`initialize` capabilities, `session/prompt`, `session/cancel`, permission requests).
  
  If P2 shows that a Task below cannot be built as written, the merge reviewer updates this work list before dispatch.
- P1 done 2026-12-15 (mcode 0.8.8). P2 done 2026-12-15: facts in spec 31; Task 1 below uses them. Still open before Task 3: the user signs in the isolated data directory once.
- The lead dispatches nothing from this list until `NEXT.md` says P1 and P2 are done.

## Tasks

New Ticket, budget 4 Runs (two Workers, one review, one fix). Workers `agy` / `gemini-4-hydrogen-medium`; review `claude` / `claude-sonnet-5-5` (`medium`, `review_only`). Branch `lead/m00-mcode-acp` from the latest `main`, or Run result branches when the lead shell cannot create it. Workers never run the real `mcode`, never read `~/.minimax/`, and never run the installer. No new dependencies. No codex.

### Task 1 · drive `mcode acp` through the host ACP bridge

Commit: `feat(adapters): drive mcode acp through the host ACP bridge`

Allowed paths: `crates/polyclave-adapters/src/acp.rs`, `crates/polyclave-adapters/src/mcode.rs` (new), `crates/polyclave-adapters/src/lib.rs` (mod line and re-exports only), `crates/polyclave-adapters/tests/acp_bridge.rs`, `crates/polyclave-adapters/tests/fixtures/mcode/` (new), `HANDOFF.md`.

1. The bridge today launches `agy acp --gemini-dir <home>` (`acp.rs` `BridgeOptions`, spawn near line 1292). Make the child agent a choice, agy or mcode. The mcode launch is `<mcode> acp` with `MINIMAX_DATA_DIR` set to the isolated home (P2, spec 31); `MAVIS_DATA_DIR`, `MINIMAX_PROFILE` and `MAVIS_PROFILE` are removed from its environment. Keep the agy bridge arguments as they are: existing tests must pass unchanged.
2. Inject the host MCP server only through ACP `session/new` `mcpServers`, with the token from `POLYCLAVE_MCP_TOKEN`, as for agy. Write no MCP config to disk. The isolated data directory keeps the user's `~/.minimax/mcp.json`, config and plugins out. mcode always loads the session cwd's `.mcp.json` and has no switch for it, so the Reviewer refuses to start, with a clear error, when the worktree root holds a `.mcp.json`.
3. Reviewer permission policy: read tools allowed, every write, shell-mutating or network permission request denied. Use the existing `PermissionPolicy` if it fits; otherwise add a reviewer policy and test it.
4. `mcode_acp_reviewer(ctx, bridge, isolation)` in `mcode.rs` builds the `WorkerCommand` through `verified_worker_command_for`, as `agy_acp_worker` does. Its data directory is a fixed Polyclave-owned directory under the state dir (for example `isolated-homes/mcode`), created private, and signed in once by the user with `MINIMAX_DATA_DIR=<that dir> mcode login`. Nothing is copied or linked from `~/.minimax`. If the directory is not signed in, the Run fails with an error that names that command.
5. Select the model through ACP (`session/set_model`, or `session/set_config_option` for the reasoning level) with the ids the real session reports; the fake mirrors that shape, and the merge reviewer confirms the ids in Task 3.

**Acceptance through the real path.** Add a fake `mcode`: a `/bin/sh` wrapper that `exec`s a differently named script implementing the minimal ACP methods and leaving a long-lived helper child. Run it end to end through the bridge as the real launch does. Tests:
- `session/new` received exactly one MCP server, the host's, with the token, and no other config was read;
- a prompt returns the agent's text and the final event;
- a write permission request is denied and a read request allowed;
- `session/cancel` and host timeout kill and reap the whole group, helper included;
- the agy bridge tests still pass unchanged.

Each test must fail if its rule is removed; the review Run checks this.

### Task 2 · allow mcode only as a `review_only` Reviewer

Commit: `feat(hub): allow mcode as a read-only Reviewer`

Allowed paths (complete list, corrected 2026-12-15 after Run r079f0fe8 stopped on missing paths): every file that matches on `Vendor` today, so adding a variant compiles: `crates/polyclave-proto/src/dto.rs`, `crates/polyclave-proto/src/model_vendor.rs`, `apps/polyclave-app/ui/src/generated/proto.ts` (regenerated), `crates/polyclave-adapters/src/lib.rs`, `crates/polyclave-adapters/src/mcode.rs`, `crates/polyclave-adapters/src/claude.rs`, `crates/polyclave-adapters/src/dsh.rs`, `crates/polyclave-adapters/tests/worker.rs`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/tests/worker.rs`, `crates/polyclave-core/tests/recovery.rs`, `crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-hub/src/council.rs`, `crates/polyclave-hub/src/evolution.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-store/src/role_presets.rs`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/tests/dsh_hub.rs`, `apps/polyclave-app/ui/src/state/store.ts` (`vendorLabel` only: `mcode` → `MiniMax`), `HANDOFF.md`, `PLAN-ISSUES.md`; added after Run r64d0aba2 stopped on the store: `crates/polyclave-store/src/schema.sql` (the `provider_profiles.kind` and `runs.vendor` CHECKs gain `mcode_cli` and `mcode`), `crates/polyclave-store/src/writer.rs` (a table-rebuild migration for existing databases, following the `agy_cli`/`dsh_cli` migration of `a348818`), `crates/polyclave-store/src/hub.rs` (kind ↔ vendor mapping only; no built-in Hub profile for mcode), `crates/polyclave-store/tests/store.rs` (migration test from the current schema with existing rows kept), `crates/polyclave-core/src/runs.rs`, `bins/polyclaved/src/main.rs` (resolve `mcode` on `PATH`, else `~/.minimax-code/bin/mcode`), `bins/polyclaved/src/lead_mcp_tools.rs` (accept `mcode` only for `review_only`), and `crates/polyclave-adapters/src/claude.rs` (the mcode Seatbelt profile, see the early-check items). In files other than dto, model_vendor, runner, hub_api and the tests, add only the match arm the compiler needs: mcode has no skills sync, no council seat, no Worker capability, and no UI selector. Existing tests may gain an `mcode` case; no existing assertion may be weakened. If yet another file must change, stop and write it in `PLAN-ISSUES.md`.

1. Add `Vendor::Mcode` and map MiniMax model ids to it. It is not a default for any role.
2. `dispatch_run` accepts `mcode` only with `review_only: true`. Any other use is refused with a clear error, before a Run row is created.
3. The review verdict parsing and `valid_review` rules are the same as for other Reviewers.

**Acceptance.** A `hub_api` test dispatches a `review_only` Run to the fake `mcode` from Task 1 and gets a valid verdict; a non-review dispatch to `mcode` is refused and creates no Run. Run the UI checks from AGENTS.md rule 3, since `proto.ts` changes.

### Task 3 · real check (merge reviewer, host, with the user's go)

After the merge review passes: one `review_only` Run on MiniMax-M4 through the real `mcode acp`, on a small range chosen by the merge reviewer. Record the model, reasoning level, wall time and usage (if shown) in `HANDOFF.md` and spec 31. This spends the subscription, so ask the user first.

## Not in this job

- mcode as Worker, Hub or Manager.
- MiniMax Code native history import (M10).
- The agy unified-login fix.
- Changes to `minimax::run_text` (its streaming and timeout follow-up is separate).
