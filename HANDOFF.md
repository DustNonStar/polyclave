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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement, reviewer MCP isolation, mcode reviewer tools, dsh MCP filter for every role | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-18)

- **Active:** `a-stop-evidence` (A-class group 3; user, 2026-12-18: "开始第 3 组"), work list `docs/superpowers/plans/2026-12-18-polyclave-v5-a-stop-evidence.md`. Queued: revise and merge the Manager acceptance design (branch `codex/manager-acceptance-docs`, 1216d16; it also edits `58-roadmap.md`) with the merge reviewer's suggestions and the scope tiers.
- **Next (user, 2026-12-18; order in `NEXT.md` and the roadmap):** A-class group 3, then `stall-watch` (S7-C08 revised: the host ends a stuck command automatically; work list `docs/superpowers/plans/2026-12-18-polyclave-v5-stall-watch.md`), then group 5 and the loose gaps (with the squash-settlement, Hub turn-loss and `profile_models` fixes); then the M02 tool safety floor (no user MCP by default, startup tool check); then M09 Manager base; then M10. Each job only after the user picks it; Workers run host checks while coding.
- **Dispatch models (user, 2026-12-18, from 20:00 EST):** Worker `agy` / `gemini-4-neon-medium` / medium; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. If a job's authors include dsh deepseek-flash, its review uses agy neon or claude sonnet. Between 19:10 and 20:00 the Worker was `claude` / `claude-opus-5-5` / medium with agy neon reviews; no Run was dispatched on those.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## mcode-reviewer-allowlist — narrow the mcode reviewer session tool allowlist

Commits (result branch polyclave/r3e4990ff @ ff547ac, based on main 86e7393):
7db7f25 fix(adapters): make the mcode reviewer tool allowlist take effect (Run r3e4990ff, agy / gemini-4-neon-medium, reasoning_effort medium)
ff547ac docs: mcode reviewer allowlist (Run r3e4990ff)

Changes:
- Verified in installed mcode 0.8.8 sources: ACP session/new passes no agentName and session/set_mode only switches Default/Plan interactionMode; _Xt/uXt default the session to built-in agent mavis; config.yaml parses only agents.default; assets/agents/mavis has no capabilityOverride, so agents.default flows into mavis via both axl->Y0i and Ler/UBu->YBs->hFc; write/edit and website_deploy are filtered by agents.default.tools; ask_user and request_feature_enable are removed by askUser.enabled:false (kzn returns undefined for questions capability); get_goal/update_goal removed by beta.threadGoal:false; deferred headless browser removed by beta.browserUseTooling:false; web_search kept by agents.default.features.webSearch:true; tool_search/mcp_invoke cannot be removed by verified config (KOc hardcodes alwaysExpose: !0 into Mkn) and stay with host MCP tools normally inline.
- MCODE_REVIEWER_CONFIG_YAML now sets askUser.enabled:false, beta.browserUseTooling:false, beta.threadGoal:false, agents.default.features.webSearch:true, narrows agents.default.tools to read/bash/task_query/task_output/task_stop/grep/glob/todowrite/web_fetch/skill (removes workspace_semantic_search), keeps plugins.forbidden:[mcode-browser], builtinTools:[], skills:[], features.mavis/delegation:false, beta.ptc:false (plus --no-ptc in bridge), runtime-state.sqlite space-skill disable, PermissionPolicy::Reviewer and Seatbelt layers. Reviewer-only data dir; Workers/shared isolated-homes/mcode/auth untouched.
- Tests added (no main tests changed): mcode_reviewer_config_carries_narrowing_switches_and_exact_target_allowlist and mcode_reviewer_narrowing_switches_do_not_affect_worker_launch_or_data_dir; new assertions fail on main c4835d5. Docs updated in mcode.rs and HANDOFF open follow-up.

