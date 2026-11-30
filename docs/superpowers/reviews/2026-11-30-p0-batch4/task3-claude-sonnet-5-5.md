# Review: P0 batch 4 Task 3 (designated-merger mode)

**Verdict: approve with nits**

I found no defect that breaks decision 16 or Hard rule 3. I read `git diff HEAD~4 HEAD` commit by commit and could not run cargo. I rely on the host's green run (363 tests).

## Rule 3: no merge or auto-merge in designated-merger mode

I traced every path that could reach `enable_auto_merge`, `merge_pull_request` or `merge_immediately`. None can for a `DesignatedMerger` gate.

- **Approval.** `approve_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:1998-2032`) handles the policy in its own early-return branch. That branch sits before the review-off `merge_immediately` branch and before the store's `approve_pr_gate` (status `approved`). It only calls `get_pr_state` and `comment_on_pr`.
- **`ScmClient` surface.** `comment_on_pr` and `request_reviewers` are the only new calls. The mock test asserts `ops()` has neither `merge` nor `enable`.
- **Run path.** `execute_admitted_pr_gate` stops at `AwaitingHumanApproval`. It never arms, in either the review-off branch or the normal end.
- **Revise rounds.** They may call `disable_auto_merge`, but only if the PR already shows auto-merge enabled. They never enable it.
- **Reconcile and Pause.** Both loops select `auto_merge_armed=1` only (`armed_pr_gates`), and a designated gate is never armed. A restart cannot reach a merge call.
- **Pause.** Approval refuses while paused, because the pause check runs before the designated branch.
- **Local-only.** The `local` approval path in `bins/polyclaved/src/hub_api.rs:1190` is unaffected.

## Commit 1: schema rebuild and branch encoding (lead)

No findings.

- **Columns and order.** The column additions now run before the rebuild. The rebuild copies by name, so `review_mode`, `scm_policy` and `merger_login` survive.
- **`pr_reviews`.** It is parked and restored with the same column order. `coverage_json` is added first, so `SELECT *` still lines up. `pr_reviews` is the only table that references `pr_gates` (`crates/polyclave-store/src/stage2.rs:188`), so the `DROP TABLE` is safe with foreign keys on.
- **Runs once.** The guard is `instr(sql,'awaiting_merger')`. Fresh databases already carry it, and so does a rebuilt table.
- **Index.** The partial index `pr_gates_armed` is recreated.
- **Tests.** The new store test covers an old ledger with a review row, all three columns, and a reopen with no second rebuild.
- **Branch encoding.** `encode_branch_path` keeps `/` and encodes the rest, including non-ASCII bytes. All three protection and rules call sites use it.

## Commit 2: Part 3a

Preflight, push, PR, `COMMENT` review, reviewer request, approval. No important findings.

- **Preflight (`crates/polyclave-hub/src/scm.rs:498-566`).**
  - It checks the merger's collaborator permission (`write`, `maintain` or `admin`; 404 or 403 fails closed) and `bot.login.eq_ignore_ascii_case(login)`.
  - It reports no approval-count requirement (`approval_required: false`, count 0).
  - The test covers all three permission levels, `none` and `read`, the upper-case bot login, and the archived and no-push issues.
- **Review comment.** Designated-merger gates use the bot token, `ReviewEvent::Comment` and the `Polyclave review verdict:` body format, as `SingleAccount` does.
- **Reviewer request.** The two call sites, review-off (`pr_gate.rs:1542`) and the end of the review loop (`pr_gate.rs:1928`), are mutually exclusive, and revise rounds do not call it. The reviewer is therefore requested once per gate. A failed request is only a Hub notice, and a test covers it.
- **Approval.** It checks `head_sha` against `expected_head_sha`, requires status `AwaitingHumanApproval`, then checks the live PR head. It posts one comment, sets `AwaitingMerger`, and queues a notice.
  - It is idempotent. `AwaitingMerger` and `Merged` return `Ok` with no second comment. The test shows a single comment after three calls.
  - The `auto_merge_locks` guard serializes concurrent callers.
