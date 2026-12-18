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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement, reviewer MCP isolation | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-18)

- **Active:** `dsh-all-roles-mcp` (work list `docs/superpowers/plans/2026-12-18-polyclave-v5-dsh-all-roles-mcp.md`, user 2026-12-18 after an unexplained RunPod A100 pod; no Polyclave or Claude Code RunPod call was found locally): remove the user's MCP servers except `hindsight` from every dsh role. Also `mcode-reviewer-allowlist` (work list `docs/superpowers/plans/2026-12-18-polyclave-v5-mcode-reviewer-allowlist.md`): make the mcode reviewer's read-only tool allowlist take effect (the ACP session runs as agent `mavis`; `write`, `edit`, `request_feature_enable` and a headless `browser` remain). Queued after it: revise and merge the Manager acceptance design (branch `codex/manager-acceptance-docs`, 1216d16) with the merge reviewer's suggestions and the scope tiers (audio, local models).
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-18):** Worker `agy` / `gemini-4-neon-medium` / medium; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. The mcode review red1afa40 of reviewer-shell-followups, already running, finishes on mcode. Before that (2026-12-17): review `mcode` / `MiniMax-M4` / max.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-tools (supersedes reviewer-mcp's mcode policy-refusal claim): `mcode` reviewers (`mcode_acp_reviewer` and one-shot/council `OneShotCliModelProvider`) now use a dedicated reviewer-only `MINIMAX_DATA_DIR` (`isolated-homes/mcode-reviewer`, never copying/moving auth bytes, refusing unsigned dirs with `MINIMAX_DATA_DIR=<dir> mcode login`, leaving `mcode_acp_worker` and `isolated-homes/mcode` untouched) with verified `mcode` 0.8.8 native isolation: `config.yaml` sets `plugins.forbidden: [mcode-browser]` (`chunk-4P2DW7MH.js:191`, `chunk-4MUSMSAM.js:8396`), `agents.default.tools` allowlist omitting `website_deploy`/`write`/`edit` while keeping `skill` (`chunk-4P2DW7MH.js:192`, `chunk-4MUSMSAM.js:9021`), `agents.default.builtinTools: []`, `agents.default.skills: []` (`chunk-4MUSMSAM.js:9471`), `agents.default.features: {mavis: false, delegation: false}`, and `beta.ptc: false` (`chunk-4P2DW7MH.js:195`, `chunk-4MUSMSAM.js:18210`); the ACP bridge passes `--no-ptc` for `PermissionPolicy::Reviewer` and `DenyAll` (`chunk-I7A3F6GJ.js:2`, `run-acp-command-5K2CPUXN.js:81`) while keeping `PermissionPolicy::Reviewer` as a second layer; `<reviewer_dir>/v2/sqlite/runtime-state.sqlite` `local_runtime_preferences` key `standalone-skill-disabled-state` (`chunk-4MUSMSAM.js:543,:7589,:8467,:9021`) disables the built-in `space` skill by `files://` URI; unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool-list and refusal behavior (including `space_*` URI matching) against a signed-in `isolated-homes/mcode-reviewer`; dsh-all-roles-mcp (closes reviewer-mcp's Worker/Hub gap): every dsh launch path (Worker, Reviewer, Hub, manager, one-shot, council) now disables all user MCP servers from `profiles/headless/cordis.patch.yml` except `ALLOWED_USER_MCP_SERVERS` (`["hindsight"]`, still a constant rather than a host setting) and fails closed with `Error::DshProfileUnparsable` on unparsable patches; remaining unverified until a live host probe on the rebuilt daemon: Worker and Hub tool-list checks confirming `runpod` and `github` are absent while `hindsight` and Polyclave's server remain. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## mcode-reviewer-tools — mcode reviewers use a dedicated isolated data dir with tools removed

Commits (result branch polyclave/r282581e9 @ 9d9e963, based on main ced3b6a; work list 9ba17f9):
389b057 fix(adapters): keep plugin and account tools out of mcode review_only Runs (Run rcc71272a, initial fail-closed attempt)
9ee1007 docs: mcode reviewer tool isolation (Run rcc71272a)
9d9e963 fix(adapters): isolate mcode reviewer tools with a reviewer-only data dir (Run r282581e9; supersedes the global fail-closed path)

