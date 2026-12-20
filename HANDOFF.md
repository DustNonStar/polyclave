# HANDOFF

How this file works (user, 2026-12-16): it holds this index, the current state, the current job and the last merged job, in full. At each merge the merge reviewer moves older job sections verbatim into `docs/handoff/<phase>-<dates>.md` and adds them to the index below. Workers and the lead only append reports at the end, as before.

## Archive index

| Phase | Dates | File |
|---|---|---|
| Phase 1 to Batch 7 (v4 history, Node archive era) | 2026-11-25 – 12-02 | [phase1-batch7-2026-11-25_12-02.md](docs/handoff/phase1-batch7-2026-11-25_12-02.md) (was `docs/handoff-2026-11.md`) |
| Batch 8, Hub infrastructure and the gate pipeline | 2026-12-04 – 12-08 | [batch8-hub-gate-pipeline-2026-12-04_12-08.md](docs/handoff/batch8-hub-gate-pipeline-2026-12-04_12-08.md) |
| 8.2 Hub chat, agy ACP, 8.3 project delete, 8.4 CLI edition | 2026-12-08 – 12-09 | [hub-chat-agy-acp-cli-2026-12-08_12-09.md](docs/handoff/hub-chat-agy-acp-cli-2026-12-08_12-09.md) |
| M00: pre-Batch-9 docs and MiniMax onboarding (mmx, mcode ACP/Worker/Hub/perm) | 2026-12-14 – 12-16 | [m00-docs-minimax-2026-12-14_12-16.md](docs/handoff/m00-docs-minimax-2026-12-14_12-16.md) |
| A-class batch 1–6 integration, agy login fixes, Windows CI and tests, dsh effort | 2026-12-16 – 12-17 | [integration-a-class-2026-12-16_12-17.md](docs/handoff/integration-a-class-2026-12-16_12-17.md) |
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement, reviewer MCP isolation, mcode reviewer tools, dsh MCP filter for every role, mcode reviewer allowlist, A-class group 3 stop evidence, stall watch, Windows stall test timeout, A-class group 5a recovery and 5b configuration/notifications | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |
| Manager acceptance, grouped receipts, squash settlement, Hub refusals and DSH discovery | 2026-12-19 | [manager-m02-2026-12-19.md](docs/handoff/manager-m02-2026-12-19.md) |

### Sections by file

**[batch8-hub-gate-pipeline-2026-12-04_12-08.md](docs/handoff/batch8-hub-gate-pipeline-2026-12-04_12-08.md)**
- 2026-12-04 — Batch 8: one Hub per project, model-vendor heterogeneity, revise limit two with the reviewer's report
- 2026-12-04 — Sidebar cleanup: unique project labels, hidden projects, and an honest "Needs you" count (`dot/sidebar-cleanup`)
- Merge review: dot/sidebar-cleanup (Claude, 2026-12-05)
- 2026-12-05 — Hub hygiene: desktop PUT, message order, confirm a failed Run, withdraw, turn budgets, orphan processes, token in the log (`dot/hub-hygiene`)
- 2026-12-05 — Hub turn liveness: a turn ends by activity, not by a wall clock (`dot/hub-turn-liveness`)
- Merge reviewer verdict — hub-turn-liveness (2026-12-06): MERGED
- 2026-12-06 — CI noise: docs-only pushes skip the gate, the two flaky tests fixed, pushes at milestones (`dot/ci-noise`)
- Merge reviewer verdict — ci-noise (2026-12-06): MERGED
- 2026-12-06 — The lead as secretary: turns that start while Runs run, one claim for every queued message, a concurrency cap (`dot/hub-secretary-loop`)
- Blocker on `dot/worker-sandbox`: a test fixture wrote the user's real dsh login
- 2026-12-06 — Worker sandbox: loopback and dev ports, separate homes, one credential per vendor (`dot/worker-sandbox`)
- Merge reviewer verdict — worker-sandbox (2026-12-06): MERGED
- 2026-12-06 — hub-home-migrate: a vendor's Hub session state follows it into its own home (`dot/hub-home-migrate`)
- 2026-12-06 — agy-loopback: agy does not need outbound loopback either (`dot/agy-loopback`)
- 2026-12-07 — hub-migrate-hub-only: the Hub's own session state, once per vendor (`dot/hub-migrate-hub-only4`)
- 2026-12-07 — run-cleanup: a finished Run leaves no build output, and a full disk refuses a dispatch (`dot/run-cleanup`)
- 2026-12-07 — hub-readonly-tools: the read-only view a Hub needs, on any vendor (`dot/hub-readonly-tools`)
- Merge review: hub-local-git (2026-12-07)
- ci-flake
- gate-review (gate-pipeline job A)
- gate-local (gate-pipeline job B)
- reviewer-claude (docs-only)
- gate-sandbox (gate-pipeline job B2)
- Job report: gate-sandbox
- Verdict: codex-tier docs (r709b1502, 67d7b08) — merge reviewer, 2026-12-08
- gate-cleanup — lead ready line (e74d143)
- Job report: gate-cleanup (job C)
- gate-cleanup — lead ready line (9803d11)
- Verdict: gate-cleanup — merge reviewer, 2026-12-08
- codex-tier — lead report (80ed862)
- Verdict: codex-tier — merge reviewer, 2026-12-08