- **Second gate.** `awaiting_merger` is in the active-sibling SQL (`stage2.rs:741`), with the test `awaiting_merger_blocks_a_second_gate_for_the_run`.
- **Test setup.** `hub_api.rs` no longer treats `DesignatedMerger` as local. This is deliberate, and the HEAD~1 test fix adds the SCM client the override test now needs.

### Nits

- **N1 (low): comment and status are not atomic.** `pr_gate.rs:2019-2025`. If `set_pr_gate_status` fails after `comment_on_pr` succeeds, a retry posts a second comment. "Exactly one comment" then holds only on the success path. Post-comment store failure is unlikely, but you could skip the comment when a prior bot approval comment for this SHA already exists.
- **N2 (low): approval does not look at PR state.** `pr_gate.rs:2012-2018`. A PR already merged or closed on GitHub still gets the comment and `AwaitingMerger`. The observer corrects the status on its next poll, with merged going to `Merged` and closed going to `Escalated`. Refusing a non-open PR at approval would avoid the stray comment.
- **N3 (low): a gate can be stranded on a missing login.** `pr_gate.rs:1322` and `pr_gate.rs:1953-1954`. `merger_login.ok_or(Error::Policy)?` returns after the gate row exists. `sibling_active` then blocks every later gate for that Run.
  - The HTTP layer validates the login and the settings store enforces it, so this is not reachable today.
  - Setting the gate to `Failed` before returning would make it self-healing.
- **N4 (info): unencoded login in a REST path.** `scm.rs` builds `/collaborators/{login}/permission` without encoding. The HTTP validation (`bins/polyclaved/src/hub_api/http.rs:238`, alphanumerics and `-`) makes this safe. Apply `encode_branch_path`-style encoding if logins ever come from another source.

## Commit 3: test fix (lead)

No findings. It is a single line in `bins/polyclaved/src/hub_api/tests.rs` and matches PLAN-ISSUES item 3.

## Commit 4: Part 3b observer

The four cases are correct, and other policies are unchanged. The `single_account_merge_before_approval_is_unchanged` test covers the unchanged case.

- **Merged at the approved head from `AwaitingMerger`.** The gate becomes `Merged`. The event names `merged_by`, or "the designated merger" when GitHub gives no login. The head-mismatch check runs first, and a mismatch escalates.
- **Merged while `AwaitingHumanApproval`, `Reviewing` or `ReviseRequested`.** The gate escalates with `merged_without_host_approval`.
- **Merged in any other status.** It is skipped, so a late merge is not recorded as host-approved.
- **Closed unmerged.** An `AwaitingMerger` or `AwaitingHumanApproval` gate escalates with `closed_by_merger`.

### Nits

- **N5 (low): escalating a gate whose Run is still working.** `crates/polyclave-hub/src/scm_observer.rs:326-335`. For `Reviewing` and `ReviseRequested`, the observer sets `Escalated` while `run_pr_gate` may still be running. The Run's next `set_pr_gate_status` can overwrite `Escalated`. This needs a merge during the review window, so it is rare. A status guard in the store would close it.
- **N6 (low): closed-unmerged handling is partial.** `scm_observer.rs:389-394`. A PR closed while `Reviewing` or `ReviseRequested` is not escalated. Other policies have the same gap.
- **N7 (info): `merged_by` is not compared with `merger_login`.** The plan only requires the SHA match, so this is within spec. The summary shows who merged, and a reader could still catch a merge by someone else.
- **N8 (info): attention text changed.** `crates/polyclave-proto/src/attention.rs` gives `AwaitingMerger` its own text ("waiting for the merger on GitHub"). This existing mapping is not listed in PLAN-ISSUES.md, and I found no test that depends on it. It is arguably the intended behavior, but record it.

## Existing-test changes

They match PLAN-ISSUES.md.

- The retired temporary-escalation test was replaced, as authorized.
- `merged_by: None` was added to the `PrState` literals under the standing authorization.
- The `tests.rs` SCM-client line was added, with no assertion change.