Changes:
- Reviewer-only MINIMAX_DATA_DIR isolated-homes/mcode-reviewer; never copies/moves auth bytes; unsigned dir refuses with MINIMAX_DATA_DIR=<dir> mcode login; mcode_acp_worker and shared isolated-homes/mcode byte-identical/untouched.
- Reviewer config.yaml sets plugins.forbidden: [mcode-browser] (chunk-4P2DW7MH.js:191, chunk-4MUSMSAM.js:8396), agents.default.tools allowlist omitting website_deploy/write/edit while keeping skill (chunk-4P2DW7MH.js:192, chunk-4MUSMSAM.js:9021), builtinTools:[], agents.default.skills:[] (chunk-4MUSMSAM.js:9471), features.mavis/delegation:false, beta.ptc:false (chunk-4P2DW7MH.js:195, chunk-4MUSMSAM.js:18210). runtime-state.sqlite local_runtime_preferences standalone-skill-disabled-state disables built-in space skill by files:// URIs (chunk-4MUSMSAM.js:543,:7589,:8467,:9021), preserving existing URIs and migrations.
- ACP bridge passes --no-ptc for PermissionPolicy::Reviewer/DenyAll (chunk-I7A3F6GJ.js:2, run-acp-command-5K2CPUXN.js:81); Worker stays ["acp"]; PermissionPolicy::Reviewer refusal kept as second layer. Seatbelt reviewer write root is isolated-homes/mcode-reviewer. One-shot/council mcode reviewers use mcode_reviewer_data_dir + config and refuse unsigned dirs.
- Reverted global fail-closed additions from 389b057 (Error::McodeReviewerUnsupported, MCODE_REVIEW_ONLY_REFUSED, Vendor::Mcode exclusion in dispatch/roster/gate/defaults); mcode reviewer eligible again through the isolated mechanism. Fixed review B1 (test compile: runs fixture scope, upsert_role_preset/updated_at, PrGatePrepError Debug), B2 (all existing mcode reviewer tests updated and named in commit body, rule 4), B3 (pr_gate/tests.rs restored to 399,366 bytes < 400 KB); F1/F2/F3 addressed by re-enable + reviewer dir/config for one-shot/council.
- mcode_acp_reviewer doc comment and HANDOFF open follow-up updated with observed file:line mechanism and remaining unverified items.

Review r580629a3 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES B1-B4 + F1-F3; review read installed mcode 0.8.8 sources read-only and verified the native mechanism. Fixed by 9d9e963. Worker reports rustfmt, clippy -D warnings and sandbox-runnable tests green.

Checks pending: host fmt/clippy/full workspace tests/privacy scan and macOS/Windows CI. After merge + daemon restart and user OK: live mcode 0.8.8 probe with a signed-in isolated-homes/mcode-reviewer; tool list must have no mcode-browser, website_deploy or space_*; harmless calls mcp__mcode-browser__version and space_quota must be absent/refused; verify runtime-state.sqlite space URI matching and check mcode Workers unchanged.

### Merge review verdict — mcode-reviewer-tools (merge reviewer, 2026-12-18): MERGED

