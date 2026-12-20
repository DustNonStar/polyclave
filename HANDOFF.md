# HANDOFF

How this file works (user, 2026-12-16): it holds this index, the current state, the current job and the last merged job, in full. At each merge the merge reviewer moves older job sections verbatim into `docs/handoff/<phase>-<dates>.md` and adds them to the index below. Workers and the lead only append reports at the end, as before.

## Archive index

| Phase | Dates | File |
|---|---|---|
| Phase 1 to Batch 7 (v4 history, Node archive era) | 2026-11-25 – 12-02 | [phase1-batch7-2026-11-25_12-02.md](docs/handoff/phase1-batch7-2026-11-25_12-02.md) (was `docs/handoff-2026-11.md`) |
| Batch 8, Hub infrastructure and the gate pipeline | 2026-12-04 – 12-08 | [batch8-hub-gate-pipeline-2026-12-04_12-08.md](docs/handoff/batch8-hub-gate-pipeline-2026-12-04_12-08.md) |
| 8.2 Hub chat, agy ACP, 8.3 project delete, 8.4 CLI edition | 2026-12-08 – 12-09 | [hub-chat-agy-acp-cli-2026-12-08_12-09.md](docs/handoff/hub-chat-agy-acp-cli-2026-12-08_12-09.md) |
| M00: pre-Batch-9 docs and MiniMax onboarding (mmx, mcode ACP/Worker/Hub/perm) | 2026-12-14 – 12-16 | [m00-docs-minimax-2026-12-14_12-16.md](docs/handoff/m00-docs-minimax-2026-12-14_12-16.md) |
| A-class batch 1–6 integration, agy login fixes, Windows CI and tests, dsh effort | 2026-12-16 – 12-17 | [integration-a-class-2026-12-16_12-17.md](docs/handoff/integration-a-class-2026-12-16_12-17.md) |
| A-class follow-up groups (astra review), Windows cancellation flake, CI caches, agy token refresh, read-only reviewers, ACP reviewer refusals, review correction prompt, reviewer shell and its follow-ups, rebased settlement, reviewer MCP isolation, mcode reviewer tools, dsh MCP filter for every role, mcode reviewer allowlist, A-class group 3 stop evidence, stall watch, Windows stall test timeout, A-class group 5a recovery and 5b configuration/notifications | 2026-12-17 | [a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md) |
| Manager acceptance, grouped receipts, squash settlement, Hub refusals, DSH discovery, stall probe, Codex plugins and one-shot isolation | 2026-12-19 | [manager-m02-2026-12-19.md](docs/handoff/manager-m02-2026-12-19.md) |
| Hub, Manager and Run host grants and listener repair | 2026-12-20 | [m02-2026-12-20.md](docs/handoff/m02-2026-12-20.md) |

### Sections by file

**[batch8-hub-gate-pipeline-2026-12-04_12-08.md](docs/handoff/batch8-hub-gate-pipeline-2026-12-04_12-08.md)**
- 2026-12-04 — Batch 8: one Hub per project, model-vendor heterogeneity, revise limit two with the reviewer's report
- 2026-12-04 — Sidebar cleanup: unique project labels, hidden projects, and an honest "Needs you" count (`dot/sidebar-cleanup`)
- Merge review: dot/sidebar-cleanup (Claude, 2026-12-05)
- 2026-12-05 — Hub hygiene: desktop PUT, message order, confirm a failed Run, withdraw, turn budgets, orphan processes, token in the log (`dot/hub-hygiene`)
- 2026-12-05 — Hub turn liveness: a turn ends by activity, not by a wall clock (`dot/hub-turn-liveness`)
- Merge reviewer verdict — hub-turn-liveness (2026-12-06): MERGED
- 2026-12-06 — CI noise: docs-only pushes skip the gate, the two flaky tests fixed, pushes at milestones (`dot/ci-noise`)
- Merge reviewer verdict — ci-noise (2026-12-06): MERGED
- 2026-12-06 — The lead as secretary: turns that start while Runs run, one claim for every queued message, a concurrency cap (`dot/hub-secretary-loop`)
- Blocker on `dot/worker-sandbox`: a test fixture wrote the user's real dsh login
- 2026-12-06 — Worker sandbox: loopback and dev ports, separate homes, one credential per vendor (`dot/worker-sandbox`)
- Merge reviewer verdict — worker-sandbox (2026-12-06): MERGED
- 2026-12-06 — hub-home-migrate: a vendor's Hub session state follows it into its own home (`dot/hub-home-migrate`)
- 2026-12-06 — agy-loopback: agy does not need outbound loopback either (`dot/agy-loopback`)
- 2026-12-07 — hub-migrate-hub-only: the Hub's own session state, once per vendor (`dot/hub-migrate-hub-only4`)
- 2026-12-07 — run-cleanup: a finished Run leaves no build output, and a full disk refuses a dispatch (`dot/run-cleanup`)
- 2026-12-07 — hub-readonly-tools: the read-only view a Hub needs, on any vendor (`dot/hub-readonly-tools`)
- Merge review: hub-local-git (2026-12-07)
- ci-flake
- gate-review (gate-pipeline job A)
- gate-local (gate-pipeline job B)
- reviewer-claude (docs-only)
- gate-sandbox (gate-pipeline job B2)
- Job report: gate-sandbox
- Verdict: codex-tier docs (r709b1502, 67d7b08) — merge reviewer, 2026-12-08
- gate-cleanup — lead ready line (e74d143)
- Job report: gate-cleanup (job C)
- gate-cleanup — lead ready line (9803d11)
- Verdict: gate-cleanup — merge reviewer, 2026-12-08
- codex-tier — lead report (80ed862)
- Verdict: codex-tier — merge reviewer, 2026-12-08

