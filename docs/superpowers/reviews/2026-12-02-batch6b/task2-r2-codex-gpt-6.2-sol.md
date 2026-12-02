# Batch 6B Task 2 round-two review

**Verdict: REVISE**

Reviewed `d746179` and the full `55a017c..d746179` range. The privacy gate still fails on that history, and a retried remote admission can still overtake manual Ticket close.

## High

1. **Open. The integration range still fails the privacy gate.** The neutral canary in `d746179` fixes the current fixture, but `scripts/privacy-scan.sh 55a017c` exits 1 because it scans added lines in every commit. It still finds the original fixture added by `b740b40` and separately flags the Worker author or committer metadata. Have the lead prepare a clean integration range that omits the flagged addition and uses accepted identity metadata, then scan that exact range. See `crates/polyclave-hub/src/pr_gate.rs:2611`, `scripts/privacy-scan.sh:10`, and `scripts/privacy-scan.sh:27`.

## Medium

1. **Runtime fix verified by inspection. Route coverage is still open.** Discovery now uses the same executable resolver as Hub launch, including fallback locations. Both HTTP routes call the shared discovery function. The discovery tests cover parser input and a missing executable. Add successful fixture-CLI coverage through both routes, including a short inherited path and the offered-model refusal on switch. See `bins/polyclaved/src/hub_api/http.rs:20`, `bins/polyclaved/src/hub_api/http.rs:762`, `bins/polyclaved/src/hub_api/http.rs:800`, and `crates/polyclave-hub/src/cli_provider.rs:533`.
2. **Qualified identifiers fixed. The dsh discovery contract is still unverified.** The default and provider-list entries now all use `provider/model`, and the synthetic slash-bearing fixture checks the generated overlay. The parser still assumes fixed indentation for the provider map and model sequence. Discovery also omits the explicit user headless patch that Hub launch passes, so the two commands can see different model sets. Use the same user patch for discovery and confirm the parser against sanitized vendor dump output, then select a discovered model through HTTP and verify the resulting overlay. The live dump could not be inspected under this sandbox. See `bins/polyclaved/src/hub_api/http.rs:33`, `bins/polyclaved/src/hub_api/http.rs:708`, `bins/polyclaved/src/hub_api/http.rs:785`, and `crates/polyclave-hub/src/cli_provider.rs:177`.
3. **Open for retried HTTP admissions.** The first dispatch writes `reserved` in the store transaction, and manual close checks for that outcome in its own transaction. Closed Tickets reject fresh and replayed charges. A retry after HTTP 429 takes the existing-row path without putting the row back into an in-flight state. The tool then sends another HTTP request while the row still says `at_limit`. The owner can close the Ticket in that interval, and the receiver can admit the retry after capacity frees up. Make retried admissions visible to the close guard before sending and cover an active Ticket retry racing with close. The current test checks an initial reservation and charges after close. Origin tracking of already admitted Runs remains deferred to the Mesh phase, per the lead decision. See `crates/polyclave-store/src/hub.rs:493`, `crates/polyclave-store/src/remote_dispatch.rs:143`, `bins/polyclaved/src/hub_api/tools.rs:274`, `bins/polyclaved/src/hub_api/tools.rs:305`, and `crates/polyclave-store/tests/store.rs:69`.
4. **Disclosure fixed by inspection. The persistence regression is still missing.** The async failure branch now uses the same sanitized detail for the gate and the stored Hub notice. The sanitizer unit test checks a canary against the return value, and the store test checks persistence of safe text. Add an async failure case that supplies upstream canary text and checks both persisted records. See `bins/polyclaved/src/hub_api.rs:1748` and `crates/polyclave-hub/src/pr_gate.rs:2611`.

## Low

1. **Resolved.** The Hub and lead MCP schemas, lead validation and refusal text, triage, and store use `MAX_TICKET_RUNS`. The SQL constraint and total budget cap are unchanged. See `bins/polyclaved/src/hub_api/tools.rs:673`, `bins/polyclaved/src/lead_mcp_tools.rs:76`, `bins/polyclaved/src/lead_mcp_tools.rs:416`, and `crates/polyclave-store/src/hub.rs:515`.
2. **Test edits addressed. The authorization record still needs references.** The two sensitive-path tests retain their original inputs in the net diff, the gcloud case has its own test, and the neutral proto fixture addition is recorded. The PTY and shared isolation changes preserve the existing assertions. The record still lacks file references for the three item 9 entries and the PTY change, and should identify the three affected core tests individually. See `PLAN-ISSUES.md:1090`, `crates/polyclave-adapters/tests/worker.rs:1246`, `crates/polyclave-adapters/tests/worker.rs:2001`, and `crates/polyclave-core/tests/worker.rs:16`.
3. **Resolved for the added code.** The gcloud production path and dedicated fixture use one join per segment. The terminal changes are macOS-gated and the shared fake isolation is Unix-gated. See `crates/polyclave-adapters/src/claude.rs:264`, `crates/polyclave-adapters/tests/worker.rs:1246`, and `crates/polyclave-core/tests/worker.rs:16`.

## Nit

**Addressed in the test.** The HTTP regression now expects 200 for both `done` and `cancelled` and retains all three refusal-body assertions. The store suite asserts the resulting statuses. See `bins/polyclaved/src/hub_api/tests.rs:13` and `crates/polyclave-store/tests/store.rs:116`.

## Full-range cross-check

| Task item | Result |
| --- | --- |
| Profile switch and Ticket tool refusals | Requested status codes and reason text are wired. Ticket scope is still checked. |
| Ticket budget and lost-race notice | Shared limit reaches the tool entry points. The approval notice checks the returned status, and both store helpers document their terminal early return. |
| Manual close | Owner check, Ticket change publication, supported transitions, and dispatch and extension refusals are present. Retried remote admission remains open as described above. |
| PR Gate failure detail | Additive schema and rebuild preserve the field. The Rust DTO and generated TypeScript agree. Failure writers use safe descriptions, and reset clears the detail. |
| CLI discovery | Shared resolver and qualified dsh IDs are in place. The vendor dump shape and the HTTP discovery-to-selection path still need evidence. |
| Seatbelt and test debt | Dedicated gcloud coverage, another-session PTY controls, shared fake isolation, SCM host-only count, gate defaults, missing Run refusal, and the exactly-once completion sink assertion are present. |

## Verification

- Passed `git diff --check 55a017c..HEAD`, Rust format check, all 43 store integration tests, all three model-discovery unit tests, the gate failure sanitizer unit test, and the generated protocol consistency test.
- The manual HTTP close test stopped during fixture setup with `boot identity unavailable`. The live dsh dump exited with a permission diagnostic. Native Windows CI, live vendor model selection, and the real Seatbelt PTY test remain unverified.
- The attempt checkout points to `d746179`. The named Dot branch was unavailable as a local ref, so the review used the exact Task 2 head supplied in the Attempt.
