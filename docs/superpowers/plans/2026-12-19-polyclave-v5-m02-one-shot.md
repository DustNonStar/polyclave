# m02-one-shot · Codex and Claude one-shot launch isolation

[D03](../specs/v5/03-tools.md), lesson 56. The separate one_shot_cli_args_with_patch_and_profile path bypasses the Worker and Hub builders. Codex lacks both plugin controls. Claude limits tools and setting sources but lacks the strict MCP switch. One-shots have no host MCP grant. Close these two launch gaps. Effective runtime inventory, other sources of inherited config, grants and enforcement remain separate M02 work before M09. Do not claim vendor behavior from fake CLI evidence.

## Dispatch

One Ticket from main containing this plan, four Runs maximum. Both Tasks use exactly this allowed scope: bins/polyclaved/src/hub_api.rs, bins/polyclaved/src/hub_api/tests.rs, bins/polyclaved/src/hub_api/one_shot_tests.rs. Two chained agy / gemini-helium-high / high Workers, early check after Task 1 then continue. Independent dsh / deepseek-official/deepseek-flash / max review_only on the entire range. Reserve one for necessary rework. No substitutions. No dependencies, docs edits, push, merge, service changes or CI polling. Never call RunPod or GitHub MCP tools in any test, probe or check. Synthetic scratch homes, fake executables and inert fixtures only. No real vendor launches outside Runs, personal config, credentials or login changes. Stop only processes started by your tests.

## Task 1 · Codex

Commit: fix(daemon): disable local and remote plugins on Codex one-shots

Supply features.plugins=false and features.remote_plugin=false once each as explicit -c pairs before stdin marker. Preserve read-only sandbox, JSON, model, effort mapping, color and stdin. No host MCP configuration or token. Assert default and explicit modes. Test through OneShotCliModelProvider with a fake executable that rejects absent or contradictory flags before reading input, then returns a parsed normal reply. Show baseline red and fixed green. Check cleanup and one invocation.

## Task 2 · Claude

Commit: fix(daemon): restrict Claude one-shots to an empty MCP configuration

Add --strict-mcp-config with no supplied servers. Keep --tools and --setting-sources empty, stream output and model/effort unchanged. No host URL, MCP token or user MCP config. Test default and explicit modes and use an isolated fake CLI through the production one-shot path to check strict mode before input, parsed reply, cleanup and single invocation. Show baseline red and fixed green. Check shared PR review and council callers. Preserve DSH and ACP paths. Reuse existing fixture machinery and keep tests concise.

## Delivery

Each Task must extend its own exact argv expectation in one_shot_cli_args_passes_reasoning_effort_for_codex_and_claude. Name that test and reason in both commit bodies per AGENTS.md rule 4. Keep full equality and every prior restriction. No sleeps or weakened tests. Follow AGENTS.md for attribution, explicit paths, fmt, locked workspace Clippy with warnings denied and locked workspace tests per Task. Report sandbox limitations separately. Independent review checks production reachability, baseline regressions and unchanged role constraints. Send base, SHAs, Runs, evidence, limitations and cleanup with fenced HANDOFF report headed "## m02-one-shot — Codex and Claude one-shot isolation" and ready for merge review: lead/m02-one-shot @ <sha>.
