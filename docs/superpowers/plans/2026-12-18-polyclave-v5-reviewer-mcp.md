# Follow-up · `reviewer-mcp`: a review_only Run sees only Polyclave's own MCP tools

**Why (user, 2026-12-18).** Probe Run r6b05f5ec (dsh, review_only) listed every tool it could call. Besides Polyclave's turn-scoped `polyclave` server (3 tools) it had:
- `runpod`: 149 tools, including `create-pod`, `delete-pod` and `create-endpoint`, carrying the user's RunPod credentials;
- `hindsight`: 8 tools, including memory writes.

The dsh adapter passes the user's `~/.dsh/profiles/headless/cordis.patch.yml` as the first `--patch`. That file inserts `@deepseek-ai/dsh-mcp-client` entries (`cc-switch-mcp-polyclave`, `-hindsight`, `-github`, `-runpod`). Polyclave's reviewer overlay only disables `cc-switch-mcp-polyclave`.

A reviewer must not reach tools that spend money, change external accounts or act as the user. **Amended by the user (2026-12-18):** `hindsight` (project memory) stays available to reviewers. Keep an allowlist of user MCP servers by `serverName`, for now exactly `["hindsight"]` as a named constant; a host setting can come later. The outer Seatbelt blocks worktree writes but not outbound HTTPS to those services. The user chose to block this for reviewers first.

What the merge reviewer saw for the other vendors (from code and the isolated homes, not yet probed live):
- **claude:** reviewer args use `--strict-mcp-config` with Polyclave's own `--mcp-config`, so the user's MCP servers should not load.
- **agy:** ACP `session/new` passes only Polyclave's host server. The isolated `config/mcp_config.json` is empty, and the adapter deletes a stale `mcp_config.json`.
- **mcode:** `isolated-homes/mcode/mcp-runtime-names.json` lists the host server and the official plugin `mcode-browser`. That plugin has 26 tools (`goto`, `click`, `type`, `fill_form`, `evaluate`, `attach_files`, …) and drives the user's real Chrome through the `mcode-browser` extension relay, with the user's signed-in sessions.
- **codex:** the isolated `config.toml` has no `mcp_servers`; the isolated home has a `plugins/` directory.

**Starting point.** main `8be938c` or later.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` / medium. Review `dsh` / `deepseek-official/deepseek-flash` / max / `review_only`. Branch `lead/reviewer-mcp` from the latest main. Gemini co-author line on Gemini commits. No real vendor in tests; never run real codex.

### Task 1 · dsh and mcode reviewers load no user MCP server

Commit: `fix(adapters): keep the user's MCP servers out of review_only Runs`

Allowed paths: `crates/polyclave-adapters/src/dsh.rs`, `crates/polyclave-adapters/src/mcode.rs`, `crates/polyclave-adapters/src/acp.rs`, `crates/polyclave-adapters/src/codex.rs`, `crates/polyclave-adapters/src/lib.rs`, `crates/polyclave-adapters/tests/**`, `crates/polyclave-core/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. **dsh.** For a review_only Run, the Polyclave overlay disables every MCP client entry that the user's headless patch (and the base profile, if it has any) adds, except Polyclave's own turn-scoped server and servers on the allowlist (`hindsight`).
   - Find the entries by parsing the YAML for items whose `name` is `@deepseek-ai/dsh-mcp-client`, including ones nested under `insert:`. Emit `- id: <id>\n  disabled: true` for each.
   - Check in the installed dsh sources (`cordis-plugin-include`, the patch and insert handling) that `disabled: true` works on an inserted entry and that a later patch can disable an entry an earlier patch inserted. Cite file and line in the report.
   - If the user's patch cannot be parsed, fail closed: refuse to start the reviewer with a clear error, and do not drop the user's patch silently, because it also carries model and login settings. Keep the Worker and Hub dsh paths unchanged.
2. **mcode.** For a review_only Run, keep plugin MCP servers off, including `mcode-browser`, using mcode's own configuration or flags; find the mechanism in the installed mcode docs, its settings schema or its `mcp-manage` skill. Polyclave's host server stays.
   - If mcode has no verified way to disable plugin servers per session, refuse plugin tool calls in `PermissionPolicy::Reviewer` instead. Tools whose names come from a non-host MCP server get `reject_once_or_cancel`. Record which one you used and why.
3. **codex.** Find out from codex's docs or source whether a plugin in the isolated `plugins/` directory can register MCP tools. If it can, keep plugins off for review_only Runs with a codex `-c` override; if not, write that down. Do not run real codex.
4. **claude and agy.** No change expected. Add or extend an adapter test that pins the current behavior: claude reviewer args include `--strict-mcp-config`, and agy reviewer `session/new` passes only the host server.
5. **Acceptance.**
   - A dsh adapter test with a fixture user headless patch that inserts three `dsh-mcp-client` entries (one nested under `insert:`): the reviewer overlay disables all three and does not disable Polyclave's own server or a fourth `hindsight` entry.
   - A test that an unparsable user patch refuses the reviewer launch.
   - A mcode test for the chosen mechanism (flag or config, or policy refusal of a non-host tool).
   - The tests for claude and agy.
   - Each new assertion about dsh and mcode must fail on main.

**Review.** One `review_only` Run by `dsh` / `deepseek-flash` / `max`, scoped from the base to `<head>`. It should run fmt, workspace clippy and the new tests itself, and list the tools in its own session in the report. That list is a live check of the fix only after the daemon runs the new code, so it does not count as proof. Check four things:
- No user MCP server reaches a reviewer on dsh or mcode.
- Polyclave's own server still works (`submit_result`).
- Worker and Hub launches are unchanged.
- No main test was weakened.

**Checks.** Host gate and CI on both OS as usual. After the merge and a daemon restart, with the user's OK, the merge reviewer repeats the tool-list probe on dsh and on mcode. Each may list only built-in tools and the `polyclave` or host server.
