# Polyclave v5 — hub hygiene: desktop PUTs, closing failed Runs, withdrawing queued messages, turn timeouts, orphan processes, and the token in the log

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** seven defects the merge review and the user found around the Hub, in the order the user gave; the first one blocks every desktop write today, and the seventh buries every Hub reply under a pile of Run cards.

**Architecture:** the CORS gate and the resolve route live in `bins/polyclaved`; the resolution rules and the queued-message queue live in `crates/polyclave-core` and `crates/polyclave-store`; the Hub turn timeout lives in `crates/polyclave-hub`; process cleanup lives in `crates/polyclave-os`; the two buttons and the withdraw affordance live in `apps/polyclave-app/ui`.

**Spec:** `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`. Roadmap: `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`. The correction that opened this job: `HANDOFF.md`, "Correction to the sidebar-cleanup merge review (Claude, 2026-12-05)".

- **Base:** `dot/hub-hygiene`, created from `main` at `785691c` and carrying this work list.
- **Checked against the code** on this branch head: every file and line reference below was read before dispatch. The correction that matters is Task 1's: the daemon test harness the merge review used carries no CORS middleware.
- **Dispatch:** one Run per Task, in this order: **1, 7, 2, 3, 4, 5, 6** (Task 7 is a real bug the user put right after Task 1). Worker `agy` / `gemini-4-hydrogen-medium` (leave `reasoning_effort` empty, as `scripts/lead/README.md` says). One review Run at the end, `dsh` / `deepseek-official/deepseek-flash` / effort `medium`. **Ask the user before the first dispatch.**
- **Ticket paths (every Task):** `crates`, `bins`, `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `PLAN-ISSUES.md`.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; under `apps/polyclave-app/ui`: `npx tsc --noEmit`, `npm run build`, `npm run test:browser`; `bash scripts/privacy-scan.sh` must print `clean`; native macOS and Windows CI on the final branch head.

## Global Constraints

- Batch 3 Hard rules 1–6 and the Batch 5/6B added rules apply unchanged (`2026-12-01-polyclave-v5-batch6.md`, "Hard rules"): a refusal states its cause; an existing test changes only where a Task names it, recorded in `PLAN-ISSUES.md` with old and new assertion.
- No new dependencies in any Task.
- Every new user-visible string exists in `en` and `zh-CN` (`apps/polyclave-app/ui/src/i18n.ts`), and `zhCN` stays a complete `Record<Key, string>`.
- Security: no Task may widen an origin, a token scope or a filesystem rule beyond what it names. The CORS change adds one HTTP method, nothing else.
- macOS-only code under `#[cfg(target_os = "macos")]`; build paths segment by segment; a Windows build must compile every Task (`docs/LESSONS.md` 34).
- Reviews and reports use repository-relative paths only (`docs/LESSONS.md` 35).
- Every AI adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38); never invent an address.

## Lead decisions taken in this plan (detail level; the user may overrule)

1. **CORS allows `PUT` and nothing else.** `Access-Control-Request-Method` accepts `GET | POST | PUT | DELETE`, and `cors()` advertises the same four. `PATCH` stays refused: no client sends it.
2. **"确认失败" is a new resolution value, not a new status.** The decision is `confirm_failed`; the Run stays `failed`, gains `resolution: "confirm_failed"`, `result_source: "user"` and the note, and drops out of the attention count because `needsReview()` already excludes `failed` Runs with a resolution. Reference data is not rewritten: the Attempt, the result SHA and the evidence stay exactly as they were.
3. **`confirm_failed` is accepted only where it makes sense:** `status == failed` and `resolution` empty. Anything else is `409 conflict` with its own message. It requires a non-empty note, like `fail` and `allow_retry`.
4. **Withdrawing is only for a message the Hub has not started.** `queued = 1` and `turn_id IS NULL`. The message row is deleted (the transcript never showed it), the text comes back to the composer, and a message that a turn already picked up is refused with `409` — the person then cancels the turn instead.
5. **The Hub turn timeout becomes an idle timeout with a ceiling.** The 600-second wall clock becomes: fail when no output line has arrived for `POLYCLAVE_HUB_TURN_IDLE_SECS` (default 300), and always fail at `POLYCLAVE_HUB_TURN_MAX_SECS` (default 5400) so a runaway stream cannot pin a turn forever. Rationale: a manager or Hub turn that is still streaming is working; a turn that has produced nothing for five minutes is not. Both values are read once per turn from the environment so a live daemon can be tuned without a rebuild.
6. **Orphans are killed by a turn-scoped marker, not by the process group alone.** Every child the Hub or a Worker starts gets `POLYCLAVE_TURN_SCOPE=<uuid>` in its environment; at turn end and on cancel the host kills, in this order, the process tree of the CLI it spawned (descendants first), its process group, and then every same-user process still carrying that marker (macOS `KERN_PROCARGS2` via `sysctl`, Linux `/proc/<pid>/environ`). The marker is what catches a tool that called `setsid` itself, which is the failure the user saw.
7. **The token never reaches a log line again.** The startup line prints the URL without the fragment and the path of the private token file; the token file is still written with owner-only permissions. `POLYCLAVE_PRINT_TOKEN=1` restores the old line for a terminal that wants the clickable link and is documented as a development-only switch.

