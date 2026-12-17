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

## Current state (2026-12-17)

- **Active:** none. a-delivery-close merged (below), the first A-class follow-up group from the astra review (docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md).
- **Next:** the remaining A-class follow-up groups (gate remote state; stop evidence and retention; read-only review and output; recovery and UX), each dispatched only after the user picks it. After them: Workers run host checks while coding (the host gate stays independent).
- **Dispatch models (user, 2026-12-17):** default Worker `agy` / `gemini-4-hydrogen-medium` / medium; review `mcode` / `MiniMax-M4` (explicit model) / high, `review_only`. For windows-ci and windows-tests the user chose Worker `dsh` / `deepseek-official/deepseek-flash` / max with review agy hydrogen (windows-ci) and mcode `MiniMax-M4` / max (windows-tests). mcode/MiniMax stays supported.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user. dsh effort now works (dsh-reasoning-effort); DeepSeek native routes accept only low, high, max or none, and an explicit medium/xhigh is refused before launch.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; check whether an agy Hub needs the same unified-login entries; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; Seatbelt audit of the codex/claude/dsh one-shots (they rely on vendor flags only).

## Recent jobs

## a-delivery-close — atomic settlement, ticket close and delivered state (Workers agy hydrogen-medium, review mcode MiniMax-M4 high; merge reviewer, 2026-12-17)

Work list: docs/superpowers/plans/2026-12-17-polyclave-v5-a-delivery-close.md (the first A-class follow-up group, "delivery and ticket close", from the astra review). Ticket tf0499dc1, 5/5 Runs: Workers r36623616, r9cd592f3, r53c742b0; review rcbe4eeeb; fix r253f4e98.
Commits: 610e154 docs(plans): add a-delivery-close work list; ca42bb7 fix(hub): make gate settlement and recovery atomic and idempotent (R57); 67f5d3c fix(hub): unify ticket close with delivered members and merger exceptions (R58/S2-C19); 7994f00 fix(ui): show local branch publication and integration truthfully (R56); 3b0b368 fix(hub): make the a-delivery-close branch compile and rustfmt clean (merge reviewer: `actor` moved into the blocking closure, MirrorManager built with a root, rustfmt); cd3718a fix(hub): finish settlement recovery and repair the local recovery test (fix Run: fixture repo paths and gate status Approved before the approval call); 877b1ef fix(hub): create the test MirrorManager root before use (merge reviewer, fixing 3b0b368).
Changes: one `checkpoint_hosted` settlement path for the PR Gate immediate merge and the SCM observer poll, with the approver frozen at approval and recovery that never merges twice; `ensure_ticket_close` closes on delivered members and records merger anomalies; the inspector labels a local-only per-run publish "published (not merged)" (review tone) and keeps "merged" for a real local job-branch merge.
Review: rcbe4eeeb (mcode M4 high, review_only, valid) on 7994f00: APPROVE WITH NITS. It could not run cargo, so it did not see that 7994f00 did not compile. Nits left open: `record_remote_merge` is still pub with no production caller; the `ensure_ticket_close` join widened to `r.ticket_id = g.ticket_id` needs a negative test; `localPublishHint` is unreachable; `LocalResult` still writes in two steps (out of scope); the pr-gate-approval.mjs change is not named in its commit body (it only adds a block; existing assertions unchanged).
Tests: new tests only, plus the added block in pr-gate-approval.mjs. The acceptance test `hosted_approval_interrupt_between_landing_and_settlement_recovers_without_second_merge` fails with hub pr_gate.rs, scm_observer.rs and settlement.rs restored to main's versions. Host at 877b1ef: fmt, clippy -D warnings, workspace tests (61 suites ok), UI typecheck, build and test:browser all clean.

### Merge review verdict — a-delivery-close (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to 877b1ef. CI at 877b1ef (check run 49972142765): macOS success, Windows success; privacy-scan success. Hand check at 1440x900 and 375x812 through the pr-gate-approval fixture in Chrome: the local publish card shows an orange "published (not merged)" pill with "not integrated" in its detail, the picker option reads "g_local_pub · published (not merged) · local/repo"; the local job-branch merge shows a blue "merged" pill; no horizontal overflow at 375. Screenshots were looked at and not committed. The review nits above stay open as follow-ups.
