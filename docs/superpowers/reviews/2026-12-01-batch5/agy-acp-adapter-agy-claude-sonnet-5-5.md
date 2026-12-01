# Review: agy ACP adapter (211440a..10951d0)

**Verdict: approve with nits** (two medium findings worth fixing before relying on `session/load`; no blocker found).

Reviewed by reading the combined diff only; I could not run cargo or agy.

## Findings

### M1 (medium): `session/load` history replay is printed as new Worker output
`crates/polyclave-adapters/src/acp.rs` `Session::call` (the `session/update` arm) and `drive` (the `session/load` call). In ACP, `session/load` makes the agent replay the whole conversation as `session/update` notifications before it answers. `call` translates every `agent_message_chunk` / `agent_thought_chunk` while waiting for the load response, so a resumed turn re-emits old assistant text and thoughts as fresh `TextDelta` / `ReasoningDelta` events. These would be stored and shown as part of the current turn. Fix: suppress translation while `session/load` is in flight (a `quiet` flag on `call`). The tests do not cover this: the fake agy answers `session/load` with an error and sends no replay.

### M2 (medium): the global-MCP isolation rests on `--gemini-dir` alone, and nothing tests it
`crates/polyclave-adapters/src/agy.rs` `agy_acp_worker`. The print-mode worker also set `GEMINI_HOME` and `AGY_HOME` to the isolated home. The ACP worker drops both and keeps the real `HOME` from `base_environment()`. If agy 1.5 reads MCP configuration from `~/.gemini/...`, `~/.agy`, or a workspace-level file in the Attempt worktree (repo-controlled content), those servers could still load. The live run showed the host server working. It did not show that the user's servers stay out. Suggestions:
- Keep setting `GEMINI_HOME` and `AGY_HOME` as belt and braces, or state in a comment why `--gemini-dir` is enough.
- Add a test that `agy_acp_worker` yields the expected env and args and writes no `mcp_config.json`. Nothing in the diff tests this function.
- The `remove_file` of a stale `mcp_config.json` is best-effort and its error is ignored, which is acceptable.

### L1 (low): `permission_answer` falls back to `allow_always`
`acp.rs` `permission_answer`. The doc and the task say "allow once", but when no `allow_once` option exists the bridge picks `allow_always`, which agy may persist in the isolated home (shared across Runs) and which widens trust later. Prefer cancelling or rejecting. Also no test covers the `allow_always` branch.

### L2 (low): the bearer token is handed to agy and may be persisted by it
The token must reach agy in `session/new` / `session/load` params. Argv, bridge stdout and the agy child's env are clean: `env_remove("POLYCLAVE_MCP_TOKEN")` is applied, and the bridge args carry no token (tested). The remaining exposure is agy persisting session or MCP state under the isolated home, and agy's stderr, which is `Stdio::inherit()` into the Worker log. The runner's `secrets` redaction covers the token there, and the token is per-turn and revoked, so the risk is small. Error strings from agy (`format!("{method}: {text}")`) are copied into the `result` line. The runner redacts them, but the bridge itself does no scrubbing. A cheap hardening is to replace `token` in `text` before emitting.
`run_bridge` tests assert `!out.contains("turn-key")` only for the missing-binary path. Add the same assertion to the success test, and make the fake agy's error echo the token.

### L3 (low): no timeout, and no process-tree cleanup when agy exits on its own
`call` blocks on `recv()`. A closed stdout correctly ends the wait (the reader thread drops `tx`, so `recv` errors with "agy acp exited"), and a dead child does not hang the bridge. An agy that stays alive but silent blocks until the supervisor cancels. That matches the other Workers, and the Worker turn timeout should apply, but please confirm one exists. `drive` kills only the direct agy child (`child.kill()`). Grandchildren (stdio MCP servers, sandboxed tools) are reaped only by the supervisor's process-group kill. On a cancel that is fine: the bridge and agy share the group, so both die. On normal completion any leftover grandchild lives until the supervisor tears the group down; please confirm the supervisor does so at exit. The reader thread is detached, which is harmless. No test covers a dead child or a cancel, so those claims are by reading only.