## Review Focus

1. **Desktop PUT (Task 1).** `OPTIONS /api/settings/hidden-projects` with `Origin: tauri://localhost` and `Access-Control-Request-Method: PUT` answers `204` with `access-control-allow-methods` containing `PUT`; the following `PUT` with the same `Origin` and a bearer token answers `200` and the project is hidden. A `PATCH` preflight still answers without `PATCH` in the list.
2. **Confirm failure (Task 2).** A `failed` Run with no resolution gets a note, becomes `resolution: "confirm_failed"` with `status` still `failed`, leaves `#needs-count`, and its Attempt and result SHA are unchanged. A `needs_review` Run refuses `confirm_failed`; an empty note is refused.
3. **Withdraw (Task 3).** A queued message disappears from the tray, its text lands in the composer, and the daemon has no row for it; a message a turn already took is refused with `409` and stays in the transcript.
4. **Message order (Task 7).** `GET /api/sessions/{id}/messages` returns `created_at` on every message (ISO 8601, the same `strftime` format as `runs.created_at`), and a session with messages and Runs interleaves them by that time instead of putting every card last.
5. **Timeout (Task 4).** A stream that keeps emitting lines past 300 s is not killed; one that goes silent for the idle window is; neither can exceed the ceiling. The "provider could not complete the request" message names which budget ran out.
6. **Orphans (Task 5).** A tool that starts `setsid` and a long `sleep` leaves no process after the turn is cancelled, and the same holds when the turn ends normally.
7. **Token (Task 6).** The daemon's stdout has no 32-hex token after a restart, the token file is still `0600`, and the page still works when opened with the token typed from the file.

---

### Task 1: Let the desktop window send PUT

Commit `fix(daemon): allow PUT in the CORS preflight for the desktop window`.

**Files:**
- Modify: `bins/polyclaved/src/auth.rs` (the preflight method match at 109–115, `cors()` at 198–211).
- Test: `bins/polyclaved/src/auth.rs` (a **new** `#[cfg(test)] mod tests` — the crate has no test that runs `auth::require` today), `bins/polyclaved/src/hub_api/tests.rs` (the route behind that middleware).

**Interfaces:** no new types. `origin_allowed` already accepts `tauri://localhost`, `http://tauri.localhost` and `https://tauri.localhost` (44–53); only the method list changes.

**Why the suite missed it:** `hub_api::tests` calls `daemon_router(&hub)`, which has no `auth::require` layer — `routes.rs:58` adds it in production. Every existing `hidden_projects_*` test therefore PUTs with no CORS check at all. Both new tests must run the real middleware, or they prove nothing.