Review r0d4935f9 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): APPROVE WITH NITS, no blockers. Checks: fmt clean, workspace clippy clean, acp_bridge mcode 12/12, non-host acp_bridge 40/40, privacy-scan 86e7393 clean; source verification of all switches and unremovable tool_search/mcp_invoke; no main tests weakened.
Follow-ups: live probe must re-check whether write/edit disappear (r44ec401d previously listed them under the same agents.default.tools mechanism; writes remain blocked by Seatbelt + Reviewer policy); doc nits for get_goal/update_goal symbol mapping, kzn wording, and older space-skill citation lines.

Checks pending: host fmt/clippy/full workspace tests/privacy scan and macOS/Windows CI. After merge + daemon restart and user OK: live mcode reviewer probe must show ask_user/request_feature_enable/get_goal/update_goal/deferred browser gone, write/edit absent (or record gap), mcode-browser/website_deploy/space_* absent, host submit_result works.

### Merge review verdict — mcode-reviewer-allowlist (merge reviewer, 2026-12-18): MERGED

Ticket ta358da7f (Worker r3e4990ff, review r0d4935f9 APPROVE WITH NITS). `lead/mcode-reviewer-allowlist` was built from polyclave/r3e4990ff on main b8e43ca; `mcode.rs` and `acp_bridge.rs` are identical to ff547ac. Host at 52700a1: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1233 passed, 0 failed. CI check 50404803558: macOS and Windows passed; privacy scan clean. Rebased onto main 15a49ff (HANDOFF conflict resolved by keeping both texts) to be9a9e9; the diff against 52700a1 is docs from main only, no code.

Follow-ups: the live mcode reviewer probe must re-check whether `write` and `edit` disappear, since r44ec401d still listed them under the same `agents.default.tools` mechanism (writes stay blocked by Seatbelt and the Reviewer policy either way). `tool_search` and `mcp_invoke` cannot be removed through mcode config; the M02 tool safety floor (startup tool check against the grant) covers that gap.

Archive repair: rotations since a-gate-remote-state had overwritten `docs/handoff/a-class-followups-2026-12-17.md` instead of appending, so only the latest section remained. This commit restores all 15 earlier sections verbatim from git history (each at its last committed text, in rotation order) and appends dsh-all-roles-mcp. No other archive file was affected (checked by size across history).

### Live tool-list probes after mcode-reviewer-allowlist (merge reviewer, 2026-12-18)

User OK 2026-12-18; daemon on eba4bd4; ticket t39d93f86 (closed cancelled, nothing to merge). List only: no MCP tool was called except `submit_result` and `report_blocked`, and no RunPod or GitHub tool.

- **dsh Hub turn** (the lead, session s51f53f46 on `deepseek-official/deepseek-flash`, message 2820): 27 built-ins, `hindsight` (8), `polyclave` (20). No runpod or github. PASS.
- **dsh Worker** r603ba094 (`high`; the first Run r4e3705c2 was interrupted because the probe asked for `medium`, which dsh rejects): the same 27 built-ins, `hindsight` (8), `polyclave` (8). No runpod or github. PASS. The probe forbade commits, so `submit_result` was refused and the Worker reported blocked (it retried `submit_result` about 20 times first); a list-only Worker probe should allow `report_blocked` as the result.
- **mcode reviewer** r57250caa: 16 built-ins plus `host` (3); the `tool_search` catalog is empty. Absent: `ask_user`, `request_feature_enable`, goal tools, browser tools, `website_deploy`, `space_*`. Still present: `write`, `edit`, `web_search`, `tool_search`, `mcp_invoke` (writes stay blocked by Seatbelt and the Reviewer policy). PASS for the target; the allowlist did not remove `write` and `edit`.

Gaps for the M02 tool safety floor (`NEXT.md` step 2): mcode `write`/`edit` survive the allowlist; the mcode reviewer's skill catalog still lists the user's skills (for example browser-use, github-workflow) although `skills: []` is set, and the dsh Worker also sees the user's whole skill catalog. Skills are instruction text, not callable tools, but the startup check should cover the skill catalog as well as the tool list.
