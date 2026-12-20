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
| Hub and Manager host grants and listener repair | 2026-12-20 | [m02-2026-12-20.md](docs/handoff/m02-2026-12-20.md) |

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

- **Active:** m02-acp-phase. Worker grants and the 20-minute interval landed in 397b328. t9bcb8c26 closed done with two verified ancestors. The user resumed development on 2026-12-19. Astra plans and reviews, checks every 20 minutes and proceeds one job at a time under NEXT.md. Manager acceptance and grouped receipts are design only.
- **Next:** remaining M02 isolation and effective inventory verification, M09 Manager base and M10.
- **Dispatch models:** AGY Helium high or verified xhigh for Workers, DeepSeek Flash max for independent review. No silent substitution.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## m02-run-grants — Worker and Reviewer host tool grants

Ready for merge review: lead/m02-run-grants @ 96d9fc88b0a5e5df029c7dd53c124b8723989fc0 (result branch polyclave/r4a571803; base main 8f1fcb5)
Ticket t9bcb8c26 limit 4, used 3 (reserve unused). Runs: rd3ada3e6 Task1 (agy/gemini-helium-high/high) → 8fc1a412e17f3c70b30a728ad461ee2295f31f07; r4a571803 Task2 (agy/gemini-helium-high/high) → 96d9fc88b0a5e5df029c7dd53c124b8723989fc0; r7be4b919 review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) → APPROVE WITH NITS, no blockers.

Changes (allowed paths exactly: crates/polyclave-adapters/src/mcp.rs, src/mcp/grants.rs, tests/mcp.rs):
- Task1: WorkerMode exhaustive TurnMode mapping (start/correction/retry/worker_chat/consult only; hub/manager/unknown rejected); ActiveTurn holds typed WorkerMode + non-optional AttemptScope; active() inner-joins runs+attempts (matching run_id and current_attempt, non-superseded/cancelled) + sessions (t.session_id=r.worker_session_id, role='worker'), exact modes, consult parent_turn_id non-null, review_only 0/1 fail closed; auth before initialize/ping/list/call/notifications/parse-error; preserves status/revocation/host_instance/phase/redaction/empty review consult; no new schema; tests via authenticated router + synthetic ledger show pre-fix live hub no-run listing of 7 writable tools then rejection 401/no ledger effects across wrong-role/missing/mismatched/unknown/revoked/malformed JSON, plus positive controls start/correction/retry/worker_chat/consult/review-only consult empty/status exclusions.
- Task2: new mcp/grants.rs explicit tool sets and WorkerToolRole expectations for ordinary/staging-capable/review-only/consult/review-consult; strict catalog validation (names/unique/non-empty desc/object schemas additionalProperties=false typed props/required subset/submit_result report-vs-sha contract/reviewer blindness/staging restrictions/inconsistent flags) fail closed on missing/extra/duplicate/malformed; per-role OnceLock caches only immutable catalogs; per-request active()+resolve_grant role consistency+call() membership recheck; public worker_tool_definitions compatible (empty on inconsistent flags); test-only per-Mcp override; tests for drift 503 zero host/ledger effects, direct call defense-in-depth, all roles/caches/corrupt catalogs/revocation.

Checks/evidence: review privacy-scan 8f1fcb5 clean; git diff --check clean; scope exactly 3 paths; fmt clean; polyclave-adapters --test mcp 19/19; --lib mcp 15/15; Task2 Worker fmt clean, adapters clippy all-targets -D warnings clean, same tests 19/0 + 15/0; no main tests modified/weakened; no deps/docs/protocol/UI/schema changes; no new model calls. Host-only remaining: workspace clippy/tests, exact-head macOS/Windows CI (Astra host gate; reviewer bounded checks only).
Non-blocking nits: static schema validation allows any non-empty type string/no nested items check and non-submit_result metadata not compared to exact constants (future drift hardening); pre-fix red evidence inferred from old query + test rather than committed literal snapshot (traceability only).
Cleanup/restrictions: no background processes; synthetic local fixtures only; no RunPod/GitHub MCP tools, live vendor launches, login access, new deps/services, push/merge/main edits, polling or further jobs.

### Merge review verdict — Astra, 2026-12-20

