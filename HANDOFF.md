# HANDOFF

How this file works (user, 2026-12-16): it holds this index, the current state, the current job and the last merged job, in full. At each merge the merge reviewer moves older job sections verbatim into `docs/handoff/<phase>-<dates>.md` and adds them to the index below. Workers and the lead only append reports at the end, as before.

## Archive index

| Phase | Dates | File |
|---|---|---|
| Phase 1 to Batch 7 (v4 history, Node archive era) | 2026-11-25 – 12-02 | [phase1-batch7-2026-11-25_12-02.md](docs/handoff/phase1-batch7-2026-11-25_12-02.md) (was `docs/handoff-2026-11.md`) |
| Batch 8, Hub infrastructure and the gate pipeline | 2026-12-04 – 12-08 | [batch8-hub-gate-pipeline-2026-12-04_12-08.md](docs/handoff/batch8-hub-gate-pipeline-2026-12-04_12-08.md) |
| 8.2 Hub chat, agy ACP, 8.3 project delete, 8.4 CLI edition | 2026-12-08 – 12-09 | [hub-chat-agy-acp-cli-2026-12-08_12-09.md](docs/handoff/hub-chat-agy-acp-cli-2026-12-08_12-09.md) |
| M00: pre-Batch-9 docs and MiniMax onboarding (mmx, mcode ACP/Worker/Hub/perm) | 2026-12-14 – 12-16 | [m00-docs-minimax-2026-12-14_12-16.md](docs/handoff/m00-docs-minimax-2026-12-14_12-16.md) |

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

## Current state (2026-12-16)

- **Active:** none. The A-class batch 1–6 integration (48 cloud/b1–b6 branches, integrated by Gemini with Astra sub-agents) merged into main at 021db40 together with origin/main and two merge-review fixes (below). The live daemon still runs the pre-merge build; on restart the new login ledger must adopt the existing `isolated-homes`/`hub-homes` login links (fixed in d0762b3, checked only in temp dirs).
- **Next:** Windows CI fix on `lead/windows-ci` by the merge reviewer. main is red on windows-latest since 12-09. At 021db40 it is 12 compile errors in test code only: Unix-only tests without `#[cfg(unix)]` in `gate_and_vendor_tests.rs` and `cli_provider.rs` (`std::os::unix`, `Permissions::from_mode`, and `seed_review_gate`, which is unix-only but called from one of them). No Windows test has run since, so the earlier mmx_text and `concurrent_mcp_leads_share_one_daemon` failures are unknown. macOS is green.
- **Dispatch models (user, 2026-12-16):** Worker `agy` / `gemini-4-hydrogen-medium` / medium; review `claude` / `claude-sonnet-5-5` / medium, `review_only`. mcode/MiniMax stays supported but is no longer the default Worker.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user; dsh drops `reasoning_effort`, so max cannot be verified yet.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; agy unified-login fix; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; Seatbelt audit of the codex/claude/dsh one-shots (they rely on vendor flags only).

## Recent jobs

## integration-batch1-6 — origin/main merged into the A-class batch 1–6 integration branch (merge reviewer, 2026-12-16)

