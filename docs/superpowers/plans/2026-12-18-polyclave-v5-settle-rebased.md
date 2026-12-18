# Follow-up · `settle-rebased`: settle a hand-merged ticket whose commits were rebased

**Why (user, 2026-12-18).** The merge reviewer merged `reviewer-shell-followups` into main as `fbec85a`. Before merging it rebased the five Worker commits onto a newer main (`eac280c`, one docs commit), with no code change. `POST /api/tickets/td1783ff4/settle-lead-merge` then refused:

```
run r3f769f9a result_sha 58d3158... is not an ancestor of fbec85a...
```

`resolve_run accept` and `close_ticket` also refuse while Runs are unresolved, so the ticket cannot be closed. `Hub::settle_lead_merge` (`bins/polyclaved/src/hub_api.rs`) accepts a Run only when `git merge-base --is-ancestor <result_sha> <merged_sha>` holds. AGENTS.md allows a rebase ("fast-forward or rebase, keeping the lead's commits"), so settlement must accept a faithful rebase too.

**Starting point.** main `f6b83eb` or later.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` / `reasoning_effort: medium`. Review `dsh` / `deepseek-official/deepseek-flash` / `reasoning_effort: max` / `review_only`. Branch `lead/settle-rebased` from the latest main. Gemini commits end with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`. No real vendor in tests.

### Task 1 · Accept patch-equivalent Run commits

Commit: `fix(hub): settle a lead merge whose Run commits were rebased`

Allowed paths: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/job_branch_tests.rs`, `crates/polyclave-store/src/hub.rs`, `crates/polyclave-store/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Keep the ancestor check as the first test. When a Run's `result_sha` is not an ancestor of `merged_sha`, accept it only if every commit the Run added has a patch-equivalent commit in `merged_sha`'s history:
   - The Run's own commits are `<run base_sha>..<result_sha>`. Read `runs.base_sha` with the candidate; add it to the candidate data if it is missing.
   - Use `git cherry <merged_sha> <result_sha> <base_sha>`, run through `run_clean_git`. Accept only if it succeeds and every output line starts with `-` (that commit's patch-id is already upstream).
   - Refuse with a clear message if any line starts with `+`, if the range is empty while the Run still is not an ancestor, if `base_sha` is missing or invalid, or if git fails. The message names the Run and the first commit that is missing.
2. Record how each Run was verified. Add a field to `LeadMergeRunEvidence`, for example `verified_by: "ancestor" | "patch_equivalent"`, store it with the settlement, and return it in the response. Old rows read as `ancestor`. Use a schema migration only if the evidence is stored in a column that needs it; prefer extending the stored JSON.
3. Everything else in `settle_lead_merge` stays the same: full-SHA checks, `merged_sha` must be in `refs/heads/main`, the merger identity, and the refusal for a ticket with unresolved non-done Runs.
4. **Acceptance.** Add tests in `job_branch_tests.rs` through the real HTTP route, with scratch git repos:
   - Rebased: two chained Runs, the second based on the first's result. Their commits are cherry-picked onto a main that gained an unrelated commit, and a later commit is added on top. Settlement succeeds, both Runs report `patch_equivalent`, and the ticket can then be closed as done.
   - Changed: the same, but one rebased commit's content differs (a conflict resolved differently). Settlement is refused and names that Run.
   - Missing: one Run's commit is not in main at all. Refused.
   - Unchanged: the existing ancestor tests still pass, and their Runs report `ancestor`.
   - Each new test must fail on main.

**Review.** One `review_only` Run by `dsh` / `deepseek-official/deepseek-flash` / `max`, scoped from the base to `<head>`. It should run `cargo fmt --all -- --check`, workspace `cargo clippy` and the new tests itself. Check four things:
- A changed or missing commit can never settle.
- The `-` / `+` parsing of `git cherry` is strict, and empty or garbled output refuses.
- Old settlement rows still read correctly.
- No main test was weakened.

**Checks.** Host gate: fmt, clippy `-D warnings`, workspace tests, `scripts/privacy-scan.sh`. CI must be green on macOS and Windows. After the merge and a daemon restart, the merge reviewer settles `td1783ff4` with `merged_sha` `fbec85a` (full SHA) and closes it as done.