Merged cde558fccb2842789601c71eabcfba0c0f2526d0 followed by docs-only 52a4cba restoring the 20-minute interval. Independent r7be4b919 APPROVE WITH NITS. Host fmt, Clippy and workspace passed (1353 passed, 2 ignored). Native macOS and Windows checks 50595012628 and privacy 50595012537 passed. Synthetic router tests cover scope and grant checks, not full external inventories. No UI or live vendor checks. Existing daemon unchanged.

## m02-acp-phase — ACP permission phase and session checks

Ready for merge review: lead/m02-acp-phase @ 4909d355104b927bdc81e780ef8d97e64798b742 (result branch polyclave/rfac59836; base main 886b9c8)
Ticket t3b07c3fc limit 4, used 3 (reserve unused). Runs: r60854dff Task1 (agy/gemini-helium-high/high) → 322ea3519c4c20405c8b140971e5fd5b4f3045c9; rfac59836 Task2 (agy/gemini-helium-high/high) → 4909d355104b927bdc81e780ef8d97e64798b742; rf446b12a review (dsh/deepseek-official/deepseek-flash/max, review_only=true, valid_review=true) → APPROVE WITH NITS, no blockers.

Changes (allowed paths exactly: crates/polyclave-adapters/src/acp.rs, crates/polyclave-adapters/tests/acp_bridge.rs):
- Task1: Session::call_with binds permission decision and denied_tools recording to active prompt method (method=="session/prompt"), never print_updates; permission_decision_for_request returns DenyAll cancel or unambiguous reject_once_or_cancel for all setup/replay methods; reject_once_unambiguous_or_cancel requires options array of objects with exactly one non-blank string reject_once and unique optionId collision-free else cancel; setup/replay never approves/persists/contaminates denied_tools; ordinary prompt policies preserved; no new model calls/prompts. Test bridge_refuses_permissions_before_active_prompt_and_continues via run_acp_bridge + /bin/sh wrapper scripted offline peer: fresh/loaded Worker/HostToolsOnly/Reviewer/DenyAll/fallback cases, ordinarily allowed setup requests refused/cancelled, prompt continuation and denied_tools checks; baseline red: old code answered allow-init for setup request 201 and contaminated denied_tools (0/1), fixed 1/0.
- Task2: is_valid_session_id nonempty no whitespace/control; resume validated before spawn without raw reflection; session/new validated_created_session_id rejects missing/null/blank/wrong-type/whitespace/control/non-object before init/setup/prompt; session/load validate_loaded_session_id accepts null/omitted/matching, rejects conflicting/null/blank/wrong-type/padded/non-object before init/fallback/setup/prompt while preserving missing-session fallback (strict_resume=false) and session_not_found (strict_resume=true); active_session_id stored and rechecked before prompt; during prompt present params.sessionId requires exact nonempty matching string, omitted remains compatible on dedicated pipe, explicit null/blank/padded/wrong-type/foreign IDs and non-object params refused without reflecting raw IDs/foreign titles (DenyAll cancel; others unambiguous reject_once/cancel; fixed denied label "permission request (invalid session identity)" recorded only for active prompt so turn can continue to valid call). Test bridge_validates_acp_permission_session_identities covers valid/omitted/conflicting/malformed IDs, recovery call after rejection, silent denial redaction, fallback/strict resume, malformed resume before spawn, no persistent options/token leaks.

Evidence: fmt clean; adapters clippy all-targets -D warnings clean; review privacy-scan 886b9c8 clean; diff --check clean; scope exactly 2 paths; 13 targeted acp_bridge tests 13 passed/0 failed including both new tests; Task2 worker targeted 15/0 and acp_bridge skipped 2 sandbox tests 43 passed/1 failed (the_acp_worker_command... EPERM, unrelated); no existing main tests modified/weakened; no new deps/docs. Host-only remaining: workspace clippy/tests, loopback reviewer test, timeout/process-tree tests, mcode helper-child fixture tests, exact-head macOS/Windows CI.
Non-blocking nits: no direct top-level omitted/null params + Reviewer invalid-session denial row; large inline fake-peer runtimes not shared helper; baseline red output in Worker Run records not commit bodies. No live vendor behavior claimed (synthetic offline peers only).
Cleanup/restrictions: no background processes; no RunPod/GitHub MCP tools, live vendor/login/credential access, dependencies, service changes, push/merge/main edits, polling or further jobs.