**[hub-chat-agy-acp-cli-2026-12-08_12-09.md](docs/handoff/hub-chat-agy-acp-cli-2026-12-08_12-09.md)**
- 8.2 job A — hub-chat-fixes
- 8.2 job B — hub-chat-layout (spec decision 48, option A)
- agy-acp-1526 (agy 1.5.26 host MCP permission kind and login token sync)
- agy-acp-capture (agy 1.5.26 real permission payload)
- Merge reviewer handover (2026-12-09, Claude quota out; next merge reviewer: an agy Neon session, then Claude again after the 5-hour reset)
- 8.3 project-delete — delete a project and its Polyclave-owned files (`lead/project-delete`)
- 8.4a cli-daemon-lifecycle — daemon metadata, status/stop, mcp-lead autostart, and macOS launchd service (`lead/cli-daemon-lifecycle`)
- 8.4b cli-onboarding-tools — UI-less project onboarding, policy tools, and wait_runs attention (`lead/cli-onboarding-tools`)
- 8.4c cli-setup-and-package — polyclaved setup, CLI packaging, quick start, and spec-46 clean-HOME acceptance (`lead/cli-setup-and-package`)

**[m00-docs-minimax-2026-12-14_12-16.md](docs/handoff/m00-docs-minimax-2026-12-14_12-16.md)**
- 2026-12-14 · Pre-Batch-9 documentation handoff
- m00-docs — CLI quick start and product acceptance status
- m00-product-nits — precise mcp-lead and WebView acceptance status
- m00-mmx-text — minimal verified mmx text path
- m00-mcode-acp — MiniMax-M4 as a read-only Reviewer through mcode acp
- m00-mcode-worker — MiniMax-M4 as a coding Worker through mcode acp
- m00-mcode-hub — MiniMax-M4 as Hub, Manager, PR Gate reviewer and council seat
- m00-mcode-perm — mcode default permission mode and final-JSON review parsing
- m00-oneshot-sandbox Task 1 — agy and mcode one-shot reviews under Seatbelt
- m00-oneshot-sandbox Task 2 — council seat snapshots and per_run rerun refusal
- m00-oneshot-sandbox — agy and mcode one-shot reviewers and council seats under Seatbelt (with its merge review)
- m00-oneshot-sandbox Task 3 — real mcode PR Gate review and council under Seatbelt

**[integration-a-class-2026-12-16_12-17.md](docs/handoff/integration-a-class-2026-12-16_12-17.md)**
- integration-batch1-6 — origin/main merged into the A-class batch 1–6 integration branch (with its two merge-review fixes and verdict)
- agy-legacy-login — adopt agy login links in an open nested folder (with its verdict)
- agy-unified-login — the agy Worker sandbox lets agy read its unified login (with its verdict)
- windows-ci — gate the Unix-only tests so Windows compiles (with its verdict)
- dsh-reasoning-effort — pass an explicit reasoning effort to DSH DeepSeek models (with its verdict)
- windows-tests — make the workspace test suite pass on Windows (with its verdict)

