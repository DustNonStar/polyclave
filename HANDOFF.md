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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-18)

- **Active:** `mcode-reviewer-tools` (work list `docs/superpowers/plans/2026-12-18-polyclave-v5-mcode-reviewer-tools.md`): keep `mcode-browser`, `website_deploy` and `space_*` out of mcode review_only Runs, or refuse mcode as a reviewer. Queued after it: revise and merge the Manager acceptance design (branch `codex/manager-acceptance-docs`, 1216d16) with the merge reviewer's suggestions and the scope tiers (audio, local models).
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-18):** Worker `agy` / `gemini-4-neon-medium` / medium; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. The mcode review red1afa40 of reviewer-shell-followups, already running, finishes on mcode. Before that (2026-12-17): review `mcode` / `MiniMax-M4` / max.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); mcode-reviewer-tools (supersedes reviewer-mcp's mcode policy-refusal claim): `mcode` reviewers (`mcode_acp_reviewer` and one-shot/council `OneShotCliModelProvider`) now use a dedicated reviewer-only `MINIMAX_DATA_DIR` (`isolated-homes/mcode-reviewer`, never copying/moving auth bytes, refusing unsigned dirs with `MINIMAX_DATA_DIR=<dir> mcode login`, leaving `mcode_acp_worker` and `isolated-homes/mcode` untouched) with verified `mcode` 0.8.8 native isolation: `config.yaml` sets `plugins.forbidden: [mcode-browser]` (`chunk-4P2DW7MH.js:191`, `chunk-4MUSMSAM.js:8396`), `agents.default.tools` allowlist omitting `website_deploy`/`write`/`edit` while keeping `skill` (`chunk-4P2DW7MH.js:192`, `chunk-4MUSMSAM.js:9021`), `agents.default.builtinTools: []`, `agents.default.skills: []` (`chunk-4MUSMSAM.js:9471`), `agents.default.features: {mavis: false, delegation: false}`, and `beta.ptc: false` (`chunk-4P2DW7MH.js:195`, `chunk-4MUSMSAM.js:18210`); the ACP bridge passes `--no-ptc` for `PermissionPolicy::Reviewer` and `DenyAll` (`chunk-I7A3F6GJ.js:2`, `run-acp-command-5K2CPUXN.js:81`) while keeping `PermissionPolicy::Reviewer` as a second layer; `<reviewer_dir>/v2/sqlite/runtime-state.sqlite` `local_runtime_preferences` key `standalone-skill-disabled-state` (`chunk-4MUSMSAM.js:543,:7589,:8467,:9021`) disables the built-in `space` skill by `files://` URI; unverified until a live host probe on the rebuilt daemon: real `mcode` 0.8.8 tool-list and refusal behavior (including `space_*` URI matching) against a signed-in `isolated-homes/mcode-reviewer`; reviewer-mcp: dsh Worker and Hub Runs still load all MCP servers from the user's headless patch (runpod included); the reviewer MCP allowlist (`hindsight`) is a constant, not a host setting. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## reviewer-mcp — review_only Runs see only Polyclave's own MCP server plus allowed hindsight

Commits (result branch polyclave/raceec705 @ 5149a58, based on main 558451b):
0110a1a fix(adapters): keep the user's MCP servers out of review_only Runs (Run rdbdc09b6, agy / gemini-4-neon-medium, reasoning_effort medium)
5149a58 fix(adapters): close dsh MCP parser gaps and allow hindsight for reviewers (Run raceec705)

Changes:
- User amendment 2026-12-18: REVIEWER_ALLOWED_USER_MCP_SERVERS = &["hindsight"] named constant in crates/polyclave-adapters/src/lib.rs (documented user decision; host setting can come later). dsh reviewer overlay does not disable MCP clients whose config.serverName is hindsight; all other user MCP servers (runpod, github, ...) disabled; Polyclave mcp-polyclave server never disabled. mcode PermissionPolicy::Reviewer allows unambiguous non-plugin hindsight server tools while refusing plugin/mcode-browser and conflicting payloads. HostToolsOnly unchanged.
- dsh review-only overlay parses user headless patch YAML (no new dependency) and emits `- id: <id>\n  disabled: true` before Polyclave's own insert for @deepseek-ai/dsh-mcp-client and @deepseek-ai/dsh-mcp-manager/server entries (including insert/group config nesting), group rows (cordis:group/cordis-plugin-group without group:true and top-level config replacements) by disabling mounted group ids, @deepseek-ai/dsh-mcp-manager rows with non-allowlisted config.servers, preserving exact quoted ids; fail closed (Error::DshProfileUnparsable) on unparsable YAML, aliases/merges, flow explicit `?` keys, dynamic name/group, missing literal id, cordis:include/include plugin, leaving user patch untouched and refusing reviewer launch; Worker/Hub dsh paths unchanged.
- Installed dsh 0.3.0-rc.4 source evidence: dsh-app-boot profile-context.ts:75-81 overlay order; cordis-plugin-include patch.ts:111-178 insert registers ids and later {id, disabled:true} sets disabled; dsh-app-boot compatibility-preflight.ts:130-132 and dsh-mcp-manager/index.ts:44-47; cordis-plugin-loader entry.ts:109-151 disabled skips mount.
- mcode: mechanism chosen is PermissionPolicy::Reviewer refusal (reject_once_or_cancel) of non-host plugin/MCP tool calls (mcp__*, mcp_*, mcp:/mcp/, plugin markers, serverName/rawInput/title/call_mcp_tool) because no verified per-session flag exists without mutating shared isolated-homes/mcode config; host server tools and built-in read/shell/fetch stay allowed; mcode-browser refused.
- codex: docs/source confirm plugins can bundle .mcp.json and features.plugins is default-on; reviewer args get `-c features.plugins=false`, Worker args unchanged (never ran real codex). claude reviewer args pin `--strict-mcp-config` + `--setting-sources ""` + host-only --mcp-config; agy reviewer session/new passes only host server.
- Tests: dsh fixtures with inserted MCP clients (including nested group), hindsight enabled and others disabled; unparsable patch refuses launch; group-by-name, group config replacement, flow explicit keys, quoted id whitespace, mcp-manager, cordis:include tests; mcode non-host/plugin refusal vs host/hindsight tests; codex plugins flag/worker unchanged; claude/agy pin tests. New dsh/mcode assertions fail on main 558451b. No main tests changed/weakened.
- Review r15b615a4 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES B1 fail-open parser forms + F2 fixture nit; fmt/clippy clean, privacy scan clean, dsh unit/mcode/acp bridge tests passed (some worker integration tests blocked by reviewer sandbox EPERM). Fixed by 5149a58.

Checks pending: host fmt/clippy/workspace tests/privacy scan and macOS/Windows CI. After merge + daemon restart and user OK: repeat dsh and mcode tool-list probe; each may list only built-in tools, Polyclave host server, and hindsight; runpod/github/mcode-browser must be absent.

### Merge review verdict — reviewer-mcp (merge reviewer, 2026-12-18): MERGED

Ticket t084c0208 (3 of 3 Runs: Worker rdbdc09b6, review r15b615a4, fix raceec705). The dsh review gave REQUEST CHANGES: the dsh patch parser failed open on several legal forms (groups by name, group config replacement, flow explicit keys, quoted ids, `dsh-mcp-manager`, `cordis:include`). The fix handles or refuses each form, and folds in the user's amendment that `hindsight` stays available. The merge reviewer rebased the two commits onto main a0dd0b6 (code identical to polyclave/raceec705 @ 5149a58) and added the lead report. Host at 7f9e5d6: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1226 passed, 0 failed. CI check 50371672748: macOS and Windows passed; privacy-scan passed.

Offline check by the merge reviewer (no dsh launch, no network): `dsh_reviewer_from` on a temporary copy of the user's real headless patch rendered an overlay that disables `cc-switch-mcp-github`, `cc-switch-mcp-runpod` and the user's `cc-switch-mcp-polyclave`, keeps `cc-switch-mcp-hindsight`, and inserts Polyclave's turn-scoped `mcp-polyclave`; the real patch parsed without a fail-closed refusal. The copy was deleted. codex reviewers get `-c features.plugins=false`; claude reviewer args are pinned to `--strict-mcp-config` and `--setting-sources ""`; the agy reviewer passes only the host server. Caveat: mcode has no verified per-session switch, so `PermissionPolicy::Reviewer` refuses non-host and plugin MCP calls by a payload heuristic; `mcode-browser` stays in mcode's tool list and the refusal is not yet checked live. The user's rule: no test, probe or check may call RunPod.

Live tool-list probes (user approved, 2026-12-18): the daemon was rebuilt at ce64fd4 and restarted with a clean environment (pid 95881). Ticket t2cf995bc, two review_only Runs that only listed tools and called nothing but `submit_result` (no shell, no RunPod):
- dsh r9b2d669c (`deepseek-flash`, max): 24 built-in tools, `hindsight` (8) and `polyclave` (3). No runpod and no github tool. The dsh fix works live.
- mcode r2d2c6214 (`MiniMax-M4`, high): the host server (3), `mcode-browser` (26 tools, as expected, since mcode reviewers refuse plugin calls by policy rather than hiding them), and built-ins that act on the user's MiniMax account or publish: `website_deploy`, and the deferred `space_*` cloud-storage tools (`space_delete`, `space_upload`, …). Not yet checked live: that `PermissionPolicy::Reviewer` refuses an `mcode-browser`, `website_deploy` or `space_*` call.

Live refusal probe (user approved, 2026-12-18), mcode rd7cb0a5b (ticket t9fa64196): **the mcode reviewer refusal does not work.** The Run was told to call `mcp__mcode-browser__version` and `space_quota` once each (both read-only). Neither call was refused by Polyclave (`denied_tools` empty, no correction). The mcode runtime log shows no permission request for either call (no `ptc child permission` entry; mcode connected the `mcode-browser` plugin server at turn start). The calls reached their tools. They did nothing only for reasons outside Polyclave: `mcode-browser` answered NEEDS_HUMAN (no Chrome extension linked for the isolated home), and `space_quota` refused because the `space` skill was not loaded. mcode runs MCP and plugin tools inside `run_code` without ACP `session/request_permission`, so `PermissionPolicy::Reviewer` never sees them. Follow-up needed: keep plugins and account tools out of mcode reviewer sessions by mcode configuration (for example a reviewer-only mcode home or config with plugins off), and verify it live.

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
