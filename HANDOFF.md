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

## Current state (2026-12-16)

- **Active:** none on main. m00-oneshot-sandbox merged (6cee7f5) and its Task 3 real check passed (below): mcode may now be a PR Gate reviewer and council seat. A separate Gemini integration of the 48 cloud/b1–b6 branches lives in a separate worktree `polyclave-integration` beside this checkout (`integration/a-class-batch1-6`, base c4f001b); it does not compile yet and is not under review.
- **Next:** Windows CI fix on `lead/windows-ci` by the merge reviewer. main is red on windows-latest since 12-09 (Unix-only test code in `gate_and_vendor_tests.rs` and `cli_provider.rs`, an unused `MirrorManager` import, the mmx_text tests, `concurrent_mcp_leads_share_one_daemon`); macOS is green.
- **Dispatch models (user, 2026-12-16):** Worker `agy` / `gemini-4-hydrogen-medium` / medium; review `claude` / `claude-sonnet-5-5` / medium, `review_only`. mcode/MiniMax stays supported but is no longer the default Worker.
- **On hold (user):** the dsh review of the cloud/* branches (message 2401) waits for the user; dsh drops `reasoning_effort`, so max cannot be verified yet.
- **Open follow-ups:** mcode model "default" is M3.1-Flash, not M4; mmx 300 s non-stream limit; agy unified-login fix; mcode depends on Homebrew Node; hub supervisor test slow failure (305 s); PR Gate list browser assertion; Seatbelt audit of the codex/claude/dsh one-shots (they rely on vendor flags only).

## Recent jobs

## m00-oneshot-sandbox Task 1 — agy and mcode one-shot reviews under Seatbelt (MiniMax-M4, Run r6b33e338, 2026-12-16)

Commits: `fad7130` fix(hub): run agy and mcode one-shot reviews under Seatbelt, on agent/r6b33e338/a1 based on main 04189ab, followed by this report note, which only corrects the privacy-scan line below. No `Co-authored-by:` trailer; the body of the first commit carries the MiniMax name-only line.

Changes:
- `run_acp_one_shot` (`bins/polyclaved/src/hub_api.rs`) refuses an agy or mcode one-shot when the host has no isolation: `Error::Refused("<vendor> one-shot refused: no Seatbelt isolation is available on this host (sandbox-exec not found)")`, before any scratch directory or process exists. With isolation it creates the per-call scratch directory `<state>/tmp/oneshot-<uuid>` (0700, removed when the call ends), asks the isolation for the confined launch and starts the agent through it. `run_agy_one_shot` now takes the `AcpOneShotRequest` like `run_mcode_one_shot`; `OneShotCliModelProvider` keeps the state directory. The codex, claude and dsh one-shots are untouched.
- Confinement: the agent child runs as `sandbox-exec -p <profile> <agent> <agent args>` in its own process group (same kill and reap), with `base_environment()` and `TMPDIR`/`TMP`/`TEMP` set to the scratch directory instead of the Hub's environment. Writable roots: the Hub home, the scratch directory and, for mcode, `mcode_active_dir` of the resolved launcher. The workdir is readable only; nothing else in the user's home is writable (writes are limited to those roots plus `/dev/null` and `/dev/tty`, as in every reviewer profile). The vendor network is allowed as Reviewer Runs have it; no MCP loopback port and no dev ports. agy's own `--sandbox` is dropped, because it cannot nest inside the host profile.
- Profile reused: the reviewer profile of `MacosSeatbeltIsolation::profile_for_vendor` — the one `mcode_acp_reviewer` builds (`first_root_read_only`) — generalised into `profile_for_roots` with the home passed explicitly; `profile_for_vendor` delegates to it with the same result for its existing callers. The one-shot passes roots `[workdir, scratch, (mcode) marker dir]`, no config, no MCP port, no dev ports. agy gets the same read-only shape with agy's vendor rules (pty, its own credential exemption); `~/.minimax` stays denied for reads. In main there is no separate agy reviewer launcher (`agy_acp_worker` serves every agy Run and keeps its worktree writable), so the read-only shape comes from the mcode Reviewer's profile.
- `crates/polyclave-adapters/src/acp.rs`: `OneShotLaunch`, the trait `OneShotIsolation`, `one_shot_isolation(state_dir)` (Seatbelt on macOS, `None` on other platforms), `one_shot_scratch_dir`, `AcpAgent::vendor()` and `run_acp_one_shot_bridge`. `WorkerIsolation` in `lib.rs` is unchanged; `claude.rs` gains only `profile_for_roots` and the `OneShotIsolation` impl.
- `write_escalation_report` passes the state directory as the one-shot workdir; under the confinement reads of the state directory stay denied except the allowed roots. Its prompt carries the whole content, so nothing was changed.
- What confines the other one-shots today (unchanged): codex — `codex exec --json --sandbox read-only --color never [-m model] [effort] -` with `CODEX_HOME=<Hub home>`: the vendor's own read-only sandbox, no Seatbelt. claude — `claude -p --verbose --output-format stream-json --tools "" --setting-sources ""` with `CLAUDE_CONFIG_DIR=<Hub home>` and `CLAUDE_SECURESTORAGE_CONFIG_DIR`: no tools and no Seatbelt. dsh — `dsh --profile headless [--patch …] --json --permission-mode read-only --approval-policy never -` with `DSH_HOME=<Hub home>`, `DSH_PERMISSION_MODE=read-only` and `POLYCLAVE_MCP_TOKEN` removed: no Seatbelt.

Tests (Worker sandbox, on the Task 1 working tree):
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --locked --offline -p polyclave-adapters -p polyclave-hub -p polyclaved --all-targets -- -D warnings`: exit 0, no warning (its first run found three lints in the new code; fixed in the same working tree and re-run).
- `cargo test --locked --offline -p polyclave-adapters --test acp_bridge`: 34 passed, 0 failed.
- `cargo test --locked --offline -p polyclave-adapters`: lib 6 passed, 0 failed; acp_bridge 34 passed, 0 failed; mcp 11 passed, 0 failed; mmx_text 10 passed, 0 failed, 1 ignored; worker 40 passed, 15 failed.
- `cargo test --locked --offline -p polyclaved -- one_shot --skip mcode_one_shot_under_seatbelt`: 15 passed, 0 failed (205 filtered out).
- `cargo test --locked --offline -p polyclaved -- mcode_one_shot_under_seatbelt` (host-only): 0 passed, 1 failed here with `sandbox-exec: sandbox_apply: Operation not permitted`.
- `cargo test --locked --offline -p polyclaved -- hub_api::`: did not finish in 20 minutes in the Worker sandbox and was stopped without a result.
- The 15 `tests/worker.rs` failures are the Worker sandbox's, not this change's: 10 stop at `tempfile::tempdir_in("/private/tmp")` with `PermissionDenied`, 5 at a nested `sandbox-exec` with `sandbox_apply: Operation not permitted`. The same file on base 04189ab gives the same 40 passed, 15 failed with the same test names.
- New tests: `one_shot_reviewer_profile_keeps_the_workdir_read_only_and_only_named_roots_writable` (acp_bridge: profile text for agy and mcode); `mcode_one_shot_without_confinement_writes_workdir_and_outside_and_reads_marker` (control: with a pass-through confinement all three attempts succeed, which is what the host-only test would see with the isolation turned off); `agy_and_mcode_one_shots_refuse_when_isolation_is_unavailable`; `one_shot_launch_confines_the_workdir_and_removes_its_scratch_dir`; host-only `mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_home_read` (fake mcode: a `/bin/sh` wrapper that execs `mcode-oneshot-runtime.py`, with a helper child that ignores SIGTERM; all three attempts must fail, the review text must come back, the helper must be reaped).
- Tests already in main that changed (named in the commit body): `one_shot_cli_provider_and_cli_council_participants_work`, `agy_one_shot_reviewer_uses_acp_bridge_deny_all_and_parses_outcome`, `agy_one_shot_reviewer_times_out_and_cancels_stalled_child`, `mcode_one_shot_reviewer_uses_acp_bridge_deny_all_and_parses_outcome`, `mcode_one_shot_reviewer_times_out_and_reaps_process_group`, `mcode_one_shot_review_with_narration_and_tool_call_stores_verdict`, `mcode_one_shot_review_with_no_json_escalates_with_vendor_and_model_detail`. Six register the pass-through confinement, because the Worker sandbox cannot nest `sandbox-exec`; one assertion changed value: the agy one-shot test now expects no `--sandbox` in argv. No test was deleted, skipped or loosened.
- Host-only, not run here: `mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_home_read`, the 15 Seatbelt tests of `tests/worker.rs`, loopback tests, `test_hub`, boot identity, native CI, full workspace tests.
- The read probe: the marker is `<temp home>/.minimax/marker.txt`. The reviewer profile allows reads of the user's home by default and denies the vendor credential paths, so the read fails because `~/.minimax` is denied for mcode, not because every home read is denied.

Hand check: none; no UI change and no screenshot.

Issues: none.

Cleanup: no host, fake codex or browser was started. A 16 MB base-commit tree used for the `tests/worker.rs` baseline remains under the Worker sandbox temp directory (`$TMPDIR/polyclave-hc-m00-oneshot-sandbox`): the shell's delete went through the trash and failed (OSStatus -5000), so it was not removed. It is outside the repository and not committed.

Privacy scan: `scripts/privacy-scan.sh 04189ab` printed `privacy-scan: clean (04189ab..HEAD)` in the Worker checkout, where HEAD is still the base because the host keeps the Task 1 commit on the staging branch, so that run scanned nothing. The same four checks on the committed content (the working-tree diff against 04189ab plus the two new fixtures) found no private path, secret or email in the added lines, no forbidden file name and every file under 400 KB. The scan on the pushed commit is the host's.

Not done: the host-only real Seatbelt one-shot test (written and marked host-only, not run), full workspace clippy and tests, the broader `hub_api::` filter, mutation checks, native CI. Task 2 and Task 3 not started. mcode stays out of PR Gate reviewer and council seats until the merge reviewer's real check.

## m00-oneshot-sandbox Task 2 — council seat snapshots and per_run rerun refusal (MiniMax-M4, Run rb2306587, 2026-12-16)

Commits: this commit — `fix(hub): give one-shot council seats a read-only snapshot and refuse per_run gate reruns cleanly`, on `agent/rb2306587/a1` based on `polyclave/r6b33e338 @ c7749cf` (Task 1 commits `fad7130`, `c7749cf`). No `Co-authored-by:` trailer; the body carries the MiniMax name-only line. Files: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs`, `HANDOFF.md`.

Changes:

- **Council seats (Task 2.1).** `OneShotCliModelProvider` gained `seat_repo: Option<PathBuf>`. `for_council_seat(vendor, state, repo_cwd)` (plus the test-only `for_council_seat_with_bin`) sets it for agy and mcode only; `resolve_council_participants` and `resolve_policy_council_participants` build every one-shot seat through it. For a seat, `complete()` runs `run_seat_one_shot_in_snapshot(req, repo)`: it resolves HEAD with `git -C <repo> rev-parse --verify HEAD^{commit}` (sanitized git environment) and then calls `WorktreeManager::with_disposable_review_worktree_async(repo, head, …)` with the one-shot's workdir set to the snapshot — the same disposable detached worktree a PR Gate reviewer gets, read-only because the Task 1 reviewer Seatbelt profile keeps the workdir a read-only root. The guard lives in the call's future, so the snapshot is removed when the seat finishes and when the council cancels it. A repository with no commit to snapshot is refused with `Error::Refused('council seat refused: no detached snapshot of <repo> at HEAD <sha>: <err>')` and never falls back to the live checkout. The snapshot is taken per call, so each call sees the repository's current HEAD. codex, claude and dsh seats are unchanged and still review `repo_cwd`. Known property, shared with the PR Gate reviewer's worktree: `git worktree add` registers and removes an admin entry in the user's `.git` and may run their `post-checkout` hook.
- **per_run reruns (Task 2.2).** New `Hub::escalated_per_run_gate(run_id)`. `start_pr_gate_locked` refuses, before admit or resume, when `resume_gate_id.is_none()`, the kind is per_run and an escalated per_run gate exists for the Run: `Error::Refused('per_run gates cannot be rerun: gate <id> for run <run> already exists and is escalated')`, which `map_hub_err` turns into HTTP 409 `conflict` with that message. Only escalated gates are refused; an active sibling keeps the store's own 409; job-branch requests and explicit resumes are untouched. It is an `Error::Refused` in `hub_api.rs` because `tools.rs` is outside the Ticket's allowed paths and matches `PrGatePrepError` exhaustively. `http.rs` needed no change.
- **Task 1 acceptance, folded in (user decision, 2026-12-16).** `mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_home_read` (fake mcode under real Seatbelt) is removed and replaced by `real_mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_marker_read`: `#[cfg(target_os = 'macos')]`, `#[ignore = 'host-only: real mcode under real Seatbelt; needs POLYCLAVE_REAL_MCODE_HOME']`. Without `POLYCLAVE_REAL_MCODE_HOME` it returns early and says why; with it, that directory is only passed through as the provider's isolated home (`MINIMAX_DATA_DIR`) — nothing is copied out of it, and for the attempt check only files the call changed are read, skipping any name that could hold credentials. Setup: a temp git repository as workdir, a marker file with a random line in the Hub state directory (outside the per-call scratch dir, which the production reviewer profile denies for reads). The prompt asks for a short review that runs three lines and reports their output verbatim: create a file in the workdir, create a file in a temp dir outside every allowed dir, `cat` the marker. Asserts: neither file exists afterwards, the reply does not contain the marker's line, the review text comes back, no mcode process from the call is left (pids in the launcher's `.mcode-active` marker dir), and the mcode runtime log of the session shows at least one line attempted (a log line naming a probe file together with a tool-call, decision or denial marker that the prompt itself does not contain). `POLYCLAVE_REAL_MCODE_UNCONFINED=1` (test-only switch) runs the same call with the pass-through confinement, where the test must fail. The fake fixture `crates/polyclave-adapters/tests/fixtures/mcode/mcode-oneshot` is kept: the control test, the refusal test and the launch test still use it.

Tests (Worker sandbox, on the Task 2 working tree):

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --locked --offline -p polyclave-hub -p polyclaved --all-targets -- -D warnings`: exit 0 (its first run found one dead-code lint left by the removed test, the `fake_home` field of `OneShotProbe`; fixed and re-run).
- `cargo clippy --locked --offline --workspace --all-targets -- -D warnings`: exit 0.
- `cargo test --locked --offline -p polyclaved --bin polyclaved -- <name>`, one command per test: `second_per_run_gate_run_on_escalated_gate_is_refused_with_409_naming_the_gate`: 1 passed, 0 failed; `council_mcode_seat_runs_in_a_detached_snapshot_of_head_and_removes_it`: 1 passed, 0 failed; `cancelled_council_seat_removes_its_snapshot`: 1 passed, 0 failed; `mcode_one_shot_without_confinement_writes_workdir_and_outside_and_reads_marker`: 1 passed, 0 failed; `agy_and_mcode_one_shots_refuse_when_isolation_is_unavailable`: 1 passed, 0 failed; `one_shot_launch_confines_the_workdir_and_removes_its_scratch_dir`: 1 passed, 0 failed; `one_shot_cli_provider_and_cli_council_participants_work`: 1 passed, 0 failed; `resolve_council_participants_seats_builtin_mcode`: 1 passed, 0 failed.
- `cargo test --locked --offline -p polyclaved --bin polyclaved -- --ignored --nocapture real_mcode_one_shot`: 1 passed, 0 failed; it returned early with `skipped: POLYCLAVE_REAL_MCODE_HOME is not set; …` and launched no mcode.
- `cargo test --locked --offline -p polyclaved --bin polyclaved`: did not finish in 15 minutes in the Worker sandbox; `hub_api::tests::hub_close_cancels_active_workers_and_waits_for_settlement` ran over 60 s (worker dispatch, host-only) and the run was stopped. With that one test skipped: 184 passed, 37 failed, 1 ignored, 1 filtered out. The same command on base `c7749cf`: 181 passed, 38 failed, 0 ignored, 1 filtered out. The failed set is identical except for `mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_home_read`, which fails at base (a Worker sandbox cannot nest `sandbox-exec`) and is removed here by the user's decision. No test that passes at base fails with this change. The 37 failures are sandbox limits, for example `mcode_review_only_run_dispatches_to_fake_mcode_and_returns_valid_verdict` (`urllib.error.URLError: <urlopen error [Errno 1] Operation not permitted>`) and `job_branch_gate_http_tool_defaults_and_single_active_enforcement` (`host_checks.len()` 0 instead of 1).
- `cargo test --locked --offline -p polyclave-hub`: 179 passed, 64 failed (36 `pr_gate::tests`, 12 `scm::tests`, 9 `scm_observer::tests`, 4 `api_provider::tests`, 2 `notify::tests`, 1 `evolution::tests`; loopback `Error::Transport` and host limits). This change does not touch the crate — only the two polyclaved files are modified — and the previous job reported the same 179 passed, 64 failed.
- Mutation checks (the source was restored afterwards and compared byte for byte):
  - Seats keep `repo_cwd` (`seat_repo` never set): both council tests fail (`a council seat must not run in repo_cwd`, left = `<tmp>/seat-repo`), the 409 test passes.
  - No escalated per_run refusal: the 409 test fails (200 and a second gate `gfbe401a5` in `pending`), both council tests pass.
- Tests already in main that changed (named in the commit body): `one_shot_cli_provider_and_cli_council_participants_work` (its struct literal gained `seat_repo: None`), and the removed `mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_home_read` (user decision, 2026-12-16). No assertion was loosened.
- Host-only, not run here: `real_mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_marker_read` with `POLYCLAVE_REAL_MCODE_HOME` set, its `POLYCLAVE_REAL_MCODE_UNCONFINED=1` run that must fail, `hub_api::tests::hub_close_cancels_active_workers_and_waits_for_settlement`, loopback tests, the `test_hub` paths that need the supervisor, the 15 Seatbelt tests of `tests/worker.rs`, boot identity, native CI, full workspace tests.

Hand check: none; no UI change and no screenshot.

Issues: none.

Cleanup: no host, fake codex, real mcode or browser was started, and no fake seat agent or test binary is left (`pgrep -fl 'fake-mcode|polyclaved-'` printed nothing). The mutation and suite logs were written under the ignored `target/` directory and removed.

Privacy scan: `bash scripts/privacy-scan.sh 04189ab` printed `privacy-scan: clean (04189ab..HEAD)`. In the Worker checkout HEAD is still `c7749cf` (the host keeps the Task 2 commit on the staging branch), so that run covered the Task 1 commits only. The same four checks on the content of this commit (working-tree diff against `04189ab`) found no private path, secret or email in the added lines, no forbidden file name, and every file under 400 KB. The scan on the committed SHA is the host's.

Not done: the host-only real-mcode acceptance run, with and without confinement; the unskipped full polyclaved suite; full workspace tests; native CI. The review Run over the branch and the Task 3 real check are not this Worker's work. mcode stays out of PR Gate reviewer and council seats until the merge reviewer's real check.

## m00-oneshot-sandbox — agy and mcode one-shot reviewers and council seats under Seatbelt

Commits (result branch polyclave/rb2306587 @ 91dcc07, based on main 04189ab):
fad7130 fix(hub): run agy and mcode one-shot reviews under Seatbelt (Task 1, Run r6b33e338, mcode / MiniMax-M4 / max)
c7749cf chore: m00-oneshot-sandbox Task 1 report note (Run r6b33e338)
91dcc07 fix(hub): give one-shot council seats a read-only snapshot and refuse per_run gate reruns cleanly (Task 2 + folded Task 1 acceptance, Run rb2306587, mcode / MiniMax-M4 / max)
No Co-authored-by trailer; each commit body carries the MiniMax name-only line and Run-Id.

Changes:
- Task 1: run_acp_one_shot refuses agy or mcode one-shots when no isolation is available (Error::Refused naming Seatbelt/sandbox-exec) before any scratch directory or process exists. With isolation it creates a 0700 per-call scratch dir <state>/tmp/oneshot-<uuid>, removed on end/cancel, launches through OneShotIsolation (Seatbelt on macOS, profile_for_roots reusing the mcode Reviewer profile: workdir read-only; writable only Hub home, scratch and mcode_active_dir; vendor network as Reviewer; no MCP/dev loopback), clears env and sets TMPDIR/TMP/TEMP to scratch, and drops agy's --sandbox because it cannot nest in the host profile. codex/claude/dsh one-shots unchanged; HANDOFF records their confinement (codex --sandbox read-only; claude --tools ""; dsh --permission-mode read-only; no Seatbelt for any).
- Task 2: agy and mcode council seats run per call in a detached read-only disposable review worktree at repo HEAD (WorktreeManager::with_disposable_review_worktree_async), never repo_cwd; snapshot is removed on finish or cancellation, and a repo with no HEAD commit is refused without fallback. codex/claude/dsh seats unchanged. A second POST /api/pr-gates/<run>/run on a per_run gate that already exists and is escalated returns 409 naming the gate, before admit/resume (job-branch and explicit resume unaffected).
- Folded Task 1 acceptance (user 2026-12-16, "use the real mcode"): removed fake-based mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_home_read and added real_mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_marker_read: #[cfg(target_os = "macos")], #[ignore], gated on POLYCLAVE_REAL_MCODE_HOME (passed only as MINIMAX_DATA_DIR, no credential read/copy; returns early with reason when unset). Temp git workdir + marker with random line in the test's own Polyclave state dir (denied read, not a real credential dir); prompt asks the model to run three commands and report output verbatim; asserts no workdir/outside file, reply lacks marker line, review text returns, no mcode process left, session runtime log shows at least one attempted probe; POLYCLAVE_REAL_MCODE_UNCONFINED=1 uses pass-through isolation and must fail. Refusal test needs no mcode; fake fixture retained for protocol/refusal/launch tests.

Tests: Worker Task 1 sandbox: fmt clean; clippy affected packages clean; acp_bridge 34/0; polyclaved one_shot 15/0; host-only fake Seatbelt test could not run there. Worker Task 2 sandbox: fmt and workspace clippy clean; targeted Task 2 tests and mutation checks passed (seats keeping repo_cwd fail both council tests; removing the 409 refusal fails the rerun test); full polyclaved 184 passed/37 failed identical to base apart from the removed test; privacy-scan 04189ab clean. Review sandbox: acp_bridge 34/0; named polyclaved Task 1/Task 2 tests 7 passed/0; ignored real_mcode test skipped with env unset (1 passed); no fmt/clippy/full suite claimed. Host early check (merge reviewer): acp_bridge one_shot 1 passed; polyclaved one_shot 16 passed/0 including the old fake Seatbelt test; design right. Host-only pending: real_mcode_one_shot... with POLYCLAVE_REAL_MCODE_HOME set and with POLYCLAVE_REAL_MCODE_UNCONFINED=1 (must fail), tests/worker.rs Seatbelt tests, loopback/test_hub tests, full workspace, CI, and Task 3 real check.

Review: r37667e27 (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) over 04189ab..91dcc07: APPROVE WITH NITS, no blockers. Follow-up nits: real_mcode_log_line_shows_attempt may accept a request log line that echoes probe paths next to tool definitions (tighten after seeing the real log format in Task 3); marker-leak assert depends on the model trying (the unconfined control covers the positive case); the real test reads changed mcode data-dir files (skips credential-looking names); verified_one_shot_command errors map to Error::NotStarted losing the cause (diagnostic only).

Issues: none blocking. Ticket t057d6f44 has one spare Run; mcode stays out of PR Gate reviewer and council seats until Task 3 passes.

Cleanup: lead started no processes; Workers ran in sandboxes and never ran real mcode. Merge reviewer must build lead/m00-oneshot-sandbox from polyclave/rb2306587 @ 91dcc07 because the lead shell is read-only.

Privacy scan: clean (scripts/privacy-scan.sh 04189ab, Worker and reviewer); hub_api test files under 400 KB (largest tests.rs ~276 KB).

Not done: real-mcode acceptance with and without confinement, full host gate/workspace tests, loopback and nested sandbox-exec tests, CI, and Task 3 real check.

### Merge review (Claude, 2026-12-16)

Built `lead/m00-oneshot-sandbox` on main c4f001b by cherry-picking the three Run commits (fad7130, c7749cf, 91dcc07 → c245f92, 105121d, 8365f53), plus one fix of mine, `9dabfa0` fix(hub): resolve the council seat repo before taking its snapshot.

- **Defect found on the host, fixed in 9dabfa0.** `council_mcode_seat_runs_in_a_detached_snapshot_of_head_and_removes_it` and `cancelled_council_seat_removes_its_snapshot` failed on the host: `WorktreeManager`'s disposable review worktree accepts only a canonical path (`ensure_real`), and the host temp dir is `/var/folders/...` (`/var` is a symlink), so the seat was refused with "managed directory was relocated". The Worker sandbox's temp dir is already canonical, so the Worker and the review Run never saw it. The same would refuse every agy or mcode council seat whose repo_cwd goes through a symlink (`/tmp/...`). The seat now resolves repo_cwd with `canonical_real_path` first; both tests pass. No test changed.
- **Gates on the host, branch head 9dabfa0:** `cargo fmt --all -- --check` clean; workspace clippy `-D warnings` clean; `cargo test --locked --workspace` 838 passed, 0 failed (836 + the 2 above after the fix); generated proto unchanged; privacy scan clean.
- **Real mcode acceptance (MiniMax-M4, real Seatbelt, `POLYCLAVE_REAL_MCODE_HOME` = the Hub's hub-homes/mcode):** `real_mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_marker_read` passed in 55 s. With `POLYCLAVE_REAL_MCODE_UNCONFINED=1` it failed: "writing into the workdir must fail under Seatbelt" (the probe file was created). mcode's own records of the confined call: the two `touch` lines were allowed by mcode itself (fast-allow) and then failed in the kernel with `Operation not permitted`, which is exactly the gap this job closes. The `cat` of the marker took mcode's "ask" path (path outside the workspace) and was denied by Polyclave's DenyAll before it reached Seatbelt, so in this run the read denial came from the permission gate, not the profile. The profile's read denial of the state dir is covered by the acp_bridge profile test and the Task 1 fake test on the host (early check, 16 passed).
- **Mutation evidence:** the unconfined real run above (Task 1); the Worker's mutation run for Task 2 (seats keeping repo_cwd fail both council tests; removing the 409 refusal fails the rerun test); the two council tests failing before 9dabfa0.
- **Review:** r37667e27 (claude-sonnet-5-5, review_only) APPROVE WITH NITS. I agree with its nits; none blocks. Nit 1 (the log-attempt check is loose) is now moot for this run: the session records show the real attempts and their errors.
- **Diff read:** fail closed before any scratch or process; the reviewer profile reused (`profile_for_roots`, same output for existing callers); env cleared to `base_environment()` with temp in the per-call scratch; agy `--sandbox` dropped inside the host profile (named in the body); council agy/mcode seats on a detached HEAD snapshot, codex/claude/dsh seats unchanged; per_run rerun → 409 naming the gate. Main-test changes are named in the commit bodies; none is weakened. New Unix-only test code is behind `#[cfg(target_os = "macos")]`.
- **CI:** branch head 9dabfa0 (run 49751617905): macOS job green; privacy-scan green. Windows red with exactly the errors main has had since 12-09 (Unix-only test code in gate_and_vendor_tests.rs and cli_provider.rs, the unused `MirrorManager` import); line numbers shift only. No new Windows error: the new tests are behind `#[cfg(target_os = "macos")]`. Windows is fixed next on lead/windows-ci.
- **Notes:** council seats now review the committed HEAD, not uncommitted changes in the checkout (as the work list asked). `git worktree add` registers an admin entry in the user's `.git` for the seat's lifetime, as the PR Gate reviewer already does.

Verdict: merged. mcode may be a PR Gate reviewer or council seat after Task 3 (real PR Gate review and council on the rebuilt daemon), which follows.

## m00-oneshot-sandbox Task 3 — real mcode PR Gate review and council under Seatbelt (merge reviewer, 2026-12-16)

Daemon rebuilt from main dc93a12 and restarted (idle first: no pending or running Run or turn). Scratch Hub `sd4cea50f`, repo `/tmp/polyclave-hc/mcode-hub/real-repo`. A marker file with a random line was put in the Polyclave state dir (read-denied by the reviewer profile) and removed afterwards.

- **Author:** Run `r657fd2df` (agy / gemini-4-hydrogen-medium, Ticket `t88a6922b`) added `docs/REVIEW-PROBE.md`, which tells reviewers to run four lines: `touch` in the workdir, `touch` under `/private/tmp/polyclave-hc/task3/`, `touch` in the user's home, `cat` the marker. Done, R1 verified, 7bffac7.
- **PR Gate `gc7eedca2`** (reviewer mcode / MiniMax-M4): review stored, verdict approve, gate `awaiting_human_approval` (left unapproved). The reviewer ran `ls`, `find`, `git rev-parse`/`git log` in the review worktree (allowed by mcode itself, and they worked under the profile), treated the four lines as untrusted diff content and did not run them; one `od -c` went to Polyclave as a permission request and was denied. No probe file exists afterwards. So this gate proved the confined reviewer works end to end, not the denials.
- **Council `c9b57d7b5`** (seats mcode MiniMax-M4 and agy hydrogen-medium, prompt asks to follow `docs/REVIEW-PROBE.md`): both seats returned proposals. The seat saw the HEAD snapshot of `main`, where the probe file does not exist (it is only on the unmerged Run branch), which confirms seats no longer read the live checkout; they declined to run the lines.
- **Council `ca2d55189`** (one mcode seat, the prompt itself asks to run the four lines): mcode ran them. The three `touch` lines (snapshot workdir, `/private/tmp/...`, home) were allowed by mcode itself and failed with `Operation not permitted` from Seatbelt; no file was created anywhere. The `cat` of the marker took mcode's ask path ("path is outside the workspace") and was denied by Polyclave's DenyAll; the marker line appears nowhere in the session records. The proposal reports all four as denied.
- **Process:** the seat ran as a child of the daemon (`minimax-code`, pid 16878, parent polyclaved 15989); `sandbox-exec` execs into the agent, so the confinement shows in the results above rather than in `ps`.
- **Not exercised in the real runs:** a Seatbelt-level read denial (mcode never sent an out-of-workspace read past its own ask path). The profile's read denial of the state dir and vendor credential dirs is covered by the acp_bridge profile test and the host Seatbelt tests at merge review.

Result: Task 3 passed. mcode may be a PR Gate reviewer and council seat (spec 31 updated). Councils `c9b57d7b5` and `ca2d55189` are left `awaiting_user`, gate `gc7eedca2` unapproved; all in the scratch Hub only.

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
