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

## Current state (2026-12-22)

Development resumed by the user on 2026-12-22, stage 0 only. Claude is planner, development manager and merge reviewer. The [stage 0 work list](docs/superpowers/plans/2026-12-22-stage0-trusted-baseline.md) is active, [NEXT.md](NEXT.md) holds the authorization and models. The design review is closed, decisions in [D11](docs/superpowers/specs/v5/11-decisions.md).

Baseline before stage 0: `main` code at c0e08461, running daemon on the D36 build. D35 Batch 1, D36, delivery preview (93999ac), trusted privacy gate (f01f223), native candidate push (9232b31), CI evidence (dd3a7aaf) and ticket-bound CI status (c0e08461) are merged and settled. Historical cloud reviews and historical active tickets stay untouched.

Control moved from Codex (epoch 2) to Claude (epoch 3) on 2026-12-22. The user approved deleting the 76 listed historical `target/` folders. Each was rechecked for identity, run state, Cargo tag, contents, links, tracked and open files, then deleted. Listed 197.9 GiB, measured free space rose from 162.0 to 355.9 GiB. All 76 worktrees remain. The unlisted folder of a running Run was not touched.

| Stage 0 budget | Started | Trial limit |
|---|---:|---:|
| Worker | 24 | 24 |
| Review | 19 | 19 |
| Infrastructure faults | 0 | 3 |
| All | 43 | 43 |

- Jobs A `s0-cache-reclaim`, B `s0-maintenance-effect`, C `s0-notify-recovery`, D `s0-ci-speed`, E `s0-remove-weekly-suggestions`, F `s0-worktree-reclaim`, G `s0-disk-limit`, H `s0-ci-split` and I `s0-ci-chrome-updater`: merged, see the [stage 0 archive](docs/handoff/stage0-2026-12-22.md).
- Budget raised from 18, 12 and 30 to 20, 16 and 36 (user, 2026-12-22): F needed a rework and a re-review, and one Review Run was wasted. The user lets the lead decide such raises itself from now on.
- **Stage 0 is complete.** All nine jobs are merged, see the [stage 0 report](docs/handoff/stage0-report-2026-12-22.md). Development waits for the user. Stage 1 has not started.
- Trial job J `s0-trial`, ticket tde778e28: merged, see below. Its code is not in the running daemon, which stays on 4ff36ab5 until the next rebuild.
- Budget raised by the lead from 22, 18 and 40 to 24, 19 and 43 (2026-12-23 UTC): one Run was lost to a wrong Ticket path, and job I removes the cause of the slow macOS browser checks, the updater that Chrome starts.
- r71db8e01 stopped without a commit. The lead had left the test that pins the CI split out of the paths of ticket t2b9fc950. That ticket is cancelled and t47d5f1e0 replaces it.
- On 2026-12-23 (UTC) the lead deleted 27 build folders after the approval of the user and a check of identity, Cargo tag, Run state, tracked and open files: the `target` of the 18 stage 0 Worker worktrees, 8 old gate targets and the `target` of the old integration checkout. Free space rose from 255 to 408 GiB. All worktrees and checkouts remain. Not deleted: the `target` of this checkout, the daemon runs from it, and about 770 older worktrees, which need a list and a separate approval.
- Budget raised by the lead from 20, 16 and 36 to 22, 18 and 40 (2026-12-22): G needed two reworks, and the user approved one more small job H that splits the slowest CI job.
- The lead now waits for Runs, reviews and CI with background waiters instead of the 20-minute check, which stays as a fallback (user, 2026-12-22). Measured before: 12 finished Worker Runs waited about 12 minutes on average for the next step.
- On 2026-12-23 (UTC), after the approval of the user, five more build folders went the same way, three old `target-b1` and the `target` of the two job H Runs. The user wants no more cache cleanups until the disk gets full, then all at once.
- The daemon was rebuilt from the stage 0 code (4ff36ab5), signed and restarted on 2026-12-23 01:26 UTC after the approval of the user, with the page built again. No Run was active. Runs, Tickets and all 783 worktrees are unchanged. The three maintenance jobs ran without a failure, the worktree job only counted. Ledger, program and page from before are under `backups/20261223-stage0` in the state folder. The launchd job is temporary as before, a reboot ends it. The first real vendor Runs on this build are ree9a4450 and r7b38b8b6, see job J.
- t771ac49e and tedcc7a1f stay open although their work is merged. New tests had to move out of files at the 400 KB limit of the privacy scan, so the Worker patches no longer match and both the merge evidence route and a plain close refuse. Nothing was forced. This goes into the stage 0 report.
- Known UI gap, older than stage 0: the devices, mesh, notification, suggestion and skill lists in an open settings window do not redraw after an action. Close and reopen the window to see the result.
- r475938f8 is a wasted Review Run. The lead dispatched it before the local lead branch had moved to the commit under review.
- r13596b78 and rd5f23c2e were cancelled by the lead after about two minutes, because they ran at effort high instead of the user's medium. They count as Worker Runs and left no work.

## Recent jobs

## Stage 0 job J · s0-trial

- baff1233 fix(storage): skip the second walk once the limit is gone

One real Claude Worker Run on the restarted daemon. Seen from outside: the host gave the Run its own build folder under `attempt-build` with `CARGO_TARGET_DIR` set to it, 1.1 GiB of build output landed there, and the worktree has no `target/`. The RunPod variable of the login session does not reach the Worker. The automatic removal, 24 hours after the end of the Attempt (2026-12-23 01:29 UTC), is not seen yet.

The fix: after a trim, `enforce_disk_limit` reads the limit again and skips the second walk if the user has cleared it.

### Merge review verdict — Claude, 2026-12-23 UTC

APPROVE WITH NITS. Worker Claude Sonnet 5.6 medium: ree9a4450. Independent review AGY Gemini Helium high: r7b38b8b6 APPROVE WITH NITS on baff1233, two low nits that follow behavior from before this job and stay open: an error right after removals loses the counts of that pass, and a limit cleared and set again within the last moments of a pass is measured at the next dispatch or hour. Host gate on baff1233: format, Clippy, 1547 Rust tests, protocol, TypeScript, build and 47 browser checks, 0 failed. The Worker reports the new test red without the fix. Exact head baff1233 passed all eight jobs in [51218812429](https://github.com/DustNonStar/polyclave/actions/runs/51218812429), 498 s for the whole run, and [privacy 51218812339](https://github.com/DustNonStar/polyclave/actions/runs/51218812339). Merged by fast-forward.