- [ ] **Step 1: failing tests, both through the middleware.**
  - Middleware: add `#[cfg(test)] mod tests` to `auth.rs` with a helper that builds `Router::new().route("/api/settings/hidden-projects", any(|| async { StatusCode::OK })).layer(middleware::from_fn_with_state(LocalAuth::new("test-only".into(), 4310), require))`. `preflight_allows_put_for_a_desktop_origin`: `OPTIONS` with `host: 127.0.0.1:4310`, `Origin: tauri://localhost`, `Access-Control-Request-Method: PUT`, `Access-Control-Request-Headers: authorization, content-type` → `204`, `access-control-allow-origin: tauri://localhost`, `access-control-allow-methods` contains `PUT`. `preflight_refuses_patch`: the same `OPTIONS` with `PATCH` and no `authorization` header is not treated as a preflight at all → `401`, and that response's `access-control-allow-methods` names no `PATCH`.
  - Route: `hidden_projects_put_succeeds_from_a_desktop_origin` in `hub_api/tests.rs`: `test_hub()`, then `daemon_router(&hub).layer(middleware::from_fn_with_state(LocalAuth::new("test-only".into(), 4310), crate::auth::require))`; the `OPTIONS` above → `204`, then `PUT /api/settings/hidden-projects` with `Origin: tauri://localhost` and `Authorization: Bearer test-only` → `200` and the project in the returned list.
- [ ] **Step 2:** run both; both fail on the current list (the `PUT` preflight falls through to the token check and answers `401`).
- [ ] **Step 3:** add `PUT` in both places. Keep the order `GET, POST, PUT, DELETE`.
- [ ] **Step 4:** run both; green. Then the gates; commit.

### Task 2: Confirm a failed Run

Commit `feat(core,daemon,ui): confirm a failed run without changing its status`.

**Files:**
- Modify: `crates/polyclave-core/src/runs.rs` (`Resolution` at 74–78, `resolve_seen` at 784–880), `bins/polyclaved/src/routes.rs` (the `Resolve` body and handler at 391), `apps/polyclave-app/ui/src/api/client.ts` (`Decision` type at 32 and `resolve`), `apps/polyclave-app/ui/src/views/inspector.ts` (the decision panel at 598–630), `apps/polyclave-app/ui/src/i18n.ts`.
- Test: `crates/polyclave-core/src/runs.rs` tests, `bins/polyclaved/src/routes.rs` tests, `apps/polyclave-app/ui/tests/hub-hygiene.mjs` (new, extended by Task 3).

**Interfaces:**
- `Resolution::ConfirmFailed` (serde `confirm_failed`).
- Acceptance: only `RunStatus::Failed` with `resolution IS NULL`; otherwise `Error::ConflictError`. The pre-check at 796 becomes: `NeedsReview | Interrupted` stays open to the three existing decisions, `Failed` is open to `ConfirmFailed` only, anything else is `ConflictError` — and the identical check inside the write closure stays identical to it. The write sets `status` unchanged (`failed`), `resolution='confirm_failed'`, `result_source='user'`, keeps `result_sha` and `accepted_attempt_id` as they were, and touches no `attempts` row. Skip the `sync_verified` pullback for this decision (the call at 854): a closed failure pulls nothing back, so it must not raise a "could not be pulled back" receipt.
- The note is required (the existing `resolve_seen` note check already refuses an empty note; keep it).
- UI: a `confirm-failure` button in the decision panel when `r.status === 'failed' && !r.resolution`, with the same note field; it calls `api.resolve(r.id, 'confirm_failed', text)` and, on success, `act.refresh()` so the badge drops. `needsReview()` (`state/store.ts:88`) already excludes `failed` Runs that carry a resolution, so no state code changes. Add `inspector.confirmFailure`, `inspector.runConfirmedFailed` in `en` and `zh-CN`.

- [ ] **Step 1: failing tests.**
  - `confirm_failed_closes_a_failed_run_without_changing_it`: a failed Run with a result SHA; after `resolve_seen(.., ConfirmFailed, "note", None)` the status is `failed`, `resolution == "confirm_failed"`, `result_source == Some("user")`, `result_sha` unchanged, and `attempts` is byte-identical.
  - `confirm_failed_refuses_a_reviewable_run` (`needs_review` → `ConflictError`) and `confirm_failed_needs_a_note` (empty note → `Invalid`).
  - `confirm_failed_is_idempotent_or_refused`: a second call on the same Run returns `ConflictError` (already has a resolution).
- [ ] **Step 2:** run; they fail to compile.
- [ ] **Step 3:** implement the enum, the match arms in `resolve_seen` (both the pre-check at 796 and the write at 829), and the route (the body already passes `decision` through).
- [ ] **Step 4:** UI button, i18n, and a browser assertion in `hub-hygiene.mjs`: a `failed` Run with no resolution shows the button; clicking it with a note posts `{decision:"confirm_failed"}` and the count drops by one.
- [ ] **Step 5:** gates; commit.

