# Batch 6A Task A — Round 8 review

Reviewed commit `e26245209d9fcb8d914e879d5f3883ba8cc2d951` (diff `5709311..e262452`) on `crates/polyclave-os/src/windows.rs`, focused on Windows `ManagedChild::try_kill_and_wait` and `ManagedChild::kill_and_wait`.

## Verdict

**APPROVE WITH NITS** — High: 0, Medium: 0, Low: 0, Nits: 2.

The Round-7 Medium finding in [`docs/superpowers/reviews/2026-12-01-batch6a/task-a-r7-codex-gpt-6.1-terra.md`](task-a-r7-codex-gpt-6.1-terra.md) is resolved. No handle leaks, double-closes, unsound `unsafe` blocks, unbounded waits, `C:\Users`-style user-profile literals in `windows.rs`, or regressions to `managed_child_kills_immediately_spawned_descendant_holding_pipes` or the ACP bridge were found.

## Check summary

1. **Resolution of Round-7 Medium finding:**
   - **Partial job-member snapshots:** `collect_job_member_handles` (`crates/polyclave-os/src/windows.rs:541-558`) and `job_members_best_effort` (`windows.rs:560-590`) iterate every PID returned by `QueryInformationJobObject(JobObjectBasicProcessIdList)`, keep all successfully opened handles (`Ok(Some(handle))`), and preserve the first failure via `record_error` (`windows.rs:52-56`). `try_kill_and_wait_with_timeout` (`windows.rs:315-340`) collects handles and first errors from both the pre- and post-`TerminateJobObject` snapshots. `job_members` (`windows.rs:592-598`) preserves strict `Err` propagation for `CommandTree::drain_job`.
   - **`WaitForSingleObject` checking:** `wait_for_handle` (`windows.rs:58-67`) returns `Ok(())` on `WAIT_SIGNALED` (`0`, matching `WAIT_OBJECT_0`), `io::ErrorKind::TimedOut` on `WAIT_TIMEOUT`, and `io::Error::last_os_error()` otherwise. `try_kill_and_wait_with_timeout` (`windows.rs:341-350`) records wait errors without aborting teardown of remaining handles.
   - **Job accounting and timeout reporting:** `query_job_active_processes` (`windows.rs:69-81`) propagates `QueryInformationJobObject` errors, and `wait_for_zero_active_processes` (`windows.rs:83-105`) returns query errors immediately or `io::ErrorKind::TimedOut` if `ActiveProcesses > 0` past the deadline (`windows.rs:355-359`).
   - **Unconditional job drop & `Drop` safety:** `self.job.take()` (`windows.rs:351-360`) always takes and drops `job` even when earlier snapshot, terminate, wait, or query steps fail, keeping `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` fail-closed. `kill_and_wait` (`windows.rs:300-304`) catches errors from `try_kill_and_wait()` and `Drop::drop` (`windows.rs:369-373`) delegates to `kill_and_wait`.

2. **Handles, `unsafe` correctness, and wait bounds:**
   - **No leaks or double-closes:** `self.stdin.take()`, `self.stdout.take()`, `self.child.take()`, and `self.job.take()` (`windows.rs:311-361`) each move ownership out once and drop every `OwnedHandle`/`File` cleanly, even on error. Re-running `try_kill_and_wait` after a failed call is a no-op (verified by `try_kill_and_wait_returns_error_when_the_child_cannot_be_terminated_or_waited`, `windows.rs:1352-1367`). `resolve_job_member` (`windows.rs:522-539`) drops non-member handles when `member == 0` or `IsProcessInJob` fails. `wait_for_handle` borrows raw handles without taking ownership.
   - **`unsafe` correctness:** `WaitForSingleObject`, `TerminateJobObject`, `TerminateProcess`, `QueryInformationJobObject`, `OpenProcess`, `IsProcessInJob`, `CreateEventW`, `SetEvent`, and `OwnedHandle::from_raw_handle` (`child.into_raw_handle()` in `exited_child_handle`, `windows.rs:1336-1349`) respect pointer/size/alignment and handle ownership invariants.
   - **Bounded waits:** `wait_deadline` (`windows.rs:341-346`) clamps `remaining_ms` to `u32::MAX - 1` so `INFINITE` (`u32::MAX`) is never passed to `WaitForSingleObject`; `wait_for_zero_active_processes` uses `Instant::now() + timeout` with `saturating_duration_since` and `park_timeout(remaining.min(10ms))`.