**[hub-chat-agy-acp-cli-2026-12-08_12-09.md](docs/handoff/hub-chat-agy-acp-cli-2026-12-08_12-09.md)**
- 8.2 job A — hub-chat-fixes
- 8.2 job B — hub-chat-layout (spec decision 48, option A)
- agy-acp-1526 (agy 1.5.26 host MCP permission kind and login token sync)
- agy-acp-capture (agy 1.5.26 real permission payload)
- Merge reviewer handover (2026-12-09, Claude quota out; next merge reviewer: an agy Neon session, then Claude again after the 5-hour reset)
- 8.3 project-delete — delete a project and its Polyclave-owned files (`lead/project-delete`)
- 8.4a cli-daemon-lifecycle — daemon metadata, status/stop, mcp-lead autostart, and macOS launchd service (`lead/cli-daemon-lifecycle`)
- 8.4b cli-onboarding-tools — UI-less project onboarding, policy tools, and wait_runs attention (`lead/cli-onboarding-tools`)
- 8.4c cli-setup-and-package — polyclaved setup, CLI packaging, quick start, and spec-46 clean-HOME acceptance (`lead/cli-setup-and-package`)

**[m00-docs-minimax-2026-12-14_12-16.md](docs/handoff/m00-docs-minimax-2026-12-14_12-16.md)**
- 2026-12-14 · Pre-Batch-9 documentation handoff
- m00-docs — CLI quick start and product acceptance status
- m00-product-nits — precise mcp-lead and WebView acceptance status
- m00-mmx-text — minimal verified mmx text path
- m00-mcode-acp — MiniMax-M4 as a read-only Reviewer through mcode acp
- m00-mcode-worker — MiniMax-M4 as a coding Worker through mcode acp
- m00-mcode-hub — MiniMax-M4 as Hub, Manager, PR Gate reviewer and council seat
- m00-mcode-perm — mcode default permission mode and final-JSON review parsing
- m00-oneshot-sandbox Task 1 — agy and mcode one-shot reviews under Seatbelt
- m00-oneshot-sandbox Task 2 — council seat snapshots and per_run rerun refusal
- m00-oneshot-sandbox — agy and mcode one-shot reviewers and council seats under Seatbelt (with its merge review)
- m00-oneshot-sandbox Task 3 — real mcode PR Gate review and council under Seatbelt

**[integration-a-class-2026-12-16_12-17.md](docs/handoff/integration-a-class-2026-12-16_12-17.md)**
- integration-batch1-6 — origin/main merged into the A-class batch 1–6 integration branch (with its two merge-review fixes and verdict)
- agy-legacy-login — adopt agy login links in an open nested folder (with its verdict)
- agy-unified-login — the agy Worker sandbox lets agy read its unified login (with its verdict)
- windows-ci — gate the Unix-only tests so Windows compiles (with its verdict)
- dsh-reasoning-effort — pass an explicit reasoning effort to DSH DeepSeek models (with its verdict)
- windows-tests — make the workspace test suite pass on Windows (with its verdict)

