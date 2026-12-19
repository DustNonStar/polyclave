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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement, reviewer MCP isolation, mcode reviewer tools, dsh MCP filter for every role, mcode reviewer allowlist | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-18)

- **Active:** none. `a-stop-evidence` merged (below). Next queued: `stall-watch` (work list `docs/superpowers/plans/2026-12-18-polyclave-v5-stall-watch.md`), then A-class group 5. Also queued: revise and merge the Manager acceptance design (branch `codex/manager-acceptance-docs`, 1216d16; it also edits `58-roadmap.md`).
- **Next (user, 2026-12-18; order in `NEXT.md` and the roadmap):** A-class group 3, then `stall-watch` (S7-C08 revised: the host ends a stuck command automatically; work list `docs/superpowers/plans/2026-12-18-polyclave-v5-stall-watch.md`), then group 5 and the loose gaps (with the squash-settlement, Hub turn-loss and `profile_models` fixes); then the M02 tool safety floor (no user MCP by default, startup tool check); then M09 Manager base; then M10. Each job only after the user picks it; Workers run host checks while coding.
- **Dispatch models (user, 2026-12-18, from 20:00 EST):** Worker `agy` / `gemini-4-neon-medium` / medium; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. If a job's authors include dsh deepseek-flash, its review uses agy neon or claude sonnet. Between 19:10 and 20:00 the Worker was `claude` / `claude-opus-5-5` / medium with agy neon reviews; no Run was dispatched on those.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-allowlist (updates mcode-reviewer-tools): verified in `mcode` 0.8.8 (`@minimax-ai/code`) that ACP `session/new` (`run-acp-command-5K2CPUXN.js:67`) passes no `agentName`, `session/set_mode` (`:81` `Ww`) switches only `Default`/`Plan` `interactionMode`, and `_Xt`/`uXt` (`chunk-4MUSMSAM.js:14874`) default the ACP session to built-in `mavis`; `config.yaml` only parses `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; no `agents.<name>` key exists) and `assets/agents/mavis/` has no `agent.md` override (`chunk-4MUSMSAM.js:7219`), so `agents.default` governs `mavis` via both `axl`->`Y0i` (`:8490`, `:9021`) and `Ler`/`UBu`->`YBs`->`hFc` (`:9310`, `:7227`, `:6563`). Reviewer `config.yaml` (`MCODE_REVIEWER_CONFIG_YAML`) now also sets `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`; `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye` — removes both `ask_user` and `request_feature_enable`), `beta.browserUseTooling: false` (`README.md:514-521`, `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`; `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320` `resolveTurnCapability` — removes deferred headless `browser`), `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`, `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771` `runtimeToolsFor`, `:14776` `JPo` — removes `get_goal`/`update_goal`), `agents.default.features.webSearch: true` (keeps `web_search`; `chunk-4P2DW7MH.js:192` `yl`, `chunk-4MUSMSAM.js:9026` `aou`, `:9021` `riu`/`Gsu`/`siu`, `:6563` `gFc`), and narrows `agents.default.tools` to the exact target set (removing `workspace_semantic_search` while keeping `skill` for `Q0i` and omitting `write`/`edit`/`website_deploy`/`ppt_preview`/`advisor`/`save_run_code_script`); `plugins.forbidden: [mcode-browser]`, `builtinTools: []`, `skills: []`, `features.mavis/delegation: false`, `beta.ptc: false` + `--no-ptc`, `runtime-state.sqlite` `standalone-skill-disabled-state`, `PermissionPolicy::Reviewer`, and Seatbelt stay active; Workers and `isolated-homes/mcode` remain untouched. Unremovable by config: `tool_search` and `mcp_invoke` (`KOc` at `chunk-4MUSMSAM.js:6526` hardcodes `alwaysExpose: !0` into `Mkn` at `:6476`; `host` MCP tools stay inline via `Rkn` at `:6475` or reachable through `tool_search`/`mcp_invoke` if deferred). Unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool list with these switches (confirming `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and deferred `browser` are gone, `host` `submit_result` arrives, and re-checking `write`/`edit` which both `Y0i` and `hFc` filter identically to `website_deploy` via `agents.default.tools`); dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## a-stop-evidence — unconfirmed stops isolate the Attempt, bounded waits, retention

