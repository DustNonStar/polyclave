# Paused · Claude handoff · 2026-12-21

The user requested a stop after [D35 CI status](docs/superpowers/plans/2026-12-21-d35-ci-status.md). Ticket tc744c718 is done. All three results were verified against main at c0e08461. No next job, polling or deployment is authorized. Do not restart the daemon or dispatch work until the user resumes development.

Claude is the intended next planner and merge reviewer. Start with [REVIEWER.md](REVIEWER.md) and the last verdict in [HANDOFF.md](HANDOFF.md). The running service remains on D36. Read-only failure inspection remains a candidate after explicit resumption and a read-only inventory of D35.

2026-12-22 00:01-05:00 · Round 11, docs only, paused. [Feature gates](docs/superpowers/plans/v5/59-audit.md) and [53 findings](docs/superpowers/plans/v5/59-findings.csv) at 95fd452b supplement the original 414 tracks. Use the [roadmap](docs/superpowers/plans/v5/58-roadmap.md) by feature. No activation, controller change or runtime delivery.

## Operating mode & model roster for a future resume

- At pause the external controller label remains Codex, epoch 2. Before dispatch Claude must verify the current ownership and complete an authorized transfer. Hub s51f53f46 is fallback only.
- Worker uses AGY Gemini Helium xhigh via the native model ID. Verify support and report rejection without downgrading. On confirmed Gemini weekly exhaustion pause Worker dispatch and notify the user to switch accounts.
- Independent review uses review_only=true. Use agy / claude-sonnet-5-5-medium without a separate effort. Use the current AGY account for both roles. Report quota problems.
- **Notifications & quota**: Use persisted pending events, local notifications, and cursor-based incremental receipts (no Gmail auto-wake experiment; no standalone quota experiment; register independent client/entry quotas separately under D36).
- **Rules**: Follow [AGENTS.md](AGENTS.md), [D35](docs/superpowers/specs/v5/35-external-reviewer.md), [D36](docs/superpowers/specs/v5/36-hub-control-modes.md), [D37](docs/superpowers/specs/v5/37-host-autonomous-scheduling.md), and the [roadmap](docs/superpowers/plans/v5/58-roadmap.md). Never use RunPod by any means.

## Design sequence (reference only, paused)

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
