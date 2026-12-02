# Batch 6A Task A — Round 9 review

Reviewed commit `5760d8091387e7b29dcb1f7fdd1735303bc9a7cd` (`fix(os): make ManagedChild teardown logging panic-free and drain test deterministic`), diff `b1de791..5760d80` on `crates/polyclave-os/src/windows.rs`, following the two Round-8 reports (`task-a-r8-*` for Gemini 4 Hydrogen and Codex 6.1 Terra) in `docs/superpowers/reviews/2026-12-01-batch6a/`.

## Verdict

**APPROVE WITH NITS** — High: 0, Medium: 0, Low: 0, Nits: 2.

Both fixes required from Round 8 are implemented cleanly, and the `b1de791..5760d80` diff introduces no regressions elsewhere in `crates/polyclave-os/src/windows.rs`.

## Verification of required fixes

1. **Panic-free teardown logging in `ManagedChild::kill_and_wait` (`crates/polyclave-os/src/windows.rs:300-309`):**
   - Replaced `eprintln!(...)` with `let _ = writeln!(std::io::stderr(), "polyclave-os: ManagedChild::kill_and_wait failed: {err}");` using `std::io::Write` imported at `crates/polyclave-os/src/windows.rs:5`.
   - `std::io::stderr()` does not panic, formatting `std::io::Error` does not panic, and `Write::write_fmt` returns `Err(io::Error)` rather than panicking when stderr is broken or closed. Because the result is ignored via `let _ = ...`, `ManagedChild::drop` (`crates/polyclave-os/src/windows.rs:374-378`, wrapped by `crates/polyclave-os/src/lib.rs:64-68`) cannot panic or abort while unwinding on a stderr write failure.
   - Confirmed via `grep` across `crates/polyclave-os/` that no `eprintln!` remains in `crates/polyclave-os/src/windows.rs` (only a comment at `crates/polyclave-os/src/windows.rs:302`).

2. **Drain-to-zero success case in `wait_for_zero_active_processes_reports_timeout_and_query_error` (`crates/polyclave-os/src/windows.rs:1334-1340`):**
   - Increased the deadline passed to `wait_for_zero_active_processes` from `Duration::from_millis(200)` to `Duration::from_secs(60)` for the `[1u32, 0]` sequence.
   - In `wait_for_zero_active_processes` (`crates/polyclave-os/src/windows.rs:83-105`), the first iteration sees `active == 1`, sleeps for `remaining.min(Duration::from_millis(10))` (`crates/polyclave-os/src/windows.rs:103`), and the second iteration sees `active == 0` and returns `Ok(())` (`crates/polyclave-os/src/windows.rs:92-95`). Normal test execution still completes in ~10 ms while tolerating substantial CI scheduler delays.

3. **Regression check (`crates/polyclave-os/src/windows.rs`):**
   - The diff `b1de791..5760d80` touches only the two blocks above (9 insertions, 2 deletions).
   - `try_kill_and_wait` / `try_kill_and_wait_with_timeout` (`crates/polyclave-os/src/windows.rs:311-371`), `collect_job_member_handles` / `job_members_best_effort` (`crates/polyclave-os/src/windows.rs:546-595`), `wait_for_handle` (`crates/polyclave-os/src/windows.rs:58-67`), `query_job_active_processes` (`crates/polyclave-os/src/windows.rs:69-81`), and the remaining Windows unit tests (`crates/polyclave-os/src/windows.rs:1268-1402`) are untouched.

## Nits

1. **Wall-clock deadline in `wait_for_zero_active_processes_reports_timeout_and_query_error` (`crates/polyclave-os/src/windows.rs:1336-1340`):**
   Raising the timeout to `Duration::from_secs(60)` eliminates realistic CI scheduling flakiness, though `wait_for_zero_active_processes` (`crates/polyclave-os/src/windows.rs:90, 96`) still checks wall-clock `std::time::Instant::now()` rather than an injected monotonic clock (cf. `cached_read` in `crates/polyclave-os/src/lib.rs:349-364`), so an extreme >60 s process/VM suspension could theoretically still trigger `TimedOut`.
2. **No unit test for a failing stderr writer in `kill_and_wait` (`crates/polyclave-os/src/windows.rs:300-309`):**
   The panic-free error-ignore path is verified by inspection; a direct unit test would require abstracting the log sink or redirecting process stderr.

## Verification

Checks run on macOS (Windows runtime tests and native Windows CI were not executed here):
- `cargo fmt --all -- --check`: passed.
- `cargo check --locked -p polyclave-os --tests --target x86_64-pc-windows-msvc`: passed.
- `cargo clippy --locked -p polyclave-os --all-targets --target x86_64-pc-windows-msvc -- -D warnings`: passed (0 warnings).
- `cargo test --locked -p polyclave-os` (macOS host target): 9/10 passed; `platform::idle_tests::parses_ioreg_hid_idle_time_and_reads_host_idle` (`crates/polyclave-os/src/unix.rs:518`) failed due to the host sandbox blocking `ioreg`.