Commits (result branch polyclave/r23996265 @ 13d27b4, based on main c483389; code baseline 09fab38):
81c894e fix(core): carry unconfirmed supervisor and Git stops into Attempt isolation (Task 1, S5b-C14 + S5b-C11)
cbf9ae5 fix(core,store): isolate unconfirmed external Git writes and keep their retention (Task 2, R19 + R66)
a2da56b fix(hub,daemon): bound unconfirmable waits in Hub turns and one-shots (Task 3, S3-C07 + S4-C35)
13d27b4 fix(hub,core): consume stop-unknown handoffs and quarantine staging stop (final fix for review r337b8a51 B1/B2 + F1-F4)

Changes:
- Task 1: spawn_supervised/authorization/post-cancel stop failures with is_stop_unconfirmed settle WriterCheck::Possible (Exit::unconfirmed; Attempt cancelled, Run needs_review) instead of plain error; ordinary start failures unchanged; Windows Job object same. CommandTree::drain wraps drain failures as typed StopUnconfirmed; GitError::is_stop_unconfirmed preserved through stage.rs; runs.rs commit_and_stage quarantines Attempt and returns Error::ConflictError (fix B2), ordinary Git failure Error::Invalid; quarantine (turns.writer_check='possible', mcp_revoked, attempt cancelled, run needs_review) blocks reuse/staging/verification until recovery.
- Task 2: unconfirmed external Git writes (admit, prepare_attempt, prepare_revision_attempt, sync_verified, retry_pending_result_sync) feed the same persistent turns writer_check='possible' record; recovery preserves same-boot possible and clears settled possible to excluded only when boot_epoch non-empty from earlier boot; project_delete live_work retains workspace while any generation has uncleared writer_check='possible' regardless current Run status; unrelated projects unchanged.
- Task 3: named UNCONFIRMABLE_STOP_WAIT_BOUND (3s), SUPERVISOR_STOP_ESCALATION_DELAY, CANCEL_DROP_GRACE; Hub turn and one-shot/council bound unconfirmable stop/pipe-drain waits, record stop-unknown (writer_check possible, end_reason host_lost, release marker kept), hand ProcessIdentity to isolation recovery instead of NotStarted/CancelledBeforeStart, detach blocked readers, return Error::Transport without claiming stopped; ordinary output/cancel and other projects unchanged.
- Fix 13d27b4: B1 persistent stop_unknown_processes table (Hub + one-shot identities with session/repo_cwd), sweep_stop_unknown wired into recover/Hub::new/Hub::drain, mutex released before exclude, None identities dropped from memory; B2 ConflictError; F1 deadlines derived from named bound; F2 MirrorManager::git supervised via cancellable_output (120s timeout) and revision/retry quarantine tests; F3 hub_claim BusyError while same session has uncleared possible writer, sweep-on-claim in Hub::drain; F4 documented detached thread lifetime.
- Tests added: Task1 supervision wrapper+helper (spawn_supervised returns StopUnconfirmed), command_tree_unix typed StopUnconfirmed, stage_author Git staging persistent quarantine, core worker unconfirmed supervisor stop quarantines Attempt while other project completes; Task2 core unconfirmed external Git writes feed isolation + recovery clears after reboot, recovery same-boot/prior-boot tests, store older-generation/session-level retention, joint HTTP production delete retains old workspace then deletes after reboot recovery; Task3 hub bounded wait wrapper+helper + other project, one_shot settle_bounded unit, one_shot+hub combined wrapper+helper with outer timeout; fix test stop_unknown_recovery_persists_consumes_and_unblocks_session. Changed main test: all_project_tables_are_classified_and_deleted (classifies stop_unknown_processes, seeded) named in commit body (rule 4). Stage_author new test updated to assert ConflictError per B2.
- Review r337b8a51 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES B1 (unconsumed in-memory stop-unknown queue/identity lost) + B2 (staging returned Error::Invalid) + F1-F5; fixed by 13d27b4. Review checks: fmt clean, workspace clippy clean, privacy-scan clean c483389/09fab38, targeted Task1/2/3 tests passed except core worker acceptance blocked by reviewer sandbox private_fs EPERM; Windows polyclave-os cross-check passed; each new test's main 09fab38 behavior reviewed (most fail/compile-fail/hang; spawn_supervised_returns_stop_unconfirmed... is a regression guard passing on main).