**[a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md)**
- a-delivery-close — atomic settlement, ticket close and delivered state (with its verdict)
- a-gate-remote-state — remote intent, armed-gate CI recheck and stale reviews (with its verdict)
- a-ticket-close — settle hand-merged lead branches by verified ancestry (with its verdict and the Windows exception)
- windows-flake — cancellation waits for the Windows helper tree exit (with its verdict)
- ci-cache-2 — Rust and npm caches in CI, README vendor line removed (with its verdict)
- agy-token-refresh — discard a refreshed agy login and relink it (with its verdict and the real check)
- a-blind-review — read-only reviewers on every vendor and one-shot output redaction (with its verdict and the real checks)
- acp-reviewer-reject — a refused tool call no longer cancels an ACP reviewer's turn (with its verdict and the real agy check)
- review-correction-prompt — a review_only correction names refused calls and says not to retry them (with its verdict and the real agy check)
- reviewer-shell — read-only reviews run existing checks with Worker network (with its verdict and the real checks)
- reviewer-shell-followups — builds and the privacy scan write nothing into the checkout, dsh overlay, codex gap, test renames, dsh_hub flake (with its verdict and the real dsh check)
- settle-rebased — settle a hand-merged ticket whose Run commits were rebased (with its verdict and the td1783ff4 settlement)
- reviewer-mcp — review_only Runs see only Polyclave's own MCP server plus hindsight (with its verdict, the tool-list probes and the failed mcode refusal probe)
- mcode-reviewer-tools — mcode reviewers use a reviewer-only data dir with plugin and account tools removed (with its verdict, the squash, and the live probe)
- dsh-all-roles-mcp — every dsh role (Worker, Hub, Manager, one-shot) filters the user's MCP servers (with its verdict and the RunPod incident note)
- mcode-reviewer-allowlist — narrow the mcode reviewer's session tools (with its verdict, the archive repair note and the live tool-list probes)
- a-stop-evidence — A-class group 3: unconfirmed stops isolate the Attempt, bounded waits, retention, mirror Git cancellation (with its verdict)
- stall-watch — the host ends a stuck command inside a Worker turn (S7-C08 revised; with its verdict)
- windows-stall-timeout — give the Windows stall acceptance test room on slow runners (with its verdict)
- a-recovery — A-class group 5a: budget block vs pause, frozen council seats, replay by real phase (with its verdict and the Helium trial note)
- a-config-notify — A-class group 5b: Skill staging, notification self-test and setup token recheck (with its verdict)

**[manager-m02-2026-12-19.md](docs/handoff/manager-m02-2026-12-19.md)**
- Manager acceptance and grouped Hub receipts (docs only)
- settle-squashed — verify an exact squash of a linear Worker chain
- hub-reject-once — Hub ACP turns continue after a refused call
- dsh-discovery — filter DSH user MCP entries during model discovery

## Current state (2026-12-19)

- **Active:** m02-codex-plugins. stall-probe landed in 4d50c8d and te86da9d9 closed done (two ancestor checks). The user resumed development on 2026-12-19. Astra plans and reviews, checks every 20 minutes and proceeds one job at a time under NEXT.md. Manager acceptance and grouped receipts are design only.
- **Next:** remaining M02 isolation and effective inventory verification, M09 Manager base and M10.
- **Dispatch models:** AGY Helium high or verified xhigh for Workers, DeepSeek Flash max for independent review. No silent substitution.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## stall-probe — bound macOS stall socket inspection and protect idle listeners

Result: polyclave/rec9893a0 @ 9ea20fcd49e2ecf5fb810615d2638c53a1dbaea2 (base main 46e5a81)
Ticket te86da9d9 (limit 4, used 3; reserve unused).
Runs: re66badb1 Task1 (agy/gemini-helium-high/high) → 928b58a59e52fa2cb0375db51749c8144e822b3f; rec9893a0 Task2 (agy/gemini-helium-high/high) → 9ea20fcd49e2ecf5fb810615d2638c53a1dbaea2; r167fbd89 review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true): APPROVE WITH NITS, no blockers.