### Task 3: Withdraw a queued Hub message

Commit `feat(store,daemon,ui): withdraw a queued hub message back to the composer`.

**Files:**
- Modify: `crates/polyclave-store/src/hub.rs` (new `hub_withdraw_message`), `bins/polyclaved/src/hub_api/http.rs` (a route next to `/sessions/{id}/messages`), `apps/polyclave-app/ui/src/api/client.ts`, `apps/polyclave-app/ui/src/views/chat.ts` (the tray at line 136–148), `apps/polyclave-app/ui/src/app.ts` (composer helper), `apps/polyclave-app/ui/src/i18n.ts`, `apps/polyclave-app/ui/src/styles/chat.css`.
- Test: `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `apps/polyclave-app/ui/tests/hub-hygiene.mjs`.

**Interfaces:**
- `Store::hub_withdraw_message(&self, session: &str, message: i64) -> Result<String>`: in one `Store::write`, deletes the row of the `messages` table only when `session_id = session AND id = message AND source = 'user' AND queued = 1 AND turn_id IS NULL` (the same predicate the tray query uses at `hub.rs:731`, plus the user-source guard the review added so a queued host notice cannot be withdrawn), records `change(db, ChangeTopic::Message, &message.to_string(), &json!({"withdrawn": true}))` so open pages drop the row, and returns its `text`. A row that exists but is not in that state is `Error::Invalid` with its own detail ("only your own queued messages can be withdrawn" / "message already started"), which the route maps to `409 conflict`; a missing row is `Error::NotFound` (`404`). This line first said `Error::ConflictError`; that type carries no message and the refusal would lose its cause, so `Invalid` is the type (review finding 4, recorded in `PLAN-ISSUES.md`).
- `POST /api/sessions/{id}/messages/{message_id}/withdraw` next to the existing `/sessions/{id}/messages` route (`hub_api/http.rs:153`) → `Json({"text": String})`; `409 conflict` when the message already belongs to a turn; `404` when it is not in this session.
- UI: each tray row (`views/chat.ts:136–147`) gets a `withdraw` button; on success `S.messages` is refreshed, the composer (`#prompt`) receives the text, is focused and grown, and the tray row disappears. Keys `conversation.withdraw`, `conversation.withdrawn` in both languages.

- [ ] **Step 1: failing tests.**
  - Store: `withdraw_removes_only_a_queued_message` — enqueue a message with `queued=true`, withdraw → text returned, `store.hub_messages(session)` no longer contains it and a `Message` change was recorded; take a message into a turn (`turn_id` set), withdraw → `ConflictError` and the row survives; unknown id → `NotFound`.
  - Route: `withdraw_route_refuses_a_started_message_and_accepts_a_queued_one`.
  - Browser: the tray shows a queued message; clicking withdraw empties `#queued-list`, puts the text in `#prompt`, and posts to the exact path.
- [ ] **Step 2:** run; they fail.
- [ ] **Step 3:** implement store, route, client, UI.
- [ ] **Step 4:** gates; commit.

### Task 4: An idle timeout for Hub turns

Commit `fix(hub): bound hub turns by idle time and a ceiling, not a fixed ten minutes`.

**Files:**
- Modify: `crates/polyclave-hub/src/cli_provider.rs` (`CLI_TIMEOUT` at 670 and the loop at 636–650), `crates/polyclave-hub/src/lib.rs` (an error variant that names the budget, if the current `Error::Transport` is too coarse).
- Test: `crates/polyclave-hub/src/cli_provider.rs` unit tests with a fake CLI script.

**Interfaces:**
- `TurnBudgets { idle: Duration, max: Duration }`, built from `POLYCLAVE_HUB_TURN_IDLE_SECS` (default 300) and `POLYCLAVE_HUB_TURN_MAX_SECS` (default 5400); invalid or zero values fall back to the defaults and log one line.
- The loop records `last_line` on every received line; it fails with the idle budget when `last_line.elapsed() >= idle` and with the ceiling when `started.elapsed() >= max`, and the error text names which one (`Hub turn idle for 300 s` / `Hub turn exceeded 5400 s`). A turn that keeps streaming is never killed by the idle rule.
- Record the choice in `PLAN-ISSUES.md` under a new `[detail, resolved]` heading with the numbers and the rationale.

