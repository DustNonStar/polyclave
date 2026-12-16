# HANDOFF

How this file works (user, 2026-12-16): it holds this index, the current state, the current job and the last merged job, in full. At each merge the merge reviewer moves older job sections verbatim into `docs/handoff/<phase>-<dates>.md` and adds them to the index below. Workers and the lead only append reports at the end, as before.

## Archive index

| Phase | Dates | File |
|---|---|---|
| Phase 1 to Batch 7 (v4 history, Node archive era) | 2026-11-25 – 12-02 | [phase1-batch7-2026-11-25_12-02.md](docs/handoff/phase1-batch7-2026-11-25_12-02.md) (was `docs/handoff-2026-11.md`) |
| Batch 8, Hub infrastructure and the gate pipeline | 2026-12-04 – 12-08 | [batch8-hub-gate-pipeline-2026-12-04_12-08.md](docs/handoff/batch8-hub-gate-pipeline-2026-12-04_12-08.md) |
| 8.2 Hub chat, agy ACP, 8.3 project delete, 8.4 CLI edition | 2026-12-08 – 12-09 | [hub-chat-agy-acp-cli-2026-12-08_12-09.md](docs/handoff/hub-chat-agy-acp-cli-2026-12-08_12-09.md) |
| M00: pre-Batch-9 docs and MiniMax onboarding (mmx, mcode ACP/Worker/Hub/perm) | 2026-12-14 – 12-16 | [m00-docs-minimax-2026-12-14_12-16.md](docs/handoff/m00-docs-minimax-2026-12-14_12-16.md) |
| A-class batch 1–6 integration and agy login fixes | 2026-12-16 | [integration-a-class-2026-12-16.md](docs/handoff/integration-a-class-2026-12-16.md) |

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

**[integration-a-class-2026-12-16.md](docs/handoff/integration-a-class-2026-12-16.md)**
- integration-batch1-6 — origin/main merged into the A-class batch 1–6 integration branch (with its two merge-review fixes and verdict)
- agy-legacy-login — adopt agy login links in an open nested folder (with its verdict)
- agy-unified-login — the agy Worker sandbox lets agy read its unified login (with its verdict)

## Current state (2026-12-16)

- **Active:** windows-tests (lead/windows-tests): Worker dsh `deepseek-official/deepseek-flash` max, review mcode `MiniMax-M4` max review_only (user, 2026-12-16). dsh-reasoning-effort merged (below), so dsh now applies an explicit effort.
- **Next:** Windows test failures, as a follow-up Task of windows-ci. The first one is `managed_login::tests::copied_login_requires_identity_and_content_and_only_revokes_the_copy` (from 1afdb2e): `Dir::ensure` on a Windows temp dir returns PermissionDenied "private entry changed or is unsafe". `cargo test` stops at the first failing crate, so the rest of the Windows suite (earlier mmx_text and `concurrent_mcp_leads_share_one_daemon` failures) is still unknown. macOS is green.
- **Dispatch models (user, 2026-12-16):** Worker `agy` / `gemini-4-hydrogen-medium` / medium; review `claude` / `claude-sonnet-5-5` / medium, `review_only`. mcode/MiniMax stays supported but is no longer the default Worker.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user. dsh effort now works (dsh-reasoning-effort); DeepSeek native routes accept only low, high, max or none, and an explicit medium/xhigh is refused before launch.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; check whether an agy Hub needs the same unified-login entries; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; Seatbelt audit of the codex/claude/dsh one-shots (they rely on vendor flags only).

## Recent jobs

## windows-ci — gate the Unix-only tests so Windows compiles (Worker dsh, review agy hydrogen; merge reviewer, 2026-12-16)

Commits: 9aafead fix(tests): gate Unix-only tests so Windows CI compiles (Worker DeepSeek, cherry-picked from the Run mirror ref, lead ready line message 2444); 52cabae fix(polyclaved): gate the council seat test constructor to Unix (merge reviewer: the constructor became dead code on Windows once its two callers were Unix-only, which failed clippy -D warnings).
Review: Run rb46efcef, agy `gemini-4-hydrogen-medium`, review_only: APPROVE. The Worker's reasoning_effort was dropped (dsh does not support it on main), so max was not exercised.
Tests: only `#[cfg(unix)]` / `#[cfg(all(test, unix))]` gates; no test deleted, no assertion changed; every gated test is named in the commit body. Host: fmt, clippy -D warnings, workspace tests clean.

### Merge review verdict — windows-ci (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 52cabae. CI at 52cabae (check run 49899080500): macOS success, privacy-scan success, Windows: fmt and clippy pass for the first time since 12-09; `cargo test` fails in polyclave-adapters lib on `copied_login_requires_identity_and_content_and_only_revokes_the_copy` (pre-existing in main from 1afdb2e, not introduced here). Merged because the branch removes every compile error and adds no failure; the Windows test failures are the follow-up Task.

## dsh-reasoning-effort — pass an explicit reasoning effort to DSH DeepSeek models (Codex-dispatched Worker DeepSeek; ported by the merge reviewer, 2026-12-16)

Commits: bce0ed0 fix(adapters): pass reasoning effort to DSH DeepSeek models (DeepSeek, from the unpushed local branch lead/dsh-reasoning-effort @ 0bc42a9, ported onto main bde7834; conflicts in hub_api.rs, adapters lib.rs and runner.rs resolved by keeping main's one-shot Scratch path and login errors and adding the three DSH errors); 5a1c2b2 fix(polyclaved): use the dsh effort expectation on Windows too (merge reviewer; Windows clippy unused variable in the new test).
Behavior: dsh `supports_reasoning_effort` true; explicit low/high/max is written into the `agent-default-model` overlay for Worker, review_only, Hub, Manager and one-shot paths; no effort leaves the user's profile and native default (no runner default of medium for dsh); DeepSeek native routes refuse explicit medium/xhigh before launch; an unreadable profile or a non-literal `agent-default-model` config fails closed.
Tests: new tests only (dsh_hub_effort.rs, adapters and core worker tests, hub_api one-shot test). Host: fmt, clippy -D warnings, workspace tests clean (61 suites ok).

### Merge review verdict — dsh-reasoning-effort (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 5a1c2b2. CI at 5a1c2b2 (check run 49911799751): macOS success, privacy-scan success, Windows fmt and clippy pass; `cargo test` stops at the known `copied_login_requires_identity_and_content_and_only_revokes_the_copy` failure (from 1afdb2e; windows-tests follow-up). Risk to watch: if the user's dsh headless `agent-default-model` config is not literal, dsh launches now fail closed with DshModelConfigUnresolved; the first windows-tests dispatch will show it. The old local branch lead/dsh-reasoning-effort and its worktree stay until Codex or the user removes them.
