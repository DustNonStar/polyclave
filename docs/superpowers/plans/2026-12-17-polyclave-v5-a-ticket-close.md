# A-class follow-up · `a-ticket-close`: settle hand-merged lead branches by verified ancestry

**Why (user, 2026-12-17).** Tickets whose lead branch the merge reviewer fast-forwards into main outside the PR gate never close. `tf0499dc1`, `t7ef7fb8a`, `t6278dbc1`, `t88a6922b` and `t8ea2c0f1` are still active. Closing `tf0499dc1` returns "this ticket still has unresolved runs or deliveries" because the Worker result SHAs (`ca42bb7`, `67f5d3c`, `7994f00`, `cd3718a`) have no job_branch merge record (the branch head `877b1ef` was merged by hand). The fix must not weaken the merger-exception rule from a-delivery-close.

**Starting point.** main `22d876d`. `Store::ensure_ticket_close` (`crates/polyclave-store/src/hub.rs`) counts a Worker result as settled only when a merged `job_branch` PR gate matches its result SHA, and treats every non-done Run, `result_source='user'` Run and `resolution='accept'` Run as unresolved. Real hand-merged lead-branch work has no such gate rows.

## Dispatch

New Ticket, budget 3 Runs (one Worker, one review, one fix). Worker `agy` / `gemini-4-hydrogen-medium` / medium. Review `mcode` / `MiniMax-M4` (explicit; mcode "default" is M3.1-Flash), `reasoning_effort: high`, `review_only`. Branch `lead/a-ticket-close` from main `22d876d`. Worker sandboxes cannot run cargo: the host gate runs fmt and checks; post the ready line when macOS and Windows CI are green. Every commit carries the Gemini co-author line from AGENTS.md rule 6. Tests use real temporary git repositories; no real GitHub.

### Task 1 · host-recorded settlement of a hand-merged lead branch

Commit: `fix(hub): settle hand-merged lead branches by verified ancestry`

Allowed paths: `crates/polyclave-store/src/**`, `crates/polyclave-store/tests/**`, `crates/polyclave-hub/src/**`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, the hub_api test modules, `bins/polyclaved/src/lead_mcp_tools.rs` (only if a host tool is needed), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Add a host-recorded production operation, `POST /api/tickets/{id}/settle-lead-merge` (owner/device auth same as `close_ticket`), JSON `{ "merged_sha": "<40-hex>", "merger": "<identity>" }`. It must:
   - verify on the ticket's real `repo_cwd` git repository that `merged_sha` is a full commit in main (`git merge-base --is-ancestor merged_sha main`, or equivalent ref check), refusing a SHA not in main;
   - find the ticket's delivered Worker Runs (`review_only=0`, `result_source='agent'` or a user-accepted result with a real `result_sha`) and verify each `result_sha` is an ancestor of `merged_sha`; refuse if any is not;
   - persist evidence (ticket, run, result_sha, merged_sha, merger identity, verified timestamp) in one store transaction, idempotent for the same evidence and refusing conflicting evidence;
   - extend the normal close check (`ensure_ticket_close` / settled-run logic) so a verified lead-merge record settles the delivered result Runs. Handle resolved failed/cancelled Runs (a resolution is set) and user-accepted result Runs whose result SHA is verified; a pending/running Run, or a non-done Run without resolution, must still block close. Do not clear or bypass `merger_anomaly`; a gate with `merger_anomaly` must still block close (a-delivery-close rule unchanged).
2. After the record, normal `POST /api/tickets/{id}/close {"status":"done"}` must close the ticket. No new dependency; if a new table/column is needed, add the schema + migration for existing databases.

**Acceptance through the real merge path.** In a real temporary git repo, make a lead branch with Worker result commits, fast-forward/merge main to the merged SHA, call the production route with that main SHA and a merger identity, then call the normal close route and assert the ticket becomes done and the evidence is recorded. Add negative tests: a merged SHA not in main is refused; a result commit not an ancestor of the merged SHA is refused; a pending/unresolved Run still blocks; a gate with `merger_anomaly` still blocks close. Tests must fail on main `22d876d` (operation absent). Name any existing test changed in the commit body with the reason.

### After merge (lead/merge reviewer, live daemon)

Restart the daemon on merged main, then record and close `tf0499dc1`, `t7ef7fb8a`, `t6278dbc1`, `t88a6922b` and `t8ea2c0f1` through `POST /api/tickets/{id}/settle-lead-merge` and the normal close route, with each merged main SHA and the merger identity as evidence.
