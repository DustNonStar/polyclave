# Batch 5 Task 1 review (claude-sonnet-5-5)

**Verdict: approve with nits**

Scope: `git diff HEAD~2 HEAD`. I read the code and could not run cargo. I did not re-run the host's green gates.

## What checks out
- **`run_pr_gate` with only `run_id`.**
  - `required` is `["run_id"]`, and the description says the host fills the repository, branch, title and reviewer (`tools.rs:693,706`).
  - `branch` and `pr_title` are `Option` and pass straight into `PrGateRunInputs` (`tools.rs:146,148`). `prepare_pr_gate_run` already falls back to the existing gate, then to the defaults.
  - The base and the path scope still come from the persisted Run and Ticket. `RunPrGateTool` has no field that overrides them, and the description still says so.
  - The session and repo ownership check after prepare is unchanged.
- **Ticket texts map the real error kinds.**
  - The store now has `TicketMessageNotFound` and `TicketMessageUsed` (`store/lib.rs:36-39`, `store/hub.rs`).
  - `hub_ticket` still folds both into `ConflictError` for old callers. A grep finds no other match on store errors that needs the new variants; the other matches use catch-all arms and the new variants are only produced by `hub_ticket_precise`.
  - The texts are static strings. They contain no ids, tokens or paths.
- **The `max_runs` bound.** The text says 1 to 20 (`triage.rs:86-87`). That matches the store check `(1..=20)` in `store/hub.rs`.
- **`Refused` reaches callers.** HTTP: `map_hub_err` returns the message (`http.rs:731`) with status 409 and code `conflict`. MCP: the tool-call handler already returns `Refused` text as an `isError` result (`http.rs:61`).
- **Paused host.** It still gives `PrGatePrepError::Paused` → `Error::Policy` in the tool, and 409 `paused` in HTTP. The batch 3 pinned test is untouched.
- **Existing tests.** The diff only appends tests. No existing test or literal changed.
- **Lead follow-up.** Dropping the non-existent "stop the Hub turn" refusal is correct. The HTTP gate route keeps 404 for `NotFound` and 400 for `Invalid`, which fit better than the plan's `Refused`/409.

## Findings

1. **nit (test strength): the gate tool test only asserts `.is_ok()`** (`hub_api/tests.rs`, `gate_tool_accepts_run_id_alone_and_schema_marks_defaults_optional`). It proves the call does not error. It does not check that the gate got `polyclave/<runId>` as its branch or the instruction's first line as its title. A regression that started a gate with an empty branch would still pass. Suggest asserting the returned gate's `branch` and `pr_title`.
2. **nit (coverage): the MCP ticket path has no test.** `create_or_update_ticket` gets the new "message not found in this session" text at `tools.rs:524`, plus the triage texts. The tests cover only HTTP and `Triage::explicit`. Nothing asserts that a tool call returns the refusal as an `isError` text.
3. **nit (generic refusals remain):**
   - In the tool, a missing `title` or `mandate` (`tools.rs` after line 530) and a non-`active` `status` on create (`tools.rs:527`) still give `Error::Policy`, which shows as "Tool request refused". The plan's rule is that a refusal states its cause.
   - The update branch's `.map_err(|_| Error::Policy)` (`tools.rs:~522`) hides the cause as well. This is arguably out of scope for Task 1.
4. **nit (drift risk): the `1..=20` bound is written in `triage.rs:86` and in `store/hub.rs`, and the text carries it a third time.** A shared constant would keep them in step.
5. **nit (status choice): validation refusals return 409.** An out-of-range `max_runs` and an invalid mandate are request faults and would fit 400 better. The plan allowed "409 or 400 that fits each kind", and the old behaviour was 409 for everything, so this is acceptable.
6. **nit (not new): the tool maps `NotFound` and `Invalid` before the session-ownership check** (`tools.rs:155-160` versus `:162-168`). A Hub caller can tell "run not found" from a policy refusal for run ids in other sessions. The caller must already know the id, so the impact is low. The `Invalid` texts are static strings with no paths.
7. **nit (coverage): the HTTP gate test covers only the `Invalid` 400 case.** The "run not found" text, changed at `http.rs:1105`, has no assertion.

## Defects
None that block. I found no leak of tokens, ids or paths, and no unhandled new error variant.
