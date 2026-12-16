# HANDOFF

The full history up to 2026-11-30 lives in [`docs/handoff-2026-11.md`](docs/handoff-2026-11.md); nothing was deleted, it moved so this file stays under the 400 KB limit `scripts/privacy-scan.sh` enforces.

## 2026-12-04 — Batch 8: one Hub per project, model-vendor heterogeneity, revise limit two with the reviewer's report

Commits (`f3b23ef..cb4747a` merged fast-forward onto `main`, plus `eeac2dd`):
- `9ffbbda` `feat(store,daemon): one hub session per project and merge duplicate hubs` (Task 1)
- `c549bb2` `docs(review): batch 8 task 1 review (agy gemini-4-hydrogen-medium)`
- `a18d9bd` `feat(proto,hub): decide heterogeneous reviewers by model vendor` (Task 2)
- `0d40310` `docs(review): batch 8 task 2 review (agy gemini-4-hydrogen-medium)`
- `26ab5f6` `fix(daemon): update pr_gate_tool_reports_same_vendor_refusal assertion for model vendor message`
- `83e1aee` `docs(review): batch 8 task 2 round 2 review (agy gemini-4-hydrogen-medium)`
- `ba4182d` `feat(hub,store): revise limit two with a signed escalation report and problem routing` (Task 3)
- `dacc96a` `feat(hub,store): implement revise limit two escalation report and routing`
- `e78cef2` `feat(hub,daemon): wire escalation report generation, fallback, routing, and tests`
- `7a1e640` `docs(review): batch 8 task 3 review (agy gemini-4-hydrogen-medium)`
- `71ca8fd` `fix(hub,proto): use distinct repo_cwd in cli_provider test and align default_max_revise_rounds`
- `fe9a91b` `docs(lead): require full regression check on round 2+ reviews`
- `59b3e79` `docs(lead): tier re-review scope into task-level and on-demand batch review`
- `cb4747a` `docs(review): batch 8 focused final review (agy gemini-4-hydrogen-medium)`
- `eeac2dd` `docs(agents): Gemini App uses MCP for network actions`

