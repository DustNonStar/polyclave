# HANDOFF archive — 8.2 Hub chat, agy ACP, 8.3 project delete, 8.4 CLI edition (2026-12-08 – 12-09)

Moved verbatim from `HANDOFF.md` on 2026-12-16 (merge reviewer). Index: [`HANDOFF.md`](../../HANDOFF.md).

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