**[a-class-followups-2026-12-17.md](docs/handoff/a-class-followups-2026-12-17.md)**
- a-delivery-close — atomic settlement, ticket close and delivered state (with its verdict)
- a-gate-remote-state — remote intent, armed-gate CI recheck and stale reviews (with its verdict)
- a-ticket-close — settle hand-merged lead branches by verified ancestry (with its verdict and the Windows exception)
- windows-flake — cancellation waits for the Windows helper tree exit (with its verdict)
- ci-cache-2 — Rust and npm caches in CI, README vendor line removed (with its verdict)
- agy-token-refresh — discard a refreshed agy login and relink it (with its verdict and the real check)
- a-blind-review — read-only reviewers on every vendor and one-shot output redaction (with its verdict and the real checks)
- acp-reviewer-reject — a refused tool call no longer cancels an ACP reviewer's turn (with its verdict and the real agy check)
- review-correction-prompt — a review_only correction names refused calls and says not to retry them (with its verdict and the real agy check)
- reviewer-shell — read-only reviews run existing checks with Worker network (with its verdict and the real checks)
- reviewer-shell-followups — builds and the privacy scan write nothing into the checkout, dsh overlay, codex gap, test renames, dsh_hub flake (with its verdict and the real dsh check)
- settle-rebased — settle a hand-merged ticket whose Run commits were rebased (with its verdict and the td1783ff4 settlement)
- reviewer-mcp — review_only Runs see only Polyclave's own MCP server plus hindsight (with its verdict, the tool-list probes and the failed mcode refusal probe)
- mcode-reviewer-tools — mcode reviewers use a reviewer-only data dir with plugin and account tools removed (with its verdict, the squash, and the live probe)
- dsh-all-roles-mcp — every dsh role (Worker, Hub, Manager, one-shot) filters the user's MCP servers (with its verdict and the RunPod incident note)
- mcode-reviewer-allowlist — narrow the mcode reviewer's session tools (with its verdict, the archive repair note and the live tool-list probes)
- a-stop-evidence — A-class group 3: unconfirmed stops isolate the Attempt, bounded waits, retention, mirror Git cancellation (with its verdict)
- stall-watch — the host ends a stuck command inside a Worker turn (S7-C08 revised; with its verdict)
- windows-stall-timeout — give the Windows stall acceptance test room on slow runners (with its verdict)
- a-recovery — A-class group 5a: budget block vs pause, frozen council seats, replay by real phase (with its verdict and the Helium trial note)
- a-config-notify — A-class group 5b: Skill staging, notification self-test and setup token recheck (with its verdict)

**[manager-m02-2026-12-19.md](docs/handoff/manager-m02-2026-12-19.md)**
- Manager acceptance and grouped Hub receipts (docs only)
- settle-squashed — verify an exact squash of a linear Worker chain
- hub-reject-once — Hub ACP turns continue after a refused call
- dsh-discovery — filter DSH user MCP entries during model discovery
- stall-probe — bound macOS stall socket inspection and protect idle listeners
- m02-codex-plugins — Codex Run and Hub plugin isolation
- m02-one-shot — Codex and Claude one-shot isolation

## Current state (2026-12-20)

