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

## Current state (2026-12-24 UTC)

阶段 2.5 代码头 7fea0d19，验收待整改。按 [NEXT](NEXT.md) 和 [七票对账](#stage-25-closeout) 接手。唯一内部 Hub 为 DeepSeek Flash Max，Neon 只做外部监督。下方旧记录保留当时的角色和版本，旧指令不续期。

## Historical state (2026-12-23 UTC)

**Paused — Stage 2 (`autonomous stage progression`) code, rework, independent re-reviews, live daemon rebuild, and D15 retrospective are complete on `main` (`aefeb0e9` code / `14e5c596` lessons); awaiting user confirmation before entering Stage 3.**

- **External lead**: AGY Neon (`gemini-4-neon-medium`, `external_hub`, epoch 4, Hub session `s51f53f46`, `max_concurrent_runs: 3`). No Run is active, no `lead/*` job branch is open.
- **Protected design branch**: `wip/stage2-design-freeze` (`74e8b0c1`, 21 Codex design docs) is preserved untouched; `main` stays clean.
- **Rebuilt live daemon (`aefeb0e9`)**: Backed up previous binary and SQLite DB to `~/Library/Application Support/polyclave/backups/20261223-stage2-final/`, rebuilt `polyclaved` offline from `aefeb0e9`, signed both `target/debug/polyclaved` and `/opt/homebrew/bin/polyclaved` (`Identifier=dev.polyclave.polyclaved`), and restarted `local.polyclave.stage2.22f5373f` (PID `91137`, port `4310`). Verified live: `get_control_mode` (`external_hub`, epoch 4), live SQLite migrations (`stage_authorizations`, `stage_outcome_corrections`, `pr_gates.bound_tips_json`, `pr_gates.failure_receipt_json`), `GET /api/projects/checks` (`configured: true`, 3 checks), `GET /api/pr-gates/g39c25c2d/failure-receipt` (`200 null`), `POST /api/stage2/memory-brief` (`200`), `POST /api/stage2/stage/state` (`200 null`), and `POST /api/stage2/stage/authorize` auth/validation (`401` unauth, `400` bad body). Live local API config for `JobBranch` is registered and read back (`DustNonStar/polyclave` `merge_mode: "human"`, `ci_policy.mode: "required"`; 3 `project_checks`; global `review_policy` `daily_heterogeneous` unchanged).
- **Stage 2 final budget tally** (exact SQLite count since `t52906164` `2026-12-23T11:27:36Z`; live `runs`/`attempts`/`turns` have no persisted token/cost columns so vendor token usage & spend are **`unknown`**):

| Stage 2 budget | Started | Trial limit | Breakdown |
|---|---:|---:|---|
| Worker | 20 | 35 | `claude / claude-opus-5-6 / medium`: 20 (18 done, 2 failed, 0 corrections) |
| Review (task + stage) | 24 | 25 | `agy / gemini-4-neon-medium`: 18/18 done; `claude / claude-opus-5-6`: 3/3 done (`r72321411`, `r37a8e3d3`, `r249d3ef2`); `codex / gpt-6.3-astra`: 0/3 done (3 infra-failed, 6 wasted corrections) |
| Infrastructure faults | 3 | 4 | All 3 are Codex `review_only=true` sandbox connection failures (`rd1545827`, `r0ae1b474`, `r2311fb75`) |
| All | 44 | 64 | Within trial budget; token/cost `unknown` |

- **Open EvidenceGaps & Tech Debt carried into Stage 3**:
  1. **F15 (`JobBranch` 5 consecutive real tickets without manual merge)**: remains **`0/5`** (`EvidenceGap`). Real attempt `g39c25c2d` escalated cleanly on `pr_gate.rs:3245` high-risk 2-seat heterogeneity because Codex `review_only=true` is offline; never fabricated fake tickets.
  2. **F17 (isolated live restart/recovery & threadless acceptance)**: in-process SQLite reopen is verified by daemon tests (`stage_control.rs`), and live `polyclaved` rebuild/migration/routes are verified (F16), while live multi-ticket autonomous stage-endpoint run on the live daemon remains open for supervised Stage 3.
  3. **Codex `review_only=true` connection failure & infra-fault-in-correction-loop debt**: `rd1545827`, `r0ae1b474`, `r2311fb75` (3 runs, 6 wasted corrections, 9 failed executions) all failed on `failed to refresh available models: Connection failed: error sending request` and entered the output correction loop. Root cause TBD without weakening sandbox isolation; add infra vs output failure classification in Stage 3.
  4. **Stage 3 experiment candidate**: controlled quota-efficiency comparison between interactive Claude Code CLI and Polyclave non-interactive `sdk-cli` (`claude -p`) per `anthropics/claude-code#97074` (same task, model, reasoning effort; comparing actual tokens, cache, 5h window, weekly window, and qualified delivery cost; no fixed 1.8x multiplier assumed).
  5. **Delivery accounting note (S2-B..H & R2..R6)**: external-lead fast-forward merges land on `main` without a host `JobBranch` delivery row, so `close_ticket(status="done")` returns 409; earlier S2-B..H tickets were marked `cancelled` despite commits merging to `main`, while R2..R6 tickets remain untouched in SQLite to preserve raw audit history. True delivery is accounted below by exact git SHA, independent review Run ID, and 9/9 native CI Run ID.

Reminder: after `2026-12-24 01:29 UTC`, verify the build-cache sweep reclaims Run `ree9a4450`'s 1.1 GiB build dir. Known UI gap, older than stage 0: lists in an open settings window do not redraw after an action. [NEXT.md](NEXT.md) holds the Stage 2 pause notice and Stage 3 prerequisites.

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

## Stage 2 · autonomous stage progression (`4b787ee2..aefeb0e9` + lessons `14e5c596`)

### Initial Wave (S2-A through S2-I — merged `4b787ee2..9e94f0e9`)
- `4a73b7f3`, `9a5fed6d` (S2-A, `t52906164`): initial `verify_stage_combination()` + `requires_full_gate_on_combined_sha` + `StructuredFailureReceipt` wiring.
- `c9f45cfd` (S2-B): D15 S5a-C04 protected-memory supersede guard + stage retrospective curation.
- `d48dffc3..8c4d1936` (S2-C..H, combined via `lead/s2-core-modules`, CI `51335723403` 9/9 green): D28 §8 stage review (`stage_review.rs`), D19/D50 budget & endpoint pause (`usage/stage_budget.rs`), D16 role-scoped retrieval (`provider/memory_brief.rs`), D39/D46 workflows/notepad/coalescer (`triage/workflows.rs`), D34/M12/M08 manager acceptance (`notify/manager_acceptance.rs`), M14 stage report & D28 §7 code health (`stage_report.rs`).
- `9e94f0e9` (S2-I, `t2ccc3ece`, CI `51343642035` 9/9 green, 1873 Rust + 55 browser): exposed Stage 2 engines over `/api/stage2/*`.

### Independent Stage 2 Blind Review (`r72321411`)
- Codex `review_only=true` Runs `rd1545827` and `r0ae1b474` failed on sandbox network refresh (`Connection failed`, 4 wasted corrections); per user one-time authorization, blind initial review ran as `claude / claude-opus-5-6 / medium` (`r72321411`, `review_only=true`, `4b787ee2..9e94f0e9`).
- Verdict: **`REQUEST CHANGES`** (`0 P0`, `4 P1` [F1–F4], `8 P2` [F5–F12], `2 P3` [F13–F14], `3 EvidenceGap` [F15–F17]).

### Rework Wave (R1 through R6 — merged `a4533def..aefeb0e9`)
- **R1 (`a4533def`, `tc2d9fdb3`, F1+F5+F6)**: Worker `r3ef674ab`, Review `rf380df78` (`APPROVE WITH NITS`), host gate 1884/0 + 55 browser, CI `51379345535`/`51379345494` 9/9 green. Materializes combined commit into both repo ref and Run mirror (`mirror.rs:1345`), enforces full registered `project_checks`, guards healthy gates against bad input/host faults, updates/clears `failure_receipt_json` on observer escalations.
- **R2 (`94bad08e`, `t93ee4334`, F3+F10)**: Worker `r7d0a7e47`, Review `rb172c4a3` (`APPROVE`). Enforces verifiable stored `review_only` Run receipt (`LESSON-DIGEST:`) and digest-bound `curate_memory_approved` on `http.rs`.
- **R3 (`4392d2ac`, `td3af7748`, F4) + fixture fix (`f3a43bce`)**: Workers `r4efe9fe2` + `r38278f69`, Reviews `r27deb0cf` (`APPROVE WITH NITS`) + `r85703773` (`APPROVE`). Wires D16 `build_role_memory_brief_from_store` into live Hub/Manager prompts, Hub tool, Worker MCP `memory_brief`, and Reviewer blind-review allowlist.
- **R4 (`2b9d44c5`, `t040541e0`, F2 part 1 + F7 + F8)**: Worker `rcd30b6b3`, Review `rbd3eb16a` (`APPROVE WITH NITS`). Enforces FIFO serial stage admission, cap check, and stage/ticket budget in `runs.rs:1063` SQLite transaction; classifies new tables in `project_delete.rs`; adds shared review account (F7) and audited `correct_outcome` (F8).
- **R5 (`1e4ac95c`, `tfa96ef00`, F11+F13+live report+lazy archive+telemetry)**: Worker `r38cd4957` (squashed to `edae3784` for clean cumulative privacy scan), Review `rf38f5145` (`APPROVE`). Adds `StageReviewPlan::blind_initial_view()`, `notify.rs` bridge + deprecated `NotificationOutbox`, lazy 6h idle archive + configurable 15m compaction, live SQLite `collect_stage_report_from_store`, and generic + Claude native Run usage/quota telemetry (`run_telemetry.rs`). Combined R2–R5 (`f3a43bce`) passed host gate **1933 passed / 0 failed** + 55 browser and CI `51395425023`/`51395425154` 9/9 green.
- **Incremental Re-Review Round 1 (`r37a8e3d3`, `9e94f0e9..f3a43bce`)**: Codex `r2311fb75` again hit `Connection failed` (2 wasted corrections); heterogeneous fallback `claude / claude-opus-5-6 / medium` (`r37a8e3d3`) closed F1/F3/F4 and raised 1 remaining P1 blocker **B1** (no HTTP route to authorize/pause/endpoint/revoke/correct stage mode) + **P2-1** (stale `expected_stage_sha` could still escalate healthy gate) -> `REQUEST CHANGES`.
- **R6 (`aefeb0e9`, `t101e5579`, B1+P2-1)**: Worker `r48698c2a`, Task Review `r95f200cb` (`APPROVE`), Targeted Stage 2 Incremental Re-Review `r249d3ef2` (**`VERDICT: APPROVE WITH NITS`**, 0 P0/P1 blockers), host gate **1938 passed / 0 failed** + 55 browser, CI `51405872500`/`51405872606` **9/9 green**, `privacy-scan: clean`.
- **Stage 2 D15 Lessons Retrospective (`14e5c596`)**: Added Lessons 64–68 to `docs/LESSONS.md` and updated `docs/lessons/{lead,worker,reviewer}.md`; `privacy-scan: clean`.

### Three-State Status Summary (Engine Ready / Integrated / Verified)

| Capability | State | Basis |
|---|---|---|
| F1/F5/F6 combined commit, registered checks, stale-request guard, observer receipts | **Integrated** (live route verified) | HTTP/daemon tests (`stage_combination*`, 11/11) + live `GET /api/projects/checks` & `/failure-receipt` on rebuilt `aefeb0e9` |
| F2/B1 FIFO serial admission, local cap, owner-only `/api/stage2/stage/*` routes | **Integrated** (live routes & schema verified) | `stage_admission` (7/7), `stage_control.rs` (3/3 across SQLite reopen) + live `/stage/state` & `/stage/authorize` auth/validation on rebuilt `aefeb0e9` |
| F3/F10 verifiable `review_only` retrospective receipts & digest-bound confirmation | **Integrated** (server; UI page does not yet pass digest) | `stage2_wiring` (16/16); P2-4 UI follow-up noted |
| F4 D16 role-scoped memory brief (Hub, Manager, Worker MCP, Reviewer allowlist) | **Integrated** (live route verified) | `live_memory.rs` (3/3) + live `POST /api/stage2/memory-brief` (`200 OK`) on rebuilt `aefeb0e9` |
| F7/F8 persisted review budget & outcome correction | **Integrated** | Wired through `/api/stage2/stage/*` and `runs.rs` transaction |
| F11 blind-view route filter, F13 `DurableAlert`, lazy 6h archive / 15m compaction, live SQLite stage report caller, `run_telemetry.rs` | **Engine Ready** | Implemented and unit-tested (`143+` hub tests), production callers deferred to Stage 3 |
| F15 5 consecutive real `JobBranch` deliveries without manual merge | **Open EvidenceGap (`0/5`)** | High-risk 2-seat heterogeneity blocked by Codex `review_only` offline; never faked |
| F16/F17 live rebuilt daemon & migration | **F16 Verified / F17 Partially Open** | Rebuilt signed `aefeb0e9` (PID `91137`) live-verified for migrations, MCP control mode, checks, memory-brief, and stage-control auth; live multi-ticket autonomous stage run deferred to supervised Stage 3 |

## Stage 2.5 closeout

2026-12-24 UTC · 63b938d1..7fea0d19 · 两轮独立评审均为 REQUEST CHANGES。首轮接触过部分 Hub 转述，盲审独立性受限；第二轮确认现有 Owner 结算入口和按候选检查 CI 的路径。补充 S25-16，stage_delivery.rs 中固定提交者用于生产 cherry-pick。详见 [路线](docs/superpowers/plans/v5/58-roadmap.md) 与 [D28](docs/superpowers/specs/v5/28-review-sampling.md)。

| 票 | 已合入内容 | 合入 SHA | 现场核对方式 |
|---|---|---|---|
| ta9cc16d9 | 一次性门禁审查与唤醒 | 755f679e | 外部快进，Owner 对账 |
| t41940479 | 宿主准备和重放 | eb407011 | 外部快进，Owner 对账 |
| t95db87e0 | 重放身份与结算 | 8ee33241 | 外部快进，Owner 对账 |
| tff26e53d | 基础设施故障分类 | f4fdee92 | PR #3，待修复后正常结算 |
| tc1fa154b | DSH 完整回复 | 5ce2da35 | 外部快进，Owner 对账 |
| t2b4f2dd4 | Codex 只读连接 | 3d3d3ca1 | 外部快进，Owner 对账 |
| t0d01e28c | Run 用量落库 | 7fea0d19 | 外部快进，Owner 对账 |

- 文档更新前七票均 active，无 pending/running Run。六张快进票逐一核对实际身份、完整 SHA、Run 和 main 祖先关系，再通过 POST /api/tickets/{id}/settle-lead-merge 结算并读回。此处只记录待办，未执行。遇新阻塞保留证据。
- 首票原始分支有外部建分支介入。rfef754ab → 重放 e3ae7fb6 → r09c97188 → g32baab9c，候选 3e26fe57 由宿主合入。检查旧 g26f6fe5f、gb302387c、gd8afc845、g99d071e9，最后一个在旧 PR #2 关闭后仍待批准，禁止直接批准。按 D40 针对可证明已被取代的记录处理，保留失败原貌。不能直接改库或取消顶替完成。
- 历史宿主合并一次，首票未结，之后三次外部快进，F15 连续 0/5。F16 按版本核对；F17 的 Manager 隔离、线程丢失重建、多票终点和进程恢复各自待证。没有真实阶段授权数据时不能把对话暂停当作硬停止。
- 运行快照为 internal_hub、epoch 5、DeepSeek Flash Max。原守护进程来自开发目录，须在切换前复核。Run 遥测已接入，快照时零行，部署后没有新 Run。真实长回复、联网审查、故障分类和遥测留待获批真实任务取证。监督消息数不直接代表干预次数。
- 收尾后交接实际新基线、各票与门禁终态、增量审查、实机验收和回退点、D15 复盘、外部干预和剩余缺口。没有阶段 3 授权。
