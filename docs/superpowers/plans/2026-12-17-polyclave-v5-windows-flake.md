# Windows flake · `windows-flake`: cancellation waits for the Windows helper tree exit

**Why (user, 2026-12-17).** `cancellation_waits_for_the_helpers_exit_before_confirming_stop` (`crates/polyclave-os/tests/supervision.rs:243`) fails on windows-latest: right after `host.cancel()` and `host.wait()`, `process_identity(leaf_pid)` on Windows still returns the same `(pid, started_at)`. It failed 4 of the last 5 Windows CI runs: c840cab x2, 4cec3b2, e06a13d; only 66b626f passed. Because cargo stops at the first failing crate, the rest of the Windows suite (polyclave-store, polyclaved, ...) has not run since.

**Starting point.** main `5ef30fc`. The test starts a scripted supervisor with a long-lived helper tree, cancels, waits, and asserts the helper's identity is gone. Determine whether the product confirms stop before the Windows helper tree is really gone (a real bug: cancellation must wait for the helpers' exit) or whether the test asserts too early.

## Dispatch

New Ticket, budget 4 Runs. Worker `dsh` / `deepseek-official/deepseek-flash` / `reasoning_effort: max`. Review `agy` / `gemini-4-hydrogen-medium` / `review_only`; the first agy run performs the relink, and if it fails with LoginNeedsRelink report and stop without retry. Branch `lead/windows-flake` from main `5ef30fc`. Worker sandboxes cannot run cargo: the host gate runs fmt and checks; CI runs on both OS. Every commit carries the DeepSeek name-only line (no Co-authored-by trailer).

### Task 1 · make cancellation wait for the Windows helper tree

Commit: `fix(os): wait for Windows helper exit before confirming stop`

Allowed paths: `crates/polyclave-os/src/**`, `crates/polyclave-os/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Investigate `cancellation_waits_for_the_helpers_exit_before_confirming_stop` and Windows supervision (`Process::cancel`, `Process::wait`, job-object drain, `process_identity`). If the product reports stop before the Windows job/helper tree has exited, fix the product so cancellation waits for the helpers' exit (from real process handles/exit events or bounded waits, not sleeps). If the test asserts too early, fix the test-side wait using process exit handles/events, keeping the assertion intact.
2. Do not loosen or skip the test, do not add a sleep; waiting must come from process exit events or a bounded wait on the real process handle. No new dependencies.

**Acceptance.** The whole Windows workspace test suite is green, including polyclave-store and polyclaved, and the cancellation test passes on at least 3 consecutive Windows CI reruns at the branch head (merge reviewer reruns CI). Host fmt/clippy/workspace tests/privacy scan clean; macOS stays green.
