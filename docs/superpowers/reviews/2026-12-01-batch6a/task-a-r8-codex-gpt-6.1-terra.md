# Batch 6A Task A — Round 8 review

Reviewed `e26245209d9fcb8d914e879d5f3883ba8cc2d951`, diff `5709311..e262452`.

## Verdict

**REVISE** — High: 0, Medium: 1, Low: 1, Nits: 0.

### Medium — error logging can panic during Drop

`crates/polyclave-os/src/windows.rs:300-303` uses `eprintln!` when teardown fails. Rust's `eprintln!` panics if writing to stderr fails. Consequently a failed snapshot, termination, query or wait combined with a failing stderr can panic in `Drop` (`windows.rs:369-372`); during unwinding this can abort the process. The public wrapper also calls this path in its destructor (`crates/polyclave-os/src/lib.rs:64-67`), and ACP calls it explicitly (`crates/polyclave-adapters/src/acp.rs:409-416`). Use a best-effort write whose error is ignored, and cover the failed logging path where feasible. This leaves the requested non-panicking Drop behavior unresolved.

### Low — drain success test depends on scheduling within 200 ms

`crates/polyclave-os/src/windows.rs:1329-1333` expects a second query after returning one active process. If the test thread is descheduled for 200 ms after that first query, the deadline check at `windows.rs:96-101` returns a timeout before the second query, so the test can fail despite correct behavior. Use a controlled clock or another deterministic arrangement for this success case.

## Evidence and limits

The Round-7 error-loss cases are otherwise addressed: partial member resolution retains handles and the first error (`windows.rs:541-557`); both snapshots feed those results into teardown (`windows.rs:315-320,334-339`); wait results distinguish signal, timeout and OS error (`windows.rs:58-66,341-349`); accounting errors and an active job at the deadline are returned (`windows.rs:69-104,351-360`). The job is taken and dropped on the ordinary error paths. Owned handles are moved or dropped once; I found no new handle leak, double close, or unsafe ownership defect. Handle waits share a finite deadline and the accounting wait has its own finite deadline. The existing snapshot resizing loop is not a new wait.

The new tests exercise real event wait timeout and invalid-handle failure, mocked partial resolution and accounting error/timeout, and teardown with invalid handles (`windows.rs:1268-1282,1285-1327,1351-1381`). They do not independently prove every failure propagates through the whole teardown: the invalid job test observes the first snapshot error, and the invalid child test observes termination failure before its wait timeout. No added `C:\Users`-style user-profile literal was found. Apart from the scheduling issue above, timeout tests use unsignaled events or controlled query results rather than sleeps to synchronize a state transition.

On the successful path, termination, member waits and accounting drain remain in place; the existing descendant-and-pipe test checks immediate disappearance and EOF (`crates/polyclave-os/tests/command_tree_windows.rs:59-95`). ACP still uses the same cancellation and reap entry points (`crates/polyclave-adapters/src/acp.rs:385-416`). No other regression was established by static inspection. This review was performed on macOS; Windows tests and native CI were not run or independently verified.
