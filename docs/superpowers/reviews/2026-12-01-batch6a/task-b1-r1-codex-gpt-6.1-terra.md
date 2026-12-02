## Verdict

REVISE — High: 1, Medium: 3, Low: 1, Nits: 0.

Reviewed `ccc627b..aa53164` against Task B1 and the recorded B0 facts and test authorizations. Findings are based on static inspection; I did not run native CI or a real dsh process.

### High

1. **The PR Gate reviewer accepts output without a successful final event.** `bins/polyclaved/src/hub_api.rs:294` tracks only errors, and `bins/polyclaved/src/hub_api.rs:332` treats exit status zero with no error as success. A dsh process can emit a plausible approval in a `text` event and exit zero without a `final` event, including after a truncated or unrecognized stream. The resulting reply can be parsed as a review and approve the gate. Require an explicit successful terminal event for dsh and test missing and unknown terminal events.

### Medium

1. **Unknown or missing final reasons are reported as success.** `crates/polyclave-adapters/src/dsh.rs:158` treats every `final` as successful unless its reason matches a failure denylist. Thus `{"type":"final","reason":"unrecognized"}` and even `{"type":"final"}` produce `Finished { success: true }`. The Hub consumes that result as completion at `crates/polyclave-hub/src/cli_provider.rs:697`, and the reviewer can use its text as a verdict at `bins/polyclaved/src/hub_api.rs:320`. Accept only verified successful reasons and fail closed on missing or unknown values; add parser and consumer tests.

2. **A finalization error can leave the bearer overlay on disk after the turn ends.** `crates/polyclave-core/src/runner.rs:684` calls `settle` before `remove_turn_files`; if settlement fails, the error branch at `crates/polyclave-core/src/runner.rs:351` revokes and interrupts the turn but returns without removing the overlay. A failure during correction bookkeeping has the same problem. Recovery later recognizes the filename, but until recovery the token-bearing file remains. Ensure cleanup on all exit and error paths and test a forced finalization failure.

3. **Cancelling a one-shot dsh review does not cancel its process or remove its overlay promptly.** `bins/polyclaved/src/hub_api.rs:226` starts a blocking task that owns the guard and uses an ordinary child process; `bins/polyclaved/src/hub_api.rs:287` through `bins/polyclaved/src/hub_api.rs:332` block reading and waiting without cancellation or a timeout. Dropping the provider future does not stop a running `spawn_blocking` closure, so a hung dsh and its model overlay can persist after the review is cancelled. Tie child termination and cleanup to cancellation, and test with a synchronized hanging fake.

### Low

1. **The capability matrix does not exercise every vendor site.** The adapter matrix at `crates/polyclave-adapters/tests/worker.rs:1317` checks the new capability table, while the daemon matrix at `bins/polyclaved/src/hub_api.rs:2851` checks reviewer names and selected built-in profiles; the staging matrix at `crates/polyclave-core/tests/worker.rs:1219` covers host staging and MCP tool exposure. These do not assert actual Hub launch/injection, runner behavior, and store routing for all four vendors, and the daemon skips Agy's profile assertion at `bins/polyclaved/src/hub_api.rs:2864`. A table can remain correct while a separate vendor match drifts. Add site-level coverage for the complete matrix as Task B1 requires.

## Other checks

- The overlay renderer uses JSON string quoting, includes both model provider and model, and inserts MCP at top level without a target id (`crates/polyclave-adapters/src/dsh.rs:12`). Worker, Hub and reviewer launcher flags put the patch before app flags; their permission flags and environment select the requested modes. Unix private-file creation uses `create_new` and mode `0600` (`crates/polyclave-os/src/unix.rs:121`).
- Dsh host staging and MCP authorization share the capability table, and the strict fake exercises `commit_and_stage` and `submit_result` (`crates/polyclave-core/tests/worker.rs:1299`). The recorded authorized test edits match the changed existing tests; no unrelated existing test was deleted, renamed, skipped, or weakened, and no fixed sleeps were added. The existing test name `dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused` now describes the old behavior but was preserved under the no-rename rule.
- The recovery source change and its new test cover stale token overlay removal (`crates/polyclave-core/src/recovery.rs:200`, `crates/polyclave-core/tests/recovery.rs:795`); they are justified by B1's temporary credential lifecycle, despite not being named explicitly in the task's file list.
- `git diff ccc627b..aa53164 --check` passed. This review does not establish behavior of the real dsh binary, native CI, or cancellation through live processes.
