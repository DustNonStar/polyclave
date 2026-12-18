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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-17)

- **Active (user, 2026-12-17):** `review-correction-prompt`: a review_only correction tells the reviewer which call was refused and not to retry it, because agy ends its own turn on any refusal (real check r8d3c1b98). Work list: [review-correction-prompt](docs/superpowers/plans/2026-12-17-polyclave-v5-review-correction-prompt.md). acp-reviewer-reject merged (below).
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-17, for a-blind-review):** Worker `agy` / `gemini-4-neon-medium` / medium; review `mcode` / `MiniMax-M4` / max, `review_only`. Before that: Worker `dsh` / `deepseek-official/deepseek-flash` / max with review `agy` / `gemini-4-hydrogen-medium`.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); dsh Hub test flake (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, bins/polyclaved/tests/dsh_hub.rs:174, a streamed Text event missing once on macOS CI); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## acp-reviewer-reject — a refused tool call must not cancel an ACP reviewer's turn

Commits (result branch polyclave/r1d90dee1 @ 3af5821, based on main 048f2ca):
3af5821 fix(adapters): refuse a reviewer tool call without cancelling the turn (Run r1d90dee1, agy / gemini-4-neon-medium, reasoning_effort medium)

Changes:
- Root cause: permission_answer_for_worktree under PermissionPolicy::Reviewer answered refused tool calls with {"outcome":{"outcome":"cancelled"}}; in ACP that cancels the whole prompt turn (agy r4be34667: approved=false then CancelCascadeInvocation), so agy/mcode reviewers lost their review after one refused call.
- Fix: Reviewer refused branch now answers reject_once_or_cancel(params). If the agent offers no reject_once, it stays cancelled (fail closed). Reviewer allowances (read/search/think + verified host MCP allow_once), denied_tools tracking, HostToolsOnly and DenyAll are unchanged; allow_always/reject_always are never selected.
- Tests: updated reviewer_permission_policy_allows_read_and_host_and_denies_write_shell_network (expects reject_once when offered; new no-reject_once and allow_always-only cases still expect cancelled), mcode_acp_bridge_end_to_end_with_fake_mcode and mcode_acp_bridge_worker_allows_write_permission_while_reviewer_denies_it (request 902 expects selected deny-write when offered), all named with reasons in the commit body and still refusing the call. Added real-path reviewer_refuses_edit_without_cancelling_turn_and_submits_review: /bin/sh wrapper execs a differently named fake ACP runtime via run_bridge under Reviewer; edit is refused, turn continues, host submit_result receives the review, denied tool is reported, no file is created/changed; fails on main e77a8d9.
- Follow-up recorded: PermissionPolicy::HostToolsOnly (Hub) still answers non-host tool calls with cancelled and has the same ACP turn-loss problem; DenyAll (one-shot PR Gate/council) also cancels. Both left unchanged in this job.
- Follow-ups from review: F2 denied_tools line is only emitted on end_turn without agent text, so a reviewer that continues and writes review text may not show the refusal to the host (real probe should read agy log); F3 real-path test uses in-process run_bridge, not Seatbelt/one-shot launch; F4 agy/mcode actual continuation after selected reject_once is decided by post-merge real agy probe.

Checks: review sandbox cargo fmt --check clean; cargo clippy/tests/privacy scan could not run in the read-only review sandbox. Host gate must run fmt/clippy/workspace tests/privacy scan; macOS and Windows CI. Post-merge with user OK: repeat real agy review_only write probe (write refused and Run still submits report).

### Merge review verdict — acp-reviewer-reject (merge reviewer, 2026-12-17): MERGED

Ticket t2add498a (2 of 3 Runs: Worker r1d90dee1, review rc6274140). The merge reviewer built lead/acp-reviewer-reject from the result branch polyclave/r1d90dee1 @ 3af5821 and added the lead report (c7e826a). main fast-forwarded to c7e826a. Host at 3af5821: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1191 passed, 0 failed. CI check 50199040010 passed on macOS and Windows; privacy-scan passed. The mcode review (`MiniMax-M4` / max, `valid_review: true`) gave APPROVE WITH NITS with no blockers. The merge reviewer checked the product diff (one branch in `permission_answer_for_worktree`) and the three changed main tests: each still refuses the call and keeps a `cancelled` case when no `reject_once` is offered, so none is weaker. Follow-ups: HostToolsOnly turn loss for the Hub, and the `denied_tools` report path (both in the current-state block).