Changes (allowed paths only: crates/polyclave-os/src/unix.rs, lib.rs, crates/polyclave-core/src/stall.rs, crates/polyclave-core/tests/stall_watch.rs):
- Task1: replaced unbounded /usr/sbin/lsof subprocess on macOS with native Darwin libproc descriptor inspection (PROC_PIDLISTFDS + PROC_PIDFDSOCKETINFO), bounded by shared Instant deadline, FD list cap 16384 with at most 2 fill attempts, socket FD cap 1024, per-call deadline checks, EINTR retry once, EBADF/ENOENT/ENOTSOCK skip, errno-aware truncation/denial -> Inconclusive. Exported macOS-only NetworkSocketStatus (NoRelevantSocket/ListeningTcp/ActiveTraffic/Inconclusive), DEFAULT_SOCKET_INSPECT_TIMEOUT (250ms), inspect_network_sockets_until, inspect_network_sockets; cheap no-socket path skips socket info calls; has_active_network_connection true only for ActiveTraffic; parse_lsof_has_active_inet test preserved under cfg(test); non-network families (AF_UNIX/ROUTE/SYSTEM), closed TCP, unconnected UDP/IN -> NoRelevantSocket; malformed/unknown family/kind/state/length -> Inconclusive; has_active_network_connection listener-not-active semantics retained; Windows/Linux production unchanged; synthetic unit tests + native libproc live listen/no-socket/AF_UNIX/unconnected UDP tests, no sleeps.
- Task2: NetworkState (Clear/Listening/Active/Unknown), NetworkInspection (Blocked/Checked), StallProbe::inspect_network_or_lock default delegation; OsStallProbe macOS batch uses one shared DEFAULT_SOCKET_INSPECT_TIMEOUT per poll (never per-PID multiplication), Active short-circuits, deadline-exhausted tail marked Unknown; non-macOS uses has_active_network_connection unchanged; repo reference lock + active traffic block whole turn; Unknown or misaligned state slices reset stall window and never justify signalling; select_stop_target/protected_indices exclude Listening/Active/Unknown candidates and post-baseline ancestors so supervising parents are not retargeted while unrelated stuck siblings keep original roots/depths; baseline/identity/PID-reuse/marker/disabled protections unchanged; deterministic unit tests for listener/supervisor exclusion, sibling selection, unknown reset, disabled, shared deadline; real-path macOS test via spawn_supervised + /bin/sh exec wrapper + FIFO/channel barriers (no sleeps) proves idle ephemeral loopback TCP listener survives beyond limit without stuck_command and mixed listener+/bin/sleep 60 tree stops only sleep, plus idle_macos_tcp_listener_survives_beyond_limit_via_turn_runner TCP echo acceptance test; existing tests unmodified/not weakened, including actual stuck-child positive control.

Review evidence: fmt clean; workspace clippy all-targets -D warnings clean; privacy-scan 46e5a81 clean; git diff --check clean; Darwin ABI probe matches size 792 and offsets; polyclave-os managed_child_tests 23/23 (2 pre-existing private_fs sandbox failures in full lib); polyclave-core stall lib 9/9; stall_watch supervised_ 2/2 (TurnRunner 5 sandbox worker-config failures, 4 pre-existing + new TCP acceptance); pre-fix base 46e5a81 would lsof/treat listener as non-active and stop it, failing new acceptance; scope 4 files, no deps, no main test changes.
Non-blocking follow-ups: (1) re-check deadline after final libproc call and after each FD inspection, return Inconclusive, add final-call overrun test; (2) add live established loopback TCP/connected UDP native positive coverage in host/CI loopback test (currently synthetic classification + live listen/unconnected); PID-1 live test assumes non-root runner; (3) host/CI must run TurnRunner loopback acceptance, full workspace tests, exact-head macOS/Windows CI, Windows/Linux compile; sandbox-only private_fs/worker-config/loopback EPERM gaps.
Restrictions honored: no RunPod/GitHub MCP tools in any test/probe/check; synthetic fixtures + specified ephemeral loopback only; no real vendor launches, credential/auth/login/service changes, push/merge/main edits, polling/timers/further jobs; only own test processes stopped.

### Merge review verdict — Astra, 2026-12-19

Merged 8794ebebafdfcc646b3f4d89b2ec44451d47b7d3. Independent r167fbd89 APPROVE WITH NITS. Host fmt, Clippy and workspace passed (1328 passed, 2 ignored), including real macOS listener survival and selective sibling stop through supervised fixtures. Native macOS and Windows checks 50569154098 and privacy 50569154136 passed. Native call deadlines are cooperative, live established TCP/UDP positive cases remain to cover and the PID 1 fixture assumes non-root. No UI or real vendor check. Existing daemon unchanged.

## m02-codex-plugins — Codex Run and Hub plugin isolation

