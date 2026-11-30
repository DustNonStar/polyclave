# Review: P0 batch 4, Task 1 (Part 1a `d536eda`, Part 1b `bd95c09`)

**Verdict: approve with nits.** One finding (F1) breaks the "on but unconfigured cannot be stored" rule through the global policy. Fix it no later than Task 3.

Reviewed by reading `git diff HEAD~2 HEAD`. I did not run cargo.

## Checked and correct

- **PUT validation.**
  - Texts and order match the plan: slug, merger login, reviewer token (409), then `merger_login` on a non-merger mode (`bins/polyclaved/src/hub_api/http.rs:214-230`).
  - The login rule (1–39 characters, ASCII alphanumeric or hyphen, no leading or trailing hyphen, no `--`) is correct.
  - The test covers the ordering: `second_account` plus `merger_login` with no token gives 409.
- **Reviewer token.** It is checked only through `ScmClient::has_reviewer_token() -> bool`, which reads `reviewer_token.is_some()`. No value reaches a response or a log.
- **Slug case.**
  - Lookups use `lower(repo_slug)=lower(?1)`.
  - `set_repo_scm_setting` deletes the case variants and then inserts the new row, so a case-only change replaces the row (store test `repo_scm_settings_match_case_insensitively`).
  - The hub test uses a stored `Org/Repo` against the fixture's slug and reaches the override.
- **Schema.**
  - `CREATE TABLE IF NOT EXISTS`, and a guarded `ALTER TABLE pr_gates ADD COLUMN merger_login`.
  - There is no `user_version` change.
  - The round-trip test reopens the store.
- **One policy function.**
  - `pr_gate_defaults` and `prepare_pr_gate_run` both call `effective_scm_policy` (`bins/polyclaved/src/hub_api.rs:1465`, `1534`, `1655`).
  - The local-only fallback and strict-without-origin cases are unchanged:
    - global `LocalOnly` returns early;
    - `SingleAccount` with a missing or non-GitHub origin returns `LocalOnly`;
    - `Strict` is returned as before.
  - The fallback comes before the per-repository override, as the plan orders it.
- **Existing gate on re-run.** A gate with a snapshotted policy keeps its policy and merger (`hub_api.rs:1652`).
- **DesignatedMerger escalation.**
  - It escalates at the top of `execute_admitted_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:1270`), before the origin check, the push and any SCM call.
  - The gate snapshots `merger_login`.
  - The test asserts that nothing was pushed, that there were no SCM operations, and that a Hub notice was queued.
- **Existing tests.** Changes are limited to `merger_login: None` and `None` literals, as recorded in PLAN-ISSUES.md. No assertion changed.
- **Enum arms.** `AwaitingMerger` is added to the attention match and the two inspector switches.

## Findings

### F1 (important): the global policy can store an unconfigured DesignatedMerger
`bins/polyclaved/src/hub_api/http.rs:295-320`: `ReviewPolicyBody.scm_policy` deserializes the whole `ScmPolicy`, which now includes `designated_merger`.

- `PUT /api/settings/review-policy` can therefore store `designated_merger` globally, with no login.
- `effective_scm_policy` returns `(DesignatedMerger, None)` for that gate (`hub_api.rs:1489-1496`, which returns `stored` unchanged).
- Task 3 would then open a PR and request a review from a missing login.
- This is the "on but unconfigured" state that decision 16 says must not exist.

Fix: reject `designated_merger` in the review-policy PUT, or map or reject it in `effective_scm_policy`.

### F2 (nit): defaults and prepare can look up different slugs
- `pr_gate_defaults` looks up the override by the origin's slug (`hub_api.rs:1527-1534`).
- `prepare_pr_gate_run` looks up by `inputs.repo_slug`, then the existing gate's slug, then `defaults.repo_slug` (`hub_api.rs:1645-1656`).
- With a user-supplied slug that differs from the origin's, the defaults route can report a policy or merger that the gate does not use.
- The plan asks that the two "cannot disagree". They share the function but not the key.

### F3 (nit): the snapshot policy feeds the function for an existing gate
- For an existing gate, `stored_policy` is the gate's snapshot, and `pr_gate_defaults` runs the resolver on it (`hub_api.rs:1636-1640`).
- The result is only used for the slug and the branch, so there is no defect today.
- A legacy gate with `scm_policy = None` is re-resolved against the current override, so it can switch policy mid-flight. That is a narrow edge case.

### F4 (nit): `AwaitingMerger` shows the wrong attention text
`crates/polyclave-proto/src/attention.rs:17-19` and the inspector use "PR gate awaiting your approval" for `AwaitingMerger`. In that state the person has already approved and the merger is the one waiting.

Task 3 or Task 5 should fix this.

### F5 (nit): store-level validation is missing
`Store::set_repo_scm_setting` (`crates/polyclave-store/src/repo_scm.rs:42`) stores `DesignatedMerger` without a login, or `SecondAccount` with a login. Only the route validates. Adding a store guard would be cheap.

### F6 (nit): slug check is loose
`http.rs:171-189` accepts any non-empty `a/b` apart from whitespace, control characters, `?`, `#`, `\` and `..`. Characters such as `@`, `%` and `:` pass. Consider GitHub's own character set, `[A-Za-z0-9._-]+`.

### F7 (nit): test gaps
No test covers these cases:
- a re-run of an existing gate keeping its snapshot after the setting changes;
- `second_account` resolving to `Strict`;
- an override losing to a global `LocalOnly`;
- the exact reason code `designated_merger_unavailable` (the test asserts only status and notice text);
- a case-only PUT replacing the row through the route (it is covered at store level only);
- the reviewer token never appearing in a response.

The `_auth` closure parameter in `repo_scm_settings_validate_and_round_trip` is unused.

## Noted, not a defect now
`DesignatedMerger` uses the no-credential deps path (`hub_api.rs:1777-1781`). Task 3 replaces it.