Checks pending: host gate on 13d27b4 (fmt/clippy/workspace tests/privacy scan) and macOS/Windows CI; no re-review budget remains. After merge: live check that stop-unknown frees unrelated work and isolation retains workspace until recovery (if exercised).

### a-stop-evidence — final mirror Git cancellation fix

Commit (result branch polyclave/r0e6faa96 @ 07485c1, on top of 13d27b4):
07485c1 fix(core): no fixed wall-clock limit on mirror Git calls (Run r0e6faa96, agy / gemini-4-neon-medium, reasoning_effort medium)

Changes:
- Removed the fixed 120s wall-clock deadline from MirrorManager::git while keeping polyclave_os::cancellable_output (supervised process tree, StopUnconfirmed on unconfirmable stop) and the output test hook.
- Added GitCancelState (weak registries for host shutdown flags and active Run cancel maps) and thread-local RAII with_run_scope on MirrorManager. RunManager::new registers closing (ensure_accepting) flag; TurnRunner registers its active Run cancel map.
- cancellable_output check closure now ends a mirror Git call only on host shutdown or cancellation of the owning Run, never on elapsed time. prepare_attempt/prepare_revision_attempt (worktree.rs) and active-turn verified_tip reconciliation run inside their owning Run scope; no-owner calls (e.g. admit first fetch, post-cancel settlement) end only on host shutdown.
- Tests added in crates/polyclave-core/src/mirror.rs: git_cancel_state_checks_owner_and_shutdown_only; mirror_git_has_no_wall_clock_limit_and_stops_on_run_cancel_or_shutdown (slow fake git via mkfifo barriers, no 2-minute wait; Run-owned call not ended by time/other Run cancel but stops on own Run cancel; no-owner call stops on host shutdown); turn_runner_cancel_aborts_in_flight_prepare_attempt_git. No existing tests in main changed.

Checks pending: host fmt/clippy/full workspace tests/privacy scan and macOS/Windows CI on 07485c1. Worker sandbox only ran targeted tests; slow_git scheduling test timed out due missing host Claude credentials in isolated home (environment), not code.

### Merge review verdict — a-stop-evidence (merge reviewer, 2026-12-18): MERGED

A-class group 3 (R66, S5b-C11, S5b-C14, S3-C07, R19, S4-C35). Ticket t7927449d, 6 Runs: Workers r9109890c (Task 1), refbdb6e6 (Task 2), r87703df0 (Task 3); review r337b8a51 (dsh deepseek-flash max) REQUEST CHANGES with B1 (stop-unknown handoff only in memory, never consumed) and B2 (staging quarantine returned `Error::Invalid`), both fixed by r23996265 together with F1–F4. That fix added a fixed 120 s wall-clock deadline on every mirror Git call (F2), which would fail the first fetch or checkout of a large repository; the merge reviewer required its removal (ticket extended by one Run), r0e6faa96 fixed it (mirror Git ends only on host shutdown or cancellation of the owning Run), and the merge reviewer reviewed that commit directly (no re-review Run left).

Merged commits on main (rebased onto f8f3340): 3bdb21e, 99c75a9, cc4ce38, 5de5617, 9cd2c31, report 3137682. Host gates: a2da56b 1247 passed, 0 failed; 13d27b4 1248/0; final 3137682 fmt and clippy `-D warnings` clean, 1251 passed, 0 failed. CI at 3137682: check 50431823865 macOS and Windows passed; privacy-scan 50431823887 passed. Early check of Task 1 on the host passed (4 targeted tests). Changed main test: `all_project_tables_are_classified_and_deleted` (classifies the new `stop_unknown_processes` table; named in the 13d27b4 body; no assertion weakened).

