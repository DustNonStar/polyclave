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
| Manager acceptance, grouped Hub receipts and squash settlement | 2026-12-19 | [manager-m02-2026-12-19.md](docs/handoff/manager-m02-2026-12-19.md) |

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

## Current state (2026-12-19)

- **Active:** dsh-discovery, after hub-reject-once landed in c84368b and td05eacfe closed done by ancestry. The user resumed development on 2026-12-19. Astra plans and reviews, checks every 20 minutes and proceeds one job at a time under NEXT.md. Manager acceptance and grouped receipts are design only.
- **Next:** risk-based follow-ups, then M02 tool safety, M09 Manager base and M10.
- **Dispatch models:** AGY Helium high or verified xhigh for Workers, DeepSeek Flash max for independent review. No silent substitution.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## hub-reject-once — Hub ACP turns continue after a refused call

Result: polyclave/r556fe354 @ ed75a69b2381201a122a4b98dd2de653e79ee73e (base main f321ac3c7970794e5443d1731ad105f962f9fd4c)
Ticket td05eacfe (limit 3, used 3). Superseded t9d3d5af2 cancelled per Astra decision A (scope omitted shared fixture; run r4a268745 failed before edits).
Runs: r60dbca25 (Task1, agy/gemini-helium-high/high) → 14d444cf65246e4bf41d10cfa007094c0283b82b; r556fe354 (Task2, agy/gemini-helium-high/high) → ed75a69b2381201a122a4b98dd2de653e79ee73e; r19a02218 (review, dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true): APPROVE WITH NITS, no blockers.

Changes (allowed paths only: acp.rs, tests/acp_bridge.rs, tests/fixtures/mcode/mcode-acp-runtime.py, bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs):
- Task1: added reject_once_or_cancel_for_host_tools_only in acp.rs (reuses reject_once_or_cancel; selects offered reject_once by actual non-blank optionId; missing/non-string/empty/whitespace/absent => cancelled; never allow_once/allow_always/reject_always for a refusal; blank-ID scoping only HostToolsOnly). HostToolsOnly branch uses it. Verified host allow_once, DenyAll, missing MCP URL downgrade to DenyAll, Reviewer, Worker, explicit cancellation and host identity checks unchanged; acp.rs doc comments updated. Shared fixture request 911 now requires selected deny-other; both Rust consumers updated: acp_bridge mcode hub test and gate_and_vendor supervisor test (~3768); all affected HostToolsOnly expectations/comments updated (poly permission, agy_1526, captured agy comments, bridge policies, mcode hub, reviewer policy; explicit DenyAll control added). 7 changed tests + fixture named in commit body (rule 4); no assertions weakened; denial/cancellation/worker/reviewer controls retained.
- Task1 new test host_tools_only_rejects_once_by_actual_id_and_cancels_when_unusable covers reordered choices, reject-first order, reject_always alone, allow_once alone, allow+persistent only, malformed/missing/null/non-string/empty/whitespace/blank-first IDs, missing kind/options, legit host and non-host calls, DenyAll control.
- Task2: added #[cfg(unix)] hub_acp_continues_to_host_tool_after_reject_once_and_respects_cancel_controls through run_acp_bridge and run_acp_bridge_with_control with /bin/sh wrapper execing offline hub-acp-runtime.py (no sockets/sleeps/services/vendors): HostToolsOnly + synthetic host MCP refuses forbidden edit with actual reject_once ID (custom-reject-edit-401), no forbidden/tracked effect, continues within the single original prompt to verified host MCP tool allowed once by actual ID (custom-allow-host-402), session/new mcpServers match host_mcp_servers, host_tool_invoked server host/url/bearer_matches true, unique end_turn reply HUB_CONTINUATION_UNIQUE_REPLY_9F42 parsed and delivered with denied_tools ["edit_file (edit)"], no token leak/fallback/restart/second prompt; explicit BridgeCancel via synchronous output marker ends turn with cancelled error/denied_tools without reply or 402; controls DenyAll+MCP, HostToolsOnly without MCP URL (mcpServers [] downgrade), HostToolsOnly with no usable reject_once all cancel 401 without reply/402, worktree unchanged.

Review evidence: fmt clean; workspace clippy all-targets -D warnings clean; privacy-scan f321ac3 clean; acp_bridge 42 passed/0 failed with two pre-existing sandbox-incompatible tests skipped (loopback/HOME restrictions, untouched by branch; host-only/CI); changed tests + both new tests individually pass; polyclaved supervisor test 1/1; old-outcome proof on temp copy with f321ac3 acp.rs: new host_tools_only test, host continuation test and permission_policies HostToolsOnly test fail (old cancelled), pass after fix. Non-blocking follow-ups: host gate/CI exact-head; local privacy-scan needs explicit base when origin/main absent; sandbox-only loopback/HOME tests host-only; optional nits (helper doc comment, assert prompt text, cancellation reaping already covered elsewhere). No RunPod/GitHub MCP tools, no credential/auth access, no push/merge/main edits/services/polling/timers, no new deps.

### Merge review verdict — Astra, 2026-12-19

