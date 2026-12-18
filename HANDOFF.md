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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-18)

- **Active (user, 2026-12-18):** `reviewer-mcp`: review_only Runs see only Polyclave's own MCP tools (dsh loads the user's runpod/hindsight servers; mcode loads the `mcode-browser` plugin). Work list: [reviewer-mcp](docs/superpowers/plans/2026-12-18-polyclave-v5-reviewer-mcp.md). Queued after it: merge the Manager acceptance design (branch `codex/manager-acceptance-docs`, 1216d16) with the merge reviewer's suggestions.
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-18):** Worker `agy` / `gemini-4-neon-medium` / medium; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. The mcode review red1afa40 of reviewer-shell-followups, already running, finishes on mcode. Before that (2026-12-17): review `mcode` / `MiniMax-M4` / max.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell-followups: the codex reviewer still cannot build (deliberately `sandbox_mode="read-only"` until codex has a verified mode with a read-only `cwd`, writable private scratch and network; its two new tests are regression guards, not fix evidence); `build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build`, so future `capabilities/` or `permissions/` would need staging too (F3); a `TAURI_CONFIG` passed in with its own `bundle.icon` wins (F4); calling `privacy-scan.sh` through a symlink exits 2 (F5); dsh Runs (reviewer included) load the MCP servers in the user's `~/.dsh/profiles/headless/cordis.patch.yml`: probe r6b05f5ec (2026-12-18) listed hindsight (8 tools), polyclave (3) and runpod (149, including `create-pod`, `delete-pod`, `create-endpoint`, with the user's RunPod credentials); a review_only Run can call them. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## settle-rebased — accept patch-equivalent Run commits in settle_lead_merge

Commits (result branch polyclave/r948c6b6c @ d5b53a8, based on main 621c912):
32b5203 fix(hub): settle a lead merge whose Run commits were rebased (Run r5c34d876, agy / gemini-4-neon-medium, reasoning_effort medium)
d5b53a8 fix(hub): reject unverified merge commits and fix settle-rebased tests (Run r948c6b6c)

Changes:
- Hub::settle_lead_merge keeps ancestor check first (verified_by="ancestor"). For non-ancestor result_sha: validates base_sha 40-hex commit, requires base_sha ancestor of result_sha, refuses if git rev-list --merges base..result is non-empty, runs git cherry <merged_sha> <result_sha> <base_sha> via run_clean_git, strictly accepts only non-empty output where every line is "- <40-hex-sha>", refuses "+" (naming Run and first missing commit), empty range, missing/invalid base, non-UTF-8/garbled output/git failure, and requires parsed matched count == git rev-list --count result --not merged base; records verified_by="patch_equivalent". Full-SHA, refs/heads/main, merger identity and unresolved non-done Run rules unchanged.
- ticket_lead_merges gains verified_by (ancestor|patch_equivalent, idempotent ALTER TABLE migration default ancestor); LeadMergeRunEvidence gains serde-default verified_by; Store adds LeadMergeCandidate and lead_merge_candidates_with_base (lead_merge_candidates preserved); settlement persist/read/conflict checks include verified_by; old rows read ancestor.
- Tests: parse_git_cherry_output unit test; real HTTP route scratch repo tests for rebased chained Runs (both patch_equivalent, repeat settle, ticket close done), changed content/missing commit/invalid base/empty range refusals naming correct Run, merge commit + non-ancestor base refusal, ancestor run verified_by ancestor; store old-row/legacy-JSON migration and verified_by persistence test. No main tests changed/weakened.
- Review ra999cfa5 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES with 4 blockers (unique worker_session_id fixture, fmt, type_complexity, git cherry omits merge commits) fixed by d5b53a8. Review ran store 149 tests, store settlement 3/3, parser test; privacy scan clean.

Checks: Worker reports cargo fmt --check and clippy -D warnings clean after fix. Host gate must run fmt/clippy/full workspace tests/privacy scan; macOS and Windows CI. After merge and daemon restart, merge reviewer settles td1783ff4 with merged_sha fbec85a and closes it done.

### Merge review verdict — settle-rebased (merge reviewer, 2026-12-18): MERGED

Ticket tf7f062d5 (3 of 3 Runs: Worker r5c34d876, review ra999cfa5, fix r948c6b6c). The dsh review (`deepseek-flash` / max, its first job as reviewer) ran fmt, clippy and the store tests itself and gave REQUEST CHANGES with four blockers. The most important: `git cherry` omits merge commits, so a merge commit with extra content inside the Run range would settle (reproduced in a scratch repo). The fix refuses any merge commit in `<base_sha>..<result_sha>`, requires `base_sha` to be an ancestor of `result_sha`, and requires the count of `-` lines to equal `git rev-list --count <result> --not <merged> <base>`. The merge reviewer read the final `settle_lead_merge` and the merge-commit test (an evil `--no-ff` merge that adds a file is refused and named). The ancestor path, full-SHA checks, `refs/heads/main`, the merger identity and the unresolved-Run refusal are unchanged; no main test changed. Old rows read as `verified_by = ancestor`.

The branch was based on main 621c912, so main fast-forwarded to 95cef5d with no rebase. Host at 95cef5d: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1212 passed, 0 failed, all ten settlement tests ok. CI check 50353430827: macOS and Windows passed; privacy-scan passed.

After the merge the daemon was rebuilt at 95cef5d and restarted with a clean environment (pid 27214). td1783ff4 (reviewer-shell-followups, rebased before its merge) settled with `merged_sha` fbec85a: all four Worker Runs `verified_by: patch_equivalent`. tf7f062d5 settled with d5b53a8: both Runs `ancestor`. Both tickets are closed as done. Follow-ups from the review: patch-ids ignore whitespace-only differences (inherent to `git cherry`); the store recheck does not include `base_sha`; `git` could get `--no-color` against a local color config.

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
