# Follow-up · `mcode-reviewer-tools`: an mcode review_only Run cannot reach plugin or account tools

**Why (user, 2026-12-18: "Fix it now").** reviewer-mcp (main 7f9e5d6) made `PermissionPolicy::Reviewer` refuse non-host MCP and plugin calls in mcode. The live probe rd7cb0a5b (ticket t9fa64196) showed that this does not work:
- The Run called `mcp__mcode-browser__version` and `space_quota` once each. Polyclave refused neither (`denied_tools` empty, no correction).
- The mcode runtime log has no `ptc child permission` entry for either call, so mcode never asked the ACP client.
- Both calls reached their tools. They did nothing only because no Chrome extension is linked for the isolated home and the `space` skill was not loaded.
- In mcode 0.8.8 (`~/.minimax-code/releases/0.8.8/lib/node_modules/@minimax-ai/code`), tools run inside `run_code` (PTC). mcode decides on its own which calls need approval. A call it treats as safe is never sent to `session/request_permission`, so a client-side refusal cannot be relied on.

The live probe r2d2c6214 showed what an mcode reviewer can reach today:
- the `mcode-browser` plugin (26 tools, drives the user's real Chrome);
- the built-in `website_deploy` (publishes a site);
- the deferred `space_*` tools (the user's MiniMax cloud storage, including `space_delete` and `space_upload`).

All three must be unreachable in a review_only Run. The Polyclave `host` server and the read, shell and fetch built-ins stay. The `hindsight` allowlist from reviewer-mcp does not apply here, because mcode does not load the user's hindsight.

**Starting point.** main `0025fc2` or later.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` / medium. Review `dsh` / `deepseek-official/deepseek-flash` / max / `review_only`. Branch `lead/mcode-reviewer-tools` from the latest main. Gemini co-author line on Gemini commits. No real vendor in tests. Never run real codex. Never call RunPod.

### Task 1 · Turn the tools off by mcode's own mechanism, or refuse mcode as a reviewer

Commit: `fix(adapters): keep plugin and account tools out of mcode review_only Runs`

1. **Find the mechanism in the installed mcode sources, and cite file and line in the report.** Leads the merge reviewer found (unverified):
   - `mcode acp --help` lists `--no-ptc` ("call tools directly instead of through run_code … config.yaml is unchanged"). Check whether direct calls then reach ACP `session/request_permission` for MCP and plugin tools. Even if they do, mcode may auto-approve calls it considers safe, so this alone is not enough.
   - mcode keeps plugin state per session. The bundle's plugin host has `inspect({sessionId})` returning `disabledPlugins`, and the CLI has `mcode plugin disable <plugin>[@<marketplace>]`. Find whether a session can be started with plugins disabled (ACP `session/new` params, `_meta`, a config key or an env var) without changing the shared `isolated-homes/mcode` data directory that Workers also use.
   - Built-in tools are registered only when their adapter exists: `e.websiteDeployAdapter&&t.push(...)` and `e.space&&t.push(...)` in the chunks. Find the config key, feature flag or env var that leaves those adapters out, for example `websiteDeploy`.
   - mcode has permission modes (Ask, Auto, Full access) and the `--permission` flag on `exec`. Check whether ACP sessions can be put in a mode where every MCP, plugin and account tool call asks the client.
2. **Implement the strongest mechanism that is verified in the sources:**
   - Prefer one that removes the tools from the session: plugins off, `website_deploy` and `space` adapters off.
   - Apply it to reviewer sessions only. Worker launches stay byte-identical.
   - Do not write to the shared `isolated-homes/mcode` data directory in a way that changes Workers.
   - Never copy or move auth bytes. A separate reviewer data directory that needs its own sign-in is acceptable only if the user signs it in once with `MINIMAX_DATA_DIR=<dir> mcode login`; the adapter refuses with that message when it is not signed in (see `is_mcode_signed_in`).
   - Keep the reviewer-mcp `PermissionPolicy::Reviewer` refusal as a second layer.
3. **If no mechanism can be verified in the sources, fail closed.** `mcode_acp_reviewer` returns an error that names this job. Every place that picks a reviewer vendor (dispatch validation, roster, gate pipeline) must treat mcode as not eligible for review_only, with a test. mcode Workers stay unchanged.
4. **Tests:**
   - The reviewer command or session parameters carry the chosen switches, and the Worker's do not (compare against main).
   - If the session is created through the ACP bridge, the bridge's `session/new` for the reviewer carries them.
   - In fail-closed mode, the review_only dispatch of an mcode Run is refused before any process starts.
   - Each new assertion fails on main `0025fc2`.

### Task 2 · Docs and handoff

Commit: `docs: mcode reviewer tool isolation`

- Update the `mcode_acp_reviewer` doc comment and the HANDOFF open follow-up, replacing the reviewer-mcp claim that mcode refuses plugin calls by policy.
- Record which mechanism was chosen and what remains unverified.

## Acceptance through the real path (after merge, merge reviewer, with the user's OK)

Restart the daemon on the merged main. Repeat the probes with one mcode review_only Run:
- It lists its tools: no `mcode-browser`, `website_deploy` or `space_*`.
- It tries only `mcp__mcode-browser__version` and `space_quota`, which are harmless. Each must be absent or refused.
- Check the mcode runtime log and Polyclave's `denied_tools`, not only the report.

In fail-closed mode, the check is instead that dispatching an mcode review_only Run is refused.
