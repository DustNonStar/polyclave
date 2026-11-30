# Task 6 review (HEAD 31482bb) — reviewer claude-sonnet-5-5

**Verdict: APPROVE with one should-fix (missing store-level test) and two nits. No blocking findings.**

## Blocking
None.

## Should-fix
1. **No test pins that the store fills `review_mode` from `pr_gates.review_mode`.** The only new DTO test, `pr_gate_review_mode_round_trips` (`crates/polyclave-proto/src/lib.rs:113-140`), builds `PrGateDto` literals and runs serde on them. It never touches the store. If `load_pr_gate` (`crates/polyclave-store/src/stage2.rs:340-343`) were changed to always return `None`, it would still pass. So would the Rust merge-state test, and the browser tests use hand-written fixtures. The plan wording "DTO round-trip with `off`, a reviewed mode and `None`" is met literally, but plan item 1 ("filled from `pr_gates.review_mode`") has no regression test. Suggest a store test that creates gates through `create_pr_gate_with_review_mode` (`stage2.rs:667`) with `off`, `daily_heterogeneous` and `None`, then asserts `pr_gate()` and `list_pr_gates()` return those modes.

## Nit
1. `crates/polyclave-hub/src/pr_gate.rs:1630-1644`: `scm_error_kind` was inserted between the doc comment "True when GitHub's `mergeStateStatus` indicates the PR can be merged immediately…" and `is_immediately_mergeable` (`:1644`). The doc comment now attaches to `scm_error_kind`, and `is_immediately_mergeable` loses its documentation. Move the helper above the comment.
2. `pr_gate.rs:~1604`: the non-off approval path still does `.ok().flatten()` on the same call. This is outside Task 6's stated scope (the plan says the off path), so I am not asking for a change. It is worth a line in the batch report. Also, the `PLAN-ISSUES.md` entry for the fixture change gives no file:line per edit, which hard rule 1 asks for.

## Evidence per check
- **`review_mode` on every `PrGateDto` path: OK.** `PrGateDto { … }` is built in exactly one non-test place, `load_pr_gate` (`stage2.rs:324`). It now selects `review_mode` as column 14 (`:320`) and decodes it with `decode_enum`, with `NULL` mapping to `None` (`:340-343`). Every other path goes through it: `pr_gate` (`:1002-1003`), `list_pr_gates` (`:1006-1013`), `armed_pr_gates` (`:1019-1026`), `publish_pr_gate` (`:372-377`, the change-feed publisher), and the mutators that return `load_pr_gate` (`:905`). The field is added at `crates/polyclave-proto/src/dto.rs:605`. The only other struct literal is the new proto test.
- **`proto.ts` only regenerated: OK as far as I can read it.** The diff is a single line, adding `review_mode: ReviewMode | null` between `auto_merge_armed` and `reviews`. That matches the field order in `dto.rs`. `ReviewMode` already exists (`proto.ts:12`).
- **`inspector.ts`: OK.** `apps/polyclave-app/ui/src/views/inspector.ts:473` now uses `active.review_mode === 'off' ? …ReviewOff : …approvalExplanation`. Null, undefined and every other mode keep the standard copy.
- **Merge-state read error: OK.** `pr_gate.rs:1528-1538`: the error becomes `Error::Http{409, "GitHub merge state could not be read (<kind>); approve again later"}` through `?`. This happens before `store.approve_pr_gate` and `merge_immediately`, so nothing is written. `scm_error_kind` (`:1631-1641`) is an exhaustive match returning fixed `&'static str` labels. It uses no `Display` and never reads `message`, so no raw body or token can leak. A successful `Ok(None)` still reaches `unwrap_or("unknown")` (`:1546`).
- **Authorized `review-off-approval.mjs` change: fixture-only.** The diff adds `review_mode: 'off'` to the gate fixture, sets `'daily_heterogeneous'` before the reviewed case, and resets to `'off'` afterwards. No assertion is touched. It is recorded in `PLAN-ISSUES.md` as a `detail` item.
- **"Tests (new)":**
  - *DTO round-trip*: `pr_gate_review_mode_round_trips` covers `None`, `Off` and `DailyHeterogeneous`. It would fail to compile on revert, so it is a weak guard (see should-fix 1).
  - *Browser case*: `tests/legacy-gate-approval.mjs` is new and is wired into `test:browser` in `package.json`. Its first phase uses `reviews: []` with `review_mode: null` and asserts the "Reviewers approved this exact commit." copy and no "AI review is off". On revert, `reviews.length == 0` would show the off copy and the test fails. It covers 1440 and 375 px.
  - *Off approval with failing merge-state read*: `off_approval_merge_state_error_preserves_kind_without_writes` (`pr_gate.rs:~2910`) gives the fake an `Http` error with message "secret response" and asserts the exact 409 text with `(http)`. That proves no body leaks. It asserts the gate row is unchanged and `scm.ops()` is empty. On revert the old code gives `Ok(None)`, which becomes the "not mergeable yet (unknown)" 409, so the detail assertion fails. The fake's `merge_status` defaults to `None`, so the fallback call is reached.

## Could not verify
- I did not run cargo, npm, tsc or the browser tests. I did not run `generated_types_match_source_control`, so I could not confirm that `proto.ts` is byte-identical to the regenerated output. I checked it only by reading.
- I could not confirm that `PrGateDto` derives `PartialEq` (the new test needs it), or that `decode_enum` accepts every `ReviewMode` spelling stored in live databases.
- I did not read `PLAN-ISSUES.md` end to end, only the new Task 6 entry and the entries nearby.