3. **New Windows unit tests (`windows.rs:1263-1395`):**
   - Exercise `wait_for_handle` timeout, signaled, and `ERROR_INVALID_HANDLE` paths (`windows.rs:1269-1283`); partial job-member collection preserving handles and first error (`windows.rs:1286-1310`); `wait_for_zero_active_processes` timeout, query error, and drain-to-zero (`windows.rs:1313-1334`); `try_kill_and_wait` error cases with invalid child/job handles (`windows.rs:1352-1382`); and already-exited child (`TerminateProcess` returning `ERROR_ACCESS_DENIED`) with an empty job (`windows.rs:1385-1395`).
   - Deterministic: failure/timeout assertions use unsignaled `CreateEventW` handles or synchronous closures returning constant counts/errors, rather than fixed sleeps to synchronize with background threads.
   - `C:\Users`-style user-profile literals: none present in `crates/polyclave-os/src/windows.rs`.

4. **Regression check (`command_tree_windows.rs` and ACP bridge):**
   - `managed_child_kills_immediately_spawned_descendant_holding_pipes` (`crates/polyclave-os/tests/command_tree_windows.rs:59-96`): `ManagedChild::spawn` and `drop(managed)` continue to drop pipes, terminate the Job Object, ignore `ERROR_ACCESS_DENIED` on an already-exited parent (`windows.rs:328-332`), wait on descendant handles, wait for `ActiveProcesses == 0`, and close the job handle.
   - ACP bridge (`crates/polyclave-adapters/src/acp.rs:385-418, 1020-1033, 1048, 1067`): `ManagedChild` public API in `crates/polyclave-os/src/lib.rs:27-68` is unchanged (`kill_tree` and `kill_and_wait`), and ignoring `ERROR_ACCESS_DENIED` in `TerminateProcess` avoids spurious stderr errors when an `agy acp` child exits before `take_and_reap`.

## Nits

### Nit 1 — `eprintln!` in `kill_and_wait` can panic on a broken `stderr` pipe during `Drop`

`crates/polyclave-os/src/windows.rs:300-304` uses `eprintln!("polyclave-os: ManagedChild::kill_and_wait failed: {err}");` inside a helper called from `ManagedChild::drop` (`windows.rs:369-373`, `crates/polyclave-os/src/lib.rs:64-68`). Rust's `eprintln!` panics if writing to `stderr` returns an `io::Error` (e.g., `ERROR_BROKEN_PIPE` if stderr is a pipe whose reader exited), which would abort if triggered while unwinding. Replacing it with `let _ = writeln!(std::io::stderr(), "polyclave-os: ManagedChild::kill_and_wait failed: {err}");` guarantees `Drop` cannot panic on stderr write failure.

### Nit 2 — Two separate `timeout` budgets in `try_kill_and_wait_with_timeout`

`crates/polyclave-os/src/windows.rs:341` allocates `timeout` (`2s`) to the handle-wait loop, and `windows.rs:356` passes a fresh `timeout` (`2s`) to `wait_for_zero_active_processes`, giving a worst-case total teardown duration of ~4s rather than one shared 2s deadline. It remains strictly bounded and non-blocking in normal runs.

## Verification

Static review plus local macOS checks (no native Windows execution was run locally):
- `cargo fmt --all -- --check`: passed.
- `cargo check --locked -p polyclave-os --tests --target x86_64-pc-windows-msvc`: passed.
- `cargo clippy --locked -p polyclave-os --all-targets --target x86_64-pc-windows-msvc -- -D warnings`: passed (0 warnings).
- `cargo test --locked -p polyclave-os -p polyclave-adapters` on macOS: `acp_bridge` (20/20 passed), `mcp` (11/11 passed); `worker` had 14/19 passed with 5 Seatbelt tests failing solely due to running inside the host sandbox (`sandbox-exec: sandbox_apply: Operation not permitted`), and `polyclave-os` had 9/10 passed with `parses_ioreg_hid_idle_time_and_reads_host_idle` failing in the sandbox.
