# Follow-up · `dsh-all-roles-mcp`: no dsh Run, Hub or one-shot loads the user's paid or account MCP servers

**Why (user, 2026-12-18: "Remove it now").** The user found an A100 pod running on their RunPod account and shut it down. The merge reviewer searched the local records and found no RunPod tool call by any Polyclave Run, the lead's Hub session, or a Claude Code session on this machine. The searches covered dsh session logs from 2026-12-17, and the agy, mcode, codex and claude Run homes.

But the exposure is real. reviewer-mcp (main 7f9e5d6) removed the user's MCP servers only from dsh **review_only** Runs. Every other dsh launch still passes the user's `~/.dsh/profiles/headless/cordis.patch.yml` and so loads `runpod`, 149 tools with the user's credentials, including `create-pod` and `delete-pod`. It also loads `github`, which acts as the user on GitHub. The lead's own dsh Hub session (`hub-homes/dsh`, session 202900f8) has `runpod` in its tool context today.

The dsh launch paths that read the user patch:
- `crates/polyclave-adapters/src/dsh.rs`: `dsh_worker` / `dsh_worker_from`, and `render_dsh_patch_yaml*`;
- `crates/polyclave-hub/src/cli_provider.rs:191` and `:596`: the one-shot and council providers;
- `bins/polyclaved/src/hub_api.rs:749` and `:837`: Hub and manager turns;
- `bins/polyclaved/src/hub_api/http.rs:48`.

**Starting point.** main `86e7393` or later. This job touches the dsh, hub and polyclaved paths only. The running `mcode-reviewer-allowlist` job touches `mcode.rs`, so the two may run in parallel if the run cap allows; if both touch `HANDOFF.md`, merge in order.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` / medium. Review `dsh` / `deepseek-official/deepseek-flash` / max / `review_only`. Branch `lead/dsh-all-roles-mcp` from the latest main. Gemini co-author line on Gemini commits. No real vendor in tests. Never call RunPod or any user MCP tool.

### Task 1 · Apply the reviewer MCP filter to every dsh launch

Commit: `fix(adapters,hub): keep the user's MCP servers out of every dsh role`

- Reuse the reviewer-mcp machinery, `collect_dsh_mcp_client_ids` and its overlay, so that every dsh launch path disables every user MCP server not in `REVIEWER_ALLOWED_USER_MCP_SERVERS`. The paths are: Worker, Hub turn, manager turn, one-shot, council, and any other caller of `dsh_user_headless_patch`. The allowlist is `["hindsight"]` today. Rename the constant to `ALLOWED_USER_MCP_SERVERS`, keeping the user's decision note.
- Polyclave's own turn-scoped server stays, and the user's `cc-switch-mcp-polyclave` stays disabled.
- The same fail-closed rule applies: an unparsable user patch refuses the launch with `Error::DshProfileUnparsable`, for every role. The user's patch file itself is never changed.
- Everything else the user patch provides (model and provider definitions, `credentials`, reasoning effort) keeps working exactly as today.
- Tests:
  - For each launch path (Worker, Hub, manager, one-shot), a fixture user patch with `runpod`, `github` and `hindsight` entries under `insert:` yields an overlay that disables `runpod` and `github` and keeps `hindsight`.
  - An unparsable patch refuses each path.
  - Each new assertion fails on main `86e7393`.
  - Existing tests that pinned the old Worker or Hub overlay may change only with the test named and the reason given in the commit body (rule 4).

### Task 2 · Docs and handoff

Commit: `docs: dsh MCP filter for every role`

Update the doc comments and replace the HANDOFF open follow-up "dsh Worker and Hub Runs still load all MCP servers from the user's headless patch (runpod included)".

## Acceptance through the real path (after merge, merge reviewer)

Restart the daemon on the merged main. One dsh Worker Run lists its tools and calls nothing but `submit_result`. A new Hub turn on the lead's dsh session lists its tools the same way. Neither may show `runpod` or `github`; both keep `hindsight` and Polyclave's server. No RunPod tool is called.
