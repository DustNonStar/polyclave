Verdict: CHANGES REQUESTED

Reviewed `0cef097..f90580a` (the `main` ref is not present in this worktree, so I diffed against the plan commit). Task 1 of `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch1.md`. I read the code. I could not run the tests (see the end).

The implementation is sound. The one blocking gap is test coverage that the plan explicitly requires.

## Blocking

1. **The runner settle path has no test.**
   - The plan requires an R1-valid receipt with `complete: false` to end `needs_review` with no `result_sha`. It also requires `complete` omitted or `true` to end `done`.
   - The only end-to-end test is `recovery_respects_worker_completion_and_allows_manual_accept` (`crates/polyclave-core/tests/recovery.rs:52`). It drives `runner.recover()` only.
   - Nothing calls `finish`/`settle` (`runner.rs:~705`) with an incomplete receipt. The recovery test inserts the results row directly (`recovery.rs:~88`).
   - Both paths do go through `RunManager::verdict`, so the logic is probably right. But the primary path, a live turn settling, is unproven. A later change could add a post-verdict step in `finish` that sets `Done` again and nothing would catch it.
   - Fix: add a test in `crates/polyclave-core/tests/worker.rs`, or wherever `finish` is already exercised. It should:
     - Run a fake Worker turn that submits a receipt.
     - Cover the three cases (`false` / omitted / `true`).
     - Assert the status, `detail == "worker reported the work incomplete"`, `result_sha IS NULL`, `observed_sha == tip` and `accepted_attempt_id IS NULL` after settle.

## Should-fix

1. **`accepted_attempt_id` NULL is only asserted on the recovery path.** `recovery.rs:~112` asserts it. `runner.rs:749` sets `accepted` from `verdict.status == Done`, so it is correct by construction. The test in the blocking item above should cover it for settle too.
2. **`"complete": null` is rejected.**
   - `optional_bool` (`mcp.rs:~518`) calls `bool::deserialize`, so an explicit JSON `null` fails with "invalid test summary"-style rejection.
   - The plan says "omit or true", and the tool schema says `boolean`, so this is defensible and strict.
   - It is untested and undocumented. Some MCP clients serialize unset optionals as `null`, so a Worker could then be unable to submit at all.
   - Fix: either add `null` to the rejection cases in `submit_result_validates_and_stores_completion` (`tests/mcp.rs:~92`) to pin the behaviour, or accept `null` as absent with `Option::<bool>::deserialize`. I lean towards accepting `null`.
3. **The rejection message is misleading.** A non-boolean `complete` produces the generic deserialization error. The test only asserts `isError == true`. Name the field in the error if the dispatch layer allows it. This is not blocking.

## Nit

- `tests/mcp.rs:~91`: the new test is inserted between the `submit()` and `accepted()` helpers, so it splits them. Move it below the helpers.
- `runs.rs:762`: the query now reads `json_type`, but the `sha` column is still read as non-optional `String`. A receipt row without a `sha` would error. This was already the case before the change.

## Verified by reading (file:line)

- **Only a real JSON `false` triggers the downgrade.**
  - `runs.rs:762` uses SQLite `json_type(payload_json,'$.complete')`, and `runs.rs:771` compares it to `Some("false")`.
  - `json_type` returns `'false'` only for JSON `false`. The string `"false"` gives `'text'`, `0` gives `'integer'`, and `[]` gives `'array'`.
  - A missing key gives SQL NULL, which is `None`, so the Run is not downgraded.
  - The submit-side validation (`mcp.rs:510-520`) also rejects those values, so the payload cannot hold them via `submit_result`.
- **It cannot turn an R1 failure into something else.**
  - The override at `runs.rs:768` is guarded by `verdict.status == Done`.
  - Every non-`Done` verdict (`Interrupted`, `NeedsReview` with a problem, writer `Possible`, branch `Unreadable`) passes through unchanged, with its original detail.
  - It can only move `Done` to `NeedsReview`. It never produces `Failed`, `Done` or `Interrupted`.
  - The `RETRYABLE_DETAIL` path is untouched, because the override sets a different detail and only runs when a receipt exists.
- **Every settlement path goes through the one `verdict`.**
  - Runner `finish` (`runner.rs:706`), the correction decision (`runner.rs:300`) and recovery (`recovery.rs:121`) all call `self.runs.verdict`.
  - In the correction decision, the detail is not `RETRYABLE_DETAIL` for an incomplete receipt, so no correction round starts for a Worker that said it is incomplete. That is the intended outcome.
  - The settle and recovery SQL derive `accepted_attempt_id` from `status == Done` (`runner.rs:749`, `recovery.rs:141`), so it is NULL for the downgrade. `result_sha` is NULL and `observed_sha` stays the tip, because `classify_run` already set it.
- **Late receipts and a Worker flipping the flag.**
  - The token is revoked before the verdict snapshot (`runner.rs:703-705`).
  - The first accepted receipt is authoritative: `same_receipt` (`mcp.rs:~527`) ignores `complete`. A Worker that submits `complete:false` and then resubmits the same SHA with `complete:true` gets "Already accepted." and stays incomplete.
  - A different SHA is rejected (`mcp.rs:647`). The Worker cannot launder an incomplete receipt.
- **Manual accept still works.** The test accepts via `resolve_seen` with the observed tip and asserts `Done`, `result_sha == tip` and the `polyclave/<run>` branch equal to the tip (`recovery.rs:~114-130`). `runs.rs:731` is unchanged, and the accept path does not read `complete`.
- **`submit_result` is backward compatible.** The field is `default` and `skip_serializing_if` (`mcp.rs:510`), and it is not in the schema's `required` list (`mcp.rs:~622`). The schema description matches the plan text. An omitted field behaves as before, and the `None`/`Some(true)` cases are exercised in the recovery test.
- **Worker instruction** (`runner.rs:255`): the added sentence matches the plan. This applies to the Codex/Claude vendors only. The other vendors, which push via Git refspec, get no `complete` guidance. The plan did not ask for it.
- **No existing test changed.** The diff is additions only in `tests/mcp.rs` and `tests/recovery.rs`. The change also touches no proto, no `proto.ts`, no schema or `user_version`, and no dependency.

## Could not verify

- I did not run `cargo test`, `cargo fmt` or `cargo clippy`. Cargo writes dep-info files in `target/` and the sandbox returned `Operation not permitted`. I did not check that the new tests pass or that the gates are green.
- The `main` ref was missing, so I assumed `0cef097` is the base. `git diff 0cef097 HEAD` touches five files, all in scope.
- I did not read the `submit_result` error mapping for deserialization failures (blocking/should-fix 2 and 3). I inferred the behaviour from the test asserting `isError == true`.
- I did not exercise the real Codex/Claude Worker flow. The Worker-instruction sentence is checked by text only.