Tests:
- Merged code head `cb4747a` passed native dual-platform GitHub Actions CI (Workflow Run #211, `47337579904`): `Rust checks (macos-latest)` and `Rust checks (windows-latest)` both green (format, Clippy `-D warnings`, workspace tests, generated `proto.ts` check, UI checks, and privacy scan).
- Live local SQLite store migrated cleanly to `PRAGMA user_version = 11` (`idx_sessions_one_hub_per_repo`, `escalation_report_json`, `escalation_route_json`, all 4 existing project Hubs preserved).
- Authorized existing-test changes (all documented in `PLAN-ISSUES.md`): Task 1 `user_version` 10 → 11 and distinct-repo/Hub-name fixture updates (`role_presets.rs`, `store.rs`, `hub_api/tests.rs`); Task 2 `Error::ReviewerVendor(_)` pattern and model-vendor refusal text updates (`pr_gate.rs`, `hub_api/tests.rs`); Task 3 distinct `repo_cwd` in `cli_provider` test and `default_max_revise_rounds` alignment (`71ca8fd`).

Hand check (Task 4, `BATCH8_LIVE_CHECK_PASS`, rebuilt & signed `polyclaved` on isolated port 4398 under `/tmp/polyclave-hc/batch8/`, measurements in `handcheck/batch8/measurements.md`):
- **Check 1 — Register same repository twice in browser:**
  - `handcheck/batch8/item1-desktop-one-hub.jpg` (1440×900): `PROJECTS` count `1`, single Hub `batch8-first` under `repo` (name preserved after registering the same repository a second time as `batch8-second`), `Local daemon connected`, `scrollWidth = 1440 == innerWidth`.
  - `handcheck/batch8/item1-phone-one-hub.jpg` (375×812): phone `Hub` tab showing `batch8-first` with `Workspace / Hub / Inspect` top tabs and `Message batch8-first` composer, `scrollWidth = 375 == innerWidth`.
- **Check 2 — `local_only` gate with Claude Worker:**
  - `agy/claude-opus-5.5` refused with HTTP 409 (`author model vendor: Anthropic; refused reviewer model vendors: Anthropic; insufficient heterogeneous reviewer seats`).
  - `agy/gemini-4-hydrogen-medium` accepted with HTTP 200 (`policy = local_only`, final status `awaiting_human_approval`).
- **Check 3 — Revise limit 2 + signed 4-part escalation report (fake reviewer returning `Revise`):**
  - Final gate status `escalated`, `revise_rounds = 2`; report `generated_by = reviewer`, `author_model_vendor = google`, `author_model = gemini-4-hydrogen-medium`, `options = 2`; route `{"Hub":{"session_id":"s8a40c199"}}`.
  - `handcheck/batch8/item3-desktop-escalated.jpg` (1440×900): `batch8-first` stream showing the queued `source='host'` escalation report (`## Why`, `## Options` with `### Clarify spec` and `### Accept current notes`, `## Recommendation`; `## What Happened` sits just above the scroll fold and was verified in the Hub queue per `measurements.md`), two verified Runs (`r6065667b` Claude `default` Attempt `1/5` and `rb2bec14e` Codex `gpt-6.1-terra` Attempt `3/5`), `Needs you` badge `2`, `Review` badge `2`, and `Ticket t7f70ad86 · 2/6 runs`.
- **Honest split (live vs fake):** Checks 1–2 ran against the rebuilt local `polyclaved` binary, SQLite v11 migration, browser UI, and real `local_only` gate admission; Check 3 used a fake reviewer returning `Revise` to exercise the 2-round revise cap and 4-part escalation report.

Issues:
- `PLAN-ISSUES.md` updated with authorized existing-test changes for Batch 8 Tasks 1 and 2; no open user questions remain before Batch 9.
- Commit trailer note (decision 38): Gemini's official `Co-authored-by:` email address is not specified, so the wrap-up commit uses `Written with Gemini.` in the commit body.

Cleanup:
- Isolated live-check daemon on port 4398 stopped (port 4398 verified closed) and Playwright browser closed; scratch fixtures remain under `/tmp/polyclave-hc/batch8/`. Remote `dot/batch8` was deleted after merge.

Privacy scan: `privacy-scan: clean (origin/main..HEAD)`.

Not done:
- Batch 9 (per-vendor managers, model floors, Hub/manager compaction & notebook, Hub model fallback) is next; local `polyclaved` on port 4310 is currently stopped and should be restarted when dispatching Batch 9.

## 2026-12-04 — Sidebar cleanup: unique project labels, hidden projects, and an honest "Needs you" count (`dot/sidebar-cleanup`)

Commits:
- `2dfaddf` `docs: add sidebar cleanup work list`
- `357eb59` `docs(lead): fix sidebar cleanup Task 1 store test scope`
- `b3e86bc` `feat(store,daemon): persist hidden projects` (Run `r2ebfb471`)
- `a215312` `feat(ui): name colliding projects and hide projects from the sidebar` (Run `r8d5c7ebc`)
- `3c45c5b` `docs(lead): scope the sidebar cleanup attention surface`
- `c45c6c0` `fix(ui): count only unresolved attention items` (Run `r49869b56`)
- `7dd761f` `docs(review): sidebar cleanup review (agy gemini-4-hydrogen-medium)` (Run `r90e4343a`)
- `c75e247` `fix(ui): refresh the review panel when a project is hidden and cover review nits` (Run `rc4f84efd`)
- `67ea466` `docs(review): sidebar cleanup round 2 review (agy gemini-4-hydrogen-medium)` (Run `r7e05c9ee`)
- `5bd2db4` `test(daemon): make the hidden-project route test absolute on Windows` (Run `rc885e08d`)

Rebase (2026-12-05, user request): rebased onto `main@12fa3d5` (Workers on `agy` Hydrogen, reviews on `dsh` deepseek-flash) after round 2; each commit's content is unchanged, only its parent moved. The two review reports still cite the pre-rebase SHAs they reviewed (`9e8820f`, `be710a8`); the SHAs in this report are the post-rebase ones.

Summary:
- **Unique labels.** `uniqueProjectLabels` (`apps/polyclave-app/ui/src/state/store.ts`) widens only the groups whose basename collides, one segment at a time (`p0b3-bash/repo`), falls back to the full path when a group is still ambiguous at the root, and splits on both `/` and `\`. Every project head keeps the full `repo_cwd` in `title` (`views/sidebar.ts`).
- **Hidden projects.** New table `hidden_projects(repo_cwd PRIMARY KEY, hidden_at)` created by an idempotent `upgrade()` in `Store::open` (no `user_version` bump), `Store::list_hidden_projects` / `Store::set_project_hidden`, and `GET`/`PUT /api/settings/hidden-projects` (the `PUT` refuses a missing or relative path with `400 invalid_request`). The sidebar row carries an eye-off button (32 px, 44 px under 860 px); Settings → Projects lists every project, including a hidden path with no session, with a Show/Hide toggle. Hiding changes no session, Ticket, Run, attempt, turn or gate row.
- **Honest count.** `needsReview()` now counts `needs_review` plus `failed` with no resolution, `attentionPrGates()` drops a `failed` gate once a gate for the same Run merged later, and all three selectors drop hidden projects. On the local ledger the badge went from 82 to 23 (20 Runs: 6 `needs_review` + 14 unresolved `failed`; 3 gates: 2 `awaiting_human_approval` + 1 `failed` whose Run never merged).
- The Review browsers (Run, council and PR Gate pickers) still list every item, hidden projects included, so hidden work stays reachable; the count, the subtab badges and the Needs you navigation read the same three selectors and agree.

Tests:
- Branch head `67ea466`: `scripts/lead/gate.sh dot/sidebar-cleanup sidebar-cleanup` printed `FMT_OK`, `CLIPPY_OK`, `passed 534 failed 0`, `PROTO_CONSISTENT`, `TSC_OK`, `BUILD_OK`, `browser exit=0 ok=37`.
- New coverage: `hidden_projects_round_trip`, `hidden_projects_survive_reopen`, `hiding_a_project_keeps_its_sessions_and_runs` (store), `hidden_projects_round_trip_route`, `hidden_projects_refuse_paths_that_cannot_match` (daemon), `tests/sidebar-cleanup.mjs` (labels, collapse, exact `PUT` bodies, Settings restore, an orphan hidden path, a three-segment and a backslash collision, an older daemon answering `404`, 1440 and 375) and `tests/attention-count.mjs` (one fixture per count rule, hidden-project exclusion for Runs, gates and councils, 1440 and 375).
- No existing test was changed.
- Review: round 1 by `agy` / `gemini-4-hydrogen-medium` (`docs/superpowers/reviews/2026-12-04-sidebar-cleanup/r1-agy-gemini-4-hydrogen-medium.md`) was **APPROVE WITH NITS** (one medium: `hideProject` left the Review badges stale; three nits); all four fixed in `c75e247`. Round 2 (`r2-agy-gemini-4-hydrogen-medium.md`) was **APPROVE** with no new findings.
- Native CI: the first run on this branch (`47463218277`) passed `macos-latest` and failed `windows-latest` on `hub_api::tests::hidden_projects_round_trip_route` — the fixture used `/tmp/one`, which is not an absolute path on Windows, so the route correctly answered `400`. Fixed test-only in `5bd2db4` with `std::env::temp_dir()`; the host re-ran `cargo test --locked -p polyclaved hidden_projects` (2 passed) and the branch was pushed again. The result of the second run is recorded below.

Hand check (isolated daemon on port 4401, a copy of the local ledger with every path under `/tmp/polyclave-hc/sidebar-cleanup/fixtures/` and every private repository slug neutralised to `org/repo`; numbers in `handcheck/sidebar-cleanup/measurements.md`):
- `handcheck/sidebar-cleanup/item1-desktop-labels.jpg` (1440×900): four projects labelled `p0b3-bash/repo`, `p0b3-gh/repo`, `p0b4-free/repo`, `polyclave`, PROJECTS `4`, Needs you `23`, no label overflowing.
- `item2-desktop-one-hidden.jpg` (1440×900): hiding `p0b4-free/repo` removes its row, PROJECTS `4 -> 3`, Needs you `23 -> 15`; `GET /api/sessions` (296) and `GET /api/runs` (292) unchanged.
- `item3-desktop-settings-projects.jpg` (1440×900): Settings → Projects lists all four with their full paths; the hidden one reads `Hidden` with a `Show` button.
- `item4-desktop-shown-again.jpg` (1440×900): after `Show`, four projects and Needs you `23` again.
- `item5-desktop-needs-you.jpg` (1440×900): Review tab `23`, subtabs `Runs 20` / `Council` (0) / `PR Gates 3`.
- `item6-phone-labels.jpg` and `item7-phone-one-hidden.jpg` (375×812): the same labels and the same `23 -> 15` drop in the Workspace pane, `scrollWidth = 375 = innerWidth`, eye-off target 44 px.
- Element sizes at 1440: project head 227×32, eye-off 32×32; at 375: 315×44 and 44×44.

Issues:
- `PLAN-ISSUES.md`: two lead-side plan defects found by Workers before any code — Task 1's store test asked for a `RunManager` assertion that `polyclave-store` cannot import (`r57120ed6`), and Task 3's "one predicate set" sentence read as a mandate to rewrite the Review browsers (`r5594dc85`). Both are recorded with the resolution; the work list was corrected in `357eb59` and `3c45c5b`.
- Two review attempts died without output (`ra5b8276f`: exit `-9`, `host_lost`, then `cancel`): a second `polyclaved` started for the hand check made the `dsh` Hub provider collide on the MCP server name `polyclave`. Stopping it and dispatching a fresh review Run (`r90e4343a`) fixed it.
- Commit trailers (decision 38): Gemini's official `Co-authored-by:` address is not published, so the two review commits name Gemini in the body (`Run-Id` only). The Codex commits carry `Co-authored-by: OpenAI Codex` / `Written with OpenAI Codex`; the lead's own commits say `Written with DSH.`

Cleanup:
- The isolated `polyclaved` on port 4401 is stopped (port 4401 closed); its fixture state stays in `/tmp/polyclave-hc/sidebar-cleanup/` and the gate worktree and target are still under `/tmp/polyclave-hc/gate-sidebar-cleanup*` for the merge reviewer. The live daemon on port 4310 was not restarted and no live Agent run was disturbed except the two review attempts above. Playwright browsers closed.

Privacy scan: `privacy-scan: clean (origin/main..HEAD)`.

Not done:
- Not merged: `main` is untouched; this is a request for the merge reviewer.
- The CI record is appended in a follow-up docs commit rather than amending this one, so no pushed commit is rewritten.
- Stale-item cleanup is deliberately untouched and waits for the user's yes: nothing has been resolved, archived or approved. What the lead would do after the merge, on the user's word:
  - resolve as superseded (Batch 6B merged) the six `needs_review` Runs from 2026-12-02: `reac65828`, `rf422ab17`, `r87f2c2a6`, `r5b965c0c`, `rbb3d4b4a`, `rf59f4710`;
  - leave the two sandbox PR gates awaiting approval exactly as they are — `NONXIO/polyclave-free-plan-sandbox#3` (`g6f470abe`, dsh reviewer check) and `#4` (`g318c9d22`, agy reviewer check) — and only close those two PRs on GitHub if the user asks.

## Merge review: dot/sidebar-cleanup (Claude, 2026-12-05)

Verdict: merged into `main` by fast-forward at `4c03917` (13 commits, rebased on `12fa3d5`, Dot's commits kept).
- Code: read the full diff. `hidden_projects` table and `GET/PUT /api/settings/hidden-projects` (absolute path required, 400 otherwise), unique project labels, hide control in the sidebar and Settings, and the honest attention count look correct.
- CI: run 47465079829 on the exact head, macOS and Windows Rust checks green.
- Browser check against the rebuilt daemon and UI (real host data): desktop 1440×900 and phone 375×812 both show the labels `p0b3-bash/repo`, `p0b3-gh/repo`, `p0b4-free/repo`, `polyclave`, with the full path in each head's `title`; "Needs you" shows 23 (was 82); no overflow in `.project-row`; hide buttons 32×32 on desktop, 44×44 on phone; no external requests.
- Not done: the stale-item cleanup listed above still waits for the user's yes.

### Correction to the sidebar-cleanup merge review (Claude, 2026-12-05)

The browser check ran same-origin at `http://127.0.0.1:4310`, so it never exercised CORS. In the Tauri window (a cross-origin page) the hide button fails with "Load failed": the CORS preflight in `bins/polyclaved/src/auth.rs` accepts only `GET | POST | DELETE` and `cors()` advertises `GET, POST, DELETE`, so every `PUT` from the desktop app is refused — the new `PUT /api/settings/hidden-projects` and the four existing `PUT` calls in `ui/src/api/client.ts` (for example the repo SCM settings). The three hand-check projects were hidden by calling the API directly. Fix scheduled in `hub-hygiene`. Future UI merge reviews also check the action in the Tauri window, not only in a same-origin browser.

## 2026-12-05 — Hub hygiene: desktop PUT, message order, confirm a failed Run, withdraw, turn budgets, orphan processes, token in the log (`dot/hub-hygiene`)

Commits (oldest first):
- `e631a4d` `docs: add hub hygiene work list`
- `42f53e8` `docs: queue the hub chat layout job after hub hygiene`
- `16e3055` `docs: add the message-ordering fix to the hub hygiene work list`
- `5e84053` `fix(daemon): allow PUT in the CORS preflight for the desktop window`
- `af4997b` `fix(store,ui): return created_at on hub messages so the stream interleaves`
- `d3d1815` `test(ui): select the fixture session without an overview click`
- `2bacb96` `feat(core,daemon,ui): confirm a failed run without changing its status`
- `56af08b` `test(ui): open the review panel before asserting the confirm-failure button`
- `66b1729` `test(ui): widen the hub-hygiene waits for a loaded machine`
- `c78128f` `feat(store,daemon,ui): withdraw a queued hub message back to the composer`
- `08279c5` `test(ui): re-fill the decision note until the confirm-failure click lands`
- `b893cb9` `fix(hub): bound hub turns by idle time and a ceiling, not a fixed ten minutes`
- `d87fed7` `fix(os,runtime): kill every process a turn started, including ones that called setsid`
- `7e236f3` `fix(daemon): print the page address without the token`
- `cc60139` `fix(store,ui): withdraw only the user's own queued messages`
- `792b489` `fix(os,core,adapters): one turn marker per turn and let the fixture accept it`
- `1d5a7ba` `docs: the daemon prints the address and the token path, not the token`
- `9bf8a65` `test(daemon): read the cancel fixture's token from the file, not the log`
- `bdec2a2` `docs(review): hub hygiene review (dsh deepseek-flash)`
- `1d0eaad` `fix(ui,daemon): finish the token hint, MCP confirm-failure and the message timestamp`
- `076486a` `docs: record the hub hygiene review corrections`
- `5cbc7ac` `docs: final commit list in the hub-hygiene handoff`, `ab7cdf8` `docs: cite commits that exist on the hub-hygiene branch`
- `2792572` `fix(core): build the worker environment without a mut Windows never uses`, `6ae2cc7` `test(hub): scale the turn-budget windows on Windows`, `1bd366c` `test(ui): never repeat a confirm-failure click that already landed`, `b1acef4` `test(hub): give the ceiling test a fake CLI Windows can run`

Summary:
- **Desktop PUT (1).** `bins/polyclaved/src/auth.rs` accepts `PUT` in the preflight and advertises `GET, POST, PUT, DELETE`; nothing else moved. The route test sends a real preflight from `Origin: tauri://localhost` and then a `PUT` that succeeds.
- **Message order (7).** `HubMessage` carries `created_at`, `MESSAGE_COLUMNS` includes `m.created_at`, the two extra columns on the replay query shifted to 8 and 9, and `views/chat.ts` always sorts messages and Run cards together. A long Hub session no longer buries the newest reply under every card.
- **Confirm failure (2).** `Resolution::ConfirmFailed` (`confirm_failed`) is accepted only for a `failed` Run with no resolution; it writes `resolution`, `result_source='user'` and `updated_at` and touches nothing else — status, result SHA, attempts and evidence stay. The Review panel shows "Confirm failure" with the shared note field, and the lead MCP tool now offers the same decision.
- **Withdraw (3).** `Store::hub_withdraw_message` deletes only a `source='user'`, `queued=1`, `turn_id IS NULL` row and returns its text; a queued host notice or a started message answers `409` with its cause. The queued tray has a Withdraw button that puts the text back into the composer; `growPrompt` moved to `views/elements.ts`, so `chat.ts` no longer imports the entry module.
- **Hub turn budgets (4).** Idle 300 s and a 5400 s ceiling, both configurable (`POLYCLAVE_HUB_TURN_IDLE_SECS`, `POLYCLAVE_HUB_TURN_MAX_SECS`), invalid values falling back with one log line; the refusal names the budget that ran out. Recorded in `PLAN-ISSUES.md` with the rationale.
- **Process cleanup (5).** One `POLYCLAVE_TURN_SCOPE` marker per turn, set on every child; at turn end the host kills the CLI's descendants (deepest first), its process group, and then every same-user process carrying the marker (macOS `KERN_PROCARGS2`, Linux `/proc/<pid>/environ`), so a tool that called `setsid` no longer survives. `tests/fixtures/fake_agent.rs` now allows exactly that marker beside `POLYCLAVE_MCP_TOKEN` and still refuses every other `POLYCLAVE_*` and both GitHub tokens.
- **Token (6).** The startup line prints `http://127.0.0.1:<port>/ (token: <path>)`; `POLYCLAVE_PRINT_TOKEN=1` is the only way to print the `#token=` link, and it warns. Both READMEs and the local-daemon token hint say so.

Tests:
- Final branch head: `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` clean on macOS; `cargo test --locked --workspace` **559 passed, 0 failed**; UI `tsc --noEmit`, `npm run build`, `npm run test:browser` **40 checks ok** (two new files: `tests/chat-ordering.mjs`, `tests/hub-hygiene.mjs`). Native CI (macOS and Windows) re-runs every one of these on the head that carries this line; the run id is reported in the Hub session. The four commits after the numbers were taken (`2792572`, `6ae2cc7`, `1bd366c`, `b1acef4`) are the Windows portability fixes below and touch `crates/polyclave-core/src/runner.rs`, `crates/polyclave-hub/src/cli_provider.rs` and one UI test only.
- New Rust coverage: `preflight_allows_put_for_a_desktop_origin`, `hidden_projects_put_succeeds_from_a_desktop_origin`, `hub_messages_carry_created_at`, `message_with_replay_keeps_its_extra_columns`, `messages_route_returns_created_at`, `confirm_failed_*` (four cases), `withdraw_removes_only_a_queued_message`, `withdraw_refuses_a_queued_host_message`, `withdraw_route_refuses_a_started_message_and_accepts_a_queued_one`, `turn_budgets_default_and_invalid_env_fallback`, `streaming_cli_beyond_idle_budget_completes`, `idle_cli_fails_on_the_idle_budget`, `max_budget_stops_a_runaway_stream`, `kill_scope_kills_grandchild_that_called_setsid`, `kill_scope_leaves_process_with_different_marker_alive`, `startup_line_has_no_token_by_default`, `startup_line_prints_the_token_only_on_request`, `resolve_run_confirm_failed_accepts_failed_run_and_refuses_needs_review`.
- No existing test assertion was changed. `tests/fixtures/fake_agent.rs` gained the documented marker exception (reviewed).
- **Windows clippy, fixed by the lead.** Native CI caught a portability defect macOS cannot see: `windows-latest` stopped at `cargo clippy --locked --workspace --all-targets -- -D warnings` with `error: variable does not need to be mutable` at `crates/polyclave-core/src/runner.rs:439` — `let mut env = command.env` where only the `#[cfg(unix)]` branch pushes to the vector. The dispatch channel was unavailable, so the lead wrote this one: the Unix branch now builds its own environment block and every other platform binds `command.env` directly. No behaviour change (`cargo fmt --check`, `cargo clippy -p polyclave-core --all-targets -- -D warnings` and `cargo test -p polyclave-core` pass on macOS), and both native CI jobs re-run it on the final head.
- Review: `agy` was the Worker, so the review used the new model — `dsh` / `deepseek-official/deepseek-flash` / `medium`, `docs/superpowers/reviews/2026-12-05-hub-hygiene/r1-dsh-deepseek-flash.md`: **APPROVE WITH NITS**. Four of its six nits are fixed in `1d0eaad` (the stale token hint in both languages, the lead MCP enum, the dead ordering fallback, and the work-list wording); the other two are recorded in `PLAN-ISSUES.md` (the extra `dsh_hub.rs` test is kept, and Gemini's unpublished trailer address keeps the commits at `Run-Id` only).

Hand check (isolated daemon on port 4411, its own state directory under `/tmp/hh-check/`, no live state touched):
- **Token.** `cat` of the daemon's stdout shows `http://127.0.0.1:4411/ (token: /private/tmp/hh-check/state/local-auth.token)`; no 32-hex run in the log; the token file is `-rw-------`.
- **Desktop PUT.** `OPTIONS` with `Origin: tauri://localhost` and `Access-Control-Request-Method: PUT` → `204` with `access-control-allow-methods: GET, POST, PUT, DELETE`; the following `PUT /api/settings/hidden-projects` with the same origin → `200`, and the project is listed.
- **created_at.** `GET /api/sessions/<id>/messages` returns `"created_at": "2026-12-05T07:50:50.969Z"` on the message.
- **Withdraw refusal.** A message the Hub had already picked up (`turn_id: 1`, `queued: false`) answers `409 {"code":"conflict","message":"message already started"}` and stays in the transcript. The queued-user and queued-host cases are covered by the store and route tests above.

Issues:
- `PLAN-ISSUES.md`: the Task 4 decision (idle + ceiling) is recorded as asked; the two plan defects the Workers hit are recorded (`r660fbcd0` needed `tests/fixtures/fake_agent.rs`, which the ticket did not allow, so it moved to a ticket that does); the decision-note-lost-on-re-render bug is recorded as an open detail item.
- The regression Task 5 introduced is the one the host gate caught: `base_environment()` minted a fresh marker per call and the fake agent refuses every `POLYCLAVE_*` variable, so nine worker tests exited 30 and one hung. `792b489` fixes both (one marker per turn, documented fixture exception).
- Commit trailers (decision 38): several Gemini Worker commits carry `Run-Id` only for the reason above.
- Three history rewrites on the unpushed branch, none of them of pushed history: two for the privacy gate (one commit message named a vendor mailbox that the scan rejects, now `Written with Gemini.`; one sentence in the review report quoted the same address, replaced with the wording above, the finding itself unchanged), and one on 2026-12-05 after the merge review, which rewrote commit messages and that same review-report line. No code tree changed in any of the three; every commit number cited in this report is a post-rewrite one.

Cleanup:
- The isolated `polyclaved` on port 4411 is stopped (port closed); its state stays in `/tmp/hh-check/`.
- No daemon restart was needed on port 4310 and no live Run was disturbed.

Privacy scan: `privacy-scan: clean (origin/main..HEAD)`.

Not done — manual checks only the merge reviewer or the user can do:
1. **Real Tauri window:** press the eye-off button on a project and save Settings → Repository merge. This is the case the same-origin browser review missed last time; do it in the desktop window, not the browser.
2. **Confirm failure:** on a real failed Run, write a note, confirm, and watch the "Needs you" badge drop by one while the Run still reads Failed.
3. **Withdraw:** with a turn running, send two messages, withdraw the second; its text must return to the composer and it must never send.
4. **Orphans:** cancel a long Hub turn that has spawned `cargo test`, then `ps -Ao pid=,command=` before and after — nothing from that turn may survive.
5. **Restart:** restart the daemon, confirm the log carries no token, and open the page by pasting the token from the state directory.
- The `hub-chat-layout` job is queued after this one and before batch 9; it is recorded in the roadmap and `PLAN-ISSUES.md` and not started.

### Follow-up after the merge review: the turn sweep killed its own supervisor

The review of `a373776` found that a real `agy` Worker would have been lost: the supervisor starts with `POLYCLAVE_TURN_SCOPE=M` (from `runner.rs`), the ACP bridge inherits it, and `Session::drop` → `ManagedChild::kill_and_wait()` → `kill_scope(M)` killed every same-user process carrying M — the supervisor included, because `kill_scope` excluded only its own pid.

- **Fix (`c1a91bf`).** `kill_scope` now walks its own ppid chain from `list_same_uid_processes()` and skips itself and every ancestor, so the sweep still reaches descendants, siblings in other process groups and `setsid` escapees, but never the process doing the cleaning or anything above it. Chosen over "the inherited marker only marks, never sweeps", because that variant would leave a bridge-started `setsid` grandchild alive after the bridge ends.
- **Tests.** `kill_scope_keeps_the_caller_and_its_ancestors` (a grandparent and parent carrying M spawn a child carrying M; the child sweeps and exits; both ancestors are still alive), with `kill_scope_kills_grandchild_that_called_setsid` and `kill_scope_leaves_process_with_different_marker_alive` unchanged. Workspace: **560 passed, 0 failed**; fmt and clippy clean; browser suite 40 ok.
- **Real `agy` run, new binary.** An isolated daemon on port 4412 (own state directory) dispatched two real `agy` / `gemini-4-hydrogen-medium` Worker Runs against a scratch repository. In both, the ACP bridge started `agy`, ended, and ran its teardown while the supervisor survived: the Worker turn recorded `completed` / `exit` / `exit_code 0`, the daemon never lost the turn, and no process carrying `POLYCLAVE_TURN_SCOPE` remained afterwards (`pgrep` empty). The Runs themselves stopped at `needs_review` with "Repository git user.name and user.email must be configured" — the scratch state has no commit identity, which is unrelated to this fix; the "Run reaches `done`" half of the check still needs an environment with an identity configured, which the desktop daemon has.
- **UI flake.** The two `.project-body` assertions in `apps/polyclave-app/ui/tests/sidebar-cleanup.mjs` (lines 54 and 57) now wait for the expected display vector before asserting, which is what hung macOS CI on `a373776`; the file is otherwise unchanged. (Pre-existing on `main`, not introduced by this branch.)
- The isolated daemon on 4412 was stopped and its state stays under `/tmp/hh-check/state2/`; the one on 4310 was never touched.

### The sweep belongs to the turn's owner, not to every child it starts

The merge review caught a second, sharper form of the same defect: a Worker running the test suite hung for 68 minutes in `acp_bridge`, and both stall tests failed whenever `POLYCLAVE_TURN_SCOPE` was in the environment.

- **Cause.** `ManagedChild::kill_and_wait` swept `POLYCLAVE_TURN_SCOPE` whenever it tore a child down (`crates/polyclave-os/src/unix.rs`). The ACP bridge is a child of the turn, so at every teardown it swept the turn's whole scope — its own supervisor included — and in a test process it killed every sibling that shared the inherited marker. `crates/polyclave-adapters/src/acp.rs` re-used the inherited marker, which made the bridge's scope identical to the Worker's.
- **Fix (`f6ccf8f`).** The sweep now lives only on `Process`, the supervisor handle the runner owns; `ManagedChild` kills its own tree and process group and stops there, and the bridge spawns its agent with the plain constructors. The marker still reaches the agent through the environment, so the turn's own sweep still finds a `setsid` escapee. This also keeps the ancestor guard from `c1a91bf` as the second line of defence rather than the only one.
- **Reproduction and proof.** With `POLYCLAVE_TURN_SCOPE=repro-marker-2` in the environment, `-p polyclave-adapters --test acp_bridge` failed 2 of 22 before the change (`agy acp exited during session/prompt`, the sibling's child killed under it) and passes 22/22 after. With `POLYCLAVE_TURN_SCOPE=repro-marker-5` set, the full workspace passes: **561 passed, 0 failed**; without it, also 561 passed. Browser suite 40 ok, fmt and clippy clean.
- **Regression test.** `dropping_one_scoped_child_does_not_kill_its_sibling`: two children share one marker, one is torn down, and the other is still alive — then dies with its own teardown.

The remaining half of the manual check (a real `agy` Run reaching `done`) still needs a state directory with a commit identity; the scratch daemon on 4412 stops at `commit_and_stage` for that reason, unrelated to this fix.

### Two fixes after the second merge-review round

- **Windows clippy (`18108e3`).** The sweep refactor made `lib.rs` call `platform::ManagedChild::spawn` and `spawn_in_parent_group` on every platform, so the two scoped constructors in `crates/polyclave-os/src/windows.rs` were dead code and `-D warnings` refused the build before any test ran. Removed, matching `unix.rs`.
- **The three Hub timeout tests (`7285d7a`).** They measured their budgets from `fork`, so on a Windows runner where `python3` takes seconds to start the budget was spent before the fake CLI printed anything: `silent_cli_fails_at_idle_budget` saw no line, `streaming_cli_beyond_idle_budget_completes` got `TurnTimeout { idle: true }`, and `endless_streaming_cli_fails_at_max_ceiling` received none. The tests now wait for the fake CLI's first line — an event, per `AGENTS.md` rule 4 — and start the clocks there; `CLI_TIMING_SCALE` stays for Windows (5) and every assertion is unchanged. These are this branch's own tests from Task 4, so changing them is a fix to the branch, not to an inherited expectation.
- Verified after both: `POLYCLAVE_TURN_SCOPE=repro-6 cargo test --locked --workspace` → **561 passed, 0 failed**, and clippy clean with `-D warnings`.

### Withdraw puts the text back before it refreshes

The withdraw button wrote the returned text into the composer *after* `act.refresh()`. Since the server has already withdrawn the message when the response arrives, a rejected refresh left the text nowhere and the person lost what they had written; the browser test could also read the empty composer in that gap (macOS CI caught it at `hub-hygiene.mjs:124`). `views/chat.ts` now writes the text, focuses the composer and grows it as soon as `withdrawMessage` resolves, then refreshes; the test waits for `#prompt` to hold the text before asserting. `tsc --noEmit`, `npm run build` and the browser suite (40 checks) pass.

### Merge review verdict: hub-hygiene (merge reviewer, 2026-12-05)

Merged `dot/hub-hygiene` into `main` by fast-forward at `ba179bb` (40 commits, Dot's commits kept). Native CI on that exact head: macOS and Windows green (format, Clippy `-D warnings`, workspace tests, generated protocol check, browser suite, privacy scan).

- **Items 1–7 accepted.** CORS allows PUT; confirm a failed run; withdraw a queued message; Hub idle 300 s with a 5400 s ceiling; turn-scope sweep of left-behind processes; no token in the daemon log; messages carry `created_at` and interleave with run cards.
- **Three review rounds before the merge.** (1) `kill_scope` killed the sweeping process's own ancestors, so a real `agy` Worker's supervisor would die → `c1a91bf`. (2) The bridge re-used an inherited `POLYCLAVE_TURN_SCOPE` and swept it on teardown; inside a Worker the `acp_bridge` stall tests hung for 68 minutes (the reviewer killed the hung test with the user's OK) → `f6ccf8f`, with the sweep only on the turn's owner. (3) Windows dead code after that refactor (`18108e3`), the Task 4 timer tests counting python start-up against the budget (`7285d7a`), and withdraw writing the text only after `refresh()` (`482ffa3`).
- **Nit, no change needed.** In `endless_streaming_cli_fails_at_max_ceiling`, `count` starts at 1, so `count > 0` always holds; the `idle: false` assertion still proves lines kept arriving.
- **Not yet verified.** A real `agy` Run reaching `done` under the new binary (the scratch daemon had no commit identity), and the desktop-window hand check of hide, confirm-failed and withdraw. Both need the live daemon and the Tauri app rebuilt from this `main` and restarted; the reviewer does that next, with the user's OK.

#### Live check after the hub-hygiene merge (merge reviewer, 2026-12-05)

The live daemon (signed, from `032c048`) and the desktop app were rebuilt and restarted. The user could not use the computer, so instead of clicking in the desktop window the built UI was driven by Playwright from the Tauri origin `http://tauri.localhost`, with a stub `__TAURI__.core.invoke('local_connection')` returning the live daemon. Every API call was therefore cross-origin, as in the desktop window. Chrome's own Local Network Access gate was switched off for this run (WKWebView has none); the daemon's CORS check still applied.

- **Item 1 (CORS PUT), live.** Preflight from `tauri://localhost` and `http://tauri.localhost` returns `GET, POST, PUT, DELETE`. Showing the hidden project `p0b3-gh` from Settings sent `PUT /api/settings/hidden-projects` with Origin `http://tauri.localhost` → 200, and the server list changed. The hidden list was restored afterwards (three projects hidden, as before).
- **Item 6 (token), live.** The new daemon log prints only the token file path.
- **375 × 812.** Sidebar from the Tauri origin: no element overflows, document width 375, no page errors, no external requests.
- **Confirm-failed and withdraw.** Not exercised live: the live store has no unresolved failed Run and no queued message. They are covered by `tests/hub-hygiene.mjs` (green on `ba179bb`) and the store/core tests.
- **New defect (not from this branch).** After showing a project from Settings the sidebar lists it for a moment, then drops it again (project count 2 → 1 within 250 ms, with no new sync and no second PUT); a reload shows it. At the same moment the page polls `GET /api/sessions/s2b2a9348/messages` and `/memory` about every 180 ms: `s2b2a9348` is a session of the hidden project `p0b3-bash`, still selected after its project was hidden. This belongs with the "hidden session stays selected" fix in the hub-chat-layout job: deselect a session when its project is hidden, stop loading hidden sessions, and keep the sidebar on the server's hidden list.
- **Cleanup.** 127 orphan processes from earlier Worker turns (47 roots: stale `cargo test` runs, test binaries, fake `agy`/`dsh` scripts, `os-fixture` trees and two `polyclaved` from worktree `ra1423d79-a1`) were stopped; the live daemon and app were left running.

## 2026-12-05 — Hub turn liveness: a turn ends by activity, not by a wall clock (`dot/hub-turn-liveness`)

Spec decision 41; work list `docs/superpowers/plans/2026-12-05-polyclave-v5-hub-turn-liveness.md`.

Commits (oldest first):
- `6ebdae4` `docs: spec decision 41 and the work list for hub turn liveness`
- `66ff59a` `docs: record the activity-based hub turn decision`
- `327343d` `docs: fold the budget-test rewrite into task 1`
- `9c24c13` `feat(hub): end a hub turn by activity, not by a wall clock` (Run `r419bb1ff`)
- `ef57afb` `feat(os): report the processes and CPU time of a turn scope` (Run `rdef36fcd`)
- `fd3b0a7` `feat(daemon): record the last MCP activity of a hub turn` (Run `r95c3c9a7`)
- `f920723` `feat(ui): show a live hub turn's work time, quiet time and a stop control` (Run `rb29576fe`)
- `631511c` `docs(review): hub turn liveness review (dsh deepseek-flash)` (Run `r79c696ac`)
- `a54a183` `fix(hub,os,ui): exclude the turn's own process from the liveness probe` (Run `r799ddded`)

Summary:
- **No wall clock.** `TurnTimeout` and the 300 s idle / 5400 s ceiling are gone; `TurnBudgets` is `quiet` 10 min, `limit` 15 min and a 60 s probe interval, from `POLYCLAVE_HUB_TURN_QUIET_SECS` and `POLYCLAVE_HUB_TURN_LIMIT_SECS` (an invalid value falls back with one line; a `quiet` larger than `limit` is clamped with one line). A turn ends when its provider exits; exit or crash fails at once with that reason.
- **The decision.** `Liveness` stays quiet until `quiet` has elapsed, then checks every `interval`: a new output line, an MCP request of this turn since the last check, a process of the turn's scope other than its own MCP server children, or an increase in the tree's CPU time all reset the clock. Only `limit` with none of them returns `TurnStalled`: `Stopped after 15 min with no activity (no output, no tool call, no running command). Send a message to continue.` The clock, the probe and the MCP reader are injected; no test sleeps.
- **The probes.** `polyclave_os::scope_children(marker, root_pid)` returns the scope's processes minus the caller, its ancestors, the turn's own root process and its MCP server children (documented argv rule on Unix; image-name rule on Windows, where argv is unavailable), and `tree_cpu_time` sums their CPU. macOS uses `KERN_PROCARGS2` and `PROC_PIDTASKINFO`, Linux `/proc`, Windows the job object plus `GetProcessTimes`; an unreadable process is skipped, never an error.
- **MCP activity.** One in-memory write per authenticated lead-MCP request, keyed to the turn the token belongs to, cleared at authorize, finish, end-without-reply and recovery. `wait_runs` therefore keeps a lead turn alive by itself.
- **The UI.** The live turn shows `working 3 min · quiet 12 s` and a Stop control on the existing cancel path, in both languages at 1440 and 375. No timer and no polling: the text is computed whenever the view renders, which the SSE stream drives.

Tests:
- `cargo test --locked --workspace` with `POLYCLAVE_TURN_SCOPE` set: **582 passed, 0 failed**; the same suite passes without it. `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` clean. UI: `tsc --noEmit`, `npm run build`, `npm run test:browser` **41 checks ok**, including the new `tests/turn-liveness.mjs`.
- New coverage: the five liveness decisions plus budget parsing (`crates/polyclave-hub/src/cli_provider.rs`), `scope_children`/`tree_cpu_time` including "the root is not a child and its grandchild is" (`crates/polyclave-os/src/unix.rs`), MCP activity round-trip and clearing (`crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`), the live-turn payload (`bins/polyclaved/src/routes.rs`), and the UI test above.
- Review (`dsh` / `deepseek-official/deepseek-flash` / medium, `docs/superpowers/reviews/2026-12-05-hub-turn-liveness/r1-dsh-deepseek-flash.md`): **REQUEST CHANGES** on one blocker — the turn's own CLI carried the marker and was returned by `scope_children`, so no turn could ever stall. Fixed in `a54a183` (root pid threaded into the probe and excluded on every platform, Windows MCP exclusion by image name, the 1 s UI timer removed, `quiet` clamped, CPU compared with `max`, recovery clears the activity entry, the routes test compares against `work_secs`). Findings 7 and 8 are left as documented behaviour and naming.

Issues:
- The hub-hygiene Task 4 budgets this replaces are named in `PLAN-ISSUES.md` (`hub-hygiene Task 4, POLYCLAVE_HUB_TURN_IDLE_SECS / MAX_SECS`), and the work list's Task 5 was withdrawn because the branch must compile at every commit; its rewrite lives in Task 1 Step 5.
- While a Worker ran Task 1, its `cargo test -p polyclaved --bin polyclaved` hung for 92 minutes (that binary needs boot identity); the lead stopped the test binary so the Run could continue, and later Runs were told not to run it.
- The live daemon still carries the interim `POLYCLAVE_HUB_TURN_IDLE_SECS=7200` / `POLYCLAVE_HUB_TURN_MAX_SECS=86400`, which this branch no longer reads; restarting it on the merged build is the way to drop them.

Not done — manual checks only the merge reviewer or the user can do in the desktop window:
1. A turn that runs `sleep 700 && echo done` stays alive well past 10 minutes and finishes.
2. `kill -STOP` on a turn's CLI: the turn stops at about 15 minutes with the message above, and the session is free afterwards.
3. The live line shows both times and its Stop button ends the turn; nothing ticks when the stream is idle.
- **Windows CI, first push (`2c0f617`).** `streaming_cli_beyond_idle_budget_completes` failed on `windows-latest` with `TurnStalled { quiet: 600s, limit: 900s }`: the test advanced its injected clock by 100 s on every `now()` call, and `collect_cli_lines` calls it on every 25 ms poll, so a CLI that was slow to print spent the whole 900 s limit before its twelve lines arrived. The clock now moves 100 s per received line, which still puts the turn past the limit and still proves the reset keeps it alive. `cargo test -p polyclave-hub` 180 passed, fmt and clippy clean.

### Task 6 — a Worker manages the processes it starts

The first Run of this branch hung ~50 minutes because a Worker's Seatbelt profile allowed `(allow signal (target self))`: a test inside it could not signal the fake CLI it started, and `kill_and_wait_child` ignored the refused `SIGKILL` and blocked in an unbounded `waitid`. The user's decision (recorded in the work list as Task 6): a Worker may manage the processes it starts.

- **`750f3c7` `fix(adapters,os): let a worker signal its own children and never wait on a refused kill`** (Run `rc85ad25a`, the profile line written by hand). The profile now allows `(allow signal (target same-sandbox))`: a sandboxed process may signal its own children, another instance of the same profile (another Worker) and any unsandboxed process (the daemon, the user's applications) stay refused. `kill_tree` and `kill_and_wait_child` check the result of every signal, report a refusal instead of waiting, and `wait_for_exit_without_reaping` is bounded at 5 s (`KILL_WAIT_TIMEOUT`).
- **`750f3c7`'s follow-up in `crates/polyclave-os/src/unix.rs`.** The first version returned on a refused *group* signal before killing or reaping the child, which left a live child and a zombie — `agy_one_shot_reviewer_times_out_and_cancels_stalled_child` caught it on the host. The child is now the fallback (kill it, then reap), the opportunistic second group signal is report-only, and every reap goes through `reap_bounded`, so no path can wait forever. The Worker's two new tests were adjusted to that behaviour (they asserted "one report" and "never touch the child"), keeping what they proved.
- **The two tests that were skipped now pass on the host:** `agy_one_shot_reviewer_times_out_and_cancels_stalled_child` (0.35 s) and `cancelling_a_one_shot_dsh_review_kills_it_and_removes_the_overlay` (0.04 s), plus the seatbelt profile test (10 passed). Workspace with `POLYCLAVE_TURN_SCOPE` set: **586 passed, 0 failed**; fmt and clippy clean. The Worker itself could not run them: it still runs under the *old* profile, which only a new Worker (or the host) escapes — the same reason it reported the work incomplete.

### Merge review round 2 on the liveness branch — the frozen turn

The reviewer's check 2 failed on `021b1c2`: a turn whose CLI was frozen with `kill -STOP` was still running 4 min 45 s after start, where 30 s quiet + 90 s limit plus one probe was expected. Five fixes, one commit each:

- **`02785f9` the agent was its own child.** `scope_children` returns every process carrying the marker, and the CLI carries it, so `children() > 0` at every probe and the quiet clock never ran out. The probe now counts only members whose executable is **not** one of the turn's own long-lived processes — this daemon, the worker the supervisor released, and the vendor's agent (`codex`, `claude`, `agy`, `dsh`) — so a compile, a test, a shell command or a dev server keeps the turn alive while an idle or frozen agent does not. It takes one sample per probe instead of two (the review's nit 4), always probes once more before calling a turn stalled (item 3 — the last poll usually falls just short of a due interval, which would kill a build that started at 14:10 and is still running at 15:00), and the marker is now set on **every** platform, so Windows registers its scope job and stops reporting zero children and zero CPU (item 2). A refused kill now reaps whatever is reapable instead of leaving a zombie, and the group-gone wait runs on that path too (nits 1 and 2).
- **`760c03b`, `28b710f` the numbers froze.** The timing line was recomputed from a map re-seeded on every render, so it stayed at whatever the server last sent. The snapshot is now kept once per turn and every render or one page-lifetime clock advances from it; a `live_turn` with no stream text still shows both numbers (item 4).
- **`3478d97` the message had two full stops**: the host prefixes the error and ends the sentence, so the text no longer carries its own.

Tests: `crates/polyclave-hub/src/cli_provider.rs` gains `os_liveness_probe_ignores_the_cli_itself_and_counts_what_it_starts` — a supervisor-shaped root whose CLI starts only excluded processes stalls at the limit, and the same CLI starting something else does not. Full workspace with `POLYCLAVE_TURN_SCOPE` set: **587 passed, 0 failed**; fmt and clippy clean; UI `tsc`, `build`, `test:browser` **41 checks ok**, with the turn-liveness test asserting the line counts up, ticks once per second, and shows both numbers without stream text.

Live re-check of the reviewer's check 2 (scratch daemon on 4415, `POLYCLAVE_HUB_TURN_QUIET_SECS=30`, `LIMIT_SECS=90`, a real `codex` CLI frozen with `kill -STOP` 34 s into the turn): the turn ended at 04:33:12, 70 s after the freeze, `failed` with the host message `Hub turn failed: Stopped after 90 s with no activity (no output, no tool call, no running command). Send a message to continue.` Check 1 (a silent but busy turn stays alive) and check 3 (the live line and Stop) were already green and still are.

Left as recorded, not fixed: `hub_api/http.rs:83` can put an activity entry back if an MCP request races the end of a turn (a small in-memory leak, ids are unique per turn); on a failed Hub turn `turns.exit_code` is NULL with `end_reason='exit'`, which predates this branch and is worth its own look; and the two pre-existing flakes noted in `PLAN-ISSUES.md` still need hardening before the gate is trustworthy.

### Merge review round 3 — the agent's identity, not its name

Round 2's exclusion by executable name did not survive a real CLI: a `dsh` run is the Electron binary `DeepSeek Harness`, and a python fake is `Python`, so neither matched `polyclave`, the worker path or `dsh`, and the frozen turn kept counting itself as work.

- **`10022bd`** replaces the name list with a pid baseline. When the CLI prints its first line the probe records every scope pid present — the supervisor's child (whatever a launcher renamed it to), its MCP servers, any helper that opened before the answer — and afterwards counts only processes that appear beyond that set, for both the child and the CPU signal. No name list, so no vendor, wrapper, `npm` shim or renamed binary can defeat it. The regression test drives exactly that shape: a `/bin/sh` launcher that `exec`s a differently named binary, a helper started before the first line, a frozen CLI → `TurnStalled`; the same CLI starting a `sleep` after its line → keeps running.
- **Consequence to state plainly.** A turn whose CLI prints nothing and starts nothing for the whole `limit` now stalls, which is decision 41's wording ("no output, no tool call, no running command"). The reviewer's earlier check 1 — a silent `sleep 150` under `QUIET=30`/`LIMIT=90` — would now end at 90 s; with the defaults (10/15 min) a 150 s sleep still completes.
- **UI test timing (`dad20fc`).** The two macOS CI failures were the branch's own new test racing: it waited a fixed 1150 ms for a tick (150 ms of margin), then asserted the Stop POST had landed without waiting for the fetch. Both now wait for the event.
- **Noted for the worker-sandbox job, not fixed here:** the Hub's `dsh` home starts `@modelcontextprotocol/server-github` (seen on live Hub turn 956, `npm exec … & node`), so a Hub turn inherits GitHub tooling from a shared vendor home. Separate homes belong to that job.

## Merge reviewer verdict — hub-turn-liveness (2026-12-06): MERGED

Reviewed at `5c1546b` (native macOS and Windows CI success, run 47612805450), rebased onto `main` (three docs-only commits; the rebased tree differs from `5c1546b` only in `PLAN-ISSUES.md` and the roadmap, both Markdown). Dot's commits are kept; the rebase's `PLAN-ISSUES.md` conflicts were resolved by taking the branch's text and adding `main`'s two real changes (hub-chat-layout items 6–9 and the worker-sandbox section).

Hand checks, scratch daemon built from `5c1546b`, state in `/tmp/polyclave-hc/liveness-review`, `POLYCLAVE_HUB_TURN_QUIET_SECS=30`, `POLYCLAVE_HUB_TURN_LIMIT_SECS=90`. The fake `dsh` now has the real one's shape: a `/bin/sh` launcher that `exec`s `python3` (the process runs as `Python`, not `dsh`), which starts a resident `/bin/sleep` helper before its first line, like an MCP server.
- Check 2 (frozen turn) PASS: the CLI was frozen with `kill -STOP` 4 s after start; the turn ended at 90 s with `Stopped after 90 s with no activity (no output, no tool call, no running command). Send a message to continue.`, and the CLI and its helper both exited.
- Check 1 (long command) PASS: a CLI that runs `sleep 150` after its first line kept the turn alive past the 90 s limit and completed at 150 s with its reply.
- Check 3 (page) PASS at 1440 and 375: the live line reads `working 33 s · quiet 33 s` and ticks (33 s → 36 s three seconds later); no element overflows; no request in a 3 s idle window; Stop at 1440 ended the turn (`the user stopped the Hub turn.`) and every process of it exited.

Follow-ups, not blockers:
- The baseline is taken at the first line, so a helper that the agent starts after its first line and that `scope_children`'s MCP argv rule does not recognise would count as work for the whole turn. Real `dsh` starts its GitHub MCP server within about a second of launch, and that server matches the argv rule anyway; worth one live observation on the merged daemon.
- After a stall, the daemon logged `kill_and_wait_child second signal_group refused pid=…: Operation not permitted` (the group was already gone). Harmless; it could be quieted.

- `ebd039a` ci: skip the gate for docs-only pushes — Task 1 done; the two pushes below are its acceptance.

- `74d69dc` ci: the privacy scan in its own workflow — proof push: docs-only below.

## 2026-12-06 — CI noise: docs-only pushes skip the gate, the two flaky tests fixed, pushes at milestones (`dot/ci-noise`)

Commits (oldest first):
- `6e7026e` `docs: name ci-noise's real-path acceptance and its early check`
- `ebd039a` `ci: skip the gate for docs-only pushes, and say so in the merge rule` (Run `r46aead16`)
- `0464c16` `docs: ci-noise task 2 gets its impact scan and named authorizations`
- `b69bb16` `docs: the privacy scan keeps running on docs-only pushes` (early-check finding)
- `74d69dc` `ci: run the privacy scan on every push, docs-only included` (Run `r05318c81`)
- `f205faf` `test: stop the two flaky failures CI keeps reporting` (Run `rb27a0cf6`)
- `366310d` `docs: push a branch at milestones, not after every commit`

Summary:
- **Docs-only pushes skip the matrix.** `.github/workflows/check.yml` gained `paths-ignore` for `docs/**`, `HANDOFF.md`, `PLAN-ISSUES.md`, `NEXT.md`, `REVIEWER.md`, `DESIGN.md` and `handcheck/**` on `push` and `pull_request`, with the branch filter unchanged.
- **The privacy scan still runs on every push** (early-check finding): it moved out of the matrix job into `.github/workflows/privacy-scan.yml`, ubuntu, no `paths-ignore`; on a `main` push it scans `github.event.before..HEAD`, on a `dot/**` push `origin/main..HEAD`.
- **The two flaky tests are fixed at their cause.** `scm_events_route_to_the_owning_hub_and_wake_it` counted every `source='host'` row, but a kicked Hub whose provider cannot start also writes a `hub_error` row (`finish_error`, `hub_api.rs:2716`); the test raced that write. It now counts the observation rows by `metadata.kind` and asserts any other host row is `hub_error` — the product code is unchanged. The Windows `10060` failure came from `staging_rpc`'s single `TcpStream::connect`; it now uses a bounded `connect_loopback` retry on transient error kinds, the same shape the real Worker uses.
- **Milestone pushes** are what the lead playbook now says, replacing "push after each commit".

Tests:
- `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --workspace` **586 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set.
- `scm_events_route_to_the_owning_hub_and_wake_it` ran **20 times, 20 passed** on this machine.
- Both workflows parse (`YAML_OK`).
- Live evidence on real pushes: `ebd039a` started `check`; the docs-only pushes `7ed56ea`, `0464c16` and `6bf55a6` started **no** `check` run, and `6bf55a6` started `privacy-scan` alone, which passed. `f205faf` started both.

Issues:
- The early check found the scan sitting inside the job that `paths-ignore` skips; that is fixed here, not deferred.
- The Windows fix is a retry on transient connect errors, not a proof of why Windows loses the first connection under load; the real result is CI's next Windows run.
- `PLAN-ISSUES.md` holds the Task 2 analysis (`[detail, resolved]`), including why two host rows appear.

## Merge reviewer verdict — ci-noise (2026-12-06): MERGED

Reviewed at `075efb6`: native macOS and Windows `check` success, `privacy-scan` success. Rebased onto `main` (three docs-only commits) without conflicts; the rebased tree differs from `075efb6` only in ignored paths, so the new merge rule holds. Dot's commits are kept.

- Early check at `ebd039a` passed with one change, done on the branch (`74d69dc`): the privacy scan now runs in its own workflow on every push. Live evidence: the docs-only push `6bf55a6` started `privacy-scan` alone; code pushes start both. `main` has no branch protection or ruleset, so a skipped `check` cannot leave a required check pending.
- Flaky tests: the SCM test's second host row is the `hub_error` that a kicked Hub writes when its test provider cannot start, not a duplicate observation; the test now counts observations and still asserts each Hub sees only its own event. The Windows connect fix retries only connect errors, bounded at 10 s, before any request is sent. Locally: the SCM test 5/5, `polyclave-core --test worker` 21/21.
- Nit, not blocking: `connect_loopback` retries `ConnectionRefused` with only `yield_now`, so a listener that never comes up busy-spins for 10 s before failing; a short sleep would be kinder.
- No UI change, so no browser check.

## 2026-12-06 — The lead as secretary: turns that start while Runs run, one claim for every queued message, a concurrency cap (`dot/hub-secretary-loop`)

Commits (oldest first):
- `15c471c` `docs: hub-secretary-loop gets its impact scan`
- `7bcccaa` `feat(store,daemon): let a hub turn start while runs are running` (Run `r6fdd1051`)
- `77703b8` `feat(store): claim every queued hub message into one turn` (Run `rf39012da`)
- `133fc63` `feat(core,daemon): cap how many local runs run at once` (Run `rc7822651`)
- `c9cb371` `docs: the lead dispatches and ends its turn` (Run `r364eb6eb`), `dc22894` `docs: reconcile the playbook with what runs today`

Summary:
- **A Hub turn no longer waits for Runs.** `Store::hub_claim` dropped the `pending`/`running` Run refusal (`hub.rs:272-276`); the one-running-turn-per-session, role and queued-message guards stay. The lead's own mutating tools — `resolve_run`, `POST /api/runs/{id}/cancel`, and a dispatch reusing the same Ticket — refuse with `BusyError` while a correction or manager turn is in flight, so nothing races a live Run.
- **One claim, every message.** `hub_claim` takes all queued `user` and `host` messages of the session in id order into one turn instead of `LIMIT 1`; a message that arrives after the claim stays queued for the next turn.
- **A cap on local Runs.** Default 3 (configurable), with its own refusal naming the cap; `max_runs` per Ticket and the mesh limit are unchanged and finished Runs do not count. Lesson 45 applied: every source of the effective value was traced and the real dispatch path is tested.
- **The playbook is the secretary's.** `scripts/lead/README.md` now says the lead discusses, plans, dispatches, reports and ends its turn; it does not edit code, switch branches in the main checkout, run `gate.sh`, push or watch CI. It also records the parallel-job flow (own branch, no shared files, rebase and re-run after a merge, default 2 jobs / 3 Runs) and keeps the model policy, the dispatch recipes, the early-check rule and the privacy rules. `dc22894` reconciles the two places where the first rewrite contradicted today's reality (docs still go straight to `main`; the lead still pushes at milestones until the gate pipeline carries the push).

Tests:
- `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --workspace` **596 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set.
- New coverage: `hub_claim` starts a turn while a Run runs and still refuses a second turn; each serialized tool refuses while a correction or manager turn is live; three queued inputs land in one turn in id order and a later one waits; the cap refuses a third Run at a cap of 2 and accepts it once one finishes, with the default proven through the real dispatch path.

Not done — manual checks only the merge reviewer or the user can do:
1. Dispatch a Run on a real Hub session, then send it a message while the Run is still running: a new turn must answer, and the session must still show only one running turn.
2. While that turn is live, `resolve_run` or cancel the same Run: the tool must refuse with `BusyError`, not race.
3. Send three messages (one of them a host notice) to an idle session: one turn must answer all three in the order they were written.
4. With the cap at 3, dispatch four Runs: the fourth must be refused with the cap's own message.

### Merge review round 2 — Stop must never be refused, and the baseline by tree

- **`d548d00` the Stop button was refused (blocker).** `POST /api/runs/{id}/cancel` — what the UI's `cancelRun` calls — went through `ensure_cancel_allowed`, which answers `BusyError` while the Run's Worker is in a correction turn or any manager turn runs in the same repo. That is exactly when a person needs Stop, with a Worker looping. The guard now covers only the lead's own tools (`resolve_run`, a dispatch reusing the same Ticket); the cancel route always reaches the runner. `cancel_route_refuses_while_correction_or_manager_turn_runs` became `cancel_route_is_never_refused_while_a_turn_runs`, which proves Stop is not "busy" during a correction turn and during a manager turn, while `resolve_run` still refuses.
- **`d548d00` the liveness baseline missed a just-forked helper.** `scope_children` skips a process whose environment marker or CPU time cannot be read at that instant — normal for a helper that is mid-`exec` — so a baseline taken only from marker-readable processes could omit it, and every later probe then counted it as new work: the turn never stalled, in production too. `capture_baseline` now takes the union of the marker set and the root's whole parent-pid tree (Unix `scope_subtree`, Windows the job's member list), and keeps the marker filter for later samples.
- The test that exposed it no longer races: the "work starts later" case waits for a gate file the test creates *after* the baseline is taken, so "after the first line" is an event. It ran **50 times, 50 passed**, and it no longer needs a wait in the stall case.

Gates at `d548d00`: fmt and clippy `-D warnings` clean; `cargo test --locked --workspace` **596 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set.

### Merge review verdict — hub-secretary-loop (merge reviewer, 2026-12-06)

**Merged.** Rebased onto `main` (two conflicts in `scripts/lead/README.md`, resolved by keeping `main`'s newer rules: early check without blocking, never sleep or poll CI inside a turn, leave the shared checkout on `main`, and the privacy line). Apart from those `AGENTS.md`/README lines, the merged tree is identical to the reviewed head `d548d00`, whose native macOS and Windows CI is green; `7e1bb3d` and later are docs-only.

Checked by hand on a scratch daemon with a wrapper-launched fake Worker (`/bin/sh` launcher that `exec`s a renamed binary, a helper started before the first line):
- the liveness test that raced before: 40/40 sequential and 40/40 with four in parallel;
- Stop during a real correction turn: `200`, the turn is cancelled, the Worker exits, no helper is left, the Run goes to `needs_review`; `resolve_run` still refuses while that turn is live;
- turn-while-Run, claim-all in id order and the local Run cap are covered by the branch's store, core and dispatch-path tests, which ran green in CI.

Nits for a later job (not blocking):
- `scripts/lead/README.md` lines 3 and 17 describe the PR gate pipeline (host pushes, opens the PR, merges) as if it ran today, while line 28 says the lead still pushes at milestones. Make them agree when `gate-pipeline` lands.
- The `local_run_settings` table is created lazily on first use; fold it into the schema migration next time the schema moves.

## Blocker on `dot/worker-sandbox`: a test fixture wrote the user's real dsh login

- **What happened.** `worker_and_hub_homes_are_separate_and_sandbox_refuses_hub_home_writes` wrote a login fixture with `fs::write(home.join(file), …)`. `prepare_isolated_home` links a home's login to the person's own file (`prepare_isolated_link` → `symlink`, `crates/polyclave-os/src/unix.rs:469`), so the write followed the link and replaced `~/.dsh/.credentials.yaml` with the 12-byte fixture. Every lead turn then failed in two seconds (`dsh-credentials-local: … must be a mapping`). The user restored an October backup; the clobbered copy was kept beside it.
- **Fix in the tests (`20602da`, then `94e4351`).** A fixture helper, `write_login_fixture`, **unlinks an existing entry first and then writes a plain file** — an unlink removes the link, never its target — and refuses a home that is itself a symlink. (The first version asserted instead of unlinking, which made the test red on any machine with real logins; `94e4351` replaced the assertion, and the README-style doc comment now matches the code.)
- **Regression test (`provisioning_a_home_never_lets_a_fixture_write_the_users_login`).** It runs the real provisioning (`prepare_isolated_home_from(state, Dsh, Some(&user_home))`) against a temp "user home" holding a sentinel login, asserts provisioning produced a symlink, asserts the fixture helper panics on it, and asserts the sentinel's bytes are unchanged; a plain directory still accepts a fixture.
- **Production check (item 2).** Every write under `isolated-homes/` and `hub-homes/` was grepped across `crates/polyclave-adapters/src`, `crates/polyclave-hub/src` and `bins/polyclaved/src`: the homes themselves are built by `private_dir` + `prepare_isolated_link` (symlinks only), `sync_isolated_skills_dir` and `evolution.rs` write only under `<home>/skills/`, and the only `fs::write` that names a login file is a **test** writing into its own temp `user-dsh` source (`bins/polyclaved/src/hub_api.rs:3937`). No production path writes through a home symlink.
- **Run, and safe.** `worker_and_hub_homes_are_separate_and_sandbox_refuses_hub_home_writes` has since been run on this Mac — by the lead and by the merge reviewer — with `~/.dsh/.credentials.yaml` byte-identical before and after (sha256 `2f747bfc…`, 810 bytes, mtime unchanged). The full test binary: **37 passed, 0 failed**.

## 2026-12-06 — Worker sandbox: loopback and dev ports, separate homes, one credential per vendor (`dot/worker-sandbox`)

Commits (oldest first):
- `0f0fe3c` `docs: the worker-sandbox work list, split into three mergeable tasks`, `776c70c` `docs: fix task 1's contradiction about outbound port 80`
- `f5f9b64` `feat(adapters): loopback and plain http for every vendor's worker` (Run `r661dd86d`), `67f1a83` `docs: authorize the loopback assertion change task 1 makes`, `5181dbf` `test(adapters): the loopback rules as shipped, with the wildcard limit recorded`
- `5b84fb9` `docs: task 1 narrows loopback to the mcp port and a dev range`, `ac67671` `fix(adapters): a worker reaches only its mcp port and its dev range` (Run `rb19ba2d0`), `574256c` `test(adapters): the daemon port is out of the worker's window again`
- `2e188f1` `docs: the wildcard bind is accepted by the user`, `aef8581` `feat(adapters): tell a worker to bind its dev server to loopback` (Run `re9e438da`)
- `69cdf49` `feat(adapters,daemon): give workers their own home and a narrow write scope` (Run `rd8edb035`), `6a9ebe7` `test(adapters): stand up both homes the way a run finds them`
- `b78c7de` `feat(adapters): each vendor reads only its own credential` (Run `r711bae4b`)
- `20602da` `fix(test): never write a login through a symlinked home`, `1fb153b` `fix(test): a login fixture can never write the user's real credentials`, `94e4351` `test(adapters): the login fixture unlinks the link instead of refusing it`, `b4c5039` `test(adapters): gate the login fixture helper like its callers`, `5ffa446` `test(adapters): read the hub home in-process instead of spawning python`

Summary:
- **Loopback is the MCP port plus a per-Run dev window.** Every Worker may bind and connect on loopback, but only the MCP port and a 20-port window (from 42000, offset by a slot derived from the Run id) are reachable, so a Worker dev server works while postgres, Discord RPC and an unsandboxed app's inspector socket stay `EPERM`. The window is in the Worker's prompt as `POLYCLAVE_DEV_PORTS=<start>-<end>`, `PORT=<start>`, with the instruction to bind `127.0.0.1` (Vite without `--host`). Outbound `:80` joins `:443`/`:53` with the localhost-by-IP exclusion. `agy` keeps `localhost:*` because its language server binds an OS-chosen port and the CLI has no flag to pin it — recorded in `PLAN-ISSUES.md`.
- **Separate homes.** `isolated-homes/<vendor>` is the Worker's, `hub-homes/<vendor>` is the Hub's and the one-shot reviewer's; a sandboxed Worker cannot read or write the Hub's home, both still log in, and `agy`/`dsh` now write only `<staging>/polyclave-tmp` like `claude`, with commits still going through the host tool.
- **One credential per vendor.** A table derives the deny list: each vendor reads its own login and nothing of the other three, no shell histories, browser profiles, `~/Library/Cookies`, Mail or Messages; package-manager configuration stays readable because installs need it. `KERN_PROCARGS2` remains an unfixable read of a same-user process's environment and is recorded as a separate job (clean daemon environment, MCP token by file).

Tests:
- `cargo fmt --all -- --check` and `cargo clippy --locked --workspace --all-targets -- -D warnings` clean on macOS; `cargo test --locked --workspace` **605 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set, on a machine with real logins.
- Real-path tests under `sandbox-exec` with the shipped profile: bind+accept inside the window works for `claude` and `dsh`; a connect outside the window is `EPERM`; the daemon's port is out of reach; `:80`/`:443` connect while `:8080` does not; each vendor reads only its own login and is refused the others, the histories, cookies and writes into the Hub home.
- `provisioning_a_home_never_lets_a_fixture_write_the_users_login` proves the fixture path cannot touch a real login: real provisioning against a temp user home, sentinel bytes identical after the write.

Hand check:
- The merge reviewer probed the shipped profiles for all four vendors on this Mac with real logins present: window rules, outbound ports, hidden credentials and refused writes all as above; `~/.dsh/.credentials.yaml` and `~/.codex/auth.json` sha256 identical before and after. The lead repeated the `~/.dsh` sha256 check around a local run of the home-separation test: unchanged.
- `agy` still reaches `9230`/`5432` through `localhost:*`; the reviewer raises that with the user and it does not block this merge.

Issues:
- **The fixture incident.** `6a9ebe7` wrote a login fixture through a symlink that provisioning creates, replacing the user's `~/.dsh/.credentials.yaml` with 12 bytes; every lead turn then failed in two seconds. The user restored a backup. The helper now unlinks the link first and writes a plain file, the regression test holds, and production was checked: homes are built by `private_dir` + `prepare_isolated_link` (symlinks only), skills are the only thing written under a home (`evolution.rs`, `sync_isolated_skills_dir`), and the one `fs::write` naming a login lives in a **test** writing into its own temp source (`bins/polyclaved/src/hub_api.rs:3937`).
- A wildcard bind (`0.0.0.0`) is allowed by Seatbelt's `localhost` token; the user accepted it (Mesh will need LAN access anyway) and LAN preview is queued for the Mesh work as an authenticated Preview link on the Run page, not a Worker feature.
- `agy`'s language-server port cannot be pinned; recorded.

Cleanup:
- No daemon restart was needed; the scratch state used by the tests lives under `tempfile` directories and is removed with them. `~/.dsh/.credentials.yaml` verified unchanged (sha256 `2f747bfc…`).

Privacy scan: `privacy-scan: clean (origin/main..HEAD)` at every push.

Not done — for the merge reviewer or the user:
1. A live Worker run per vendor on the new profile: log in, edit, `cargo test` in the worktree, and `npm run test:browser` in a `claude` or `dsh` Worker (loopback is what unblocks it).
2. Decide what to do about `agy`'s `localhost:*` exposure (`9230`, `5432`) — pin the language server, wrap it, or accept it.
3. `KERN_PROCARGS2`: start the daemon with a clean environment and move the Codex Hub MCP token to a private file (separate job).

## Merge reviewer verdict — worker-sandbox (2026-12-06): MERGED

Rebased onto `main` without conflicts; the code is identical to `5ffa446`, whose native macOS and Windows CI is green (`52b1dda` and `e6b5d16` are docs-only; the privacy scan passes on `e6b5d16`). Checked on this Mac with real logins present:
- fmt, clippy `-D warnings` clean; `cargo test --locked --workspace` 605 passed, 0 failed; sha256 of `~/.dsh/.credentials.yaml` and `~/.codex/auth.json` unchanged before and after.
- The four shipped Seatbelt profiles, probed under `sandbox-exec` (Run window 47460-47479): claude, dsh and codex bind and connect inside the window, are refused (`EPERM`) on their own server outside it, reach the daemon's MCP port, are refused on the dsh inspector (9230), postgres (5432) and Discord (6463), reach outbound :80/:443 and are refused on :8080; the local auth token, `~/.zsh_history`, `~/Library/Cookies` and the other vendors' logins are hidden; each vendor reads only its own login; writes to `~/.dsh` are refused.
- `e6b5d16` moved the pre-December history to `docs/handoff-2026-11.md` (HANDOFF.md had crossed the privacy scan's 400 KB limit); every non-empty line of the old file is present in one of the two files.

Open, for the user (not blocking; unchanged from `main`): agy keeps `(remote tcp "localhost:*")` because its language server port cannot be pinned, so an agy Worker still reaches every loopback service, including the DeepSeek Harness inspector on 9230.

## 2026-12-06 — hub-home-migrate: a vendor's Hub session state follows it into its own home (`dot/hub-home-migrate`)

Commits (oldest first):
- `fee2d2a` `docs: the hub-home-migrate work list`
- `d33c71b` `feat(adapters): carry a vendor's hub session state into its own home` (Run `rad56469f`)
- `9a0ffd3` `test(adapters): a hub turn starts from the migrated session state` (Run `rd4501532`)

Summary:
- **Why.** `worker-sandbox` moved the Hub to `hub-homes/<vendor>` but left its session state in `isolated-homes/<vendor>`, so a dsh Hub turn failed with `session "session-202900f8-…" does not exist`; the user copied `sessions/`, `llm-deepseek/` and `attachments/` by hand to keep working. This job makes that automatic.
- **Copy, never move, never overwrite.** When the Hub home is created, the vendor's session-state directories are copied from the Worker's home only where the destination lacks them; originals keep their mtimes, an existing destination entry keeps its bytes, and a second call rewrites nothing. One line reports the copied byte count; a vendor with no state provisions silently.
- **One table per vendor:** dsh `sessions/`, `llm-deepseek/`, `attachments/`; claude `projects/`; codex `sessions/`, `archived_sessions/`; agy `antigravity-cli/` — the names each adapter actually reads.

Tests:
- `crates/polyclave-adapters`: the migration copies byte-identically, is idempotent, keeps a differing destination file, and provisions a vendor that has no state; **40 passed, 0 failed** in that binary, and `cargo test --locked --workspace` **608 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set.
- Task 2 goes through `spawn_supervised`: a fake `dsh` resolves `--session-id` only inside `hub-homes/dsh/sessions`, and the test shows the turn failing before the migration and completing after it.

Hand check (for the merge reviewer): one real Hub turn on a scratch daemon whose session was created **before** the migration — the lesson from tonight is to run one real Hub turn after changing where sessions live, before asking for a merge.

Issues:
- The migration copies real bytes (about 62 MB of `sessions/`, 20 KB of `llm-deepseek/` and 327 MB of `attachments/` on this machine), once per vendor, and only what the destination lacks.
- `agy` still keeps `localhost:*` in its sandbox and so can still reach the 9230 inspector; the user is deciding, nothing was changed here.

Privacy scan: `privacy-scan: clean`.

### Merge review round 2 — the migration runs once per vendor

- **`a5c6a75` `fix(adapters): migrate a hub home once per vendor`.** `prepare_hub_home` runs on every Hub turn, so the copy filled anything the Hub home lacked on every turn: a new Worker session, attachment or `projects/` transcript landed in the Hub's home on the next turn, which lets a Worker plant a file there indirectly — exactly what worker-sandbox closed — and walked hundreds of MB each time. A marker, `hub-homes/<vendor>/.migrated-from-isolated`, is written when the first run completes (including a run that finds nothing to copy), and every later run skips the migration entirely. Copy-only and never-overwrite are unchanged.
- **Test:** `hub_home_migration_runs_once_per_vendor` creates a new file in `isolated-homes/dsh/sessions/` and `llm-deepseek/` after the first call, calls `prepare_hub_home_from` again, and asserts neither file appears in `hub-homes/dsh` and the marker exists — red before the fix.
- **One-time cost after merge:** `hub-homes/dsh` on this machine already holds the merge reviewer's hand copy and has no marker, so the first Hub turn after merge will still copy whatever is missing. It happens once, then the marker stops it.
- Gates: fmt, clippy `-D warnings` clean; `cargo test --locked --workspace` **609 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set.

### Merge review — hub-home-migrate (merge reviewer, 2026-12-07)

Merged into `main` by rebase, keeping the lead's commits; `dot/hub-home-migrate` deleted.
- First review (`dc352cd`) sent back: `prepare_hub_home` runs on every Hub turn (`bins/polyclaved/src/hub_api.rs:2541`), so the copy-missing migration copied Worker-written files into the Hub home on every turn. Fixed in `a5c6a75` with a once-per-vendor marker, plus `hub_home_migration_runs_once_per_vendor`, which fails without the fix.
- CI green on the branch head; the migration tests pass locally.
- Hand check on the live daemon, running the merged build: the first Hub turn wrote `hub-homes/dsh/.migrated-from-isolated` and copied nothing (the hand copy was already complete); lead turn 1032 resumed its existing session and completed.
- Follow-up (not blocking): the one-time copy takes every file in the vendor's state directories, including Workers' history. On this machine that would be 23 MB for claude, 150 MB for codex and 1.0 GB for agy, on the first Hub turn of that vendor. It should copy only the Hub's own state: the `hub-read-only` cwd entries for dsh and claude, and the thread ids in `hub_provider_threads` for codex and agy.

## 2026-12-06 — agy-loopback: agy does not need outbound loopback either (`dot/agy-loopback`)

Commits:
- `f911533` `docs: the agy-loopback work list`
- `a5d55f7` `feat(adapters): agy does not need outbound loopback either` (Run `r9d9fdc35`)

Summary:
- `agy` was the last vendor with `(remote tcp "localhost:*")`, so its Worker could reach every local service — the 9230 inspector above all. It never needed it: `agy acp` runs the language server in the same pid, listens on two random loopback ports and never connects to them; with all outbound loopback denied, `initialize`, `session/new` and a prompt still work (evidence recorded in the work list, checked by Gemini and the merge reviewer on agy 1.5.25).
- `profile_for_vendor` no longer pushes that rule for agy, so all four vendors take the same outbound loopback: the MCP port plus the per-Run dev window. `network-bind` and `network-inbound` on `localhost:*` stay for everyone, because agy binds its language server.
- The profile test that asserted agy's `localhost:*` now asserts its absence, and a sandbox test shows a child under the rendered agy profile may listen on a random port but cannot connect to a listener outside the sandbox on a port that is not allowed (`EPERM`).
- `PLAN-ISSUES.md` item closed with this evidence; spec decision 19's note corrected; one line added: **re-run the agy smoke check after each major agy upgrade**, in case a future agy starts using loopback between processes.

Hand acceptance (real agy Worker Run, scratch daemon on 4417 built from this branch):
- `r3495483a` finished **done** with commit `a004a8b` (`docs: agy smoke`) under the narrowed profile: it created `NOTES.txt`, ran a shell command in the worktree, and called the host's `commit_and_stage` — the three things the language-server denial could have broken.
- The fourth check (a connect from inside the Worker to a disallowed loopback port must be `EPERM`) is covered by the automated sandbox test in this commit, which runs the shipped agy profile and connects to an outside listener. A hand probe through the profile builder was not possible from an external crate — `verified_worker_command_for` sits on an internal trait — so the test is the record.

Tests: `cargo test --locked -p polyclave-adapters` **40 passed, 0 failed**; the `agy` subset 7 passed; `cargo test --locked --workspace` **605 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set; fmt and clippy `-D warnings` clean.

Issues: the scratch state under `/tmp/agy-smoke` needed a git identity in its mirror before `commit_and_stage` could work (a scratch-state artefact, not a product defect); the daemon on 4417 is stopped.

Privacy scan: `privacy-scan: clean`.

### Merge review — agy-loopback (merge reviewer, 2026-12-07)

Merged into `main` by rebase, keeping the lead's commits; `dot/agy-loopback` deleted. The HANDOFF conflict with hub-home-migrate's verdict was resolved by keeping both sections.
- The diff removes only the `Vendor::Agy` wildcard outbound rule. Bind and inbound on `localhost:*` stay. CI was green on `a5d55f7`, and `fab1ae5` changed docs only. After the rebase: fmt clean and the polyclave-adapters tests passed (41 in `worker.rs`).
- Hand check on this machine. I took the agy profile rendered from the real state directory, removed the wildcard rule exactly as the code now does, and probed under `sandbox-exec`:
  - refused (EPERM): the DeepSeek Harness inspector on 9230, postgres on 5432, Discord on 6463, and the process's own listener on a port outside the dev window (8799);
  - allowed: the MCP and daemon port 4310, its own listener inside the dev window, and outbound 80 and 443;
  - outbound 8080 refused.
- Earlier the same evening, `agy acp` 1.5.25 under a profile denying all outbound loopback completed initialize, session/new and a real prompt. The lead's real Worker Run `r3495483a` covered file edit, shell and `commit_and_stage` under the narrowed profile.
- Remember: re-run the agy smoke check after each major agy upgrade.

## 2026-12-07 — hub-migrate-hub-only: the Hub's own session state, once per vendor (`dot/hub-migrate-hub-only4`)

- **Why.** `hub-home-migrate` copied a vendor's whole state directories once (23 MB claude, 150 MB codex, 1.0 GB agy on this machine, almost all Worker history the Hub never reads), and because `prepare_hub_home` runs on every Hub turn the copy kept pulling in whatever a Worker had written since — undoing worker-sandbox's rule that a Worker cannot reach the Hub's home. A marker, `hub-homes/<vendor>/.migrated-from-isolated`, makes it run once.
- **What moves.** dsh and claude: only the Hub cwd entries under `<state>/hub-read-only`. codex and agy: only the transcript of each `agent_thread_id` in `hub_provider_threads`. Copy-only, never overwrite; a vendor with no Hub state copies nothing but still writes the marker.
- **Windows.** The claude project directory is matched case-insensitively against the names on disk and compared with leading dashes trimmed, because Windows reports the state directory with a verbatim prefix and can encode the drive letter in another case. The fixture uses Claude's real encoding (every non-alphanumeric character becomes a dash) and asserts that `hub-homes/claude/projects` holds exactly the hub's entry.
- **How this branch was built (and the failed attempts).** Two earlier rebuilds copied whole files from an older base, which reverted `agy-loopback`; a later one still carried an example path with a user folder in a doc comment, which the privacy scan rejects in any commit it appears in. This branch ports only the diff onto `main`: every other file is byte-identical to `main`, `HANDOFF.md` and the test file only gain lines, and the doc comment names no folders.
- **Lesson for the work-list template:** when rebuilding a branch on a new `main`, port the **diff**; never copy whole files. And a privacy-scan finding inside a commit cannot be repaired by a later commit — the branch has to be rebuilt from `main` before it is pushed.

### Merge review — hub-migrate-hub-only (merge reviewer, 2026-12-07)
Merged `dot/hub-migrate-hub-only4` @ `c1b8fa6` into `main` by fast-forward (one commit, the lead's). Deleted `dot/hub-migrate-hub-only`, `-only2`, `-only3`, `-only4`.
- Path to here: `-only` stayed red on windows-latest: the fixture kept the question mark and drive colon of the Windows verbatim path, NTFS collapsed two fixture directories into one. `-only2` was rebuilt by copying whole files from the old branch and silently reverted agy-loopback (the agy `localhost:*` rule, its test asserts, the HANDOFF verdict, the PLAN-ISSUES resolution, a spec note) and added a junk `notes.md`: rejected. `-only3` fixed that but carried a Windows user-folder example path in a doc comment, so privacy-scan was red for good. `-only4` is `-only3` with that comment reworded.
- Checked against main: `claude.rs`, specs and `PLAN-ISSUES.md` unchanged; HANDOFF only appends; files changed are `lib.rs`, `hub_api.rs`, `tests/worker.rs`, the work list and HANDOFF.
- Code: Claude copies only projects matching the Hub cwd (plain or verbatim-prefixed, case-insensitive, real on-disk names); dsh copies sessions whose cwd is the Hub cwd or whose name matches a Hub thread id; Codex and agy copy only entries matching `hub_provider_threads` ids of that provider kind (word-boundary match). Symlinks skipped, never overwrites, marker once per vendor. Tests assert hub-homes/claude/projects holds exactly the Hub's project, and cover codex/agy threads and dsh cwd filtering.
- Nit, not blocking: a dsh session file that does not parse is copied when no Hub thread id is known (fresh install). On this machine the dsh marker already exists, so the migration does not run again.
- CI on `c1b8fa6`: check green on macos-latest and windows-latest, privacy-scan green.
- Lesson: rebuild a branch by porting the diff (cherry-pick), never by copying files; and a "privacy scan clean" claim must quote the scan's last line.

## 2026-12-07 — run-cleanup: a finished Run leaves no build output, and a full disk refuses a dispatch (`dot/run-cleanup`)

- **The rule (after eight review rounds).** `target/`, `node_modules/` and `dist/` at the root of an Attempt worktree are build caches, so the sweep asks only whether anybody is building there: no running Attempt, and either the Run is `failed`/`interrupted` (sweep at once) or nothing in the worktree has been written for six hours. **No gate condition and no gate lookup** — naming gate states was the question that stalled the earlier versions, because a gate can be created after a Run settles and `Failed` is set in `pr_gate.rs`, not in `scm_observer.rs`.
- **When it runs.** At daemon startup, on an hourly tick, and once before every dispatch (`TurnRunner::sweep_build_caches`, excluding the jobs already running).
- **How it deletes.** Only the three top-level names, only inside that Run's own worktree; `symlink_metadata` first so a symlink is unlinked and never followed; a `NotFound` mid-traversal means the entry is already gone; the bytes freed are logged per worktree.
- **Tests.** The predicate and the deletion rules in `crates/polyclave-core` (`sweep_respects_running_attempt_and_run_age`, `sweep_accepts_an_alias_for_the_worktree_parent`), and an acceptance test at `bins/polyclaved/tests/startup_sweep.rs` that boots the daemon on a scratch state directory holding a `failed` worktree, a freshly written `done` worktree and a `needs_review` one, and asserts that only the first loses its `target/`.
- Gates: fmt, clippy `-D warnings` clean; `cargo test --locked --workspace` **618 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set; privacy scan clean.
- **Known limits, not blocking:** a path replaced between the metadata check and the deletion is not re-checked (the sweep runs when nothing should be writing); an unreadable stored parent is skipped by canonicalisation, which hides a diagnostic rather than a deletion; Windows directory-symlink removal is written for Windows but was only exercised on macOS.

### Run B — the dispatch guard

- `0868b26` `feat(daemon): refuse a dispatch when the state volume is nearly full`: `schedule` / `schedule_revision` read free space on the **state volume** — the parent of `worktrees/`, taken from the configured state directory, not the process cwd (`statvfs` on Unix, `GetDiskFreeSpaceExW` on Windows) — and refuse below one configurable threshold whose default is 20 GB. The refusal names both numbers: `state volume has {free} free bytes; dispatch requires {threshold} bytes`.
- No sweep call sits in either scheduling path; the sweep stays in the background task.
- Test through the real dispatch path with the probe stubbed below and above the threshold (`crates/polyclave-core/tests/worker.rs`), and `min_free_bytes` / `set_min_free_bytes` carry the single default.
- Gates at `d122ffd` + B: fmt and clippy `-D warnings` clean; `cargo test --locked --workspace` **624 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set; privacy scan clean.

### Merge review — run-cleanup (merge reviewer, 2026-12-07)
Merged `dot/run-cleanup2` @ `c8e1781` into `main` by rebase onto `57d769f` (docs-only base change; the lead's commits kept). Deleted `dot/run-cleanup` and `dot/run-cleanup2`.
- Design as merged: a background sweep (first tick after the listener is bound, then hourly) picks Run worktrees with one DB query under the runner's active lock and `RunManager.gate`: not active, no running Attempt, and failed/interrupted or `updated_at` older than 6 h. Under the locks it only renames top-level `target` / `node_modules` / `dist` to `.polyclave-swept-*`; removal and byte counting happen outside every lock; leftovers are removed; one summary log line per sweep. `schedule` / `schedule_revision` never sweep; they only check free space on the state volume (statvfs / GetDiskFreeSpaceExW, default 20 GB, configurable through the local Run settings route) and refuse with free bytes and threshold; an admission replay of an existing request is not refused.
- Checked by hand: statvfs layout read 509.7 GiB on this machine against `df` 510 GiB; locally the polyclave-core sweep tests and `startup_sweep` passed at the early check.
- Windows took three rounds: the missing `FileTypeExt` import; a product bug where `std::fs::canonicalize` (verbatim prefix) never matched the dunce-canonical worktree parent, so nothing was ever swept on Windows; and the same mismatch inside the new free-space test.
- CI on `c8e1781`: check green on macos-latest and windows-latest, privacy-scan green.
- Why it took ~16 Runs: the design was patched message by message, and the codex Workers kept submitting partial slices because the nested `sandbox-exec` tests cannot run inside their own sandbox, so they could not see a green workspace (now in PLAN-ISSUES, `57d769f`). Once the instructions said "do the whole Run; these tests cannot run here, skip them" and effort was high, each Run finished in one go.

## 2026-12-07 — hub-readonly-tools: the read-only view a Hub needs, on any vendor (`dot/hub-readonly-tools`)

- **Why.** The lead runs on dsh because dsh can use a shell. A Hub on any other vendor gets only the host MCP tools, so it could not see a `dot/` branch, a CI result or a Run diff; the user's agy trial lasted five minutes, and its `get_run_diff` came back refused with no reason.
- **Four read-only tools**, GET only, bounded answers that say when they truncated:
  - `list_branches { prefix }` — branches and their head shas;
  - `branch_commits { branch, base? }` — the compare endpoint: commits with sha, subject and author, plus changed files with their +/- counts; base defaults to the repository's default branch;
  - `read_branch_file { branch, path }` — the contents endpoint: UTF-8 text up to 256 KiB, binary refused, a path outside the repository refused;
  - `branch_ci_runs { branch }` — runs by head sha, their jobs with conclusion and duration, and a bounded excerpt of a failed job's log (the download is followed manually, https only, and sent without the bearer token).
  All of it goes through the existing `GitHubScmClient` (`crates/polyclave-hub/src/scm.rs`) with its own redaction — no second HTTP client, no `gh`, no git cache, nothing written. Owner and name come from the project's configured remote; when GitHub is not connected the tools say exactly that and never fall back to a shell.
- **The tools reach every vendor.** They are listed in `HUB_TOOLS` / `CENTRAL_TOOLS` (`crates/polyclave-hub/src/cli_provider.rs`), which builds each vendor's allow-list, and the list assertion in `bins/polyclaved/src/hub_api/tests.rs` was updated with them.
- **`get_run_diff` no longer refuses without a reason.** `crates/polyclave-core/src/runs.rs` returned one `ConflictError` for a repository mismatch, a missing result or observed SHA and every `review_diff` failure, discarding the underlying error; the error is now carried through and each condition names itself, with a test each. The agy call's own record was gone by the time this was written, which is why the fix is "no refusal without a reason" rather than a reconstruction.
- **The Claude Hub can work.** `--max-turns` went from 8 to a default of 100, overridable with `POLYCLAVE_CLAUDE_HUB_MAX_TURNS` (a bad value logs a line and falls back), and the `claude-cli` profile offers explicit models, `claude-opus-5-5` among them.
- **Acceptance on a non-dsh vendor:** `bins/polyclaved/src/hub_api/tests.rs` drives a Hub turn whose CLI is a fake non-dsh vendor and asserts it reads a `dot/` branch's commits, a file that only that branch has, and a CI job's conclusion.
- Gates: fmt and clippy `-D warnings` clean; `cargo test --locked --workspace` **638 passed, 0 failed** with `POLYCLAVE_TURN_SCOPE` set; privacy scan clean. The live check is the trial lead switch after merge: one Hub turn on a non-dsh vendor confirming it sees branches, CI and Run diffs.

### Merge review — hub-readonly-tools (merge reviewer, 2026-12-07)
Merged `dot/hub-readonly-tools` @ `e8d005f` into `main` by fast-forward (based on `c384b38`; the lead's commits kept). Deleted the branch.
- Task 1: four Hub tools on every vendor (`list_branches`, `branch_commits`, `read_branch_file`, `branch_ci_runs`) through the existing GitHub SCM client: GET only, bounded output with truncation flags, file reads limited to 256 KiB UTF-8 text, the job-log redirect followed by hand (https, no credentials) and downloaded without the bearer token, errors redacted by the client. `get_run_diff` now returns its underlying reason instead of a bare refusal.
- Task 2: the Claude Hub turn limit is 100 by default (`POLYCLAVE_CLAUDE_HUB_MAX_TURNS`, invalid values fall back), and the stock `claude-cli` profile offers `claude-opus-5-5`; a user-customized model list is not overwritten.
- Task 3 (real path): a fake Claude CLI reads the generated MCP config and allow-list and calls the four tools on the real Hub MCP endpoint against a fake GitHub server.
- CI on `e8d005f`: check green on macos-latest and windows-latest, privacy-scan green.
- Follow-up raised by the user: read branches, commits and files from the project's local git first (no network), fall back to GitHub when a branch is not local, and label the source; CI stays on GitHub.
- Not yet checked live: the trial lead switch (one Hub turn on a non-dsh vendor) is the live check.

## Merge review: hub-local-git (2026-12-07)

Merged `lead/hub-local-git` into `main` by rebase, keeping the lead's commits. `cba0fb0` (CI on `lead/**`) was dropped as a duplicate of `main`'s `53977e1`. This was the first job led on Claude Code / Opus (agy Opus quota ran out mid-job), and the first where the lead had no shell, so the merge reviewer moved the job branch to the Run result `polyclave/r6e009621 @ 951d104` after checking it.

- **Design:** as agreed. The four read tools read local git refs first (`refs/heads`, `refs/remotes`), then the Run mirrors (`agent/*`, `bases/*`), then GitHub. Every result carries `source` and, for git refs, `commit_time`. Only objects and refs are read, with no fetch or write. `GIT_*` is cleared, every git argument starts with a sha, and output is capped. Without GitHub, `branch_ci_runs` answers "no CI" and adds the host check for `polyclave/<runId>` at that exact sha.
- **Real path:** `non_dsh_hub_turn_reads_local_branch_without_github` drives a non-dsh Hub turn through the real Hub MCP with no GitHub server at all.
- **One round of fixes:** the review found that the mirror list and the host check compared `runs.repo_cwd` (stored canonical) with the raw caller path. On macOS (`/var` → `/private/var`) and for any project path through a symlink, both came back empty, which failed `local_run_branch_and_mirror_include_exact_host_check` on the host. Fixed in `fix(hub): match runs by the canonical project path` (`scope.root()`).
- **Private-key guard:** `rd268238b` was unreadable through `get_run_diff` because the new code repeated the guard literal. `cdc5cdf` reuses the existing `check_review_diff`, and no added line against `main` contains the literal. The guard still refuses diffs that delete or show it as context (recorded in PLAN-ISSUES).
- **Host gate at `951d104`:** fmt clean; Clippy `-D warnings` clean; `cargo test --locked --workspace --no-fail-fast` 34 suites, 642 passed, 0 failed; privacy scan clean.
- **CI at `951d104`:** privacy scan green; Windows green. macOS failed once on `scm_events_route_to_the_owning_hub_and_wake_it` (the 10 s wake timeout), a test this branch does not touch, which also failed on `main @ 53977e1`. It passed on rerun.
- **Follow-ups:**
  - `scm_events_route_to_the_owning_hub_and_wake_it` is flaky again on macOS CI: it times out waiting for the Hub driver to claim the observation. It needs its own fix job.
  - A mirror path that no longer exists makes the whole read tool fail instead of being skipped; the project-delete job should handle it.
  - The audit items in PLAN-ISSUES: the Hub cannot see Run status or events, has no `resolve_run` tool for a Claude Code lead, Ticket paths cannot be widened, and a no-shell lead cannot move its job branch.
## ci-flake

Cause identified; macOS CI proof is still pending — **not proven fixed**.

Commits:
- `7546588` `fix(hub): preserve wakes and diagnose claim timeouts`
- `681c8b9` `fix(hub): unconfigured test profile triggered never_started unclaim so a kick after a failed claim is retried`
- `03b97e8` `fix(hub): move blocking calls off the async tool path`
- `0f24969` `docs(handoff): update ci-flake root cause and offloaded tool calls`
- `c10b997` `fix(store): tolerate malformed message metadata when requeuing`
- `1cfff28` `test(hub): wait for driver drain in claim_error_preserves_a_concurrent_kick`
- `15a0c34` `test(hub): run the SCM-woken hubs on a working provider`
- `2b9e741` `docs(handoff): rewrite ci-flake report`
- `f77fc4c` `fix(store): fail on malformed metadata and roll back the requeue`
- `dfeb419` `test(hub): prove each SCM-woken hub actually replies`
- `(this commit)` `docs(handoff): finish the ci-flake report`

Mechanism and fixes:
- **Original flake mechanism:** `scm_events_route_to_the_owning_hub_and_wake_it` ran both Hubs on `test_hub`'s unconfigured `api` profile. Each Hub claimed the observation (`turn_id` set) -> `ApiHubProvider::from_registered` returned `Error::Profile` -> `never_started` -> `end_without_reply` requeued the observation (`turn_id` back to `NULL`) -> `Hub::drain` paused (returned `false`) and nothing claimed it again. The test passed only if its polling caught the short window between claim and requeue; `hub-a` is checked first and usually caught it, `hub-b` later and often missed it — matching `"hub-b was not woken"` on slower macOS runners.
- **Claim retry & `never_started` requeue:** `Hub::kick` and `Hub::drain` preserve concurrent kicks across `Store::hub_claim` errors and log the session and error kind; the SCM wake timeout diagnostics print messages, turns, and driver registration. After `claim_fault` triggered a retry, `Hub::process` hit the same `ApiHubProvider::from_registered` -> `Error::Profile` -> `never_started` -> `Hub::finish_error` -> `Store::hub_end_without_reply` path, where `end_without_reply` in `crates/polyclave-store/src/hub.rs` also requeued the `hub_error` row. `end_without_reply` now excludes `hub_error` rows on `never_started` / `dispatch_closed` and guards `json_extract(metadata_json, '$.kind')` with `metadata_json IS NOT NULL AND json_valid(metadata_json)` via `CASE`. `Hub` adds a `#[cfg(test)]` `set_test_provider` seam so `claim_error_preserves_a_concurrent_kick` and `scm_events_route_to_the_owning_hub_and_wake_it` run on `StaticHubProvider`. `claim_error_preserves_a_concurrent_kick` arms `hub.lifecycle.drained.notified()` before releasing the fault barrier, waits within 10 s, and asserts both `turn_id.is_some()` and driver unregistration from `hub.lifecycle.sessions`. `scm_events_route_to_the_owning_hub_and_wake_it` also waits within the same 10 s deadline (without sleeps) until each owning Hub has an `agent` `"ok"` reply and asserts it.
- **Safety:** `hub::row()` is strict; a malformed `metadata_json` on a turn's input makes `hub_end_without_reply` fail and roll back the transaction, so no input is half-requeued or silently reclassified.
- **Async tool path offloading (`bins/polyclaved/src/hub_api/tools.rs`, line numbers at `7546588`):**
  - `"list_branches" | "branch_commits" | "read_branch_file" | "branch_ci_runs"` moved into `blocking` via `Hub::read_local_branch_data`: `RepoScope::from_registered` (`:69`), `polyclave_hub::local_git::read` (`:72` and `:159`), `Store::read` (`:89` and `:177`), `polyclave_hub::local_git::read_mirror` (`:98`), and `origin_snapshot` (`:140`).
  - `"start_council"` moved into its `blocking` closure via `validate_caller_repo_scope`: `RepoScope::from_registered` (`:204`) and `scope.matches_requested` (`:210`).
  - `"run_pr_gate"` moved into its `blocking` closure via `validate_caller_repo_scope` and `Hub::prepare_pr_gate_run`: `RepoScope::from_registered` (`:266`) and `scope.matches_requested` (`:272`).

Tests:
- Host results at `2b9e741`: **645 passed, 0 failed**; both hub tests (`claim_error_preserves_a_concurrent_kick` and `scm_events_route_to_the_owning_hub_and_wake_it`) passed 8/8 on repeat. Final-head host results (`f77fc4c..HEAD`) are pending with the merge reviewer.
- Sandbox results (at `dfeb419`, final code head):
  - `cargo fmt --all -- --check`: passed.
  - `cargo clippy --locked --offline --workspace --all-targets -- -D warnings`: passed.
  - `cargo test --locked --offline -p polyclave-store`: 13 unit + 63 integration passed, 0 failed (includes `hub::turn_end_tests::never_started_requeues_inputs_but_keeps_hub_error_attached_to_turn` and `hub::turn_end_tests::never_started_with_malformed_metadata_fails_without_partial_requeue`).
  - Skipped in sandbox: `test_hub` runtime tests (`claim_error_preserves_a_concurrent_kick`, `scm_events_route_to_the_owning_hub_and_wake_it`, blocked by `"boot identity unavailable"`), nested `sandbox-exec` adapter tests, and loopback-bind tests.
- Authorizations:
  - Installing `StaticHubProvider` in `scm_events_route_to_the_owning_hub_and_wake_it` (`bins/polyclaved/src/hub_api/tests.rs`) before `poll_once` and accepting the `agent` `"ok"` reply alongside the `host` observation: authorized by the merge reviewer (`ci-flake`, 2026-12-07).
  - Waiting for and asserting each owning Hub's `agent` `"ok"` reply in `scm_events_route_to_the_owning_hub_and_wake_it`: authorized by the merge reviewer (review `rcc9f19d2` finding 3).
  - Keeping `hub::row()` strict so malformed `metadata_json` makes `hub_end_without_reply` fail and roll back: authorized by the merge reviewer (strict-metadata rollback decision, 2026-12-07).

Hand check: none.

Issues:
- Commit `7546588` has no `Co-authored-by` trailer; history is not rewritten.
- Commits `681c8b9`, `03b97e8`, `0f24969`, `c10b997`, `1cfff28`, `15a0c34`, `2b9e741`, `f77fc4c`, `dfeb419`, and the final handoff commit note Gemini in the commit body rather than a trailer (decision 38).

Cleanup: none (no host, fake CLI, or browser was started).

Privacy scan: `privacy-scan: clean (2a4668e..HEAD)` (run against `2a4668e`, the pre-`ci-flake` base, because `origin/main` is not present in the isolated worktree).

Not done:
- Pre-existing bare `json_extract` on message metadata in `Hub::finish_error` (`bins/polyclaved/src/hub_api.rs`) and in `hub_local_usage` (`crates/polyclave-store/src/hub.rs`), from `4ee7a72`, not this job; listed for the audit.
- Only the store unit test covers `c10b997`; no end-to-end `never_started` test.
- A corrupt-metadata row blocks its turn's requeue until the row is repaired.
- One `eprintln!` per claim error with no rate limit; acceptable because retries only happen when kicked.
- Final-head host workspace verification (`f77fc4c..HEAD`) and macOS CI proof remain pending — the flake is **not proven fixed**.

### Merge review: ci-flake (merge reviewer, 2026-12-07)

Merged `lead/ci-flake @ 9554faf` into `main` by fast-forward (11 commits, `7546588..9554faf`). Reviewer Runs: `rfbef88d3` and `rcc9f19d2`, both APPROVE WITH NITS; their must-fix items are in `1cfff28`, `c10b997`, `f77fc4c`, `dfeb419` and the report.

- Host gate at `9554faf`: fmt ok, Clippy `-D warnings` ok, `cargo test --locked --workspace --no-fail-fast` 34 suites 645 passed 0 failed; `claim_error_preserves_a_concurrent_kick` and `scm_events_route_to_the_owning_hub_and_wake_it` 10/10 on repeat; privacy scan clean.
- CI at `9554faf`: Rust checks macOS and Windows success, privacy-scan success. This is the first macOS pass with the root cause removed; one green run does not prove the flake gone, so keep watching that test on `main`.
- Root cause accepted: the SCM test ran its Hubs on the unconfigured `api` profile, so each claim ended `never_started`, the observation was requeued and the driver paused; a late check of hub-b missed the window. Separately, `end_without_reply` requeued the `hub_error` row itself; fixed and tested.
- Nit, not blocking: in `never_started_with_malformed_metadata_fails_without_partial_requeue`, the error assertion `contains("not-json") || !is_empty()` is always true; the rollback assertions carry the test.
- Audit list additions: review-only Runs cannot submit a result (`submit_result` needs a commit), and the lead has no tool to read a Run's report; both forced the merge reviewer to relay verdicts by hand.

### Merge review: gate-pipeline work list (merge reviewer, 2026-12-07)

Merged `polyclave/r501d6234 @ 133c2e9` into `main` by fast-forward (`473f6d8`, `133c2e9`; docs only: the gate-pipeline work list, `NEXT.md`, `scripts/lead/README.md`). No review Run: a docs-only job is exempt from the one-review-per-job rule; the merge reviewer read the diff. The work list keeps the old Tasks and splits them into jobs A `gate-review`, B `gate-local`, C `gate-cleanup`, each with a real-path acceptance step; A2 closes the two gaps from ci-flake (review-only Runs cannot submit; the lead cannot read a Run's report). Nit: the `NEXT.md` Models heading still names 2026-12-02/04; the lead fixes it in its next docs commit. Old `lead/gate-pipeline @ f312d5a` deleted (its only content, the work list, is replaced).

## gate-review (gate-pipeline job A)

Commits (lead/gate-review, built by the merge reviewer from main @ afa7292):
bc9df68 docs: where the pr gate stops short of the job's flow (Task A1, Run r559c55ef)
0cc1ef2 Task A1 companion docs commit (Run r559c55ef; includes the NEXT.md model-heading fix "Models (user, 2026-12-02, 2026-12-04 and 2026-12-07)")
7469076 feat(hub): let review-only runs submit reports and expose run reports (Task A2, Run r02513de1, folded with 0317702 fix(hub): review-only report fixes from host check, Run ra16caff5; both messages and Run ids kept)
f74a0b0 feat(hub): a review must show its callers and its frequency (Task A3, Run r8caffe82)
4208de5 fix(hub): gate-review findings from host check and job review (Run r98245e15)

Tests: head 4208de5; tree equals e6f8e95 plus A1's docs. Host: fmt ok, Clippy ok, workspace 34 suites 665 passed 0 failed. Native CI on lead/gate-review: running at the time of this report; result not seen by the lead (merge reviewer: green, see verdict). Real-path acceptance: review_only_run_dispatches_submits_report_and_hub_reads_via_get_run (a review-only Run dispatched through the Hub, report with no commit, read back with get_run, including missing_sections / valid_review) and gate_with_host_reviewer_enforces_sections_and_passes_work_list (host rejects an approval without ## Callers, revise Worker commits, complete second review approves, AwaitingHumanApproval, revise_rounds 1). Both passed 5/5 on the host.
Changed existing tests, each authorized by the merge reviewer on 2026-12-07 (A3 option A): `work_list: None` added to struct literals that stopped compiling (RunPrGateRequest, ReviewWorktreeRequest, PrGateRunInputs); mock reviewer pass texts ("LGTM", "ok", "Clean diff", "Looks clean") replaced with three-section reports; the fake agy script in agy_reviewer_uses_acp_bridge_with_deny_all_and_clears_mcp_config restructured to print a Rust-built MSG_LINE, which the merge reviewer accepted as part of the same pass-text change; the one exact "done and verified" notice assertion in done_gate_offer_is_idempotent_and_disabled_by_default updated to the new wording. A2 fix: get_run removed again from readonly_branch_tools_explain_unconfigured_github (reverting an unauthorized A2 edit). The fix Run changed only this job's own new tests (items 0, 9 and 13 of the review).
Review: the dsh deepseek-flash review Run r75e321ae gave APPROVE WITH NITS (5 should-fix, 10 nits), with all three required sections. It could not submit its report because the running host predates A2; the merge reviewer relayed it. Must-fix items 0, 1, 2, 3, 4, 7, 9, 12 and 13 are fixed in 4208de5; item 11 is unconfirmed (see Not done).
Hand check: none; no UI change.
Issues: PLAN-ISSUES "[detail, open] 2026-12-07 gate-review Task A1 — where the PR gate stops short…" is resolved by the merge reviewer (option 2: one gate per job branch lead/<job>; the gate refuses a job over the 24-chunk diff limit instead of reviewing part of it) but is still headed [detail, open]; the merge reviewer will mark it resolved in the verdict commit. "[detail, resolved] 2026-12-07 gate-review Task A3 — enforcing the three review sections conflicts with existing gate tests" is added with the decision. The A1 and A3 items conflicted at the end of PLAN-ISSUES.md; both were kept, A1 first. A2's original commit 65dfb41 added secret-shaped test literals and 0317702 removed them; because the privacy scan checks the added lines of every commit, the two were folded into 7469076 before push. The get_run_diff guard refused Run ra16caff5's diff for the same reason (the literals were in its removed lines).
Cleanup: the lead started no processes; all tests and builds ran in Worker sandboxes or on the host.
Privacy scan: clean on every commit (merge reviewer, before push).
Not done: (a) item 11 of the review, running get_run through blocking(..) on the async tool path: the fix commit changes only the get_run description line in tools.rs, and its concurrency test (join with yield_now) would pass either way; please check whether get_run already ran through blocking. (b) Left for later jobs: 5 auto-opened gates carry no work list (job B: the job-branch gate carries it); 6 resend with a different report on a sha receipt; 8 review-only verdict copies classify_run; 10 end_reason of a still-running Attempt; the other dsh nits. (c) Until this merges and the host restarts, dispatch_task has no review_only parameter and the lead has no get_run tool, so review verdicts still have to be relayed. (d) Job B must rewrite B1/B2 as job-branch gate changes on top of LocalOnly and add the 24-chunk refusal, in the same docs commit that marks the A1 item resolved.

### Merge review: gate-review (merge reviewer, 2026-12-07)

Merged `lead/gate-review @ 4208de5` into `main` by fast-forward (5 commits on `afa7292`). The lead's report above is appended verbatim from its ready message (no Ticket budget was left for a docs Run).

- Host gate at `e6f8e95` (tree of `4208de5` minus A1's docs): fmt ok, Clippy `-D warnings` ok, workspace 34 suites 665 passed 0 failed; the two real-path tests and `get_run_refuses_missing_run_id_and_other_project_runs` 5/5 on repeat.
- CI at `4208de5`: Rust checks macOS and Windows success, privacy-scan success.
- Review: dsh `r75e321ae` APPROVE WITH NITS; its report had all three new sections and diagnosed the failing gate test correctly. Must-fix items done except 11.
- Item 11 confirmed not done: `get_run` still runs `scope.get_run(..)` directly in `tools.rs` instead of `blocking(..)`. Accepted as not blocking (lead-only tool, a few SQLite reads); carried to job B.
- History: `65dfb41` and `0317702` were folded into `7469076` before the first push, so no published commit adds the secret-shaped test literals. Both commit messages and Run ids are kept. This is the one deviation from keeping the lead's commits as they are.
- PLAN-ISSUES: the A1 item is marked resolved below (option 2).
- Branches deleted: `lead/gate-review` (local and remote), `polyclave/r559c55ef`, `polyclave/r02513de1`, `polyclave/ra16caff5`, `polyclave/r8caffe82`, `polyclave/r98245e15`. Daemon restarted on the merge, so `dispatch_task review_only` and `get_run` are live for the lead.

## gate-local (gate-pipeline job B)

Commits (lead/gate-local, built by the merge reviewer from main @ a5725d3):
3277510 docs: job b gates the job branch on top of local_only (Run r4a356378)
835bc36 feat(hub): the gate runs the checks and waits for a human (B1, Run rff72f791)
1cf47a6 feat(hub): support local_only gates without github (B2, Run r69d56c23)
68e6cf5 fix(hub): job-branch gate base, shared check caches and restart (Run re339fc6c)
1f0fb03 fix(hub): review report follow-ups from gate-review (B3, Run r2501abed)
4aaa94e refactor(hub): move the pr_gate tests into their own file (pure move, Run ra2854897)
cc221c3 fix(hub): resume job-branch checks without a reviewer and match the ci check list (Run ra2854897)
53d16e2 fix(hub): job-branch ownership, bounded check output and checks off by default (Run r400b7db6; 44b25b8 and d408be8 folded, d408be8's message kept)
6ee54e2 fix(hub): respect worktree autocrlf and make linked-worktree approve deterministic on windows (Run rb8687028, cherry-pick of 6a7c56d)
b90b6ca test(core): pin line endings in the mirror merge fixtures (Run r5a183b7f, cherry-pick of 353982e)

Tests: head b90b6ca. Host: fmt ok, Clippy ok, cargo test 35 suites 708 passed 0 failed, privacy scan clean. Native CI on b90b6ca: Rust checks macOS and Windows success, privacy-scan success (merge reviewer). Real-path acceptance: job-branch gates through execute_admitted_pr_gate on scratch repositories (whole-range review with work list, 24-chunk refusal, third-round escalation, checks recorded and named on failure, awaiting_human_approval, never pushes under SingleAccount); local_only approval through the real approve route fast-forwards main (shared and linked worktree, clean and dirty, moved main, second approval); restart during AwaitingChecks; ownership at admission, resume and approval; global autocrlf=true linked-worktree merge (mirror::tests::merge_local_job_branch_respects_global_autocrlf_in_linked_worktree).
Existing tests (present on a5725d3): none removed or weakened. Only edits: neutral struct-literal defaults needed to compile (`check_runner: None`, `kind: PrGateKind::PerRun`, `repo_cwd: None`, `job_branch: None`). The five option-A tests are unchanged apart from those fields; pr_gate_refuses_a_caller_that_tries_to_widen_the_reviewed_scope passes unchanged. This job's own new tests were changed only as authorized: temp paths canonicalized for macOS; fixtures turn on the host-checks setting where checks are expected; requests that passed `base_branch` removed; fixture repos pin core.autocrlf=false and core.eol=lf; the linked-worktree approve assertions print the response body. Test modules split to keep every file under 400 KB (pr_gate/tests.rs pure move; new Hub tests in hub_api/job_branch_tests.rs).
What the job delivers: a job-branch gate is its own kind (PrGateKind::JobBranch) chosen at admission. It reviews the whole main..lead/<job> range with the work list, refuses over 24 chunks before any review, runs review and fix rounds first (MAX_REVISE_ROUNDS 2, the third escalates), advances lead/<job> only by fast-forward, and never pushes, opens a PR or auto-merges, under any SCM policy. Every commit in the range must be a verified result of the Ticket's Runs or one of the gate's own fix commits, checked at admission, resume, each fix round and before the merge. The caller never supplies the base. Host checks match CI (drift test parses multi-line run blocks), run in a disposable worktree with an environment allowlist, a shared per-project CARGO_TARGET_DIR under the Polyclave cache (counted by the sweep and the 20 GB guard), node_modules only when package-lock.json is identical, and output bounded while running. A failing check keeps AwaitingChecks with the command named and can be retried on the same gate. Host checks are OFF by default ("host checks not run: sandboxing not yet available"); the per-project ledger setting is offered by no Worker, Hub or lead tool. Approving a local_only job-branch gate fast-forwards main locally (`git merge --ff-only` in a clean checked-out worktree, shared or linked, honouring the worktree's own core.autocrlf/core.eol; otherwise compare-and-swap update-ref); dirty, non-fast-forward or moved main is refused; a second approval is a no-op; GitHub-mode job-branch approval is refused. Restart recovery runs without GitHub credentials; AwaitingChecks resumes without a reviewer; a running check reruns from scratch; reviews are never recorded twice. Per-Run gates unchanged (option A). B3: submit_result refuses a same-sha resend with a different report; review-only and commit Runs share one classifier; get_run's end_reason is null while running; get_run already ran inside blocking(..) and has a test that fails if it does not; the read hooks are #[cfg(test)] only.
Review: codex gpt-6.1-terra Run r5a19b034 (review-only, valid_review true): VERDICT: REQUEST CHANGES. Findings 1 (foreign commits accepted as owned, blocker), 3 (unbounded output), 4 (check failure went to Failed) and 5 (drift parser) fixed in 53d16e2. Finding 2 (checks run Worker-written code without an OS sandbox, blocker) is deferred by the merge reviewer's decision (option a) to gate-sandbox, with host checks off by default until then. The Windows fixes (6ee54e2, b90b6ca) came after the review and were checked by the merge reviewer only, by decision (no further review Run for this job). Reviewer history (user decisions, 2026-12-07): dsh deepseek-flash, then codex gpt-6.1-terra (this job), then claude claude-sonnet-5-5 effort medium from gate-sandbox on (codex gpt-6.2-sol was chosen but never ran: quota). The Ticket's acceptance line still says "dsh"; superseded by those decisions.
Windows: the merge reviewer accepted that 6ee54e2 reads only core.autocrlf and core.eol, restricted to known values, from the user's effective git config for status and merge --ff-only in the user's worktree (`git config --get` runs no hooks or filters; every other git call stays isolated). Without it, a real Windows checkout with autocrlf=true was refused as dirty.
Hand check: none; no UI change (proto.ts regenerated; protocol check passes).
Issues: PLAN-ISSUES resolved: "[detail, resolved] 2026-12-07 gate-local Task B1 — review-before-push conflicts with four existing pr_gate tests" (option A). Opened: "[detail, open] 2026-12-07 gate-local review finding 2 — host checks run Worker-written code without an OS sandbox" (next job gate-sandbox). Audit list additions: per-Run PR gates still push before review (retire or move to the job-branch order); job-branch host checks are off by default until gate-sandbox lands.
Cleanup: the lead started no processes; all tests ran in Worker sandboxes or on the host.
Privacy scan: clean (merge reviewer, on every rebuild).
Not done: (a) gate-sandbox (next job): run host checks under the worker-sandbox profile (network denied, home and credential stores unreadable, only the worktree and check cache writable) with a real-path socket and credential test run on the host; also start_pr_gate_locked's resume path must check that the Ticket and project match and refuse a mismatched resume_gate_id instead of falling through to admit_pr_gate. (b) GitHub push and PR for job-branch gates: later job. (c) Retire per-Run gates or move them to the job-branch order: later job. (d) Docs: record the reviewer (claude claude-sonnet-5-5, effort medium) in NEXT.md and scripts/lead/README.md: docs-only Ticket after this merge.

### Merge review: gate-local (merge reviewer, 2026-12-08)

Verdict: merged. main fast-forwarded a5725d3 → b90b6ca; the lead's commits are kept as built.
- Host gate on b90b6ca: fmt ok, Clippy ok, cargo test 35 suites 708 passed 0 failed, privacy scan clean. Native CI on b90b6ca: Rust checks macOS and Windows success, privacy-scan success. The first two builds failed on Windows only (53d16e2: the linked-worktree approve got 409 because isolated git ignored the global autocrlf=true; 6ee54e2: the mirror fixture that hadn't pinned its line endings). Both were fixed on the branch, with no force-push.
- Existing tests: I checked function bodies against a5725d3. The only changes are added struct fields and formatting. The new tests' edits are the authorized ones listed in the report.
- Accepted: 6ee54e2 reads only core.autocrlf and core.eol, limited to known values, from the user's effective config.
- Accepted: host checks are off by default until gate-sandbox. Review finding 2 is deferred there.
- Correction to the gate-review verdict above: item 11 was done. `Hub::call_tool` already runs `get_run` inside `blocking(..)`. My earlier note was wrong.
- Carried to gate-sandbox: start_pr_gate_locked's resume path must check that the Ticket and project match, and refuse a mismatched resume_gate_id instead of falling through to admit_pr_gate.
- Reviewer from gate-sandbox on: claude claude-sonnet-5-5, effort medium (user decision, 2026-12-08; codex out of quota).

## reviewer-claude (docs-only)

Commit: 0f63fd0 docs: reviewer is claude sonnet from gate-sandbox on (Run r75353250). Docs-only job, so no review Run.

### Merge review: reviewer-claude (merge reviewer, 2026-12-08)

Verdict: merged, fast-forward be2cc20 → 0f63fd0. NEXT.md and scripts/lead/README.md now name claude claude-sonnet-5-5, effort medium, as the Reviewer, with the history line. Two nits, to be fixed with the next docs edit; neither blocks:
- The new lines are dated "user, 2026-12-07", but the Sonnet decision was made on 2026-12-08 (UTC).
- The docs list four required sections, `## Findings` included, and say the host flags missing ones. The host's check (`pr_gate.rs`) requires only `## Callers`, `## Safety constraints` and `## Frequency claims`. Asking Reviewers for Findings is fine, but the host won't flag it if it is missing.

## gate-sandbox (gate-pipeline job B2)

Lead report (ready line, 2026-12-08, for a192de1):

ready for merge review: lead/gate-sandbox @ a192de1 (from `polyclave/rf381bfcc`; the Run ended `needs_review`, so the commits are at mirror `agent/rf381bfcc/a1` if the branch isn't fetched). Review: claude claude-sonnet-5-5 medium `r86f71994`, **VERDICT: APPROVE WITH NITS** (`valid_review` true), covering `main..b575486`. As you decided, there's no third review: you verify the final fix range `b575486..a192de1` on the host.

## Job report: gate-sandbox

**Goal (Tickets `tfa687a68` and `t7ee8c0e4`):**
- Job-branch host checks run under the shared Worker-sandbox Seatbelt profile, with no network (loopback included), the real home, credential stores and state_dir unreadable, and toolchains read-only. Only the worktree, the shared cargo target dir and a per-check scratch HOME/TMPDIR are writable.
- The resume path in `start_pr_gate_locked` is hardened.
- The host-checks default is decided: on where a sandbox probe succeeds, off with a recorded reason elsewhere.

**Commits (`main..a192de1`, 13):**

| sha | message |
|---|---|
| 268de2e | docs: gate-sandbox job and reviewer line fixes |
| 7166560 | feat(hub): run host checks in the worker sandbox (S1) |
| 03c83d2 | fix(hub): a gate resume must match its ticket and project (S2) |
| 0ffded6 | fix(hub): keep the configured cargo target dir outside the seatbelt rules (S3) |
| abc6543 | feat(hub): default-on sandboxed host checks with per-project prerequisites (S3) |
| 339b4cf | fix(hub): a branch that removes a check prerequisite fails the check |
| 037745a | fix(hub): host checks run only where the sandbox probe succeeds |
| 41a14d5 | feat(hub): record skipped host checks as skipped, not passed |
| dad3657 | fix(hub): label only sandbox-specific failures as sandbox denials |
| b575486 | chore(hub): gate-sandbox review nits |
| 6982204 | fix(hub): fail a check when its prerequisite cannot be verified at base |
| 76c30c4 | fix(store): do not cache a transient sandbox probe failure |
| e2fc639 | chore(hub): drop or mark host-check compatibility shims |
| d5fb6b1 | docs: record item C migration test conflict in PLAN-ISSUES.md |
| a192de1 | style(hub): format Item A pr_gate test |

(That's 15 rows; the 13 counts the 13 non-docs/format commits after the docs commit... — no. Correction: the range has **15** commits.)

**What changed for users and operators:**
- **Where checks run:** on macOS, job-branch gates run the reduced CI set in the sandbox by default: fmt, clippy, the proto drift check, typecheck, build and the privacy scan. `cargo test` and `npm run test:browser` are recorded as skipped ("left to the host gate and CI").
- **Prerequisites:** each check runs only if its prerequisite exists (`Cargo.toml`, the UI package, `scripts/privacy-scan.sh`).
  - Missing at both base and head: the check is skipped, with the reason.
  - Present at base but gone at head: the check fails with "prerequisite removed by this branch".
  - Base can't be verified: the check fails with "could not verify prerequisite at base".
  - Nothing applies: the gate records "host checks not run: no matching checks for this project" and goes on to approval.
- **Probe:** a `sandbox-exec` probe gates everything. Only a definitive result is cached. A failed probe, or a non-macOS host, records "host checks not run: no sandbox on this platform", and an explicit opt-out records "host checks not run: disabled for this project".
- **Skipped flag:** skipped checks have a real `skipped` flag in the store (idempotent column add), in the API data (`proto.ts` regenerated) and in the UI. Approval and restart recovery read that flag.
- **Sandbox-denied label:** only sandbox-specific signals are labelled "sandbox denied". This affects the status text only, never pass or fail.
- **Resume refusals:** a resume is refused for an unknown gate, a per-Run gate, the wrong repo or Ticket, a gate not in AwaitingChecks, a head or branch mismatch, or a gate that is already running. It never falls through to admit.

**Existing tests changed (all authorized):**
- S1: tests that assert checks ran are gated with `cfg(target_os="macos")` (bodies unchanged), plus non-macOS counterparts. Three fixtures' counter files moved to the cache dir.
- S3: `job_branch_gate_host_checks_off_by_default_and_enabled_when_opted_in` and `job_branch_host_checks_default_off_allows_local_approval_and_setting_hidden_from_tools` got an explicit opt-out plus the new status_detail string. `ci_aligned_host_checks_match_github_workflows` was rewritten per decision (b).
- Fix round 1: the store test `job_branch_gate_enforces_single_active_per_job_branch_and_records_checks` gained the new field and one assertion. The workflow test uses the replacement helpers. The real-path test got a comment.
- Fix round 2: none (shims kept, with doc comments).

**Reviews:**
- `rd0114b4d`: request changes. `valid_review` was false because I specified the wrong verdict words.
- `r86f71994`: APPROVE WITH NITS. Nits 1, 2 and 6 are fixed in `6982204`, `76c30c4` and `e2fc639`. Nit 4 is dropped by your decision: no legacy rows exist. Nits 3, 5 and 7 are accepted and noted under Job C, along with the scratch-dir sweep (Task C3).

**Host results so far (yours):**
- `abc6543`: 716 passed, 0 failed; the sandbox real-path test passes.
- Reduced ci_aligned set on the real Polyclave repo under Seatbelt, offline: all pass, with the 2 CI-only checks skipped.
- `b575486`: fmt, clippy, 725 passed with 0 failed, proto clean, tsc and build OK, privacy clean.

**Host must run on a192de1:**
- the full `cargo test --locked --workspace` on macOS;
- the new `base_prerequisite_lookup_errors_fail_closed_while_missing_path_at_valid_base_skips` and `transient_sandbox_probe_failure_is_not_cached_while_definitive_results_are`;
- every `sandbox-exec` and loopback test, including `job_branch_host_checks_sandbox_denies_network_and_credentials_and_allows_cache_write` and `ci_aligned_prerequisite_rule_skips_missing_prerequisites_and_ci_only_checks`;
- the 6 polyclaved job_branch tests the Worker couldn't run;
- the privacy scan, and Windows CI for the non-macOS paths.

**Hand check (browser, 1440 and 375 px):**
1. **Where:** right inspector → **Review** tab → **PR Gates** subtab (`data-review-view="pr_gates"`). Pick the job-branch gate in the picker (`pr-gate-picker`). Below the gate card is the **Host checks** box (`section.diff-well[data-host-checks=<head>]`).
2. **Skipped row:** a skipped row is `div.diff-row[data-check-skipped="true"]`, with a neutral grey pill (`data-tone="archive"`) labelled `skipped` / `已跳过`, then `command — skipped: …`. Passed rows use `done` and failed rows use `fail`.
3. **Which gate to use:** any macOS job-branch gate whose checks ran has two skipped rows: `cargo test --locked --workspace` and `npm run test:browser`. The gate on `lead/gate-sandbox` itself works.
4. **Gates without the box:** gates where no checks ran show no Host checks box, only the status_detail line. That covers "no matching checks", "no sandbox on this platform" and an explicit opt-out.
5. **Layout at 375 px:** check that the long `command — output` text wraps and the pill keeps its width.

**Not done or deferred:**
- Job C items: scratch-dir sweep, moving the probe into `polyclave-os` and warming it at daemon start, a structural denial signal, listing every removed prerequisite.
- The `[detail, open]` PLAN-ISSUES item from `d5fb6b1`, which you'll resolve in the merge commit.

**Budget:** `t7ee8c0e4` used 4 of 4 Runs. `tfa687a68` used 8 of 9, and the last one stays unused. Please close both after the merge. Next is gate-cleanup (job C).


Lead update (ready line for 00f5d3e):

ready for merge review: lead/gate-sandbox @ 00f5d3e (`polyclave/r8368b0a0`, one commit on top of `a192de1`)

The fix commit is `00f5d3e` `fix(hub): gate-sandbox compiles clean on windows`. It's a small cfg-only fix, which you said you'd verify on the host instead of with a separate review, so no review Run is attached. As before, I didn't open the per-Run PR gate the host suggested.

**What changed:**
1. `check_command_allowed_env` (pr_gate.rs:1156) and `is_missing_browser_error` (:1341) now have `#[cfg(target_os = "macos")]`. Their only callers are macOS-only (`prepare_macos_sandboxed_command`, and the macOS branch of `run_check_inner`).
2. In `run_check_inner`, the non-macOS branch (~1758–1774) no longer ends in `return …;`. `Ok(HostCheckOutcome { … })` is now the final expression, with the same value as before.
3. The test fixture field `JobScratchFixture::c1_sha` and its two initializers (tests.rs:5618, :8055) are gated with `cfg(target_os = "macos")`; its only reader (:5751) is macOS-only.
   - `c1_clone` (:5577) is cfg-split: `.clone()` on macOS, a move elsewhere, so clippy doesn't flag a redundant clone on Windows.
   - `setup_job_branch_scratch` still adds the c1 commit to the test `runs` table on every platform.
   - No assertion was touched.
4. The Worker went through every cfg-gated item in `pr_gate.rs`, `pr_gate/tests.rs` and the probe code in `stage2.rs`. Nothing else needed fixing.
   - It left `RealHostCheckRunner::home_dir` and `with_home_dir` (`#[cfg(test)]`) alone: `home_dir` is read under `cfg(test)` on every platform, and `with_home_dir` is `pub`.
   - The probe helpers are `cfg(any(macos, test))` and are used by `stage2` tests on all platforms.

**Verification:**
- **Worker, on macOS:** fmt passed, workspace clippy passed, store tests 24 + 63 passed, and the privacy scan is clean. polyclave-hub: 154 passed, 64 failed in the sandbox, all of them loopback-bind or nested `sandbox-exec` tests, as before.
- **Not verified:** `--target x86_64-pc-windows-msvc` clippy couldn't build `ring` / `libsqlite3-sys` without the Windows C SDK headers.

**Host must run:**
- Windows CI: `cargo clippy --locked --workspace --all-targets -- -D warnings`, plus tests.
- The macOS full suite.

**Risk:** clippy only reported polyclave-hub before it stopped. The crates that depend on it (polyclaved, including `hub_api/job_branch_tests.rs` with its `cfg(target_os="macos")` tests and non-macOS counterparts) may have Windows-only warnings that haven't shown up yet. The Worker only reasoned through `pr_gate.rs`, `pr_gate/tests.rs` and `stage2.rs`. If Windows clippy is red again on polyclaved, we'll need another Worker Run.

**Budget:** `tfa687a68` has used all 9 Runs and `t7ee8c0e4` all 4. Another round needs a new Ticket and your go-ahead in that message.

**Cleanup at merge:** please resolve `rf381bfcc` (still `needs_review`; its commits are in this branch), resolve its `[detail, open]` PLAN-ISSUES item (`d5fb6b1`) as you planned, and close both Tickets. After that, gate-cleanup (job C) is next.


### Merge review: gate-sandbox (merge reviewer, 2026-12-08)

Verdict: merged. main fast-forwarded be215c5 → 00f5d3e; the lead's 16 commits are kept as built.
- Host gate on 00f5d3e: fmt ok, Clippy ok, cargo test 35 suites 727 passed 0 failed, privacy scan clean. Native CI on 00f5d3e: Rust checks macOS and Windows success, privacy-scan success. a192de1 had failed Windows Clippy only, on dead macOS-only code; 00f5d3e fixed it.
- Real path on the host: `RealHostCheckRunner::ci_aligned()` was run through `run_check_in_context` under the Seatbelt profile on a fresh worktree of this repo (abc6543), with a cold cache. fmt, Clippy, the proto drift test, git diff of proto.ts, typecheck, build and the privacy scan pass. `cargo test` and `test:browser` are recorded as skipped and left to the host gate and CI. The nested-sandbox real-path test (network and credentials denied, cache writable) passes on the host.
- Browser hand check (1440 and 375 px), on a scratch daemon built from this head with a seeded job-branch gate: Review → PR Gates → Host checks shows passed, failed and skipped rows. Skipped rows carry `data-check-skipped="true"` and a grey `archive` pill labelled "skipped". At 375 px the text wraps, nothing overflows and the pills keep their width. The scratch daemon and its data were removed afterwards.
- Reviews: claude claude-sonnet-5-5 medium, review-only. rd0114b4d returned REQUEST CHANGES (1 major, 3 minor, 5 nits). Its fixes are b575486 and the commits up to it; finding 7 was deferred to gate-cleanup. r86f71994 then returned APPROVE WITH NITS. Fixes from that round:
  - fixed: 1 (fail closed when the base can't be verified), 2 (don't cache a transient probe failure) and 6;
  - accepted: 3, 5 and 7, with notes under Job C;
  - dropped: 4 (backfill), because no legacy rows exist.

  The last two fix Runs (rf381bfcc, r8368b0a0) were checked by the merge reviewer only, by decision.
- Test edits: these were authorized by the merge reviewer's detail decisions in PLAN-ISSUES. 14 tests are gated to macOS (cfg only). The three counter-file tests moved their files into the check cache. Four tests were adjusted for default-on, and the drift test was rewritten for the sandboxed subset. All of these were checked against the diff.
- PLAN-ISSUES resolved here: gate-local review finding 2, and gate-sandbox item C.

## Verdict: codex-tier docs (r709b1502, 67d7b08) — merge reviewer, 2026-12-08

Docs-only (NEXT.md, scripts/lead/README.md, new plan `2026-12-08-codex-service-tier.md`), so no review Run. Diff read: Workers move to `codex` `gpt-6.1-terra` (medium, high for hard items) with the agy history kept; the Reviewer text now says "codex Workers"; step 5 gets the missing review-checklist sentence. The codex-tier work list matches the agreed design (host setting, default unset, hidden from tools, allowed values cited, no `config.toml` copy). Privacy scan clean. Fast-forwarded to main. Note for T1: the user said the priority tier is free until 2026-01-01.

## gate-cleanup — lead ready line (e74d143)

ready for merge review: lead/gate-cleanup @ e74d143 (Ticket `t3ec0e66b`; please open the job-branch gate on that head). Review: claude `claude-sonnet-5-5` medium, Run `raf705413` on `main..e74d143` (all 7 commits), **VERDICT: APPROVE WITH NITS**, `valid_review` true.

## Job report: gate-cleanup (job C)

**Goal:** after a confirmed merge, delete only the Run refs whose work is already in main. Prune `refs/bases`. Sweep leftover host-check scratch directories. Two small gate-sandbox follow-ups.

**Commits (`main..e74d143`):**

| sha | message | Run |
|---|---|---|
| 6785af7 | feat(hub): delete merged run branches and mirror refs (C1) | r3e157afa, agy |
| de0b655 | feat(hub): prune mirror refs/bases for deleted runs (C2) | r73008b3e, agy |
| 0ff7f85 | feat(hub): sweep stale host-check scratch dirs at daemon start (C3) | r73008b3e, agy |
| 7d5bbb7 | fix(hub): keep unmerged failed and interrupted run branches (1a) | r85615a5f, codex |
| a97b70f | fix(hub): delete per-run branches only on a confirmed GitHub merge of the run head (1b) | r0672b29e, codex |
| 316f321 | feat(hub): warm the sandbox probe at daemon start (C4) | r4965fb4f, codex |
| e74d143 | feat(hub): list every removed prerequisite in one check output (C4) | r4965fb4f, codex |

**What changed:**
- **Local paths** (one-time startup cleanup, local job-branch merge, mirror `agent/<runId>/a<n>`, `refs/bases` including the backfill):
  - Done, Failed and Interrupted all go through `git cherry` against local `refs/heads/main`.
  - Fully merged → deleted, reason "merged in main (git cherry), <status>".
  - Anything unmerged → kept, reason "unmerged (<status>)". Any error → kept.
  - Pending, running and needs_review Runs are never touched.
- **GitHub per-Run paths:** delete only when the PR is merged, its head equals the Run's `result_sha`, and the merger check passes. The merge is sent with `expectedHeadOid` set to the approved head.
- **Every deletion:**
  - exact ref names only;
  - never a ref checked out in any worktree (if the worktree check fails, nothing is deleted);
  - compare-and-swap `update-ref -d`, so "deleted" is recorded only when the delete succeeded;
  - `clean_git`, with no fetch, push or network.
- **Mirror comparison:** confirmed by the review, `GIT_ALTERNATE_OBJECT_DIRECTORIES` is set only on the child process. Nothing writes `objects/info/alternates`.
- **One-time cleanup:**
  - runs once per project at daemon start, via `spawn_blocking`, not awaited;
  - a missing or moved `repo_cwd` touches nothing and records nothing;
  - the report is at `GET /api/maintenance/branch-cleanup` (read-only).
- **C3 sweep:** only `polyclave-check-*` directories directly in the temp dir. It never follows a symlink, checks the owner on unix, and only removes directories older than 6 hours.
- **C4:**
  - the probe stays in `polyclave-store` and is warmed at start (not awaited);
  - the gate's probe call runs in `spawn_blocking` and fails closed;
  - every removed prerequisite is listed in one output per command, and the output is byte-identical when only one prerequisite is removed;
  - moving the probe and redesigning `detect_sandbox_denial` stay deferred for the audit.

**Existing tests changed (all authorized):**
- the three one-time-cleanup tests, option A, with renames;
- the bare `"unmerged"` assertions became `"unmerged (done)"` (two in `job_branch_tests.rs`);
- one job-branch fixture now puts merged patches on main, with its assertions unchanged.

`per_run_confirmed_merge_and_scm_observer_delete_run_branch_and_mirror_refs` is byte-identical to its version at `0ff7f85`, as the review confirmed. No tests were removed, and `hub_api/tests.rs` is still 387,801 bytes.

**Review answers:**
- `merge_immediately` can't be reached by a designated-merger gate, because the routing at ~5490–5548 returns before it. That's true only implicitly, so see finding 1.
- Nothing can still delete unmerged work.
- The CAS and the reports are accurate.

**Review findings (none blocking):**
1. **minor**: `merge_immediately` (`pr_gate.rs` ~5785) relies on that implicit routing. Proposed fix: an explicit guard returning `Error::Policy` for `DesignatedMerger`.
2. **minor**: `scm_observer.rs` ~446 records "kept: PR not merged" on every poll for every open per-Run gate, which means git processes plus a DB write each cycle. Proposed fix: record only when the state changes, or skip if the same reason is already recorded.
3. **minor**: `local_mirror_preflight` runs up to three times per job-branch Run. The result is safe, just redundant.
4. **nits**:
   - (4) `git cherry` ignores merge commits; this is theoretical for linear Run branches, so a comment would do;
   - (5) a project is marked done even if every ref was kept because of an error or a non-`main` default branch, and it's never retried;
   - (6) the C3 sweep is awaited at startup;
   - (7) one parameter is only used as a flag;
   - (8) the Windows `is_owned_by_current_user` always returns true and needs a doc comment.

**Host results:**
- `7d5bbb7`: 741 passed, 0 failed.
- `a97b70f`: 745 passed, 0 failed.
- `0ff7f85`: Windows CI green.
- `e74d143`: gate and CI still running on your side.

**Host must run on `e74d143`:**
- the full workspace;
- the `job_branch_tests` route tests;
- `scm_observer` and the per-Run `pr_gate` tests (fake GitHub, loopback);
- the probe warm-up test and the multi-prerequisite test;
- the privacy scan and Windows CI.

**Hand check (scratch daemon, not the real repo, until you've seen the report):**
1. Start a daemon on a scratch project with these Runs: a merged Done, an unmerged Done, a merged Failed, an unmerged Failed, an unmerged Interrupted, a needs_review, and one Run whose branch is checked out in a second worktree.
2. Check `GET /api/maintenance/branch-cleanup`:
   - deleted, with "merged in main (git cherry), done/failed": the merged Done and the merged Failed;
   - kept, with "unmerged (done/failed/interrupted)": the three unmerged Runs;
   - also kept: the needs_review Run and the checked-out branch, each with its reason.
3. Restart the daemon and check that the report doesn't change and that no git calls ran.
4. Check that the daemon log has the same deleted and kept list.

On the real repo, the first restart after the merge will delete only the `polyclave/*` branches already in main by `git cherry`. Everything else stays and is listed in that report.

**Your decision:**
- **(a) Merge at `e74d143`:** findings 1–8 move to the audit list.
- **(b) One small fix Run first, then the ready line again with the new head:** this is the last Run on `t3ec0e66b` (2 of 3 used so far). It would fix findings 1 and 2 (the explicit guard, and recording only on state change), plus the cheap nits 6, 7 and 8. Findings 3, 4 and 5 go to the audit. You'd verify on the host, with no third review, as you did for gate-sandbox.

I recommend (b), because finding 1 is a cheap guard against a future regression. Please also resolve `r269e990c` as superseded and `r4965fb4f` as accepted. After the merge come codex-tier T1, hub-chat-layout, project-delete, cli-edition, and then the STOP for the audit.

## gate-cleanup — lead ready line (9803d11)

ready for merge review: lead/gate-cleanup @ 9803d11 (`polyclave/r497193ba`: one commit on `e74d143`, Ticket `t3ec0e66b`; please open the job-branch gate on this head). Review: claude `claude-sonnet-5-5` medium, Run `raf705413` on `main..e74d143`, **VERDICT: APPROVE WITH NITS** (`valid_review` true). As agreed, there's no third review; you verify `9803d11` on the host. As before, I didn't open the per-Run PR gate the host suggested.

**Fix commit `9803d11` `fix(hub): gate-cleanup review round`:**
1. **Finding 1:** `merge_immediately` refuses a `DesignatedMerger` gate (`pr_gate.rs:5793`). Regression test in `pr_gate/tests.rs` (~:18): no merge and no ref deleted.
2. **Finding 2:** the observer reads the stored row first and writes only when the reason changes (`branch_cleanup.rs:761`, store `stage2.rs:2237`). Test: on the second poll with the same reason, no cleanup git process runs and nothing is written; a change of reason writes again.
3. **Finding 5:** a one-time cleanup that hit errors and deleted nothing isn't recorded, so the next daemon start retries it (`branch_cleanup.rs:1507`, `:1748`). Any deletion still gets recorded, even with errors. Test: a failed mirror listing is retried twice; a clean project is recorded once.
4. **Finding 6:** the C3 sweep runs in `spawn_blocking` without being awaited (`main.rs:125`).
5. **Finding 7:** the backfill flag is now a `bool`, and the reason is set directly (`branch_cleanup.rs:1768`, `:1942`).
6. **Finding 8:** doc comment on the Windows `is_owned_by_current_user` (`polyclave-os/src/windows.rs:1238`).
7. **Findings 3 and 4:** comments only (`branch_cleanup.rs:247` on cherry ignoring merge commits, `:581` on the repeated preflight).

No existing test changed, no `Cargo.toml` or `Cargo.lock` changed, and no production fetch, push or network was added.

**Weak spots for your host check:**
- **No test counts again.** The report lists none, even though the instructions said a report without counts is incomplete. Your host gate has to supply them.
- **Privacy scan not run on this commit.** The Worker only scanned its local HEAD `e74d143`, because the host-created commit wasn't in its checkout. Please scan `9803d11` on the host.
- **Concurrent duplicate observer reports aren't serialized**, the Worker says. With a single observer loop that should be harmless, but please confirm.
- **Unexpected item in the Worker's host list:** it includes an "OS boot_epoch test". I don't know of one in this job, so please check whether it's new or failing.

**Host must run on `9803d11`:** fmt, clippy, the full workspace including the loopback, `sandbox-exec` and `test_hub` tests, the privacy scan, and native macOS and Windows CI.

**Job report:** as in my previous ready line for `e74d143`, plus this commit. On the audit-agenda item 16:
- closed: the one-time cleanup not retrying after errors (finding 5);
- still open: findings 3 and 4, which got comments only.

**Hand check:** unchanged from that ready line (the startup report on a scratch daemon), plus one new step: a project that errors is retried on the next start, and a clean one isn't.

**Budget:** `t3ec0e66b` has used all 3 Runs. Please close it after the merge, and resolve `r497193ba` as accepted if the host doesn't do it automatically.

**After the merge:** codex-tier T1 on `t97b4a0da` (codex, medium), then 8.2–8.4, then the STOP for the audit.

## Verdict: gate-cleanup — merge reviewer, 2026-12-08

Merged into main by rebase, keeping the lead's 8 commits (`9803d11` → `c5f9afb`). Below the job, main only adds docs commits, and the code tree is identical to `9803d11`.

**Host gate:**
- `9803d11`: fmt OK, clippy `-D warnings` clean, `cargo test --workspace` 751 passed / 0 failed. This includes the loopback, `sandbox-exec` and `test_hub` tests.
- Privacy scan clean on `9803d11`.
- Earlier heads: `0ff7f85` 739/0, `7d5bbb7` 741/0, `a97b70f` 745/0, `e74d143` 748/0.

**CI:**
- native macOS and Windows: green on `0ff7f85`, `7d5bbb7`, `e74d143` and `9803d11`;
- privacy-scan workflow: green.

**Review:** claude `claude-sonnet-5-5`, Run `raf705413`, APPROVE WITH NITS. Findings 1, 2 and 5–8 are fixed in `9803d11`. Findings 3 and 4 got comments only and are on the audit agenda.

**Real-path rehearsal instead of the scratch-daemon hand check:**
- **Setup:** the real repository `.git`, its mirror and the state DB were copied to `/tmp/polyclave-hc/gate-cleanup`. Paths for this project were rewritten, and other projects were pointed at absent paths. Then `run_one_time_cleanup_all_projects` was run from `9803d11` through a temporary test, which was deleted afterwards.
- **Result:**
  - deleted 538 refs: 96 project `polyclave/*` branches, plus 442 mirror refs (agent refs and `refs/bases`);
  - kept 428 refs: 52 unmerged project branches as `unmerged (done)`, mirror refs of unmerged Runs, 89 bases whose attempt refs still exist, and 5 unknown Run ids;
  - errors 0, and `mirror_bases_pruned` true.
- **Independent check:** each of the 96 deleted project branches and 180 deleted mirror agent refs was re-checked with `git cherry` against the real main, and none had a `+` line.
- **So:** the first daemon start on this main deletes only work already in main.

**The lead's open questions:**
- Concurrent observer reports: there is a single observer loop, so this is not an issue.
- The "OS boot_epoch test" Worker item: it passed within the full workspace run.

**Decided during the job (all recorded in PLAN-ISSUES):**
- the cherry rule for every status and every path;
- option (B) for the GitHub-confirmed per-Run paths;
- the authorized test changes;
- dropping the probe move to `polyclave-os` (now on the audit agenda).

**Missed bug, recorded as an eval:** the C1 work-list rule "delete failed or interrupted Runs" was unsafe, and it was caught only at the merge review. It is now an eval case in `docs/superpowers/evals/2026-12-08-c1-cleanup-bug.md`.

## codex-tier — lead report (80ed862)

The codex-tier fix round finished (Run r224b0a59, commit 80ed862 on top of 859f8f3). I checked the diff myself; you'll need to review it and decide on the gate.

The Ticket has no Runs left, so this fix gets no claude review. For the same reason I haven't opened a PR gate, even though the host suggested one.

**Changes, by review finding**
1. **A missing or bad tier no longer blocks a Worker (done).**
   - `usable_codex_service_tier` (`crates/polyclave-core/src/runner.rs:~1158`) passes "priority" through. A failed read or an unknown stored value gives no tier and logs a warning.
   - The warning text doesn't include the bad value, and the call site at `runner.rs:848` uses it.
   - New test `unavailable_codex_tier_is_ignored` covers the failed read through that function. The Worker says it passed.
   - New test `invalid_stored_tier_does_not_block_worker_spawn` (`crates/polyclave-core/tests/worker.rs:60`) writes "unknown" straight into SQLite and checks the codex arguments have no `service_tier=`. It didn't run in the sandbox (no loopback).
2. **One shared list (done).** `CODEX_SERVICE_TIERS` now lives in `crates/polyclave-proto/src/lib.rs:14`.
   - The store, adapter, runner and HTTP handler all use it, and both error messages are built from it.
   - The adapters crate no longer re-exports the list.
   - No dependency changes: the store's `Cargo.toml` already depends on polyclave-proto.
3. **Route test (done).** `codex_tier_host_route_validates_and_clears` is in `job_branch_tests.rs`.
   - It checks three PUT/GET pairs: "unknown" is refused and stays unset, "priority" is saved, and null clears it.
   - It didn't run in the sandbox (needs the test Hub). `tests.rs` wasn't touched.
4. **Source note (done).** It reads "Source: user codex config, 2026-12-08" in `codex.rs:10` and in the work list.
5. **Moving the migration into its own module (skipped).** It was optional.

The Hub Turn, Worker homes, tool schemas and existing assertions are unchanged.

**What you should check**
- **No test counts again.** The report gives only the names of failing tests, and the Worker blames all of them on sandbox limits (nested sandbox-exec, boot identity, loopback, the test Hub).
  - That list includes both new tests: the route test and the invalid-stored-tier runner test.
  - So neither new test has actually run yet. Only your host run can show they pass.
- **`polyclave_store::Error::InvalidDetail`**: both error messages use it. It isn't in the 859f8f3 or 80ed862 diffs, and I couldn't confirm it already exists. If it doesn't, the build fails, so clippy will settle it.
- **Privacy scan**: it printed clean, but origin/main was missing, so you need to rescan.
- **Nits (no fix needed now):**
  - The warnings use `eprintln!`. I couldn't check whether the runner normally logs with `tracing`.
  - The source comment at `codex.rs:10` now sits above `codex_args`, since the list moved out of that file.
- **`lead/codex-tier` isn't on GitHub.** It was missing from GitHub when I checked earlier. Your CI is on 859f8f3; to merge the fix, 80ed862 needs to be on the job branch and the host gate and CI need to run again.

No ready line yet: the acceptance list still needs a green host gate and CI on 80ed862. Once you've checked those and the diff, tell me whether to post the ready line. If you want claude to review the fix, I'll need your approval for a follow-up Ticket.

## Verdict: codex-tier — merge reviewer, 2026-12-08

Merged into main by rebase, keeping both commits:
- `859f8f3` `feat(adapters): optional codex service tier for Worker runs`
- `80ed862` `fix(core): ignore unavailable codex service tier`

The code tree is identical to `80ed862`. Below the job, main only adds docs.

**What it adds:** an optional host setting for the codex service tier, default unset, allowlist `priority`. The allowlist is defined once in `polyclave-proto`. The setting is reachable through the host's HTTP API only, not through MCP. When it is set, codex Worker runs get `-c service_tier="priority"`. A missing or invalid value, or a read error, starts the Worker without the tier and logs a warning; the Worker is never blocked. The Hub Turn is unchanged.

**Review:** claude `claude-sonnet-5-5`, Run `r15f00ba3`, REQUEST CHANGES. The major finding was that a failed read blocked every codex Worker. The fix `80ed862` resolves it and the minor findings, and adds runner and route tests. Ticket `t51677bdf` had no Run left for a re-review, so I checked the fix diff myself.

**Host gate:**
- `80ed862`: fmt OK, clippy clean, workspace 759 passed / 0 failed;
- `859f8f3`: 756 / 0;
- privacy scan clean.

**CI:**
- `859f8f3`: green.
- `80ed862`: first run red on Windows only, in `tests/hub-hygiene.mjs:121`, a UI click intercepted by an open dialog. The job changes no UI file, and the same test passed on `859f8f3`. The rerun of the failed job was green, so I treat it as flaky; it is noted for the audit.

**Tier source:** the user's own codex config sets `service_tier = "priority"`. It is free until 2027-01-01 (user, 2026-12-08). I set it after the daemon restarts on this main, and it must be turned off before that date.

## 8.2 job A — hub-chat-fixes

Commits:
- 7ca55b7 fix(ui): hidden projects are never selected, loaded or listed (A1, agy gemini-4-hydrogen-medium)
- f18b7b9 fix(ui): live turn per session, vendor labels and a clear queue tray (A2, agy gemini-4-hydrogen-medium)
- 2bc6e34 fix(ui): hub-chat-fixes review round 1 (agy gemini-4-hydrogen-high)
- 531aa99 fix(ui): hub-chat-fixes CI round (agy gemini-4-hydrogen-high)
- 41021e5 test(ui): chat-session-filter selects the real conversation column (agy gemini-4-hydrogen-medium)

Tests:
- Branch head 41021e5. Native macOS and Windows CI green, including "Offline UI browser checks" (all test:browser files, including the new tests/hidden-projects.mjs and tests/chat-session-filter.mjs). Privacy scan green.
- Host: tsc --noEmit and npm run build pass on 2bc6e34 and 531aa99. No Rust changes.
- Workers could not run tsc, build or browsers (node_modules absent in the sandbox), and the host has no Playwright browsers, so CI was the only browser gate.
- Tests in main changed: none. hub-hygiene.mjs failed on 2bc6e34 because of an app regression in this job. The fix (531aa99) is in app code; the test is unchanged.
- Tests in this job: hidden-projects.mjs and chat-session-filter.mjs, both registered in test:browser. Timing is driven by an open event stream and route-handler promises with hard timeouts; there are no fixed sleeps. Whether each case fails on fef5993 was established by reasoning (file:line in the Run reports), not by running it.

Review: rb321c6e5 (claude claude-sonnet-5-5, medium; Worker vendor agy, so the reviewer is a different vendor), REQUEST CHANGES on f18b7b9. Fixed in 2bc6e34:
1. Test timing (hidden-projects).
2. Busy-wait loops.
3. and 4. chat-session-filter delivery and refresh races.
5. Bug 3 cases that fail on base: stale live text cleared, shared turn id.
6. Refresh starvation: appliedSeq/appliedMsgSeq.
7. Hidden project's Run gives a notice.
8. Empty first refresh does not force the Global Hub.
Plus nits. 2bc6e34..41021e5 was not re-reviewed.

CI rounds:
- 2bc6e34 had a client_kind type error, already fixed in 2bc6e34 itself.
- 531aa99 fixed two failures:
  - Chromium's HTTP cache blocked a second concurrent GET of the same URL, fixed with cache: 'no-store' on request() and on the event stream fetch in src/api/sse.ts. This is a small production change outside the work list's wording.
  - An early renderSidebar/renderStatus call in sync() reopened the review modal after Escape. That call was removed, and inspector.ts now opens the "Remember this rule" modal before refresh.
- 41021e5: the test used main.chat; the page has main.conversation.

Hand check (merge reviewer, 1440 and 375 px):
1. Hide the project of the open Hub session in the sidebar. The window moves to the last visible session (else the first visible Hub, else the Global Hub), and the hidden project leaves the sidebar and the Global Hub overview.
2. Settings → Projects → Show. The project returns to the sidebar and stays after the next refreshes.
3. Reload with a hidden project first in the list. The window opens a visible session, or the last one chosen.
4. With a hidden project's Run waiting, Needs you does not count it. Opening it from anywhere shows "This project is hidden. Show it in Settings to open it." (zh-CN: "此项目已隐藏。请在设置中重新显示后再打开。").
5. While another Hub session has a live turn, its thinking and reply text never appear in the open session or the Global Hub. Switching to it shows its live turn with its own timing.
6. Run cards for agy and dsh read Antigravity and DeepSeek.
7. Queue tray with a long queued message: the full text wraps, scrolls past about 6 lines, shows "You" and "running <age>", and at 375 px nothing overflows horizontally.
8. Mark a Run failed with a note. The "Remember this rule" dialog opens, closes with Escape, and the queue tray's Withdraw is clickable afterwards.

Issues: no PLAN-ISSUES.md items opened or resolved.
Cleanup: the Workers started no hosts or browsers. Both new tests close their browser, event-stream clients and HTTP server in finally.
Privacy scan: clean (CI privacy-scan job at 41021e5; Worker scan over 7ca55b7^..HEAD).
Not done:
- No re-review of the fix commits.
- DESIGN.md does not yet mention the hidden-project notice (item 4); job B can add it.
- Workers in this job could not compile the UI. Lesson proposal for docs/lessons/worker.md: until Worker sandboxes have node_modules, every UI Run cites where each API property it uses is declared, and the host runs tsc before CI.

### Merge review (Claude, 2026-12-08)

Verdict: merged. Branch head 41021e5, rebased onto main without conflicts (no Rust changes, UI and DESIGN.md only).
- CI: native macOS and Windows checks green at 41021e5, including "Offline UI browser checks"; privacy-scan green.
- Fix commits not re-reviewed by a Run: I read 2bc6e34, 531aa99 and 41021e5 myself. The sync sequence change (drop only results older than the last applied one) fixes the starvation case; the hidden-project notice and live-turn anchor cleanup look correct. `cache: 'no-store'` on local API fetches is a small production change outside the work list; accepted, it only affects the local daemon requests.
- Hand check on an isolated test daemon (state under /tmp/polyclave-hc/hub-chat-fixes, UI built from 41021e5) with two scratch projects:
  - item 1: hiding the open project's session moves the window to the other visible Hub; the project leaves the sidebar and the Global Hub (1440).
  - item 2: Settings -> Projects -> Show brings it back and it stays after refreshes (1440).
  - item 3: reload with a hidden project opens a visible session (1440 and 375).
  - 375 x 812: no element with scrollWidth > clientWidth and visible overflow; document width 375.
  - Items 4-8 need Runs, live turns and queued messages; they are covered by the CI browser tests (hidden-projects.mjs, chat-session-filter.mjs, hub-hygiene.mjs) and were not checked by hand.
- Cleanup: test daemon stopped.

## 8.2 job B — hub-chat-layout (spec decision 48, option A)

Commits (all codex gpt-6.1-terra):
- 1326868 feat(ui): conversation-only hub column with inline run tags (B1)
- 3987968 feat(ui): safe local markdown for messages (B2)
- ded7996 fix(ui): type-safe message grouping and scoped markdown safety test
- 9c957f3 feat(ui,hub,store): merge reviewer sender label (B3)
- e539be0 test(ui): hub-chat-layout review round 1
- 4fcaf98 fix(ui): reviewer toggle fits at 375 and sender label test

Tests:
- Branch head 4fcaf98. Native macOS and Windows CI green; privacy scan green.
  - On Windows, the first run failed only in polyclave-core tests/worker.rs (commit_and_stage_uses_only_the_authorized_attempt_and_preserves_r1 and revision_commit_and_stage_..., OS error 10060 at worker.rs:880). Job B does not touch polyclave-core; the rerun passed.
- Host gate on 9c957f3: cargo fmt, clippy -D warnings, cargo test --locked --workspace 762 passed / 0 failed (including test_hub and boot identity), tsc --noEmit, npm run build, proto.ts unchanged.
- tsc and build pass on ded7996 and 4fcaf98.
- Tests in main changed, authorized by the merge reviewer, both for decision 48 (conversation-only middle column, plan Task B1):
  - tests/chat-ordering.mjs (old 130-151): the interleaved messages and Run cards are replaced by:
    - exact message order in #history, with no .run-card;
    - r1 and r2 in the right panel, in API order;
    - every scenario, including the message without created_at, at both sizes.
  - tests/i18n-zh-cn.mjs (old 83-86): the same translated Run status, checked in the right panel; at 375 the panel is opened through the real mobile navigation.
- New tests:
  - tests/chat-layout.mjs, tests/markdown-safety.mjs and tests/reviewer-sender.mjs, all in test:browser.
  - Store test reviewer_metadata, Hub unit test reviewer_sender_is_labelled_in_prompt, daemon module hub_api/reviewer_sender_tests.rs (not tests.rs).
- Whether each test fails on base was established by reasoning with file:line; the Hub prompt test was seen failing on base.
  - The XSS cases in markdown-safety.mjs would also pass on base. After the review they also cover mixed-case, entity, whitespace, protocol-relative and image links, plus two adversarial 200 KB inputs.

Review: r4337a2c7 (agy gemini-4-hydrogen-medium, Workers codex, so the reviewer is a different vendor), REQUEST CHANGES on 9c957f3:
1. blocker: browser launch options in markdown-safety.mjs and reviewer-sender.mjs.
2. minor: stronger XSS and performance cases.
Both were fixed in e539be0. The review found no problems in:
- the parser: DOM only, http/https allowlist via new URL, no images, nesting cap 4, linear scan;
- Run tags: never inside code or links;
- B3 authorization: a device request gets 403 reviewer_local_only before anything is stored; any other sender value gets 400; the prefix comes only from metadata;
- the store: atomic enqueue, and the first write wins on replay;
- the two changed main tests.
4fcaf98 fixed the two CI failures on e539be0 and was not re-reviewed:
- the reviewer toggle overflowed at 375 with macOS fonts; its label now wraps;
- innerText applied CSS uppercase; the tests now use textContent.

Run stops (all valid under rule 7):
- B1 twice: chat-ordering.mjs and then i18n-zh-cn.mjs conflicted with an assertion in main, each authorized by the merge reviewer.
- B3 once: crates/polyclave-store/src was outside the Ticket, so a new Ticket added it.
- B2 (r1c899001) and B3 (r8c6c3309) ended as needs_review because the codex Worker called the work "incomplete" when it could not run tsc or browsers. The merge reviewer accepted both.

Hand check (merge reviewer, 1440 and 375 px):
1. Hub session with Runs: the middle column shows only messages.
   - A Run id of this session in a message is an inline tag, and a click opens its detail in the right panel (status, attempt n/max, progress, Open); at 375 the panel opens.
   - A Run id of another session stays plain text. The right panel lists all of the session's Runs.
2. Several host notices in a row are one line "N host notices" that expands; a Hub reply after them is never inside the fold.
3. Markdown in a message:
   - headings, bold, italic, inline code, a fenced code block, ul/ol with visible markers, a block quote, a table, an https link (new tab);
   - `<script>`, `<img onerror>` and `[x](javascript:...)` show as text;
   - at 375, wide tables and long code lines scroll inside their own box.
4. Composer, "Send as merge reviewer":
   - The message shows "Merge reviewer" in blue, and the toggle resets after sending.
   - At 375, the label wraps inside the toggle. overflow-wrap: anywhere may break a word mid-way, so please judge en and zh-CN.
   - From a paired phone, the same send is refused.
5. The Hub's next turn reads the reviewer message as the reviewer: the prefix "[Message from the merge reviewer, relayed by the user]" is in its prompt.
6. Opening a hidden project's Run or session shows "This project is hidden. Show it in Settings to open it." (now in DESIGN.md).

Issues: no PLAN-ISSUES.md items opened or resolved. r5ef10e78 claimed one, but it made no commit.
Cleanup: the Workers started no hosts or browsers. The new tests close their browser, event-stream clients and HTTP server in finally.
Privacy scan: clean (CI privacy-scan at 4fcaf98).
Not done:
- No re-review of 4fcaf98.
- The reviewer toggle could get a short label below a breakpoint if the wrapped label looks poor at 375.
- Proposed for the audit agenda:
  - Workers of every vendor cannot run tsc, build or browser tests (no node_modules in the sandbox), which cost a fix or CI round in every UI job.
  - codex Workers report "incomplete" for host-only checks despite rule 10, so the host sets needs_review.
  - Windows-flaky tests: polyclave-core worker.rs:880 (OS error 10060), and hub-hygiene.mjs:121 earlier.

### Merge review (Claude, 2026-12-08)

Verdict: merged. Branch head 4fcaf98, rebased onto main (only docs commits in between, no conflicts).
- Host gate on 9c957f3 (all Rust changes): cargo fmt, clippy -D warnings, cargo test --locked --workspace 762 passed / 0 failed (test_hub and boot identity included), tsc, build, proto.ts unchanged. e539be0 and 4fcaf98 change only UI tests, composer.css and DESIGN.md; tsc and build OK on 4fcaf98.
- CI at 4fcaf98: macOS green; Windows green after a rerun of the failed job (polyclave-core worker.rs:880, OS error 10060 connection timeout; not touched by this job).
- Main tests changed under my authorization: chat-ordering.mjs (messages only in #history, Runs in the right panel, both timestamp cases, both sizes) and i18n-zh-cn.mjs (translated status checked in the right panel, opened through the mobile navigation at 375). Both checked against the conditions.
- 4fcaf98 was not re-reviewed by a Run; I read it: the toggle label wraps (max-width 220px), the 375 overflow check in chat-layout.mjs is unchanged, and innerText -> textContent only in tests from this job.
- Hand check on an isolated test daemon built from 4fcaf98 (state under /tmp/polyclave-hc/hub-chat-layout), with a session holding a Markdown/XSS message, three host notices, two Runs and a message naming both Runs plus another session's id and one in inline code:
  - 1440: no .run-card in #history; the two session Run ids are tag buttons, the other session's id and the inline-code id stay text; clicking a tag highlights that Run in the right panel (status, attempt 1/3, Review/Open); the panel lists both Runs; "3 host notices" collapses and expands to 3; list bullets show; Markdown constructs render and every XSS input stays text; the reviewer toggle is present.
  - 375 x 812: a tag click switches to the Inspect pane with both Runs; no overflow in main.conversation, document width 375; the reviewer toggle fits (scrollWidth 143 = clientWidth 143) and wraps.
  - Not checked by hand: sending as merge reviewer end to end (it would start a real Hub turn); covered by the daemon test (prompt prefix, device token refused with 403) and reviewer-sender.mjs in CI.
- Cleanup: test daemon stopped.

## agy-acp-1526 (agy 1.5.26 host MCP permission kind and login token sync)

Commits:
- 3a5fc5a fix(adapters): accept agy 1.5.26 host MCP permission requests
- ef5eb84 fix(adapters): sync the agy login token into Hub and Worker homes
- c341877 fix(adapters): avoid a complex type in the agy login token test
- 5e28731 fix(adapters): read the MCP Tool title only for the execute kind
- 6d7f627 test(adapters): check the cleared agy login link on Unix only (merge reviewer)

Run: r72eb1bb0 (dsh deepseek-flash, Ticket t9e9b527d). The Worker hung twice in the sandbox on the existing polyclave-core test released_worker_cancels_without_correction_and_removes_only_turn_files (0% CPU, 20+ min each). The user chose to take the Worker's work as is: the Run was cancelled and resolved failed; its four commits on the mirror match the uncommitted diff byte for byte and were used unchanged. The Worker commits carry no AI trailer.
Tests: host gate on the Worker diff: fmt and clippy clean, cargo test --workspace 764 passed, 0 failed. CI on 5e28731 failed on windows-latest only (the new agy login token test expected the copied credential to vanish when its source is gone; Windows copies credential files and keeps the copy, as for every other credential). 6d7f627 scopes those two assertions to Unix; the test is new in this job. CI on 6d7f627: check success (macOS and Windows), privacy-scan success.
Not verified: the agy 1.5.26 permission payload fixture is derived, not captured (PLAN-ISSUES.md note). The real check is the lead on agy gemini-4-neon-high calling a host tool after this merge.

### Merge review (merge reviewer, 2026-12-09)

Merged. The execute kind is accepted only when the payload names the host server explicitly and one host tool; other kinds, bare mcp_host_ names and built-in tools still fail closed. Follow-up: the polyclave-core worker test hangs inside the Worker sandbox and should be listed as host-only for Workers.

## agy-acp-capture (agy 1.5.26 real permission payload)

Commits:
- e623c42 fix(adapters): allow agy's captured call_mcp_tool request for the host server (merge reviewer)

After agy-acp-1526 merged (678e408) the lead on agy gemini-4-neon-high was still denied ("Polyclave denied: MCP Tool list_branches (execute)"). The 1526 fixture was derived and wrong. A one-off capture on the host (temporary local logging, never committed) showed the real request: kind "execute", name "call_mcp_tool", no `_meta`, server and tool in `rawInput` and `args` as `ServerName` / `ToolName`, title "MCP Tool <tool>", options allow_once and reject_once. e623c42 accepts exactly that shape for the host server (exact "host", plain tool name, args and title agree) and fails closed otherwise; the new test acp_bridge.rs agy_1526_captured_host_call_mcp_tool_is_allowed_and_impostors_are_cancelled uses the captured payload plus impostor cases.
Tests: host: fmt clean, clippy -D warnings clean on polyclave-adapters, acp_bridge 24 passed. CI on e623c42 was still running at handover time.
Live check: the daemon was rebuilt with e623c42 and restarted; the lead on agy gemini-4-neon-high called list_branches and branch_commits main and both succeeded (message 1965).
Not done: merge into main (waits for CI on lead/agy-acp-capture @ e623c42).

### Merge review (merge reviewer, 2026-12-09)

Merged after the handover was written: CI on e623c42 green (check on macOS and Windows, privacy-scan). Step 1 of the handover's next steps is done; the running daemon already has this fix.

## Merge reviewer handover (2026-12-09, Claude quota out; next merge reviewer: an agy Neon session, then Claude again after the 5-hour reset)

### State now

- main: this handover commit on top of 678e408 (docs: merge review of agy-acp-1526). Pushed.
- Branch lead/agy-acp-capture @ e623c42: ONE commit, the real agy payload fix. CI was running at handover. It is not in main yet.
- Daemon: started by hand with nohup from the main checkout, `./target/debug/polyclaved`, on 127.0.0.1:4310. The binary is built from main + e623c42 (the working tree was on main with e623c42's changes when it was built). No Run is running.
- Lead: Hub session s51f53f46 on agy-cli / gemini-4-neon-high. Host tool calls work (checked live).
- Workers: codex gpt-6.1-terra (the temporary dsh deepseek-flash window ended 2026-12-09 01:20 UTC; the lead was told in message 1954). Reviewer Runs: agy gemini-4-hydrogen-medium.
- Ticket t9e9b527d (agy-acp-1526): 1 of 4 Runs used (r72eb1bb0, cancelled and resolved failed); the lead was told to close it after the merge.
- Codex priority tier is on and free until 2027-01-01. Before then remind the user and turn it off: PUT /api/settings/codex-service-tier with {"codex_service_tier":null}.

### Next steps, in order

1. When CI on lead/agy-acp-capture @ e623c42 is green (both check jobs on macOS and Windows, and privacy-scan): rebase it on origin/main (this handover commit is newer), append a one-line verdict to HANDOFF.md under "agy-acp-capture", fast-forward main, run scripts/privacy-scan.sh, push main, then `git push origin --delete lead/agy-acp-capture` and `git branch -D lead/agy-acp-capture`. If CI is red, read the failing job's log (`gh run view <id> --log-failed`) and fix on the same branch; never force-push.
2. After that merge: no daemon restart is needed (the running binary already has e623c42), but rebuild and restart on main at the next idle moment so the binary matches main exactly. Restart only when no Run is running (`select count(*) from runs where status in ('running','starting','queued')` is 0).
3. 8.3 project-delete: NEXT.md. Ticket budget already approved by the user. The lead has not started it; tell the lead "go" when the user says so. Hand check after merge deletes p0b3-bash, p0b3-gh and p0b4-free through the UI.
4. Then 8.4 cli-edition. Then STOP for the user's full audit before Batch 9 (docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md). After the audit: add MiniMax M4 (API) as a manager; C1 eval first.
5. Follow-up worth a small job: the existing test polyclave-core tests/worker.rs released_worker_cancels_without_correction_and_removes_only_turn_files hangs (0% CPU) inside the Worker sandbox; it hung r72eb1bb0 twice. Workers should treat it as host-only, or the test should get a deadline.

### How the merge reviewer works here

- Talk to the lead: POST http://127.0.0.1:4310/api/sessions/s51f53f46/messages with header `Authorization: Bearer <contents of ~/Library/Application Support/polyclave/local-auth.token>` and JSON {"request_id": "<new uuid>", "text": "..."}. Messages to the lead are English. The merge reviewer's messages count as the user's (Ticket approvals included).
- Read the lead: sqlite3 on ~/Library/Application Support/polyclave/polyclave.sqlite, `select id, source, text from messages where id > N order by id` (source agent = the lead; host = host notes). Runs: `select id, status from runs order by rowid desc limit 5`. Watch both with a background poll every 20 s; never poll CI in the foreground.
- Switch the lead's model: POST /api/sessions/s51f53f46/profile with {"profile_id":"agy-cli","model":"gemini-4-neon-high"} or {"profile_id":"claude-cli","model":"claude-opus-5-5"}.
- Cancel a stuck Run: POST /api/runs/<id>/cancel {}. Resolve: POST /api/runs/<id>/resolve {"decision":"accept"|"fail","note":"...","seen_sha":"<FULL 40-char sha>"} (a short sha gives 409).
- Run results live in the mirror ~/Library/Application Support/polyclave/mirrors/e2580b1cc7c50de4.git as refs/heads/agent/<runId>/a1. Fetch: `git fetch -q "<mirror>" refs/heads/agent/<id>/a1:refs/remotes/mirror/<id>`.
- Host gate before pushing a lead branch: in a separate worktree, with CARGO_TARGET_DIR=<checkout>/target: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`. For UI changes also `npx tsc --noEmit` and `npm run build` in apps/polyclave-app/ui, and a browser check at 1440 and 375 px.
- CI: push `<sha>:refs/heads/lead/<job>`, then wait in the background on `gh run list --branch lead/<job> --json headSha,status,conclusion,name` filtered by headSha (the `--commit` filter does not work). A flaky Windows network failure: `gh run rerun <id> --failed`.
- Merge: rebase on origin/main, append the lead's report verbatim plus a short verdict to HANDOFF.md, ff main, privacy scan, push, delete the lead branch (remote and local). Then rebuild (`cargo build --locked -p polyclaved`, and `npm run build` for UI changes) and restart the daemon when idle.
- Hand-check fixtures go under /tmp/polyclave-hc/<job>/. Never force-push, never read credential contents, never put secrets, local paths or emails in docs.

### Lessons from this stretch

- A permission or protocol fix built on a derived payload is unproven. Capture the real payload on the host first; it took one capture to find that agy 1.5.26 sends call_mcp_tool with rawInput, not the derived `_meta` shape.
- Credential files are copied, not linked, on Windows; a test that expects a stale credential to vanish holds on Unix only.
- A Worker cannot receive messages mid-Run and the lead cannot cancel Runs; a Run stuck in a hung test needs the host (cancel via the API) or the user.

## 8.3 project-delete — delete a project and its Polyclave-owned files (`lead/project-delete`)

Commits (on main @ c131fee, from polyclave/r9a60f3e7):
cd7cc35 feat(store): delete every record of one project in one transaction (Task D1, Run r1ec3b05e)
6e3cdbe feat(daemon): delete a project and its Polyclave-owned files (Task D2, Run r6d8d93c9)
71777c7 feat(ui): delete a project from Settings with a confirm step (Task D3, Run rb6740a3c)
0a44001 fix(project-delete): reject any paired-device token, allow orphan hidden projects, and normalize cleanup root (Fix round 1, Run r9a60f3e7)

What the job delivers:
- D1 (`cd7cc35`, refined in `0a44001`): `Store::delete_project` and `Store::project_live_work` in a single-writer transaction (`PRAGMA defer_foreign_keys = ON` + `pragma_foreign_key_check`), deleting all project-tied tables, clearing `source_run_id`/`source_turn_id`/`supersedes_id` on global `memory_items`, updating FTS via triggers, pruning project `change_log` rows and appending `ChangeTopic::ProjectDeleted` (`"project_deleted"`, added to `polyclave-proto` and regenerated in `proto.ts`). Refuses live work (non-terminal Run, running Hub turn, non-terminal PR gate, running/awaiting_user council) with `Error::ProjectLiveWork`, refuses cross-project memory references with `Error::ProjectReferenced`, and returns `Error::NotFound` only when no project-keyed table (`sessions`, `runs`, `tickets`, `councils`, `hidden_projects`, `project_settings`, `admission_policies`, `project_branch_cleanups`, `merge_branch_cleanups`, project/run `memory_items`) has that `repo_cwd`.
- D2 (`6e3cdbe`, refined in `0a44001`): `POST /api/settings/projects/delete` (local token only; any paired-device token—loopback or remote—gets 403; live work or cross-project reference gets 409 with reason; unknown gets 404). Serialized with Run admission via `RunManager::with_project_delete`. After store commit, drops in-memory Hub/session state and removes only Polyclave-owned paths under the state root (mirror computed from stored `repo_cwd` without canonicalizing a missing repo, attempt worktrees, `staging/<run>-a<n>.git`, `commit-stage/<run>-a<n>`, and Claude's encoded per-worktree project dir under isolated homes), refusing `..` escapes and symlinked parents/components inside the state root while handling symlinked state roots. Never touches the user's repository or `<state>/hub-homes/<vendor>`. Cleanup failures are logged and returned without rolling back the store. Startup branch cleanup skips deleted projects because their `runs` rows are gone.
- D3 (`71777c7`, refined in `0a44001`): `api.deleteProject` in `client.ts`; Delete + two-click destructive confirm dialog in Settings → Projects (including hidden projects), naming the project and path, stating that Polyclave records/mirror/worktrees are deleted while the repo is untouched; Cancel no-op; 409 refusal shown in-dialog; success prunes sidebar, Global Hub overview and Settings live without reload and moves selection to a visible session or Global Hub; zh-CN strings in `i18n.ts`; destructive-confirm section in `DESIGN.md`; `apps/polyclave-app/ui/tests/project-delete.mjs` at 1440 and 375 registered in `package.json`.

Tests:
- Reviewer sandbox (`rc79a07fa` at `0a44001`): `cargo fmt --check` clean; `cargo clippy --locked -p polyclave-store -p polyclaved --all-targets -- -D warnings` clean; `cargo test --locked -p polyclave-store --test project_delete`: 8 passed, 0 failed; `cargo test --locked -p polyclaved project_delete`: 4 passed, 0 failed; `cargo test --locked -p polyclaved cleanup`: 4 passed, 0 failed.
- Host check on `71777c7` (merge reviewer): UI `npx tsc --noEmit`, `npm run build`, and full `npm run test:browser` (including `project-delete.mjs`, `hidden-projects.mjs`, `sidebar-cleanup.mjs`, `i18n-zh-cn.mjs`, `chat-layout.mjs`, `markdown-safety.mjs`, `reviewer-sender.mjs`) all green; `scripts/privacy-scan.sh` (`c131fee..71777c7`) clean.
- Existing tests: none deleted, skipped, or weakened; `bins/polyclaved/src/hub_api/tests.rs` untouched (new daemon tests in `bins/polyclaved/src/hub_api/project_delete_tests.rs`).
- Pending on host / CI at `0a44001`: full `cargo test --locked --workspace`, final `scripts/privacy-scan.sh` (`c131fee..0a44001`), and native macOS + Windows CI on `lead/project-delete`.

Review:
- Round 1 `rbcc14cf7` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only`, `valid_review: true`): `VERDICT: REQUEST CHANGES` — Finding 1 (paired-device loopback token got 200 instead of 403), Finding 2 (orphan `hidden_projects` row returned 404), and nits (`DESIGN.md` heading `#` → `##`, symlinked state-root prefix in `project_cleanup.rs`). All fixed in `0a44001`.
- Round 2 `rc79a07fa` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only`, `valid_review: true`): `VERDICT: APPROVE WITH NITS` — all Round 1 findings verified fixed; no blocking issues (minor nit: single-line `UNION ALL` SQL string in `project_delete.rs`).

Hand check (pending merge reviewer):
- Settings → Projects at 1440 and 375 px (no horizontal overflow at 375).
- After merge, delete `p0b3-bash`, `p0b3-gh`, and `p0b4-free` through the UI, restart the daemon, and confirm the startup log no longer has a worktree-check failure for them.

Issues:
- Two initial D1 dispatches blocked with no changes (`rb9a7dac1` cross-project memory ownership rule; `r95926195` missing `ChangeTopic::ProjectDeleted` variant), both resolved as `fail` and settled via lead/reviewer detail decisions before `r1ec3b05e`. Ticket `t3cfea7fb` was extended from 6 to 8 Runs to accommodate the fix round and Round 2 re-review.
- Worker `Co-authored-by:` trailers in `cd7cc35`, `6e3cdbe`, `71777c7`, and `0a44001` used name only (no verified vendor email).

Cleanup:
- The lead started no processes; all builds and tests ran in Worker sandboxes or on the host.

Privacy scan:
- Clean on `c131fee..71777c7` (merge reviewer); final scan on `c131fee..0a44001` pending host/CI.

Not done:
- SSE live-sync across a second open browser tab on `ChangeTopic::ProjectDeleted` (the deleting tab updates immediately; other tabs sync on next refresh).

### Merge review (merge reviewer, 2026-12-09)

Verdict: merged into `main` by fast-forward at `dd80e01` (4 lead commits `cd7cc35..0a44001` plus Windows portability fix `dd80e01`).
- **Host gate (`0a44001`):** `cargo fmt --all -- --check` clean; `cargo clippy --locked --offline --workspace --all-targets -- -D warnings` clean; `cargo test --locked --offline --workspace` **780 passed, 0 failed** (including loopback, `sandbox-exec`, `test_hub`, and all 4 `project_delete_tests`); `proto.ts` in sync; UI `tsc --noEmit`, `npm run build`, and full `npm run test:browser` all green; `scripts/privacy-scan.sh` clean.
- **Windows CI fix (`dd80e01`):** initial Windows CI run (`48216791742`) passed macOS and failed Windows in `project_delete_tests` because `std::fs::canonicalize` keeps the `\\?\` verbatim prefix on Windows while `MirrorManager` uses `polyclave_os::canonical_real_path`. Aligned `project_cleanup.rs` and `project_delete_tests.rs` to `polyclave_os::canonical_real_path` (verified locally: `fmt`, `clippy`, `project_delete` 4/4, `cleanup` 4/4).
- **CI (`dd80e01`):** native macOS and Windows `check` (`48219216607`) green; `privacy-scan` (`48219216612`) green.
- **Reviews:** Round 1 `rbcc14cf7` (`claude` / `claude-sonnet-5-5` / `medium`) `REQUEST CHANGES`; Round 2 `rc79a07fa` (`claude` / `claude-sonnet-5-5` / `medium`) `APPROVE WITH NITS` (zero blocking findings).
- **Next:** rebuild UI and `polyclaved`, restart daemon when idle, close Ticket `t3cfea7fb`, and run live UI hand check at 1440 and 375 px (including deleting `p0b3-bash`, `p0b3-gh`, and `p0b4-free` through the UI and checking the restart log).

## 8.4a cli-daemon-lifecycle — daemon metadata, status/stop, mcp-lead autostart, and macOS launchd service (`lead/cli-daemon-lifecycle`)

Commits (on main @ fd8820d, from polyclave/rbd526d3b):
b143a89 feat(daemon): record daemon metadata and add status and stop subcommands (Task L1, Run rbd0a6755)
5f58f64 feat(mcp-lead): start the local daemon on demand when not running (Task L2, Run r5e6d0602)
a35e275 feat(daemon): add opt-in macOS launchd service management (Task L3, Run rbd526d3b)

What the job delivers:
- L1 (`b143a89`): writes private `<state>/daemon.json` (`{ pid, port, started_at }`, atomic temp+rename, no tokens) under `host.lock` and removes it on clean exit alongside `local-auth.token`. Adds `/api/health` and local-token-only `/api/shutdown` (rejecting any `AuthenticatedDeviceId` with `403`). Adds `polyclaved status [--json]` (checks lock, metadata, and authenticated loopback health; exits 0 running, 1 stopped/stale) and `polyclaved stop` (verifies held lock, valid metadata, and health PID match before requesting graceful shutdown and waiting for lock release; never signals an unrelated PID; cleans stale metadata when lock is free).
- L2 (`5f58f64`): `mcp-lead` starts a detached loopback daemon on demand when connection is refused or `local-auth.token` is missing while `host.lock` is free, redirecting stdout/stderr to private `<state>/daemon.log` and stripping `POLYCLAVE_TOKEN` / `POLYCLAVE_PRINT_TOKEN` from the child env. Polls boundedly for readiness and retries the request once; concurrent cold `mcp-lead` processes converge on the single daemon enforced by `host.lock`. Opt-out via `--no-autostart` or `POLYCLAVE_NO_AUTOSTART=1`; never autostart on HTTP 4xx/5xx or auth errors.
- L3 (`a35e275`): `polyclaved service install | uninstall | status [--plist-dir <dir>] [--no-load]`. On macOS, generates an XML-escaped `LaunchAgent` plist (`dev.polyclave.daemon.plist`, validated with `plutil`, never overwriting an existing plist, no token literals) and loads/unloads via `launchctl` unless `--no-load`. On non-macOS, prints a clear unsupported-OS message and exits non-zero.

Tests:
- Host check at `a35e275` (merge reviewer): `cargo fmt --check` clean; `cargo clippy --workspace --all-targets -D warnings` clean; `cargo test -p polyclaved --test cli_daemon_lifecycle`: 5 passed, 0 failed (running status/stop, stale metadata with unrelated live PID, single and concurrent `mcp-lead` autostart, service XML plist); `cargo test -p polyclaved lead_mcp_tests`: 16 passed, 0 failed; `scripts/privacy-scan.sh` (`fd8820d..a35e275`) clean.
- Reviewer sandbox (`r56380ba4`): `cargo fmt --check` clean; `cargo clippy --locked -p polyclaved --all-targets -- -D warnings` clean; `daemon::tests`, `service::tests`, `autostart_tests`: 3 passed, 0 failed; `cli_daemon_lifecycle -- service`: 1 passed, 0 failed.
- Existing tests: none deleted, skipped, weakened, or edited (`lead_mcp_tests.rs` required no edits because `AUTOSTART` defaults to false outside `lead_mcp_main`; `hub_api/tests.rs` untouched).
- Pending on CI at `a35e275`: native macOS + Windows CI (including Windows detached-spawn and non-macOS `service` exit paths) and full workspace gate.

Review:
- `r56380ba4` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only: true`, `valid_review: true`): `VERDICT: APPROVE WITH NITS`. Zero blocking findings. Non-blocking nits: (1) two concurrent cold starters can race after `host.lock` check before spawn (second exits cleanly via `host.lock` with a log line); (2) `service uninstall` aborts before removing the plist if `launchctl unload` fails on an unloaded agent; (3) `daemon.rs` and `service.rs` duplicate log-file setup; (4) `status` leaves stale `daemon.json` for `stop` to clean.

Hand check: none required (no UI change; `service install --no-load` and `mcp-lead` autostart are covered by real-binary tests).

Issues:
- Worker `Co-authored-by:` trailers in `b143a89`, `5f58f64`, and `a35e275` used name only (no verified vendor email).

Cleanup:
- The lead started no processes; all builds and tests ran in Worker sandboxes or on the host.

Privacy scan:
- Clean (`fd8820d..a35e275`, merge reviewer).

Not done:
- Nits 1–3 from `r56380ba4` (non-blocking; can be folded into 8.4c or a follow-up if needed).
- Jobs 8.4b (`cli-onboarding-tools`) and 8.4c (`cli-setup-and-package`) follow after 8.4a merges.

### Merge review (merge reviewer, 2026-12-09)

Verdict: merged into `main` by fast-forward at `8f480e7` (3 lead commits `b143a89..a35e275` plus Windows portability fix `8f480e7`).
- **Host checks (`a35e275` & `8f480e7`):** `cargo fmt --all -- --check` clean; `cargo clippy --locked --offline --workspace --all-targets -- -D warnings` clean; `cargo test --locked --offline -p polyclaved --test cli_daemon_lifecycle` **5 passed, 0 failed** (running status/stop, stale metadata with unrelated live PID, single and concurrent `mcp-lead` autostart, XML-escaped macOS LaunchAgent plist); `cargo test --locked --offline -p polyclaved lead_mcp_tests` **16 passed, 0 failed**; `scripts/privacy-scan.sh` clean.
- **Windows CI fix (`8f480e7`):** initial CI run (`48225407552`) passed macOS and failed Windows in `concurrent_mcp_leads_share_one_daemon` (`os error 32` `ERROR_SHARING_VIOLATION`) because `start_on_demand` unconditionally called `write_private_file(&log_path, b"")` on an existing `daemon.log` held open by a concurrently spawned daemon. Fixed by only creating `daemon.log` via `write_private_file` when absent and opening in append mode otherwise.
- **CI (`8f480e7`):** native macOS and Windows `check` (`48226945996`) green; `privacy-scan` (`48226945903`) green.
- **Review:** `r56380ba4` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only: true`, `valid_review: true`) `VERDICT: APPROVE WITH NITS` (zero blocking findings).
- **Next:** rebuild and sign `polyclaved`, restart daemon when idle, verify `polyclaved status --json` live, close Ticket `tcd35c2b9`, and draft the 8.4b `cli-onboarding-tools` work list.

## 8.4b cli-onboarding-tools — UI-less project onboarding, policy tools, and wait_runs attention (`lead/cli-onboarding-tools`)

Commits (on main @ c4e2eb9, from polyclave/r7010f64e):
8e99ce6 feat(mcp-lead): add project onboarding and policy tools (Task O1, Run r99efcc8c)
5ce70f9 feat(mcp-lead): surface attention items in wait_runs and add opt-in OS notifications (Task O2, Run r55710f73)
268b5fa test(mcp-lead): exercise UI-less onboarding, policy setup, dispatch and attention over stdio (Task O3, Run r7010f64e)

What the job delivers:
- O1 (`8e99ce6`): adds 7 `mcp-lead` tools in `bins/polyclaved/src/lead_mcp_tools.rs` backed by existing daemon HTTP routes with explicit MCP annotations, strict input validation, and token scrubbing: `register_project` (`POST /api/sessions`, `{ name, repo_cwd }`), `list_projects` (`GET /api/sessions` + `GET /api/settings/hidden-projects`), `set_project_hidden` (`PUT /api/settings/hidden-projects`), `get_review_policy` / `set_review_policy` (`GET/PUT /api/settings/review-policy`), and `get_repo_scm` / `set_repo_scm` (`GET/PUT /api/settings/repo-scm`).
- O2 (`5ce70f9`): enriches `wait_runs` with a structured `attention` array (flagging `needs_review`, unresolved `failed`, `interrupted`, timed-out still-running Runs, and PR gates in `awaiting_human_approval`/`scope_violation`/`escalated`/unresolved `failed`; degrades gracefully if `GET /api/pr-gates` returns 404/unavailable; preserves existing `completed` and `runs` shapes). Adds read-only `list_attention` (`GET /api/attention`). Adds opt-in OS notification (`notify: true` or `POLYCLAVE_CLI_NOTIFY=1`, default off) passing safe count-only text via argv (`osascript` `on run argv` on macOS, `notify-send` on Linux, fail-soft elsewhere, unit-tested via injectable seam).
- O3 (`268b5fa`): adds cross-platform real-path integration test `bins/polyclaved/tests/cli_onboarding.rs` driving `polyclaved mcp-lead` over stdio against a clean scratch state dir and git repo with no manual daemon start (8.4a autostart) and no browser: registers project, lists/hides/unhides, updates review and SCM policies, creates Ticket, queries `list_attention`, dispatches a fake-codex Run (`.cmd` on Windows, `sh` on Unix), asserts structured `wait_runs` `attention`, and verifies `status`/`stop` with a `Drop` cleanup guard.

Tests:
- Host early check on O1 (`8e99ce6`, merge reviewer): `cargo fmt --check` clean; `cargo clippy -p polyclaved --all-targets -D warnings` clean; `cargo test -p polyclaved lead_mcp_tests`: 20 passed, 0 failed; `scripts/privacy-scan.sh` (`c4e2eb9..8e99ce6`) clean.
- Reviewer sandbox (`rc37863f9` at `268b5fa`): `cargo fmt --check` clean; `cargo clippy --locked -p polyclaved --all-targets -- -D warnings` clean; `lead_tool_list`: 1 passed, 0 failed; non-loopback `lead_` unit tests: 13 passed (12 loopback-dependent mock tests blocked by sandbox `os error 1`).
- Authorized existing-test updates (merge reviewer, AGENTS.md rule 4): `lead_tool_list_sets_mcp_annotations` updated `12 → 19 → 20` with explicit annotation assertions for all 8 new tools, retaining all 12 original assertions unchanged; `lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing` gained a 404 mock branch for `/api/pr-gates` before call recording without removing or weakening any assertion. `bins/polyclaved/src/hub_api/tests.rs` untouched.
- Pending on host / CI at `268b5fa`: `cargo test --locked -p polyclaved lead_mcp_tests`, `cargo test --locked -p polyclaved --test cli_onboarding`, full `cargo test --locked --workspace`, `scripts/privacy-scan.sh` (`c4e2eb9..268b5fa`), and native macOS + Windows CI.

Review:
- `rc37863f9` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only: true`, `valid_review: true`): `VERDICT: APPROVE WITH NITS`. Zero blocking findings. Non-blocking nits: `Option<Option<String>>` in `PolicyInput`/`ScmInput`, `let _ = (...)` dead-field suppression, tool-list ordering.

Hand check: none required (no UI change; full stdio flow covered by `cli_onboarding.rs`).

Issues:
- Three initial O1 dispatches blocked with no changes (`rbdfea9a9` `register_project` schema; `r8eaeea14` `lead_tool_list_sets_mcp_annotations` exact count; `r9a3ea095` sandbox heredoc `/tmp` EPERM), all resolved as `fail`; Ticket `t45b417fe` was extended from 6 to 8 Runs (7/8 used).
- Worker `Co-authored-by:` trailers in `8e99ce6`, `5ce70f9`, and `268b5fa` used name only (no verified vendor email).

Cleanup:
- The lead started no processes; all builds and tests ran in Worker sandboxes or on the host.

Privacy scan:
- Clean on `c4e2eb9..8e99ce6` (merge reviewer); final scan on `c4e2eb9..268b5fa` pending host/CI.

Not done:
- Job 8.4c (`cli-setup-and-package`: `polyclaved setup`, packaged release tarball + Homebrew formula template, `docs/CLI-QUICK-START.md`, and clean-`HOME` packaged-artifact acceptance test) follows after 8.4b merges.

### Merge review (merge reviewer, 2026-12-09)

Verdict: merged into `main` by fast-forward at `268b5fa` (3 lead commits `8e99ce6..268b5fa`, zero fix commits needed).
- **Host gate (`268b5fa`):** `cargo fmt --all -- --check` clean; `cargo clippy --locked --offline -p polyclaved --all-targets -- -D warnings` clean; `cargo test --locked --offline -p polyclaved lead_mcp_tests` **23 passed, 0 failed**; `cargo test --locked --offline -p polyclaved --test cli_onboarding` **1 passed, 0 failed** (`onboarding_over_stdio_autostarts_and_stops_daemon`); `scripts/privacy-scan.sh` clean.
- **CI (`268b5fa`):** native macOS and Windows `check` (`48232101870`) both green on first push; `privacy-scan` (`48232101775`) green.
- **Review:** `rc37863f9` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only: true`, `valid_review: true`) `VERDICT: APPROVE WITH NITS` (zero blocking findings).
- **Authorized existing-test updates:** `lead_tool_list_sets_mcp_annotations` (`12 -> 19 -> 20`, retaining all 12 original assertions) and `lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing` (404 `/api/pr-gates` mock branch without weakening any assertion).
- **Next:** rebuild and restart `polyclaved` on `main`, close Ticket `t45b417fe`, and draft the 8.4c `cli-setup-and-package` work list.

## 8.4c cli-setup-and-package — polyclaved setup, CLI packaging, quick start, and spec-46 clean-HOME acceptance (`lead/cli-setup-and-package`)

Commits (on main @ 40bcd63, from polyclave/ra3c7817f + Windows lock_host fix):
- `c2fb527` `feat(daemon): add polyclaved setup to configure Claude Code and Codex MCP entries` (Task S1, Run `r93257cb9`)
- `1486f45` `build(cli): add CLI release tarball packager and Homebrew formula template` (Task S2, Run `r40ebd9ab`)
- `22faf57` `docs(cli): add CLI quick start and end-to-end clean-HOME acceptance test` (Task S3, Run `r313c34af`)
- `530bda3` `fix(cli): use setup --help in Homebrew formula test block` (Fix round 1, Run `ra3c7817f`)
- `1ee14dc` `fix(daemon): avoid truncating an open host.lock in lock_host on Windows` (Merge reviewer Windows CI fix)

What the job delivers:
- **S1 (`c2fb527`):** `polyclaved setup [--client claude|codex|all] [--label <label>] [--dry-run] [--yes] [--claude-config <path>] [--codex-config <path>]` resolving default paths directly from `HOME` / `USERPROFILE`, issuing a local CLI token (placeholder on `--dry-run`), updating Claude Code `.claude.json` and Codex `.codex/config.toml` (dependency-free section updater preserving comments and sibling entries, escaping Windows paths), printing a `<redacted>` token diff and requiring confirmation unless `--yes`, and writing atomically with `0600` private permissions.
- **S2 (`1486f45`, refined in `530bda3`):** executable `scripts/package-cli.sh` producing `polyclave-cli-<version>-<os>-<arch>.tar.gz` (containing `bin/polyclaved`, `install.sh`, `README.txt`) and `SHA256SUMS`; `packaging/homebrew/polyclave.rb` formula template with `polyclaved setup --help` in `test do`.
- **S3 (`22faf57`):** `docs/CLI-QUICK-START.md` linked from `README.md` and `README.en.md`, plus the cross-platform spec-46 clean-`HOME` end-to-end acceptance test (`packaged_setup_clean_home_dispatches_over_stdio`: packaged install → `setup --yes` → stdio MCP `register_project` → `create_ticket` → `dispatch_run` → `wait_runs` → `status`/`stop`, with no browser and no manual daemon start).
- **Windows `lock_host` fix (`1ee14dc`):** `bins/polyclaved/src/main.rs` `lock_host` now creates `host.lock` via `write_private_file` only when absent, eliminating Windows `ERROR_SHARING_VIOLATION` (`os error 32`) during concurrent `mcp-lead` autostart.

### Merge review (merge reviewer, 2026-12-09)

Verdict: merged into `main` by fast-forward at `1ee14dc` (4 lead commits `c2fb527..530bda3` plus Windows `lock_host` fix `1ee14dc`). Note: the lead hit its `agy-cli` individual quota right after `ra3c7817f` passed R1 verification, before posting the ready line; the merge reviewer inspected `530bda3` directly and completed the host gate, CI, and merge.
- **Host gate (`530bda3` & `1ee14dc`):** `cargo fmt --all -- --check` clean; `cargo clippy --locked --offline -p polyclaved --all-targets -- -D warnings` clean; `setup::tests` **3 passed, 0 failed**; `cli_daemon_lifecycle` **5 passed, 0 failed**; `cli_setup_and_package` **5 passed, 0 failed** (including `packaged_setup_clean_home_dispatches_over_stdio`); `scripts/privacy-scan.sh` clean.
- **Review:** `r246e47d7` (`claude` / `claude-sonnet-5-5` / `medium`, `review_only: true`, `valid_review: true`) `VERDICT: APPROVE WITH NITS` — single correctness finding (`polyclave.rb` `test do` running bare `polyclaved --help`) fixed in `530bda3`.
- **CI (`1ee14dc`):** native macOS and Windows `check` (`48241790529`) both green; `privacy-scan` (`48241790726`) green.
- **Milestone:** all 8.x jobs (`8.3 project-delete` + `8.4a/b/c cli-edition`) are now merged into `main`. **STOP** for the user's pre-Batch-9 full audit (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`); do not write a Batch 9 work list until the user says to continue.

## 2026-12-14 · Pre-Batch-9 documentation handoff

The [audit closeout](docs/superpowers/audits/batch8-9/closeout.md) supersedes the earlier pending-audit notice. Use the [design chapters](docs/superpowers/specs/v5/README.md) and [tracking index](docs/superpowers/plans/v5/README.md). Baseline 1a78d7f. The next planned capability is MiniMax Code discovery, followed by the historical C1 evaluation before a Manager appointment. Cross-agent identity is now in M01. No product code, model evaluation, role change, new Run, release or merge is part of this update. [NEXT.md](NEXT.md) retains the implementation hold.

## m00-docs — CLI quick start and product acceptance status

(Lead report from Hub `s51f53f46`, relayed in its ready line because the lead shell was read-only; appended by the merge reviewer.)

Commits (lead/m00-docs, built by the merge reviewer from the two Run results on main 23c881b; rebased onto main aa7121a at merge):
424c5d7 docs(cli): align the quick start with the real CLI commands and state directory (Task 1, Run r54f31a73, dsh deepseek-official/deepseek-flash)
e1b2c6a docs(product): bring the acceptance status in line with the verification table (Task 2, Run r591a9c4c, agy gemini-4-hydrogen-medium)

Tests: docs only; no code or test changes. Task 1's Worker sandbox could not run scripts/privacy-scan.sh; the merge reviewer ran it on the branch: clean.
Attribution: name-only lines for DeepSeek and Gemini in the commit bodies; no Co-authored-by (user, 2026-12-14). Future Gemini commits use the AGENTS.md identity (user, 2026-12-15).
Review: ra8d2239e (claude / claude-sonnet-5-5 / medium, review_only, valid_review true): APPROVE WITH NITS, no blockers.
Hand check: none (docs only).
Issues: none opened.
Cleanup: the lead started no processes.
Privacy scan: clean.

### Merge review (Claude, 2026-12-15): merged

- Task 1 checked against `bins/polyclaved/src/{setup,daemon,service,main}.rs`: the setup usage line, `MCP lead` default label, `~/.claude.json` and `~/.codex/config.toml` defaults, dry-run and confirm prompt, `status [--json]` output and exit codes (0 running, 1 stopped or stale), `POLYCLAVE_STATE_DIR` and the platform data-dir default, and the macOS-only `service` usage, plist name and `launchctl` all match. The installed `/opt/homebrew/bin/polyclaved` and `target/debug/polyclaved` predate 8.4, so their help could not be used; the check is against source.
- Task 2 checked against the README verification table: consistent. Follow-up nits, not blocking: line 45 counts `polyclaved mcp-lead` as passed, but the table only says it connects with its token; the old "installed WebView" item is dropped instead of being marked covered or pending.
- Rebased onto main (two docs commits had landed since 23c881b) and fast-forwarded; Run result branches and the job branch deleted.

## m00-product-nits — precise mcp-lead and WebView acceptance status

Commits (result branch polyclave/r58ecf1c9 @ 83f1534, based on main 79fbaab):
83f1534 docs(product): state the mcp-lead and WebView acceptance status precisely (Run r58ecf1c9, agy gemini-4-hydrogen-medium)

Changes: PRODUCT.md line 45 only: moved polyclaved mcp-lead out of the passed list and described it as the README verification table does (connects a lead client to the local daemon using its token; no separate pass claim in the table); listed installed WebView as pending and not covered by the table; kept desktop UI flows on real devices (approvals and settings, plus project-delete live UI hand check and spec-46 clean-HOME packaged acceptance on macOS and Windows CI). Nothing else changed.

Tests: docs only; no code or test changes. scripts/privacy-scan.sh 79fbaab: clean (Worker; origin/main absent in its worktree). Review confirmed added lines contain no private paths or secrets.
Attribution: subject as required; commit message contains the required line Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>; the harness also appended Run-Id: r58ecf1c9 after it.
Review: r503c9d8b (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) reviewed 79fbaab..83f1534: VERDICT: APPROVE WITH NITS. No blockers. Nits: the wording places project-delete live UI hand check and spec-46 clean-HOME packaged acceptance (CI) under "real devices" though the README table lists approvals and settings as real-device coverage; the trailing Run-Id trailer after the Co-authored-by line.
Hand check: none (docs only).
Issues: none.
Cleanup: lead started no processes; merge reviewer must build lead/m00-product-nits from polyclave/r58ecf1c9 @ 83f1534 because the lead shell is read-only.
Privacy scan: clean (Worker on 79fbaab..HEAD; review confirmed).
Not done: local lead/m00-product-nits branch creation (lead shell read-only).

### Merge review (Claude, 2026-12-15): merged

- Both nits from the m00-docs review are fixed against the README table: `polyclaved mcp-lead` is out of the passed list and described as the table does; installed WebView is listed as pending. Nothing else changed.
- Reviewer nit accepted as is: the sentence names CI explicitly for the spec-46 packaged acceptance, so it is not presented as a real-device result.
- The commit carries the Gemini co-author trailer (user, 2026-12-15); `Run-Id` sits in the same trailer block, which GitHub still parses.
- Fast-forwarded main from 79fbaab; the first Run rf2cf735f failed on an agy sign-in that the user's re-login fixed.

## m00-mmx-text — minimal verified mmx text path

Commits (result branch polyclave/ra88d6ed8 @ 7ad7b69, based on main 1266cf4):
7e19c52 feat(adapters): run a single mmx text request with an explicit model and a checked receipt (Task 1, Run raa3fda04, agy gemini-4-hydrogen-medium)
7ad7b69 test(adapters): add an opt-in real mmx acceptance check (Task 2, Run ra88d6ed8, agy gemini-4-hydrogen-medium)

Changes: crates/polyclave-adapters/src/minimax.rs and the lib.rs mod/re-export add run_text(req) -> Result<MmxReply, MmxError>: explicit binary path, messages on stdin via --messages-file -, host timeout, cancellation that kills and reaps the process group, a checked receipt (text, requested and returned model, stop reason, usage) and distinct errors Auth/Quota/Timeout/Cancelled/Network/Usage/BadOutput/ModelMismatch/Truncated/ToolRequest (the last three fail even on exit 0). --quiet is omitted because mmx 1.0.31 prints plain text instead of JSON when it is set. Task 2 adds an #[ignore] real check gated on POLYCLAVE_REAL_MMX=1 (binary from POLYCLAVE_REAL_MMX_BIN or a PATH scan).
Tests (Worker sandbox): fmt and clippy clean; mmx_text 10 passed, 1 ignored. Fake CLI is a /bin/sh wrapper exec'ing mmx-impl.sh with a long-lived sleep helper.
Review: rb60a98c7 (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) on 1266cf4..7ad7b69: VERDICT: APPROVE WITH NITS, no blockers.
Hand check: none (no UI change).
Not done (lead): host workspace tests, real mmx check, lead/m00-mmx-text branch (lead shell is read-only).

### Merge review (Claude, 2026-12-15): merged

- Host on lead/m00-mmx-text @ 7ad7b69: cargo fmt --check clean; clippy --workspace --all-targets -D warnings clean; workspace tests 814 passed, 0 failed.
- The tests catch regressions: with the process-group kill, the model check and the truncation check disabled, 4 tests fail (host timeout, cancel, model mismatch, truncated); restored afterwards.
- Real mmx check (user approved, subscription OAuth, region cn): the first run with max_tokens 16 returned Truncated("max_tokens"), because MiniMax-M4 emits a thinking block first; the work list's 16 was too small. Fixed by the merge reviewer in 7810e58 (real check only, 256). Second run passed: requested_model=MiniMax-M4 response_model=MiniMax-M4 usage input 13, output 10, cache_read 192. Receipt recorded in spec 31 (D31 table).
- Follow-ups, not blocking: a helper child that outlives a normal exit can keep a reader pipe open and hang the join; output over 16 MiB reports BadOutput rather than its own error; group kill falls back to child.kill when process_identity is None; the timeout test checks helper death only when the pid file exists. Real quota and rate-limit receipts and Windows remain unverified. Nothing is wired into Hub roles or Workers yet.
- Fast-forwarded main from 1266cf4; deleted lead/m00-mmx-text, polyclave/raa3fda04 and polyclave/ra88d6ed8.

## m00-mcode-acp — MiniMax-M4 as a read-only Reviewer through mcode acp

Commits (result branch polyclave/ra3448a30 @ c938949, based on main 018db99):
d0e5598 feat(adapters): drive mcode acp through the host ACP bridge (Task 1, Run rf4a5896f)
62e1c84 feat(hub): allow mcode as a read-only Reviewer (Task 2, Run re447dba5)
aede0c0 fix(hub): make the mcode review acceptance test finish with bounded waits (Run r162b5613)
c938949 fix(hub): make the mcode review acceptance test submit a valid review (Run ra3448a30)

Changes:
- Task 1: AcpAgent::{Agy,Mcode}; AcpBridgeOptions preserves agy args; mcode launches `<mcode> acp`, sets MINIMAX_DATA_DIR, strips MAVIS_DATA_DIR/MINIMAX_PROFILE/MAVIS_PROFILE/POLYCLAVE_MCP_TOKEN, refuses worktree-root .mcp.json; PermissionPolicy::Reviewer allows read/search/think and host MCP tools and cancels writes/shell-mutating/network/unknown; mcode_acp_reviewer uses verified_worker_command_for and a fixed Polyclave-owned isolated-homes/mcode data dir (no copy/link from ~/.minimax; unsigned error names MINIMAX_DATA_DIR=<dir> mcode login); model/reasoning set via ACP; fake mcode /bin/sh wrapper execs mcode-acp-runtime.py with a long-lived helper child; tests cover session/new exact MCP server+token/no other config read, prompt reply+final event, read allowed/write denied, cancel and timeout process-group reaping, .mcp.json refusal, unsigned error, and unchanged agy tests.
- Task 2: Vendor::Mcode and ProviderKind::McodeCli; MiniMax model mapping; no role defaults; no built-in Hub profile; Hub dispatch_task and lead MCP dispatch_run accept mcode only with review_only:true and refuse otherwise before a Run row exists; review verdict/valid_review rules same as other Reviewers; store schema CHECKs gain mcode_cli/mcode with a table-rebuild migration preserving existing rows (including review_only/reasoning_effort) and a migration test from current schema+rows; main.rs resolves mcode on PATH else ~/.minimax-code/bin/mcode; proto.ts regenerated; store.ts adds only vendorLabel mcode->MiniMax; no skills sync/council seat/worker capability/UI selector beyond compiler-required match arms; Vendor::Mcode gets its own Seatbelt profile (data dir read-write; launcher/release dir/Node readable-executable; worktree read-only for Reviewer; ~/.minimax denied) with a real sandbox-exec test, and mcode.rs documents that Reviewer read-only is enforced by the profile, not session/request_permission answers alone.
- Fixes: aede0c0 fixes the hub_api acceptance test deadlock with concurrent stdin/stdout pumping and bounded waits (every wait has a deadline; no fixed sleeps; cleanup does not hang); c938949 trims hub_api/tests.rs below 400 KB and makes the inline fake mcode send a valid submit_result (run_id, branch, four-section report ending VERDICT: APPROVE WITH NITS; checks isError) so the review_only Run gets status done, verdict APPROVE WITH NITS, valid_review true; the non-review refusal test keeps zero Runs.

Tests: review sandbox counts: polyclave-store 27 passed/0 failed; polyclave-adapters acp_bridge 29/0; polyclave-adapters mcode 64/0; worker mcode filter 2/1 (failure is the real nested sandbox-exec test unavailable in sandbox); polyclaved mcode 1/1 (failure is sandbox loopback EPERM); scripts/privacy-scan.sh 018db99 clean; hub_api/tests.rs is 399,875 bytes. Worker sandbox counts: proto+store 111/0, acp_bridge 29/0, mcode seatbelt/capabilities tests 1/0 each, non-review refusal 1/0. Host-only still pending: hub_api mcode_review_only_run_dispatches_to_fake_mcode_and_returns_valid_verdict (host caught the failure on aede0c0; c938949 is the fix), real sandbox-exec mcode profile test, polyclave-core --test worker, full workspace, UI tsc/build/test:browser, native CI, and Task 3 real mcode review.
Review: ra994acc8 (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) on aede0c0: REQUEST CHANGES, privacy scan failed on hub_api/tests.rs over 400 KB; fixed in c938949. r35813c72 (same, valid_review true) on c938949: APPROVE WITH NITS, no blockers. Non-blocking nits: hub_api/tests.rs has only 125 bytes of headroom under 400 KB; inline Python wrapper is long; Task 3 real check pending.
Issues: earlier Task 2 Runs r079f0fe8 and r64d0aba2 stopped on missing allowed paths (Vendor match sites; store schema CHECKs), resolved fail and superseded by a new Ticket; review Run rc7618cfe was cancelled while hung on the test and resolved fail; the host verified the hang fix in aede0c0, then found the test still failed with "no accepted result after 2 corrections", fixed in c938949. The polyclave-core --test worker hang seen in the Worker sandbox at worker.rs:463 is a loopback-sandbox limitation (pre-existing; that file is unchanged).
Cleanup: lead started no processes; Workers ran in sandboxes and never ran real mcode; merge reviewer must build lead/m00-mcode-acp from polyclave/ra3448a30 @ c938949 because the lead shell is read-only.
Privacy scan: clean (scripts/privacy-scan.sh 018db99).
Not done: Task 3 real mcode check (merge reviewer, host, with the user's go); full host gate, UI checks, native CI, full workspace tests.

### Merge review (Claude, 2026-12-15): merged

- Rebased onto main 7220586 by cherry-pick (baec014, 7e34031, 74d998b, 3557fce); code identical to polyclave/ra3448a30 @ c938949. All four commits carry the Gemini co-author trailer.
- Host gate found one failure the sandboxes could not run: worker_seatbelt_profile_text_remains_unchanged_after_shared_builder (in main) pins the Claude profile text, and Task 2 added ~/.minimax to every vendor's sensitive read denials. Merge reviewer commit adds that one deny entry to the expected text (stricter, nothing removed), with the test named in the body.
- Host after that fix: cargo fmt --check clean; clippy --workspace --all-targets -D warnings clean; workspace tests --no-fail-fast 825 passed, 0 failed (including mcode_review_only_run_dispatches_to_fake_mcode_and_returns_valid_verdict in about 15 s, and the real sandbox-exec mcode profile test); generated proto.ts unchanged after build; UI tsc --noEmit and npm run build pass; privacy scan clean. npm run test:browser did not run: the Playwright browser is not installed on this host (environment, not this change; the UI change is one vendorLabel and the regenerated proto).
- Regression check: disabling the review_only guard (runs.rs and lead_mcp_tools.rs) fails mcode_non_review_dispatch_is_refused_and_creates_no_run; making the worktree writable for mcode fails both mcode seatbelt tests. Restored.
- Migration on a backup copy of the live database: Store::open migrated runs and provider_profiles to the new CHECKs; 535 runs (83 review_only), 9 provider profiles, 536 sessions, 125 tickets and 2203 messages unchanged; run and provider rows hash-identical to the live database; integrity_check ok; foreign_key_check clean; the runs indexes are rebuilt; a second open is a no-op. The live database migrates when the daemon is rebuilt and restarted (it still runs the 12-09 build).
- Not verified (Task 3, real mcode): login in the isolated data dir, model and reasoning ids over ACP, quota source, and whether the real mcode launcher needs to write under ~/.minimax-code (the profile does not allow it).
- Follow-ups: hub_api/tests.rs has about 125 bytes left under the 400 KB privacy-scan limit, so the next test added there must split the file first; the inline Python wrapper in that test is long.
- Fast-forwarded main; deleted lead/m00-mcode-acp and polyclave/rf4a5896f, re447dba5, r162b5613, ra3448a30.

### m00-mcode-acp Task 3: real mcode review (Claude, merge reviewer, 2026-12-15)

- Daemon rebuilt from 94edb8e and restarted (the old 12-09 build stopped cleanly with no active Runs; the live database was backed up first to /tmp/polyclave-hc/mcode-acp/pre-restart.sqlite). The live database migrated: 535 runs and 125 tickets kept, integrity_check ok.
- The user signed in once with MINIMAX_DATA_DIR set to the isolated data dir (cn region); ~/.minimax was not touched.
- First Run r9223ed05 (ticket tedfd2f4c): failed 1.6 s after start, before any model call. The mcode 0.8.8 launcher writes <install prefix>/.mcode-active/<pid>.json first, and the Reviewer profile allowed no write there. Fixed in 829a6c3 (merge reviewer, user's request): mcode_active_dir finds that directory from the install.json above the launcher, and only it becomes writable. Two new tests, including a real sandbox-exec test that fails without the fix. Host: fmt and clippy clean, workspace 827 passed / 0 failed, privacy scan clean.
- Retry r94bb7395 (ticket t54c395fc): MiniMax-M4, default effort, about 2 minutes, attempt 1 with 0 corrections, status done, verdict APPROVE with all four report sections. Its one write probe in the worktree root got "Operation not permitted"; the worktree has no changes. Note: the sandbox also blocks /tmp and a Cargo target dir, so an mcode Reviewer cannot run cargo test and says so in its report.
- Not visible in Polyclave: token usage and which quota paid; check the MiniMax account side.
- Task 3 passed. mcode may be used for review_only Runs on a daemon built at or after 829a6c3.

## m00-mcode-worker — MiniMax-M4 as a coding Worker through mcode acp

Commits (result branch polyclave/r527b30b0 @ b51c5cf, based on main f6d24b7):
99c3b36 test(hub): split the hub_api tests before the file reaches the size limit (Task 1, Run r4822dcb1)
a860ab2 feat(adapters): drive mcode acp as a coding Worker (Task 2, Run r66cb3a11)
b51c5cf feat(hub): allow mcode as a coding Worker (Task 3, Run r527b30b0)

Changes:
- Task 1: pure move of gate/vendor/mcode tests from hub_api/tests.rs into hub_api/gate_and_vendor_tests.rs with module line in hub_api.rs; shared helpers made pub(super); no test renamed, changed, removed or skipped; test attribute count 123 before and after (92 + 31); file sizes tests.rs 276,716, gate_and_vendor_tests.rs 129,009, hub_api.rs 215,823 bytes.
- Task 2: mcode_acp_worker beside mcode_acp_reviewer sharing mcode_acp_command; Worker policy with staging tmp add_dir and ctx.thread resume id; Seatbelt profile: Worker worktree writable with worktree/.git still denied, plus data dir, staging tmp, scratch and .mcode-active; Reviewer unchanged (worktree read-only); ~/.minimax denied for both; mcode.rs documents per-role writes; adapter Worker-vs-Reviewer permission test and seatbelt profile tests added.
- Task 3: runner launches mcode_acp_worker for non-review and mcode_acp_reviewer for review_only; removed review_only-only refusals in crates/polyclave-core/src/runs.rs and bins/polyclaved/src/lead_mcp_tools.rs; old test mcode_non_review_dispatch_is_refused_and_creates_no_run replaced by mcode_non_review_dispatch_runs_worker_and_lands_result_commit (commit body names the old test and cites the user's 2026-12-15 decision); fake mcode fixture gained FAKE_MCODE_MODE=worker; new core test asserts 3 worker and 3 reviewer invocations; review_only mcode test still passes; every wait bounded (30s/35s wait_idle, 15s get_run, 5s helper reap, 10s close).

Tests: Worker sandbox: cargo fmt --check and clippy --workspace --all-targets -- -D warnings passed; polyclave-core --lib 41/0; core worker policy test 1/0; mcode acp_bridge 6/0; scripts/privacy-scan.sh a860ab2 clean. Review sandbox: static review only; combined cargo fmt/clippy/tests did not complete within 600s and produced no output, so no test counts are claimed; static test attribute count 123 = 92 + 31; UI checks not run. Reviewer ran scripts/privacy-scan.sh f6d24b7 clean. Host-only pending: hub mcode Worker test (loopback + cargo build of polyclaved), hub mcode review_only test (loopback), 4 nested sandbox-exec mcode profile tests including mcode_worker_seatbelt_allows_worktree_data_dir_and_active_dir_and_blocks_git_install_and_minimax, full workspace tests, UI tsc/build/test:browser, CI, and the Task 4 real check.

Review: rde3402d9 (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) over f6d24b7..b51c5cf: APPROVE WITH NITS, no blockers. Follow-up nits: helper reap busy-spins on yield_now for up to 5s; mcode_worker_writable inferred from --permission-policy worker args (tests pin both sides); seatbelt probe does not directly probe staging tmp/scratch; mutation checks for permission/seatbelt tests left to the host.

Issues: old test name remains in a historical HANDOFF note; expected and no change made. Ticket t8256b3c4 has used 4/6 Runs, leaving 2 for a fix.

Cleanup: lead started no processes; Workers ran in sandboxes and never ran real mcode; merge reviewer must build lead/m00-mcode-worker from polyclave/r527b30b0 @ b51c5cf because the lead shell is read-only.

Privacy scan: clean (scripts/privacy-scan.sh f6d24b7, reviewer; a860ab2, Worker).

Not done: full host gate, full workspace tests, UI checks, nested sandbox-exec mcode Worker probe, hub fake-mcode Worker and review_only tests, mutation checks, native CI, Task 4 real mcode Worker check.

### Merge review (Claude, 2026-12-15): merged

- Rebased onto main d52dff2 (docs only since f6d24b7) by cherry-pick; code identical to polyclave/r527b30b0 @ b51c5cf. All three commits carry the Gemini co-author trailer; b51c5cf names the replaced main test and gives the user's decision.
- Host found one failure the Worker sandbox could not show: mcode_acp_worker_builds_confined_command_with_worker_policy_add_dir_and_resume (written in this job) compared the add-dir with /var/... while production returns the canonical /private/var/... path. Fixed in the merge reviewer's commit (canonical path in the expectation).
- Host after that: cargo fmt --check clean; clippy --workspace --all-targets -D warnings clean; workspace --no-fail-fast 832 passed, 0 failed, including the real sandbox-exec Worker and Reviewer profile tests and mcode_non_review_dispatch_runs_worker_and_lands_result_commit; UI untouched; privacy scan clean. Task 1 kept the polyclaved bin test count at 209; hub_api/tests.rs is now 276,716 bytes.
- Mutation checks: keeping the worktree read-only for the mcode Worker fails both Worker seatbelt tests; making the runner launch only the Reviewer fails the hub_api Worker test and the core policy test. Restored.
- Review nits accepted as follow-ups: the helper-reap wait spins on yield_now (bounded at 5 s); the profile infers the Worker role from the bridge's --permission-policy argument (the policy and profile therefore cannot disagree, but an explicit role would read better); the real sandbox probe does not write staging tmp or scratch.
- Fast-forwarded main; deleted lead/m00-mcode-worker and polyclave/r4822dcb1, r66cb3a11, r527b30b0. Task 4 (real launch check) follows.

### m00-mcode-worker Task 4: real mcode Worker launch check (Claude, merge reviewer, 2026-12-15)

- Daemon rebuilt from d64c828 and restarted with no active Runs.
- Run re3003838 (ticket t0bb3e17b): MiniMax-M4 through mcode acp as a coding Worker, default effort, about 2 minutes, attempt 1 with 0 corrections, status done, result commit 4344cd7 through host staging, inside the allowed path.
- In its sandbox M4 compiled and ran cargo test (the worktree target dir is writable); fmt was clean. Refused writes it reported: /private/tmp (tempdir_in in the sandbox test fixture, as for every vendor, so nested sandbox tests stay host-only) and a content search under ~/.minimax (denied as intended). No refusal blocked its task.
- Its change (the review's nit 3: staging tmp and scratch writes in the Worker sandbox probe) passes on the host; landed on main with MiniMax-M4 named in the body.
- Task 4 passed. mcode may be used as a Worker.

## m00-mcode-hub — MiniMax-M4 as Hub, Manager, PR Gate reviewer and council seat

Commits (result branch polyclave/r6610cc2c @ 57de70d, based on main 3c15edb):
2790fa4 feat(hub): run mcode as a CLI Hub through the ACP bridge (Task 1, Run rdaab2273)
847d884 feat(hub): offer mcode as PR Gate reviewer, council seat and role choice (Task 2 partial, Run rcad1ba32, accepted to continue)
57de70d fix(hub): finish the mcode Task 2 store schema, migration and checks (Task 2 continuation, Run r6610cc2c)

Changes:
- Task 1: SupervisedCli::prepare_launch drives mcode Hub and Manager turns through the ACP bridge with AcpAgent::Mcode, data dir hub-homes/mcode, scratch cwd, PermissionPolicy::HostToolsOnly, host MCP server only via session/new, model from claim unless empty/default, strict_resume with native thread; env sets MINIMAX_DATA_DIR and POLYCLAVE_MCP_TOKEN and strips MAVIS_DATA_DIR/MINIMAX_PROFILE/MAVIS_PROFILE; refuses scratch .mcp.json; unsigned Hub home error names `MINIMAX_DATA_DIR=<home> mcode login --region cn`; builtin-mcode (kind mcode_cli) seeded and role presets accept mcode for every role without making it default; Hub::process dispatches mcode_cli; fake-mcode Hub test through the supervisor covers single host MCP server, host tool permission allowed and other cancelled, reply text in session, second turn session/load resume without session/new, Manager turn, and cancel reaping runtime+helper.
- Task 2: one-shot mcode PR Gate reviewer via generalized run_acp_one_shot/run_mcode_one_shot with DenyAll, Hub home, same timeout/cancel/outcome parsing; fake-mcode review outcome test plus stalled-fake timeout/group-reap test; council mcode seat; UI adds mcode/MiniMax to settings.ts role-preset vendor list and flows.ts Worker vendor and reviewer vendor lists; browser test role-presets-review-modes.mjs selects MiniMax, checks saved values, dispatch POST vendor mcode, and no horizontal overflow at 1440 and 375; stage2 council_proposals.vendor and pr_reviews.reviewer_vendor CHECKs gain mcode in create statements and rebuild near line 2534; writer.rs adds idempotent table-rebuild migrations upgrade_council_proposals_vendor and upgrade_pr_reviews_vendor preserving all rows; store.rs migration test opens old CHECKs+rows, keeps rows and foreign keys, accepts mcode, and reopening is idempotent; PLAN-ISSUES entry for rcad1ba32 marked resolved (main 1b8b092).

Tests: Review sandbox: cargo fmt --check clean; clippy --workspace --all-targets -- -D warnings clean; polyclave-store 27 passed/0 failed plus smaller test binaries (1, 8, 1 passed); polyclave-hub --lib mcode/council 9/0; polyclave-hub full 178 passed/64 failed (loopback/git/sandbox tests only); polyclaved mcode 4 passed/2 failed (both fake-mcode dispatch tests on loopback EPERM only); scripts/privacy-scan.sh 3c15edb clean; hub_api test files under 400 KB (tests.rs ~277 KB, gate_and_vendor_tests.rs ~151 KB). Worker sandbox Task 2 continuation: fmt/clippy clean, store tests including migration test passed, PLAN-ISSUES resolved. Host-only pending: full polyclaved suite and workspace tests, UI tsc/build/test:browser, loopback and nested sandbox-exec tests, and Task 3 real Hub turn + one-shot PR Gate review with hub-homes/mcode login.

Review: r35431040 (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) over 3c15edb..57de70d: APPROVE WITH NITS, no blockers. Follow-ups: infer_vendor maps profile id/base URL containing minimax/mcode to Vendor::Mcode (unrequested heuristic; affects labelling and stored proposal/review vendor only; drop the heuristic and keep explicit vendor column mapping if desired); PR Gate reviewer vendor list gains mcode without a browser assertion; two fake-mcode dispatch tests, loopback tests and UI checks are host-only; PLAN-ISSUES prose says pr_gate_reviews while the table is pr_reviews.

Issues: rcad1ba32 stopped on stage2 CHECK constraints outside allowed paths; allowed paths were extended on main 1b8b092, partial result 847d884 accepted, and Task 2 continued in 57de70d. Old ticket t20f8600e closed cancelled; ticket tf1f41ea4 has one spare Run.

Cleanup: lead started no processes; Workers ran in sandboxes and never ran real mcode; merge reviewer must build lead/m00-mcode-hub from polyclave/r6610cc2c @ 57de70d because the lead shell is read-only.

Privacy scan: clean (scripts/privacy-scan.sh 3c15edb, reviewer).

Not done: full host gate and workspace tests, UI checks (hand check at 1440 and 375 is the merge reviewer's), loopback/nested sandbox-exec tests, Task 3 real mcode Hub turn and PR Gate review.

### Merge review (Claude, 2026-12-16): merged

- Rebased onto main 1b8b092 (docs only since 3c15edb) by cherry-pick; code identical to polyclave/r6610cc2c @ 57de70d. All three commits carry the Gemini co-author trailer.
- Host: cargo fmt --check clean; clippy --workspace --all-targets -D warnings clean; workspace --no-fail-fast 842 passed, 0 failed, including every mcode Hub, one-shot reviewer, council and migration test; generated proto.ts unchanged; UI tsc --noEmit and npm run build pass; privacy scan clean. npm run test:browser did not run (no Playwright browser on this host); the browser hand check below covers the changed controls.
- Early check of Task 1 (2790fa4) on the host: 837 passed. Mutation: switching the mcode Hub to PermissionPolicy::Worker fails mcode_hub_prepare_launch_uses_acp_bridge_for_hub_and_manager and the supervisor end-to-end test (the latter only at its 305 s deadline; follow-up: fail fast).
- Migration on a backup copy of the live database: council_proposals and pr_reviews rebuilt with mcode in their CHECKs; runs 546, sessions 547, councils and pr_gates unchanged; integrity_check ok; foreign_key_check clean; a second open is a no-op. The live tables match the rebuilt column lists and have no indexes; both are empty today.
- Hand check in the browser on a scratch daemon (port 4391, state under /tmp/polyclave-hc/mcode-hub, its own test token): at 1440 px every role preset vendor list shows MiniMax; saving Hub = MiniMax stored role_presets hub|mcode and survived a reload. At 375 × 812 the settings form shows MiniMax with no overflow (the settings nav scrolls sideways by design). The Dispatch Worker vendor control wraps its five options onto two lines inside the dialog with no overflow, and MiniMax becomes the checked option when clicked. Scratch daemon stopped.
- Review nit on infer_vendor (ids or URLs containing minimax map to mcode) accepted: it follows the existing deepseek → dsh rule.
- Fast-forwarded main; deleted lead/m00-mcode-hub and polyclave/rdaab2273, rcad1ba32, r6610cc2c. Task 3 (real Hub turn and PR Gate review) follows.

### m00-mcode-hub Task 3 real check (Claude, 2026-12-16): Hub passed; PR Gate found two defects

Scratch Hub session `sd4cea50f` on `/tmp/polyclave-hc/mcode-hub/real-repo`, daemon built from main.

- **Profile fix first (ea20679).** The live database could not switch a Hub to mcode: `builtin-mcode` is also the id a Worker Run inserts with an empty model list, so the seeding was ignored. ea20679 seeds `["default","MiniMax-M4"]` and fills an empty row; new store test fails without it. Note: mcode's own default model is MiniMax-M3.1-Flash, so "default" on any mcode role means M3.1-Flash, not M4.
- **Hub: passed.** Turn 1 (36 s) read README.md through the host tools and answered; turn 2 (8 s) answered from context and resumed the stored native thread `mvs_73b6…` (hub_provider_threads). mcode's llm-call log shows model MiniMax-M4.
- **Worker on the way:** the first mcode Run rb4f35660 stopped correctly because the scratch repo had no git identity (my setup); r7b297c6b then finished in 60 s. A PR Gate on it was refused, correctly: author and reviewer are both MiniMax.
- **PR Gate g76459b2b** (dsh Worker r1b9bb44a, mcode reviewer MiniMax-M4): escalated after 90 s with no review row and no detail. mcode's session log shows a sound review (it ran git to check the diff and returned `revise`, rightly: my dsh instructions differed from the ticket goal), so two defects, not the model:
  1. **Permission policy not applied to mcode (security).** `mcode acp` has a config option `permissionMode` (default/auto/bypassPermissions), defaulting to `auto`. The bridge never sets it, so mcode approves its own tools: the runtime log shows `bash`, `read`, `glob` decided `auto allow` by mcode core and zero `session/request_permission` calls, in the Hub turns and in the review. PermissionPolicy (Worker/HostToolsOnly/Reviewer/DenyAll) is never consulted for mcode. Hub, Worker and Reviewer still run under Seatbelt; the PR Gate one-shot (`run_acp_one_shot`) has no sandbox, so an mcode PR Gate reviewer has an unsandboxed shell as the user. Fix: set `permissionMode=default` after session/new and session/load, fail closed if refused, and test with a fake mcode that runs tools unless the mode is set; consider the sandbox for the one-shot too. No preset or review seat uses mcode today.
  2. **Review reply not parsed.** The bridge's text is every text chunk of the turn ("I'll verify the diff…" before tool calls, then the JSON), and `parse_review_outcome` needs the whole reply to be JSON, so it fails, retries once and escalates without saving the review or a reason. Fix: take the final JSON object (council's `extract_json_candidate` only strips fences, so it does not do this either), and record the parse failure as the gate's status_detail.
- Missed in my merge review of m00-mcode-hub: the unit tests use a fake mcode that sends request_permission, which the real one in auto mode never does.
- Cleanup: scratch ticket t8ed37d4a cancelled; scratch session left in place (hidden project candidates: real-repo, repo).

### m00-mcode-perm Task 2 follow-up note

- One-shot reviewers (`agy` and `mcode` via `run_acp_one_shot` in `bins/polyclaved/src/hub_api.rs`) still have no Seatbelt sandbox. With Task 1 (`permissionMode=default`), `mcode` can no longer run tools without asking and `DenyAll` refuses them, but adding a Seatbelt sandbox for one-shot reviewers remains a follow-up.

## m00-mcode-perm — mcode default permission mode and final-JSON review parsing

Commits (result branch polyclave/r45f29d3e @ 1a364a3, based on main 02fe92b):
a10cdf4 fix(adapters): put mcode in default permission mode so Polyclave decides every tool (Task 1, Run r72bf6b39)
1a364a3 fix(hub): take the final JSON of a one-shot review and record parse failures (Task 2, Run r45f29d3e)

Changes:
- Task 1: AcpAgent::Mcode now sets permissionMode=default through session/set_config_option right after session/new and session/load/resume, before any session/prompt, reading the option from configOptions when present; missing option, call error, or returned value not default fails closed with an error naming mcode permission mode, and no prompt is ever sent in auto/bypassPermissions. Other agents unchanged. Fake mcode now starts in auto and auto-executes tools without session/request_permission unless permissionMode was set to default; bridge tests prove DenyAll/HostToolsOnly refuse non-host tools and fail if the enforcement is removed, and that missing/rejected/stay-auto options get no prompt. Existing mcode Worker supervisor behavior stays under Worker policy.
- Task 2: pr_gate.rs extract_last_json_object accepts the last top-level JSON object (or fenced json block) with a verdict field after narration/tool output/prose braces; parse_review_outcome and execute_review_chunk_with_mandate use it, and council parse_proposal_payload shares the extractor. A reviewer reply that still cannot be parsed after retry escalates with status_detail naming reviewer vendor and model and stores no review row, in both per-run and job-branch gates (escalate now calls set_pr_gate_escalated_detail). New hub_api tests cover narration + tool call + JSON storing the verdict, and no-JSON escalating with vendor+model detail and zero reviews. HANDOFF notes that one-shot reviewers still have no Seatbelt sandbox (DenyAll now refuses their tools after Task 1).

Tests: Review sandbox: cargo fmt --check clean; clippy --workspace --all-targets -- -D warnings clean; cargo test -p polyclave-adapters --test acp_bridge mcode: 8 passed/0 failed; cargo test -p polyclave-adapters --test worker mcode: 3 passed/4 failed (the 4 failures are nested sandbox-exec/tmp PermissionDenied, host-only); cargo test -p polyclave-hub council: 7/0; cargo test -p polyclave-hub: 179/64 (failures are loopback/sandbox Transport/PermissionDenied, host-only); cargo test -p polyclaved takes_last_json: 1/0; cargo test -p polyclaved mcode_one_shot: 4/0; full polyclaved suite did not finish in the sandbox. scripts/privacy-scan.sh 02fe92b: clean (reviewer; origin/main absent so pass the base explicitly). hub_api tests.rs is ~276 KB, under 400 KB. Host-only pending: 4 sandbox-exec mcode worker tests, loopback pr_gate/scm hub tests, full polyclaved suite and workspace tests, CI, and Task 3 real mcode check.

Review: r7f13a6e0 (claude / claude-sonnet-5-5 / medium, review_only, valid_review true) over 02fe92b..1a364a3: APPROVE WITH NITS, no blockers. Follow-ups: the no-readable-value fail-closed branch has no dedicated test; execute_review_chunk_with_mandate maps any Error::Protocol (including provider failure) to the "could not be parsed" wording (cosmetic); parse_review_outcome is cfg(test)-only while production uses the same extractor plus parse_review_outcome_value.

Issues: none blocking. Task 3 (real mcode check) belongs to the merge reviewer; until merge do not choose mcode as PR Gate reviewer or council seat.

Cleanup: lead started no processes; Workers ran in sandboxes and never ran real mcode; merge reviewer must build lead/m00-mcode-perm from polyclave/r45f29d3e @ 1a364a3 because the lead shell is read-only.

Privacy scan: clean (scripts/privacy-scan.sh 02fe92b, reviewer).

Not done: full host gate/workspace tests, 4 nested sandbox-exec mcode worker tests, loopback hub tests, full polyclaved suite, CI, and Task 3 real mcode check.

### Merge review (Claude, 2026-12-16): merged

- Rebased onto main a2e1205 (docs only since 02fe92b) by cherry-pick; code identical to polyclave/r45f29d3e @ 1a364a3. Both commits carry the Gemini co-author trailer and their Run-Id.
- Host: cargo fmt --check clean; clippy -D warnings clean; workspace --no-fail-fast 849 passed, 0 failed; generated proto.ts unchanged; privacy scan clean.
- Early check of Task 1 (a10cdf4): 8/8 mcode acp_bridge tests pass; skipping `enforce_mcode_default_permission_mode` at runtime fails 5 of them. Real mcode 0.8.8 probe (no model call): `session/set_config_option permissionMode=default` returns `configOptions` with currentValue `default`, the shape the fail-closed check reads.
- Task 2 mutation: making `extract_last_json_object` accept only a whole-reply JSON object fails `mcode_one_shot_review_with_narration_and_tool_call_stores_verdict`. The no-JSON test checks the new status_detail and stays green under that mutation, as expected.
- Review Run r7f13a6e0 (claude-sonnet-5-5, medium): APPROVE WITH NITS, no blockers. Its note that the sandbox-exec mcode Worker tests could not run in its sandbox is covered by the host run above, where they pass.
- Follow-up kept: Seatbelt for one-shot reviewers (agy and mcode). Task 3 (real M4 Hub turn and PR Gate review) follows.

### m00-mcode-perm Task 3 real check (Claude, 2026-12-16): parsing fixed; the permission premise was wrong

Daemon rebuilt from main c533e57 and restarted. Scratch Hub `sd4cea50f`, scratch repo `/tmp/polyclave-hc/mcode-hub/real-repo`.

- **Hub turn: passed.** 22 s, correct answer, same native thread `mvs_73b6…`. mcode's log shows `permission_mode default`; the turn used only host MCP tools.
- **PR Gate: review stored.** dsh Worker r1be93c6f added NOTES.md; gate gc885aea5 with reviewer mcode MiniMax-M4 stored an `approve` review with full sections in 38 s and moved to `awaiting_human_approval` (left unapproved; scratch ticket t157799f3 closed). The Task 2 parse fix works on the real reply.
- **Permission mode `default` is not enough (my error in the m00-mcode-perm premise).** In that review the first `bash` call was sent to Polyclave as `session/request_permission` and denied (`blocked`, DenyAll), but the following `bash` calls (`git diff`, `git grep`, `echo`) were allowed by mcode itself (`core.decision allow`, "Default fast-allow: first word … is non-deletion", category `pureReadFastAllow`). mcode 0.8.8's fast-allow set (`Pes` in chunk-4MUSMSAM.js) includes `cat`, `sed`, `find`, `grep`, `git`, `gh`, `bash`, `sh`, `npm`, `npx`, `cargo`, `make`, `kill`, `mkdir`, `touch`, `tar`, `sqlite3`, `printenv` and more. So in `default` mode Polyclave decides only what mcode's own checks send to it. Hub, Worker and Reviewer stay inside Seatbelt. The PR Gate one-shot reviewer (and anything else on `run_acp_one_shot`) has no sandbox, so an mcode reviewer can still read any file the user can (`cat`, `printenv`) and run `git`/`gh` as the user.
- Small defect: a second `POST /api/pr-gates/<run>/run` on a run whose per_run gate is escalated returns 500 `internal`; it should be a 409 that says per_run gates cannot be rerun.
- Until the one-shot reviewer runs under Seatbelt (or mcode can be told to ask for every tool), mcode must not be a PR Gate reviewer or council seat. The Seatbelt follow-up is now blocking for those roles.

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