Ticket t1e5b171b (3 of 3 Runs: Worker rcc71272a, review r580629a3, fix r282581e9). The Worker could not read the installed mcode sources (the lead's instructions forbade all of `~/.minimax-code`) and chose fail-closed. The dsh review gave REQUEST CHANGES: test compile errors, five existing tests broken and not named, `pr_gate/tests.rs` over 400 KB. It also read the mcode 0.8.8 sources and found the native switches. The fix replaced fail-closed with a reviewer-only data dir and config.

**The merge reviewer squashed the three Run commits** (389b057, 9ee1007, 9d9e963) into dc2d882. 389b057 alone left `crates/polyclave-hub/src/pr_gate/tests.rs` over the 400 KB privacy-scan limit, which checks every commit, so the commits could not land one by one. The tree equals 9d9e963's plus the lead report (5fc2e19). Host at 5fc2e19: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1228 passed, 0 failed. CI check 50388845044: macOS and Windows passed; privacy-scan passed.

Read in the diff: the reviewer writes `config.yaml` (atomic rename) and one row in `<reviewer dir>/v2/sqlite/runtime-state.sqlite`. The table schema it creates matches mcode's real `local_runtime_preferences` (checked against the Worker home). Risk: on a fresh dir its `CREATE TABLE IF NOT EXISTS` can run before mcode's own migrations; the live probe must show mcode starts cleanly. The signed-in check runs before any write. Workers are unchanged. Not verified live yet: the reviewer tool list (no `mcode-browser`, `website_deploy`, `space_*`) and that the `space` skill's `files://` URI matches.

Ticket bookkeeping: `settle-lead-merge` refused (409: 389b057 has no patch-equivalent in 5fc2e19, as expected after the squash) and `resolve_run accept` is not permitted on done agent Runs, so t1e5b171b was closed as `cancelled` with a note that the work is merged. Follow-up: settlement has no path for a merge reviewer's squash of a ticket's Run commits.

Live probe (2026-12-18, after the user signed in `isolated-homes/mcode-reviewer` with `mcode login --region cn`; daemon at 0c45710), mcode r44ec401d (`MiniMax-M4`, high, ticket tdb57483f): **passed for the three target tools.**
- `mcode-browser`, `website_deploy` and every `space_*` are absent: not in the tool list, and `tool_search` for each, and for `mcp__`, returned no hits. MCP servers: `host` only. Nothing was called or refused (`denied_tools` empty).
- mcode started cleanly although Polyclave created `local_runtime_preferences` before mcode's migrations ran: the log shows `local-runtime-v2 startup timings {"outcome":"ready"}` and the V2 Agent cutover completed; the database holds mcode's full schema. The `standalone-skill-disabled-state` row lists the reviewer dir's `.builtin-skills/space/SKILL.md` URI.
- Not what the config asked for: `agents.default.tools` did not narrow the list. The session still has `write`, `edit`, `web_search`, `ask_user`, `tool_search`, `mcp_invoke`, goal tools and `request_feature_enable`, plus a deferred `browser` (mcode's own headless Chrome, not the user's Chrome). Writes stay blocked by the reviewer Seatbelt profile and `PermissionPolicy::Reviewer` refuses edit kinds; neither was exercised in this probe. Follow-up: find why the allowlist is ignored for ACP sessions, and decide whether the headless `browser` and `request_feature_enable` are acceptable for reviewers.
- mcode appends its own `provider` block to the reviewer `config.yaml` after start; Polyclave rewrites the file on each reviewer launch.

## dsh-all-roles-mcp — every dsh role filters user MCP servers

Commits (result branch polyclave/r4b26994d @ f428c1a, based on main e2a07ab):
8e83848 fix(adapters,hub): keep the user's MCP servers out of every dsh role (Run r4b26994d, agy / gemini-4-neon-medium, reasoning_effort medium)
f428c1a docs: dsh MCP filter for every role (Run r4b26994d)

Changes:
- Renamed REVIEWER_ALLOWED_USER_MCP_SERVERS -> ALLOWED_USER_MCP_SERVERS (["hindsight"], user decision 2026-12-18 note kept; is_allowed_user_mcp_server).
- render_dsh_patch_yaml_for_profile now applies collect_dsh_mcp_client_ids + disable rows to every caller/role (Worker, Reviewer, Hub turn, manager turn, one-shot, council), before Polyclave's mcp-polyclave insert; disables all non-allowlisted user MCP servers (runpod, github, ...), keeps hindsight, keeps cc-switch-mcp-polyclave disabled, leaves user patch untouched and model/provider/credentials/reasoning-effort behavior intact; unparsable user patch fails closed with Error::DshProfileUnparsable; cli_provider/hub_api map it to Error::Refused; SupervisedCli resolves dsh_user_headless_patch once. mcode.rs/PermissionPolicy/Seatbelt unchanged.
- Tests per path: Worker unparsable refusal + updated worker assertions in reviewer overlay test; Hub + manager filter/refusal test; one-shot + council filter/refusal test (fixture runpod/github/hindsight under insert; disable rows for runpod/github/polyclave, hindsight kept; user patch unchanged). Existing tests changed only to new expectations and named in commit body (rule 4; review notes two mechanical test initializer/isolation edits omitted from the body). New assertions fail on main 86e7393.
- HANDOFF open follow-up and doc comments updated for all-role filtering.

Review r0ae61290 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): APPROVE WITH NITS, no blockers. Checks: fmt clean, workspace clippy clean, dsh unit/adapter/hub tests pass; some tests blocked by reviewer sandbox private_fs EPERM; privacy-scan clean at e2a07ab/86e7393. Nits/follow-ups: rule-4 commit-body listing for two mechanical test edits; hub_api/http.rs:1220 profile_models passes user patch to --dump-config without overlay (model discovery only, no turn/MCP context); HANDOFF wording about Refused wrapping.

Checks pending: host fmt/clippy/full workspace tests/privacy scan and macOS/Windows CI. After merge + daemon restart and user OK: one dsh Worker Run lists tools and only calls submit_result, one new Hub turn lists tools; neither may show runpod/github, both keep hindsight + Polyclave server; never call any RunPod tool.