- [ ] **Step 1: failing tests.** A fake CLI that prints a line every 50 ms for 600 ms with `idle=200ms, max=5s` completes; one that prints once and goes silent fails at about `idle`; one that streams forever fails at `max`. Bind the budgets through an injectable struct so the test does not sleep for real seconds.
- [ ] **Step 2:** run; they fail.
- [ ] **Step 3:** implement; keep the 25 ms `recv_timeout` polling but compare against `last_line`.
- [ ] **Step 4:** gates; commit.

### Task 5: Stop the processes a turn leaves behind

Commit `fix(os,runtime): kill every process a turn started, including ones that called setsid`.

**Files:**
- Modify: `crates/polyclave-os/src/unix.rs` (`spawn` at 16 puts the child in its own group, `kill_tree` at 55 and `kill_and_wait` at 67 signal only that group), `crates/polyclave-os/src/lib.rs` (the `ManagedChild` wrappers at 53–60), `crates/polyclave-hub/src/cli_provider.rs` and `crates/polyclave-adapters/src/acp.rs` (where a child is spawned and where a turn ends or is cancelled).
- Test: `crates/polyclave-os/src/unix.rs` tests (Unix only), `crates/polyclave-hub/src/cli_provider.rs` test with a fake CLI.

**Interfaces:**
- `ManagedChild::scope(&self, marker: &str)` (or a spawn option) puts `POLYCLAVE_TURN_SCOPE=<marker>` in the child environment.
- `polyclave_os::unix::kill_scope(marker: &str) -> usize`: kills every same-uid process whose environment carries the marker, returns how many it signalled; macOS reads `KERN_PROCARGS2` through `sysctl`, Linux reads `/proc/<pid>/environ`; a process it cannot inspect is skipped, never an error.
- At turn end (normal, cancelled, or failed) the host calls, in order: descendants of the CLI pid (deepest first, twice), the CLI's process group, then `kill_scope(marker)`. Windows keeps its job object and gains nothing.
- Never kill a process that does not carry the marker and is not a descendant of the CLI this turn spawned.

- [ ] **Step 1: failing tests.** A Unix test spawns `/bin/sh -c 'setsid sleep 30 & sleep 30'` with the marker, waits until the grandchild exists (poll `/proc`/`ps`, no fixed sleep), calls `kill_scope`, and asserts no process carries the marker afterwards. A second test asserts `kill_scope` leaves an unrelated process with a different marker alive.
- [ ] **Step 2:** run; they fail.
- [ ] **Step 3:** implement the tree walk, the marker scan, and the call sites; make `kill_and_wait` the single place that runs all three so no call site can forget one.
- [ ] **Step 4:** gates; commit.

### Task 6: Keep the token out of the daemon log

Commit `fix(daemon): print the page address without the token`.

**Files:**
- Modify: `bins/polyclaved/src/main.rs` (the `println!` at 167 inside `serve_startup_tail`).
- Test: `bins/polyclaved/src/main.rs` unit test of the line builder.

**Interfaces:**
- `startup_line(port: u16, token_path: &Path) -> String` returns `http://127.0.0.1:{port}/ (token: {path})`; with `POLYCLAVE_PRINT_TOKEN=1` it returns the old `#token=` form instead, and prints one warning that the token is in the log.
- The token file stays `0600` (`write_private_file` already does this).

- [ ] **Step 1: failing test.** `startup_line_has_no_token_by_default`: the returned string contains no 32-hex run and names the token file; with the env var set it contains `#token=`.
- [ ] **Step 2:** run; it fails.
- [ ] **Step 3:** implement; replace the `println!`.
- [ ] **Step 4:** gates; commit.

### Task 7: Order messages and Run cards by time

Commit `fix(store,ui): return created_at on hub messages so the stream interleaves`.

