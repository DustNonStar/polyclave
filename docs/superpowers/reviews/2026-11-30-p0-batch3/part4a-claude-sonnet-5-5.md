# Part 4a review (claude-sonnet-5-5)

**Verdict: approve with nits.** One real defect is worth fixing before or in 4b: startup recovery fans out to every historical done Run.

Scope: `git diff HEAD~3 HEAD`, read by commit. I did not run cargo; the host reports 80/80 daemon tests green.

## What holds

- **One derivation.** `Hub::pr_gate_defaults` (`bins/polyclaved/src/hub_api.rs`, ~1420) is used by the defaults route (`hub_api/http.rs` `pr_gate_defaults`), by `prepare_pr_gate_run` and by `offer_pr_gate_for_done`. Effective policy, slug and branch cannot disagree. The lead fix restores the caller's reviewer resolution in preparation, and the cross-vendor pick stays only in the defaults suggestion. This is correct.
- **Strict without a GitHub origin.** `repo_slug` is `None` (`_ => None`). Preparation falls through to `repo_slug is required`. The offer sends the "needs a GitHub origin" text and returns before any auto start. Task 3's `publish_origin` escalation is untouched.
- **Additive schema.** `ensure_column(review_policy, auto_gate_on_done INTEGER)` is nullable, NULL reads as false, and there is no `user_version` bump. The proto fields use `#[serde(default)]`. `proto.ts` matches the Rust DTOs, and `store.ts` carries only the forced literal.
- **Exactly-once notice.** `hub_enqueue` is keyed `(session, "pr_gate_offer:<id>")`, so repeats return the same message. A changed text on a repeat gives `ConflictError`, which is swallowed, so there is still one message. R1 verification is enforced because `pr_gate_defaults` calls `verified_result_sha` first.
- **No race between triggers.** The `gate_offers` mutex serialises the offer check, the has-gate check and `start_pr_gate_locked`. Manual `start_pr_gate_async` takes the same lock. `offer_pr_gate_for_done` calls the `_locked` variant, so there is no deadlock. The offer re-reads the Run and the gate row under the lock.
- **Trigger mechanism.** There is no polling loop. A completion sink fires from `TurnRunner::finish` after `sync_verified`. The sink is cleared in `close()` and `offer` re-checks `is_closed`. Startup recovery covers Runs that settled while the daemon was down.
- **Defaults and null.** `auto_gate_on_done` defaults to false. A null slug never auto-starts.
- **Existing tests.** The diff removes no test lines, so none were changed. `PLAN-ISSUES.md` records the lead fix.

## Findings

1. **medium (correctness/cost) `hub_api.rs:1345-1362` and `:844` — `recover_pr_gate_offers` scans every `done` Run with no gate, on every startup.**
   - Effect 1, the first start after upgrade: every historical done Run that has no gate gets a Hub notice, and `kick` fires for each. That floods the Hub sessions with stale offers, including Runs the person merged by hand long ago.
   - Effect 2, worse: if `auto_gate_on_done` is later switched on, the next restart auto-starts a gate and reviewer spend for every old ungated done Run. The plan says "at most once per Run" and no second gate after a restart. It did not intend a retroactive backfill.
   - Suggested fix: bound recovery to Runs settled since the daemon last stopped. Alternatives are recording an `offered` marker, or limiting recovery to Runs whose `updated_at` is after the previous shutdown.
   - Tests: `automatic_gate_starts_once_across_recovery` (tests.rs ~1513) only exercises the same-Run case, so this is not covered.

2. **low `hub_api.rs`, auto-start block at the end of `offer_pr_gate_for_done` — silent failure.** `prepare_pr_gate_run` and `start_pr_gate_locked` errors are `let _ =`. With auto on and no resolvable reviewer (no preset or manager sessions), the person sees only "a PR gate can be opened". Nothing says the auto start failed. It also retries on every restart (finding 1 again). Suggest a distinct notice or a log line.

3. **low `hub_api.rs`, offer — non-Ticket Runs.** The plan says "Ticket Run". No ticket check is made. If a non-Ticket Run has a `hub_session_id` that is not a hub or manager session, `hub_enqueue` returns `NotFound` and the notice is lost, while auto start still proceeds. Confirm that behaviour is intended.

4. **low `hub_api/http.rs`, `ReviewPolicyBody` — `auto_gate_on_done` defaults to false on PUT.** An existing client that saves the policy without the field silently turns auto-gate off. The serde default is mandated, so this is a nit, but Hub/MCP callers should know.

5. **nit, test coverage.** The tests drive the offer through `recover_pr_gate_offers` or a direct call. None exercises the `TurnRunner` completion sink, which is the production trigger. The `finish` hook has no test, and neither does the `close()` unhook. A runner-level test, or a hub test that settles a Run through `finish`, would prove "no missed trigger".

6. **nit, `hub_api.rs` start path.** `start_pr_gate_async` now holds one hub-wide `tokio::Mutex` for the whole gate admission, so concurrent gate starts for different Runs serialise. This is acceptable at current volume, but the lock is broader than the per-Run guarantee needs.

7. **nit, `.expect("local slug")`** in `prepare_pr_gate_run` is guaranteed `Some` by construction. It is better expressed as `PrGatePrepError::Internal`.
