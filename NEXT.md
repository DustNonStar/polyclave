# STOP — Pre-Batch-9 Full Audit

**Current state (2026-12-09):** All 8.x jobs through 8.4 (`cli-edition`) are merged into `main`:
- 8.2: `hub-chat-fixes` (`91dae1b`), `hub-chat-layout` (`708fefc`)
- 8.3: `project-delete` (`430c06d`, live UI hand check passed; `p0b3-bash`/`p0b3-gh`/`p0b4-free` deleted, clean daemon startup log)
- 8.4a: `cli-daemon-lifecycle` (`277a961`)
- 8.4b: `cli-onboarding-tools` (`b03f28c`)
- 8.4c: `cli-setup-and-package` (`1ee14dc`, spec-46 clean-`HOME` packaged acceptance passed on macOS and Windows CI)

## Do

**STOP here.** Wait for the user's full pre-Batch-9 project audit (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`).
- Do **not** write a Batch 9 work list or dispatch new code Runs until the user completes the audit and says when to continue.
- Planned after the audit (per handover): C1 eval first, then add MiniMax M4 (API) as a manager, then Batch 9.

## Models

Lead: Hub session `s51f53f46` on `agy-cli` / `gemini-4-neon-medium` (user, 2026-12-08).

As in `scripts/lead/README.md`: Workers `codex` / `gpt-6.1-terra` (`medium`; `high` for hard items); reviewers `claude` / `claude-sonnet-5-5` (`medium`). If a vendor hits its quota, stop and ask the user.
