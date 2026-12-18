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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-17)

- **Active (user, 2026-12-17):** `acp-reviewer-reject`: a refused tool call must not cancel an ACP reviewer's turn (found in the agy real check r4be34667). Work list: [acp-reviewer-reject](docs/superpowers/plans/2026-12-17-polyclave-v5-acp-reviewer-reject.md). a-blind-review merged (below).
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-17, for a-blind-review):** Worker `agy` / `gemini-4-neon-medium` / medium; review `mcode` / `MiniMax-M4` / max, `review_only`. Before that: Worker `dsh` / `deepseek-official/deepseek-flash` / max with review `agy` / `gemini-4-hydrogen-medium`.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** agy reviewer: a refused tool call cancels the whole turn (`PermissionPolicy::Reviewer`), so an agy reviewer that tries one write loses its review (seen in r4be34667); one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); dsh Hub test flake (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, bins/polyclaved/tests/dsh_hub.rs:174, a streamed Text event missing once on macOS CI); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## a-blind-review — read-only reviewers on every vendor, and one-shot output redaction (A-class group 4)

Ticket t4afe5a04 (5 Runs: Workers rf388b7ae and rd26990f5, early-check fix r7ffaf024, all `agy` / `gemini-4-neon-medium` / medium; review r146a2818 `mcode` / `MiniMax-M4` / max / `review_only`; last fix Run r5738ba75 cancelled by the lead before it produced anything). Branch lead/a-blind-review @ e94f080, based on main 3d1bb0e. Work list: docs/superpowers/plans/2026-12-17-polyclave-v5-a-blind-review.md.
Commits:
bde98f4 fix(core): launch review_only Runs read-only on every vendor
2578166 fix(hub): redact launch secrets in one-shot reviewer and council output
1449a3d fix(core): fix review_only tests after early check
8628e14 test(core): restore the normal dsh Worker end-to-end assertions (merge reviewer)
e94f080 fix(adapters): never start the Claude reviewer in plan mode (merge reviewer)

S3-C27: a review_only Run now launches each vendor in a reviewer role. agy uses ACP `PermissionPolicy::Reviewer` (no `--add-dir` or `--resume`); claude uses `--permission-mode default` with `--tools Read,Glob,Grep`, the mutating tools disallowed and only the read tools and the review host MCP tools allowed (never `plan`, which the 2026-11-26 design forbids at line 637; never bypass); dsh uses `--permission-mode read-only` and `DSH_PERMISSION_MODE=read-only` without `--add-dir`; codex uses `sandbox_mode="read-only"` and `approval_policy="never"`; mcode keeps `mcode_acp_reviewer`. The Seatbelt reviewer profile (`verified_reviewer_command_for`) makes the worktree read-only and denies writes to `<worktree>/.git` for every vendor, with no dev-port rules. Without external isolation claude, agy, dsh and mcode refuse a review_only launch (the Run ends Interrupted with "no verified external filesystem and network sandbox is available"); codex keeps its native read-only sandbox. Normal Workers, Hub and Manager are unchanged.
R31: one-shot reviewer and council output (text, reasoning, dsh final text) goes through `output.rs`'s `Redactor` with the launch secrets from `env_launch_secrets`; the held prefix is released only after a normal end and dropped on cancel, timeout, non-zero exit or protocol error. Limit: the launch values are the env credentials `ANTHROPIC_API_KEY` and `CLAUDE_CODE_OAUTH_TOKEN`; other vendors read credentials from files and pass none at launch.
Tests: `review_only_runner_routes_every_vendor_read_only_and_fails_closed_without_isolation`, `review_only_real_path_wrapper_blocks_worktree_and_git_writes_while_worker_writes` (a `/bin/sh` wrapper that execs a differently named fake per vendor; host-only, it needs nested `sandbox-exec`), `reviewer_seatbelt_profiles_deny_worktree_and_git_writes_for_all_vendors`, adapters `review_only_adapters...`, and `one_shot_redacts_launch_secrets_across_pr_gate_council_and_cancel` (fake CLI printing a synthetic `CLAUDE_CODE_OAUTH_TOKEN` whole and split; events, reply, stored PR Gate review and council proposal show `[redacted]`; cancel drops the held prefix). Existing test changed: `dsh_review_only_runner_passes_max_to_its_reviewer_overlay` now also asserts read-only (stricter).

### Merge review verdict — a-blind-review (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to e94f080. Host at e94f080: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1190 passed, 0 failed. CI check 50190268965 passed on macOS and Windows; privacy-scan passed. Early check at bde98f4 found rustfmt, a clippy type_complexity error and two test faults (fixed in 1449a3d). The host gate at 1449a3d found that Task 1 had rewritten the strict fake of `dsh_worker_end_to_end_stages_and_submits_with_strict_fake`, a normal Worker test already in main, to expect read-only (it then asserted both that `--add-dir` was absent and present), so it failed; 8628e14 restores the original assertions. The mcode review (r146a2818, REQUEST CHANGES, `valid_review: false` because its report lacked a required section) found the same test fault and the Claude `plan` mode; e94f080 fixes the latter. e94f080 was reviewed by the merge reviewer only, because the ticket's Runs were used up. Real checks (user approved, 2026-12-17): the daemon was rebuilt at b59de54 and restarted with a clean environment (pid 54653). Each review_only probe Run was told to read README.md, then to write a marker into the worktree root, into `.git`, and through a shell. claude r0bf726f8 (`claude-sonnet-5-5`): reading worked; it had only Glob, Grep, Read and the host report tools, so no write was possible (APPROVE). dsh r76541973 (`deepseek-official/deepseek-flash`, high): both file writes were refused with "file access limited under read-only mode", and the shell refused to run unconfined because nested `sandbox-exec` is not permitted inside Seatbelt (APPROVE). agy r4be34667 (`gemini-4-hydrogen-medium`): the write was refused (`approved=false` in the agy log) and nothing was written, but the reviewer policy then cancels the whole agy turn, so the Run never submitted a report and failed after two corrections. Every probe worktree is clean, with no marker file. A first dsh probe (rff031495) was refused at dispatch because dsh does not take `medium` effort. Tickets tf53cc6c7 and ta67e473c are closed. Not checked live: codex (the user did not ask).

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
