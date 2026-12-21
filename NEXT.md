# Active authorization · 2026-12-20

Codex has resumed planning, development management and final merge review. Gemini App is on standby. Check every 20 minutes without in-turn polling. Never let both controllers dispatch.

## Current authorized job

D36 was settled at 0e8f968 and t1638f522 closed. External mode verified at epoch 2. Verify ownership before each dispatch. Preview merged at 93999ac. Execute [D35 push prerequisite](docs/superpowers/plans/2026-12-20-d35-push-privacy.md). Prioritize controlled candidate push, host gates and CI, then merge, settlement and cleanup. Resume deferred messaging and Gemini delivery acceptance afterwards. Batch numbers below are design references.

## Operating mode & model roster

- Codex controls externally. Hub s51f53f46 is fallback only.
- Worker uses AGY Gemini Helium xhigh via the native model ID. Verify support and report rejection without downgrading. On confirmed Gemini weekly exhaustion pause Worker dispatch and notify the user to switch accounts.
- Independent review uses review_only=true. Until 20:05 EST on 2026-12-20 use dsh / deepseek-official/deepseek-flash / max. Then use agy / claude-sonnet-5-5-medium without a separate effort. Only confirmed AGY Claude exhaustion permits claude / claude-sonnet-5-5 / medium.
- **Notifications & quota**: Use persisted pending events, local notifications, and cursor-based incremental receipts (no Gmail auto-wake experiment; no standalone quota experiment; register independent client/entry quotas separately under D36).
- **Rules**: Follow [AGENTS.md](AGENTS.md), [D35](docs/superpowers/specs/v5/35-external-reviewer.md), [D36](docs/superpowers/specs/v5/36-hub-control-modes.md), [D37](docs/superpowers/specs/v5/37-host-autonomous-scheduling.md), and the [roadmap](docs/superpowers/plans/v5/58-roadmap.md). Never use RunPod by any means.

## Design sequence (current authorization above takes priority)

1. D35 Batch 1: Fix macOS CI random test failure (`review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback`).
2. D35 Batch 2: Local Hub bidirectional messaging, message listing with cursor, and session status.
3. D35 Batch 3: Host checks, privacy scan, CI status, and CI failure logs.
4. D35 Batch 4: Controlled Git push, merge, settlement, and branch cleanup.
5. D35 Batch 5: End-to-end delivery acceptance under Gemini Neon External Hub.
6. D36 & D37 foundational capabilities: Three Hub Control Modes (ownership, single-dispatch lock, Hybrid delegation, unified `HandoffBundle`, independent entry quotas) and Host Autonomous Scheduling (persisted `TaskPlan`, DAG advancement, deterministic rework/review/delivery pipeline).
7. Remaining M02 tool safety work (live vendor inventory verification across Run, Hub, and one-shots).
8. M09 Manager base.
9. M10 tools, memory, and context management.
10. Continue formal roadmap (M11–M19; full UI redesign remains in M18).

Previous work lists and completed M00 instructions remain available with `git show 886b9c8:NEXT.md`. They carry no current authorization.
