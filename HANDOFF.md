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
| Manager acceptance, grouped receipts, squash settlement, Hub refusals, DSH discovery, stall probe, Codex plugins and one-shot isolation | 2026-12-19 | [manager-m02-2026-12-19.md](docs/handoff/manager-m02-2026-12-19.md) |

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
- stall-probe — bound macOS stall socket inspection and protect idle listeners
- m02-codex-plugins — Codex Run and Hub plugin isolation
- m02-one-shot — Codex and Claude one-shot isolation

## Current state (2026-12-20)

- **Active:** m02-run-grants. Hub grants and listener repair landed in 9219189. tf5e271a8 and t9b9b80a4 closed done with four verified ancestors. The user resumed development on 2026-12-19. Astra plans and reviews, checks every 20 minutes and proceeds one job at a time under NEXT.md. Manager acceptance and grouped receipts are design only.
- **Next:** remaining M02 isolation and effective inventory verification, M09 Manager base and M10.
- **Dispatch models:** AGY Helium high or verified xhigh for Workers, DeepSeek Flash max for independent review. No silent substitution.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## m02-host-grants — Hub and Manager host tool grants

Ready for merge review: lead/m02-host-grants @ 55d7263cb2f5f921acea6ee81db31bd26bb94866 (result branch polyclave/r5aad7de2; base main 72f7ba2)
Ticket tf5e271a8 limit 4, used 3 (reserve unused). Runs: rbbf6e88a Task1 (agy/gemini-helium-high/high) → d917eec671c58cdcebf62e67f247f1857b632374; r5aad7de2 Task2 (agy/gemini-helium-high/high) → 55d7263cb2f5f921acea6ee81db31bd26bb94866; raeaf0a57 independent review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) → APPROVE WITH NITS, no blockers.

Changes (allowed paths exactly: bins/polyclaved/src/hub_api.rs, hub_api/tools.rs, hub_api/http.rs, hub_api/host_grants.rs):
- Task1: new host_grants.rs with HOST_SERVICE_NAME "polyclave-hub", exact HostRole parse_exact (only hub/manager), strict name validation (non-empty [a-z][a-z0-9_]*, no trailing _/no __, rejects service-qualified/foreign names), validate_host_catalog (HUB_TOOLS+CENTRAL_TOOLS Hub; HUB_TOOLS Manager; validates expected tables and declarations: object/name/service/description/object inputSchema type object, duplicates/extras/missing/foreign service), OnceLock cache of immutable static declarations only, checked_host_grant re-parses caller role each call, checked_tool_list compatibility wrapper returning empty on failure; wired checked_host_grant into call_tool and tool (canonical role into scope.get_run), removing per-call JSON schema construction; tests for exact roles, Hub/Manager parity, schema preservation, corrupt catalogs/tables, foreign service isolation, unknown roles through production execute_tool/call_tool/tool for harmless local read, zero static rebuild count; no existing main tests changed; red evidence 3 passed/2 failed before wiring/tightening, green host_grants::tests 5/5.
- Task2: HostGrant caches api_tools (OpenAI function format) built once after validation; ResolvedHostGrant Static production / Dynamic test-only with per-Hub test override; http::handle_mcp_scoped validates checked grant after auth/origin/redaction before recording activity or serving initialize/ping/tools/list/tools/call/notifications, 401/403 empty body on failure without credential/tool leak or fabricated success; tools/list returns cached grant tools; tools/call canonical role; Hub::process validates after store.hub_scope before memory/preset/credential lookup or CLI spawn and propagates typed HostRole; Hub::api_turn validates before first HubRequest, uses cached api_tools, canonical role in execute_tool; tools.rs uses self.checked_host_grant; test-only tool_list/checked_tool_list cfg(test). New tests via real Router POST /mcp authenticated Hub/Manager tools/list+tools/call, Manager excludes/refuses all CENTRAL_TOOLS with zero side effects, transport/origin/auth/redaction/revocation/activity preserved; invalid session role/mode 401 empty/no activity; handle_mcp_scoped invalid roles across methods 403 empty; corrupt catalogs through real /mcp 403 empty/no credential/tool leak/no activity, override clear restores valid; recording fake API provider through drain/process/api_turn: Hub/Manager parity (Manager gets HUB_TOOLS only, central tool calls refused), invalid roles Err(Policy) with 0 provider calls/0 events, corrupt catalogs fail closed (failed/exit/prepared/mcp_revoked=1/queued=0, 0 provider calls/events), pre-credential rejection, static declaration build count zero across repeated MCP/API calls; no existing main tests modified.

