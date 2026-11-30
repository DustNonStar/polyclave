Verdict: CHANGES REQUESTED

Review of Task 3 (commit 2c9ded6, `feat(daemon): let the owner extend a ticket run budget`), static only.

## What checks out

- Route `POST /api/tickets/{id}/extend` with `{"add_runs": n}` exists (`bins/polyclaved/src/hub_api/http.rs:95`, handler at `:276-299`). It returns the updated `TicketIntent`.
- `1..=20` is enforced in the store (`crates/polyclave-store/src/hub.rs:484-486`). `Error::Invalid` maps to 400 (`bins/polyclaved/src/routes.rs:~160`).
- Unknown ticket gives `NotFound` and 404. A closed ticket (`done`/`cancelled`) or a total over 100 gives `ConflictError` and 409 (`hub.rs:489-491`).
- The change is recorded through `publish_ticket` (`hub.rs:~503`), which appends a `ChangeTopic::Ticket` change-log entry like other ticket updates.
- No Hub tool is registered in the diff, and a Hub-tool-list test exists.
- No new dependency, no `user_version` bump, no `proto`/`proto.ts` change, no UI change.
- No secret, token or private path appears in the code or errors.
- No existing test was modified, so `PLAN-ISSUES.md` needs no test-change entry (see should-fix 4 for the schema change).
- The `max_runs` CHECK was widened from 20 to 100 in `schema.sql:63`, and a live-schema upgrade (`writer.rs:289-318`) follows the sanctioned pattern. This was necessary: without it an extension past 20 would violate the CHECK.

## Blocking

1. **The owner-only requirement is not tested, and the guard is only as strong as the "device" notion.** The handler rejects only requests carrying `AuthenticatedDeviceId` (`http.rs:282-290`). Do-item 2 is the security-relevant part of this Task, yet no test sends a device-token request and expects 403. Reverting the guard would leave every new test green.
   - Fix: add a test that pairs a device, calls the route with its token, and asserts 403. Add one asserting that an unauthenticated call gets 401.
   - Also confirm that Worker and Hub MCP scopes never hold the owner token. I could not verify this statically. If a Worker can read the owner token from its environment, the "not reachable from a Worker" claim fails. State in the receipt what the Worker process receives.
2. **No test covers the live-schema upgrade (`writer.rs:289-318`).** It rebuilds `tickets` for every existing install. It drops and renames a table referenced by `remote_dispatch.rs:25`, `stage2.rs:58,101,136` and `writer.rs:380`, so a mistake would corrupt a user database. The only coverage is that fresh databases are created already at 100.
   - Fix: add a store test that creates a database with the old `BETWEEN 1 AND 20` table, with rows in `tickets` and in a child table. Reopen it, then assert the rows and FK links survive and that `max_runs` 100 is accepted. Assert a second reopen is a no-op and that `PRAGMA foreign_key_check` is empty.

## Should-fix

3. **Unrequested behaviour: `blocked_on_user` becomes `active` (`hub.rs:492-496`).** The work list says "raises `max_runs` by `n` for an open Ticket" and nothing else. This status flip is untested and not in the plan. It may be sensible, because `reserve_ticket` requires `active` (`crates/polyclave-store/src/lib.rs:~110`), but it changes state the owner did not ask for. It also fires when the ticket was blocked for a different reason that happens to coincide with `used >= limit`.
   - Fix: either remove it, or keep it with a test and a note in `PLAN-ISSUES.md`. Rule 5 asks for a plan-vs-code conflict to be reported, not silently decided. Extending a `proposed` ticket is consistent with "open" but is also untested.
4. **No `PLAN-ISSUES.md` entry for the schema CHECK change.** `schema.sql` changed an existing constraint and nothing records it. Add a `detail` item saying it is needed for the 100 cap and applied through the upgrade pattern.
5. **Regression in idempotent ticket creation.** `bins/polyclaved/src/hub_api/tools.rs:491` and `hub.rs:525` compare a replayed create request's `max_runs` with the stored `max_runs`. After an extension, replaying the original create (same `message_id`, `max_runs` 4) sees 5 and returns `ConflictError` (`tools.rs:493`), where it used to be idempotent.
   - Fix: compare against the original budget, or ignore `max_runs` on replay for an extended ticket. Add a test.
6. **The Hub-tool-list test is weak.** It asserts that the serialized tool list lacks the substring `"extend_ticket"`. A tool named `extend_budget` would pass, and the assertion also passes before the change.
   - Fix: assert that no tool name contains `extend`.

## Nit

7. `owner_can_extend_exhausted_ticket_budget` sets `runs_used=1` with a raw `UPDATE`. That is fine, since the first test covers dispatch end to end. No change needed.
8. The read-modify-write in `extend_ticket_budget` is serialized by the single writer job (`self.write`), so concurrent extends cannot race past 100. No change needed.

## Tests (new) against the plan

- Extend then dispatch a Run that was refused for budget: `extended_ticket_can_dispatch_a_previously_budget_refused_run`. It would fail if reverted, because the route would 404.
- Bounds `0`, `21`, and a total over 100: covered in `owner_can_extend_exhausted_ticket_budget`, which repeats `+20` until the total reaches 100 and then expects 409 for `+19`.
- Unknown Ticket: covered (404), plus a closed-ticket 409.
- Hub tool list has no extend tool: covered, but weakly (see 6).

## What I could not verify

- Nothing was compiled or run (no cargo/npm), so fmt, clippy and the tests are unconfirmed. In particular, I did not confirm that `insert_ticket`, `mesh_pair`, `authed_post`, `remote_worker_run`, `tool_list` and `daemon_router` exist with the signatures the tests use.
- Whether the `foreign_keys` pragma state after `upgrade_ticket_budget` matches the connection's earlier setting. The code sets it to true unconditionally, and `let _ =` ignores a failure.
- Whether the rename leaves child-table FK text intact on the bundled SQLite version.
- Whether Worker or Hub MCP processes can reach the owner token (blocking item 1).
