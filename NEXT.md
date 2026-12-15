# Documentation baseline updated · development on hold

**Code baseline (unchanged since 2026-12-09):** All 8.x jobs through 8.4 (`cli-edition`) are merged into `main`:
- 8.2: `hub-chat-fixes` (`91dae1b`), `hub-chat-layout` (`708fefc`)
- 8.3: `project-delete` (`430c06d`, live UI hand check passed; `p0b3-bash`/`p0b3-gh`/`p0b4-free` deleted, clean daemon startup log)
- 8.4a: `cli-daemon-lifecycle` (`277a961`)
- 8.4b: `cli-onboarding-tools` (`b03f28c`)
- 8.4c: `cli-setup-and-package` (`1ee14dc`, spec-46 clean-`HOME` packaged acceptance passed on macOS and Windows CI)

## Current handoff · 2026-12-14

The [audit review](docs/superpowers/audits/batch8-9/closeout.md) and [design update](docs/superpowers/specs/v5/README.md) are complete. The product baseline remains 8.4c. No implementation or model evaluation has been authorized by this documentation update.

**Hold code dispatch and Batch 9 work lists until the user starts development.** The next priority is [MiniMax Code](docs/superpowers/specs/v5/31-minimax.md). Verify the local entry point, actual model, account and billing path before using it. Run the [historical C1 evaluation](docs/superpowers/evals/2026-12-08-c1-cleanup-bug.md) without hints before a Manager appointment. Retain existing roles while the result is unknown.

Task workflows and native agent capabilities are designed in [D32](docs/superpowers/specs/v5/32-task-workflows.md) and [D33](docs/superpowers/specs/v5/33-native-capabilities.md); the roadmap section on their rollout assigns them to existing modules. Use the [module dependencies](docs/superpowers/plans/v5/58-roadmap.md) and [tracking keys](docs/superpowers/plans/v5/57-tracks.csv). M01 includes stable cross-agent project identity. M10 imports authorized history. Export remains optional. No UI overhaul or automatic merge is enabled here.

## Models

Lead: Hub session `s51f53f46` on `agy-cli` / `gemini-4-neon-medium` (user, 2026-12-08).

As in `scripts/lead/README.md`: Workers `codex` / `gpt-6.1-terra` (`medium`; `high` for hard items); reviewers `claude` / `claude-sonnet-5-5` (`medium`). If a vendor hits its quota, stop and ask the user.
