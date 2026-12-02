# Batch 6A Task A — independent Round-4 review

## Verdict

**REVISE** — 0 High, 1 Medium, 0 Low, 0 Nits.

## Resolution of Round-3 Findings

The Windows startup race is resolved in the reviewed implementation: `ManagedChild::spawn` creates the process suspended, assigns it to a kill-on-close Job Object before resuming, and terminates it on assignment or resume failure. The added Windows fixture exercises an immediately spawned descendant holding the pipes. The handle list restricts inheritance to the child stdio handles, and cleanup terminates the job and waits for its members. This is a static assessment; the new test was not executed on Windows in this review.

## New Findings

### High

None.

### Medium

1. **Windows batch launch expands percent expressions in path arguments** — `crates/polyclave-os/src/windows.rs:90-107`, `crates/polyclave-adapters/src/acp.rs:1004-1015`. The batch branch passes arguments through `cmd.exe /d /s /c` using `quote`, which implements Windows executable argument quoting, not cmd's expansion rules. Double quotes do not prevent cmd from expanding `%NAME%`. For example, a valid isolated-home or added-directory path containing `%TEMP%` is changed to the value of the environment variable before the `.cmd` shim receives it; an undefined name can also be removed. The bridge can consequently launch agy with the wrong `--gemini-dir` or `--add-dir`, breaking the isolated configuration and potentially selecting the wrong directory. The script path itself has the same problem. Use a batch invocation that preserves literal arguments through cmd parsing, or reject unsupported values fail-closed, and add native Windows tests for percent-containing script and argument paths as well as ordinary paths with spaces.

### Low

None.

### Nits

None.

## Verification Notes

- Reviewed the `ea0dda8..474fde4` diff and the final commit, focusing on ACP policies, resume, token handling, process cleanup and Windows launch. Unix isolated children use a separate process group and group termination; the Windows launch uses explicit stdio handle inheritance and a retained Job Object.
- `cargo test --locked -p polyclave-adapters --test acp_bridge` passed on macOS: 20 tests, including fake-agent cancellation and descendant cleanup. `cargo test --locked -p polyclave-os` failed: 10 unit tests passed, but two supervision tests failed (`platform_identity_and_canonical_path_are_stable`: operation not permitted; `marker_is_written_before_worker_output_and_outlives_wrapper`: exit -9). These results do not establish whether those failures reproduce outside this sandbox.
- `git diff --check ea0dda8..HEAD` passed. Native Windows tests, CI status, full workspace gates and real agy integration were not verified. Permission payload compatibility and live sandbox behavior remain for the planned host check.
