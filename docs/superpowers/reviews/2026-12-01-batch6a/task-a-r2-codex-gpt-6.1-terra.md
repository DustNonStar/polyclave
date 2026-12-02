# Batch 6A Task A — round 2 review

Verdict: **REVISE**

Reviewed `e29cfcb` against the round-1 review and Task A.

## High

None.

## Medium

1. **Non-missing resume failures can still be classified as missing sessions.** `crates/polyclave-adapters/src/acp.rs:514-533` searches the entire message and serialized error data for substrings and returns true regardless of the RPC code or whether the phrase is the actual error. For example, an authentication error `-32001` with `data: {"diagnostic": "previous attempt: unknown session"}` is classified as missing; the Hub then replaces the turn and retries on a fresh session (`crates/polyclave-hub/src/cli_provider.rs:303-312`) instead of propagating the auth failure. A transient or protocol error can take the same path. The new tests use messages without these phrases and do not exercise conflicting codes or diagnostic data. Classify only an unambiguous missing-session error, with tests showing auth, transient and protocol errors containing misleading missing-session text do not retry.

2. **Reviewer cancellation only kills the immediate agy process.** `crates/polyclave-adapters/src/acp.rs:375-380,401-409,757-774` starts an ordinary child and kills/waits only that child. If agy starts a subprocess, timeout or cancellation can leave it running in the review worktree, including a process holding inherited pipes; the reader/writer threads are not joined. The fake at `crates/polyclave-adapters/tests/acp_bridge.rs:1108` checks only the direct child's PID, so it does not establish process-tree cleanup. Run the reviewer bridge in a managed process group/job and test a nonresponding agent with a surviving descendant, including cancellation and timeout cleanup.

## Low

None.

## Nits

None.

## Coverage and verification

The permission checks now require `kind == "other"`, reject conflicting recognized server and tool identities, and do not authorize a host-looking title alone. The bridge redacts token echoes in emitted events, including split text and thought chunks, and tests these cases. The direct stalled child is killed and reaped on the tested timeout and cancellation paths. Strict Hub resume rebuilds full history for the tested missing-session response; the classification limitation above remains. Real agy permission payloads and live sandbox behavior remain unverified and are scheduled for Task D on the user host.

On `e29cfcb`, `cargo test --locked -p polyclave-adapters --test acp_bridge` passed (17 tests), and `cargo test --locked -p polyclave-hub agy_hub_` passed (3 tests). Native CI, the full workspace gates, and real agy were not run in this review. No code, test, or configuration files were changed.
