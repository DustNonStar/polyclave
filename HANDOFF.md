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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement, reviewer MCP isolation, mcode reviewer tools, dsh MCP filter for every role, mcode reviewer allowlist, A-class group 3 stop evidence, stall watch, Windows stall test timeout | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-18)

- **Active:** `a-recovery` merged (below). Next: `a-config-notify` (5b; work list `docs/superpowers/plans/2026-12-18-polyclave-v5-a-config-notify.md`), dispatched now — the last job before the user's pause (user, 2026-12-19: stop after 5a and 5b). Queued for when the user returns: the model-tier choice per Task, and the Manager acceptance design (branch `codex/manager-acceptance-docs`, 1216d16; it also edits `58-roadmap.md`).
- **Next (user, 2026-12-18; order in `NEXT.md` and the roadmap):** A-class group 3, then `stall-watch` (S7-C08 revised: the host ends a stuck command automatically; work list `docs/superpowers/plans/2026-12-18-polyclave-v5-stall-watch.md`), then group 5 and the loose gaps (with the squash-settlement, Hub turn-loss and `profile_models` fixes); then the M02 tool safety floor (no user MCP by default, startup tool check); then M09 Manager base; then M10. Each job only after the user picks it; Workers run host checks while coding.
- **Dispatch models (user, 2026-12-18 late):** Worker `agy` / `gemini-helium-high` / high (Gemini Helium, new in agy; was `gemini-4-neon-medium`); review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. If a job's authors include dsh deepseek-flash, its review uses agy neon or claude sonnet. Between 19:10 and 20:00 the Worker was `claude` / `claude-opus-5-5` / medium with agy neon reviews; no Run was dispatched on those.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## a-recovery — budget block vs pause, frozen council seats, replay by real phase

Commits (result branch polyclave/r364032c8 @ 43506ba, based on main 7ed2245; base to rebase onto 92ac880):
94ee366 fix(core,store): tell budget blocks from pauses when Runs are refunded (Task1 S5a-C08)
2e82250 fix(hub,daemon): freeze council seat profiles across resume (Task2 S3-C04)
aa15074 fix(hub,store): decide Hub turn replay from the turn's real phase (Task3 S3-C10)
43506ba fix(hub,store): classify hub_api_turn_events and harden recovery checks (final fix for host gate/review rda12adef)

