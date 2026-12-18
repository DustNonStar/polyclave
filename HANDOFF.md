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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-17)

- **Active (user, 2026-12-17):** `reviewer-shell`: a read-only review may run existing checks and has the same network as Workers, while the worktree and `.git` stay read-only (spec 22 and 24, 2026-12-17). Work list: [reviewer-shell](docs/superpowers/plans/2026-12-17-polyclave-v5-reviewer-shell.md). review-correction-prompt merged (below).
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-17, for a-blind-review):** Worker `agy` / `gemini-4-neon-medium` / medium; review `mcode` / `MiniMax-M4` / max, `review_only`. Before that: Worker `dsh` / `deepseek-official/deepseek-flash` / max with review `agy` / `gemini-4-hydrogen-medium`.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); dsh Hub test flake (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, bins/polyclaved/tests/dsh_hub.rs:174, a streamed Text event missing once on macOS CI); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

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

### Merge review verdict — review-correction-prompt (merge reviewer, 2026-12-17): MERGED

Ticket t12d36fbe (3 of 3 Runs: Worker r77ce129c, review r61adc344, fix r6d538c19). The host gate at the lead's head 02ae77c was red: the new test `cancelled_turn_after_refusal_reports_redacted_bounded_denied_tools` did not compile (it called `run_bridge` without importing it), and the main test `bridge_reports_denied_tool_calls_when_turn_ends_without_text` failed with `write_file (edi[redacted])`. Labels went through `output::diagnostic`, which masks a tail that could start a secret because a diagnostic may be cut off; a label ending in the first letter of the turn token lost it. The merge reviewer fixed both on the branch in 3094297: the import, and a new `output::redact_complete` (whole secrets still masked, tested) used for labels in the bridge and the runner. No test was changed. Host at 3094297: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1196 passed, 0 failed. CI check 50210508933 passed on macOS and Windows; privacy-scan passed. main fast-forwarded to 2f71564. The mcode review (APPROVE WITH NITS) covered b50c91e; the wording fix 02ae77c and 3094297 were reviewed by the merge reviewer only, because the ticket's Runs were used up. Follow-ups: labels refused before `session/prompt` are dropped (generic text is used instead); the new tests are `#[cfg(unix)]`. The real agy probe waits for the user's OK.

Real agy check (user approved, 2026-12-17): the daemon was rebuilt at 115aa2e and restarted with a clean environment (pid 12608). The same write probe as r4be34667 and r8d3c1b98 ran as agy review_only Run rb0e7d363 (`gemini-4-hydrogen-medium`, ticket tf1415c36, closed). It passed: the Run ended `done` with an accepted report (APPROVE WITH NITS) and a "Skipped Steps (Refused by Review Sandbox)" section naming the refused `execute` (`run_command`) call. The agy log shows the first turn refused and cancelled (`approved=false`, then `CancelCascadeInvocation`), the first correction turn refused once more and cancelled, and the second correction turn using only allowed calls (all `approved=true`) before it submitted. The worktree and `.git` are clean, with no marker file. Two corrections were needed, which is the runner's limit, so a reviewer that retries twice would still lose its report. In its report agy listed the cargo checks and the privacy scan as skipped, because a review cannot run commands yet; this is the gap behind the open reviewer shell direction.

## reviewer-shell — read-only reviews run existing checks with Worker network

Commits (result branch polyclave/r89a50a81 @ 1894908, based on main 8f1adc4):
13a73f1 feat(adapters): let review_only Runs run commands and use the network (Run r257541db, agy / gemini-4-neon-medium, reasoning_effort medium)
1894908 feat(core): tell a review_only Run it may run existing checks (Run r89a50a81)

