

## settle-rebased — accept patch-equivalent Run commits in settle_lead_merge

Commits (result branch polyclave/r948c6b6c @ d5b53a8, based on main 621c912):
32b5203 fix(hub): settle a lead merge whose Run commits were rebased (Run r5c34d876, agy / gemini-4-neon-medium, reasoning_effort medium)
d5b53a8 fix(hub): reject unverified merge commits and fix settle-rebased tests (Run r948c6b6c)

Changes:
- Hub::settle_lead_merge keeps ancestor check first (verified_by="ancestor"). For non-ancestor result_sha: validates base_sha 40-hex commit, requires base_sha ancestor of result_sha, refuses if git rev-list --merges base..result is non-empty, runs git cherry <merged_sha> <result_sha> <base_sha> via run_clean_git, strictly accepts only non-empty output where every line is "- <40-hex-sha>", refuses "+" (naming Run and first missing commit), empty range, missing/invalid base, non-UTF-8/garbled output/git failure, and requires parsed matched count == git rev-list --count result --not merged base; records verified_by="patch_equivalent". Full-SHA, refs/heads/main, merger identity and unresolved non-done Run rules unchanged.
- ticket_lead_merges gains verified_by (ancestor|patch_equivalent, idempotent ALTER TABLE migration default ancestor); LeadMergeRunEvidence gains serde-default verified_by; Store adds LeadMergeCandidate and lead_merge_candidates_with_base (lead_merge_candidates preserved); settlement persist/read/conflict checks include verified_by; old rows read ancestor.
- Tests: parse_git_cherry_output unit test; real HTTP route scratch repo tests for rebased chained Runs (both patch_equivalent, repeat settle, ticket close done), changed content/missing commit/invalid base/empty range refusals naming correct Run, merge commit + non-ancestor base refusal, ancestor run verified_by ancestor; store old-row/legacy-JSON migration and verified_by persistence test. No main tests changed/weakened.
- Review ra999cfa5 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES with 4 blockers (unique worker_session_id fixture, fmt, type_complexity, git cherry omits merge commits) fixed by d5b53a8. Review ran store 149 tests, store settlement 3/3, parser test; privacy scan clean.

Checks: Worker reports cargo fmt --check and clippy -D warnings clean after fix. Host gate must run fmt/clippy/full workspace tests/privacy scan; macOS and Windows CI. After merge and daemon restart, merge reviewer settles td1783ff4 with merged_sha fbec85a and closes it done.

### Merge review verdict — settle-rebased (merge reviewer, 2026-12-18): MERGED

Ticket tf7f062d5 (3 of 3 Runs: Worker r5c34d876, review ra999cfa5, fix r948c6b6c). The dsh review (`deepseek-flash` / max, its first job as reviewer) ran fmt, clippy and the store tests itself and gave REQUEST CHANGES with four blockers. The most important: `git cherry` omits merge commits, so a merge commit with extra content inside the Run range would settle (reproduced in a scratch repo). The fix refuses any merge commit in `<base_sha>..<result_sha>`, requires `base_sha` to be an ancestor of `result_sha`, and requires the count of `-` lines to equal `git rev-list --count <result> --not <merged> <base>`. The merge reviewer read the final `settle_lead_merge` and the merge-commit test (an evil `--no-ff` merge that adds a file is refused and named). The ancestor path, full-SHA checks, `refs/heads/main`, the merger identity and the unresolved-Run refusal are unchanged; no main test changed. Old rows read as `verified_by = ancestor`.

The branch was based on main 621c912, so main fast-forwarded to 95cef5d with no rebase. Host at 95cef5d: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1212 passed, 0 failed, all ten settlement tests ok. CI check 50353430827: macOS and Windows passed; privacy-scan passed.

After the merge the daemon was rebuilt at 95cef5d and restarted with a clean environment (pid 27214). td1783ff4 (reviewer-shell-followups, rebased before its merge) settled with `merged_sha` fbec85a: all four Worker Runs `verified_by: patch_equivalent`. tf7f062d5 settled with d5b53a8: both Runs `ancestor`. Both tickets are closed as done. Follow-ups from the review: patch-ids ignore whitespace-only differences (inherent to `git cherry`); the store recheck does not include `base_sha`; `git` could get `--no-color` against a local color config.
