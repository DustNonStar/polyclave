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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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

## Current state (2026-12-17)

- **Active:** none. agy-token-refresh merged (below): a vendor token refresh inside an agy home is discarded and relinked, never written back to the user's login. ci-cache-2 is archived; the first cached main run (50107753955) passed on both OS within the 25-minute limit.
- **Next (user, 2026-12-17):** the remaining A-class follow-up groups (astra review groups 3, 4 and 5 and the loose gaps), each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-17, from the Windows flake job):** Worker `dsh` / `deepseek-official/deepseek-flash` / max; review `agy` / `gemini-4-hydrogen-medium`, `review_only`. Earlier today: Worker agy hydrogen-medium with review mcode `MiniMax-M4` high. mcode/MiniMax stays supported.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); dsh Hub test flake (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, bins/polyclaved/tests/dsh_hub.rs:174, a streamed Text event missing once on macOS CI); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

## agy-token-refresh — discard a refreshed agy login and relink it

Ticket td568e210 (6 Runs: first design r74d6fba0 + fix rdcb0b6d1 with two reviews, rejected; redesign Worker r8921aa49 `dsh` / `deepseek-official/deepseek-flash` / max, review r0f5f8623 `agy` / `gemini-4-hydrogen-medium` / `review_only`). Branch lead/agy-token-refresh @ c9390c9, based on main 95dca56.
Commits:
2473326 docs(plan): add the agy token-refresh work list
3d010ca fix(adapters): discard a refreshed agy login and relink it
9bb6c86 fix(adapters): compile the agy refresh discard on Windows and fix its test (merge reviewer)
c9390c9 test(adapters): gate the Unix-only agy refresh helpers on Windows (merge reviewer)

Problem: agy refreshes `antigravity-cli/antigravity-oauth-token-unified` by writing a new file and renaming it over the managed link in `isolated-homes/agy` (and `hub-homes/agy`). The next Run saw a regular file and was refused with LoginNeedsRelink (re99c9557 then r2cf988b9, 2026-12-17).

User decision (2026-12-17): never write a Run home's credential back to the user's login. The first design (receipt + nonce, then writeback into `~/.gemini`) was rejected at merge review: any command a Worker runs can write that path and the bridge would receipt it, so a prompt-injected Worker could replace or corrupt the user's own agy login. The user chose discard and relink, as in the manual fix that worked earlier that day.

Change (`crates/polyclave-adapters/src/managed_login.rs`): link modes are unchanged (symlink on Unix, copy on Windows). Only for `antigravity-unified-session` and `antigravity-cli/antigravity-oauth-token-unified`: when a ledger record exists and the destination no longer matches it, the destination is discarded if and only if its parent has the recorded identity and it is a regular, single-link file owned by the user (not a symlink, reparse point or directory). It is moved into the host-only registry without being read, checked again, deleted, and the entry is linked or copied afresh and recorded; a failed check restores it and refuses. Every other case still returns LoginNeedsRelink, and the user's source login is never written. Windows takes the link count and file key from an open handle through the new `polyclave_os::private_fs::link_count`, because std's `windows_by_handle` accessors are unstable.

Tests: `crates/polyclave-adapters/tests/managed_login.rs` adds a real-path test (a fake agy, a `/bin/sh` wrapper that execs `agy-upstream`, run through `spawn_supervised`, renames the token during the Run; the next provision relinks and the source bytes and identity are unchanged, for both homes), an outside replacement that is also discarded and never copied to the source, and refusals for a swapped symlink, a hard link, a swapped parent, a non-refreshing entry turned into a regular file and, where chown works, a file owned by another user; a unit test covers the ownership gate. The two positive tests fail on main 95dca56 (LoginNeedsRelink); the refusal tests pass on both. No existing test changed.

### Merge review verdict — agy-token-refresh (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to c9390c9. Host at c9390c9: `cargo fmt --check` and `cargo clippy --workspace --all-targets -D warnings` clean, `cargo test --locked --workspace` 1183 passed, 0 failed. CI at c9390c9: check run 50174090217 passed on macOS and Windows; privacy-scan passed. The earlier CI at 9bb6c86 failed Windows clippy on two Unix-only test helpers (fixed in c9390c9) and macOS on the unrelated dsh Hub test flake listed in the follow-ups. Review: the design meets the user's rule (no writeback, replaced file never read, source untouched); the merge reviewer added the Windows build fix 9bb6c86, which the Worker's review could not catch because no Windows build ran. Host privacy scan 95dca56..c9390c9 clean. Real check (user approved, 2026-12-17): the daemon was rebuilt at c9390c9 and restarted with a clean environment (pid 84371). A simulated vendor refresh renamed a dummy regular file (not a token) over `isolated-homes/agy/antigravity-cli/antigravity-oauth-token-unified`; the next real agy Run r5d34f7a3 (ticket ta59606f2, `gemini-4-hydrogen-medium`, `review_only`) started without LoginNeedsRelink and finished `done`, the entry is again the managed symlink to the user's login, the user's login file is unchanged (same size and mtime), and no leftover file stayed in the registry. Its review of 95dca56..c9390c9 was APPROVE WITH NITS: on Windows the replaced file's own ACL is not checked (the private parent is) and `File::open` does not pass `FILE_FLAG_OPEN_REPARSE_POINT` (mitigated by the pre- and post-move checks); a failed delete of the quarantined file returns an io error, not LoginNeedsRelink. Both are follow-ups, not blockers.
