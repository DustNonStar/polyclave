# Task 4 review (apply github branch protection on request)

**Verdict: revise** (one real defect to fix, one open GitHub-behaviour gap; the rest is nits)

Reviewed `git diff HEAD~1 HEAD`. I did not run anything. GitHub behaviour below is from memory of the docs and is marked where uncertain.

## What checks out

- Route `POST /api/settings/repo-scm/apply-protection` (`bins/polyclaved/src/hub_api/http.rs:94`). It is a REST route only. Nothing in the diff touches the MCP tool surface, so it is not reachable from a Hub or Worker MCP tool.
- `confirm` is compared with `Some(json!(true))` (`http.rs:304`, `apply_branch_protection`). The string `"true"`, `1` and a missing field are all refused with 400 "confirm must be true". `deny_unknown_fields` is set.
- The enabled-mode check is `setting.is_some_and(|s| s.protected_mode.is_some())` and returns 409 with the plan's text. The slug goes through `valid_repo_slug`, which is the old inline check extracted unchanged and still used by `save_repo_scm_setting`.
- The PUT body for absent protection matches the plan exactly (`crates/polyclave-hub/src/scm.rs:517` onward). The test asserts it as JSON.
- The existing-protection path PATCHes only `.../required_pull_request_reviews`. It carries over exactly `dismiss_stale_reviews`, `require_code_owner_reviews` and `require_last_push_approval` from the GET, and the test proves that. Nothing else is sent.
- A 403 maps to `ProtectionForbidden{plan}`. The route returns the two exact texts with 409, and every other error becomes a fixed 502 string. No GitHub body is returned: `ScmError::Http.message` is dropped in the `map_err`, so it is neither kept nor returned.
- The new variant is covered in `map_scm_err`, `remote_answer_is_definite` and `scm_error_kind` in `pr_gate.rs`. A trait default exists for `apply_branch_protection`, so other `ScmClient` impls still compile.

## Findings

### 1. important: `base_branch` is only checked for non-empty (`http.rs:304` onward; `scm.rs:517` onward; `scm.rs:1326`)

The plan says to validate slug and branch. The route only does `base_branch.trim().is_empty()`. `encode_branch_path` keeps `.` and `/` literal. A value such as `x/../../../other/repo/branches/main` therefore survives into the URL, and the URL parser normalises the dot segments. The bot token then reads and writes protection on a different repository, or on a different endpoint ending in `/protection`.

The mode and confirm checks apply to `repo_slug`, not to the repository actually hit, so this bypasses the "mode must be on" guard. Exposure is limited by the local auth token and the person-confirm step, but it is a real scope hole in a write path.

Fix: reject `.`/`..` and empty segments, control characters, and a leading `-` or `/`. Alternatively, percent-encode dot segments for this call. Add a test.

### 2. important: classic protection with no `required_pull_request_reviews` section (`scm.rs`, existing/absent branch in `apply_branch_protection`)

Any 200 from the GET takes the PATCH branch, even when `required_pull_request_reviews` is `None` (for example, only status checks are protected).

- My recollection of GitHub's behaviour, **uncertain**: the sub-resource endpoint `PATCH .../protection/required_pull_request_reviews` returns 404 ("Pull Request Review Protection not enabled") when that section does not exist, as the matching GET does. It does not create the section. I could not verify this, and it is worth a live check.
- If that is right, the user gets a 502 "GitHub branch protection request failed" for a common repository shape, with no useful message.
- A fall-back to the plan's PUT is unsafe as written. PUT replaces the whole protection, so the plan's body would reset `required_status_checks`, `restrictions` and `enforce_admins`. That violates "nothing else changes".
- A correct fallback must either rebuild the full PUT body from the GET, or refuse with an explicit 409 text. At minimum, handle a PATCH 404 with a specific message rather than a generic 502.
- No test covers this case.

### 3. nit: count is forced down to 1

This follows the plan literally. If the existing count is 2 or more, applying lowers it. Consider `max(existing, 1)`, or document that the plan wants exactly 1.

### 4. nit: plan-403 detection is a loose substring match (`scm.rs`, `map_err` at the end of `apply_branch_protection`)

`message.contains("plan")` also matches unrelated 403s such as "explanation". Rate-limit and SSO 403s are reported as "cannot change branch protection here", which is acceptable. Prefer matching "upgrade" or a documented phrase.

### 5. nit: test gaps

- The 403 tests inject the error only on the GET. A 403 returned by the PATCH or PUT itself, which is the realistic place for the plan message, is untested.
- No test covers a missing SCM client (409 "GitHub account is not configured"), a PATCH 404, or a hostile `base_branch`.
- `confirm: "true"` and `confirm: 1` are not tested. The code is right, but the plan says "literally".
- Several new closures and the `map_err` in `http.rs` are long single lines, which is ugly.

## Summary

The plan's contract is implemented faithfully and the gates are green. I would hold approval for the `base_branch` validation (1). I would also want the no-reviews-section case (2) either handled with a clear refusal or verified against GitHub.
