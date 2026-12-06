# Review: Hub turn liveness (`dot/hub-turn-liveness`)

**Verdict:** REQUEST CHANGES — one blocker: the turn's own CLI process is a member of `POLYCLAVE_TURN_SCOPE`, so `scope_children` returns it, `Liveness` always sees a running "child", and `TurnStalled` can never fire. A `kill -STOP`ped turn is therefore never ended, and decision 41's whole point (stop a turn that has genuinely stalled) is inert on macOS, Linux and Windows. Two mediums follow from the same area (Windows cannot exclude the MCP child at all; the UI adds a 1 s `setInterval` that Task 4 Step 2 forbids), then six nits.

**Scope:** branch `dot/hub-turn-liveness`, the four commits `9c24c13` (hub), `ef57afb` (os probes), `fd3b0a7` (MCP activity), `f920723` (UI), against spec decision 41 (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:214-220`) and the work list `docs/superpowers/plans/2026-12-05-polyclave-v5-hub-turn-liveness.md`.

**Base:** `327343d` (the parent of `9c24c13`, the commit that folds the work list's budget-test rewrite into Task 1). `origin/main` does not exist in this Attempt checkout — the only remote is the staging repository and it advertises no branches, so `git diff --stat origin/main...HEAD` answers `fatal: ambiguous argument 'origin/main...HEAD'`. Every diff and `path:line` below is taken against `327343d...HEAD`.

**Diff:** 18 files, `1769 insertions(+), 257 deletions(-)`; `Cargo.toml` and `Cargo.lock` are unchanged (no new dependency, per the work list).

---

## Per-item checklist

| # | Check | Result | Evidence |
|---|---|---|---|
| 1 | `TurnTimeout`'s ceiling is gone | **PASS** | `crates/polyclave-hub/src/cli_provider.rs:700-704` defines only `quiet` (600 s), `limit` (900 s) and `interval` (60 s); `TurnBudgets::from_lookup` (`:728-743`) reads only `POLYCLAVE_HUB_TURN_QUIET_SECS`/`_LIMIT_SECS`. `Error::TurnTimeout` is replaced by `Error::TurnStalled` (`crates/polyclave-hub/src/lib.rs:34-38`) and the old text (`Hub turn idle for …` / `Hub turn exceeded …`) is gone. A grep over `*.rs`, `*.ts`, `*.mjs`, `*.toml`, `*.json`, `*.sh` for `TurnTimeout`, `POLYCLAVE_HUB_TURN_MAX_SECS` and `POLYCLAVE_HUB_TURN_IDLE_SECS` returns nothing; the names survive only in the plans/spec/HANDOFF history. |
| 1 | A turn ends when the provider exits, and an exit mid-turn fails at once with its reason | **PASS** | `cli_provider.rs:934-941` breaks out of the loop when the reader's channel disconnects (process exit) and returns `Ok(())`; `:685-696` then waits for the status and hands it to `CliOutputCollector::finish`, which turns `status != 0` or a missing completion into `Err(Transport)` with the sanitized stderr printed at `:1136-1148`. The remaining 25 ms poll is the timeout at `:934`. |
| 2 | `Liveness` probes only after `quiet`, then every `interval`; the four signals reset the quiet clock; only `limit` with none of them returns `TurnStalled` | **PASS in isolation, FAIL as shipped** | In isolation the logic is exactly the spec: quiet gate `:879-885`, interval `:881-884`, line `:870-874` + `:939`, MCP since the last check `:886-889`, child `:890`, CPU increase `:891-892`, reset `:894-902`, stall `:907-912`. The message (`lib.rs:59-68`) names the limit and says how to continue, and the two unit tests assert the exact text (`cli_provider.rs:2374-2377`, `:2473-2476`). But signal (c) is **always true in production** — see finding 1 — so the last clause never runs. |
| 2 | The clock and probe are injectable and no test sleeps | **PASS** | `Liveness<C,P,M>` (`:838-867`) takes `now`, `LivenessProbe` and the MCP reader; `build_turn_liveness` (`:800-816`) wires the real ones. Every decision test drives a `Cell<Instant>` and a `FakeProbe` (`:2234-2256`, `:2282-2502`); the two fake-CLI tests consume real lines and only use their clock for advancement (`:2411-2446`, `:2448-2477`). No fixed sleep decides an outcome. |
| 3 | `scope_children` excludes the caller, its ancestors, and the turn's own long-lived MCP children, by a documented rule | **FAIL** | Caller + ancestors are excluded (`crates/polyclave-os/src/unix.rs:823-835`, used at `:847-853`), and MCP children are excluded by the documented argv rule (`crates/polyclave-os/src/lib.rs:50-118`, applied at `unix.rs:857`). But the turn's own CLI — the scope root — is neither the caller nor an ancestor, so it is returned too. See finding 1. |
| 3 | `tree_cpu_time` is monotone | **PASS with a caveat** | `crates/polyclave-os/src/lib.rs:44-52` saturating-sums per-process `cpu_time`; the test proves monotonicity while one child burns CPU (`unix.rs:1516-1560`). Across samples of a shrinking tree the sum can fall; see finding 5. |
| 3 | An unreadable process is skipped, never an error | **PASS** | Neither function returns a `Result`: `unix.rs:854-862` continues on an unreadable cmdline or unreadable CPU; `windows.rs:951-985` continues on a missing handle/times. Unknown or empty marker returns empty/zero (`unix.rs:842-844`, test `:1563-1568`). |
| 3 | macOS, Linux and Windows each have an implementation | **PASS** | macOS `KERN_PROCARGS2` + `PROC_PIDTASKINFO` (`unix.rs:574-602`, `:633-662`, `:775-830`), Linux `/proc/<pid>/environ|cmdline|stat` (`:698-761`, `:763-773`, `:775-830`), Windows job process list + `GetProcessTimes` (`crates/polyclave-os/src/windows.rs:917-986`). Unix-only tests are gated `#[cfg(unix)]` (`unix.rs:1388`, `:1432`, `:1475`, `:1516`, `:1563`); the parser tests are gated to macOS or `test` (`:574`, `:604`). |
| 3 | On Windows: what the signal really is, and whether it can be wrong | **PASS (documented), but the exclusion does not work there** | The signal is the turn's Job Object member list (`windows.rs:940-949` → `job_members_best_effort` `:577-607`) plus `GetProcessTimes` (`:960-980`); the environment is not read. It can be wrong in three ways, all documented or visible: (a) the root process is in the job (`AssignProcessToJobObject` at `:829`), so it is counted; (b) only the executable path is available (`:917-925`), so `is_turn_mcp_server` sees `["…\polyclaved.exe"]` with no argv and cannot match `polyclaved mcp-lead` — the MCP child is therefore *not* excluded on Windows; (c) `ppid` is hard-coded to 0 (`:988`) and a process that escapes the job is invisible. Finding 2. |
| 4 | One write per authenticated lead-MCP request, keyed to the turn the token belongs to | **PASS** | `bins/polyclaved/src/hub_api/http.rs:83` records after `hub_tool_scope` authenticates; that lookup keys on `t.mcp_token`, requires `status='running' AND phase='authorized' AND mcp_revoked=0`, and returns the turn id (`crates/polyclave-store/src/hub.rs:797-806`). The write is two in-memory map inserts (`crates/polyclave-store/src/writer.rs:174-190`), with no SQL and no read on the path. An unknown token returns `UNAUTHORIZED` before the write (test `bins/polyclaved/src/hub_api/tests.rs:7764-7778`). |
| 4 | Cleared when the turn ends; no stale inheritance | **PASS** | Cleared at authorization (`hub.rs:306-307`), on finish (`:423`), on end-without-reply (`:436`) and for a replaced turn (`:370`); the store test proves an authorize clears a recorded timestamp (`crates/polyclave-store/tests/store.rs:2895-2918`). Ids are monotonic per turn, so a later turn cannot read an earlier one's entry even if a path forgot to clear. See finding 6 for the one path that does forget. |
| 5 | Work time and quiet time, both languages | **PASS (read only)** | `apps/polyclave-app/ui/src/views/chat.ts:19-37` formats and renders `conversation.liveTurnTiming`; the keys exist in both locales (`apps/polyclave-app/ui/src/i18n.ts:377-381` English, `:1063-1067` Chinese: `已工作 {work} · 静默 {quiet}`). The browser test asserts both strings at 1440 and 375 (`apps/polyclave-app/ui/tests/turn-liveness.mjs:82-89,133-136`). I could not run it here. |
| 5 | Stop uses the existing cancel path exactly once | **PASS (read only)** | `chat.ts:44-50` calls `liveApi.cancelTurn(S.selected)`, the same `POST /api/sessions/:id/cancel` the composer already uses (`apps/polyclave-app/ui/src/api/client.ts:69`, existing handler `apps/polyclave-app/ui/src/app.ts:242-244`); the button disables itself for the call. The browser test asserts exactly one posted path (`turn-liveness.mjs:107-109,118`). |
| 5 | The line disappears when the turn ends | **PASS (read only)** | `chat.ts:284-289` hides `#live` when neither a stream nor a server `live_turn` remains; the test drives an end through the SSE/resync path and waits for `#live.hidden` (`turn-liveness.mjs:111-117`). The server stops reporting it once the turn leaves `status='running'` (`bins/polyclaved/src/routes.rs:491-530`, asserted at `:1188-1202`). |
| 5 | Nothing polls (no new `setInterval` or request on render) | **FAIL** | `chat.ts:293-296` starts a `window.setInterval(…, 1000)` that rewrites the timing text every second. It is cleared on end (`:287`, `:295`) and it makes no request, but Task 4 Step 2 says "no new polling loop (the SSE stream already carries turn changes)", and the browser test's own comment claims "without polling" (`turn-liveness.mjs:111`) while nothing tests for a timer. Finding 3. |
| 6 | Worker turns and Runs keep their own bounds | **PASS** | `crates/polyclave-core/src/runner.rs` is not in the diff; `execute_with_budgets` is called only from the hub transport (`cli_provider.rs:600`, `:610-616`). |
| 6 | `kill_scope` and the hub-hygiene process cleanup are untouched | **PASS** | `kill_scope` (`crates/polyclave-os/src/unix.rs:873-900`) now calls the extracted `caller_and_ancestors` (`:823-835`); the body of the protected-set computation is identical to the pre-diff version, and the loop that signals is byte-for-byte the same. `crates/polyclave-os/src/lib.rs`'s `ManagedChild`/`Supervised` cleanup is not in the diff. |
| 6 | A turn that legitimately runs for hours is not ended | **PASS** | A running command is a scope child (`unix.rs:1388-1429`), `wait_runs` refreshes the MCP timestamp each poll (`http.rs:83`), and a compiling tree raises CPU (`unix.rs:1516-1560`). Nothing else has a wall clock. |
| 6 | A turn whose CLI is `kill -STOP`ped is ended | **FAIL** | The stopped CLI (and its supervisor) are still live processes carrying the marker, so `children() > 0` forever; see finding 1. The STOP case is the one decision 41 exists for and it does not work. |

---

## Findings

### 1. `[blocker]` The turn's own CLI is counted as a "scope child", so no turn ever stalls

`Liveness` reads `has_child = self.probe.children() > 0` (`crates/polyclave-hub/src/cli_provider.rs:890`) and treats any child as activity. The real probe is `polyclave_os::scope_children(marker)` (`:784-798`), which returns **every** same-uid process carrying `POLYCLAVE_TURN_SCOPE=<marker>` except the caller and its ancestors (`crates/polyclave-os/src/unix.rs:841-871`).

The marker is put on the process the daemon itself spawns:

- `crates/polyclave-hub/src/cli_provider.rs:494` pushes `POLYCLAVE_TURN_SCOPE` onto `spec.env` for the turn;
- `crates/polyclave-os/src/unix.rs:254-263` spawns `spec.supervisor` with exactly that environment, and the supervisor's worker inherits it (`crates/polyclave-os/src/lib.rs:403-407`).

That process is a *child* of the daemon, not an ancestor, and `--supervisor-exec` is not an MCP argv (`crates/polyclave-os/src/lib.rs:67-75`), so neither exclusion applies. `scope_children` therefore returns the supervisor and the worker, `children() >= 2` for the whole turn, and every probe at `quiet`/`interval` resets `last_activity` (`cli_provider.rs:894-902`). `TurnStalled` at `:907-912` is unreachable; a `kill -STOP`ped CLI stays alive and the turn stays "working" forever.

Evidence that this is the shipped behaviour, not a reading:

- The branch's own OS test proves the relationship: `scope_children_reports_a_running_command` (`crates/polyclave-os/src/unix.rs:1388-1429`) spawns `/bin/sleep 30` as a direct child of the caller with the marker and asserts it *is* returned. That is exactly the daemon → CLI relationship. It passes here (see "what I ran").
- Live check on this machine while reviewing: the hub turn running at that moment had `polyclaved --supervisor-exec …` and its worker both carrying `POLYCLAVE_TURN_SCOPE`, and `proc_pidinfo(PROC_PIDTASKINFO)` returned 96 bytes for both — i.e. `scope_children` would have returned two samples with readable CPU. (Paths and ids omitted.)
- No test covers it: every hub-side test injects `StubLivenessProbe` (children 0) or `FakeProbe` (`cli_provider.rs:818-832`, `:2234-2256`). The work list's "silent, only the MCP server child and flat CPU → stopped exactly at the limit" is tested with `children = 0`, which is the one shape production never has.

The same holds on Windows: the job's process list includes the root assigned at `crates/polyclave-os/src/windows.rs:829`, and `scope_children` returns every non-self, non-exited member (`:949-989`).

Fix direction: record the root pid at spawn (`identity.pid` is already in hand at `cli_provider.rs:627`) and pass it to the probe so `scope_children` returns strict descendants only — on Unix by walking `ppid` from the root, on Windows by subtracting the root from the job list — or give `OsLivenessProbe` the root pid and filter `ProcessSample.pid`. A regression test should assert that a scope whose only member is the root reports no children; the current `scope_children_reports_a_running_command` should then be rewritten to assert the opposite for a *grandchild*.

### 2. `[medium]` On Windows the MCP-server exclusion cannot match, and there is no Windows test

`windows.rs:917-925` documents that per-process argv is not available and feeds `QueryFullProcessImageNameW`'s path into `command_line`; `is_turn_mcp_server` needs `argv[1]` to recognise `polyclaved mcp-lead` (`crates/polyclave-os/src/lib.rs:67-75`). So on Windows the turn's long-lived MCP child is never excluded. Even after finding 1 is fixed, a turn with a stdio MCP child (the shape `bins/polyclaved/src/lead_mcp.rs:48-52` configures) would still never stop. `ppid` is also always `0` (`windows.rs:988`), and there is no test of `scope_children` in `windows.rs` at all, although Task 2 Step 1 asks for tests beside each implementation. `ProcessSample.command_line` is the image path on Windows, which a future reader will mistake for argv.

Fix direction: mark the MCP children some other way on Windows — e.g. a second environment variable the daemon sets on the MCP child it starts, or exclude any `polyclaved*.exe` member — and either add a Windows-gated test or state in the doc comment that the exclusion is Unix-only and why.

### 3. `[medium]` The UI adds a 1 s `setInterval`, which Task 4 Step 2 forbids

`apps/polyclave-app/ui/src/views/chat.ts:293-296`. It is a local clock, not a request, and it is cleared when the line hides (`:287`, `:295`), so the cost is small — but the work list says "no new polling loop (the SSE stream already carries turn changes)", and the review checklist asks for "no new `setInterval`". The line's own browser test asserts "without polling" in a comment (`turn-liveness.mjs:111`) without checking for a timer, so nothing will catch this. If a ticking display is required, say so in the work list and justify it; otherwise re-render the timing on the same events that already call `renderLive` (`apps/polyclave-app/ui/src/app.ts:139,155,166,237,289,309`) and drop the timer.

### 4. `[nit]` `quiet > limit` silently disables the probe and kills working turns

`TurnBudgets::from_lookup` (`cli_provider.rs:728-743`) accepts any positive values. With, for example, `POLYCLAVE_HUB_TURN_QUIET_SECS=1200` and the default `limit` of 900, `quiet_elapsed >= quiet` (`:880`) is never true before the limit check fires (`:907`), so a turn with a running command and busy CPU is stopped at 15 minutes with the "no activity" message. The defaults are consistent; only a misconfiguration triggers it. Clamp `quiet` to at most `limit`, or log one line when it is larger.

### 5. `[nit]` `tree_cpu_time` is not monotone across a shrinking tree, despite the doc

`crates/polyclave-os/src/lib.rs:44-52` sums the samples of one snapshot and the doc says "Monotonically non-decreasing for a live process tree". When a process exits between two probes its CPU disappears from the sum, so the total can fall; the test only covers one child that keeps running (`unix.rs:1516-1560`). The consequence in `cli_provider.rs:891-904` is mild: a dip re-baselines `last_cpu` lower, so a later recovery can be read as "increase" and keep a turn alive for another window. That errs toward not stopping, but the doc should say "monotone while the set of processes only grows" or the two probe values should be combined with `max(previous, current)`.

### 6. `[nit]` Recovery ends a turn without clearing its activity entries

`hub_recover_inputs` (`crates/polyclave-store/src/hub.rs:441-450`) calls `end_without_reply` on the connection directly, so `clear_hub_mcp_activity` is skipped on that path. Ids are unique per turn, so nothing is inherited; the entries linger in the two `HashMap`s until the daemon restarts. Either clear them there or drop the maps' per-turn entries when the turn's status is written.

### 7. `[nit]` A first probe can treat an old MCP call as fresh

`cli_provider.rs:886-889` compares the stored timestamp against `last_activity` (turn start until the first reset), so an MCP call made shortly after a line, nine minutes before the first probe, counts as activity; the reset then sets `last_activity = now` (`:898`) rather than the timestamp itself. In the worst case a turn can run `limit + quiet` past its true last activity. The behaviour is defensible under "since the last check", but the reset to `now` is an over-estimate; using `last_activity.max(ts)` when `ts` is an `Instant` from the same clock would tighten it.

### 8. `[nit]` `Error::TurnStalled.quiet` is dead, and the tests' names still say "idle"/"ceiling"

`crates/polyclave-hub/src/lib.rs:34-38` carries `quiet` but `format_turn_stalled` (`:59-68`) renders only `limit`, so the work list's "the error carries the quiet and limit numbers" is only half true at the surface (the field is asserted in `cli_provider.rs:2371-2373`). Separately, `silent_cli_fails_at_idle_budget` (`:2449`), `streaming_cli_beyond_idle_budget_completes` (`:2411`) and `endless_streaming_cli_fails_at_max_ceiling` (`:2480`) keep the removed vocabulary; `AGENTS.md` rule 4 forbids renaming a test unless the work list names it, so leaving them was right — only the report should say the names are stale on purpose.

### 9. `[nit]` The new sessions test asserts a 5-second wall-clock tolerance

`bins/polyclaved/src/routes.rs:1185` asserts `quiet_secs <= 5`. It is a real-time assertion, not a sleep, but on a loaded runner the authorize-to-request gap can exceed 5 s. Comparing against `work_secs` or taking the timestamp before the request would be steadier.

---

## What I ran and what I only read

**Ran here:**

- `cargo fmt --all -- --check` — exit `0`.
- `node --check apps/polyclave-app/ui/tests/turn-liveness.mjs` — exit `0`.
- `git diff --stat 327343d..HEAD` — `18 files changed, 1769 insertions(+), 257 deletions(-)`; `git diff --exit-code 327343d..HEAD -- Cargo.toml Cargo.lock` — exit `0` (no dependency change).
- `git diff --stat origin/main...HEAD` — `fatal: ambiguous argument 'origin/main...HEAD'`: there is no `origin/main` in this Attempt checkout, so I used `327343d`, the parent of `9c24c13`.
- `cargo test --locked --workspace` — **did not complete.** It compiled, then spent ~10 minutes stuck in the `acp_bridge` integration binary; the sandbox denies `kill(2)` even to a direct child (`sh -c 'sleep 30 & kill -9 $!'` → `Operation not permitted`), so that test's cleanup cannot signal its fake `agy` children. I stopped the run. This is the same environment limit the hub-hygiene review recorded, and `crates/polyclave-adapters/src/acp.rs` is not in this diff.
- Because the workspace run never reached most crates, I ran the branch's already-built test binaries directly (the artefacts `cargo` had just compiled):
  - `polyclave_hub-…` filtered to `liveness turn_budgets streaming_cli silent_cli endless_streaming collect_cli_lines` — **10 passed, 0 failed**; repeated with `POLYCLAVE_TURN_SCOPE` set — **10 passed, 0 failed**.
  - `store-…` (integration) — **61 passed, 0 failed**, including `hub_mcp_activity_returns_none_before_first_call_and_clears_on_authorize`; repeated with the marker — **61 passed, 0 failed**.
  - `polyclave_store-…` (lib) — **10 passed, 0 failed**.
  - `polyclave_os-…` filtered to `scope` — **10 passed, 1 failed**; repeated with the marker — same. The five new scope tests pass, including `scope_children_reports_a_running_command` (the evidence for finding 1). The one failure is `kill_scope_kills_grandchild_that_called_setsid` (`crates/polyclave-os/src/unix.rs:1165`), an unmodified test that needs `kill(2)`.
  - `polyclaved-…` `routes::tests::sessions_exposes_live_hub_turn_work_and_quiet_times` — **1 passed**.
  - `polyclaved-…` `hub_api::tests::lead_mcp_request_updates_turn_last_mcp_activity` — failed on `PermissionDenied` at `bins/polyclaved/src/hub_api/tests.rs:1445` (`test_hub`'s loopback bind is denied in this sandbox), not on its assertions.
- A read-only live probe of the hub turn running on this machine during the review (ctypes `sysctl(KERN_PROCARGS2)` and `proc_pidinfo(PROC_PIDTASKINFO)`): both the supervisor and the worker carry `POLYCLAVE_TURN_SCOPE`, and both report readable CPU time. No path, id or token from that probe is reproduced here.
- Per instruction I did **not** run `cargo test -p polyclaved --bin polyclaved`.

**Could not run, by instruction or environment:**

- `tsc --noEmit`, `npm run build`, `npm run test:browser` — `apps/polyclave-app/ui/node_modules` is absent, so the new browser test (and the UI claims it covers) cannot be exercised here. The host ran them (41 checks pass); I do not claim that result.
- The full workspace suite, the process-cleanup tests, and every `test_hub()`-based daemon test — sandbox `kill(2)` and `bind(2)` denials, as above. The host CI is the authority on those.

**Read, not executed:** the four commits and the complete `327343d...HEAD` diff; in full, `crates/polyclave-hub/src/{cli_provider,lib,pr_gate}.rs`, `crates/polyclave-os/src/{lib,unix,windows}.rs`, `crates/polyclave-store/src/{hub,writer}.rs` and `tests/store.rs`, `bins/polyclaved/src/{hub_api/http,hub_api/tests,routes,lead_mcp}.rs`, the UI's `views/chat.ts`, `api/client.ts`, `i18n.ts`, `styles/chat.css`, `app.ts`, `index.html`, `views/icons.ts` and `tests/turn-liveness.mjs`, plus spec decision 41 and the work list.
