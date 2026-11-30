# Task 4 round 2 review (claude-sonnet-5-5)

**Verdict: APPROVE.** All round-1 items are resolved or consciously deferred, and I found no new blocking defects. I could not run cargo. The host gates still decide the formatting question.

## Round-1 items

1. **Formatting (blocking, disputed): deferred to the host `cargo fmt --check`.**
   - The source looks unformatted to a human reader.
     - `crates/polyclave-hub/src/evolution.rs:51-70`: the `created.push(` argument is under-indented and its closing `);` sits at 6 spaces.
     - `crates/polyclave-hub/src/evolution.rs:36`: `[], |r| Ok(...)` is on one line.
   - The most likely reason `cargo fmt --check` still passes is that rustfmt silently skips an expression holding a string literal wider than 100 columns. The literals are the SQL at `evolution.rs:32-35` and the `rationale` format string.
   - I accept the lead's evidence on the gate. I recommend re-indenting by hand anyway, because the next edit near those lines will churn the diff. That is not a blocker.
2. **PLAN-ISSUES entry: resolved.** `PLAN-ISSUES.md:507` now lists each seeded test with file:line and a reason it still proves its point.
   - `evolution.rs:443` `redacts_paths_emails_secrets_and_respects_opt_in`.
   - `evolution.rs:501` `applied_evolution_guidance_reflects_apply_and_rollback`.
   - `bins/polyclaved/src/hub_api/tests.rs:2796` `community_submit_route_and_applied_evolution_system_prompt_work`.
   - I checked the cited lines against the files and each is the `fn` line. The seeding calls are at `evolution.rs:466` and `evolution.rs:508`, and in the diff at `tests.rs:2803`.
   - The entry also states the shared cause: each test previously distilled with fewer than ten settled Runs.
3. **Vacuous `.all(...)` in the "10 all done" case: resolved.**
   - `evolution.rs:553-557` now asserts that no Routing suggestion exists. It also asserts that the result is empty or exactly one `MemoryRule`.
   - The disjunction is slightly loose but not vacuous. A routing regression fails the first assertion.
4. **Route test for manual distill below threshold: resolved.**
   - `bins/polyclaved/src/hub_api/tests.rs:5175` `evolution_distill_route_empty_database_creates_nothing` posts to `/api/evolution/distill`. It expects 200, an `[]` body and an empty suggestion table.
   - It covers a zero-run database, not a database with 1-9 settled Runs. The unit test `distillation_requires_recent_settled_history` covers the 9-run case, and both paths use the same function. This is acceptable.
5. **Blank line before `#[test]`: resolved.** There is a blank line at `tests.rs:5167`, before `evolution_scheduler_interval_is_one_week` at line 5170.
6. **Constant above the `use` block: resolved.** `EVOLUTION_INTERVAL_SECS` moved to `bins/polyclaved/src/hub_api.rs:59`, after the imports. It is still used at `hub_api.rs:928`.

## Other pre-existing tests

- The diff of the Task 4 commit plus the fix commit against `97bf953` adds only new tests and seed blocks.
- The seed blocks are in the three tests named above. No assertion or expectation line was removed or edited.
- The `seed_runs` helper and the new tests are additions.
- The fix commit changes only the PLAN-ISSUES text, the constant's placement, the test tightening and the new route test.

## New defects

None blocking.

- **Minor:** the PLAN-ISSUES fix added a blank line before `## [detail] Task 4...` at `PLAN-ISSUES.md:505`. This is harmless.
- **Observation, not a defect:** `evolution.rs:32-36` only counts Runs created after the newest suggestion, by `runs.created_at`. The ten-run threshold is therefore per distill cycle, which matches the unit test at `evolution.rs:206-212`.
