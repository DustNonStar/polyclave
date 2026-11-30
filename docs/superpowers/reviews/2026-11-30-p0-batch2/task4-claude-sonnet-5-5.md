Verdict: CHANGES REQUESTED

# Review: P0 batch 2, Task 4 (commit 7178484, `fix(hub): run evolution weekly and only after enough real runs`)

Static review only. Files touched: `PLAN-ISSUES.md`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `crates/polyclave-hub/src/evolution.rs`.
No `Cargo.toml`/`Cargo.lock`, no proto, no `proto.ts`, and no `user_version` change. No new dependency. No secret or private path was added.

## "Do" items

1. Weekly interval: **done.** `bins/polyclaved/src/hub_api.rs:1` adds `EVOLUTION_INTERVAL_SECS = 7*24*3600`, used at `hub_api.rs:928`. The const sits above the `use` block (style only).
2. `EVOLUTION_MIN_SETTLED_RUNS: i64 = 10`: **done** (`evolution.rs:24`).
   - The query at `evolution.rs:32-38` counts runs in `done`/`failed`/`needs_review`.
   - It counts only runs with `created_at` after `MAX(created_at)` of `evolution_suggestions`, or all runs if there are no suggestions.
   - `settled < MIN` returns `Ok(Vec::new())` (`evolution.rs:49`) before anything is created.
   - Run and suggestion timestamps are both the `strftime('%Y-%m-%dT%H:%M:%fZ')` form (`store/src/lib.rs:68`), so the string comparison is sound.
3. Routing suggestion only when `failed_runs > 0 || review_runs > 0`, template branch removed: **done** (`evolution.rs:52`). The failed and needs_review counts come from the same window query.
4. Manual route (`http.rs:1170`) calls `distill_local_suggestions` unchanged, so it inherits the rule and returns `[]` below the threshold. No change was needed.

## Tests (new)

- Empty DB, 9 settled, 10 with one failed, windowing, and needs_review: all in `distillation_requires_recent_settled_history` (`evolution.rs:531-557`). Each would fail if the change were reverted: without the threshold, the empty and 9-run steps would create a template suggestion.
- "10 all done → no routing suggestion" (`evolution.rs:552`): **weak.** It uses `.all(...)`, which also passes on an empty list and would pass for a non-routing result. It does fail on revert, because the old code always created a Routing suggestion. See nit 2.
- Scheduler is 7 days: `tests.rs:5169` `evolution_scheduler_interval_is_one_week`. It fails to compile on revert, which counts as failing.

## Blocking

1. **`cargo fmt --all -- --check` will fail** at `crates/polyclave-hub/src/evolution.rs:51-69`.
   - The `created.push(` body inside the new `if` is not re-indented. `store` at line 52 is at 8 spaces and should be at 12, and the inner lines are likewise off.
   - The closer at line 69 is `      );` at 6 spaces.
   - The `db.query_row(..., [], |r| Ok((...)))` call at lines 32-39 and the long `execute_batch`/`execute` string lines in the test seeds are also not in rustfmt layout.
   - Fix: run `cargo fmt --all` and commit the result.
   - This is a host gate, and AGENTS.md rule 3 requires fmt after each task.

## Should-fix

1. `PLAN-ISSUES.md` (the new entry at the end) does not satisfy Hard rule 1.
   - Rule 1 requires, per changed test, the test name, file:line, old vs new expectation, and why it still proves its point.
   - There are no line numbers, and the entry says only "seed ten failed Runs".
   - Add `evolution.rs:~466` (`redacts_paths_emails_secrets_and_respects_opt_in`), `evolution.rs:~508` (`applied_evolution_guidance_reflects_apply_and_rollback`) and `tests.rs:~2803` (`community_submit_route_and_applied_evolution_system_prompt_work`).
   - Also add a blank line before the new `## [detail]` heading. It is currently glued to the preceding paragraph.
2. Test fixture drift.
   - The seeding SQL is duplicated in `tests.rs:2803-2810` and `evolution.rs` `seed_runs`, and it hard-codes `provider_profiles`/`sessions`/`tickets`/`runs` column lists.
   - I could not confirm these satisfy every NOT NULL/CHECK constraint (runs and sessions schemas in `writer.rs`). If a column is missing, the three seeded tests fail at `unwrap()`. The host test run decides this.
3. The window uses strict `created_at >` against the newest suggestion, and a run created in the same millisecond as a suggestion is excluded. That is acceptable, but note it.
   - A suggestion can also be created by the manual route while `distill_if_due` skips when any `Proposed` suggestion exists, which is consistent with the old behaviour.

## Nits

1. `evolution.rs` signature of `seed_runs` takes `&'static str`. Plain `&str` works with `move` only if the closure doesn't need `'static`. Fine as is.
2. Strengthen the "10 all done" case: assert the result is exactly the memory suggestion or empty (`distill(...).is_empty()` when there are no verified memories), instead of `.all`.
3. There is no test for the manual route returning `[]` below the threshold (`POST /api/evolution/distill` on an empty DB). The behaviour is covered at function level, and a short route assertion would pin Do item 4.
4. `tests.rs:5168`: add a blank line before `#[test]`.
5. The new routing title changed ("…after failed or reviewed runs"). It is fine, and no test or UI string depends on it. The browser fake API only echoes its own fixture ("Keep Flash-first routing", `offline-browser.mjs:73`) and needs no change.

## Authorized test changes

- Only `community_submit_route_and_applied_evolution_system_prompt_work` (`tests.rs`) and two `evolution.rs` unit tests had seeding added. No assertions were changed, and nothing was renamed, skipped or deleted.
- `stage4_cua_reclaim_evolution_skills_and_opt_in_community_routes` (route at `tests.rs:2610`) only asserts HTTP 200, so it needs no seeding.
- `store.rs` `stage4_cua_mutex_hybrid_memory_evolution_and_skills_work` never calls distill, so it needs no change.
- Of the three seeded tests, the plan names none by exact name as seeded. The "for example" wording covers them, and they are recorded (incompletely, see should-fix 1).

## Could not verify

- cargo fmt, clippy, and tests were not run (no cargo in this sandbox). The fmt failure above is from reading the source.
- That the seed INSERTs satisfy the live schema (columns, NOT NULL, FK, CHECK constraints).
- That `SUM(status='failed')` decodes as `i64` via `COALESCE` in rusqlite (expected fine).
- Windows/macOS CI.
