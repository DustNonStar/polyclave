# M00 · `m00-mcode-perm`: apply Polyclave's permission policy to mcode, and parse its PR Gate reply

**Why (merge reviewer, 2026-12-16; user: "Send to the lead").** The m00-mcode-hub Task 3 real check found two defects. Evidence is in `HANDOFF.md` under "m00-mcode-hub Task 3 real check" (41ea78c).

1. `mcode acp` 0.8.8 has a session config option `permissionMode` with values `default`, `auto`, `bypassPermissions`. It starts as **`auto`**. In that mode mcode approves its own tools (`bash`, `read`, `glob`, MCP tools) and never sends `session/request_permission`. The runtime log of the real Hub turns and of the PR Gate review shows every tool decided `auto allow` by mcode core, and zero permission requests. So `PermissionPolicy` (Worker, HostToolsOnly, Reviewer, DenyAll) is never consulted for mcode in any role. Hub, Worker and Reviewer still run under Seatbelt. The PR Gate one-shot (`run_acp_one_shot` in `bins/polyclaved/src/hub_api.rs`) has no sandbox, so an mcode PR Gate reviewer runs shell commands as the user.
2. The bridge returns all agent text of the turn joined together: narration before tool calls, then the final JSON. `parse_review_outcome` (`hub_api.rs`) needs the whole reply to be JSON. A sound mcode review (`revise`, gate g76459b2b) therefore failed to parse twice, and the gate escalated with no review row and no status detail.

The existing tests passed because the fake mcode sends `session/request_permission` for every tool, which the real one in `auto` mode never does.

Probe of the real CLI (initialize and session/new only, no model call): `session/new` returns `configOptions` with ids `permissionMode` (current `auto`), `model` (current `minimax/MiniMax-M3.1-Flash`; `minimax/MiniMax-M4` is offered), `thinkingEffort`, `contextWindow`. Modes are `default` and `plan`; they are not the permission switch.

## Tasks

New Ticket, budget 4 Runs (two Workers, one review, one fix). Workers `agy` / `gemini-4-hydrogen-medium`; review `claude` / `claude-sonnet-5-5` (`medium`, `review_only`). **Change (user, 2026-12-16 ~01:08 UTC):** from now on Workers are `mcode` / `MiniMax-M4`, reasoning effort `max`, and reviews are `agy` / `gemini-4-hydrogen-medium` (`review_only`). Runs already dispatched keep their models. In this job the Workers so far are agy, so its review stays `claude` / `claude-sonnet-5-5` to keep the reviewer's vendor different from the authors'; any fix Run uses mcode M4 max. Branch `lead/m00-mcode-perm` from the latest `main`. Every commit carries its AI co-author trailer.

### Task 1 · set mcode's permission mode and fail closed

Commit: `fix(adapters): put mcode in default permission mode so Polyclave decides every tool`

Allowed paths: `crates/polyclave-adapters/src/acp.rs`, `crates/polyclave-adapters/src/mcode.rs`, `crates/polyclave-adapters/tests/acp_bridge.rs`, `crates/polyclave-adapters/tests/worker.rs`, the fake mcode scripts those tests use, `crates/polyclave-hub/src/cli_provider.rs` (tests only), `HANDOFF.md`.

1. For `AcpAgent::Mcode`, right after `session/new` and after `session/load` / resume, call `session/set_config_option` with `configId` `permissionMode` and value `default`, before any `session/prompt`. Read the option from the session's `configOptions` when present.
2. Fail closed: if the option is missing, the call errors, or the returned current value is not `default`, stop the turn with an error that names mcode's permission mode. Never send a prompt in `auto` or `bypassPermissions`.
3. Other agents are unchanged.
4. Make the fake mcode behave like the real one: unless `permissionMode` was set to `default`, it runs its tool itself without asking (for example, writes a marker file or reports a tool call with no permission request). With `default` set, it sends `session/request_permission` as it does now.

**Acceptance through the real path.**
- A bridge test on the fake mcode (`/bin/sh` wrapper that `exec`s a differently named script, with a long-lived helper child) shows the tool goes through `session/request_permission`, and `DenyAll` / `HostToolsOnly` refuse a non-host tool. Removing step 1 makes it fail, because the fake runs the tool without asking.
- A test shows a fake that rejects the option, or reports `auto` afterwards, gets no `session/prompt` and the turn fails.
- The existing mcode Worker supervisor test still edits files in its worktree under `PermissionPolicy::Worker`.

### Task 2 · parse the final review JSON and record why a review failed

Commit: `fix(hub): take the final JSON of a one-shot review and record parse failures`

Allowed paths: `bins/polyclaved/src/hub_api.rs`, the hub_api test modules, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/council.rs` (only to share an extractor), `HANDOFF.md`.

1. `parse_review_outcome` accepts a reply with text before the JSON: it uses the last top-level JSON object (or fenced `json` block) that has a `verdict` field. A reply with no such object still fails.
2. When a reviewer's reply cannot be parsed after its retry, the gate's `status_detail` says so and names the reviewer vendor and model, instead of escalating with no detail.
3. Check whether council seats parse mcode proposals the same strict way (`extract_json_candidate`); if they do, apply the same rule there.

**Acceptance.** A hub_api test runs a one-shot mcode review on the fake mcode whose turn emits narration, then a tool call, then the JSON, and the gate stores the review with its verdict. A test with no JSON object sets `status_detail` and stores no review. Both fail without the change.

### Not in this job

A Seatbelt sandbox for the one-shot reviewers (agy and mcode). With Task 1 the reviewer can no longer run tools without asking, and `DenyAll` refuses them. Note it as a follow-up in `HANDOFF.md`.

### Task 3 · real check (merge reviewer, host)

After the merge: rebuild and restart the daemon, then repeat one real mcode Hub turn and one real mcode PR Gate review on MiniMax-M4. The mcode runtime log must show `permissionMode` `default` and every tool going through a permission request, and the review must be stored. Record the result in `HANDOFF.md` and spec 31.
