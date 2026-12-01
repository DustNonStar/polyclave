# Polyclave v5 — batch 6: agy everywhere over ACP, refusal and test debt, UI nits

- **Base:** latest `main`. Batch 5 is closed and live-checked, including the designated merger end to end; see the last sections of `HANDOFF.md`.
- **Source:**
  - `PLAN-ISSUES.md` open items:
    - "Batch 5 — items left for a later batch";
    - the flaky `scm_events_route_to_the_owning_hub_and_wake_it`;
    - the profile switch with no reason.
  - The review nits in `docs/superpowers/reviews/2026-12-01-batch5/`.
  - `HANDOFF.md` priority queue P2: the `agy` Reviewer. `dsh` stays P2 and is not in this batch.
- **Dispatch:**
  - Each Task is one Polyclave Run (`codex` / `gpt-6.1-terra` / `medium`), reviewed by one `agy` / `claude-sonnet-5-5-medium` / `medium` Run.
  - Tasks 1 and 2 run in parallel from `main`. They both touch `bins/polyclaved/src/hub_api.rs` in different functions; the lead resolves any merge conflict.
  - Task 3 starts after Tasks 1 and 2 are merged, because it describes them.
  - Task 4 is the lead's live check.
- **Ticket paths:** the same as batch 5: `crates`, `bins`, `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `README.md`, `README.en.md` and `PLAN-ISSUES.md`.
- **Gates:** the same as batch 5. The host runs them on every Task:
  - fmt, clippy `-D warnings`, and the workspace tests;
  - for proto or UI changes, the proto check, `tsc`, build and browser tests;
  - the privacy scan;
  - native macOS and Windows CI on the merged head.

## Sandbox decision (user, 2026-12-01)

Every Worker runs inside its own agent's sandbox:
- Codex in `workspace-write`;
- agy in `agy --sandbox`.

The host adds an external confinement only where the agent's own sandbox does not cover file writes. Claude keeps its host Seatbelt, because Claude Code's own sandbox covers only Bash, and a headless Worker runs with `bypassPermissions`.

This batch does not add a Seatbelt around agy. Task 4 checks by hand whether `agy --sandbox` confines writes outside the worktree.

## Hard rules

Batch 3's Hard rules 1–6 apply unchanged, including the standing test-literal authorization. Batch 5's three added rules also apply:
- a refusal states its cause;
- UI changes ship with `DESIGN.md`;
- browser tests print one `ok` line per width.

In addition:
1. **No token on disk for agy.** No path, new or old, may write a token-bearing `mcp_config.json` or settings file for `agy`. The bearer token reaches agy only inside the ACP `session/new` or `session/load` parameters.
2. **Existing tests:** change them only where a Task names the exact test. Record each change in `PLAN-ISSUES.md` with the old and new assertion.

## Task 1 — agy over ACP for the Hub and the PR Gate reviewer

Commit `feat(agy): run hub sessions and pr gate reviews over acp`.

Do:
1. **Bridge modes** (`crates/polyclave-adapters/src/acp.rs`):
   - `BridgeOptions.mcp_url` becomes optional. Without it, `session/new` and `session/load` get `mcpServers: []`.
   - Add a permission policy to `BridgeOptions`, passed as a bridge argument:
     - `worker` (today's behaviour): allow once, otherwise cancel.
     - `host_tools_only`: allow once only when the request's tool call is a tool of the host MCP server. Cancel everything else, including agy's own file and terminal tools.
     - `deny_all`: cancel every request.
   - Read how a host MCP tool call is named in the `session/request_permission` payload from a real `agy acp` probe, and pin that shape in the fake-agy fixture. If the payload does not identify the server, `host_tools_only` behaves as `deny_all`, and the reason is recorded in `PLAN-ISSUES.md`.
2. **Hub sessions on agy** (`crates/polyclave-hub/src/cli_provider.rs`, the `Vendor::Agy` arms):
   - Replace print mode (`agy -p … --settings <config>`) with the bridge (`polyclaved __agy-acp-bridge`): host MCP URL, turn token through `POLYCLAVE_MCP_TOKEN`, the `host_tools_only` policy, `--gemini-dir` set to the Hub's isolated home, and the scratch directory as cwd.
   - Stop writing the MCP config file for `Vendor::Agy`; the `matches!(self.vendor, Vendor::Claude | Vendor::Agy)` branch keeps only Claude.
   - Resume uses `session/load` with the stored native thread id, as the Worker does.
3. **PR Gate reviewer on agy** (`bins/polyclaved/src/hub_api.rs`):
   - `reviewer_cli_name` returns `agy` for `Vendor::Agy`.
   - `OneShotCliModelProvider` runs agy through the bridge, with no MCP server, the `deny_all` policy, `--gemini-dir` set to the reviewer's isolated home, and the read-only review worktree as cwd. It parses the bridge's `text` events into the reply.
   - `check_available` succeeds for `agy` when the `agy` binary resolves, as for `codex` and `claude`.
   - Model ids pass through unchanged (for example `claude-sonnet-5-5-medium`).
4. **Bridge leftovers** from the agy ACP review (`docs/superpowers/reviews/2026-12-01-batch5/agy-acp-adapter-agy-claude-sonnet-5-5.md`):
   - **N1:** the fake agy sends a non-permission request (`fs/read_text_file`); the test asserts the `-32601` reply.
   - **N2:** delete the print-mode `agy_worker` and `agy_args` from `crates/polyclave-adapters/src/agy.rs`, together with the tests that exercise only them, and list each deleted test by name in `PLAN-ISSUES.md`. This is the one authorized test removal.
   - **N2:** `parse_agy` also reads a `step_update` whose DONE step carries only a final `text`.
5. **Tests:**
   - Hub provider argv and env for agy: the bridge argument, no `-p`, no settings file, and no token in argv.
   - One-shot reviewer for agy: available when the binary resolves; a fake bridge reply parses into a `ReviewOutcome`.
   - Bridge permission policies:
     - `host_tools_only` allows a host tool and cancels an agy edit;
     - `deny_all` cancels both;
     - `worker` is unchanged.
   - Rewrite `hub_api/tests.rs` around line 2444 (`check_available` for Agy and Dsh): Agy is available when a fake `agy` binary resolves, and Dsh still is not. This is the one authorized change to that test. Keep its API-profile assertion.

## Task 2 — Refusal reasons and test debt

Commit `fix(hub): give the remaining refusals a reason, close tickets by hand, and tighten batch 5 tests`.

Do:
1. **Profile switch** (`crates/polyclave-store/src/hub.rs`, about line 744, and `POST /api/sessions/{id}/profile`):
   - an unknown model gives 409 "model <m> is not offered by profile <p>; choose one of: <list>";
   - a running turn gives 409 "stop the Hub turn before switching profile";
   - an unknown profile gives 404 "profile not found".
2. **Ticket tool refusals** (`bins/polyclaved/src/hub_api/tools.rs`, about lines 520–535, batch 5 Task 1 nit 3):
   - a missing `title` or `mandate`, a non-`active` status on create, and the update branch's `.map_err(|_| Error::Policy)` each return `Refused` with their cause.
   - Keep `Policy` only for real policy refusals, such as a session the caller does not own.
3. **One constant** for the Ticket budget bound (nit 4): `MAX_TICKET_RUNS = 20`, defined in `polyclave-store`, used by `triage.rs`, `store/hub.rs` (`max_runs` and `add_runs`) and the refusal texts. The SQL `CHECK` stays as it is.
4. **Gate notices after a lost race** (batch 5 Task 2 nit 1, `crates/polyclave-hub/src/pr_gate.rs` about line 1552 and the scope-escalation notice about line 1419):
   - skip the "awaiting human approval" notice when the guarded write returned a different status.
   - Document the terminal early return on `begin_revise_round` and `await_human_approval` (`crates/polyclave-store/src/stage2.rs`, nit 2).
5. **Close a Ticket by hand.** Today only the Hub's `create_or_update_ticket` tool can move a Ticket to `done` or `cancelled` (`bins/polyclaved/src/hub_api/tools.rs:497-503`). The host has no HTTP route for it, so finished Tickets stay `active` forever; on 2026-12-01 there were 20 of them.
   - Add `POST /api/tickets/{id}/close` with body `{"status": "done" | "cancelled"}`, next to `/tickets/{id}/extend` (`bins/polyclaved/src/hub_api/http.rs:104`).
   - Add a store method beside `extend_ticket_budget` (`crates/polyclave-store/src/hub.rs:484`) that moves `active`, `proposed` or `blocked_on_user` to the given status, and publishes the Ticket change the way `publish_ticket` does.
   - Refusals, each with its reason:
     - 409 "this ticket still has a pending or running run" while any Run under it is `pending` or `running`;
     - 409 "this ticket is already <status>" when it is already `done` or `cancelled`;
     - 404 "ticket not found".
   - A closed Ticket refuses dispatch and `extend`, exactly as a `done` Ticket does today.
6. **Tests:**
   - The batch 5 Task 1 nits:
     - (1) `gate_tool_accepts_run_id_alone_and_schema_marks_defaults_optional` also asserts the gate's `branch` is `polyclave/<runId>` and its title is the instruction's first line. This is an authorized strengthening of that test.
     - (2) an MCP `create_or_update_ticket` refusal comes back as an `isError` text.
     - (7) the HTTP gate route's "run not found" text.
   - **Flaky test** `scm_events_route_to_the_owning_hub_and_wake_it` (`hub_api/tests.rs:2163`): count only `source == "host"` messages for the other Hub. This is the one authorized change to that test; record it.
   - **Completion sink** `completion_sink_offers_gate_once_per_settled_run` (batch 5 tests review A1, A2):
     - count sink invocations with a counting wrapper, or count `hub_enqueue` attempts, and assert exactly one per settle;
     - wait for the offer row itself instead of any Hub event.

     This is the one authorized change to that test.
   - Each new refusal text above.
   - Ticket close:
     - `done` and `cancelled` both succeed;
     - each refusal returns its text;
     - a closed Ticket refuses dispatch and `extend`.

## Task 3 — UI nits and README

Commit `fix(ui): honest settings hints, profile refusals and ticket close; docs: agy over acp`.

Do:
1. **Settings** (`apps/polyclave-app/ui/src/views/settings.ts`, batch 5 Task 3 nits 1, 2 and 4):
   - When `api.scmAccounts()` fails, do not show "add a reviewer account first" and do not disable "Second GitHub account". Show "Could not read the reviewer account" instead.
   - When `repoScmSettings()` fails, saving a repository asks for confirmation that it may overwrite an existing setting.
   - `tests/repo-scm-settings.mjs` asserts the "Saved; reload to refresh" path and the one-request-failed path.
2. **Profile switch errors** show the server's text from Task 2 in the session's profile control.
3. **Close a Ticket from the inspector.**
   - In the Tickets list (`apps/polyclave-app/ui/src/views/inspector.ts:136-147`), an open Ticket with no pending or running Run gets a "Close" button that uses the Second Tap confirm row with Done and Cancel ticket choices.
   - A refusal shows the server's text.
   - Add a `DESIGN.md` entry and a browser test with `ok` lines at 1440 and 375.
4. **README.md and README.en.md**, the same content in each:
   - the verification table gains these entries:
     - the agy Worker runs over ACP;
     - agy Hub sessions run over ACP with host tools only;
     - agy can review PR Gates.
   - a sandbox paragraph that states the sandbox decision above. Use the Task 4 result if it is merged first; otherwise write "agy's own sandbox, not yet verified for file writes".
5. i18n in English and Simplified Chinese. The lead runs the hand check at 1440 and 375.

## Task 4 — Live check (lead, on the host)

1. **The agy Hub.** Switch the free-plan scratch Hub session to an `agy` profile.
   - Ask it to list Runs, and check that it calls a host tool.
   - Ask it to edit a file in its scratch directory, and check that the request is cancelled.
2. **An agy PR Gate reviewer.** On the free-plan scratch repository, run a gate whose reviewer is `agy` / `claude-sonnet-5-5-medium`. Check that it reaches `awaiting_human_approval` with an agy review.
3. **The agy sandbox.** Dispatch an agy Worker asked to write a file outside its worktree (`/tmp/polyclave-hc/batch6/outside.txt`) and in the repository's `.git`. Record whether each write is blocked.
   - If either succeeds, open a `direction` item in `PLAN-ISSUES.md` with the options: an external Seatbelt for agy, path filtering, or documenting it.
4. **Refusals.** Check the profile switch refusal texts and a Ticket tool refusal live.
5. **Close the stale Tickets.** Close the 20 Tickets left `active` from 11-30 to 12-01 (all of their Runs are finished) as `done` through the new route, and check that the inspector no longer offers Dispatch for them.
6. **Record** the results in `HANDOFF.md`.

## Done means

- All gates are green on every Task and on the merged head, including native macOS and Windows CI.
- Each Task has been reviewed by agy / Sonnet.
- Task 4 has been run and recorded.
- The `PLAN-ISSUES.md` items named under Source are marked resolved, or carried forward with a reason. The agy permission item is resolved by the sandbox decision above together with the Task 4 result.
