# Polyclave v5 — agy-loopback: agy does not need outbound loopback either

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** close the `PLAN-ISSUES.md` item "agy's language server opens an ephemeral loopback port that cannot be pinned". `agy` was the one vendor left with `(remote tcp "localhost:*")`, so its Worker could reach every local service — including an unsandboxed app's inspector socket. It does not need it.

**Evidence** (agy 1.5.25, checked twice, once by Gemini and once by the merge reviewer): the old `listen tcp 127.0.0.1:0: bind: operation not permitted` was a **bind** denial, and bind plus inbound on `localhost:*` are already allowed for every vendor. `agy acp` runs the language server in the same pid, listens on two random loopback ports and **never connects to them**; with all outbound loopback denied, `initialize`, `session/new` and a real prompt still worked (`PONG`, `stopReason: end_turn`), `lsof` showed two LISTEN sockets, one outbound `:443` and zero loopback ESTABLISHED. The port cannot be pinned (no flag or variable works, agy has no dyld entitlement, and Seatbelt checks `bind(port 0)` before a port exists) — and it does not need to be.

## Global Constraints

- One commit per Task. No new dependency.
- Do not touch bind or inbound rules; only the outbound loopback rule changes.
- Never write a local user path, token or secret into the repository.

## Task 1: agy gets the same outbound rule as everyone else

- [ ] **Step 1: change the failing test first.** `crates/polyclave-adapters/tests/worker.rs` asserts agy's profile contains `(remote tcp "localhost:*")`. That assertion is **authorized to change by this Task**: it must now assert agy has **no** `localhost:*` outbound rule, and that its outbound loopback is the MCP port plus the dev window, like the other three.
- [ ] **Step 2:** in `profile_for_vendor` (`crates/polyclave-adapters/src/claude.rs`), drop the `Vendor::Agy` branch that pushes `(remote tcp "localhost:*")`. Keep `network-bind` and `network-inbound` on `localhost:*` for every vendor.
- [ ] **Step 3: automated sandbox test.** Under the rendered **agy** profile, a child may listen on a random loopback port, but a connect to a listener started **outside** it, on a port that is not allowed, is `EPERM`; a connect to its own dev-window port works.
- [ ] **Step 4:** close the `PLAN-ISSUES.md` item with this evidence, and correct spec decision 19's note (it says agy may keep `localhost:*`; it no longer needs to).
- [ ] **Step 5:** add one line to the docs: **re-run the agy smoke check after each major agy upgrade**, in case a future agy starts using loopback between processes.
- [ ] **Step 6:** commit `feat(adapters): agy does not need outbound loopback either`.

## Hand acceptance (the lead, recorded in `HANDOFF.md`)

One real agy Worker Run through `polyclaved __agy-acp-bridge`, covering all four:

1. a host MCP call (`commit_and_stage`);
2. a built-in file edit;
3. a shell command in the worktree (`cargo test` or a small script);
4. from inside the Worker, a connect to a loopback port outside the allowed set — must fail with `EPERM`.

If the Worker cannot do (4) itself, the lead runs the same connect from a `sandbox-exec` shell with the Worker's rendered profile and records both results.
