# M00 · `m00-mcode-hub`: MiniMax-M4 as Hub, Manager, PR Gate reviewer and council seat

**Decision (user, 2026-12-15).** MiniMax-M4 may take every role DeepSeek Flash takes, and needs no further model evaluation: "不用继续测试m4模型了，可以直接接入了". This job adds the remaining roles after [m00-mcode-worker](2026-12-15-polyclave-v5-m00-mcode-worker.md). Start it after that job merges: it needs that job's split of `bins/polyclaved/src/hub_api/tests.rs`.

**Starting point.** mcode runs behind the host ACP bridge (`AcpBridgeOptions`, `AcpAgent::Mcode`, `crates/polyclave-adapters/src/acp.rs`) as Reviewer and Worker, with `MINIMAX_DATA_DIR` as its data directory. The Hub refuses mcode today: `crates/polyclave-hub/src/cli_provider.rs` returns `Error::Profile` for `Vendor::Mcode` in the environment and argument builders, the one-shot PR Gate reviewer has no mcode branch (`bins/polyclaved/src/hub_api.rs`, `run_agy_one_shot` is the agy model), there is no built-in `mcode_cli` profile, and the UI vendor lists stop at `dsh`.

**Prerequisite (user, before Task 3).** The Hub and one-shot reviewer use `<state_dir>/hub-homes/<vendor>` (`prepare_hub_home`), separate from the Worker home. The user signs in there once: `MINIMAX_DATA_DIR="$HOME/Library/Application Support/polyclave/hub-homes/mcode" ~/.minimax-code/bin/mcode login --region cn`. Nothing is copied between data dirs.

## Tasks

New Ticket, budget 5 Runs (two Workers, one review, up to two fixes). Workers `agy` / `gemini-4-hydrogen-medium`; review `claude` / `claude-sonnet-5-5` (`medium`, `review_only`). Branch `lead/m00-mcode-hub` from the latest `main`, or Run result branches when the lead shell cannot create it. Workers never run the real `mcode`, never read `~/.minimax` or `~/.minimax-code`, and never run the installer. No new dependencies. No codex. Gemini commits end with the AGENTS.md co-author line.

### Task 1 · mcode as a CLI Hub (lead and Manager)

Commit: `feat(hub): run mcode as a CLI Hub through the ACP bridge`

Allowed paths: `crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-adapters/src/acp.rs` (only if the bridge needs a Hub option it lacks), `crates/polyclave-adapters/src/mcode.rs`, `crates/polyclave-adapters/src/lib.rs` (re-exports only), `crates/polyclave-store/src/hub.rs`, `crates/polyclave-store/src/role_presets.rs`, `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api.rs`, the hub_api test modules, `bins/polyclaved/tests/dsh_hub.rs` (only if a shared helper there must learn mcode), `crates/polyclave-adapters/tests/fixtures/mcode/`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. In `cli_provider.rs`, launch an mcode Hub turn through the ACP bridge as the agy Hub does: `AcpAgent::Mcode`, data dir = the provider's Hub home (`hub-homes/mcode`), cwd = the turn scratch dir, `PermissionPolicy::HostToolsOnly`, the host MCP server through `session/new` only, the model from the claim unless it is empty or `default`, and `strict_resume` true with the conversation's native thread. Remove the `Error::Profile` arms for mcode. The environment follows the mcode Worker (`MINIMAX_DATA_DIR`, `POLYCLAVE_MCP_TOKEN`; `MAVIS_DATA_DIR`, `MINIMAX_PROFILE` and `MAVIS_PROFILE` removed). The `.mcp.json` refusal applies to the scratch dir.
2. When the Hub home is not signed in, the turn fails with an error that names the login command for that directory.
3. Add a built-in Hub provider profile `builtin-mcode` (kind `mcode_cli`), seeded the way `builtin-agy` and `builtin-dsh` are, and let role presets use vendor `mcode` for every role. It is not a default for any role.
4. Manager turns use the same launch; whatever the Manager flag changes for agy (`self.manager`) applies to mcode the same way.

**Acceptance through the real path.** A test drives a Hub turn on the fake mcode (`/bin/sh` wrapper that `exec`s a differently named script with a long-lived helper child) through the supervisor: the bridge receives exactly one MCP server, the host's; a host tool call is allowed and any other permission request cancelled; the reply text reaches the session; a second turn resumes the native thread; cancelling the turn reaps the whole group. A store test shows `builtin-mcode` seeded and an mcode role preset saved. Each test fails if its rule is removed.

### Task 2 · mcode as PR Gate reviewer, council seat and UI choice

Commit: `feat(hub): offer mcode as PR Gate reviewer, council seat and role choice`

Allowed paths: `bins/polyclaved/src/hub_api.rs`, the hub_api test modules, `crates/polyclave-hub/src/council.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `apps/polyclave-app/ui/src/views/settings.ts`, `apps/polyclave-app/ui/src/views/flows.ts`, `apps/polyclave-app/ui/src/state/store.ts`, `apps/polyclave-app/ui/src/i18n.ts` (only if a new label needs a string), the UI browser tests under `apps/polyclave-app/ui/tests/`, `DESIGN.md` (only if the change touches a documented control), `HANDOFF.md`, `PLAN-ISSUES.md`. Added 2026-12-16 after Run rcad1ba32 stopped on the store: `crates/polyclave-store/src/stage2.rs` (the `council_proposals.vendor` and `pr_reviews.reviewer_vendor` CHECKs gain `mcode`, in the create statements and in the existing rebuild near line 2534), `crates/polyclave-store/src/writer.rs` (a table-rebuild migration for existing databases if `stage2::upgrade` does not already rebuild them, following the pattern of `upgrade_runs_vendor`), and `crates/polyclave-store/tests/store.rs` (a migration test that opens a database with the old CHECKs and rows, keeps every row, and then accepts `mcode`). A grep on 2026-12-16 found no other vendor CHECK without `mcode`.

1. One-shot PR Gate reviewer: an mcode branch beside `run_agy_one_shot`, through the ACP bridge with `PermissionPolicy::DenyAll`, the Hub home, the same timeout and cancel handling, and the same outcome parsing.
2. Council: mcode can hold a seat wherever dsh can.
3. UI: add `mcode` (label `MiniMax`) to the vendor lists in `settings.ts` (role presets) and `flows.ts` (Worker vendor and the second list there). No other UI change.

**Acceptance.** A hub_api test runs a one-shot mcode review on the fake mcode and parses its outcome; a stalled fake is timed out and its group reaped. A council test seats mcode. A browser test picks MiniMax in the role preset and Worker vendor controls and checks the saved value; check 1440 and 375 px for overflow. Run the UI checks from AGENTS.md rule 3.

### Task 3 · real launch check (merge reviewer, host)

After the merge and the user's sign-in in `hub-homes/mcode`: rebuild and restart the daemon, then one real Hub turn and one real one-shot PR Gate review on MiniMax-M4. This checks the Polyclave path (sandbox, login dir, resume), not the model. Record anything refused and the outcome in `HANDOFF.md`.

## Not in this job

- Skills sync (evolution) for mcode, until its skills format is known.
- MiniMax Code native history import (M10).
- Making mcode the default for any role. The user chooses it per role.
