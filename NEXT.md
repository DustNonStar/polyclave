# Active authorization · 2026-12-20

**Development resumed under Gemini App Neon (External Hub).** The user confirmed Neon as the sole Planner, Development Manager, and Merge Reviewer, established the **Three Hub Control Modes** ([D36](docs/superpowers/specs/v5/36-hub-control-modes.md)) and **Host Autonomous Scheduling** ([D37](docs/superpowers/specs/v5/37-host-autonomous-scheduling.md)), deferred the native Gemini App Hub adapter to M09, and authorized D35 Batch 1.

## Current authorized job

- **D35 Batch 1 — Fix macOS Reviewer Shell fixture**: [work list](docs/superpowers/plans/2026-12-20-polyclave-v5-d35-batch1-reviewer-shell-fixture.md) (root cause and reproduction in [open-follow-ups-2026-12-20.md](docs/handoff/open-follow-ups-2026-12-20.md)).
- Simultaneously validates External Hub direct Polyclave MCP dispatch.
- **Observed live MCP blocker (2026-12-20)**: The currently loaded local `mcp-lead` binary exposes an older 12-tool schema (missing `create_ticket.origin_message_id`/`request_id` and `dispatch_run.review_only`), causing `create_ticket` on `s51f53f46` to fail with `HTTP 409: message not found in this session` against the running `polyclaved` daemon (leaving benign `source='host'` message `3060`, zero Tickets/Runs created). Upgrading/reloading the local `mcp-lead` binary to current `main` (20-tool schema) or a one-time operator-assisted Batch 1 dispatch is required to unblock execution.

## Operating mode & model roster

- **Controller**: External Hub (Gemini App Neon) via local Polyclave MCP. Internal Hub session `s51f53f46` (running `deepseek-official/deepseek-flash`, not AGY) is fallback/delegate-only under D36 rules. Never double-dispatch the same task from both controllers.
- **Worker**: `agy` / `gemini-helium-high` / `high` (or verified `xhigh` when needed).
- **Independent Reviewer**: `dsh` / `deepseek-official/deepseek-flash` / `max` / `review_only=true`.
- **Notifications & quota**: Use persisted pending events, local notifications, and cursor-based incremental receipts (no Gmail auto-wake experiment; no standalone quota experiment; register independent client/entry quotas separately under D36).
- **Rules**: Follow [AGENTS.md](AGENTS.md), [D35](docs/superpowers/specs/v5/35-external-reviewer.md), [D36](docs/superpowers/specs/v5/36-hub-control-modes.md), [D37](docs/superpowers/specs/v5/37-host-autonomous-scheduling.md), and the [roadmap](docs/superpowers/plans/v5/58-roadmap.md). Never use RunPod by any means.

## Confirmed 10-step priority order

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
