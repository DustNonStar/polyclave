approve with nits

# Part 2b round 2 review (`git diff HEAD^ HEAD`)

## Items
1. Two daemon tests store strict policy: resolved. `bins/polyclaved/src/hub_api/tests.rs:2092-2099` and `:2477-2484` call `set_review_policy(DailyHeterogeneous, vec![], 3, Strict)` right after `test_hub()`. These are pure insertions; no assertion, input or expected value changed. Both are listed in PLAN-ISSUES.md.
2. PLAN-ISSUES notes: resolved, with one inaccuracy (nit 1). The local_only `hub_session_id` input and the mock review route are both recorded.
3. `RacingScm` `_policy` renamed to `policy`: resolved, `crates/polyclave-hub/src/pr_gate.rs:3390-3392`.
4. Marker placement: resolved. `pr_gate.rs:1381-1396` now builds verdict line, marker, blank line, comments explicitly. The marker is built from the same vendor slug, model and head as the one `submit_review` computes, so the `req.body.contains(&marker)` branch in `scm.rs:677` takes it as-is and there is no double marker. The `scm.rs` single-account fallback (`:680-684`) uses `split_once('\n')` and is correct.
5. No merge method: resolved. `scm.rs:844-848` returns `ScmError::Http { status: 409, message: "the repository allows no merge method; enable squash, merge or rebase merges" }`. This assumes the Http error maps to a 409 at the pr_gate/daemon layer; I did not trace `map_scm_err`.
6. Tests: all four added.
   - Revise as a single-account COMMENT: `scm.rs` `single_account_revise_review_is_a_comment`. It checks the body starts with the verdict line and the mock state is COMMENTED.
   - Rebase fallback and no-method error: `single_account_merge_rebase_fallback_and_no_method`. The mock's graphql handler labels every non-enable mutation "disable", but the test only reads `.1["mergeMethod"]`, so it is correct.
   - Non-mergeable 409: `pr_gate.rs` `single_account_approval_refuses_non_mergeable_pr`. It checks the 409 text, the gate stays AwaitingHumanApproval, and neither merge nor enable ran.

## Unchanged-assertion check
The only removed lines in the diff are the old marker-building code, the `_policy` rename, the `InvalidResponse` return, and the mock review-state mapping (extended with a COMMENT to COMMENTED arm; existing APPROVE and CHANGES_REQUESTED mappings are unchanged). No existing test assertion changed.

## Findings
- nit: `PLAN-ISSUES.md` says the mock review route "also accepts the bot token for a COMMENT event". That acceptance (`scm.rs:1337`) is not in this diff; this round changed only the COMMENTED state mapping (`scm.rs:1346`). The note is acceptable but imprecise.
- nit: `PLAN-ISSUES.md` says `local_only_gate_is_snapshotted_and_escalates_before_scm` gained `hub_session_id`. The code does set it (`pr_gate.rs` ~4577), but it was introduced in an earlier commit, not this one.
- nit (risk, unverifiable here): other daemon tests that run a gate and approve through the default policy, for example `pr_gate_is_async_enforces_i1_recovers_stalled_and_merges_clean_pr` (`tests.rs:4934`), were not given strict policy. It asserts a CLEAN PR merges through `merged_nodes`. The host reportedly flagged only two failures, so it is likely fine, but confirm in the next host gate run.
- No new defects found.