Fast-forwarded main to 9b0de6b. Reviewed both tasks and the shared mcode fixture against the callers. Refused Hub calls select only the usable one-time rejection ID. Missing MCP configuration and explicit cancellation still stop the turn. The regression uses a synthetic ACP child, with both caller and supervisor controls. No real vendor launched. Independent review r19a02218 approved with non-blocking notes. Host fmt and locked workspace Clippy passed, tests 1313 passed, 0 failed, 2 ignored. Exact-head macOS and Windows checks (50546934294) and privacy (50546934285) passed. No UI impact. Inherited daemon unchanged.

## dsh-discovery — filter DSH user MCP entries during model discovery

Result head: polyclave/r105a2a1d @ 20c72c6d7c202281970a5b15fbf66973eeb59df3 (base main 20e5b78)
Ticket tbdbca097 (limit 6, used 6). Integration plan: Astra ports 3def09d, 3cfedf1, 20c72c6 extraction, b1557fe in that order onto a clean branch so every published commit blob is <400000 bytes and final tree matches 20c72c6 exactly. No old commits rewritten and no scans disabled here.
Runs: r3aa1c459 Task1 (agy/gemini-helium-high/high) → 3def09dfe5c4e8c2da54edad94f7e8ebb969db39; r86d6e153 Task2 (agy/gemini-helium-high/high) → 3cfedf1728be7ec5e9ae44231fc4a1607143e7be; r72a5aaa8 Review1 (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) APPROVE WITH NITS; rd011d6cc fixture sync fix (agy/gemini-helium-high/high) → b1557fe73c6832eb82ab6cab703c11f469c8399f; r105a2a1d fixture extraction (agy/gemini-helium-high/high) → 20c72c6d7c202281970a5b15fbf66973eeb59df3; r4d547f22 final review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) REQUEST CHANGES B1 full-history privacy block only.

Changes:
- Task1 (http.rs, tests.rs): profile_models(state, profile) shared by GET /api/profiles and POST /api/sessions/{id}/profile; dsh-cli with user patch creates private hub.state/.dsh-discovery-<uuid> scratch, snapshots original once (source.patch.yml), renders overlay via render_dsh_patch_yaml_for_profile(None,None,None,Some(&snapshot)) on that exact snapshot, runs --profile headless --patch <snapshot> --patch <overlay> --dump-config; original untouched; unreadable/unparsable/prep failures default-only without launching; Drop cleanup success/errors/timeout/cancel; no content/raw stderr; missing patch/other vendors/allowlist/profile switching/timeout/kill_on_drop retained. Updated cli_model_discovery_routes_use_fixtures_and_user_patch named in commit body (rule 4): valid synthetic YAML, ordered patch assertions, provider preserved, disabled synthetic-unapproved-mcp, no injected host/model/effort, original bytes unchanged; old production failure fails test, new passes.
- Task2 (tests.rs): five Unix dsh_discovery_isolation tests through real daemon_router with isolated child env/fake dsh: invalid YAML fail-closed default-only then valid works; absent patch discovers; child failure hides synthetic secret/decoy and cleans scratch; concurrent calls hold distinct scratch/snapshot/overlay; cancellation removes scratch and preserves user patch.
- Fixture sync fix b1557fe (tests.rs): replaced blocking spawn_blocking FIFO barrier with bounded cancellable python3 non-blocking O_RDWR FIFO + select, per-PID atomic JSON records, non-blocking O_WRONLY|O_NONBLOCK release helper, kill_on_drop + AbortOnDrop; no TCP/sleeps/detached blocked threads/shared-FIFO EOF loss; fake agy beside fake dsh in every test bin; added missing_arrival_times_out_promptly_and_cleans_up (missing/partial arrival bounded <2s, secret hidden, patch unchanged, scratch cleanup); five prior tests/assertions preserved; http.rs untouched.
- Extraction 20c72c6 (http.rs +67, tests.rs +3/-64): moved parent-process fixture setup verbatim into #[cfg(all(test,unix))] model_discovery_fixture_helpers::run_cli_model_discovery_parent; original async test name, exact child filter literal, all assertions preserved; mod dsh_discovery_isolation and b1557fe lines untouched; tests.rs 398960 B (<399500 target/<400000 limit), http.rs 122348 B.

Review evidence: r4d547f22 checked full range 20e5b78..20c72c6: fmt clean; workspace clippy all-targets -D warnings clean; `cargo test --locked -p polyclaved --bin polyclaved discovery` 10 passed/0 failed; per-test runs cli_model_discovery... and all six dsh_discovery_isolation 1/1; polyclave-adapters dsh lib 7/7 plus sandbox-blocked worker cases (16 environment PermissionDenied/VendorSource failures untouched code); pre-fix production-revert temp tree 5 passed/5 failed vs HEAD 10/10; scope only http.rs/tests.rs; no main test weakened; commit bodies name changed test with reason; no deps; no RunPod/GitHub MCP/real vendor/credential/auth/service changes. Only blocker B1: full-history privacy scan sees intermediate b1557fe blob 401895 >400000; explicit delta `privacy-scan.sh b1557fe` clean; addressed by Astra's ordered port plan, host must rerun full-history scan after integration port.
Host-only pending: full workspace tests, exact-head macOS/Windows CI, full-history privacy scan on integrated branch.

Integration check (Astra): 6aff671, 020c75d, 545e7fe, eae048c on main 8c1129e. All four original commits matched by git cherry. Both Rust files match 20c72c6 byte for byte. Maximum tests.rs size across this series 398960 bytes. B1 resolved by full-range privacy scan, with the original local result branches untouched.