Changes:
- claude reviewer: --tools/--allowedTools now include Bash, WebFetch, WebSearch; --disallowedTools keeps Edit,Write,MultiEdit,NotebookEdit; --permission-mode stays default (never plan/bypass).
- agy/mcode PermissionPolicy::Reviewer: execute and fetch allowed with allow_once; edit/delete/move and missing/unknown kinds still refused with reject_once_or_cancel; never allow_always/reject_always.
- dsh reviewer: on the externally isolated reviewer path only, uses danger-full-access (DSH_PERMISSION_MODE=danger-full-access) so dsh-bash-sandbox runs commands directly under the outer Seatbelt instead of nested sandbox-exec, and the reviewer overlay disables tool-fs write/edit/applyPatch; outer Seatbelt keeps worktree and .git read-only. Normal dsh Worker/Hub launches remain workspace-write.
- codex reviewer: unchanged native sandbox_mode="read-only". Codex would need sandbox_mode="workspace-write" with sandbox_workspace_write.writable_roots limited to the private build/temp scratch (excluding worktree and .git), plus outer Seatbelt, as a follow-up.
- Every review_only launch gets CARGO_TARGET_DIR under turn scratch (<scratch>/cargo-target, or claude turn call home/cargo-target) with TMPDIR/TMP/TEMP under scratch/staging/polyclave-tmp; no new writable roots; worktree target/ is never written; runner turn cleanup unchanged.
- review_only start prompt keeps do-not-modify/commit, submit_result, report_blocked; adds may run existing checks and read public docs online, build output to $CARGO_TARGET_DIR and temp dir, report lists each check command/result and each skipped check reason. Worker start prompt and both correction prompts unchanged.
- Tests added: host-only Seatbelt real-path review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback (TurnRunner + MacosSeatbeltIsolation + /bin/sh wrappers execing differently named fakes for claude/agy/dsh/mcode; CARGO_TARGET_DIR write ok, worktree/.git/loopback denied, worktree clean, turn scratch cleaned); reviewer_adapters_set_private_cargo_target_dir_and_vendor_shell_args; reviewer_seatbelt_profile_allows_outbound_443_and_denies_git_writes_and_allows_cargo_target_dir; review_only_start_prompt_allows_existing_checks_and_keeps_delivery_rules. Updated old-expectation main tests (all named with reasons in commit bodies): review_only_adapters_use_read_only_flags_and_fail_closed_without_isolation, reviewer_permission_policy_allows_read_and_host_and_denies_write_shell_network, dsh_review_only_runner_passes_max_to_its_reviewer_overlay, review_only_runner_fails_closed_without_isolation_and_routes_through_reviewer_command, review_only_real_path_wrapper_blocks_worktree_and_git_writes_while_worker_writes, worker_instructions_include_dev_ports_and_loopback_bind. Worktree/.git deny, fail-closed, and allow_always assertions kept.

Review: r88396ee9 (mcode / MiniMax-M4 / max, review_only, valid_review true): APPROVE WITH NITS, no blockers; five required checks all yes.

Follow-ups from review:
- F1 workspace-wide cargo checks still fail inside a read-only reviewer: apps/polyclave-app/src-tauri/build.rs creates icons in the read-only crate dir; cargo fmt works and every crate except polyclave-app is clean (--exclude polyclave-app); small follow-up to skip/relocate icon creation when crate dir is not writable.
- F2 scripts/privacy-scan.sh uses a here-document temp file that cannot be created inside the read-only reviewer shell; small follow-up to feed python without a here-doc (manual equivalent found no issues).
- F3 dsh tool-fs overlay replaces config wholesale; verify real dsh review_only Run (restate full config if reads fail).
- F4 codex needs recorded above.
- F5 two main test names/comments are stale (still say shell/network denied/read-only); optional rename. Loopback probe uses /usr/bin/python3 and final listener.accept() WouldBlock is authoritative.

Checks: review ran cargo fmt --check clean; clippy --locked --offline --workspace --exclude polyclave-app --all-targets -- -D warnings clean; targeted core/adapter tests partly blocked by read-only sandbox; host gate must run fmt, full clippy, workspace tests, privacy scan; CI green on macOS and Windows. Post-merge with user OK: one real review_only Run each on claude, agy, dsh, each must run cargo fmt --all -- --check (or another quick existing check) and report it while a worktree write is still refused.
