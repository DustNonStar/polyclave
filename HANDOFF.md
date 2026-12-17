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
- windows-ci — gate the Unix-only tests so Windows compiles (with its verdict)

## Current state (2026-12-16)

- **Active:** none. windows-tests merged (below): main is green on macOS and Windows for the first time since 12-09.
- **Next:** none queued by the user.
- **Dispatch models (user, 2026-12-16):** default Worker `agy` / `gemini-4-hydrogen-medium` / medium; review `claude` / `claude-sonnet-5-5` / medium, `review_only`. For windows-ci and windows-tests the user chose Worker `dsh` / `deepseek-official/deepseek-flash` / max with review agy hydrogen (windows-ci) and mcode `MiniMax-M4` / max (windows-tests). mcode/MiniMax stays supported.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user. dsh effort now works (dsh-reasoning-effort); DeepSeek native routes accept only low, high, max or none, and an explicit medium/xhigh is refused before launch.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; check whether an agy Hub needs the same unified-login entries; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; Seatbelt audit of the codex/claude/dsh one-shots (they rely on vendor flags only).

## Recent jobs

## dsh-reasoning-effort — pass an explicit reasoning effort to DSH DeepSeek models (Codex-dispatched Worker DeepSeek; ported by the merge reviewer, 2026-12-16)

Commits: bce0ed0 fix(adapters): pass reasoning effort to DSH DeepSeek models (DeepSeek, from the unpushed local branch lead/dsh-reasoning-effort @ 0bc42a9, ported onto main bde7834; conflicts in hub_api.rs, adapters lib.rs and runner.rs resolved by keeping main's one-shot Scratch path and login errors and adding the three DSH errors); 5a1c2b2 fix(polyclaved): use the dsh effort expectation on Windows too (merge reviewer; Windows clippy unused variable in the new test).
Behavior: dsh `supports_reasoning_effort` true; explicit low/high/max is written into the `agent-default-model` overlay for Worker, review_only, Hub, Manager and one-shot paths; no effort leaves the user's profile and native default (no runner default of medium for dsh); DeepSeek native routes refuse explicit medium/xhigh before launch; an unreadable profile or a non-literal `agent-default-model` config fails closed.
Tests: new tests only (dsh_hub_effort.rs, adapters and core worker tests, hub_api one-shot test). Host: fmt, clippy -D warnings, workspace tests clean (61 suites ok).

### Merge review verdict — dsh-reasoning-effort (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 5a1c2b2. CI at 5a1c2b2 (check run 49911799751): macOS success, privacy-scan success, Windows fmt and clippy pass; `cargo test` stops at the known `copied_login_requires_identity_and_content_and_only_revokes_the_copy` failure (from 1afdb2e; windows-tests follow-up). Risk to watch: if the user's dsh headless `agent-default-model` config is not literal, dsh launches now fail closed with DshModelConfigUnresolved; the first windows-tests dispatch will show it. The old local branch lead/dsh-reasoning-effort and its worktree stay until Codex or the user removes them.

## windows-tests — make the workspace test suite pass on Windows (Worker dsh deepseek-flash max, review mcode MiniMax-M4 max; merge reviewer, 2026-12-17)

Commits: f82a4c9 fix(windows): make the workspace test suite pass on Windows; 6dedebf ci: run all workspace test binaries with --no-fail-fast (diagnosis only); 13a16a8 style(os): rustfmt the Windows token helpers (merge reviewer); febb9ea fix(adapters): record published copy identity across NTFS tunneling; 1a78277 fix(tests): make two Windows test fixtures path-portable; dfaa411 fix(polyclaved): encode Claude project dirs safely in project cleanup; fad5618 revert: drop --no-fail-fast from the workspace test command; a899cec style(os): rustfmt the Windows file key helper (merge reviewer). Runs rf5bf4f2c and rdeb7e67e (dsh, effort max applied: the overlay carried `reasoningEffort: max`), ticket t7ef7fb8a 4/4.
Changes: the Windows private-entry check accepts the token's default owner (TokenOwner, Administrators when elevated) as well as the user, with the private DACL check unchanged; write_private_file shares read/write/delete (fixes concurrent daemon start ERROR_SHARING_VIOLATION); the login ledger records the published copy's identity, and on Windows compares copies by volume serial + file index because NTFS tunneling rewrites creation time (relink check unchanged); project cleanup uses Claude's current dir encoding and skips any name that is not one ordinary component (containment kept); mmx_text gated `#![cfg(unix)]` (POSIX shell fakes); two test fixtures made path-portable; a Python fake uses `python` on Windows.
Review: re5659017 (mcode M4 max, review_only) on 6dedebf: REQUEST CHANGES with the single blocker fmt (fixed in 13a16a8); it accepted the TokenOwner and share-mode changes as not weakening security. Marked valid_review false (missing report sections). The fix Run rdeb7e67e had no review Run (budget used); the merge reviewer read it.
Tests: no assertion in main weakened; gated and changed tests named in their commit bodies. The diagnosis run with --no-fail-fast (check run 49933840074) listed 9 Windows failures, all addressed. Host: fmt, clippy -D warnings, workspace tests clean (61 suites).

### Merge review verdict — windows-tests (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to a899cec. CI at a899cec (check run 49940178327): Windows success, privacy-scan success; macOS first attempt timed out in the offline browser test (offline-browser.mjs:167, no UI change on the branch), rerun success. Known flakes seen: that browser test and `dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl` (macOS, passed 3/3 on the host). Not verified on a real Windows machine; CI only.
