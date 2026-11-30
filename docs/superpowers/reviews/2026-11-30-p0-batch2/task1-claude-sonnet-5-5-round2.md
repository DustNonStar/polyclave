# Task 1 round 2 review (claude-sonnet-5-5)

**Verdict: APPROVE. The round-1 blocking finding and all should-fix and nit items are resolved. No blocking defects. I could not run cargo; this is a static review.**

## Round-1 items

1. **Blocking (risk judged from mandate globs): resolved.** `admit_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:846-854`) now calls `polyclave_core::scope::read_touched_paths(mirror, base, head)` and applies `host_high_risk_reason` to the real changed files. `req.touched_paths` is no longer read for risk. `read_touched_paths` was made `pub` (`crates/polyclave-core/src/scope.rs:30-31`). The `["**"]` mandate set at `bins/polyclaved/src/hub_api.rs:1312` therefore no longer hides `.github/` changes or inflates the >40 count.
2. **Fail closed: confirmed.** `.map(...).unwrap_or(true)` (`pr_gate.rs:853-854`) makes every read error high risk. `read_touched_paths` errors on a non-real mirror (`ensure_real`), an invalid oid, a git spawn failure, a non-zero exit (`scope.rs:84-86`), and non-UTF-8 output (`scope.rs:88-89`). The test `mandate_glob_uses_real_diff_and_fails_closed` covers the missing-mirror case and expects `ReviewerVendor` with one reviewer.
3. **Should-fix, PLAN-ISSUES entry: resolved.** `PLAN-ISSUES.md` has two entries ("risk input is the mandate", "existing admission test contradicts…"), both marked resolved, with the lead's resolution recorded.
4. **Should-fix, backslash normalization: resolved.** `pr_gate.rs:802` does `replace('\\', "/").to_ascii_lowercase()` before the prefix and segment checks. The test `risk_paths_normalize_backslashes` covers it.
5. **Nit, const segment list: resolved.** `SENSITIVE_SEGMENTS` is a `const` slice (`pr_gate.rs:795-804`).

## Can the diff read be fooled?

- **Renames:** no. `touched_paths_args` passes `--no-renames` (`scope.rs:64-72`), so a rename reports both the old and new path.
- **Deleted files:** no. `--name-only` lists deletions, so a deleted `.github/…` file counts.
- **Paths with spaces or odd characters:** no. `-z` with NUL splitting means no quoting and no splitting on spaces. A path containing a backslash is treated as a separator, which is conservative.
- **Head not a descendant of base:** `base..head` in `git diff` is a direct tree-to-tree comparison, not a merge-base diff. The result is a superset in nearly all cases. The one gap is a path that both sides changed identically, which the diff omits even though GitHub's merge-base PR diff would show it. I rate this low and not blocking, because the head is R1-verified as a result of the run's own base. Optional hardening: use `base...head` or check ancestry.
- **A head missing from the mirror:** `git diff` exits non-zero, so the gate fails closed.
- **Environment:** `GIT_*` variables are stripped and config is disabled in the helper (`scope.rs:45-62`), the same hardened path scope checking uses.

## Tests

- **No main test changed.** The diff from 97bf953 to HEAD removes only the two `req.is_high_risk` lines in admission (the old `take(if req.is_high_risk…)` and the `<` check). No pre-existing test lines are deleted or edited.
- **Authorized test change:** `host_and_caller_high_risk_require_two_different_vendor_reviewers` is the Task-1-added test. It now commits a real `.github/workflows/check.yml` via `commit_paths` with a `["**"]` mandate. It keeps the one-reviewer `ReviewerVendor` assertion, then two reviewers succeed, plus the caller-high-risk case. This matches the lead's authorization.
- **New tests:** `mandate_glob_uses_real_diff_and_fails_closed` covers `.github`, 41 files, and an ordinary file (not high risk). `risk_paths_normalize_backslashes` covers backslashes.
- **Fixtures:** existing tests that go through `admit_pr_gate` use `good_head_sha` or `bad_head_sha_1` from the real git fixture (e.g. `pr_gate.rs:2572, 2734, 4268`). The fake `head_sha: "sha"` values at 2837 and 2942 are SCM stubs, not admission inputs. I expect no regressions from fail-closed reads.

## New observations (non-blocking)

- Segment matching uses `contains`, so `author.rs`, `tokenizer.rs` and `oauth.rs` are flagged high risk. This over-classifies safely, and a second reviewer costs little.
- The diff is read even when `review_mode` is Off, where risk is unused. This is harmless and slightly wasteful.
- Risk is computed once at admission. That is correct because the head is fixed by then.
