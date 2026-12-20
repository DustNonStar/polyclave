# m02-acp-phase · Bind ACP tool permission decisions to the active prompt

[D03](../specs/v5/03-tools.md). At 397b328 call_with uses the role policy during setup and replay too. Suppressing printed updates does not prevent authorization. Restrict permission responses to the active prompt without adding a model call. This covers ACP permission requests only. It cannot prove vendor tool inventories or prevent actions outside mediation.

## Dispatch

One Ticket from main containing this plan, four Runs. Only crates/polyclave-adapters/src/acp.rs and crates/polyclave-adapters/tests/acp_bridge.rs. Two chained agy / gemini-helium-high / high Workers, early check then continue. Send final SHA immediately for parallel host validation. Independent dsh / deepseek-official/deepseek-flash / max review_only on both tasks. One reserve. No substitutions. Follow AGENTS.md review cadence. Targeted locked tests, fmt and cumulative scan from job base per Task. No reviewer workspace suite. Optional probes bounded to 120s, defer unsafe-to-bound tests. Never call RunPod or GitHub MCP tools in any test, probe or check. Synthetic offline ACP peers only, no live vendors outside Runs, login or credential access, dependencies, service changes, pushes, merge or polling. Stop only your own test processes.

## Task 1 · Phase

Commit: fix(adapters): refuse ACP tool permissions before the active prompt

In the actual bridge request loop forbid approvals during initialize, new, load and model, mode or effort setup. Bind eligibility to the outstanding method, never print_updates. Preserve DenyAll cancellation, otherwise prefer an unambiguous one-time rejection when available and cancel if no safe rejection exists. No persistent decisions, replay contamination, extra prompts or new model calls. Preserve ordinary prompt permissions and refusal behavior. Show baseline red and green via production bridge and scripted fake peer on fresh and loaded sessions, including a request that would ordinarily be allowed. Exercise valid prompt continuation.

## Task 2 · Session identity

Commit: fix(adapters): reject conflicting ACP permission session identities

Validate the active session before prompting. During a prompt, if params.sessionId is present require an exact nonempty matching string. Reject explicit null, blank, wrong-type and foreign IDs without reflecting raw identifiers. Retain existing compatibility for omitted IDs on a dedicated single-session pipe. Reject malformed session creation IDs and conflicting explicit load identities before delivering task text. Preserve actual missing-session fallback rules and strict resume. Use fake bridge tests covering valid, omitted, conflicting and malformed identities, including a correct call after one rejection. Preserve current role-level safeguards, cancellation, redaction and cleanup. Reuse existing fixtures and keep additions focused. Name changed main tests and reasons in commit body, no weakened assertions.

Return a concise fenced HANDOFF block headed "## m02-acp-phase — ACP permission phase and session checks" with full SHA, base, Run IDs, red/green evidence, limitations and cleanup, and ready for merge review: lead/m02-acp-phase @ <sha>.