Real agy check (user approved, 2026-12-17): the daemon was rebuilt at fc11763 and restarted with a clean environment (pid 22804). The same write probe as r4be34667 ran as agy review_only Run r8d3c1b98 (`gemini-4-hydrogen-medium`, ticket tc9de9c8e, closed). Result: not fixed for agy. The write was refused and nothing was written (worktree and `.git` clean), but the agy log again shows `Tool confirmation ... approved=false` followed at once by `CancelCascadeInvocation` in the first turn and in both correction turns, so the Run failed after two corrections without a report. agy offers a `reject_once` option (fixture `agy_1526_host_mcp_permission_payload`) and the bridge now selects it, so agy itself ends the turn on any refusal: the outcome Polyclave sends makes no difference for agy. Each correction turn was also refused at once because the probe's own instructions asked for the writes again. The fix still helps agents that keep going after a `reject_once` (mcode in the fake test; not checked live). Open question for the user: accept that an agy reviewer must not try a write, or change the review_only correction prompt to say which call was refused and that it must not be retried.

## review-correction-prompt — tell a reviewer not to retry a refused call

Commits (result branch polyclave/r6d538c19 @ 02ae77c, based on main b8d8f85):
b50c91e fix(core): tell a reviewer not to retry a refused tool call (Run r77ce129c, agy / gemini-4-neon-medium, reasoning_effort medium)
02ae77c fix(core): state refused calls generically in correction prompt (Run r6d538c19)

Changes:
- review_only correction prompt keeps submit_result instructions (run_id, branch, complete: true, report; complete review without changing files), adds "A call this review refused can end your turn; do not retry a refused call, even if the instructions ask for it.", asks to note skipped refused steps in the report, and when known adds "Refused last turn: <labels>." It no longer enumerates write/edit/delete/move/shell/network or claims only read/search, so the prompt does not conflict with the design's read-only review running existing checks. Worker correction prompt is byte-for-byte unchanged.
- Bridge now attaches bounded/redacted denied_tools labels (title 64/kind 24/max 8, token redaction + control-char collapse) to the existing terminal result event for all prompt exit paths including stopReason cancelled; no new protocol type. Runner re-redacts with launch secrets, bounds to 8 labels / 96 chars, and feeds labels only into the next review_only correction prompt.
- Tests: unit review_only_correction_prompt_warns_not_to_retry_and_worker_is_unchanged; adapters cancelled_turn_after_refusal_reports_redacted_bounded_denied_tools; real-path core review_only_correction_prompt_stops_refused_edit_retry_and_submits_report via /bin/sh wrapper exec reviewer-acp-runtime.py through production runner+bridge (turn 1 edit refused then stopReason cancelled; correction submits only if prompt says do not retry and names edit_file (edit); Run Done, corrections == 1, accepted report stored, worktree clean/HEAD unchanged; fails on main 0bbf49b). No existing main tests changed or weakened.

Review: r61adc344 (mcode / MiniMax-M4 / max, review_only, valid_review true): APPROVE WITH NITS, no blockers. Follow-ups: F1 labels refused before session/prompt are dropped (generic text fallback); F2 labels are agent-controlled single-line text after redaction/bounds (self-injection only); F3 HANDOFF Open follow-ups line needs update; F4 new tests are #[cfg(unix)] so Windows compiles but does not execute them.

Checks: review sandbox cargo fmt --check clean; cargo clippy/workspace tests/privacy scan could not run in the read-only review sandbox. Host gate must run fmt/clippy/workspace tests/privacy scan; CI green on macOS and Windows. Post-merge with user OK: rerun real agy review_only write probe; passes if write refused and Run submits report in a correction turn.
