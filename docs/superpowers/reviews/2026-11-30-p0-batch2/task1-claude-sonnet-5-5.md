Verdict: CHANGES REQUESTED

Reviewed commit 148b4a6 (`fix(hub): derive pr gate high risk on the host`), static review only. The commit touches only `crates/polyclave-hub/src/pr_gate.rs`.

## Blocking

1. **The host rule inspects the Ticket's scope globs, not the paths the Run changed, so it misses the case it exists for.**
   - `crates/polyclave-hub/src/pr_gate.rs:847` calls `host_high_risk_reason(&req.touched_paths)`.
   - `bins/polyclaved/src/hub_api.rs:1311-1312` sets `touched_paths = mandate_paths`, with the comment "Path scope is the Ticket's mandate, never the caller's list".
   - `pr_gate.rs:1070-1076` uses the same field as the allowed-scope globs. The real changed files are read later by `check_touched_paths` -> `read_touched_paths` (`crates/polyclave-core/src/scope.rs:20-34`) via `git diff --name-only`. That list is never passed to admission.
   - Failure scenario: a Ticket with mandate `["**"]` or `["src/**", "**/*.yml"]` produces a Run that edits `.github/workflows/ci.yml`.
     - `host_high_risk_reason(["**"])` returns `None` (no `.github/` prefix, no matching segment).
     - The gate takes one reviewer instead of two, which is the original bug.
   - The ">40 paths" rule counts scope globs, not changed files, so a 41-file diff under `src/**` is not flagged.
   - The new tests pass only because they put concrete paths such as `.github/workflows/check.yml` into `req.touched_paths`. Production never supplies that.
   - Fix: apply the rule to the actual changed paths. Options:
     - Expose a `pub` wrapper around `read_touched_paths(mirror, base_sha, head_sha)` in `polyclave-core`.
     - In `admit_pr_gate`, read `req.mirror_path`, `req.base_sha` and `req.head_sha`.
     - Compute `host_high_risk_reason(&changed)` and OR it with the caller's value.
   - Keep the signature `&[String]` as the plan requires. Add a test whose mandate is `["**"]` and whose real commit touches `.github/`.
   - The plan text says "touched paths" but the field named `touched_paths` is the mandate. If the author judged this a code/plan conflict, Hard rule 5 required reporting it in the receipt. I found no `PLAN-ISSUES.md` entry (see should-fix 1).

## Should-fix

1. `PLAN-ISSUES.md` has no entry for this commit. The only `pr_gate` hits are older items (lines 233, 333-367). Nothing records the mandate-vs-diff conflict. Add a `detail` item describing it and the resolution.
2. The rule lowercases ASCII only and splits only on `/`, as the plan allows. A Windows-style `a\sandbox\x` path would be missed. Git paths are always `/`, so this is harmless once blocking 1 is fixed. Consider `replace('\\', "/")` for defense.
3. The two cases in `host_and_caller_high_risk_require_two_different_vendor_reviewers` share one loop body. Splitting them would make a failure easier to diagnose (nit-level).

## Nits

- `pr_gate.rs:791-832`: the `["auth", ...]` array is rebuilt per segment. Hoist it to a `const`.
- Substring `auth` also matches `author`, `authors.md` and `oauth`. That is per the plan, but it will over-flag. Worth mentioning to the owner.

## Checked and fine

- Every "Do" item exists as written: the function signature and rules at `pr_gate.rs:791-832`, the effective value at `:847`, and both uses at `:887` and `:896` now use `is_high_risk`. The caller's `true` is preserved via `||`. The refusal remains `Error::ReviewerVendor`. The `Off` mode path is unchanged.
- The new tests are `host_risk_identifies_each_path_rule` and `host_and_caller_high_risk_require_two_different_vendor_reviewers`. They would fail if the change were reverted, since the function would not exist and the `.github` case would admit with one reviewer. They do not cover the production data shape (blocking 1).
- No existing tests were changed. Only `pr_gate.rs` changed, so there is no new dependency, no `user_version` bump and no `proto.ts` change. No secrets or private paths were added.
- The `is_high_risk` callers (`tools.rs:150`, `hub_api.rs:1313`, `http.rs:843`) are untouched and remain valid, since the host only raises the value.

## Could not verify

- I did not run cargo (`fmt`, `clippy`, `test`) or the privacy scan.
- The local `main` ref is absent in this worktree, so I reviewed `HEAD~1..HEAD` instead of `main..HEAD`.
- I did not confirm that the new tests compile against the fixtures (`setup_git_and_store`, `good_head_sha`, `Vendor::Agy`) beyond reading `range_request` at `pr_gate.rs:4247`.