Checks: Worker fmt clean; polyclaved clippy all-targets -D warnings clean; targeted host_grants 8/0, api_turn_ 4/0, r31... 1/0, lead_mcp_request... 1/0, hub_tools_start_council... 1/0; privacy-scan on staging diff/wt clean (full cumulative at head verified by review). Review raeaf0a57: privacy-scan 72f7ba2 clean; fmt clean; targeted polyclaved tests 8/0, 4/0, 1/0, 1/0; polyclaved clippy clean; scope 4 paths only; no deps/docs/protocol/grants changes; no main test changes; no workspace suite per cadence. Host gate remaining: workspace tests, workspace clippy, exact-head macOS/Windows CI.
Non-blocking nits: service identity only checked when optional service key present (current host-only safe; harden for future multi-service catalogs); cached JSON deep-cloned per call (zero rebuild proven, not zero clone; optional Arc/borrow); HostGrantError collapsed to Error::Policy and failed OnceLock cached (observability only).
Cleanup: no background processes; synthetic local fixtures only; no RunPod/GitHub MCP tools called; no real vendor launches, credential/auth/login/personal config/service changes, push/merge/main edits, polling/timers or further jobs.

### Listener CI repair

Status: READY for Astra fast-forward/revalidation. Ticket t9b9b80a4 (limit 4, used 3; reserve unused); original tf5e271a8 remains open and unchanged. Base lead/m02-host-grants @ 4d9a8580d9164987ffeecdc5ea3491402065c3a3; head polyclave/r3689365a @ ea60368f7c0f525bb92ace1520ce41ec56108fd7.
Run IDs: r84b9c641 (Task1 agy/gemini-helium-high/high) → 863733864a1155063d808ec143094b89a1178749 "fix(core): require continuous stop eligibility after listener protection"; r3689365a (Task2 agy/gemini-helium-high/high) → ea60368f7c0f525bb92ace1520ce41ec56108fd7 "test(core): stabilize macOS idle listener completion through TurnRunner"; r07189233 (independent review dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) → VERDICT: APPROVE WITH NITS, no blockers.

Task1: StallWindow tracks winning (pid, started_at); StallWatcher::poll selects stop-eligible target before accruing window, clears window when select_stop_target returns None (Listening/protected ancestors accrue no stop time), resets window on target change so newly eligible targets need full continuous eligible interval before stop/warning, clears window if process_identity returns None at threshold; preserves CPU/progress/network/identity/shutdown/once-only; no extra OS probes/model calls/sleeps/deadlines; deterministic synthetic regression test newly_eligible_target_after_listener_protection_requires_full_interval covers before/after threshold, warning mode, mixed same-parent chains, separate chains, flapping, identity loss; no existing main tests changed.
Task2: macos_idle_listener_runner_script uses listener-attempt-started.txt so correction-turn re-entry after failed Turn1 exits 1 immediately without blocking on consumed gate-runner.fifo or emitting turn.completed; records only integer listener-rc.txt; listener_turn_diagnostics bounded non-sensitive failure diagnostics (no raw logs/paths/user metadata; capped rows/summaries); new macos_idle_listener_fixture_reentry_does_not_block_or_mask_failure test; changed main test idle_macos_tcp_listener_survives_beyond_limit_via_turn_runner named with reason rule 4; all assertions/deadlines/supervision/hold/stop/exit/no-false-stop/no-host-msg preserved.

Evidence: review privacy-scan 72f7ba2 clean; fmt clean; polyclave-core clippy all-targets -D warnings clean; diff --check clean; lib stall 10/0; reentry test 1/0; supervised_ 2/0; scope exactly stall.rs + tests/stall_watch.rs; no deps/docs changes. Sandbox-only gap: idle_macos_tcp_listener_survives_beyond_limit_via_turn_runner blocked before CLI start by prepare_isolated_home (worker configuration unavailable/never_started; bounded diagnostics showed wait_ready); host/CI must run changed TurnRunner test and both platforms. CI 50584987482 logs not accessed; false-stop trace and one-use gate deadlock remain plausible contributors, not proven CI root cause until host/CI.

Non-blocking nits: diagnostic helper stuck_command_events may unwrap on malformed store/JSON (test-only; fallback optional); full TurnRunner/correction path host-only; CI root cause revalidation pending.
Restrictions honored: no RunPod/GitHub MCP tools in any test/probe/check; synthetic offline fixtures only; no real vendor launches, credential/isolated auth/user login changes, service changes, dependencies/docs, push/merge/main edits, timers, polling or further jobs; only own process cleanup.