Commits: the integration branch (48 cloud/b1–b6 branches, merged and reconciled by Gemini with Astra sub-agents, head 4ac0dc4) plus one merge commit bringing in origin/main 8b5ff9e (the m00-oneshot-sandbox job). Gemini started the merge and resolved hub_api.rs, gate_and_vendor_tests.rs and claude.rs; the merge reviewer took it over and finished it.
Conflicts: bins/polyclaved/src/hub_api.rs, bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs, crates/polyclave-adapters/src/claude.rs. Both sides kept: agy/mcode one-shots still run through OneShotIsolation (read-only workdir, per-call scratch, fail closed without sandbox-exec, no agy `--sandbox`); council seats still run in a detached HEAD snapshot; escalated per_run gates still answer 409. OneShotCliModelProvider in one_shot_tests.rs gained main's `state` and `seat_repo` fields.
Tests changed:
- `one_shot_probe` (fixture of three main tests) now creates the private state dir before `prepare_hub_home`, because the integration branch (R25/R26) provisions a Hub home only under an existing state dir. Without it the three tests failed with NotFound.
- `one_shot_reviewer_profile_keeps_the_workdir_read_only_and_only_named_roots_writable` (acp_bridge.rs): the agy branch now asserts the R24 profile, which denies ~/.gemini except its login files and skills, instead of asserting no ~/.gemini rule at all. This is stricter, not looser.
- The other non-conflict edits are `cargo fmt` only.
Host checks at the merge commit: `cargo fmt --check` clean; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --workspace` 0 failed, 2 ignored (real mmx, real mcode); proto.ts unchanged. Real mcode, `POLYCLAVE_REAL_MCODE_HOME` = hub-homes/mcode: confined test passed in 63 s; with `POLYCLAVE_REAL_MCODE_UNCONFINED=1` it fails with "writing into the workdir must fail under Seatbelt", as it must.
Not verified: GitHub CI on macOS and Windows (Windows has been red on main since 12-09 for older reasons); UI browser checks (no UI files in this merge); a line-by-line review of the 136 integration commits, which the user decides how to review.

### integration-batch1-6 — merge review fix: adopt login links left by the previous release (merge reviewer, 2026-12-16)

The merge review found one blocker. An install from main has plain symlinks such as `isolated-homes/codex/auth.json -> <home>/.codex/auth.json` and no `private-copies` record, and the new login ledger refused them with `LoginNeedsRelink` on every Worker and Hub launch. `managed_login::adopt_legacy_link` now takes back only a symlink we own, with one name, pointing at `<canonical source>/<entry>`. It moves the link into the host-only registry, checks it again, then removes it; the normal path relinks and records the login. Any other link or file is still refused and left in place.
Test: `legacy_login_links_from_the_previous_release_are_adopted_and_foreign_links_are_not` (managed_login.rs), for both isolated and Hub homes. It fails with `LoginNeedsRelink` without the fix.
Host checks: fmt clean, clippy -D warnings clean, workspace tests 0 failed.
Other review findings, not blocking, left for follow-up: the PR Gate test `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced` no longer exercises a moved branch; nothing in the daemon populates verified mesh peers or mesh write grants, so mesh dispatch is off; one bad vendor root fails every vendor's profile build; a symlink planted in the dsh Worker home stalls the dsh Hub migration; `run_ticket_releases` and `pending_result_sync` are created lazily in core and cascade on run delete.

### integration-batch1-6 — macOS CI: retry the group drain within its deadline (merge reviewer, 2026-12-16)

GitHub's macOS runner failed `broker_interruption_and_deadline_also_drain_the_group` twice (ae8cc10 and d0762b3), each time in 0.14 s with `Other` instead of the requested `Interrupted`/`TimedOut`. It passes 40/40 locally and under 24-way parallel load. `CommandTree::drain` wraps every drain error as `Other`, and a fast failure leaves two causes: `try_wait()` read once right after `waitid(WNOWAIT)` saw the exit, and `kill(-pgid, 0)` answering EPERM while only zombies remain (Darwin). Both now retry until the existing 5 s deadline; success still needs ESRCH, so EPERM is still never taken as absence. The test now prints the drain error, so a repeat names its cause. Not verified on CI before this push.
Note: on macOS CI this failure stopped `cargo test` before the proto, store and polyclaved suites ran.

### Merge review verdict — integration-batch1-6 (merge reviewer, 2026-12-16): MERGED

main fast-forwarded from 8b5ff9e to 021db40 (`lead/integration-batch1-6`), keeping every commit. The user chose a spot-check of the high-risk areas by the merge reviewer instead of a line-by-line review of the 136 integration commits. Four read-only review passes covered sandbox and credentials, the PR Gate merge and push path, daemon auth/mesh/device access, and store migrations and settlement; each also checked that no test already on main was loosened (none was).
- Blocker found and fixed on the branch: legacy login links made every codex/dsh launch fail with `LoginNeedsRelink` (d0762b3).
- macOS CI failure in the new `broker_interruption_and_deadline_also_drain_the_group` fixed by retrying the group drain within its deadline (021db40).
- A main DB was opened by the new build twice and again by the old build: migrations add only, integrity and foreign-key checks clean.
CI at 021db40 (check run 49784798344): macOS success, privacy-scan success, Windows failure with only the 12 test-code compile errors above. Host: fmt, clippy -D warnings and workspace tests clean; real mcode one-shot under Seatbelt passed, and fails as it must when unconfined.
Follow-ups (not blocking): mesh dispatch is shipped off (no code fills verified mesh peers or mesh write grants; confirm intent); `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced` no longer exercises a moved branch; one bad vendor root fails every vendor's profile; a symlink in the dsh Worker home stalls the dsh Hub migration; `run_ticket_releases` and `pending_result_sync` are created lazily and cascade on run delete; fence triggers use `CREATE TRIGGER IF NOT EXISTS`; caches made by the old release are never swept; Legacy/LocalCli device routes are a deny-list; `/api/events` answers 401 to read-only devices.


## agy-legacy-login — adopt agy login links in an open nested folder (merge reviewer, 2026-12-16)

After the daemon restarted on 96f9c11, every agy Run failed before start with `worker configuration unavailable` (review Run r8a3b83a4 for windows-ci). The previous release left `isolated-homes/agy/antigravity-cli` at mode 0755; adopting the legacy link opened that folder with `Dir::private`, which requires 0700. (`hub-homes/agy/antigravity-cli` was already 0700, and the dsh links adopted fine.) `Dir::tighten` now sets 0700 through the already-opened, owner-checked handle and re-checks that the folder is the same one. It only does this for nested login entries, and only when the folder is owned by the user and nobody else can write to it. A group- or world-writable folder is still refused and left untouched.
Test: `a_legacy_agy_login_in_an_open_nested_folder_is_adopted_and_the_folder_closed` (isolated and Hub homes; 0755 adopted and closed, rotation followed; 0775 refused and unchanged). It failed before the fix with the same PermissionDenied. Host: fmt, clippy -D warnings, workspace tests clean.

### Merge review verdict — agy-legacy-login (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 15bf7a1. CI at 15bf7a1 (check run 49796633275): macOS success, privacy-scan success, Windows failure with only the same 12 test-code compile errors as 96f9c11 (fixed separately by windows-ci, Run rbabec205 @ 6afec91, review pending). Merged without waiting because every agy Run fails on the live daemon until this lands.

## agy-unified-login — the agy Worker sandbox lets agy read its unified login (merge reviewer, 2026-12-16)

After agy-legacy-login, the windows-ci review Run r0876f2c7 still failed in 2 s: three turns, each exit 1. Reproduced through `agy_acp_worker` with the real Seatbelt profile, agy 1.5.32 and the real state dir. The bridge printed `session/new: Authentication required`. With the same command, the pre-merge build (8b5ff9e) reached `init`. The integration added a `~/.gemini` read deny with exceptions only for the listed login files. agy's unified login also needs `~/.gemini/antigravity-unified-session` and `~/.gemini/antigravity-cli/antigravity-oauth-token-unified`. When both were allowed in the generated profile, agy reached `init`; allowing only the token did not. This was the open "agy unified-login" follow-up.
Fix: add both to agy's `credential_entries`, so they are linked into the agy homes, allowed by literal in agy's own profile, and denied to every other vendor. Test `agy_reads_its_unified_login_and_other_vendors_do_not` (real sandbox-exec: agy reads both but not its conversation history; codex reads none) fails without the fix. Host: fmt, clippy -D warnings, workspace tests clean; the same real launch reached `init`.

### Merge review verdict — agy-unified-login (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 14b204c. CI at 14b204c (check run 49802280434): macOS success, privacy-scan success, Windows failure with only the same 12 test-code compile errors (windows-ci, review pending).
