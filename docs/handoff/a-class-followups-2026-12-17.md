

## a-ticket-close — settle hand-merged lead branches by verified ancestry (Worker agy hydrogen-medium, review mcode MiniMax-M4 high; merge reviewer, 2026-12-17)

Work list: docs/superpowers/plans/2026-12-17-polyclave-v5-a-ticket-close.md. Ticket te2d6f32d, 3/3 Runs: Worker re99c9557; review r0b816c1c; fix r2cf988b9 (never started: agy LoginNeedsRelink, see below).
Commits: 229344e docs: add work list for a-ticket-close; 1e80e8b fix(hub): settle hand-merged lead branches by verified ancestry (Worker); 4cec3b2 fix(hub): make a-ticket-close compile and classify its new table (merge reviewer); e06a13d fix(hub): keep runs waiting for retry open and verify result SHAs exactly (merge reviewer, review F2/F4).
Changes: new table `ticket_lead_merges` (ticket, run, result_sha, merged_sha, merger, verified_at; cascades from tickets and runs; deleted with the project). `POST /api/tickets/{id}/settle-lead-merge {merged_sha, merger}` (same owner/device rule as close) verifies on the ticket's real repo that merged_sha is a commit in main and that every delivered Worker result SHA resolves to itself and is an ancestor of it. It then records the evidence in one transaction: idempotent for the same evidence, refusing conflicting evidence or a changed run set. `ensure_ticket_close` counts a recorded lead merge as delivery. A non-done Run blocks unless its resolution is `fail` or `confirm_failed`, so `allow_retry` still blocks. Gates with `merger_anomaly` still block (a-delivery-close rule unchanged).
Merge reviewer fixes: 1e80e8b did not compile (both new structs defined six times in hub.rs; a borrow of `gate.id` into a 'static closure in the store test). Test already in main changed: `all_project_tables_are_classified_and_deleted` now lists and seeds `ticket_lead_merges` (stricter). e06a13d adds `lead_merge_settlement_keeps_a_run_waiting_for_retry_blocking_close`, which fails with the Worker's predicate.
Review: r0b816c1c (mcode M4 high, review_only, valid) on 1e80e8b: REQUEST CHANGES. B1 (the duplicate structs) fixed in 4cec3b2; F2 (any resolution unblocked close, including allow_retry) and F4 (result SHA not compared after rev-parse) fixed in e06a13d. F3 was checked on the live ledger: tf0499dc1, t8ea2c0f1 and t7ef7fb8a can be settled (every result SHA is in main). t6278dbc1 (result 6afec91 was ported, not merged) and t88a6922b (result 7bffac7 is not in the local repo; gate gc7eedca2 still awaiting_human_approval) cannot settle this way and wait for the user. F5 (no HANDOFF entry on the branch) is covered by this section.
Tests: acceptance through the production router in a real temporary git repo (settle, then the normal close route), with negative cases: SHA not in main, result not an ancestor, close before settlement, conflicting evidence, unresolved and pending Runs, merger_anomaly. Host at e06a13d: fmt, clippy -D warnings, workspace tests (61 suites) all clean. With the build directory under the symlinked /tmp, `service_install_status_uninstall_real_path` fails on its canonical-path compare; it passes with the canonical /private/tmp path, so it is an environment artifact.
agy login: r2cf988b9 was refused because agy, during re99c9557, refreshed `antigravity-oauth-token-unified` by rename and replaced Polyclave's symlink with a regular file. With the user's approval, the file and its registry record were moved, not deleted, into Polyclave's backups folder (`agy-unified-relink-20261217T125004Z`), so the next agy Run relinks. The product fix is queued after the Windows flake job.

### Merge review verdict — a-ticket-close (merge reviewer, 2026-12-17): MERGED, with a Windows exception approved by the user

main fast-forwarded to e06a13d. CI at e06a13d (check run 50050644234): macOS success on attempt 3. Attempts 1 and 2 failed in the unrelated `sidebar-cleanup.mjs:61` browser assertion, which this branch does not touch. Privacy-scan success. Windows failed in all three attempts only in `cancellation_waits_for_the_helpers_exit_before_confirming_stop` (polyclave-os). main 22d876d fails the same way (check run 50045026873), so a green Windows run is impossible until that test is fixed. The user approved merging once macOS passed. Coverage gap: on Windows, cargo stops at the first failing test binary, so polyclave-store and polyclaved tests, including this branch's new ones, did not run there. The Windows flake job (next) must show them green on Windows. No UI change, so no browser check.

## windows-flake — cancellation waits for the Windows helper tree exit

Commits (result branch polyclave/r911a0458 @ a9b2e0f, based on main 5ef30fc):
28a8fe6 docs: add work list for windows-flake
a9b2e0f fix(os): wait for Windows helper exit before confirming stop (Run r911a0458, dsh / deepseek-official/deepseek-flash, reasoning_effort max)

Changes:
- Root cause (product bug): Windows Process::cancel called TerminateJobObject before capturing the job member snapshot, and wait/drain relied on JobObjectBasicAccountingInformation ActiveProcesses and a post-termination PID snapshot. TerminateJobObject is asynchronous; Windows can report ActiveProcesses == 0 and an empty PID list while the helper process handles are still unsignaled, so host.wait() confirmed stop while process_identity(leaf_pid) still returned the same (pid, started_at).
- Fix in crates/polyclave-os/src/windows.rs: retain real job member process handles (SYNCHRONIZE | QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE) in Process and ManagedChild; terminate through the retained handles and wait on those real handles within the existing deadline (no sleep), rescan for descendants created while parents exit, and use TerminateJobObject only as a fail-closed safety net plus active-process accounting. Process::cancel snapshots members before terminating; Process::wait/kill_and_wait and ManagedChild::try_kill_and_wait drain the retained handles; CommandTree::drain shares the helper.
- cancellation_waits_for_the_helpers_exit_before_confirming_stop is unchanged (no sleep, no assertion weakened). Existing Windows tests changed only by adding retained: HashMap::new(), named in the commit body. New unit test drain_waits_for_retained_member_handles_when_job_accounting_is_empty.

Tests (review sandbox, macOS): cargo fmt --check passed; cargo clippy --locked --offline --workspace --all-targets -- -D warnings passed; cargo test -p polyclave-os --test supervision 11 passed/0 failed; scripts/privacy-scan.sh 5ef30fc clean; cargo test -p polyclave-os 31 passed/2 failed (private_fs tests blocked by macOS sandbox Operation not permitted, unrelated to windows.rs); workspace test stopped on the same sandbox-blocked managed_login test. Windows-only compilation/unit tests and whole Windows workspace suite (including polyclave-store and polyclaved) were not runnable here. Acceptance still requires whole Windows suite green and cancellation_waits_for_the_helpers_exit_before_confirming_stop green on at least 3 consecutive Windows CI reruns at the branch head.

Review: r6fcf69d7 (agy / gemini-4-hydrogen-medium / medium, review_only, valid_review true) over 5ef30fc..a9b2e0f: APPROVE, no blockers. No test weakening; only crates/polyclave-os/src/windows.rs and the work list changed.

Not done: whole Windows workspace suite, 3 consecutive Windows CI reruns, unsandboxed macOS workspace tests; CI verification belongs to the merge reviewer.

### Merge review verdict — windows-flake (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to a9b2e0f. CI at a9b2e0f (check run 50066928935) passed on three consecutive attempts, macOS and Windows each time: the cancellation test and the whole Windows workspace suite, including polyclave-store and polyclaved, which a-ticket-close had not yet run on Windows. Privacy-scan success. Host: `cargo clippy -p polyclave-os --all-targets --target x86_64-pc-windows-msvc -D warnings` clean; on macOS fmt, clippy -D warnings and workspace tests (61 suites) clean. On the same day lead/ci-cache, based on main without this fix, passed Windows once and lead/readme-credit failed it, which confirms the old failure was intermittent. The first agy Run after the manual relink (review r6fcf69d7) started normally.

## ci-cache-2 — Rust and npm caches in CI, README vendor line removed

Branch lead/ci-cache-2 @ a587762, based on main a26c76c (it carries lead/ci-cache and lead/readme-credit rebased on the windows-flake main; lead/readme-credit itself no longer exists on the remote). No Worker Run; both commits co-authored by Claude.
Commits:
964c83e ci: cache compiled Rust dependencies and npm downloads
a587762 docs(readme): drop the "co-developed by" vendor line

Changes: check.yml adds Swatinem/rust-cache pinned to d1527c8f67ef9af357290475d4af4b0fab8f12e0 after the toolchain step, with `save-if` true only on refs/heads/main, and setup-node's npm cache keyed on apps/polyclave-app/ui/package-lock.json. README.md and README.en.md drop the "co-developed by" line (user, 2026-12-17); per-commit AI co-author trailers are unchanged.

### Merge review verdict — ci-cache-2 (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to a587762. CI at a587762 on lead/ci-cache-2: check run 50098647705 passed on macOS (23m29s) and Windows (12m04s); privacy-scan run 50098647619 passed. Host privacy scan a26c76c..a587762 clean. The pin was checked against GitHub: annotated tag v2.9.3 of Swatinem/rust-cache points to d1527c8f67ef9af357290475d4af4b0fab8f12e0. The branch logs show `save-if: false` and "No cache found" on both runners, as intended for a lead branch before main has saved anything. No Rust or UI source changed, so host cargo checks were not rerun.
Follow-up: the job timeout is still 25 minutes, and the cold macOS run took 23m29s. The first main run after this merge is cold and also saves the cache, so it may hit the timeout; a timed-out job saves nothing. Check that run; if it times out, raise `timeout-minutes` (for example to 40) in a small job.
