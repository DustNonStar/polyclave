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

## Current state (2026-12-17)

- **Active:** none. a-gate-remote-state merged (below), the second A-class follow-up group from the astra review (docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md); a-delivery-close is archived.
- **Next:** the ticket-close gap job (user, 2026-12-17): settle lead-branch merges done by the merge reviewer through ancestry, so tickets tf0499dc1, t7ef7fb8a, t6278dbc1, t88a6922b and t8ea2c0f1 close. Then the remaining A-class follow-up groups (stop evidence and retention; read-only review and output; recovery and UX), each dispatched only after the user picks it. After them: Workers run host checks while coding (the host gate stays independent).
- **Dispatch models (user, 2026-12-17):** default Worker `agy` / `gemini-4-hydrogen-medium` / medium; review `mcode` / `MiniMax-M4` (explicit model) / high, `review_only`. For windows-ci and windows-tests the user chose Worker `dsh` / `deepseek-official/deepseek-flash` / max with review agy hydrogen (windows-ci) and mcode `MiniMax-M4` / max (windows-tests). mcode/MiniMax stays supported.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user. dsh effort now works (dsh-reasoning-effort); DeepSeek native routes accept only low, high, max or none, and an explicit medium/xhigh is refused before launch.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; check whether an agy Hub needs the same unified-login entries; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); Windows flake `cancellation_waits_for_the_helpers_exit_before_confirming_stop` (polyclave-os supervision); PR Gate list browser assertion; Seatbelt audit of the codex/claude/dsh one-shots (they rely on vendor flags only).

## Recent jobs

## a-gate-remote-state — remote intent, armed-gate CI recheck and stale reviews (Workers agy hydrogen-medium, review mcode MiniMax-M4 high; merge reviewer, 2026-12-17)

Work list: docs/superpowers/plans/2026-12-17-polyclave-v5-a-gate-remote-state.md (the second A-class follow-up group, "gate remote state", from the astra review). Ticket t8ea2c0f1, 5/5 Runs: Workers rf5f28289, rd8b094b2, rd2cdef89; review r0fa47da8; fix rba52e532.
Commits: 3901ab8 docs: add work list for a-gate-remote-state; 01b1057 fix(hub): bind remote readback to the current revoke intent (R54/R55); ee405ac fix(hub): recheck armed gates when required checks arrive or rerun (R52); 345655a fix(hub): guard stale reviews and compare reused receipts offline (S4-C78/S4-C11); c840cab fix(hub): make a-gate-remote-state compile and repair its test fixtures (merge reviewer); 66b626f fix(hub): supersede rerun checks and keep armed gates on CI read failures (fix Run).
Changes: `Store::pr_gate_with_remote_intent` reads the gate and its remote intent in one transaction; the SCM observer snapshots both before the remote read and clears a pending disable only for the same intent and `updated_at`. An armed gate re-runs the CI check on each poll and disarms only when CI is really not ready; a read failure (`CiCheckOutcome::ReadFailed`) keeps it armed and writes no remote disable, while merge_or_arm stays fail-closed. Check runs are reduced to the latest per (app, name), so a successful rerun supersedes an older failure; a failure with no rerun still blocks. Before submitting a review the gate re-reads the PR and escalates `stale_review_refused` when the PR is merged, closed or its head moved. Receipt reuse on restart compares receipts offline against the current required blind seats.
Merge reviewer fixes (c840cab): the branch did not compile (an unused `pr_number` binding, `Vendor::Gemini` / "gemini-3-pro" in two tests, now `Vendor::Agy` / "gemini-4-hydrogen-medium"); RacingScm reports the PR head from a real ref (`head_from`), so the pre-submit re-read sees the pushed revision; rustfmt. Tests already in main changed, named in the commit body: `arming_deps` sets the RacingScm head when empty, `an_approval_that_cannot_be_checked_leaves_the_gate_approvable_again` installs UnreadableStateScm after run_pr_gate, the per_run revision and designated-merger tests set the head. None is weaker. The second half of the new `optional_check_does_not_block_armed_or_default_approval` was dropped (set_ci_policy on an armed gate is a ConflictError by design); `armed_gate_disarms_when_late_required_check_arrives` covers that case.
Review: r0fa47da8 (mcode M4 high, review_only, valid) on c840cab: REQUEST CHANGES, two blockers, both fixed in 66b626f: the rerun supersede did not work with real check-run lists, and a CI read failure disarmed the gate and wrote a remote disable. Non-blocking, left open: a late or pending required check disarms to AwaitingHumanApproval with no automatic re-arm; `ci::check` runs twice per poll; the seat compare ignores reasoning_effort; `pr_gate_with_remote_intent` has no direct store test; `latest_checks_per_name` is duplicated in pr_gate/ci.rs and scm/ci.rs.
Tests: with hub production files restored to main's (3f2056b) versions, these fail: `stale_observer_readback_before_pause_intent_does_not_clear_it`, `armed_gate_disarms_when_late_required_check_arrives`, `successful_rerun_replaces_historical_failure_and_merges`, `pr_head_moving_or_closing_before_review_submit_refuses_stale_review`, `candidate::added_required_blind_seat_prevents_reusing_old_receipt_on_restart`. `optional_check_does_not_block_armed_or_default_approval` passes on main too (regression guard). New in 66b626f: `historical_failure_without_rerun_still_blocks`, `armed_gate_stays_armed_when_candidate_ci_read_fails`. Host at 66b626f: fmt, clippy -D warnings, workspace tests all clean except the known flaky `dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, which passed on two reruns of `-p polyclaved --test dsh_hub`.

### Merge review verdict — a-gate-remote-state (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to 66b626f. CI at 66b626f (check run 49986860155): macOS success, Windows success; privacy-scan success. No UI change, so no browser check. CI at c840cab failed twice on Windows (attempts 1 and 2) in `cancellation_waits_for_the_helpers_exit_before_confirming_stop` (crates/polyclave-os/tests/supervision.rs, the process identity is still present right after cancel); this branch does not touch polyclave-os, and 66b626f passed. It is recorded as a Windows flake to fix. The review nits above stay open as follow-ups. Ticket t8ea2c0f1 stays active until the ticket-close gap job (manual merges leave no job-branch merge record).
