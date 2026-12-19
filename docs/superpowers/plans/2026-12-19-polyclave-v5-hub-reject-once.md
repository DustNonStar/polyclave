# hub-reject-once · Keep the Hub turn after a refused ACP call

The Hub CLI provider selects HostToolsOnly for ACP. The adapter currently cancels the entire turn when a non-host call is refused even if the agent offers a one-call refusal. Preserve the existing authorization boundary and let the same prompt continue. Do not expand the tool list or start M02 here.

## Delivery

Four Runs total across the original and replacement Tickets. The first Run r4a268745 stopped before edits because the original immutable mandate omitted two dependent tests. Close t9d3d5af2 cancelled, retain its history and create one replacement Ticket limited to three Runs from the main commit containing this amendment. Two successive agy / gemini-helium-high / high Workers, then dsh / deepseek-official/deepseek-flash / max review_only on the entire final diff, no reserve remains. Report blockers before any additional Run. No substitution. Each task branches from the preceding result, initially the main commit containing this plan. Lead reports early check after Task 1 and continues. Supply final base, SHAs, Run IDs, evidence and fenced HANDOFF report for lead/hub-reject-once. Never call RunPod or GitHub MCP tools in any test, probe or check. Only synthetic offline fixtures under the repository's hand-check rules. No credential access, live vendor checks, daemon changes, new dependencies, push, merge or changes outside the named paths. Stop only processes you started. Follow AGENTS.md test and attribution rules.

## Task 1 · Select a one-call refusal

Commit: fix(adapters): reject a denied Hub ACP call without cancelling its turn

Allowed: crates/polyclave-adapters/src/acp.rs, crates/polyclave-adapters/tests/acp_bridge.rs, crates/polyclave-adapters/tests/fixtures/mcode/mcode-acp-runtime.py and bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs.

Keep the shared fake mcode child. In its hub-mode response to request 911 and in both Rust tests that observe it (mcode_acp_bridge_sets_default_permission_mode_so_deny_all_and_host_tools_only_refuse_non_host_tools and mcode_hub_turn_through_supervisor_enforces_mcp_permissions_resume_and_cancel_reaps_group), require selected with exactly deny-other instead of cancelled. Keep request 910 and every other policy, resume and process cleanup assertion intact. Limit the fixture and daemon test edits to this outcome and its comments. Include the supervisor test in focused checks and independent review. Scope invalid or blank rejection-ID handling to the Hub denial path.

Keep the verified host allow_once path unchanged. For refused HostToolsOnly requests select the offered reject_once option by its actual ID. Reuse the existing helper when applicable. If absent or unusable, cancel. Never choose a persistent or allow option for a refusal. Keep DenyAll, missing MCP URL downgrade, Reviewer, Worker, explicit cancellation and host identity checks unchanged.

Prove the old outcome fails first. Update only affected HostToolsOnly expectations and misleading comments in the permission policy, captured agy, bridge and reviewer allowlist tests. Name every changed existing test and explain the contract change in the commit body. Require the exact selected reject ID where offered, keep exact cancellation without a usable reject option, keep every impersonation and denial case. Include reordered choices, malformed or missing ID, reject_always alone, legitimate host and non-host calls. No weakening to accept either result.

## Task 2 · Prove continuation through the production bridge

Commit: test(adapters): prove Hub ACP continues to a host call after refusal

Allowed: crates/polyclave-adapters/tests/acp_bridge.rs only.

Add a regression through run_acp_bridge with HostToolsOnly and configured synthetic host MCP. Use an offline fake ACP child like the reviewer continuation fixture. Have it request a forbidden operation, require the actual reject_once ID, then request a verified host tool and require allow_once before returning a unique end_turn reply within the original prompt. Assert no forbidden effect, no second prompt or restart, and that the reply reaches the caller. Make cancellation end the fake turn without that reply. Keep no-MCP and DenyAll controls. No sleeps, real services or vendor invocations.

## Checks

Run cargo fmt --all -- --check, cargo test --locked -p polyclave-adapters --test acp_bridge and locked workspace Clippy and tests per AGENTS.md. Separate sandbox limitations. Reviewer verifies both callers in cli_provider.rs, unchanged role boundaries, each changed assertion, actual failure before the fix and continuation after it. Host gate and exact-head macOS and Windows CI by Astra. No UI changes.
