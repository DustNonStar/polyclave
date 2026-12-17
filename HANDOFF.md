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
- a-ticket-close — settle hand-merged lead branches by verified ancestry (with its verdict and the Windows exception)

## Current state (2026-12-17)

- **Active:** none. windows-flake merged (below); Windows CI is green again. a-ticket-close is archived; its tickets were settled and closed, and t6278dbc1 and t88a6922b were cancelled (user).
- **Next (user, 2026-12-17):** merge lead/ci-cache (Rust and npm caches in check.yml) and lead/readme-credit (drop the "co-developed by" vendor line from both READMEs), both rebased on this main. Then the agy token-refresh job (a refresh inside a Run replaced the managed-login symlink, causing LoginNeedsRelink; it was relinked by hand on 2026-12-17). Then the remaining A-class follow-up groups, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-17, from the Windows flake job):** Worker `dsh` / `deepseek-official/deepseek-flash` / max; review `agy` / `gemini-4-hydrogen-medium`, `review_only`. Earlier today: Worker agy hydrogen-medium with review mcode `MiniMax-M4` high. mcode/MiniMax stays supported.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; check whether an agy Hub needs the same unified-login entries; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## windows-flake — cancellation waits for the Windows helper tree exit

Commits (result branch polyclave/r911a0458 @ a9b2e0f, based on main 5ef30fc):
28a8fe6 docs: add work list for windows-flake
a9b2e0f fix(os): wait for Windows helper exit before confirming stop (Run r911a0458, dsh / deepseek-official/deepseek-flash, reasoning_effort max)

Changes:
- Root cause (product bug): Windows Process::cancel called TerminateJobObject before capturing the job member snapshot, and wait/drain relied on JobObjectBasicAccountingInformation ActiveProcesses and a post-termination PID snapshot. TerminateJobObject is asynchronous; Windows can report ActiveProcesses == 0 and an empty PID list while the helper process handles are still unsignaled, so host.wait() confirmed stop while process_identity(leaf_pid) still returned the same (pid, started_at).
- Fix in crates/polyclave-os/src/windows.rs: retain real job member process handles (SYNCHRONIZE | QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE) in Process and ManagedChild; terminate through the retained handles and wait on those real handles within the existing deadline (no sleep), rescan for descendants created while parents exit, and use TerminateJobObject only as a fail-closed safety net plus active-process accounting. Process::cancel snapshots members before terminating; Process::wait/kill_and_wait and ManagedChild::try_kill_and_wait drain the retained handles; CommandTree::drain shares the helper.
- cancellation_waits_for_the_helpers_exit_before_confirming_stop is unchanged (no sleep, no assertion weakened). Existing Windows tests changed only by adding retained: HashMap::new(), named in the commit body. New unit test drain_waits_for_retained_member_handles_when_job_accounting_is_empty.

Tests (review sandbox, macOS): cargo fmt --check passed; cargo clippy --locked --offline --workspace --all-targets -- -D warnings passed; cargo test -p polyclave-os --test supervision 11 passed/0 failed; scripts/privacy-scan.sh 5ef30fc clean; cargo test -p polyclave-os 31 passed/2 failed (private_fs tests blocked by macOS sandbox Operation not permitted, unrelated to windows.rs); workspace test stopped on the same sandbox-blocked managed_login test. Windows-only compilation/unit tests and whole Windows workspace suite (including polyclave-store and polyclaved) were not runnable here. Acceptance still requires whole Windows suite green and cancellation_waits_for_the_helpers_exit_before_confirming_stop green on at least 3 consecutive Windows CI reruns at the branch head.

Review: r6fcf69d7 (agy / gemini-4-hydrogen-medium / medium, review_only, valid_review true) over 5ef30fc..a9b2e0f: APPROVE, no blockers. No test weakening; only crates/polyclave-os/src/windows.rs and the work list changed.

Not done: whole Windows workspace suite, 3 consecutive Windows CI reruns, unsandboxed macOS workspace tests; CI verification belongs to the merge reviewer.

### Merge review verdict — windows-flake (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to a9b2e0f. CI at a9b2e0f (check run 50066928935) passed on three consecutive attempts, macOS and Windows each time: the cancellation test and the whole Windows workspace suite, including polyclave-store and polyclaved, which a-ticket-close had not yet run on Windows. Privacy-scan success. Host: `cargo clippy -p polyclave-os --all-targets --target x86_64-pc-windows-msvc -D warnings` clean; on macOS fmt, clippy -D warnings and workspace tests (61 suites) clean. On the same day lead/ci-cache, based on main without this fix, passed Windows once and lead/readme-credit failed it, which confirms the old failure was intermittent. The first agy Run after the manual relink (review r6fcf69d7) started normally.