Changes:
- Task1: additive nullable tickets.blocked_reason budget|pause (schema + idempotent hub::upgrade migration: legacy blocked rows runs_used>=max_runs -> budget else pause; upgrade_ticket_budget rebuild preserves); budget paths hub_ticket_for_dispatch/hub_close_ticket_budget/charge_dispatch record budget, tools.rs explicit blocked_on_user records pause (title-only preserves; close clears); release_unstarted lifts budget block active with Ticket change event when runs_used<max_runs after refund, pause stays; extend_ticket_budget lifts only budget block; TicketIntent additive blocked_reason omitted when None.
- Task2: Plan.frozen_seats (profile id or OneShotCli, concrete model, vendor, effort) included in digest with legacy digest fallback; Plan::load/verify validate; ResumeSeatPlan passed via scoped thread-local guard; resume resolves frozen profile by id/model-offer/kind-vendor or OneShotCli, missing profile/model or vendor mismatch pauses Running council to awaiting_user with escalation_reasons before any provider call; legacy plans resume only unique distinct vendor profile else pause; new/single-profile unchanged; model offer validated for openai_compat and CLI kinds (F1 in 43506ba).
- Task3: hub_api_turn_events durable request_send/tool_call rows (authorized running turns, idempotent send); ApiHubProvider::with_before_send called after model/credential checks before HTTP send; API tool calls recorded before execute; classify_hub_turn_end_reason/finish_error_classified derive end reason from phase/effects/receipt/hold/stop_unknown (no send/tool -> never_started requeue/retry incl prepared DSH/mcode Refused; any send/tool -> exit no requeue incl later Profile/Credential/Refused; stop_unknown -> host_lost); end_without_reply/hub_recover_inputs apply same rule, with new turns.api_effect_tracked marker (hub_authorize_api=1 for real API providers; legacy untracked authorized os_proc_id NULL stays conservative host_lost; tracked pre-send requeues never_started) (F2 in 43506ba).
- Fix 43506ba: project_delete deletes hub_api_turn_events for project turns next to hub_api_replay; test DELETED_TABLES + seeded row + remaining count (main test named in commit body, rule 4); CLI profile model-offer validation; api_effect_tracked recovery marker + tests.
- Tests: Task1 store migration/budget paths/extend preservation, core recovery refund lifts budget not pause, hub triage exhaustion/refund, daemon ticket pause tool; Task2 plan digest/profile swap, prepare pause/legacy digest, production council resume reorder/removed profile/model/one-shot pin, legacy unique vendor, CLI model offer validation; Task3 store replay recovery matrix, api_provider before_send, daemon api_turn round2 credential no requeue counter/memory=1, first profile fail requeue retry, DSH refusal retry, phase classification. 11 main tests changed only by profile:None field; extending_only_unblocks... only raw SQL reason setup; all_project_tables... classification/seeded rows — all named in commit bodies, assertions not weakened.
- Review rda12adef (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES B1 hub_api_turn_events unclassified (also host gate failure) + F1 CLI model offer + F2 tracked pre-send recovery; fixed by 43506ba. Review verified fmt/clippy clean, privacy-scan 7ed2245 clean, store/core/hub/daemon targeted tests pass; loopback API and DSH private-home tests sandbox-environment failures only. Host gate on aa15074: 1283 passed, 1 failed (same table classification); all new acceptance tests pass on host.
- Behavior note: after a tool call, a later-round Profile/Credential failure ends exit (no pause); next turn fails before sending, ends never_started, pauses and requeues, so no input lost.
- Reminder: every new store table must be classified in project_delete.rs and its project_delete test.

Checks pending: host gate on 43506ba (fmt/clippy/workspace tests/privacy scan) and macOS/Windows CI; no re-review budget remains.

Windows CI fix (after the merge reviewer's Windows run 50450814456 failed clippy dead_code on `finish_error`): `fix(daemon): build finish_error only where its test caller builds` (Run r23aa59ed, agy / gemini-helium-high / high; Ticket extended to 6 Runs) — `#[cfg(test)]` → `#[cfg(all(test, unix))]`, matching its only caller `one_shot_tests.rs`.

### Merge review verdict — a-recovery (merge reviewer, 2026-12-19): MERGED

A-class group 5a (S5a-C08, S3-C04, S3-C10). Ticket t7b63d3fe, 6 Runs, every Worker on `agy` / `gemini-helium-high` / high (the first Gemini Helium Runs): r2e4cfbff (Task 1), r18396715 (Task 2), r33388cc8 (Task 3), fix r364032c8, Windows fix r23aa59ed. Review rda12adef (dsh deepseek-flash max) REQUEST CHANGES: B1 `hub_api_turn_events` unclassified for project deletion (the merge reviewer's host gate at aa15074 found the same: 1283 passed, 1 failed), F1 frozen CLI seat profiles did not check the model offer, F2 a tracked API turn with no send was still treated as uncertain on recovery; all fixed in r364032c8 (project delete removes the rows before their turns; `turns.api_effect_tracked`, legacy turns stay conservative). The first lead branch 6de5275 then failed Windows CI only (run 50450814456): clippy dead_code on `finish_error`, whose only caller is a `cfg(all(test, unix))` module; r23aa59ed made it `cfg(all(test, unix))`; rebuilt as `lead/a-recovery-2` (no force-push).

Merged commits on main (rebased onto a22af1d): 07332dc, 04a446b, 5b171ab, ba9b432, a194ed0, report b4d00b2. Host gates: Task 1 early check 6/6 at 94ee366; aa15074 1283/1; 43506ba fmt and clippy clean, 1286 passed, 0 failed; final b4d00b2 fmt, workspace clippy `--all-targets -D warnings` and the one-shot tests clean. CI at b4d00b2: check 50455610653 macOS and Windows passed; privacy-scan 50455610635 passed. Changed main tests are named in the commit bodies (11 `CouncilParticipant` literals gain `profile: None`; `extending_only_unblocks_exhausted_tickets_and_preserves_create_replays` SQL setup; `all_project_tables_are_classified_and_deleted` new table); no assertion weakened. The merge reviewer read all commits. Behaviour note: after a tool call, a later-round Profile or Credential failure ends the turn as `exit` without pausing; the next turn fails before sending, ends `never_started`, pauses and requeues, so no input is lost.

Helium trial (user, 2026-12-19): correct cross-file code across store, core, hub and daemon with no design-level error; misses caught before merge were a project-delete table classification (neon made the same miss in stall-watch), two requirement edges found by review, and a Windows-only cfg.

## a-config-notify — rebuild incomplete Skill staging, notification validation/self-test, setup token recheck

Commits (result branch polyclave/r74952225 @ 6a2b165, based on main bee3090):
d16b715 fix(hub,store): rebuild incomplete Skill staging and report unknown leftovers (Task1 R36)
770dd2a fix(hub,daemon): validate notification channels once and test every channel (Task2 S3-C05)
6a2b165 fix(daemon): recheck the kept CLI token when setup finds the entry unchanged (Task3 R70)

Changes:
- Task1: StagingState/classify_staging in evolution/skills.rs: exact staging-name regular non-symlink (Unix single-link) file whose bytes are a strict prefix of expected text is an interrupted write, removed/re-staged during recovery and next publication (including 0-byte prefix); all other leftovers (different/longer bytes, directory/non-regular, symlink/reparse, hard-linked prefix, non-retry complete staging, unrelated hard-linked complete file) remain conflicts, never deleted, with readable message naming <vendor>/skills/<dir>/<filename> and read-only sync_conflicts in local_skill_statuses; publication compensates prior vendors, preserves pending/active version chain (old active), surfaces underlying refusal message, never touches user files (including user .polyclave-*.tmp); stage4.rs unchanged (existing transaction/pending/supersedes chain already atomic); 5 real-path tests including fault-injection prefix crash + restart resume, foreign leftover refusal/report, all-or-nothing second-vendor conflict.
- Task2: notify.rs single validate_notification_channel (kind, private endpoint, ntfy 1-64 alnum/-/_ topic + same-origin target; same validator used by HTTP save (409 policy_violation naming kind/endpoint/topic) and send (final validate_private_endpoint before posting)); test_notification_channels/HTTP POST /api/notifications/test tests every enabled channel, returns per-channel id/delivered/error_class/error and delivered/failed counts, never stops at first failure; GET channels returns additive NotificationChannelStatusDto with validation_error and never deletes invalid saved rows; additive proto DTOs + generated proto.ts only; loopback tests for invalid topic, 3 channels middle unreachable delivered/failed/delivered receiver got /ch1+/ch3, legacy invalid channel kept/reported.
- Task3: store stage3 read-only inspect_device_token/inspect_device_token_at (SQLITE_OPEN_READ_ONLY|NO_MUTEX, regular file, no migration/last_seen_at/dir creation, includes revoked rows); setup plans check token for any existing Polyclave entry: valid owned CLI token this label stays unchanged (no write/backup/new token/last_seen_at), revoked owned CLI token plans update (replace revoked token) with <redacted> preview, confirmation, backup, TOCTOU recheck, atomic write, rollback, one fresh CLI token for label, rewrites only Polyclave entry preserving unknown Claude JSON/Codex TOML bytes; missing/wrong-label/non-CLI/remote token refused CONFLICT (original preserved) per safer rule-7 reading preserving existing ownership invariant; real polyclaved setup e2e install/revoke/dry-run/decline/--yes/third unchanged, plus 4 new tests.
- No new store tables (no project_delete classification change); no existing main tests modified/weakened; no literal home/user paths; loopback notification only; no new deps.

Review rb3f2dff3 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): APPROVE WITH NITS, no blockers; fmt/clippy clean, privacy-scan bee3090 clean, store 158/158, Task1 skills 10/10, Task3 setup 10/10+3/3, Task2 units 2/2 + save rejection 1/1; loopback HTTP/workspace parts sandbox-environment failures only, host gate/Windows CI required.
Follow-ups (non-blocking): dry-run read-only SQLite lookup creates polyclave.sqlite-shm/-wal sidecars; Task3 missing/foreign/non-CLI/remote token refusal vs literal plan rotation wording needs lead/user acceptance; Windows is_single_link hard-link prefix gap; host loopback tests still required.

Checks pending: host gate on 6a2b165 (fmt/clippy/workspace tests/privacy scan) and macOS/Windows CI.