### L4 (low): prompt stdin handling
`agy_acp_bridge_main` reads stdin to EOF, so it depends on the supervisor closing stdin after `go(prompt)`. The old print-mode path sent an empty stdin. `runner.rs` now sends the prompt for every vendor, including dsh and agy. This is consistent with the other Workers and works in the live run.

### L5 (low): `session/set_model` failure fails the turn
`drive` uses `?` after `session/set_model`. A model id agy rejects aborts the Run with `session/set_model: ...`. That is arguably right (fail loudly, not run on the wrong model). The fallback for `session/load` is fine, since it only loses thread continuity. A load failure after a transport death still surfaces correctly: `session/new` then errors on a closed pipe.

### N1 (nit): agent requests
Any agent request that is not `session/request_permission` is answered with JSON-RPC `-32601` (`acp.rs`, `call`). This is correct and keeps `fs/*` and `terminal/*` out. The `initialize` call advertises empty `clientCapabilities`, which is consistent with that. No test sends such a request; add one to the fake agy. Responses with a non-matching id and malformed lines are silently skipped, which is fine. A string-typed `id` in the agent's own requests is echoed back unchanged, which is correct.

### N2 (nit): dead code and docs
`agy_worker` and `agy_args` (print mode) remain exported but are no longer used by the runner. Either delete them or mark them as legacy, because they still write a token-bearing `mcp_config.json`. The `step_update` arm in `parse_agy` is correct and tested for `agent_response`. Only `text_delta` is read, so a DONE step with only a final `text` field would be dropped; the test fixture does not include one.

## Checks asked for

| Check | Result |
|---|---|
| Token not in argv, logs, stdout, agy env | Holds by reading. The token is in the bridge's env, the child env is scrubbed, and bridge args are tested. Stdout redaction is not tested on the success path (L2). |
| Only host MCP offered | `host_mcp_servers` gives exactly one entry, tested. User globals are excluded only via `--gemini-dir`, which is untested (M2). |
| `session/load` fallback | Safe: any load error leads to `session/new`. Replay leak (M1). |
| Non-permission agent requests refused | Yes, `-32601`. Untested. |
| Dead child or stdout closed | Cannot hang forever. Silent-but-alive agy waits for cancel. |
| Cancel kills both | Relies on the supervisor process group (bridge and agy share it). Not tested here. |
| Allow-once for every permission | See below. |
| Host staging scope check and Run-Id trailer | `uses_host_staging` now includes Agy in `runner.rs`, `runs.rs` and the `active` SQL in `mcp.rs`, so Agy shares the Codex and Claude path (scope check, trailer). The new core test proves only that `tools/list` has `commit_and_stage` for agy and not for dsh. It does not exercise a commit. |
| dsh unchanged | Yes: still excluded from host staging and still uses push delivery. |
| Windows | The bridge uses only std. The e2e tests are `#[cfg(unix)]`. The non-unix test imports are fine. |

## Is allow-once-everything acceptable?
Broadly yes, with caveats. Claude runs with `bypassPermissions` inside a Seatbelt sandbox, and Codex runs `workspace-write`. In all three the sandbox is the real boundary and in-session approval prompts are not. agy with `--sandbox` in an Attempt worktree, with `--add-dir` for the staging roots, is comparable only if agy's `--sandbox` really confines file writes and network access like Seatbelt does. That is not demonstrated here, and the bridge cannot inspect what is being approved (no tool-name or path filter). Two cheap mitigations:
- Reject permission requests whose `toolCall` is clearly outside the worktree, if the payload carries paths.
- Document that agy's sandbox is agy's own and weaker than the host's external Seatbelt. The `ClaudeIsolation` check has no counterpart for agy.

## Tests
`acp_bridge.rs` covers argument round-trip, host MCP shape, update translation, permission choice, `step_update` parsing, and a fake-agy e2e (load failure leading to new, set_model, prompt, permission allow, no token in env). Missing: replay during load (M1), non-permission request refusal, dead child, cancel, allow_always fallback, token absent from stdout on success, and the `agy_acp_worker` command shape.
