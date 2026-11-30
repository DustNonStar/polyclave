Verdict: CHANGES REQUESTED

Reviewed `0cef097..HEAD` (commits f760d2f, 739ec1d, e1e74e6; f760d2f has the same subject as 739ec1d) and the Task 3 PLAN-ISSUES.md entry. I read the diff and the code around it. I did not run any tests.

## Blocking

1. **The HTTP run path does not surface the vendor message and returns 500.**
   - `run_pr_gate` calls `start_pr_gate_async(...).map_err(map_hub_err)` at `bins/polyclaved/src/hub_api/http.rs:~868`.
   - `map_hub_err` (`http.rs:505-530`) has no `ReviewerVendor` arm, so the error falls into `_ =>` and becomes `500 internal "Host operation failed"`.
   - The only HTTP arm added is in `map_page_err` (`http.rs:715`). That function serves `pr_gate_diff` and `approve_pr_gate`, which never produce this error.
   - Before this change the same refusal was `Error::Policy`, which `map_hub_err` mapped to 409. So it is a regression: 409 became 500, and the message is not shown.
   - This fails work-list item 4 and the PLAN-ISSUES resolution ("map it to the same HTTP status as `Error::Policy`").
   - Fix: add `Error::ReviewerVendor => HttpError(StatusCode::CONFLICT, "policy", "reviewer vendor must differ from the author vendor")` to `map_hub_err`. Optionally remove the dead arm in `map_page_err`.

## Should-fix

1. **No test covers the HTTP or Hub tool surface of the refusal.**
   - `bins/polyclaved/src/hub_api/tests.rs` is untouched.
   - A test posting to `/pr-gates/{id}/run` with a same-vendor reviewer would have caught the blocking issue.
   - Add one test for the HTTP status and body, and one for the Hub tool returning the message.
2. **The Hub tool returns the refusal as `Ok(json!({"error": ...}))`** (`tools.rs:172-176`).
   - Callers that check for `Err` will see a success.
   - Confirm this matches how other tool refusals are reported. If it does not, return `Err` and map it at the tool boundary.
3. **A missing reviewer configuration is now reported as a vendor refusal.**
   - With an empty reviewer list and no Reviewer preset, `admit_pr_gate` returns `ReviewerVendor` (`pr_gate.rs:~843-849`). It used to return `Policy`.
   - The requirement is that `ReviewerVendor` is returned only for the vendor refusal. "No reviewers configured" is arguably a different refusal.
   - Fix: return `Error::Policy` when `configured.is_empty()`, and keep `ReviewerVendor` for reviewers that exist but are same-vendor. Add a test for the empty case.

## Nit

- `pr_gate.rs:~4893`: there is no blank line before the new `#[test]` or before `struct RevisionSeatReviewer`. Run rustfmt.
- `lookup_author_launch` still returns model and effort, and the call site discards them with `let (author_vendor, _, _)`. Consider returning only the vendor.

## Checked and fine

1. **Vendor enforcement in `admit_pr_gate`.**
   - `daily_heterogeneous` selects only different-vendor reviewers and takes 1, or 2 for high-risk (`pr_gate.rs:828-841`).
   - `token_saver_blind` and `milestone_cross_review` keep all seats, then require at least 1 different-vendor seat, or 2 for high-risk (`:843-849`).
   - The preset fallback feeds `configured` before the check (`:808-826`), so a same-vendor preset alone is refused.
   - `is_distinct_reviewer` is a vendor comparison only (`:663`) and has no other caller.
   - The HTTP run path and the Hub tool both reach `admit_pr_gate` through `start_pr_gate_async` (`hub_api.rs:1164`).
   - `council.rs` does not share this logic. It only uses `redact_case_insensitive`.
2. **`ReviewMode::Off`** skips the whole reviewer block (`:803-805`) and is unchanged.
3. **Existing-test changes.**
   - Only two existing tests changed: `identical_vendor_model_effort_is_rejected_...` and `full_pr_gate_disposable_worktree_...`. Both are listed in PLAN-ISSUES.md.
   - The changes are the matched variant, plus the distinct-effort expectation from admitted to refused (the authorized one).
   - No fixture vendor changed, and `tests.rs` is untouched.
   - Error variant: the plan said `Policy`. The reviewer resolution in PLAN-ISSUES.md authorizes `ReviewerVendor`.
4. **New test coverage.**
   - `cross_vendor_admission_requires_enough_different_vendor_seats` covers all three modes, high-risk with one different-vendor seat (refused) and with two (admitted), all-same-vendor seats, one different seat, and same-vendor-different-model.
   - Same-vendor-different-effort is covered in the changed existing test, and every table row also uses a different effort.

## Could not verify

- I did not run `cargo build`, `cargo test`, rustfmt or clippy, so I cannot confirm the tests pass.
- I did not confirm that `setup_git_and_store` makes the author vendor Codex, which the new table assumes.
- I did not check whether the UI or other clients depend on the previous 409 body for this refusal.
- I did not check which other tool paths use the `Ok(json!({"error": ...}))` convention.
