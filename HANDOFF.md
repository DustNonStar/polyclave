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
| D35 Batch 1, external dispatch and reviewer shell | 2026-12-20 | [D35 Batch 1](docs/handoff/d35-batch1-2026-12-20.md) |
| D36 minimal control | 2026-12-20 | [D36](docs/handoff/d36-minimal-2026-12-20.md) |
| D35 delivery preview | 2026-12-20 | [D35 preview](docs/handoff/d35-preview-2026-12-20.md) |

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
| D35 trusted candidate privacy gate | 2026-12-20 | [Privacy gate](docs/handoff/d35-push-privacy-2026-12-20.md) |
| D35 native Git candidate push | 2026-12-21 | [Native push](docs/handoff/d35-native-push-2026-12-21.md) |
| D35 CI evidence | 2026-12-21 | [CI evidence](docs/handoff/d35-ci-evidence-2026-12-21.md) |
| D35 ticket-bound CI status | 2026-12-21 | [CI status](docs/handoff/d35-ci-status-2026-12-21.md) |
| Stage 0: notification recovery, build cache reclaim, CI speed, maintenance effect, weekly suggestions, worktree reclaim, disk limit, CI split, Chrome updater. [Stage 0 report](docs/handoff/stage0-report-2026-12-22.md) | 2026-12-22 | [Stage 0](docs/handoff/stage0-2026-12-22.md) |
| Stage 1: wake of the external lead | 2026-12-23 | [Stage 1](docs/handoff/stage1-2026-12-23.md) |

## Current state (2026-12-23 UTC)

**Active — Stage 2 (`autonomous stage progression`).** Under external lead AGY Neon (`external_hub`, epoch 4), Stage 1 code deliverables (Jobs A–L) were accepted with two open carryover integration obligations confirmed by Astra's independent stage review: (1) live verification of 5 consecutive real development tickets delivered via `JobBranch` (Job L `ab058924` used seeded Worker/Reviewer ledger rows; live `polyclave.sqlite` currently has 0 `job_branch` gates); (2) production wiring of `verify_stage_combination()`, `requires_full_gate_on_combined_sha`, and `StructuredFailureReceipt` (addressed first in Stage 2 Job S2-A). The 11-doc stage-review & retrospective design update (`60035002`) and Stage 1 lessons retrospective (`22f5373f`) are committed and pushed. `polyclaved` was backed up, rebuilt, signed (`Identifier=dev.polyclave.polyclaved`), and restarted on build `22f5373f` (`local.polyclave.stage2.22f5373f`, PID `30910`, port `4310`), with `/api/settings/local-runs` (`max_concurrent_runs: 3`), `/api/projects/checks`, `get_control_mode` (`external_hub`, epoch 4), and `polyclaved wait` verified live. Reminder: after `2026-12-24 01:29 UTC`, verify the build-cache sweep reclaims Run `ree9a4450`'s 1.1 GiB build dir. [NEXT.md](NEXT.md) holds the active Stage 2 authorization; [stage 2 work list](docs/superpowers/plans/2026-12-23-stage2-autonomous-progression.md) holds the plan.

| Stage 2 budget | Started | Trial limit |
|---|---:|---:|
| Worker | 0 | 35 |
| Review (task + stage) | 0 | 25 |
| Infrastructure faults | 0 | 4 |
| All | 0 | 64 |

Stage 1 final budget tally: Worker `30/40`, Review `23/25`, Infrastructure faults `0/4`, All `53/69`. No Run is active, no job branch is open. Known UI gap, older than stage 0: lists in an open settings window do not redraw after an action.

## Recent jobs

## Stage 1 job L · s1-delivery-drill

- ab058924 test(delivery): add Stage 1 five-ticket delivery drill and D50 counterexample suite

Added standalone real-daemon Stage 1 exit-criteria integration drill in `bins/polyclaved/tests/stage1_delivery_drill.rs` (6 tests, real `polyclaved` + SQLite + local scratch Git repos, cross-platform macOS + Windows): proves 5 consecutive local `JobBranch` tickets deliver end-to-end without manual merge (all 5 commits on `main` in order, `runs_used == 1`, single settlement/approval/notice, all 5 `lead/job-N` branches deleted cleanly), plus D50 §9–10 counterexamples (revocation/stale epoch 409, duplicate `request_id` idempotency + payload-mismatch 409, stale `expected_sha` and moved `main` 409, and orderly + crash daemon restart recovery without duplicate settlement).

### Merge checklist — AGY Neon, 2026-12-23 UTC

MERGED (fast-forward to `ab058924`, conflict-free cherry-pick of `6e435f59` onto `c96a8d65` after Job K landed local `lead/<job>` cleanup). Ticket `tca38c85c`, settled and closed.
- Worker (`claude-opus-5-6` medium): `r4fdcf233` (20 min; initially paused honestly on `needs_review` because local `lead/<job>` cleanup was missing before Job K, never loosened the assertion; passed 6/6 once rebased onto Job K).
- Independent review (`agy / gemini-4-neon-medium` medium, `review_only=true`): `rc3f650f6` (3 min) -> **`VERDICT: APPROVE WITH NITS`** (0 blockers; 2 informational nits). Confirmed zero existing files modified, zero tests weakened, and file size 34,084 bytes (< 400,000 bytes).
- Host gate on `ab058924`: exit 0 (`FMT_OK`, `CLIPPY_OK`, 1724 Rust tests passed / 0 failed, `PROTO_CONSISTENT`, `TSC_OK`, `BUILD_OK`, 55 browser checks passed).
- Native CI on `ab058924`: `check` [51309546859](https://github.com/DustNonStar/polyclave/actions/runs/51309546859) green in all 8 jobs (all 6 real-daemon drill tests passed on both `macos-latest` and `windows-latest`), `privacy-scan` [51309546888](https://github.com/DustNonStar/polyclave/actions/runs/51309546888) green.
- Only allowed paths changed; `scripts/privacy-scan.sh` clean; `main` unchanged at `c96a8d65`.
