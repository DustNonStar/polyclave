# m02-codex-plugins · Disable inherited Codex plugins on Runs and Hub turns

First M02 slice under [D03](../specs/v5/03-tools.md) and lesson 56. At 4d50c8d Reviewer disables plugins, Worker lacks that switch and Hub sets only remote_plugin. Bundled MCP must not enter through default plugin discovery. This job verifies the launch contract only. Actual inventory and grant comparison before task delivery, project config isolation, other vendor paths, one-shots, invalidation and failure settlement remain required before M09. Keep temporary D03 compatibility unchanged.

## Dispatch

One Ticket from main containing this plan, four Runs maximum. Allowed paths are exactly the union below. Two chained agy / gemini-helium-high / high Workers, early check after Task 1 then continue. Independent dsh / deepseek-official/deepseek-flash / max review_only on the entire range. One reserve for necessary rework. Report blockers to Astra. No fallback. No dependencies, docs edits, pushes, merge, service changes, CI polling or real vendor checks. Never call RunPod or GitHub MCP tools in any test, probe or check. Synthetic temporary homes and fake executables only. No personal config, credential access or login changes. Stop only processes started by your tests.

## Task 1 · Run arguments

Commit: fix(adapters): disable plugin discovery in Codex Worker and Reviewer launches

Paths: crates/polyclave-adapters/src/codex.rs, crates/polyclave-adapters/tests/worker.rs, crates/polyclave-core/tests/worker.rs

Set both existing controls features.plugins=false and features.remote_plugin=false as explicit -c pairs before the argument delimiter for fresh and resumed Workers and Reviewers. Avoid contradictory overrides. Preserve model, tier, effort, stdin, work roots, review read-only constraints and host reporting. Test all four argv cases and exercise a Worker through the production runner with a fake CLI that rejects missing controls before accepting input. Show baseline failure and fixed success with working host delivery.

## Task 2 · Hub arguments

Commit: fix(hub): disable local plugin discovery on fresh and resumed Codex turns

Path: crates/polyclave-hub/src/cli_provider.rs

Retain remote_plugin=false and add plugins=false for both paths. Preserve required host MCP, thread, shell/image/web restrictions and cleanup. Assert paired settings before the delimiter and exercise the real Hub provider with fake CLI enforcing that contract. Cover resume and a clean new home. Show baseline failure, normal reply and no new model round trips. Do not claim CLI enforcement from fake argv checks.

## Delivery

Per Task follow AGENTS.md attribution, explicit staging, fmt, locked workspace Clippy with warnings denied and locked workspace tests. Name any modified main test and reason in commit body, never weaken assertions or use sleeps. Distinguish sandbox limitations from failures. Reviewer verifies red cases through production paths and preserved restrictions. Send base, SHAs, Run IDs, test evidence, limitations, cleanup and fenced HANDOFF report headed "## m02-codex-plugins — Codex Run and Hub plugin isolation" with ready for merge review: lead/m02-codex-plugins @ <sha>.
