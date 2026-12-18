

## mcode-reviewer-tools — mcode reviewers use a dedicated isolated data dir with tools removed

Commits (result branch polyclave/r282581e9 @ 9d9e963, based on main ced3b6a; work list 9ba17f9):
389b057 fix(adapters): keep plugin and account tools out of mcode review_only Runs (Run rcc71272a, initial fail-closed attempt)
9ee1007 docs: mcode reviewer tool isolation (Run rcc71272a)
9d9e963 fix(adapters): isolate mcode reviewer tools with a reviewer-only data dir (Run r282581e9; supersedes the global fail-closed path)

Changes:
- Reviewer-only MINIMAX_DATA_DIR isolated-homes/mcode-reviewer; never copies/moves auth bytes; unsigned dir refuses with MINIMAX_DATA_DIR=<dir> mcode login; mcode_acp_worker and shared isolated-homes/mcode byte-identical/untouched.
- Reviewer config.yaml sets plugins.forbidden: [mcode-browser] (chunk-4P2DW7MH.js:191, chunk-4MUSMSAM.js:8396), agents.default.tools allowlist omitting website_deploy/write/edit while keeping skill (chunk-4P2DW7MH.js:192, chunk-4MUSMSAM.js:9021), builtinTools:[], agents.default.skills:[] (chunk-4MUSMSAM.js:9471), features.mavis/delegation:false, beta.ptc:false (chunk-4P2DW7MH.js:195, chunk-4MUSMSAM.js:18210). runtime-state.sqlite local_runtime_preferences standalone-skill-disabled-state disables built-in space skill by files:// URIs (chunk-4MUSMSAM.js:543,:7589,:8467,:9021), preserving existing URIs and migrations.
- ACP bridge passes --no-ptc for PermissionPolicy::Reviewer/DenyAll (chunk-I7A3F6GJ.js:2, run-acp-command-5K2CPUXN.js:81); Worker stays ["acp"]; PermissionPolicy::Reviewer refusal kept as second layer. Seatbelt reviewer write root is isolated-homes/mcode-reviewer. One-shot/council mcode reviewers use mcode_reviewer_data_dir + config and refuse unsigned dirs.
- Reverted global fail-closed additions from 389b057 (Error::McodeReviewerUnsupported, MCODE_REVIEW_ONLY_REFUSED, Vendor::Mcode exclusion in dispatch/roster/gate/defaults); mcode reviewer eligible again through the isolated mechanism. Fixed review B1 (test compile: runs fixture scope, upsert_role_preset/updated_at, PrGatePrepError Debug), B2 (all existing mcode reviewer tests updated and named in commit body, rule 4), B3 (pr_gate/tests.rs restored to 399,366 bytes < 400 KB); F1/F2/F3 addressed by re-enable + reviewer dir/config for one-shot/council.
- mcode_acp_reviewer doc comment and HANDOFF open follow-up updated with observed file:line mechanism and remaining unverified items.

Review r580629a3 (dsh/deepseek-official/deepseek-flash max, review_only, valid_review true): REQUEST CHANGES B1-B4 + F1-F3; review read installed mcode 0.8.8 sources read-only and verified the native mechanism. Fixed by 9d9e963. Worker reports rustfmt, clippy -D warnings and sandbox-runnable tests green.

Checks pending: host fmt/clippy/full workspace tests/privacy scan and macOS/Windows CI. After merge + daemon restart and user OK: live mcode 0.8.8 probe with a signed-in isolated-homes/mcode-reviewer; tool list must have no mcode-browser, website_deploy or space_*; harmless calls mcp__mcode-browser__version and space_quota must be absent/refused; verify runtime-state.sqlite space URI matching and check mcode Workers unchanged.

### Merge review verdict — mcode-reviewer-tools (merge reviewer, 2026-12-18): MERGED

Ticket t1e5b171b (3 of 3 Runs: Worker rcc71272a, review r580629a3, fix r282581e9). The Worker could not read the installed mcode sources (the lead's instructions forbade all of `~/.minimax-code`) and chose fail-closed. The dsh review gave REQUEST CHANGES: test compile errors, five existing tests broken and not named, `pr_gate/tests.rs` over 400 KB. It also read the mcode 0.8.8 sources and found the native switches. The fix replaced fail-closed with a reviewer-only data dir and config.

**The merge reviewer squashed the three Run commits** (389b057, 9ee1007, 9d9e963) into dc2d882. 389b057 alone left `crates/polyclave-hub/src/pr_gate/tests.rs` over the 400 KB privacy-scan limit, which checks every commit, so the commits could not land one by one. The tree equals 9d9e963's plus the lead report (5fc2e19). Host at 5fc2e19: fmt and clippy `-D warnings` clean, `cargo test --locked --workspace --no-fail-fast` 1228 passed, 0 failed. CI check 50388845044: macOS and Windows passed; privacy-scan passed.

Read in the diff: the reviewer writes `config.yaml` (atomic rename) and one row in `<reviewer dir>/v2/sqlite/runtime-state.sqlite`. The table schema it creates matches mcode's real `local_runtime_preferences` (checked against the Worker home). Risk: on a fresh dir its `CREATE TABLE IF NOT EXISTS` can run before mcode's own migrations; the live probe must show mcode starts cleanly. The signed-in check runs before any write. Workers are unchanged. Not verified live yet: the reviewer tool list (no `mcode-browser`, `website_deploy`, `space_*`) and that the `space` skill's `files://` URI matches.

Ticket bookkeeping: `settle-lead-merge` refused (409: 389b057 has no patch-equivalent in 5fc2e19, as expected after the squash) and `resolve_run accept` is not permitted on done agent Runs, so t1e5b171b was closed as `cancelled` with a note that the work is merged. Follow-up: settlement has no path for a merge reviewer's squash of a ticket's Run commits.

Live probe (2026-12-18, after the user signed in `isolated-homes/mcode-reviewer` with `mcode login --region cn`; daemon at 0c45710), mcode r44ec401d (`MiniMax-M4`, high, ticket tdb57483f): **passed for the three target tools.**
- `mcode-browser`, `website_deploy` and every `space_*` are absent: not in the tool list, and `tool_search` for each, and for `mcp__`, returned no hits. MCP servers: `host` only. Nothing was called or refused (`denied_tools` empty).
- mcode started cleanly although Polyclave created `local_runtime_preferences` before mcode's migrations ran: the log shows `local-runtime-v2 startup timings {"outcome":"ready"}` and the V2 Agent cutover completed; the database holds mcode's full schema. The `standalone-skill-disabled-state` row lists the reviewer dir's `.builtin-skills/space/SKILL.md` URI.
- Not what the config asked for: `agents.default.tools` did not narrow the list. The session still has `write`, `edit`, `web_search`, `ask_user`, `tool_search`, `mcp_invoke`, goal tools and `request_feature_enable`, plus a deferred `browser` (mcode's own headless Chrome, not the user's Chrome). Writes stay blocked by the reviewer Seatbelt profile and `PermissionPolicy::Reviewer` refuses edit kinds; neither was exercised in this probe. Follow-up: find why the allowlist is ignored for ACP sessions, and decide whether the headless `browser` and `request_feature_enable` are acceptable for reviewers.
- mcode appends its own `provider` block to the reviewer `config.yaml` after start; Polyclave rewrites the file on each reviewer launch.
