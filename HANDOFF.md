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
| A-class follow-up groups (astra review) | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-17)

- **Active:** none. a-ticket-close merged (below). Tickets tf0499dc1, t8ea2c0f1 and t7ef7fb8a are to be settled through the new route on the restarted daemon. t6278dbc1 and t88a6922b cannot be settled this way and wait for the user.
- **Next (user, 2026-12-17):** 1) the Windows flake job: `cancellation_waits_for_the_helpers_exit_before_confirming_stop` fails on Windows CI, and main is red there. 2) agy token refresh breaks the managed-login symlink (LoginNeedsRelink). Then the remaining A-class follow-up groups (stop evidence and retention; read-only review and output; recovery and UX), each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-17, from the Windows flake job):** Worker `dsh` / `deepseek-official/deepseek-flash` / max; review `agy` / `gemini-4-hydrogen-medium`, `review_only`. Earlier today: Worker agy hydrogen-medium with review mcode `MiniMax-M4` high. mcode/MiniMax stays supported.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; check whether an agy Hub needs the same unified-login entries; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## a-ticket-close — settle hand-merged lead branches by verified ancestry (Worker agy hydrogen-medium, review mcode MiniMax-M4 high; merge reviewer, 2026-12-17)

Work list: docs/superpowers/plans/2026-12-17-polyclave-v5-a-ticket-close.md. Ticket te2d6f32d, 3/3 Runs: Worker re99c9557; review r0b816c1c; fix r2cf988b9 (never started: agy LoginNeedsRelink, see below).
Commits: 229344e docs: add work list for a-ticket-close; 1e80e8b fix(hub): settle hand-merged lead branches by verified ancestry (Worker); 4cec3b2 fix(hub): make a-ticket-close compile and classify its new table (merge reviewer); e06a13d fix(hub): keep runs waiting for retry open and verify result SHAs exactly (merge reviewer, review F2/F4).
Changes: new table `ticket_lead_merges` (ticket, run, result_sha, merged_sha, merger, verified_at; cascades from tickets and runs; deleted with the project). `POST /api/tickets/{id}/settle-lead-merge {merged_sha, merger}` (same owner/device rule as close) verifies on the ticket's real repo that merged_sha is a commit in main and that every delivered Worker result SHA resolves to itself and is an ancestor of it. It then records the evidence in one transaction: idempotent for the same evidence, refusing conflicting evidence or a changed run set. `ensure_ticket_close` counts a recorded lead merge as delivery. A non-done Run blocks unless its resolution is `fail` or `confirm_failed`, so `allow_retry` still blocks. Gates with `merger_anomaly` still block (a-delivery-close rule unchanged).
Merge reviewer fixes: 1e80e8b did not compile (both new structs defined six times in hub.rs; a borrow of `gate.id` into a 'static closure in the store test). Test already in main changed: `all_project_tables_are_classified_and_deleted` now lists and seeds `ticket_lead_merges` (stricter). e06a13d adds `lead_merge_settlement_keeps_a_run_waiting_for_retry_blocking_close`, which fails with the Worker's predicate.
Review: r0b816c1c (mcode M4 high, review_only, valid) on 1e80e8b: REQUEST CHANGES. B1 (the duplicate structs) fixed in 4cec3b2; F2 (any resolution unblocked close, including allow_retry) and F4 (result SHA not compared after rev-parse) fixed in e06a13d. F3 was checked on the live ledger: tf0499dc1, t8ea2c0f1 and t7ef7fb8a can be settled (every result SHA is in main). t6278dbc1 (result 6afec91 was ported, not merged) and t88a6922b (result 7bffac7 is not in the local repo; gate gc7eedca2 still awaiting_human_approval) cannot settle this way and wait for the user. F5 (no HANDOFF entry on the branch) is covered by this section.
Tests: acceptance through the production router in a real temporary git repo (settle, then the normal close route), with negative cases: SHA not in main, result not an ancestor, close before settlement, conflicting evidence, unresolved and pending Runs, merger_anomaly. Host at e06a13d: fmt, clippy -D warnings, workspace tests (61 suites) all clean. With the build directory under the symlinked /tmp, `service_install_status_uninstall_real_path` fails on its canonical-path compare; it passes with the canonical /private/tmp path, so it is an environment artifact.
agy login: r2cf988b9 was refused because agy, during re99c9557, refreshed `antigravity-oauth-token-unified` by rename and replaced Polyclave's symlink with a regular file. With the user's approval, the file and its registry record were moved, not deleted, into Polyclave's backups folder (`agy-unified-relink-20261217T125004Z`), so the next agy Run relinks. The product fix is queued after the Windows flake job.

### Merge review verdict — a-ticket-close (merge reviewer, 2026-12-17): MERGED, with a Windows exception approved by the user

main fast-forwarded to e06a13d. CI at e06a13d (check run 50050644234): macOS success on attempt 3. Attempts 1 and 2 failed in the unrelated `sidebar-cleanup.mjs:61` browser assertion, which this branch does not touch. Privacy-scan success. Windows failed in all three attempts only in `cancellation_waits_for_the_helpers_exit_before_confirming_stop` (polyclave-os). main 22d876d fails the same way (check run 50045026873), so a green Windows run is impossible until that test is fixed. The user approved merging once macOS passed. Coverage gap: on Windows, cargo stops at the first failing test binary, so polyclave-store and polyclaved tests, including this branch's new ones, did not run there. The Windows flake job (next) must show them green on Windows. No UI change, so no browser check.
