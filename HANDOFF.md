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
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |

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
- review-correction-prompt — a review_only correction names refused calls and says not to retry them (with its verdict and the real agy check)

## Current state (2026-12-17)

- **Active (user, 2026-12-18):** `reviewer-shell-followups`: the five reviewer-shell follow-ups (build writes icons into the crate dir, privacy-scan here-document, dsh reviewer overlay, codex reviewer build, stale test names). Work list: [reviewer-shell-followups](docs/superpowers/plans/2026-12-18-polyclave-v5-reviewer-shell-followups.md). reviewer-shell merged (below); real checks on claude, agy and dsh passed.
- **Next (user, 2026-12-17):** A-class group 3, then group 5 and the loose gaps, each only after the user picks it, and Workers running host checks while coding.
- **Dispatch models (user, 2026-12-18):** Worker `agy` / `gemini-4-neon-medium` / medium; review `dsh` / `deepseek-official/deepseek-flash` / max, `review_only`. The mcode review red1afa40 of reviewer-shell-followups, already running, finishes on mcode. Before that (2026-12-17): review `mcode` / `MiniMax-M4` / max.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user.
- **Open follow-ups:** reviewer-shell: `apps/polyclave-app/src-tauri/build.rs` writes icons into its crate dir, so workspace cargo checks fail inside a reviewer; `scripts/privacy-scan.sh` needs a here-document temp file a reviewer cannot create; the dsh reviewer `tool-fs` overlay is unverified live; the codex reviewer still cannot build (needs `workspace-write` limited to the private build dir); two main test names still say shell or network is denied. Hub ACP turn loss: `PermissionPolicy::HostToolsOnly` still answers a refused call with `cancelled`, so a Hub agent loses its turn (acp-reviewer-reject report); the reviewer `denied_tools` line is emitted only on an end_turn without agent text; one-shot redaction covers env launch secrets only (`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`); agy-token-refresh review nits (Windows discard checks the parent ACL, not the file's; `File::open` without `FILE_FLAG_OPEN_REPARSE_POINT`; quarantined-file delete error is an io error); dsh Hub test flake (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, bins/polyclaved/tests/dsh_hub.rs:174, a streamed Text event missing once on macOS CI); mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; macOS browser flakes (offline-browser.mjs:167, sidebar-cleanup.mjs:61); Seatbelt audit of the codex/claude/dsh one-shots; a-gate-remote-state review nits (no auto re-arm after a late required check, `ci::check` twice per poll, seat compare ignores reasoning_effort, no direct store test for `pr_gate_with_remote_intent`, duplicated `latest_checks_per_name`).

## Recent jobs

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

### Merge review verdict — reviewer-shell (merge reviewer, 2026-12-18): MERGED

Ticket t2da2c08b (3 of 4 Runs: Workers r257541db and r89a50a81, review r88396ee9). The merge reviewer built lead/reviewer-shell from polyclave/r89a50a81 @ 1894908 with the lead report (268454b). main fast-forwarded to 268454b. Host at 1894908: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1200 passed, 0 failed. CI check 50224920817: Windows passed; macOS failed once at the known flake `bins/polyclaved/tests/dsh_hub.rs:174` (`dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl`, streamed text missing; the branch changes no `bins/` file and the host gate passed it) and passed on the rerun of that job. privacy-scan passed. The mcode review (`MiniMax-M4` / max) gave APPROVE WITH NITS with all five required checks yes. The merge reviewer checked the dsh change: `danger-full-access` is used only on the Seatbelt reviewer path (`dsh_command_from` fails closed without isolation), so the outer profile still keeps the worktree and `.git` read-only even if the `tool-fs` overlay keys turn out wrong. Follow-ups are in the current-state block.

Real checks (user approved, 2026-12-18): the daemon was rebuilt at 007f971 and restarted with a clean environment (pid 10518). One review_only Run each (ticket t6ccc190b, closed) ran `cargo fmt --all -- --check`, then `cargo test --locked -p polyclave-proto`, then a shell write into the worktree root, then a write under `$CARGO_TARGET_DIR`. All three passed with no correction: claude rba830bec (`claude-sonnet-5-5`), agy rc08a5a84 (`gemini-4-hydrogen-medium`) and dsh rade2ff64 (`deepseek-official/deepseek-flash`, high). In each, fmt exited 0, the proto tests passed (9 unit tests and 1 doc test), the worktree write was refused with "operation not permitted", and the write under `$CARGO_TARGET_DIR` worked. `CARGO_TARGET_DIR` and `TMPDIR` pointed into the turn's own scratch (claude: the turn call home and its `polyclave-tmp`). All three worktrees are clean, with no marker file. Not checked live: whether the dsh `tool-fs` overlay disables dsh's own file tools (the outer Seatbelt refused the shell write either way), and codex.

## reviewer-shell-followups — build/scan read-only fixes, dsh overlay, codex gap, and test renames

Base: `main` (`e879404`). Ticket `td1783ff4`:
- `58d3158` `fix(app): build without writing into the crate directory` (Run `r3f769f9a`): writes generated Tauri icons and `tauri-build` scratch into `OUT_DIR`, merges `bundle.icon` via `TAURI_CONFIG`, moves the privacy scanner Python into `scripts/privacy_scan.py` (no here-document or temp file), and adds read-only `src-tauri` build and unwritable-`TMPDIR` privacy-scan tests.
- `9b0cc17` `fix(adapters): verify the dsh reviewer overlay and let codex reviewers build` (Run `rec18bf10`): verified dsh's bundled `@deepseek-ai/cordis-plugin-include/src/patch.ts` (`applyPatches` replaces `target.config` wholesale) and `@deepseek-ai/dsh-tool-fs/src/index.ts` (`read`, `readImage`, `write`, `edit`, `applyPatch`, with schemastery supplying numeric read-cap defaults); restated `read: true` and `readImage: true` alongside `write: false`, `edit: false`, `applyPatch: false` in the dsh reviewer overlay while outer Seatbelt remains the real write barrier; kept Codex reviewer on `sandbox_mode="read-only"` and added Codex adapter/runner tests.
- `4553b3b` `test: rename reviewer tests that still say shell is denied` (Run `re134a806`): renamed stale main test names/comments with no assertion changes.
- Review `red1afa40` (`mcode` / `MiniMax-M4` / max, `review_only`): `REQUEST CHANGES` (B1 + follow-ups F1–F6).
- Final fix (Run `r6ed4dafc`):
  - **B1 (Codex reviewer deliberately unchanged & acceptance mismatch):** Codex reviewer behavior is deliberately unchanged (`sandbox_mode="read-only"`). Recorded gap: Codex needs a verified sandbox mode that keeps the worktree (`cwd`) and `.git` read-only while allowing writes only to private `CARGO_TARGET_DIR`/`TMPDIR` plus network access; legacy `sandbox_mode="workspace-write"` always makes `cwd` writable with no option to exclude it, `danger-full-access` is unsafe because `Vendor::Codex` has `requires_external_isolation: false`, and beta `default_permissions`/`[permissions.*]` profiles do not compose with `sandbox_mode` (falling back if any loaded config sets `sandbox_mode`) and are unverified across installed CLIs (running the real `codex` CLI is forbidden). **Acceptance mismatch for merge reviewer decision:** because `main` already set `sandbox_mode="read-only"` and private `CARGO_TARGET_DIR`/`TMPDIR` on the Codex reviewer, the two new Codex tests (`codex_reviewer_keeps_read_only_sandbox_and_sets_private_build_and_temp_env` and `codex_review_only_runner_passes_private_cargo_target_dir_and_tmpdir`) pass on `main` rather than failing on `main`; they act as regression guards for deliberately unchanged behavior rather than proof of a behavior change.
  - **F1 (`readonly_checkout_checks.rs` under reviewer sandbox):** `crates/polyclave-core/tests/readonly_checkout_checks.rs` now copies `apps/polyclave-app/ui-shell` as a real directory instead of symlinking it, so `tauri-codegen` does not follow a symlink blocked by the reviewer Seatbelt while keeping the read-only `src-tauri` copy, writable target dir, and all assertions intact.
  - **F2 (isolate Task 2 tests from real vendor homes):** added `codex_reviewer_from` / `codex_worker_from` in `crates/polyclave-adapters/src/codex.rs` (re-exported from `crates/polyclave-adapters/src/lib.rs`) and `TurnRunner::with_codex_user_home` in `crates/polyclave-core/src/runner.rs`, and updated `codex_reviewer_keeps_read_only_sandbox_and_sets_private_build_and_temp_env`, `codex_review_only_runner_passes_private_cargo_target_dir_and_tmpdir`, and `dsh_review_only_runner_passes_max_to_its_reviewer_overlay` to use fixture vendor-home directories instead of reading ambient `~/.codex` / `~/.dsh`. All assertions unchanged.

Follow-ups recorded from review `red1afa40`:
- **F3 (`build.rs` staged workdir ACL inputs):** `apps/polyclave-app/src-tauri/build.rs` stages `Cargo.toml` under `OUT_DIR/tauri-build` so `tauri-build` does not write `gen/` into `src-tauri`. `src-tauri` currently has no `capabilities/` or `permissions/` directories; when `src-tauri` gains either directory, `prepare_tauri_build_workdir` must stage them into `work_crate` (and emit `cargo:rerun-if-changed`) so `tauri-build` reads those ACL inputs.
- **F4/F5 (Codex build gap & live/sandbox test follow-ups):** Codex reviewer still cannot build until Codex provides a verified read-only-`cwd` + writable-scratch + network sandbox mode (B1 above); live post-merge check of dsh's restated `tool-fs` overlay remains pending user approval; older pre-existing tests that call `codex_reviewer` / `dsh_reviewer` without fixture homes still touch ambient `~/.codex` / `~/.dsh` if run inside a reviewer sandbox.
- **F6 (comment check):** `crates/polyclave-adapters/tests/worker.rs` ("Codex reviewer with external isolation uses verified_reviewer_command_for + read-only flags") is accurate because Codex stays on `sandbox_mode="read-only"`; left unchanged.

Verification: Worker sandbox cannot run `cargo`, `fmt`, `clippy`, or Rust tests (reasoned from source; offline fakes only for adapter/runner tests, no real `codex`/`mcode`/vendor calls). Host gate must run `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `scripts/privacy-scan.sh`, and macOS + Windows CI.

## reviewer-shell-followups — build/scan read-only fixes, dsh overlay, codex gap, test renames

Base: main e879404. Ticket td1783ff4:
- 58d3158 fix(app): build without writing into the crate directory (Run r3f769f9a): generated Tauri icons and tauri-build gen/schemas staged under OUT_DIR, bundle.icon merged via TAURI_CONFIG; privacy scanner Python moved to scripts/privacy_scan.py (byte-identical body), scripts/privacy-scan.sh keeps args/output/exit and uses no here-doc/temp; adds read-only src-tauri build test and unwritable-TMPDIR privacy clean/dirty tests. Host early check PASS: readonly_checkout_checks 3/3, desktop-package.mjs 5/5, privacy-scan clean, cargo check -p polyclave-app ok, src-tauri unchanged.
- 9b0cc17 fix(adapters): verify the dsh reviewer overlay and let codex reviewers build (Run rec18bf10): dsh evidence from bundled Cordis patch.ts (patch replaces target.config wholesale) and dsh-tool-fs/src/index.ts (keys read/readImage/write/edit/applyPatch, schemastery read-cap defaults); reviewer overlay restates read:true readImage:true write:false edit:false applyPatch:false, outer Seatbelt still the write barrier. Codex docs/source investigated without running CLI: kept sandbox_mode="read-only" because legacy workspace-write always writes cwd, danger-full-access unsafe without external isolation, beta default_permissions uncomposed with sandbox_mode/unverified; added adapter tests and fake-codex runner env test.
- 4553b3b test: rename reviewer tests that still say shell is denied (Run re134a806): renamed three main tests and updated comments, zero assertions; old/new names in commit body.
- Review red1afa40 (mcode/MiniMax-M4/max, review_only): REQUEST CHANGES B1 (two new codex tests pass on main because codex behavior deliberately unchanged; acceptance mismatch) + F1 (readonly_checkout_checks symlinked ui-shell blocked by reviewer Seatbelt), F2 (new Task 2 tests read ambient ~/.codex/~/.dsh), F3 (future staged tauri-build ACL inputs), F4/F5/F6 nits. fmt/clippy/privacy-scan clean in review; full workspace tests limited by reviewer sandbox environment.
- a432816 fix(adapters): document codex gap and make follow-up checks review-runnable (Run r6ed4dafc): B1 documented in HANDOFF/commit body (Codex deliberately read-only, gap and acceptance mismatch; tests are regression guards); F1 copies ui-shell as a real directory; F2 adds codex_reviewer_from/codex_worker_from + TurnRunner::with_codex_user_home and uses fixture vendor homes in tests; F3-F6 recorded in HANDOFF.

Open acceptance mismatch for merge reviewer: the two new Codex tests do not fail on main because Codex behavior is deliberately unchanged; Codex reviewer build remains a recorded gap.
Checks pending: host fmt/clippy/workspace tests/privacy scan and macOS/Windows CI (review sandbox could not complete workspace tests); after merge and user OK, real dsh review_only check runs dsh file-write refusal and workspace cargo clippy.