Astra host gate on ea60368: fmt, Clippy and workspace passed (1346 passed, 2 ignored), including the real TurnRunner listener fixture. Original CI failure mechanism remains unconfirmed.

### Merge review verdict — Astra, 2026-12-20

Merged 48b78afb7b911c5da7b3741868d72395d20ae560. Reviews raeaf0a57 and r07189233 both APPROVE WITH NITS. After 50584987482 hit a sidebar assertion and two listener timeouts, te6231f0d was superseded by t9b9b80a4 to fix continuous eligibility and fixture re-entry. Host gate on ea60368 passed (1346 tests, 2 ignored). Only this branch report followed. Native macOS and Windows checks 50591945990 and privacy 50591945947 passed. Original CI cause remains uncertain. No UI changes, live vendor checks or daemon restart. The host catalog covers Polyclave Hub and Manager tools only.

## m02-run-grants — Worker and Reviewer host tool grants

Ready for merge review: lead/m02-run-grants @ 96d9fc88b0a5e5df029c7dd53c124b8723989fc0 (result branch polyclave/r4a571803; base main 8f1fcb5)
Ticket t9bcb8c26 limit 4, used 3 (reserve unused). Runs: rd3ada3e6 Task1 (agy/gemini-helium-high/high) → 8fc1a412e17f3c70b30a728ad461ee2295f31f07; r4a571803 Task2 (agy/gemini-helium-high/high) → 96d9fc88b0a5e5df029c7dd53c124b8723989fc0; r7be4b919 review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) → APPROVE WITH NITS, no blockers.

Changes (allowed paths exactly: crates/polyclave-adapters/src/mcp.rs, src/mcp/grants.rs, tests/mcp.rs):
- Task1: WorkerMode exhaustive TurnMode mapping (start/correction/retry/worker_chat/consult only; hub/manager/unknown rejected); ActiveTurn holds typed WorkerMode + non-optional AttemptScope; active() inner-joins runs+attempts (matching run_id and current_attempt, non-superseded/cancelled) + sessions (t.session_id=r.worker_session_id, role='worker'), exact modes, consult parent_turn_id non-null, review_only 0/1 fail closed; auth before initialize/ping/list/call/notifications/parse-error; preserves status/revocation/host_instance/phase/redaction/empty review consult; no new schema; tests via authenticated router + synthetic ledger show pre-fix live hub no-run listing of 7 writable tools then rejection 401/no ledger effects across wrong-role/missing/mismatched/unknown/revoked/malformed JSON, plus positive controls start/correction/retry/worker_chat/consult/review-only consult empty/status exclusions.
- Task2: new mcp/grants.rs explicit tool sets and WorkerToolRole expectations for ordinary/staging-capable/review-only/consult/review-consult; strict catalog validation (names/unique/non-empty desc/object schemas additionalProperties=false typed props/required subset/submit_result report-vs-sha contract/reviewer blindness/staging restrictions/inconsistent flags) fail closed on missing/extra/duplicate/malformed; per-role OnceLock caches only immutable catalogs; per-request active()+resolve_grant role consistency+call() membership recheck; public worker_tool_definitions compatible (empty on inconsistent flags); test-only per-Mcp override; tests for drift 503 zero host/ledger effects, direct call defense-in-depth, all roles/caches/corrupt catalogs/revocation.

Checks/evidence: review privacy-scan 8f1fcb5 clean; git diff --check clean; scope exactly 3 paths; fmt clean; polyclave-adapters --test mcp 19/19; --lib mcp 15/15; Task2 Worker fmt clean, adapters clippy all-targets -D warnings clean, same tests 19/0 + 15/0; no main tests modified/weakened; no deps/docs/protocol/UI/schema changes; no new model calls. Host-only remaining: workspace clippy/tests, exact-head macOS/Windows CI (Astra host gate; reviewer bounded checks only).
Non-blocking nits: static schema validation allows any non-empty type string/no nested items check and non-submit_result metadata not compared to exact constants (future drift hardening); pre-fix red evidence inferred from old query + test rather than committed literal snapshot (traceability only).
Cleanup/restrictions: no background processes; synthetic local fixtures only; no RunPod/GitHub MCP tools, live vendor launches, login access, new deps/services, push/merge/main edits, polling or further jobs.
