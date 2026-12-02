# Batch 6B Task 2 review

**Verdict: REVISE**

Reviewed the six commits in `55a017c..938f646` against the Batch 6B work list and lessons 34–35.

## High

1. **The branch fails the privacy gate.** The new `failure_detail_never_exposes_untrusted_error_text` fixture contains a Linux home-path literal that the scanner rejects. `scripts/privacy-scan.sh 55a017c` exited 1 for that added line and separately flagged the six commits' identity metadata. The metadata matches a known Worker issue documented in `PLAN-ISSUES.md:1074`. Use a neutral canary for the redaction assertion and have the lead verify the final integration range with the privacy scan. `crates/polyclave-hub/src/pr_gate.rs:2614`, `scripts/privacy-scan.sh:10`.

## Medium

1. **Profile discovery can report only `default` for a CLI the Hub can launch.** Discovery uses the daemon's inherited `PATH` through `Command::new(binary)`. The Hub launcher resolves CLIs using `resolve_cli_binary`, which also searches standard fallback locations. A daemon with a short `PATH` can therefore run a vendor but reject its real models on both profile endpoints. Use the shared resolver and test discovery through both routes with fixture CLIs. `bins/polyclaved/src/hub_api/http.rs:764`, `crates/polyclave-hub/src/cli_provider.rs:534`, `crates/polyclave-os/src/path.rs:42`.
2. **Some dsh model IDs do not round-trip.** Discovery strips the `deepseek-official` prefix from the configured default, even though the adapter treats any slash as the provider/model delimiter. A configured default whose model ID itself contains a slash is advertised as a bare ID and accepted by the profile endpoint, then passed to dsh with the wrong provider. Emit one qualified spelling for configured entries, keeping `default` as the sentinel. The current fixture also hard-codes one indentation style. Cover the vendor dump's actual layout and verify that advertised names survive selection and overlay generation. `bins/polyclaved/src/hub_api/http.rs:702`, `bins/polyclaved/src/hub_api/http.rs:748`, `crates/polyclave-adapters/src/dsh.rs:38`.
3. **Manual close can overtake a remote dispatch.** Close checks only local `runs` rows. Remote dispatch reserves a slot on the origin Ticket, then sends the request after that transaction. The receiver creates its own Ticket and Run. The origin can close its Ticket after the reservation while the remote admission is in flight, and the receiver can still admit the Run after close succeeds. Cover outstanding remote admissions in the close guard and define how a remotely admitted Run is confirmed settled. `crates/polyclave-store/src/hub.rs:493`, `bins/polyclaved/src/hub_api/tools.rs:274`, `bins/polyclaved/src/hub_api/tools.rs:303`, `bins/polyclaved/src/hub_api/http.rs:1890`.
4. **The async failure notice still persists raw upstream error text.** The new gate field uses safe fixed descriptions, but the same failure branch still interpolates the original error into a stored Hub message. HTTP error display includes the upstream detail. Reuse the sanitized description in the notice and assert that a canary is absent from both records. This is an existing disclosure path in the failure branch modified by Task 2. `bins/polyclaved/src/hub_api.rs:1764`, `bins/polyclaved/src/hub_api.rs:1773`, `crates/polyclave-hub/src/lib.rs:32`.

## Low

1. **The Ticket limit still has multiple definitions.** The new constant drives triage and store validation. The Hub tool schema and lead MCP schema, validator, and refusal texts still hard-code 20. Share the constant across those entry points and preserve the SQL constraint and existing total budget cap. `crates/polyclave-store/src/lib.rs:30`, `bins/polyclaved/src/hub_api/tools.rs:673`, `bins/polyclaved/src/lead_mcp_tools.rs:78`, `bins/polyclaved/src/lead_mcp_tools.rs:421`.
2. **The existing-test record is incomplete.** The SCM host-message filter, gate defaults, and completion-sink changes match the named authorizations. Item 8 also identifies the PTY assertion and shared fake isolation. For gcloud it requests coverage in the adapter test file without naming either of the two existing tests that gained new inputs. The new standalone test already checks the generated denial. Obtain explicit authorization for those existing-test edits or keep the new coverage in dedicated tests. Record the authorized neutral `status_detail: None` addition in the existing proto round-trip test and add file references and old/new expectations to the detail entries. `PLAN-ISSUES.md:1090`, `crates/polyclave-adapters/tests/worker.rs:1120`, `crates/polyclave-adapters/tests/worker.rs:1204`, `crates/polyclave-proto/src/lib.rs:140`.
3. **Two new gcloud path constructions use a multi-segment join.** The sensitive-path generator passes `.config/gcloud` to one join and a test does the same with the credential fixture suffix. The affected code is macOS-gated today. Use one join per segment to follow lesson 34. The new terminal code and assertions are macOS-gated, and the shared fake isolation stays Unix-gated. `crates/polyclave-adapters/src/claude.rs:264`, `crates/polyclave-adapters/tests/worker.rs:1120`, `crates/polyclave-adapters/tests/worker.rs:2002`, `crates/polyclave-core/tests/worker.rs:16`.

## Nit

The HTTP close test covers `cancelled` success and the three required refusal bodies. Add a successful HTTP `done` assertion to complement the store-level `done` coverage. `bins/polyclaved/src/hub_api/tests.rs:13`, `crates/polyclave-store/tests/store.rs:69`.

## Task 2 coverage

| Item | Review result |
| --- | --- |
| 1. Profile refusals | The three HTTP status and message mappings match the plan. Model discovery affects the offered list as described above. |
| 2. Ticket tool | Missing fields, invalid initial status, and rejected updates return specific `Refused` messages. Scope checks remain in place. The new MCP test asserts `isError` and its text. |
| 3. Ticket limit | The store and triage share `MAX_TICKET_RUNS`. Tool-facing copies remain. |
| 4. Lost race | The human-approval notice is skipped when the guarded write returns a different status. Both store helpers document returning the terminal row unchanged. |
| 5. Manual close | Owner-only route, supported initial and target states, publication, refusal reasons, and local dispatch and extension guards are present. Outstanding remote admissions remain a gap. |
| 6. Gate detail | Additive nullable schema and rebuild copy the field through to the Rust DTO and generated TypeScript. The current failure writers persist fixed descriptions and transitions clear the field on reset and other non-failed states. The Hub notice has the privacy gap above. |
| 7. Discovery | Tab-separated agy IDs, leading `default`, and failure fallback have implementation coverage. dsh parsing and effective-list validation have isolated tests. Executable resolution, qualified dsh IDs, and route-level discovery need attention. |
| 8. Seatbelt and shared fake | gcloud joins the sensitive-read deny list. Another session's terminal loses the broad read allowance and has no write allowance without the matching PTY extension. The added probe tests read and write with unconfined controls. The three worker tests share one fake isolation implementation. |
| 9. Tests | The gate defaults, missing Run, Ticket MCP refusals, SCM host-event filter, and exactly-once sink assertions are present. The sink wait checks for the offer row on each wake. Test authorization and coverage gaps are listed above. |

## Verification

- Passed `git diff --check`, Rust formatting, workspace Clippy with warnings denied, all 42 store integration tests, all three model-discovery unit tests, the gate-detail redaction unit test, the gcloud profile-string test, and the generated protocol consistency test.
- The workspace test run reached macOS adapter tests and hit temporary-directory and nested Seatbelt permission errors. The daemon HTTP/MCP suite also hit unavailable boot identity and denied loopback operations during fixture setup.
- The installed dsh config-dump probe failed with a sandbox permission error. Native Windows CI, live vendor discovery, real PTY isolation, and UI checks remain unverified.