**Files:**
- Modify: `crates/polyclave-store/src/hub.rs` (`MESSAGE_COLUMNS` at line 58, the `HubMessage` struct at 10–17, `row()` at 66–79, and every site that appends columns after the list), `apps/polyclave-app/ui/src/views/chat.ts` (the ordering block at 146–156), `apps/polyclave-app/ui/src/api/client.ts` (`HubMessage`, already declares `created_at?` — keep it required).
- Test: `crates/polyclave-store/tests/store.rs` (or `hub.rs`'s own tests), `bins/polyclaved/src/hub_api/tests.rs`, `apps/polyclave-app/ui/tests/chat-ordering.mjs` (new), `apps/polyclave-app/ui/package.json`.

**Interfaces:**
- `HubMessage` gains `pub created_at: String`; `MESSAGE_COLUMNS` becomes `m.id,m.turn_id,m.source,m.text,m.reasoning,m.metadata_json,m.queued,m.created_at`, and `row()` reads index 7.
- **Index shift:** `hub.rs:219` selects `{MESSAGE_COLUMNS}` plus two extra columns; `same_profile` moves from index 7 to 8 and the replay JSON from 8 to 9. Any other `SELECT {MESSAGE_COLUMNS}, …` site must shift the same way; the plan's test that a message with a same-profile replay still parses is what catches a missed one.
- No generated protocol type is involved: `HubMessage` is a hand-written struct in `polyclave-store` and the UI's `HubMessage` interface is hand-written in `api/client.ts`, so `apps/polyclave-app/ui/src/generated/proto.ts` must stay byte-identical (the gate's `PROTO_CONSISTENT` line proves it).
- UI: `chat.ts` already sorts by `created_at` when *every* visible message has one; with the field present that branch becomes the only branch. Delete the fallback that puts all messages before all cards, so a missing timestamp can never silently re-create the pile.

- [ ] **Step 1: failing test (store).** `hub_messages_carry_created_at`: insert two messages, read them back, assert both have a non-empty `created_at` in the `strftime('%Y-%m-%dT%H:%M:%fZ')` shape and that they are ordered by id. `message_with_replay_keeps_its_extra_columns`: the `ApiHistoryRow` path still returns `same_profile` and the replay after the column shift.
- [ ] **Step 2:** run; it fails.
- [ ] **Step 3:** add the column, the field and the index shifts.
- [ ] **Step 4: failing test (route).** `messages_route_returns_created_at`: `GET /api/sessions/{id}/messages` on a fixture Hub answers an array whose first element has a parseable `created_at`.
- [ ] **Step 5: failing browser test.** `tests/chat-ordering.mjs`, modelled on `tests/needs-you-approval-first.mjs`: one session with three messages and two Runs whose timestamps interleave (message at T, run at T+1, message at T+2, run at T+3, message at T+4); assert the DOM order of `#history` children is exactly that sequence, and that the last child is the newest message, not a card. Add a second case with a message that has no `created_at` to prove the page no longer piles cards at the end (it keeps document order).
- [ ] **Step 6:** implement the UI change; `npm run test:browser`; commit.

---

## Verification before the review Run

- `scripts/lead/gate.sh dot/hub-hygiene hub-hygiene`: FMT_OK, CLIPPY_OK, `failed 0`, PROTO_CONSISTENT, TSC_OK, BUILD_OK, browser exit 0.
- **Manual checks** (the merge reviewer repeats them; list them in `HANDOFF.md`):
  1. Open the **real Tauri window** and press the eye-off button on a project: it hides, no "Load failed"; `Settings → Repository merge` saves a PUT too.
  2. Confirm failure on a `failed` Run: the badge drops by one and the Run still reads `Failed` with its note.
  3. Send two messages to a busy Hub, withdraw the second: it leaves the tray and its text is in the composer.
  4. Cancel a long Hub turn: no `cargo`, `sleep` or vendor CLI process from that turn survives (`ps -Ao pid=,command=` before and after).
  5. Restart the daemon: its log has no token; the page opens after pasting the token from the state directory.
  6. In the **real Tauri window**, open a long Hub session (the local one has hundreds of messages and Runs): the newest Hub reply is at the bottom, and Run cards sit between the messages that surround them in time, not in one block.
- Screenshots of 1–3 under `handcheck/hub-hygiene/` at 1440 and 375 for the two UI items.
- Problem-level decision on Task 4 is recorded in `PLAN-ISSUES.md`, as the user asked.
