# Batch 6A Task A — independent Round-3 review

## Verdict

**REVISE** — 0 High, 1 Medium, 0 Low, 0 Nits.

## Resolution of Round-2 Findings

1. **Missing-session classification: resolved.** `session/load` classification uses the RPC message and an allowlist of codes, rather than scanning `error.data`; malformed non-integer codes are rejected. The new tests cover misleading data and conflicting authentication, transient and protocol codes, including the Hub retry path.
2. **Reviewer process-tree cleanup: partially resolved.** On Unix the reviewer launches an isolated process group, kills it and joins the pipe threads; the new fake-agent test exercises a descendant holding pipes. Windows uses a Job Object and joins threads, but the assignment race below leaves a gap in tree containment.

## New Findings

### High

None.

### Medium

1. **Windows descendants can escape the reviewer Job Object during startup** — `crates/polyclave-os/src/windows.rs:59`–`76`, `crates/polyclave-adapters/src/acp.rs:785`–`797`. `Command::spawn` starts the process running before `AssignProcessToJobObject`. A fast child can create a descendant before assignment; assigning the parent afterward does not retroactively place that descendant in the job. If the parent exits first, the explicit `WAIT_SIGNALED` branch even returns success with no job. A descendant holding stdout or stdin then survives cancellation/timeout and can keep the reader or writer join blocked indefinitely. This defeats the requested bounded reviewer cleanup on Windows. Create the process suspended, assign it to the job before resuming it, and handle assignment failure without accepting an uncontained tree; add a Windows test with an immediately spawned descendant retaining the pipes.

### Low

None.

### Nits

None.

## Verification Notes

- Reviewed the `ea0dda8..7904717d` change and the Round-2 fix, focusing on ACP classification, process management, launch arguments, permission policies and token paths.
- The agy launch is `acp --gemini-dir ... --sandbox` without `--agent`; the bearer is passed to the bridge in its environment, removed from agy's environment, and sent in ACP session setup rather than argv or an agy settings file. Hub uses `host_tools_only`; the reviewer uses `deny_all` and an empty `mcpServers` array. Output redaction covers complete and split tokens in bridge events; these observations are based on code and fake-agent tests, not a live agy run.
- On native macOS, `cargo test --locked -p polyclave-adapters --test acp_bridge` passed: 20 tests. The descendant cleanup test ran on Unix. Windows behavior was reviewed statically; no native Windows execution or CI status was verified in this review. Full workspace gates and real vendor integration were not run.
