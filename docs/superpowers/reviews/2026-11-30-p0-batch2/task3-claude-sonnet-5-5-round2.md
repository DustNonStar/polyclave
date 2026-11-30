# Task 3 round 2 review (claude-sonnet-5-5)

**Verdict: approve. All blocking and should-fix findings from round 1 are resolved; four minor, non-blocking notes remain. Not run: I cannot run cargo, so the host gates must confirm every test below passes.**

Reviewed: `2c9ded6` (Task 3) + `3c577c6` (fix). `git diff 97bf953 HEAD --stat` touches 8 files, and the test files only gain lines.

## Round-1 findings

1. **Owner-only access untested (blocking): resolved.**
   - `bins/polyclaved/src/hub_api/tests.rs:12` (`ticket_extension_rejects_device_and_missing_credentials`) builds the real `crate::routes::router` with `LocalAuth::with_store`. It pairs a real device token and expects 403 for it and 401 with no token.
   - The handler check is `bins/polyclaved/src/hub_api/http.rs:~286` (`device.is_some()` -> 403). The auth middleware sets `AuthenticatedDeviceId` at `bins/polyclaved/src/auth.rs:163`.
   - Worker and Hub MCP do not hold the owner token. `/mcp` (`http.rs:20-40`) authenticates a per-turn secret via `store.hub_tool_scope`, and the adapter passes that `ctx.token` (`crates/polyclave-adapters/src/claude.rs:410`). The extend route is only on the owner/device-authenticated `/api` router (`http.rs:95`).
   - A turn secret is neither the owner token nor a device token, so presenting it on `/api` gives 401. No test presents a turn secret to `/api`. The separation is structural, which I consider acceptable.

2. **No test for the live-schema upgrade (blocking): resolved.** `crates/polyclave-store/tests/store.rs:13` (`ticket_budget_upgrade_preserves_references_and_is_idempotent`):
   - It seeds a ticket with child rows in `runs`, `pr_gates` and `remote_dispatches`.
   - It rewrites the live CHECK back to `BETWEEN 1 AND 20` via `writable_schema`, and asserts that setting `max_runs=100` then fails.
   - It reopens the store twice. Each time it asserts that the ticket and child rows are preserved (count 1), that `pragma_foreign_key_check` returns 0, and that `max_runs=100` is writable.
   - Idempotent reopen is covered by the loop.
   - Errors are no longer ignored. `crates/polyclave-store/src/writer.rs:314-317` now propagates the restore error with `?` instead of `let _ =`, and it saves and restores the prior `foreign_keys` value (`writer.rs:298`).
   - Gap (minor, see note A): no test asserts that the `foreign_keys` pragma is ON after upgrade.

3. **Unrequested `blocked_on_user` -> `active` flip (should-fix): resolved and now tested.**
   - `crates/polyclave-store/src/hub.rs:~494` flips only when `used >= limit`, that is, when the block is the budget exhaustion.
   - `crates/polyclave-store/tests/store.rs:~58` (`extending_only_unblocks_exhausted_tickets_and_preserves_create_replays`) asserts that a block with budget left stays `blocked_on_user`, and that an exhausted ticket becomes `active`.
   - The behaviour is recorded in `PLAN-ISSUES.md:506-508`. It is still a choice beyond the plan text, but it is now documented.
   - Caveat: a `blocked_on_user` ticket with `used >= limit` that was blocked for another reason would also be reactivated. That is not distinguishable from the data model, so it is acceptable.

4. **Schema CHECK change not in PLAN-ISSUES.md (should-fix): resolved.** `PLAN-ISSUES.md:506-508` records the 20->100 widening, the rebuild with preserved child references, and the absence of a `user_version` bump.

5. **Replaying the original ticket create after an extension conflicts (should-fix): resolved.**
   - `crates/polyclave-store/src/hub.rs:~529` (`hub_ticket`) changes `prior_budget!=max` to `prior_budget<max`.
   - `bins/polyclaved/src/hub_api/tools.rs:491` (`create_or_update_ticket`) changes `v!=budget` to `v>budget`.
   - Tests: `bins/polyclaved/src/hub_api/tests.rs:~66` (`ticket_tool_accepts_original_budget_after_extension`) and `crates/polyclave-store/tests/store.rs:~95-105`. The latter also asserts that a different title or different mandate still conflicts.
   - Side effect (minor, see note B): any smaller `max_runs` is now accepted on replay, not only the original value.

6. **Weak hub-tool-list assertion (should-fix): resolved.** `bins/polyclaved/src/hub_api/tests.rs:~204` now iterates `tool_list(true)` and asserts that no tool name contains `extend`. It checks names instead of string-matching the serialized JSON.

## No other test changed

The only removed test line in the range is the Task 3 assertion `!json!(tool_list(true)).to_string().contains("extend_ticket")`, which the fix commit replaced. It is not a pre-existing test. No pre-existing test was altered.

## New defects and notes (non-blocking)

- **A. `foreign_keys` restore is not asserted.** The code is correct at `writer.rs:298/317`, but a regression back to a hard-coded `true` or `false` would pass the test. A cheap assertion would be a `PRAGMA foreign_keys` read on the reopened store.
- **B. Replay check is looser than "original budget".** `prior_budget<max` and `v>budget` accept a replay with `max_runs` smaller than the saved budget, not only the original. This is harmless for idempotency, but an explicit "original or current" comparison would be tighter. It is not worth blocking on.
- **C. Error masking in the upgrade.** At `writer.rs:317`, if the rebuild fails and the pragma restore also fails, the restore error replaces the rebuild error. The rebuild error is more useful. This is very unlikely and cosmetic.
- **D. Upgrade needs no index or trigger handling.** I checked `crates/polyclave-store/src/schema.sql`: `tickets` has no indexes, triggers or views, so `DROP TABLE` loses nothing. The `INSERT ... SELECT` column list is explicit.
- **E. Change log.** The change-log requirement (item 3 of the plan) is met through `publish_ticket` in `extend_ticket_budget` (`hub.rs:~503`). Neither round added an explicit test that the ticket update is published; this is unchanged from round 1 and not blocking.
