# Batch 5 Task 2 review (claude-sonnet-5-5)

**Verdict: approve with nits.** No blocking defect. I traced the diff by reading it; I did not run cargo. The host reports 381 workspace tests green at HEAD.

## Checks

- **Merger comment (OK).** `crates/polyclave-hub/src/pr_gate.rs:2065-2076` posts the comment, then records `merger_comment_sha`, then writes `AwaitingMerger`. A retry at the same head skips the post.
  - Residual window: a crash between `comment_on_pr` and `record_merger_comment` still double-posts. The hub cannot close that window, so it is acceptable.
  - A new head gets a new comment, because the column holds only the last SHA. That is intended.
- **Column (OK).** `crates/polyclave-store/src/stage2.rs:56-62` adds `merger_comment_sha` behind the live-schema guard, with no `user_version` change. `rebuild_pr_gates` carries it in both the table definition and the INSERT..SELECT.
- **Guarded write (OK).** `set_pr_gate_status_unless_terminal` returns the current row for `Escalated`, `Merged` and `Failed`, and keeps the armed check.
  - Re-run: `create_pr_gate_with_policy` inserts a new row and only blocks on live statuses, so a terminal gate is never reopened. Re-run is unaffected.
  - Pause/resume: `Paused` is not terminal, so `Paused` to `Reviewing` still works.
  - Revise after observer escalation: now blocked, which is the intent.
  - Daemon-restart recovery, approval (`approve_pr_gate`), observer, preflight and missing-merger `Failed` writes, and `Merged` writes all stay unguarded.
- **Early returns (OK).** Each return follows a guarded write and precedes any side effect.
  - After `Reviewing`: nothing has run yet.
  - After `begin_revise_round`: the worker has not started.
  - After `Approved`: no head, PR or comment work has started.
  - An in-flight review or revise push that finishes after an escalation is still recorded (review rows, `set_pr_head`). The next guarded write then stops the flow. Nothing is lost.
- **`closed_unmerged` (OK).** `crates/polyclave-hub/src/scm_observer.rs:389` runs after the merged branch, so a merged PR is not mislabelled. It covers `Reviewing` and `ReviseRequested` for every policy except `LocalOnly`. The test loops over three policies and two statuses.
- **Auto-gate mandate (OK, fails closed).** `bins/polyclaved/src/hub_api.rs:1477-1487` joins `runs.ticket_id` to `tickets`, so it reads the right Ticket. A missing row, bad JSON, a missing key or an empty array all give `false`. A synthetic `{}` mandate gets only the offer. The test expects `(1, 0)` offers and gates.
- **Per-Run lock map (OK).** `hub_api.rs:134-155`. `release_gate_lock` runs after the guard is dropped. `strong_count == 2` means only the map entry and the caller's clone remain, and `ptr_eq` guards against a replaced entry. The std mutex is never held across an `.await`, so there is no deadlock.
  - If a task is cancelled while holding the lock, the entry stays until the next call for that Run id. It is bounded by the number of Runs, so it is negligible.

## Findings

1. **Nit — misleading notice after a lost race.** `pr_gate.rs:1552-1565`, review-off path. If the observer already escalated, the guarded write returns the `Escalated` row, but the "awaiting human approval" notice is still enqueued and tells the Hub the gate is waiting. Skip the notice when `awaiting.status != AwaitingHumanApproval`. The scope-escalation notice near line 1419 has the same shape but is far rarer.
2. **Nit — spec and code differ.** The plan says to use the guard on "the review and revise path". The code also guards the `Approved`, `Paused`, `AwaitingHumanApproval` and `Escalated` writes in the same running-gate function. I think that is correct, since they are all on the running gate's path. `begin_revise_round` and `await_human_approval` (`stage2.rs:940`, `:968`) also gained a silent terminal early-return that gives `Ok(terminal gate)` instead of a conflict. Callers check the status or fall through, so it is safe. Please document the intent on those two functions.
3. **Nit — observer write is unguarded.** The new `closed_unmerged` branch ignores the status-write result (`let _ =`), like its siblings, and emits an event even if the write lost to a concurrent `Merged` or `Failed`. The window is tiny and the pattern already exists.

## Test gaps in the Worker's receipt

- **Direct completion-sink test: low to medium risk.** `automatic_gate_requires_ticket_allowed_paths` and `automatic_gate_starts_once_across_recovery` exercise `offer_pr_gate_for_done`. The sink entry point itself is untested. The rewrite is a thin lock wrapper, so the risk is a regression of the exactly-once-per-settled-Run claim. The plan listed this test as required; ask for it.
- **Observer escalation during an in-flight review: medium risk.** This is the core of item 2. The store test proves the guard and `begin_revise_round`. No test shows that `execute_admitted_pr_gate` returns `Escalated` when the observer wins between steps. The reasoning above says it works, but this is the one gap worth closing. A fake reviewer that escalates the gate mid-review would do it.
- **Designated-merger retry after a status-write failure: low to medium risk.** The recorded-comment skip is simple and the store round-trip is tested. A scripted SCM that counts `comment_on_pr` across two `approve_pr_gate` calls would pin the one-comment property. By inspection it is correct.
