# Follow-up · `mcode-reviewer-allowlist`: the mcode reviewer's tool allowlist takes effect

**Why (user, 2026-12-18: "Fix it now").** mcode-reviewer-tools (main 5fc2e19) writes a reviewer `config.yaml` into `isolated-homes/mcode-reviewer` with `agents.default.tools` set to a read-only allowlist. The live probe r44ec401d (`MiniMax-M4`, ticket tdb57483f) confirmed the main goal: `mcode-browser`, `website_deploy` and `space_*` are gone. But the allowlist did not narrow the session. The reviewer still had:
- `write` and `edit`, which are not in the allowlist;
- `ask_user`, `tool_search`, `mcp_invoke`, `get_goal`, `update_goal` and `request_feature_enable`;
- `web_search`;
- a deferred `browser`, mcode's own headless Chrome (`native-headless-chrome`).

Writes stay blocked by the reviewer Seatbelt profile and by `PermissionPolicy::Reviewer`, but a reviewer should not be offered them at all.

What the merge reviewer saw (unverified leads):
- The config parses. `chunk-4P2DW7MH.js` validates `agents.default.tools` against `Sl` and accepts every entry in our list. `Sl` = read, ppt_preview, write, edit, bash, task_query, task_output, task_stop, grep, glob, todowrite, web_fetch, website_deploy, workspace_semantic_search, advisor, skill, save_run_code_script. There is no "ignored IDs" warning in the log.
- The ACP session runs as agent **`mavis`**: the runtime log of `isolated-homes/mcode-reviewer/v2/observability/logs` shows `agentName":"mavis"`. The startup seeds built-in agents `general`, `coder` and `mavis`. `agents.default` may apply only to another agent, or `mavis` may carry its own tool set.
- `features` accepts `mavis`, `delegation` and `webSearch` (`yl` in the same chunk). `webSearch` is not set today.
- `ask_user`, `tool_search`, `mcp_invoke`, the goal tools, `request_feature_enable` and `browser` are not in `Sl`, so they are added by another path: core tools, features, or the browser provider.

**Starting point.** main `c4835d5` or later.

## Dispatch

New Ticket, budget 3 Runs: one Worker, one review, one fix. Worker `agy` / `gemini-4-neon-medium` / medium. Review `dsh` / `deepseek-official/deepseek-flash` / max / `review_only`. Branch `lead/mcode-reviewer-allowlist` from the latest main. Gemini co-author line on Gemini commits.

The Worker and the reviewer may read, read-only, the installed sources under `~/.minimax-code/releases/0.8.8/lib/node_modules/@minimax-ai/code/` (`README*.md`, `chunks/*.js`, `assets/`). They may also read the reviewer runtime logs and `config.yaml` under `~/Library/Application Support/polyclave/isolated-homes/mcode-reviewer/`, but not its `auth/` directory. Still forbidden: `~/.minimax`, `~/.minimax-code/install.json` and `.mcode-active`, running real mcode or login, calling RunPod, and any real vendor in tests.

### Task 1 · Narrow the mcode reviewer session to read-only tools

Commit: `fix(adapters): make the mcode reviewer tool allowlist take effect`

1. **Find, with file and line in the mcode sources, how each tool reaches the ACP session.** Cover two things:
   - Which agent's configuration governs an ACP session: `agents.default`, `agents.mavis`, or an agent chosen in ACP `session/new` or `session/set_mode`.
   - What adds `write`, `edit`, `ask_user`, `tool_search`, `mcp_invoke`, the goal tools, `request_feature_enable`, `web_search` and `browser`.
2. **Target tool set for an mcode reviewer:**
   - Keep `read`, `bash`, `grep`, `glob`, `todowrite`, `web_fetch`, `web_search`, `task_query`, `task_output`, `task_stop` and `skill`. Reviewers may use the network for checks (user, 2026-12-17).
   - Keep Polyclave's `host` MCP tools. If they are reachable only through `tool_search` or `mcp_invoke`, keep those as well, and say so.
   - Remove `write`, `edit`, `request_feature_enable`, the goal tools and the headless `browser`. Remove `ask_user` if a switch exists; no user is present in a review Run.
3. **Implement it with mcode's own verified switches, in the reviewer `config.yaml` or in ACP session parameters.** This can be the right agent key, `features.webSearch` left on, or a browser-provider or feature switch.
   - Reviewer only: Workers stay byte-identical, and the shared `isolated-homes/mcode` is untouched.
   - Do not touch `auth/`.
   - Keep `PermissionPolicy::Reviewer` and the Seatbelt profile as further layers.
   - If a tool cannot be removed by any verified switch, list it in the report with the evidence. Do not invent config keys.
4. **Tests:**
   - The reviewer config or session parameters carry the new switches.
   - The Worker's do not (compare against main).
   - Each new assertion fails on main `c4835d5`.

### Task 2 · Docs and handoff

Commit: `docs: mcode reviewer allowlist`

Update the `MCODE_REVIEWER_CONFIG_YAML` and `mcode_acp_reviewer` doc comments and the HANDOFF open follow-up with the mechanism, file and line, and anything that could not be removed.

## Acceptance through the real path (after merge, merge reviewer)

Restart the daemon on the merged main. Run one mcode review_only probe that only lists its tools, and repeat the r44ec401d check:
- None of the removed tools are present.
- `mcode-browser`, `website_deploy` and `space_*` are still absent.
- mcode starts cleanly.
- The `host` tools still work: the probe's `submit_result` must arrive.