Result: polyclave/r2e7c5e09 @ a38e9f060916bd8cb4ebf5002522bf9aa5e1b46a (base main 38b25b7)
Ticket t05f3f5ae (limit 4, used 3; reserve unused).
Runs: rcfe0e6c8 Task1 (agy/gemini-helium-high/high) → c714b69f428ac94bb5abf1ced20af6e319c067b7; r2e7c5e09 Task2 (agy/gemini-helium-high/high) → a38e9f060916bd8cb4ebf5002522bf9aa5e1b46a; r8f3165f5 review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true): APPROVE WITH NITS, no blockers.

Changes (allowed paths exactly four: crates/polyclave-adapters/src/codex.rs, crates/polyclave-adapters/tests/worker.rs, crates/polyclave-core/tests/worker.rs, crates/polyclave-hub/src/cli_provider.rs):
- Task1: added CODEX_PLUGIN_DISABLE_CONFIG = ["features.plugins=false", "features.remote_plugin=false"]; codex_args_with_effort and codex_reviewer_args_with_effort emit both as explicit -c pairs before -- for fresh and resumed Workers and Reviewers with no contradictory overrides; preserved model, service_tier, reasoning_effort, stdin -/thread, writable_roots, reviewer read-only sandbox, approval_policy, host MCP URL/token env/approval. New unit test four_codex_launch_modes_disable_plugins_without_losing_controls covers all four modes. Existing main test codex_reviewer_disables_plugins_while_worker_stays_unchanged renamed codex_worker_and_reviewer_disable_plugins (named in commit body rule 4): now asserts both flags before -- on fresh/resumed Worker and Reviewer while retaining model/effort/tier/roots/read-only/host MCP checks; no weakening. New core test codex_worker_rejects_missing_plugin_controls_and_delivers_when_set exercises Codex Worker through TurnRunner with synthetic empty CODEX_HOME and fake CLI rejecting missing/misplaced/contradictory controls before reading stdin, then commit_and_stage/submit_result with host delivery and cleanup. Baseline argv red failure (missing remote_plugin on fresh reviewer) reproduced; post-fix unit checks pass.
- Task2: cli_provider.rs args_with_effort_and_dsh_patch Vendor::Codex adds features.plugins=false alongside retained features.remote_plugin=false for fresh/resumed Hub turns before --; preserved sandbox_mode read-only, approval_policy never, features.shell_tool=false, features.view_image=false, web_search disabled, host MCP URL/required/token/approval, thread, model, effort, and turn cleanup. New unit test codex_hub_args_disable_local_and_remote_plugins_before_delimiter covers fresh/resumed/default+explicit model/effort/manager flags and paired placement. New Unix integration test codex_hub_provider_enforces_paired_plugin_disable_contract_fresh_resume_and_clean_home exercises CliHubProvider + SupervisedCli via spawn_supervised with synthetic empty homes, FIFO barriers, /bin/sh wrapper+fake CLI enforcing contract before stdin: fresh, resume, clean new home, normal replies, cleanup, exactly one invocation per turn; explicitly launch-contract only (no real Codex CLI enforcement claim). Baseline red (old code missing plugins=false) reproduced; no existing main tests modified.

Review r8f3165f5 evidence: fmt clean; workspace clippy all-targets -D warnings clean; privacy-scan 38b25b7 clean; git diff --check clean; polyclave-adapters codex::tier_tests 2/2; polyclave-hub cli_provider 45/45; polyclave-adapters --lib 20 passed/1 failed (unchanged managed_login private_fs sandbox EPERM); sandbox-only blocked Task1 integration tests (adapters worker and core worker worker-config/private_fs EPERM, unchanged main tests fail identically); no main test weakened, scope exact 4 paths, no deps/docs, red cases deterministic via pre-stdin fake CLI gate.
Non-blocking follow-ups: run the two sandbox-blocked Task1 tests plus new core test on host/native CI; exact-head macOS/Windows CI and Windows compile; Hub mcp-turn-{id}.json non-existence assertion is vacuous for Codex (released marker assertion meaningful) optional tidy; no long-lived helper child in new Hub process test (existing tests cover helper cleanup) optional; baseline transcripts not in commit bodies (in Run records).
Restrictions honored: no RunPod/GitHub MCP tools in any test/probe/check; synthetic temp homes/fakes only; no personal config/credential/auth/login changes, real vendor launches, deps/docs edits, push/merge/main edits/services/CI polling/timers/further jobs; only own test processes stopped.