During Task 2 the Worker's own full `cargo test --workspace` hung twice inside its sandbox (acp_bridge `reviewer_refuses_edit_without_cancelling_turn_and_submits_review`, then worker `worker_cancels_without_correction_and_removes_only_turn_files`, each at 0% CPU); the merge reviewer stopped the test binary and then the whole cargo command with the user's OK. Workers now run only targeted tests. Follow-up queued by the user: `stall-watch` (S7-C08 revised: the host ends a stuck command inside a Worker turn automatically).

Open notes: R19's external-write isolation now reaches production because mirror Git runs under `cancellable_output`; Hub sessions with an uncleared possible writer refuse new claims until recovery clears them (F3); detached one-shot readers live until recovery excludes the descendants (F4, documented).

## stall-watch — host ends a stuck command inside a Worker turn

Commits (result branch polyclave/re60815ca @ 5e615ab, based on main 35e5e96):
cffdd42 feat(core): end a stuck command inside a Worker turn (Task 1)
c2c969a feat(daemon): stall limit setting and stuck-command records (Task 2)
5e615ab fix(core): clean stall-watch privacy and table classification (final fix for review r5e9dd161)

Changes:
- Moved shared turn-scope baseline/tree sampling to polyclave_os::TurnScopeProbe; Hub OsLivenessProbe delegates (Hub behavior unchanged). Worker runner adds four-condition stall watch (named constants DEFAULT_STALL_LIMIT_MINUTES=10, STALL_CPU_GROWTH_THRESHOLD=50ms, DEFAULT_STALL_POLL_INTERVAL=5s; configurable via TurnRunner stall provider): no CLI stdout/stderr/agent output, no worktree change outside root target/, summed post-baseline CPU growth below threshold, no host-visible network connection or Polyclave reference lock. Target = deepest process of newest post-baseline descendant chain; stop_single_process sends SIGTERM/SIGKILL (Unix) or TerminateProcess on rechecked handle (Windows) to that single process only, never CLI/supervisor/bridge/Run; PID reuse check compares sampled/fresh started_at. Each action records a stuck_command turn event (Run, turn, redacted command line, pid, duration, ended) and one lead Hub host message.
- Host setting stall_limit_minutes (default 10, 0 = record+lead message only, max 1440) via GET/PUT /api/settings/stall-limit; TurnRunner default provider reads Store setting live. Stuck-command records exposed on RunDto.stuck_commands (HTTP GET /api/runs/{id}, MCP get_run RunReportView) and GET /api/runs/{id}/events; additive proto DTO + generated proto.ts only.
- Fix 5e615ab: privacy-scan-safe runtime-split home-path fixtures in stall.rs (NOTE: earlier commits cffdd42/c2c969a still carry the literal blob in history; squash/rebase before privacy scan of all commits); classify host_stall_settings in all_project_tables_are_classified_and_deleted kept list (main test named in commit body); PID reuse guard, stop-failure recording, constant dedup, lsof -b, parser unit tests, doc/TS-derive cleanup; Windows condition-4 network check documented Unix-only.
- Tests: stall_watch real-path spawn_supervised /bin/sh wrapper exec differently named fake CLI child sleep 0% CPU holds output with short limit: ends child only, CLI sees failure writes file finishes turn normally, record names child; negatives CPU busy loop, CLI keeps printing, worktree writes untouched; all 5 passed on host gate at c2c969a (4 TurnRunner-level require host due private_fs sandbox). Unit tests stall::tests, single_stop, parser tests, store stall_settings, HTTP settings/get_run/events tests. Review r5e9dd161 checks: fmt clean, clippy clean, store 86+59, HTTP 3/3, proto 9+1, hub liveness 1/1, single_stop 1/1, core stall 4/4, runner 9/9; privacy scan failed at cffdd42 (fixed in new tree; history requires squash), project_delete classification failed at c2c969a (fixed in 5e615ab).
- Follow-up recorded: idle background dev server with listening socket could be selected by condition 3 if CLI quiet past limit; optionally exclude listening-socket processes from target selection later. Windows condition-4 network check is Unix-only without new Win32 IP Helper dependency.
- Checks pending: host gate on 5e615ab (fmt/clippy/workspace tests/privacy scan; squash required for privacy scan across history) and macOS/Windows CI.
