# Batch 6A Task A review

Verdict: **REVISE**

Reviewed `ea0dda8..f546b327` against Task A and its hard rules.

## High

1. **The permission boundary uses unverified, ambiguous identity signals.** `crates/polyclave-adapters/src/acp.rs:173` accepts the first recognized metadata field and ignores conflicting later fields; `:204` accepts a display title prefix even when `kind` is absent. A request with `_meta.mcpServer = "host"` and `serverName = "other"`, or a built-in request with no kind and a host-looking title, is allowed despite ambiguous identity. The fixtures at `crates/polyclave-adapters/tests/acp_bridge.rs:446` invent these shapes; `PLAN-ISSUES.md:6` says the required real probe was not performed. Task A requires the real host-tool payload pinned in the fixture and fail-closed behavior if it cannot identify the server. Obtain and pin that evidence, accept only verified unambiguous identity, and test conflicting and missing-kind payloads.

2. **Agy can echo the bearer token to bridge stdout.** `crates/polyclave-adapters/src/acp.rs:317` forwards agent text and thought updates without token filtering; only error messages are redacted at `:482`. A child echoing the `session/new` or `session/load` header in an update puts the token on bridge stdout, violating the hard rule. The Hub's later filter does not protect bridge stdout itself. Redact all bridge output, including chunked echoes, and test a fake agent emitting the token.

## Medium

1. **A stalled agy reviewer cannot be cancelled or cleaned up.** `bins/polyclaved/src/hub_api.rs:279` runs the bridge in `spawn_blocking`; `crates/polyclave-adapters/src/acp.rs:294` waits indefinitely for a line, and child kill/wait at `:446` is reached only after the call returns. Dropping the review future does not stop a running blocking task. A hung agent can retain the process and gate worktree indefinitely. Add bounded waiting and cancellation-aware cleanup, and test a nonresponding fake process.

2. **Failed resume can silently lose conversation context.** `crates/polyclave-adapters/src/acp.rs:407` converts every `session/load` error into a fresh `session/new`, including transient, authentication, and protocol errors. `crates/polyclave-hub/src/cli_provider.rs:513` already formatted the prompt as a resumed conversation, so the fresh session may receive only the latest turn and answer without prior context. Propagate failures or explicitly retry with full history after a classified missing-session error; test both cases.

## Low

None.

## Nits

None.

## Coverage and verification

Static inspection confirms optional MCP builds an empty array, non-permission requests receive `-32601`, agy is launched without `--agent` and with the token removed from its environment, and the new Hub/reviewer paths select the intended policies and isolated homes. Print-mode worker helpers were removed, DONE text parsing was added, and test changes are recorded in `PLAN-ISSUES.md`. The fake fixtures exercise assumed permission shapes; they do not establish real agy behavior, isolation, or token persistence. I did not run real agy, native CI, or workspace tests during this review; Task D's live checks remain necessary. No code, test, or configuration files were changed.
