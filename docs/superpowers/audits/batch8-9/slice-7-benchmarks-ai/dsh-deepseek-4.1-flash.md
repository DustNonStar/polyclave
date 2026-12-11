# Batch 8→9 Audit — slice-7-benchmarks-ai

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` produced 0 lines; the 3 differing files are all under `docs/`)
- **Vendor / Observed Model / Effort**: `unknown (host preflight)` / `unknown (host preflight)` / `n/a`
- **Network Access Observed**: `no` (no web_fetch, no web_search, no external command; all evidence comes from the read-only checkout)

## Executive Summary

- **The five historical documents have been largely absorbed, and the absorption is verifiable in code, not just in prose.** Orca's six stage-1 borrowings (orphan guard, process start-time identity, three-value liveness, per-turn token, idempotent submit, retry cap), herdr's "unknown does not prove completion", Paseo's worktree lifecycle, zeroshot's SHA guard and AionUi's skills view all have concrete implementations today (`polyclave-os/src/unix.rs:490`, `lib.rs:431`, `polyclave-adapters/src/mcp.rs:87,625`, `polyclave-core/src/classify.rs`, `worktree.rs:247`, `polyclave-adapters/src/lib.rs:755`). The one stage-2 item the Orca note queued and never landed is `codex app-server`.
- **No crate swap in this repository clears the plan's hard ≥300 net-deleted-LOC bar with acceptable risk.** Ten candidates were measured; the three that could plausibly clear it (`acp.rs` 1,582; `scm.rs` 2,036; the process-enumeration half of `polyclave-os`) all carry R1- or sandbox-relevant behaviour that cannot be delegated to a crate. The seven that are cleanly replaceable delete 40–250 lines each and fail the bar on arithmetic. **The real LOC win is deleting Polyclave's own paused features (1,634 production lines still routed), not swapping dependencies.**
- **No vendor-CLI duplication found for isolation, worktree, review, resume, subagent or commit.** All four vendors are driven with `uses_host_staging: true` (`polyclave-adapters/src/lib.rs:65,74,83,92`), the host owns isolation, and vendor `--resume`/`session/load` is reused rather than reimplemented. The single genuine duplication is Polyclave's *own*: three copies of "make node_modules reachable from a fresh worktree" exist, and the fourth path (the Worker's attempt worktree) is missing.
- **The highest-ROI AI-first gap is not a new feature: it is one existing helper not being called on one code path.** The per-job rework documented across 8.2–8.4c ("Workers of every vendor cannot run tsc, build or browser tests … cost a fix or CI round in every UI job", `HANDOFF.md:1254`) is fixable by moving a 55-line helper that already exists (`pr_gate.rs:1095-1149`) and is already copy-pasted in `scripts/lead/gate.sh:14`. The Worker Seatbelt profile already allows the read (`claude.rs:639`), so no sandbox change is needed.
- **S0 fact pack's production/test LOC split is wrong by ~18k lines** (production ≈47.9k, not 29,773; `hub_api/http.rs` is reported as 19 production lines and is 2,247). The plan header's own "~48k" and my measurement agree with each other and disagree with the pack. This changes no severity in this slice, but every percentage-of-code claim derived from the pack (including the ≥300-LOC bar's denominator) is unusable as published.

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P2 | test-evidenced | novel | `docs/superpowers/audits/batch8-9/fact-pack.md:14` | Fact pack understates production Rust by ~18k lines (6 files account for 13,176); `hub_api/http.rs` reported as 19 prod lines is 2,247 |
| F2 | P2 | static-inference | novel | `crates/polyclave-core/src/worktree.rs:247` | Worker attempt worktrees never get the `node_modules` link that `pr_gate.rs:1095` and `gate.sh:14` already implement; every UI job pays a fix/CI round |
| F3 | P2 | test-evidenced | novel | `crates/polyclave-hub/src/repo_tools.rs:267` | A malformed review report is discovered only after the Run ends; no corrective re-ask, so a format miss costs a whole Run (`rd0114b4d`) |
| F4 | Cut | test-evidenced | known | `crates/polyclave-hub/src/council.rs:1`, `evolution.rs:1`, `triage.rs:1`, `curation.rs:1`, `crates/polyclave-mesh/src/lib.rs:1` | 1,634 production lines of paused/never-used features stay routed; larger than any crate swap available in the repo |
| F5 | P2 | static-inference | novel | `crates/polyclave-store/src/schema.sql:20`, `crates/polyclave-store/src/hub.rs:110` | Decision 40's notebook/compaction is entirely absent: no notebook, no `hub_summaries`, no token estimator; `rolling_summary` is written as `""` and never updated |
| F6 | P2 | static-inference | novel | `crates/polyclave-hub/src/pr_gate.rs:1037` | Two host-check implementations (gate runner + `scripts/lead/gate.sh`) and nothing records a `host_run`; T3 Code's `step` primitive is the missing idea |
| F7 | P2 | test-evidenced | known | `HANDOFF.md:1384,1429,1492,1281` | Four Windows-only defects in the 8.2–8.4c window, each costing a CI round trip plus a hand fix; the pattern (open-file rewrite, `\\?\` prefix, copy-vs-link) is repeatable |
| F8 | Cut | static-inference | novel | `crates/polyclave-proto/src/dto.rs:44-49` | Four `ReviewMode` variants and two review systems for one user; the blind-round variants exist to compensate for the missing report self-heal (F3) |

## Prioritized Action List

- **Must fix before Batch 9 (P0/P1)**: none. This slice found no P0 and no P1 in its scope.
- **Fold into Batch 9 design**: F5 (notebook/compaction is Batch 9 Task 2 — the finding is that `rolling_summary` must be deleted rather than filled, and that no token estimator exists to trigger compaction), F2 (the Worker verification path; closes agenda item 13a with an existing mechanism), F3 (report self-heal; makes `valid_review` actionable instead of advisory), F6 (host gate as a recorded step; closes agenda item 1 and the undesigned item 17).
- **Cut / Simplify**: F4 (1,634 production lines: `council` 563, `evolution` 417, `triage` 219, `curation` 44, `mesh` 391), F8 (two of four `ReviewMode` variants + `council` as a second review system), plus the duplicate worktree helper named in F2 (keep one of `pr_gate.rs:1095-1149` / `gate.sh:14`).
- **Defer**: F7 (the Windows defect pattern — worth a checklist in the reviewer playbook, not code), F1's fact-pack regeneration (coordinator-owned; needed before the synthesis pass so the ledger's LOC denominators are right).

## Callers

- **Coverage Declaration**:
  - Full read: `docs/superpowers/research/2026-11-24-prior-art-and-direction.md` (112 lines), `docs/superpowers/research/2026-11-24-t3-probe-results.md` (185), `docs/superpowers/research/2026-11-25-orca-comparison.md` (68), `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md` (306), `docs/superpowers/research/2026-12-02-agent-credential-and-isolation-comparison.md` (220), `Cargo.toml` (19), `apps/polyclave-app/ui/package.json` (20), `HANDOFF.md:1122-1500`.
  - Full read, supporting: `docs/superpowers/plans/2026-12-09-batch8-9-full-audit.md` (257), `docs/superpowers/audits/batch8-9/fact-pack.md` (389), `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md` (items 1–22), `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:190-271` (decisions 40–49), `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md` (headings and Task 1–2 titles only).
  - Code: targeted read of `polyclave-os/src/{lib,unix,windows}.rs`, `polyclave-adapters/src/{lib,acp,mcp,codex,claude}.rs`, `polyclave-hub/src/{scm,repo_tools,cli_provider,api_provider,pr_gate}.rs` (regions), `polyclave-store/src/{lib,writer,hub,attempts,schema.sql}`, `polyclave-core/src/{worktree,classify}.rs`, `polyclave-proto/src/dto.rs`, `bins/polyclaved/src/setup.rs`, `scripts/lead/gate.sh`, `apps/polyclave-app/ui/src/{api/sse.ts,views/elements.ts}`.
  - Grep-only: `Cargo.lock` (versions cross-checked against the fact pack), `PLAN-ISSUES.md` (open-item headings and the six entries quoted below), `docs/superpowers/reviews/**` (only the one named file was read).
  - Not touched: every other slice's code scope (daemon routes and `hub_api` tests, UI views beyond the two files above, the Tauri shell, mesh internals) and all test files, per the plan's grep-only rule for tests.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: this slice inspects *product direction and mechanism boundaries*, so its entry points are the dependency manifests (`Cargo.toml` workspace members, `ui/package.json`), the cross-crate seams a deletion would cut (`polyclave-hub → core/adapters/store`, `polyclave-store → polyclave-os`, `bins/polyclaved → every crate`), and the three "who may decide this" surfaces — `hub_api/tools.rs` (Hub MCP), `lead_mcp_tools.rs` (lead MCP), `adapters/src/mcp.rs` (Worker MCP, 8 tools). No auth surface was modified or proposed for modification; the wishlist below adds no tool to any of the five auth faces in D4.

## Safety constraints

- **Non-Cuttable Invariants Audit** (plan §1.3, six items):
  1. **R1/R3 and Attempt isolation** — untouched by any recommendation. F2 *strengthens* it (a Worker that can run `tsc`/`test:browser` produces a verifiable result instead of a `needs_review`); F6 turns the host gate into a recorded artefact at `result_sha` instead of a human's word. Nothing here weakens `classify_run`, the append-only mirror, or per-Run base refs.
  2. **Git red lines** — untouched. The wishlist adds no writer, no force-push path, no history rewrite; `expectedHeadOid`/`expected_head_sha` CAS remains the only merge-authorising mechanism.
  3. **Sandbox fail-closed and credential isolation** — F2 requires **no** sandbox relaxation: `claude.rs:639` already emits `(allow file-read*)` followed by an explicit deny list, and `read_only_paths` is an existing profile input (`claude.rs:83,331-349`). The node_modules entry is a read-only symlink into the user's checkout; a write through it is still refused by the write-root rules, and `prepare_ui_node_modules` refuses a lockfile mismatch. I explicitly recommend **against** agenda 13a's "host-side `tsc` before done" alternative, because it puts UI verification back in a human's hands.
  4. **Five auth faces** — untouched; no route, tool, IPC command or mesh endpoint is added by this report.
  5. **Untrusted-data boundary** — F3 is the only change that touches a prompt boundary, and it *narrows* it: the corrective re-ask quotes only the host-computed deficit (`missing_sections`, absent verdict line), so nothing from the untrusted report becomes an instruction.
  6. **`0600`/`0700` + privacy scan** — untouched. This report contains no local absolute path, user name, e-mail or secret-shaped literal.
- **Verification of Plan's "To-Verify" Claims** (slice-relevant only):
  - `D8b`: "`claude`/`agy`/`dsh` 的 Seatbelt 硬编码 `allow_network: true`（`claude.rs:429,602-617`）" — **confirmed**. `claude.rs:429` sets `allow_network: true` for the Worker profile; `claude.rs:353` sets `false` for the host-check/reviewer profile; `claude.rs:596-616` gates bind/inbound and outbound on that flag; `codex.rs:52-58` passes `sandbox_workspace_write.network_access=false`. Consequence, verified: **a per-Run offline switch for claude/agy/dsh Workers does not exist and cannot be added naively** — a Worker must reach its own vendor API on 443 to run at all. The 8b protocol (prompt-level prohibition + self-report) is therefore the only honest option, and my own "Network Access Observed: no" is a self-report, not an enforced fact.
  - Credential doc's Lead note (`2026-12-02-…comparison.md:9`): "『仅通过 cc-switch 共享 skills』一说未经核实，实际是 Polyclave 自己把用户的 `skills` 目录同步进各厂商隔离 home" — **confirmed**. The mechanism is `polyclave-adapters/src/lib.rs:373-396,755-800` (`sync_isolated_skills_dir`), a copy-and-prune, with no cc-switch dependency anywhere in `Cargo.toml`.
  - DeepSeek review (2026-11-29) claims **refuted by today's tree**: "根目录没有 `LICENSE`" → `LICENSE` exists and `license = "MIT"` is set in `Cargo.toml:18` and `ui/package.json:4`; "无安装包 / 要装 Rust + Node 26 先 build UI" → `polyclaved setup`, `scripts/package-cli.sh`, `packaging/homebrew/polyclave.rb` and `docs/CLI-QUICK-START.md` all exist (8.4c). Its "key 不可替代部分只有约 1,500 行" is **partial**: the R1 chain is bigger today (`mirror.rs` 1,391 prod + `classify.rs` 134 + `scope.rs` 324 + `stage.rs` 269 ≈ 2,118), and `classify.rs` is 134 production lines as a file (the review's "70 行" referred to the `classify_run` function).
  - Plan §2.2's "报告软上限 ≤ 24 KiB" — **superseded** by this dispatch (cap removed, 128 KiB host limit), noted only so the coordinator does not reject a report for length.

## Frequency claims

Process slice, so per §6 the second form applies (rework frequency, fallback triggers, manual-intervention statistics), plus the LOC ledger the ≥300-LOC bar depends on.

**Runs in the audited window** (`HANDOFF.md:1122-1500`, 30 distinct Run ids):

| Class | Count | Run ids / anchors |
|---|---:|---|
| Runs dispatched in window | 30 | distinct `r…` ids between `HANDOFF.md:1122` and `:1500` |
| Blocked / no-op Runs (zero code produced) | 6 | `rb9a7dac1`, `r95926195` (`:1368`); `rbdfea9a9`, `r8eaeea14`, `r9a3ea095` (`:1458`); `r5ef10e78` claimed a PLAN-ISSUES item and committed nothing (`:1247`) |
| Runs ending `needs_review` because the Worker could not run host-level checks | 2 | `r1c899001`, `r8c6c3309` (`:1229`) |
| Run whose result had to be taken from the mirror after a sandbox hang | 1 | `r72eb1bb0`, hung twice at 0 % CPU for 20+ min (`:1280`) |
| Ticket budgets extended because of the above | 2 | `t3cfea7fb` 6→8 (`:1368`), `t45b417fe` 6→8 (`:1458`) |
| Review Runs per job | 1–2 | `rb321c6e5`; `r4337a2c7`; `rbcc14cf7`+`rc79a07fa`; `r56380ba4`; `rc37863f9`; `r246e47d7` |
| Windows-only fix commits authored to satisfy CI | 4 | `dd80e01` (`:1384`), `8f480e7` (`:1429`), `1ee14dc` (`:1492`), `6d7f627` (`:1281`) |

**Derived frequency**: 9 of 30 Runs (30 %) produced no usable result, all nine traceable to a sandbox capability gap, a schema/instruction mismatch, or a payload that was derived instead of captured. Owner-side datum: the agenda (`2026-12-08-pre-batch9-audit-agenda.md:8`) records "about 18 [merge-reviewer] touchpoints in roughly 45 minutes, of which 3 were real user decisions" for a single job (gate-cleanup).

**LOC ledger used by F1/F4/F6/F8** (production lines; boundary = the last standalone `#[cfg(test)]` immediately followed by `mod tests`, i.e. the rule the fact pack *should* have used):

| Unit | Production LOC | Note |
|---|---:|---|
| Rust total (fact pack, reproducible) | 108,319 | `wc -l` over all `.rs` |
| Rust production, measured | ≈47,905 | remainder: 20,112 inline-test regions + 24,315 in `*tests*.rs` module files + 16,889 standalone test files |
| Fact pack's claimed production | 29,773 | understates by ≈18,100 |
| `polyclave-hub` | 15,612 | fact pack says 8,065 |
| `bins/polyclaved` | 8,024 | fact pack says 4,200 |
| `polyclave-store` | 7,167 | fact pack says 4,332 |
| `polyclave-core` | 5,858 | fact pack says 2,837 |
| `polyclave-os` | 4,262 | fact pack says 3,322 |
| UI `src` (`.ts/.tsx/.css`) | 7,264 | fact pack; `i18n.ts` alone 1,423, `motion/pet-stage.ts` 437 |

## Findings

### F1 [P2] [test-evidenced] [novel] S0 fact pack's production/test LOC split is systematically wrong by ~18k lines

- **Location**: `docs/superpowers/audits/batch8-9/fact-pack.md:14` (aggregate) and `:32-53` (per-file table); contradicted by `docs/superpowers/plans/2026-12-09-batch8-9-full-audit.md:7`.
- **Problem / Drift / Redundancy**: the pack's per-file split appears to be computed as "production = lines before the *first* `#[cfg(test)]`". That rule breaks whenever a `#[cfg(test)]`-gated struct field or helper precedes `mod tests`. Six files account for 13,176 lines of the gap:

  | File | Fact pack "prod" | Measured prod | Delta |
  |---|---:|---:|---:|
  | `crates/polyclave-hub/src/pr_gate.rs` | 1,028 | 6,098 | +5,070 |
  | `bins/polyclaved/src/hub_api/http.rs` | 19 | 2,247 | +2,228 |
  | `crates/polyclave-hub/src/branch_cleanup.rs` | 127 | 1,969 | +1,842 |
  | `crates/polyclave-store/src/stage2.rs` | 332 | 2,336 | +2,004 |
  | `crates/polyclave-core/src/runs.rs` | 217 | 1,755 | +1,538 |
  | `crates/polyclave-hub/src/cli_provider.rs` | 931 | 1,425 | +494 |

  The plan's own header ("纯生产约 48k、测试约 60k") matches my measurement (≈47.9k) and contradicts the pack it dispatched. A second, smaller artifact: the pack reports "**Agent MCP (`hub_api/tools.rs`, 0 tools)**", while the Worker-facing MCP surface is 8 tools defined in `crates/polyclave-adapters/src/mcp.rs:702-777` (`memory_brief`, `memory_search`, `commit_and_stage`, `submit_result`, `report_blocked`, `report_progress`, `consult`, `memory_propose`) — the pack looked in the Hub's own tool module, not the Worker's.
- **Action & Blast Radius**: the coordinator regenerates the split before synthesis, using the `mod tests` boundary (reproducible: for each `.rs`, take the last standalone `#[cfg(test)]` line immediately preceding `^mod tests`, subtract it from `wc -l`, then exclude `*tests*.rs` module files and `tests/` directories). No production code changes. Blast radius: every D2 module-complexity budget table and every D8 "% of code removed" claim in this batch. The ≥300-LOC absolute bar itself is unaffected, but the per-file denominators are, which is why three candidates in the 8a.2 ledger are graded "borderline" rather than "clear".

### F2 [P2] [static-inference] [novel] Worker attempt worktrees never get `node_modules`, although the mechanism exists twice in-repo

- **Location**: `crates/polyclave-core/src/worktree.rs:247` (`prepare_attempt`), missing call; implementations that already exist: `crates/polyclave-hub/src/pr_gate.rs:1095-1149` (`prepare_ui_node_modules`, called at `:1867`) and `scripts/lead/gate.sh:14`.
- **Problem / Drift / Redundancy**: the same lockfile-guarded read-only symlink is written twice — once for reviewer/host-check worktrees in Rust, once inline in the lead's shell script — and is absent from the one path that needs it most, the Worker's attempt worktree. The consequence is documented, not inferred: `HANDOFF.md:1254` ("Workers of every vendor cannot run tsc, build or browser tests (no node_modules in the sandbox), which cost a fix or CI round in every UI job"), `HANDOFF.md:1134`, `PLAN-ISSUES.md:1077` and agenda item 13a. In the audited window this produced two CI rounds in 8.2 job A (`531aa99` HTTP-cache and modal-reopen; `41021e5` `main.chat` vs `main.conversation`) and two `needs_review` Runs in job B (`r1c899001`, `r8c6c3309`, `HANDOFF.md:1229`). No sandbox change is required: `claude.rs:639` already emits `(allow file-read*)` with an explicit deny list, and `read_only_paths` is an existing profile input used by the host-check profile.
- **Action & Blast Radius**: move `prepare_ui_node_modules` into `polyclave-core/src/worktree.rs` and call it from `prepare_attempt` (and from `pr_gate.rs:1867` and `gate.sh:14`, collapsing three copies into one), keeping the lockfile-equality refusal. Blast radius: ~55 lines moved, one new field on the attempt-workspace struct, and one existing test (`ui_host_checks_reuse_matching_node_modules_and_fail_when_missing_or_stale`, `pr_gate/tests.rs:6325`) becomes a shared fixture. Risk to check before shipping: a Worker could write *through* the symlink into the user's checkout — refused today by the write-root rules for every vendor and by `workspace-write` for codex, but this must be asserted by a test on both platforms (`needs-host-verification`).
- **Host Verification Command**（required for `needs-host-verification` items）: `cargo test --locked -p polyclave-hub ui_host_checks_reuse_matching_node_modules -- --nocapture`, then a macOS + Windows run of the same assertion against `worktree.rs::prepare_attempt`.

### F3 [P2] [test-evidenced] [novel] A malformed review report costs a whole Run because nothing re-asks

- **Location**: `crates/polyclave-hub/src/repo_tools.rs:267` (`valid_review`, computed only when the Run view is built); `crates/polyclave-store/src/attempts.rs:125` (`parse_review_report_verdict`); reviewer dispatch in `crates/polyclave-hub/src/pr_gate.rs:1721-1867`.
- **Problem / Drift / Redundancy**: `submit_result` accepts arbitrary report text; the host computes `valid_review`/`missing_sections` **after** the Turn has ended, and no path re-dispatches the reviewer with the validator's complaint inside the same Run. Plan §2.2 states the operational consequence for this very audit ("`submit_result` 不会拒收无效格式 … 协调者必须…逐份校验…不合格则使用该切片 Ticket 预算重跑"), and the agenda records a real instance: `rd0114b4d` returned the wrong verdict words, so `valid_review` came back false (`2026-12-08-pre-batch9-audit-agenda.md:31`). T3 Code's `agent(name, { returns: Schema })` — probe-verified to correct a non-conforming answer twice before giving up (`2026-11-24-t3-probe-results.md:85`) — is exactly the mechanism Polyclave lacks.
- **Action & Blast Radius**: when a `review_only` Turn settles with `valid_review = false`, the host sends one corrective message into the same session (`--resume`/`session/load`) quoting only the machine-computed deficit, and re-validates once; a second failure settles as it does today. Blast radius: one branch in the reviewer executor plus a store read. It makes `valid_review` load-bearing instead of advisory, so the coordinator's manual pre-check step (plan §2.2 item 2) can be deleted. Must not weaken R1: a corrective re-ask may never accept a report that fails the machine check.

### F4 [Cut] [test-evidenced] [known] 1,634 production lines of paused or never-used features remain routed

- **Location**: `crates/polyclave-hub/src/council.rs` (563 prod), `evolution.rs` (417), `triage.rs` (219), `curation.rs` (44), `crates/polyclave-mesh/src/lib.rs` (391); routes at `bins/polyclaved/src/hub_api/http.rs:171-174` (`/councils`, `/councils/{id}/resolve`), `:214-221` (`/evolution/*`), `:2018-2019` (`/mesh/health`, `/mesh/dispatch`), and `:837` (`triage`).
- **Problem / Drift / Redundancy**: the 2026-11-29 DeepSeek review recommended freezing mesh, evolution and one of the two review systems; eight batches later all three are still routed and still carry tests. None appears in the 8.2–8.4c window. `evolution`'s embedding is a 128-dimension hashed trigram count and `PRODUCT.md` says not to call it semantic search (deepseek review §5.3), while spec decision 25 still commits to replacing it with a real embedding model. For a single-user MIT tool (§1.1) this is pure carrying cost, and — see F5 — it is bigger than any dependency swap available in this repository.
- **Action & Blast Radius**: delete `council.rs` (563) once F5's notebook exists (the notebook is what a "second deliberation brain" stood in for), delete `evolution.rs` (417) plus the `/evolution/*` routes unless decision 25 is actually scheduled, delete `triage.rs` (219) once `/api/attention` carries its job, delete `curation.rs` (44), and delete `polyclave-mesh` (391 plus 244 inline test lines and 3 routes) unless a two-machine run is scheduled — the review's "从未两机实跑" claim is not contradicted by anything in the window. Blast radius: 4 modules, 7 routes, ~1,900 total lines including tests, and one UI surface if `/evolution` is visible. D2 owns the reachability proof; slice 7 records it because it is the quantitative answer to "what would you delete instead of swapping crates".

### F5 [P2] [static-inference] [novel] Decision 40 (notebook + compaction) is absent, and the field it was going to fill is written empty

- **Location**: `crates/polyclave-store/src/schema.sql:20` (`rolling_summary TEXT NOT NULL DEFAULT ''`), `crates/polyclave-store/src/hub.rs:110` (inserted as `""`), `crates/polyclave-proto/src/dto.rs:294` (wire field); spec at `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:194-213`; Batch 9 Task 2 at `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:89`.
- **Problem / Drift / Redundancy**: `grep -rn "notebook" --include=*.rs --include=*.sql --include=*.ts` returns zero hits outside `docs/`; `hub_summaries` and `search_session_history` do not exist; and there is **no token/context estimator anywhere in production Rust** (`grep -rn "context_window|estimate_tokens|max_context|token_budget"` → 0 non-test hits), so the spec's trigger — "estimated context exceeds 60 % of the target model's window" — has nothing to hang on. `sessions.rolling_summary` is created empty, selected in four places and never written. Consequence: a model swap loses the session, which is exactly the property decision 40 exists to guarantee, and Batch 9 Task 2 inherits a schema field that must be removed or filled, never left as is.
- **Action & Blast Radius**: Batch 9 Task 2 as planned, plus two corrections this slice can evidence: (a) delete `rolling_summary` rather than defining it as the newest summary — one source of truth (`hub_summaries.covers_through_msg_id`) is enough, and the wire field currently ships an always-empty string to the UI; (b) a compaction trigger needs a token estimate first, and a per-vendor characters/4 heuristic calibrated against observed usage is cheaper than a tokenizer dependency and adequate at a 60 % threshold. Blast radius: one schema migration, `dto.rs`, four `SELECT` sites, `proto.ts` regeneration. No R1 surface touched.

### F6 [P2] [static-inference] [novel] Two host-check implementations and no recorded `host_run`

- **Location**: `crates/polyclave-hub/src/pr_gate.rs:1037-1094` (`RealHostCheckRunner`, `ci_aligned()`), `scripts/lead/gate.sh` (23 lines), `crates/polyclave-store/src/test_results.rs` (a `host_run` source exists), `PLAN-ISSUES.md:1077`.
- **Problem / Drift / Redundancy**: the same gate (fmt, clippy, workspace tests, proto consistency, tsc, build, browser) is encoded twice — as `HostCheckCommand`s in the gate runner and as a shell script the lead runs by hand per branch — and `PLAN-ISSUES.md:1077` records that "`host_run` exists only as a test-result source; nothing runs it". Agenda item 1 states the same ("recorded as left to the host gate and CI, but nothing runs them automatically") and item 17 says the design is still missing. T3 Code's `step` primitive (a recorded, resumable, non-replayed code step, probe-verified across `kill -9` scenarios: `2026-11-24-t3-probe-results.md:159-177`) is the idea Polyclave is missing, and it is not a crate.
- **Action & Blast Radius**: when a Run reaches `done`, run the configured gate commands in a fresh worktree at the exact `result_sha` through `RealHostCheckRunner`, record them as `host_run` (`test_results.rs` already has the source), and feed a failure back into the same Run as a correction; the commands come from a per-repo setting. Delete `scripts/lead/gate.sh` and the lead's manual accept step. Blast radius: one call site, one setting, one existing store write path, and the `AGENTS.md` rule-3 wording ("the lead runs them by hand"). Honest cost: host gate time moves from a human's spare moment onto the machine, which is the point.

### F7 [P2] [test-evidenced] [known] Windows-only defects are found at CI time, four times in one window

- **Location**: `HANDOFF.md:1384` (`dd80e01`: `std::fs::canonicalize` keeps the `\\?\` verbatim prefix), `:1429` (`8f480e7`: `write_private_file` on an open `daemon.log` → `os error 32`), `:1492` (`1ee14dc`: same class in `lock_host`), `:1281` (`6d7f627`: Windows copies credential files, Unix links them).
- **Problem / Drift / Redundancy**: four fix commits in the 8.2–8.4c window exist only to make Windows CI green, each discovered after a full CI round trip and each authored by the merge reviewer rather than a Worker (no Worker can see Windows). The pattern is narrow and repeatable: (a) truncating or rewriting a path another process holds open, (b) `std::fs::canonicalize` instead of `polyclave_os::canonical_real_path`, (c) copy-vs-link credential assumptions. The fact pack's own flaky anchor (`cli_daemon_lifecycle.rs:151`, `daemon.rs:114`, `os error 32`) belongs to the same first class.
- **Action & Blast Radius**: not a code change — three lines in the reviewer playbook and in `docs/lessons/worker.md` when it exists ("never truncate before writing; append when the file may be held"; "always `canonical_real_path`, never `std::fs::canonicalize`"; "a test that expects a credential file to vanish holds on Unix only"), plus a grep-only review flag for `std::fs::canonicalize` outside `polyclave-os`. Blast radius: documentation; zero code. Recorded because the cost is a whole CI cycle plus a hand fix, four times.

### F8 [Cut] [static-inference] [novel] Four `ReviewMode` variants and two review systems for one user

- **Location**: `crates/polyclave-proto/src/dto.rs:44-49` (`Off`, `DailyHeterogeneous`, `TokenSaverBlind`, `MilestoneCrossReview`), dispatch branches at `crates/polyclave-hub/src/pr_gate.rs:1731-1763,1854-1867`, `crates/polyclave-hub/src/council.rs:1` (563 prod plus two routes).
- **Problem / Drift / Redundancy**: the review-mode ladder compensates for two different deficits at once — reviewer cost (`TokenSaverBlind`) and reviewer reliability across rounds (`MilestoneCrossReview`). F3 removes part of the second reason (a self-healing report makes one round trustworthy), and `council` re-asks the same question ("ask several models, then decide") that the PR Gate plus the Hub already answer. The DeepSeek review reached the same conclusion ("四档砍到 2 档", "Council 与 PR Gate 二选一") and it was not adopted; the argument survives independently of that review's market reasoning, because for a single user the cost is configuration ambiguity rather than lost users.
- **Action & Blast Radius**: reduce to `Off | Heterogeneous` in `dto.rs` and delete the two blind-round branches plus their notes, keeping one seat-count rule (1, or 2 when high-risk, `pr_gate.rs:1310-1333`). Blast radius: `dto.rs`, `proto.ts` regeneration, `pr_gate.rs` branches, the UI select options, and `role-presets-review-modes.mjs`. If the user prefers to keep `council` (a direction question, not mine to settle), then delete the two modes and keep council — but not both.

## External Benchmarks (8a)

### 8a.0 Evidence boundary

Everything below comes from the five in-repo documents and this repository's own code. **No external page was fetched** (offline slice). Therefore: (i) every claim about what Orca/T3/Paseo/herdr/PraisonAI/AionUi/vibe-kanban *are* is quoted or paraphrased from the five documents; (ii) every claim about a **Rust or npm crate's maintenance status, API surface or capability** is marked `needs-online-verification`; (iii) every Polyclave claim is a `file:line` in this tree.

### 8a.1 Delta versus the five historical documents

**Absorbed well (verified in code, not merely claimed in prose)**

| Idea, source | Polyclave implementation | Grade |
|---|---|---|
| Orphan guard: the agent's process group dies with the host (Orca `provider-group-orphan-guard.ts`; orca-comparison §4.1) | `polyclave-os/src/unix.rs:490` `guard_parent`, `lib.rs:375` `supervisor_exec_entry`, `lib.rs:431` `exclude_old_supervisor` | absorbed |
| Identity by process start time, not command line (Orca) | `ProcessIdentity` plus `list_macos_processes`/`proc_bsdinfo` start time, `unix.rs:611` | absorbed |
| Three-value liveness — alive / exited / unconfirmable, and unconfirmable never auto-retries (Orca) | `polyclave-core/src/recovery.rs`; `unix.rs:903` `process_cmdline_if_in_scope` returning `Option`; `cli_provider.rs` `TurnStalled` | absorbed |
| One host tool token per Turn, invalidated when the Turn ends (Orca) | `polyclave-adapters/src/mcp.rs:87` `auth()` → `ActiveTurn`, `:520` `active()` | absorbed |
| Duplicate submit is idempotent (Orca `duplicate: true`) | `mcp.rs:548` `receipt()`, `:625` `same_receipt()` | absorbed |
| Retry cap → human (Orca three-strike breaker) | `MAX_REVISE_ROUNDS = 2` plus escalation (`pr_gate.rs:27`), Ticket `max_runs` (`MAX_TICKET_RUNS = 20`, `store/lib.rs:46`) | absorbed |
| "`unknown` does not prove completion" (herdr) | `polyclave-core/src/classify.rs` — unreadable ⇒ `Interrupted`, never `Done` | absorbed, and stronger (it refuses settlement, not just reporting) |
| Worktree lifecycle and setup hooks (Paseo) | `worktree.rs:247` per-Attempt worktree, staging bare repo, `shared_cargo_target_dir` (`:55-70`) | absorbed, stricter (a new Attempt generation instead of reuse) |
| Reviewer verdict bound to the exact head (zeroshot) | `pr_gate.rs` `submit_review`, `expected_head_sha` in `approve_pr_gate`, `scm.rs` `push_verified_sha` CAS | absorbed |
| Per-session skills view (AionUi) | `polyclave-adapters/src/lib.rs:373-396,755-800` `sync_isolated_skills_dir` | absorbed (copy-and-prune instead of a symlink view) |
| Structured conclusions from a reviewer CLI (zeroshot; T3 probe §2.4) | `agy --json-schema`, `codex --output-schema`, `claude --json-schema` captured in the adapters; host re-validates report sections | partially absorbed — validation exists, the retry does not (F3) |
| Executor driving each vendor CLI (vibe-kanban) | `polyclave-adapters` four vendors plus `VendorCapabilities` (`lib.rs:48-92`) | absorbed |

**High-value gaps still unabsorbed**

1. **`codex app-server`** (orca-comparison §2 and §4 "后续阶段"). Still one `codex exec` per Turn (`crates/polyclave-adapters/src/codex.rs:40-44`, `exec` plus optional `resume`). Orca's reason for `app-server` was a trustworthy end-of-turn signal (`turn/completed`) instead of screen or exit inference; Polyclave instead built a full activity-liveness watchdog (`cli_provider.rs:895-1150`). The deferred evaluation was never done, and it is now directly relevant to Batch 9 agenda item 22 (persistent per-vendor sessions with prompt-cache reuse): a long-lived `app-server` thread is the cheapest way to get cache hits for read-only review sessions. `needs-online-verification` for current `app-server` stability.
2. **Schema-retry loop** (T3 `returns: Schema`, two corrective attempts). See F3.
3. **`.worktreeinclude`-style untracked-file carrying** (Paseo). See F2 — Polyclave solved it three times for itself and not once for the Worker.
4. **A recorded deterministic `step`** (T3). See F6.
5. **Approval bridging for interactive tools** (vibe-kanban `ExecutorApprovalBridge`). Deliberately not absorbed (decisions 17/19); the credential comparison §4.4 reached the same conclusion. **Explicitly reject**: unattended throughput is the product.

**What looks better or simpler today (versus both the documents and the plan's own assumptions)**

- **Polyclave is 47.9k production lines doing what Orca/T3/Paseo do in roughly ten times the code.** That ratio is now a *positive* for a personal MIT tool (§1.1): no marketplace, no relay, no mobile app, one runtime UI dependency (`qrcode-generator@2.0.4`) and three dev dependencies, and the page still makes no external request. The 2026-11-29 review recommended shrinking further (drop Windows, freeze UI ambition, ship a `polyclave-verify` binary); that advice was written for a product seeking users, and §1.1 removes the premise. **Its LOC half survives**: 1,634 production lines of paused features (F4), a 1,423-line `i18n.ts` and a 437-line `pet-stage.ts` are carrying cost with no single-user payoff. The honest summary is that the DeepSeek review was right about *what to cut* for the wrong reason.
- **The 2026-11-29 review's market conclusions are moot and one technical conclusion is refuted.** `LICENSE` and MIT metadata exist; packaging exists (`scripts/package-cli.sh`, `packaging/homebrew/polyclave.rb`, `docs/CLI-QUICK-START.md`); "0 users" is the design goal; and "the differentiated part is ~1,500 lines" understates the R1 chain (≈2,118 production lines today).
- **The 2026-11-24 T3 probe's central finding was absorbed and generalised.** "In the same macOS user, nothing inside T3 stops an agent that can execute commands from forging your messages" led to a *host-owned* trust model: per-Turn tokens, host staging (`uses_host_staging: true` for all four vendors), and mirror-tip verification. T3's `createdBy`/`creationSource` marking was rejected as insufficient — correctly, since the probe showed imported history also reports `createdBy = user`.
- **The 2026-11-25 Orca comparison's "明确不采纳" list is still honoured**: no mirroring of user agent configs, no private usage endpoints or account rotation, no push payloads through a third-party gateway, no model-driven scheduling. Verified: only `skills` are synced (`lib.rs:373-396`), usage is read locally (`usage.rs`), notifications are local (`notify.rs`).
- **The 2026-12-02 credential comparison's positioning still holds**, with one correction: its "Polyclave" row claims agy/dsh host Seatbelt — true — but the proof that vendor sandboxes were insufficient is a single batch note (`agy acp --sandbox` not confining writes, batch 6A Task D), and that evidence lives only in prose. `needs-host-verification` if anyone ever wants to relax decision 19. Its §4.1 recommendation (deny reads of `~/.ssh`, `~/.aws`) is already implemented via `ALWAYS_DENIED_HOME_SUBPATHS` (`claude.rs` deny-list construction around `:560`).

### 8a.2 Crate / dependency replacement ledger (hard bar: net ≥300 deleted LOC)

Every candidate was measured in this tree. "Est. net delete" is a line-range estimate, not a build result (`static-inference`). Upstream maintenance for every crate named: `needs-online-verification`.

| # | Polyclave subsystem (prod LOC) | Candidate crate | Est. net delete | Verdict |
|---|---|---|---:|---|
| 1 | `polyclave-adapters/src/acp.rs` (1,582; **no inline tests at all**) | `agent-client-protocol` (Zed's ACP SDK) for transport, session and update types | 350–600 | **Borrow one idea.** Three load-bearing behaviours must stay: the captured agy 1.5.26 permission shape (`acp.rs:231-276`), worktree containment on edit calls (`:567-595`), token redaction across chunk boundaries (`:724-800`). Adopting the crate's transport alone leaves ~60 % of the file, and a wrong permission shape has already cost two Runs (`HANDOFF.md:1293`). `needs-online-verification` for whether the crate exposes a raw-permission hook at all. |
| 2 | `polyclave-hub/src/scm.rs` (2,036) | `octocrab` for REST/GraphQL plumbing, auth, pagination, error mapping | 300–500 | **Borrow one idea, do not replace.** The valuable half is semantics, not transport: branch-protection reconciliation (`scm.rs:976-1020`), designated-merger preflight (`:1021-1094`), single-account merge fallback (`:1559-1593`), token redaction (`:666-684`). This is also the code that arms auto-merge — replacing it wholesale is an R1-adjacent risk for a 300-line cosmetic win. |
| 3 | `polyclave-os` process enumeration: `unix.rs:568-1010` (≈434 non-blank lines: `group_members`, `list_macos_processes`, `list_same_uid_processes`, `descendants_deepest_first`, `parse_procargs2_with_env`, `procargs2_env_has_entry`, `process_env_has_entry`, `process_cmdline`) plus `windows.rs:81-125,539-617` (≈150) | `sysinfo` (enumeration) and/or `process-wrap` (job objects, process groups) | 300–450 | **Borrow one idea.** The scope-marker filter (`POLYCLAVE_TURN_SCOPE` matched through the environment) is what stops Polyclave killing an unrelated same-UID process; per-process environment availability in `sysinfo` on macOS/Windows is exactly the unknown, so `needs-online-verification` decides whether the swap is possible at all. If it is, this is the cleanest ≥300 win in the repo. |
| 4 | `polyclave-adapters/src/mcp.rs` (826) | `rmcp` (official MCP Rust SDK) for JSON-RPC, transports, `schemars` tool schemas | 150–250 | **Explicitly reject (below bar).** The hand-rolled JSON-RPC envelope is ~70 lines; the 826 are auth, receipts, `safe_text` scrubbing and eight tool schemas. `rmcp` would replace the cheap part. |
| 5 | `bins/polyclaved/src/setup.rs` (293) | `toml_edit` for the comment-preserving section updater | 60–110 | **Reject (below bar).** `toml_edit` is well founded, but the file is two-thirds argument parsing and diff printing; the hand-rolled `multiline_state` scanner is 36 lines (`setup.rs:123-158`). |
| 6 | `polyclave-store/src/writer.rs:70-158` migration switch (`user_version` → batch) | `rusqlite_migration` / `refinery` | <100 | **Reject.** The switch is ~85 lines, and the additive, idempotent upgrades it runs are inherently hand-written SQL. |
| 7 | `polyclave-hub/src/repo_tools.rs` (390) directory walk plus substring search | `ignore` + `grep-searcher` | ≈40 | **Reject.** The walk is 40 lines and already uses `globset` (`repo_tools.rs:116-153`); the value of the file is the path-escape refusal, not the search. |
| 8 | `apps/polyclave-app/ui/src/views/elements.ts` (194, including the Markdown subset) | `marked` + `dompurify` (npm) | ≈110 | **Reject, and on security grounds**: the current renderer is DOM-only with an http/https allowlist, no images, nesting cap 4 and a linear scan (reviewed in `HANDOFF.md:1217-1218`); adding a parser plus a sanitizer would enlarge the XSS surface to save ~110 lines. |
| 9 | `apps/polyclave-app/ui/src/api/sse.ts` (141) | `eventsource-parser` (npm) | <60 | **Reject.** The file is mostly origin/trust and pairing logic; the parser itself is small and must stay fetch-based (the bearer token cannot go in an `EventSource` URL). |
| 10 | `polyclave-hub/src/notify.rs` (244) | `notify-rust` | ≈70 | **Reject.** Two argv invocations (`osascript`, `notify-send`) behind an injectable seam; the crate adds a platform layer for a 70-line saving. |

**Conclusion for the 300-LOC bar**: three candidates are borderline, none is a clean win, and seven fail on arithmetic. **Dependency replacement is not where Polyclave's excess code is.** The measured excess sits in its own paused features (F4: 1,634 production lines) and one enormous UI text asset (`i18n.ts`, 1,423) — deletions, not swaps. That is the honest answer to 8a question 1, and it inverts the question's premise.

### 8a.3 Vendor-CLI duplication (is Polyclave re-implementing what claude/codex/agy/dsh already do?)

| Capability | What the vendor CLI gives (per the five documents and `adapters` code) | What Polyclave does | Verdict |
|---|---|---|---|
| **Isolation / sandbox** | Claude: `--permission-mode`, Seatbelt; Codex: `sandbox_mode`, `workspace-write`, `network_access`; agy: `--sandbox`; dsh: profiles plus patch overlay | Host Seatbelt for claude/agy/dsh (`claude.rs:429`); codex `sandbox_mode="workspace-write"` plus `network_access=false` (`codex.rs:52-58`); per-Run loopback dev window; `requires_external_isolation: true` refuses to dispatch on a host that cannot isolate (`lib.rs:69,78,87`) | **No duplication — deliberate override.** Evidence the vendor sandbox was insufficient: `agy acp --sandbox` did not confine writes outside the worktree or `.git` (batch 6A Task D, decision 19). Keep. |
| **Worktree** | None, session-scoped; `git worktree` exists as a primitive | Per-Attempt worktree plus staging bare repo and mirror (`worktree.rs:247`, `mirror.rs`) | **No duplication.** It is an orchestrator-level guarantee the CLIs do not express, and `worktree.rs` correctly shells out to `git` instead of reimplementing it. |
| **Review** | No review gate; a vendor may have an installed review *skill* (not verifiable offline) | PR Gate: preflight, three-layer `touched_paths`, reviewer heterogeneity, revise cap, human approval | **No duplication.** The gate is the differentiator (deepseek review §5.2 ③). |
| **Resume / thread continuation** | `claude --resume`, `codex exec resume`, `agy session/load`, dsh session ids | Reused verbatim; `hub_provider_threads` holds the thread id for Hub sessions | **No duplication — reuse.** The right call, and what makes Batch 9 item 22 cheap. |
| **Subagents / fan-out** | Claude Code has native subagents; Codex does not | Cross-vendor Worker fan-out with heterogeneous review (decision 36) | **No duplication of purpose.** Within one vendor it duplicates native fan-out, but a native subagent cannot give a different vendor's review. **Explicitly reject** removing it. |
| **Commit / staging** | Each CLI can `git commit` itself | `uses_host_staging: true` for **all four** vendors (`lib.rs:65,74,83,92`); `commit_and_stage` commits inside the Attempt scope and returns the SHA for `submit_result` | **No duplication — the opposite.** Polyclave *removes* the vendor's own commit path, which is what makes the `Run-Id` trailer check possible (`mirror.rs::branch_problem`). |
| **Skills** | Each CLI reads its own global skills directory | Synced into the isolated home (`lib.rs:373-396,755-800`) | **No duplication.** |
| **MCP** | Each CLI is an MCP client | Polyclave serves 8 Worker tools (`adapters/src/mcp.rs:702-777`) and 20 lead tools (`lead_mcp_tools.rs`) | **No duplication — reuse** of the vendor's client. |
| **End-of-turn detection** | Orca observes `turn/completed` from `codex app-server` | Process exit plus activity liveness (`cli_provider.rs:995-1075`, decision 41) | **Genuine partial duplication.** With `exec`-per-Turn there is no other signal, so the watchdog is necessary today; with `app-server` it becomes a backstop. **Borrow one idea** (M3 below). |

### 8a.4 Mechanism-level comparisons

| # | Mechanism | Polyclave today | Verdict | What changes |
|---|---|---|---|---|
| M1 | **T3 `agent(..., returns: Schema)` plus two corrective retries** (`2026-11-24-t3-probe-results.md:83-85`) | `submit_result` accepts free text; `valid_review` computed after the Turn (`repo_tools.rs:267`); no re-ask | **Borrow one idea** | +1 branch in the reviewer executor (`pr_gate.rs:1721-1867`), − the coordinator's manual validation step (plan §2.2 item 2). See F3. |
| M2 | **T3 `step`** (recorded, resumable, non-replayed code step; probe rounds r1–r8) | `test_results` has a `host_run` source that nothing writes (`PLAN-ISSUES.md:1077`); the lead runs `gate.sh` by hand | **Borrow one idea** | − `scripts/lead/gate.sh` (23), − the manual accept step, one call site into `RealHostCheckRunner`. See F6. |
| M3 | **Orca `codex app-server` plus `turn/completed`** | `codex exec [resume]` per Turn (`codex.rs:40-44`) plus a full liveness watchdog (`cli_provider.rs:895-1150`) | **Borrow one idea (evaluate before Batch 9 item 22)** | `codex.rs` −~10 (different args); `cli_provider.rs` watchdog −120…−250 if `turn/completed` is trusted, keeping the CPU/child probe as a backstop. `needs-online-verification` for `app-server` stability. |
| M4 | **Orca worker-report admission bound to `ptyId:incarnationId`** | Per-Turn bearer token (`mcp.rs:87`) plus `ActiveTurn` and receipt idempotence (`:548,625`) | **Explicitly reject (Polyclave is equal or stronger)** | none |
| M5 | **Orca `dispatch-circuit-breaker` (three strikes)** | `MAX_REVISE_ROUNDS = 2` plus escalation report plus Ticket `max_runs` | **Already absorbed** | none |
| M6 | **Paseo `.worktreeinclude` / `paseo.json` setup hooks** | No untracked-file carrying into attempt worktrees (`worktree.rs:247`) | **Borrow one idea, narrowly** (node_modules only, lockfile-guarded) | move `pr_gate.rs:1095-1149` into `worktree.rs` (−55 duplicated, −1 shell copy at `gate.sh:14`). See F2. |
| M7 | **herdr `unknown` liveness ("does not prove completion")** | `classify.rs`: unreadable mirror or branch ⇒ `Interrupted`, never `Done` | **Polyclave strictly stronger — reject any change** | none |
| M8 | **vibe-kanban `ExecutorApprovalBridge`** (interactive tool approval) | Unattended Worker plus host staging plus post-hoc gate | **Explicitly reject** (decisions 17/19; throughput is the product) | none |
| M9 | **PraisonAI application-layer `SandboxPolicy` ("not a security boundary")** | Fail-closed Seatbelt plus `requires_external_isolation` refusing dispatch | **Polyclave stronger — keep** | none. Also the answer to the credential doc's §4.1 depth-defence recommendation: `ALWAYS_DENIED_HOME_SUBPATHS` already denies `~/.ssh`, `~/.aws` and browser profiles (`claude.rs` deny-list construction). |
| M10 | **Paseo `.worktreeinclude` vs Polyclave `shared_cargo_target_dir`** | Host-owned shared `CARGO_TARGET_DIR` per project (`worktree.rs:55-70`) | **Polyclave already solved the hard half** (a multi-GB cache shared across Runs) — which is why the missing `node_modules` link (M6) is an oversight, not a design choice | none |
| M11 | **Orca "mirror the user's agent config"** | Isolated home plus minimal credential links (`lib.rs:258-400`) | **Explicitly reject** (orca-comparison §5), still correct | none |
| M12 | **T3/Orca model-driven scheduling** | Host code only; `dispatch_run`/`worker_run` are host tools | **Explicitly reject** (spec decisions 5/6) | none |

## AI First-Person Wishlist & Anti-Wishlist

### 9.1 Role-based friction log (evidence-first)

**Worker (implementation Runs).**

| Evidence | What happened | What it cost | Root mechanism |
|---|---|---|---|
| `r72eb1bb0` (`HANDOFF.md:1280`) | dsh Worker hung twice on the existing test `released_worker_cancels_without_correction_and_removes_only_turn_files`, 0 % CPU, 20+ min each | Run cancelled and resolved `failed`; four commits recovered from the mirror and used byte-for-byte; the only evidence of correctness was the host gate | No per-Run deadline for host-only tests; the Worker cannot tell "this test needs a host" from "the workspace is broken" |
| `r1c899001`, `r8c6c3309` (`HANDOFF.md:1229`) | codex Workers called the work "incomplete" because they could not run `tsc` or browsers | two Runs settled `needs_review`, both adjudicated by the merge reviewer | Sandbox capability gap (F2); rule 10 says complete ≠ host-verified, but the Worker cannot check |
| `rb9a7dac1`, `r95926195` (`HANDOFF.md:1368`) | blocked with no changes: cross-project memory ownership rule; missing `ChangeTopic::ProjectDeleted` variant | two Runs, no code; Ticket `t3cfea7fb` 6→8 | The work list could not see a store-level rule the Worker hit at the first write |
| `rbdfea9a9`, `r8eaeea14`, `r9a3ea095` (`HANDOFF.md:1458`) | blocked: MCP `register_project` schema; exact tool-count assertion; sandbox heredoc `/tmp` EPERM | three Runs, no code; Ticket `t45b417fe` 6→8 (7/8 used) | Instructions and sandbox limits are discovered at execution time, not at dispatch time |
| `r5ef10e78` (`HANDOFF.md:1247`) | claimed a PLAN-ISSUES item, made no commit | one Run | No completion predicate on the claim |
| `r007911ff` (`PLAN-ISSUES.md:1355`) | stopped after 100 s and 25 tool calls, having read the sandbox-denied seatbelt tests as a red workspace | partial slice | Same class as `r1c899001`: an environment limit read as a failure |

**Reviewer.**

| Evidence | What happened | What it cost |
|---|---|---|
| `rb321c6e5` on `f18b7b9` (`HANDOFF.md:1138-1153`) | REQUEST CHANGES with eight findings; the fix (`2bc6e34`) then needed two CI rounds (`531aa99`, `41021e5`) that were never re-reviewed | one review Run plus two un-reviewed fix rounds; one fix (`cache: 'no-store'`) was a production change outside the work list |
| `r4337a2c7` on `9c957f3` (`HANDOFF.md:1213-1224`) | blocker: browser launch options in two `.mjs` tests; fixed in `e539be0`, then `4fcaf98` un-reviewed | one review Run plus one un-reviewed fix |
| `rbcc14cf7` → `rc79a07fa` (`HANDOFF.md:1360-1361`) | two review Runs for one job; round 1 found a real 403/404 pair | two review Runs (the system working as intended) |
| `rc37863f9` (`HANDOFF.md:1448`) | twelve loopback-dependent mock tests blocked by the sandbox (`os error 1`) | the reviewer could not run the suite it was reviewing |
| verdict parse (`attempts.rs:125`, `repo_tools.rs:267`) | `rd0114b4d` returned the wrong verdict words ⇒ `valid_review=false` (`agenda:31`) | a whole Run for a formatting miss (F3) |
| not-run tails (`HANDOFF.md:1146,1222,1251`) | three jobs ended with "no re-review of the fix commits" | the merge reviewer becomes the last reviewer of record |

**Hub / lead.**

| Evidence | What happened | What it cost |
|---|---|---|
| `ra3c7817f` (`HANDOFF.md:1496`) | the lead hit its agy-cli quota after R1 verification, before the ready line | the merge reviewer performed the host gate and merged |
| handover, 2026-12-09 (`HANDOFF.md:1302`) | "Claude quota out"; merge-reviewer duty handed to an agy session | a role change caused by quota, not capability |
| `rdbc54949` (`PLAN-ISSUES.md:1363`) | blocked after 11 s; the lead could not see status, attempt or end reason | a relay round with the user to find out why |
| `rd268238b` (`PLAN-ISSUES.md:1364`) | the host diff guard refused its own guard code, so nobody could read the Run's diff | one Run unreadable |
| Windows CI (`dd80e01`, `8f480e7`, `1ee14dc`, `6d7f627`) | four CI round trips plus four hand fixes | roughly two hours of host work, per F7 |

Aggregate: **9 of 30 Runs in 8.2–8.4c produced no usable result**, and the agenda's own measurement for one job was **18 human touchpoints of which 3 were real decisions** (`2026-12-08-pre-batch9-audit-agenda.md:8`).

### 9.2 State that MUST survive compaction and crash recovery

1. **The decision graph, not the decision text.** The spec now carries 49 numbered decisions with in-place supersessions ("修订第 17 条", "取代第 4 项", "放宽第 11 条"). Number → current text → what it superseded → why is the most expensive thing to reconstruct, and today it lives in a git-tracked document plus 227 KB of `HANDOFF.md`. After a model swap or a compaction, a Hub session can cite decision 19 without knowing it overrode 17.
2. **The notebook** (goal, in-progress, decided decision numbers, open questions, constraints, next step) — absent (F5). This is the state that must survive by design, every Turn, ahead of any summary.
3. **Per-Run disposition**: status, attempt n/max, end reason, `valid_review`, `missing_sections`, and *why* it is not `done` (the `classify` verdict plus the gate's block reason). Today a Run without a result reports only "no result or observed SHA" (`repo_tools.rs:205-212`), which is what made `rdbc54949` opaque.
4. **Gate authority**: the exact `expected_head_sha` a human approved, the reviewer vendor/model behind each verdict, and each reviewer's seat identity. Durable today (`pr_gates` plus CAS) and must stay so — this is R1's outer ring.
5. **Quota and fallback state**: which vendor is exhausted, which model the lead is on, which fallback is in force (decision 32's priority list). Today it is event-only; after a compaction the lead can re-dispatch onto the vendor that just failed.
6. **Ticket scope**: `allowed_paths`, authorised test changes, `runs_used`/`max_runs`. Durable, and the recurring source of the "blocked with no changes" Runs above — which argues for machine-readable work-list headers (already an open item), not for more prose.

### 9.3 Top 5 ROI wishlist (ROI ≈ frequency × saved Runs ÷ complexity)

**1. Give the Worker's attempt worktree the `node_modules` link that already exists twice.**
Frequency: every UI job (two of the three feature jobs in the window, plus agenda 13a's own count). Saves: at least one fix or CI round per UI job, and it removes the "incomplete" adjudication class (`r1c899001`, `r8c6c3309`). Complexity: ~55 lines moved, no new dependency, no sandbox change (`claude.rs:639` already allows the read).
**Trade-off (mandatory)**: delete one of the two existing copies — `prepare_ui_node_modules` (`pr_gate.rs:1095-1149`) or the inline `ln -s` in `scripts/lead/gate.sh:14` — into a single `worktree.rs` helper; and delete the workaround proposed in `HANDOFF.md:1171` ("every UI Run cites where each API property it uses is declared") together with the "Workers cannot run UI checks" carve-out wording in `AGENTS.md` rules 3 and 10.

**2. Make a review report self-heal once, inside the same Run.**
Frequency: every review-only Run with a format miss (`rd0114b4d`; every slice of this audit faces the same three-heading plus verdict contract). Saves: a whole Run per miss, and the coordinator's per-report manual check. Complexity: one branch in the reviewer executor plus a store read (`valid_review` and `missing_sections` are already computed).
**Trade-off**: collapse `ReviewMode` from four variants to `Off | Heterogeneous` (`dto.rs:44-49`; branches `pr_gate.rs:1731-1763,1854-1867`) — the two blind-round variants exist to compensate for exactly the unreliability the self-heal fixes; and delete the coordinator's manual validation step (plan §2.2 item 2) so the validator is the only source of truth.

**3. Run the host gate as a recorded step at `result_sha`, not as a human ritual.**
Frequency: every job (the lead runs `gate.sh` per branch and accepts by hand; `PLAN-ISSUES.md:1077`, agenda items 1 and 17). Saves: one manual host step per job and closes the "nothing runs `host_run`" gap; it also closes the loop opened by `r72eb1bb0`, a Run whose only correctness evidence was a host gate nobody recorded. Complexity: one call site into the existing `RealHostCheckRunner::ci_aligned` (`pr_gate.rs:1037-1094`), one per-repo setting, one `test_results` write path that already exists.
**Trade-off**: delete `scripts/lead/gate.sh` (23 lines) and the lead's manual accept step; keep a single implementation instead of two.

**4. The notebook and structured compaction (Batch 9 Task 2), with `rolling_summary` deleted rather than filled.**
Frequency: every Hub session that outlives one model's context, and every model swap (both routine in the window — the lead moved between agy and Claude on quota). Saves: the hand-written handover prose that `HANDOFF.md:1302-1338` exists to be, and a re-derivable decision graph. Complexity: Batch 9 Task 2 as planned, minus one field, plus a per-vendor characters/4 estimate so the 60 % trigger has something to compute.
**Trade-off**: delete `sessions.rolling_summary` (`schema.sql:20`, `dto.rs:294`, four `SELECT` sites) instead of keeping it as a mirror of the newest summary; and delete `council.rs` (563 production lines plus two routes), which is the "second brain" the notebook makes unnecessary.

**5. One call that answers "why is this Run not done".**
Frequency: every blocked, interrupted or `needs_review` Run (`rdbc54949`, `rd268238b`, `r72eb1bb0`, `r1c899001`, `r8c6c3309` — five in one window). Saves: one relay round per occurrence, and it is the difference between a lead that can decide and a lead that must ask the user. Complexity: extend the existing Run view (`repo_tools.rs:213-310`) with the `classify` verdict, the gate's block reason and the last host note; no new table.
**Trade-off**: delete `get_run_diff`'s "no result or observed SHA" fallback (`repo_tools.rs:205-212`) and `triage.rs` (219 production lines, routed at `http.rs:837`), whose job overlaps `/api/attention`.

**Killer-capability check against Orca / T3 / Paseo**: items 2, 3 and 5 are things none of the three has (T3 comes closest with `step` and `returns: Schema`; Orca and Paseo have neither a recorded host gate nor a Run-disposition contract). Item 4 is T3's persistent workflow state crossed with a host-owned notebook, which none of the three offers across a model swap. Item 1 is deliberately unglamorous and has the highest measured frequency.

### 9.4 Anti-Wishlist — what MUST NOT be automated

1. **Direction changes and new or superseding spec decisions.** A model may draft them; only the user adopts them. Automation would let a Worker's local reasoning rewrite a numbered decision that every later Run treats as law.
2. **Irreversible deletes.** `delete_project` (the store transaction plus Polyclave-owned file removal, 8.3), branch deletion, mirror GC, `git` history rewriting (already forbidden). No undo, and the blast radius includes the user's repository.
3. **Merge approval.** The `awaiting_human_approval` stop (decision 43) and the switch that enables auto-merge stay human, per repository, after a "stable pipeline" criterion the user defines (agenda 19). This is the invariant the product exists to protect.
4. **Uncontrolled quota spend.** Switching the lead's model, extending a Ticket past `max_runs`, adding a vendor or model tier, raising `max_concurrent_runs`, turning on the codex priority tier and its dated cut-off (2027-01-01, `HANDOFF.md:1312`).
5. **Weakening a security invariant.** Sandbox profiles, the always-denied home subpaths, network pins, `requires_external_isolation`, credential linking, the `source='host'` trust boundary, `0600`/`0700`. A model must never be able to widen its own sandbox, which is why every §1.3 invariant is listed here.
6. **Test weakening.** Deleting or loosening an assertion already in `main` (AGENTS.md rule 4). A Worker may change a test only with the reason in the commit body, and a reviewer checks it. This is the anti-cheat for the whole verification chain.
7. **Writing outside a Ticket's `allowed_paths`, and editing `docs/`, `AGENTS.md`, `REVIEWER.md`, `NEXT.md`.** These are the user's control plane; automating them means the machine edits its own instructions.
8. **Resolving `needs_review` / `failed` / `interrupted` to `done`.** R1/R3's core refusal. An "auto-resolve superseded Runs" convenience (agenda A6) is acceptable only in the other direction.
9. **Curating audit memory.** Plan §1.4.5: an audit Run's `resolve_run` must stay content-free so the audit cannot leak into Workers' `memory_brief`. Automating that write is how a blind audit stops being blind.
10. **Publishing.** Pushing `main`, opening or merging pull requests, or cutting a release stays a human (or explicitly authorised merge-reviewer) act.

## Not Checked

- **No network**: every upstream crate claim (maintenance, API shape, `sysinfo` per-process environment, `agent-client-protocol` permission hooks, `octocrab` protection-API coverage, `process-wrap` job-object semantics, `toml_edit`, `rmcp`, `notify-rust`, `rusqlite_migration`, `ignore`, `marked`+`dompurify`, `eventsource-parser`) is `needs-online-verification`. The 8b frozen-snapshot option was not taken.
- **No build, no test, no `cargo`, no `npm`**: every "est. net delete" is a measured line range, not a compiled diff. F2's "write through the symlink is refused" claim needs a real macOS and Windows run before it ships (`needs-host-verification`).
- **No vendor CLI was executed**, so vendor-native capability statements (Claude subagents, `codex app-server` stability, `agy`/`dsh` behaviour) are second-hand from the five documents and this repo's adapters.
- **No Windows host**: F7's pattern is derived from four fix commits and the CI logs quoted in `HANDOFF.md`, not from a local reproduction.
- **Older review archives** under `docs/superpowers/reviews/**` were not read (only the one file this slice names), per the plan's grep-only rule.
- **Batch 9 plan** read only at heading and task-title level; if Task 2 already plans to delete `rolling_summary`, F5's item (a) is already answered and only the token-estimator gap remains.
- **Deliberately not re-derived here** (owned by other slices): route and tool auth surfaces (D4, slices 4–5), the SQLite schema and disaster recovery (D5, slice 5a), UI and designed behaviours at 1440/375 (D1/D3, slice 6), and the reachability proof for F4's cut list (D2, slice 3).

VERDICT: APPROVE WITH NITS
