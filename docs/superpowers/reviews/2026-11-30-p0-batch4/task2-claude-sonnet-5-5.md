Verdict: approve with nits

Reviewed `git diff HEAD~1 HEAD` (pr_gate.rs, scm.rs) against Task 2 and the Hard rules. I could not run cargo; the host reported all gates green.

## Checked and correct

- Single-account preflight reads classic protection and `rules/branches/{base}` with the bot token (`scm.rs:515-531`).
- 404 gives None. 403 gives None only through the new `forbidden_is_none` flag, so it is never a failure (`scm.rs:380`). Neither the 403 body nor any raw body reaches an error, log or issue. Other statuses still go through `sanitize_error_body` as before.
- The required count is `classic.max(rules)`. `GitHubRequiredReviews` has `#[serde(default)]` on the count, so rules of other types or with other parameter shapes cannot break deserialization.
- The issue text matches the plan byte for byte (`scm.rs:~552`). `branch_protected`, `approval_required` and `required_approving_review_count` are filled in. `passed` stays `issues.is_empty()`.
- The gate fails on `!preflight.passed` before any push (`pr_gate.rs:1328-1340`).
- Strict still calls `rest_optional(..., false)`, so a 403 there is an error exactly as before (`scm.rs:622-627`).
- The backstop `blocked_detail` (`pr_gate.rs:2124`) queries `reviewDecision` only when the policy is `SingleAccount` and the state is `BLOCKED`. Any other policy, state, decision or query error keeps the old text. It is wired into both 409 sites. The GraphQL node id goes in as a variable, not interpolated.
- Existing tests are unchanged. Only struct fields were added to the mock state and `RacingScm`, which rely on `Default`.

## Findings

1. **Low (security/robustness), `scm.rs:517,526`.** `base_branch` is interpolated raw into the two new URL paths. This repeats the existing strict pattern at `scm.rs:620`, but it adds two more bot-token GET calls built from an unvalidated branch name. I found no branch-name validation upstream of `preflight_repo`; `pr_gate.rs` only formats it into `refs/heads/`.
   - A name containing `#`, `%` or spaces silently changes the request or breaks it. `#` is legal in git branch names.
   - A name with `..` is blocked by git ref rules, but nothing in Hub enforces that here.
   - `parse_repo_slug` rejects `?`, `#`, `\` and `..`, but not `%`.
   - Suggest percent-encoding each segment of the branch, keeping `/` as a separator, in all three call sites. At minimum, reject unsafe characters.
   - Because the new reads fail open on 404/403, a mangled path means "none", which turns the new refusal off silently for such branches.

2. **Nit, `pr_gate.rs:2122-2141`.** `blocked_detail` was inserted between the doc comment of `is_immediately_mergeable` and the function. The doc comment "True when GitHub's mergeStateStatus..." now attaches to `blocked_detail`. Move `blocked_detail` above that comment.

3. **Nit (tests), `scm.rs:1547`.** The preflight test never checks mixed readings:
   - one source 403 and the other requiring a review;
   - the classic count and the rule count both present with different values, to prove the max;
   - a 403 on classic with a 404 on rules.

   The "no push" assertion (`prs.is_empty()`) is trivially true at preflight level. A gate-level test that a failed preflight performs no push is not in this diff. The existing preflight-failure tests may cover it, but I did not verify that.

4. **Nit (tests), `pr_gate.rs:5348`.** The backstop test covers `REVIEW_REQUIRED` and `APPROVED` only. It does not cover a null decision or an error from the review-decision query. It also does not cover strict or designated-merger policies with `BLOCKED` and `REVIEW_REQUIRED`, which would prove they keep the old text. The code is correct for these cases.

5. **Nit, `scm.rs:512-540`.** A non-403 and non-404 error (for example a 500 on `/rules`) fails the whole preflight with a mapped error. That is arguably right, since the status is neither none nor unknown, and the plan does not say. Worth a conscious decision. Some rate-limit 403s are also treated as "unknown", which fails open. That follows the plan.

No correctness defects found in the required behaviour.
