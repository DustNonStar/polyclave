Verdict: CHANGES REQUESTED

Round 2 review of P0 batch 1 Task 3 (f760d2f, 739ec1d, e1e74e6, 91943dc). Static review only: `cargo test` could not run in this sandbox (dep-info writes fail with `Operation not permitted`, both in `target/` and in a separate `CARGO_TARGET_DIR`). Nothing below was confirmed by execution.

## Blocking

1. **The new Hub-tool test contradicts the tool code and will fail.** `bins/polyclaved/src/hub_api/tests.rs:2100-2103` calls `call_tool(..., "run_pr_gate", ...)`, then `.unwrap_err()` and `assert!(matches!(err, Error::ReviewerVendor))`. But `bins/polyclaved/src/hub_api/tools.rs:172-177` still turns `Err(Error::ReviewerVendor)` into `Ok(json!({"error": ...}))`. `call_tool` therefore returns `Ok`, and `unwrap_err()` panics. 91943dc did not touch `tools.rs`. Either the test or the tool must change; they cannot both be right.
   - Which way to go is a design call. The MCP wrapper at `http.rs:57-65` maps any `Err` to the generic "Tool request refused" with `isError:true`. Returning the reason as `Ok` is the only current way to show it to the agent, but it reports `isError:false` for a refusal (my round-1 finding).
   - Better fix: make `call_tool` return `Err(ReviewerVendor)`, and have the wrapper at `http.rs:57-65` emit `isError:true` with the reason text for this variant. Then the test is correct as written. If the `Ok(json error)` shape is kept, the test must assert `Ok` and the `error` field.
   - The round-1 "tool returns Ok(json error)" finding is therefore neither resolved nor consciously deferred. The test and the code disagree and nothing records the decision.

## Round-1 findings

- **Blocking: HTTP run path mapped `ReviewerVendor` to 500. Resolved.** `http.rs:506-510` adds the arm to `map_hub_err` (409, code `policy`, the required reason). The run route uses `map_hub_err` at `http.rs:868-870`. The new test `pr_gate_http_reports_same_vendor_refusal` (`tests.rs` ~2046-2072) asserts 409 and the reason text.
- **Should-fix: no HTTP or tool test. Half resolved.** The HTTP test is present. The tool test is present but wrong (see Blocking 1).
- **Should-fix: missing reviewer configuration reported as a vendor refusal. Resolved.** `pr_gate.rs:829-831` returns `Error::Policy` when no reviewer is configured, before the vendor count at 846-853. New test `admission_without_configured_reviewers_returns_policy` (`pr_gate.rs:5002`).
  - Behaviour note: before this, empty config in the non-daily modes failed the vendor count; now it returns `Policy` (generic 409 "Request refused in the current state"). This is intended, but the user-facing text for "no reviewer configured" is now the generic one.
- **Nits:** I did not re-verify each; none affects correctness.

## `map_page_err` arm removal: safe

`map_page_err` is called at `http.rs:745` (`pr_gate_diff` -> `Hub::pr_gate_diff`, `hub_api.rs:1097`) and `http.rs:782` (`approve_pr_gate` -> `polyclave_hub::pr_gate::approve_pr_gate`, `pr_gate.rs:1495`). Neither reaches `admit_pr_gate`. The only non-test callers of `admit_pr_gate` are `run_pr_gate` (`pr_gate.rs:915-917`) and `start_pr_gate_async` (`hub_api.rs:1164`), which the run route and the Hub tool reach via `map_hub_err` or `call_tool`. `ReviewerVendor` is raised only at `pr_gate.rs:852`, inside `admit_pr_gate`. So the arm was dead there and removing it cannot create a 500. Moving it to `map_hub_err` was the correct place.

## Test-change authorization and PLAN-ISSUES.md

- `identical_vendor_model_effort_is_rejected_but_distinct_effort_is_admitted_for_non_high_risk`: changed `Policy` to `ReviewerVendor`, and the distinct-effort case from admitted to refused. Recorded in `PLAN-ISSUES.md` (the "Existing test changed" entry). The reviewer resolution authorizes it. It differs from the plan text, which said `Error::Policy`, but the resolution supersedes that.
- `full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation` (`pr_gate.rs:2362`): matched variant only. Recorded, and authorized by the resolution.
- Recorded line references may be stale (the entry cites 4837 and 2334; the assertions are now around 4961 and 2362). Minor.
- `pr_gate.rs` ~2717: a `merge_state_status: None` line was removed from an existing test fixture. That belongs to Task 4 (struct field), not Task 3, and I found no PLAN-ISSUES entry for it. Out of scope here, but the Task 4 reviewer should confirm it is a struct-literal update only. `crates/polyclave-store/tests/store.rs:1453` is recorded (Task 4 migration fixture).
- No existing test was weakened or deleted in Task 3 that I could find.

## New defects and notes

2. **Stale doc and plan text (nit).** The plan's "Authorized test change" names `Error::Policy`; the resolution entry correctly documents `ReviewerVendor`. No action beyond the above.
3. **Same-vendor model/effort distinction removed.** `is_distinct_reviewer` now compares vendor only, so the new tests cover model and effort differences being refused. This matches the plan.

## Required before PASS

- Make the tool test and `tools.rs:172-177` consistent (Blocking 1), and record the choice in `PLAN-ISSUES.md`.
- Run `cargo test --locked -p polyclaved` and `-p polyclave-hub` on the host; I could not.