- **Active under Gemini App Neon (External Hub).** Development resumed on 2026-12-20. The user confirmed Gemini App Neon as the sole Planner, Development Manager, and Merge Reviewer; Codex Astra provides host/technical assistance only when requested. Follow the [role table and dispatch text](AGENTS.md#github-mcp-and-runpod) and [takeover rules](REVIEWER.md). Scoped GitHub MCP reads/writes including CI are permitted; RunPod remains strictly prohibited.
- **Confirmed architecture & design archive (D36 / D37):** Native Gemini App Hub adapter is deferred to M09 (not a prerequisite). Polyclave permanently supports Three Hub Control Modes ([D36](docs/superpowers/specs/v5/36-hub-control-modes.md): Internal Hub, External Hub, Hybrid Hub) and Host Autonomous Scheduling ([D37](docs/superpowers/specs/v5/37-host-autonomous-scheduling.md)), with unified cross-controller `HandoffBundle` context handoff and independent per-entry quota accounting.
- **Completed — D35 Batch 1:** Merged into `main` via PR #1 (`2d429924f6807a6909a24a0324eb5d765620b6de`). Both `macos-latest` and `windows-latest` full workspace CI (#484) and `privacy-scan` (#340) passed. Ticket `tfb016ede` (4/4 used, zero active runs) awaits `settle_lead_merge` before closing.
- **Inserted priority job (before D35 Batch 2) — D36 Minimal Controller Mutual-Exclusion & `cancel_run` MCP:** Approved by user on 2026-12-20 to prevent internal Hub `s51f53f46` auto-wake collisions with External Hub dispatch. Scope: `project_control_state` (`control_mode` = `internal_hub` | `external_hub`, monotonic `control_epoch`, `primary_controller`), block automatic `Hub::kick` in `external_hub` mode while preserving event persistence and internal Hub history, reject non-current-controller write/dispatch calls with HTTP 409, reversible mode switching, and `cancel_run` + control-mode MCP tools.
- **Dispatch models:** AGY `gemini-helium-high` (`high`, or verified `xhigh`) for Workers; DSH `deepseek-official/deepseek-flash` (`max`, `review_only=true`) for independent review; Gemini App Neon for External Hub planning and final merge review. Internal Hub `s51f53f46` runs `deepseek-official/deepseek-flash` and is fallback/delegate-only (never double-dispatch).
- **On hold (user):** the dsh review of the `cloud/*` branches (message 2401) waits for the user.
- **Follow-ups:** [preserved technical notes](docs/handoff/open-follow-ups-2026-12-20.md) cover Codex reviewer builds, MiniMax discovery, DSH overlays, CI, and platform limitations.

## Recent jobs

## D35 Batch 1 — Fix macOS Reviewer Shell fixture & deterministic redactor tail tests

Merged via PR #1 (`2d429924f6807a6909a24a0324eb5d765620b6de`, rebased from `lead/d35-batch1-reviewer-shell-fixture @ 5df9c8d5fc63782e35de8842779a7c68a1b1b4ac`, base `7ab5f96`).
Ticket `tfb016ede` limit 4, used 4:
- Task 1 (`r694d9350`, `agy / gemini-helium-high / high`) → `ca2750b3b9106d4126476ce0a141033dcb22d04f`: emit genuine native success frames for `claude`/`agy`/`mcode`/`dsh` wrappers in `review_only_real_path_shell_allows_cargo_target_dir_and_blocks_writes_and_loopback` and reassemble per-turn `AgentEvent::TextDelta` delimited by `AgentEvent::Finished` while preserving all existing assertions (`AGENTS.md` rule 4).
- Task 2 (`r4ea7d1b9`, `agy / gemini-helium-high / high`) → `5df9c8d5fc63782e35de8842779a7c68a1b1b4ac`: add four deterministic Unix integration tests (`redactor_tail_*`) exercising `TurnRunner` stdout pipeline with actual `POLYCLAVE_MCP_TOKEN[:1]/[:3]` prefixes for clean-completion tail release + zero token leaks and fail-closed suppression on missing native success frame, non-zero exit, and loopback-barrier cancellation (zero sleeps, no production or `Redactor` changes).
- Duplicate Task 2 (`r765e8382`, caused by internal Hub auto-wake collision) cancelled (`broker_stopped: true`) and resolved `failed`.
- Independent review (`r1ed0efcb`, `dsh / deepseek-official/deepseek-flash / max`, `review_only=true`, `valid_review=true`): `VERDICT: APPROVE WITH NITS`, zero blockers.

### Merge review verdict — Gemini App Neon, 2026-12-20

Merged into `main` via PR #1 (`2d429924f6807a6909a24a0324eb5d765620b6de`). Scope strictly `crates/polyclave-core/tests/worker.rs` (+435/-9); `scripts/privacy-scan.sh` clean; GitHub Actions `privacy-scan` (#340) and `check` (#484: `macos-latest` and `windows-latest` full workspace `fmt`, `clippy`, `cargo test --locked --workspace`, `proto.ts`, and offline UI browser checks) all passed. Ticket `tfb016ede` has zero running runs and awaits `settle_lead_merge` settlement. Next: inserted D36 minimal controller mutual-exclusion + `cancel_run` MCP task.
