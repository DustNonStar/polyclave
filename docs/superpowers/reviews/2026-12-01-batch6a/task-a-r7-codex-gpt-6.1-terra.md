# Batch 6A Task A — Round 7 review

Reviewed commit `6999bf1a41acb6befbeb88aa9d7a120c35649fcf`, focused on Windows `ManagedChild::kill_and_wait`.

## Verdict

**REVISE** — High: 0, Medium: 1, Low: 0, Nits: 0.

### Medium — failed snapshots or waits silently weaken the post-drop guarantee

`crates/polyclave-os/src/windows.rs:241-251` discards errors from both `job_members` snapshots and ignores every `WaitForSingleObject` result. `job_members` returns an error for e.g. an `OpenProcess` access failure or a failed membership query (`windows.rs:458-475`), discarding handles already collected in that snapshot. If both snapshots fail, no descendant handle is waited on; if a wait times out or fails, execution also continues without confirming that process exited. The subsequent accounting loop (`windows.rs:255-272`) likewise stops on a query error or after two seconds, so these cases can return from `drop(managed)` without establishing that `process_identity(pid)` is `None`. This matters because the new behavior is intended to remove the post-drop race. Preserve or report failure and use a fail-closed completion strategy appropriate for `Drop`, including handling timeouts, rather than silently treating an incomplete snapshot or wait as success. Add targeted coverage of the failure path where feasible.

## Evidence and limits

On the successful path, `job_members` is called before and after `kill_tree` invokes `TerminateJobObject`; the loop waits on the child and all returned handles. `process_identity` checks whether an opened process handle is signaled (`windows.rs:744-760`), so a successful wait establishes the requested observation for that process, subject to PID reuse. The existing Windows test `managed_child_kills_immediately_spawned_descendant_holding_pipes` checks the descendant immediately after drop and verifies pipe EOF (`tests/command_tree_windows.rs:59-95`). It does not exercise snapshot errors or wait timeout/failure. This review was static on macOS; no native Windows execution or CI result was independently verified.
