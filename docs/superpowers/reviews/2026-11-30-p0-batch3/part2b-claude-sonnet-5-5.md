Verdict: approve with nits

Scope: `git diff HEAD^ HEAD` (commit 8fe089c). I could not run cargo; this is a read-only review of the diff.

## Do items

- **Item 4, preflight per policy: met.**
  - `preflight_repo` takes the policy (`scm.rs` trait, `GitHubScmClient` impl).
  - The `SingleAccount` branch reads `/user` and `/repos/{o}/{r}`. It flags `archived` and a missing `permissions.push`, and records the squash, merge-commit and rebase flags in `PreflightReport`.
  - `Strict` keeps its five checks, and the missing-reviewer-token issue is retained.
- **Item 5, single-account review and merge: met.**
  - Review is posted as `Comment` with the bot token (`pr_gate.rs` ~1364, `scm.rs` `submit_review`).
  - The body's first line is `Polyclave review verdict: approve|revise`, and the marker is inserted after it.
  - The gate ends in `AwaitingHumanApproval`, and the single-account approve path never arms auto-merge.
  - `merge_single_account` picks SQUASH, then MERGE, then REBASE, and pins `expectedHeadOid`.
  - The head-moved check and the existing merge-state checks are kept.
- **Item 6, strict unchanged: met.** Strict still uses `merge_pull_request` and `arm_and_enable`. The dispatch is guarded by `scm_policy == Some(SingleAccount)`, so a gate with a `None` policy behaves as strict.
- **Scope:** nothing outside Part 2b was built. There is no `user_version` bump, no Cargo change and no new dependency. The `store.ts` literal gains `scm_policy: 'single_account'`; this is the only UI change.

## Tests

The new tests show the behaviour:
- Preflight: `single_account_preflight_requires_push_and_an_unarchived_repository` covers pass, archived and no-push.
- Merge method: `single_account_merge_chooses_allowed_method_and_pins_head` covers MERGE selection and the head pin.
- Review body: `single_account_review_uses_bot_token_and_preserves_verdict_first`.
- Gate: `single_account_gate_posts_comment_and_merges_only_after_approval` asserts the `Comment` event, the verdict first line, no `enable` op, and a `merge` op only after approval.
- Moved head: `single_account_approval_refuses_a_moved_head`.
- HTTP: the policy default and unknown-value tests in `hub_api/tests.rs`, and the snapshot-preservation test.
- Local-only reason: the `local_only_unavailable` reason assertion is present.

## Findings

1. **nit** — `scm.rs` mock GitHub server (review route, ~1338). The existing check "review must use reviewer_token" was relaxed to also accept the bot token with a `COMMENT` event. This is a change to shared test infrastructure, and it is not listed in `PLAN-ISSUES.md`. It is needed and narrow, but it should be recorded. The `local_only` test also gained `req.hub_session_id = Some("hub".into())`, which is a new input. The authorization covers the reason assertion, and the entry names it, but the input change should be stated explicitly.
2. **nit** — `pr_gate.rs` ~3385. The `RacingScm` wrapper names its parameter `_policy` and then uses it. Rename it to `policy`.
3. **nit** — `scm.rs` `submit_review`. The marker is spliced into the body by splitting on `lines()`. This drops a trailing newline and any `\r`, which is harmless. It silently relies on the verdict being the first line. A body with an empty first line would put the marker first.
4. **nit (coverage)** — No test posts a `revise` verdict as a single-account `COMMENT`. No test covers the `merge_single_account` failure path where no merge method is allowed: it returns `InvalidResponse`, which is a misleading error. No test covers the `merge_commit` or `rebase` fallbacks beyond MERGE. The non-mergeable single-account 409 branch (`pr_gate.rs` ~1700) has no test.
5. **nit** — `SingleAccount` preflight ignores `base_branch`, which is acceptable per the spec. `reviewer_login` is left empty. Check that no consumer assumes it is non-empty.
6. **info** — The Part 2a nits about non-UTF-8 paths, `generated` file names, extra tests and the 1b early stop are not in this diff. They belong to Part 1 and are not verifiable here.

## Secrets and leaks

No token or raw response body appears in the new code. Errors use the existing `ScmError` types. The review body contains only the reviewer's comments, with no local paths added.
