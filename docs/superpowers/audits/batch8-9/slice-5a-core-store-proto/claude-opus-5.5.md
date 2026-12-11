# Batch 8→9 Audit — slice-5a-core-store-proto

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty, verified)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / max`
- **Network Access Observed**: `no`

## Executive Summary
- R1 holds on every automated path. Only `classify_run` produces `done` with `result_source='agent'` (accepted receipt SHA == mirror tip, no `branch_problem`), and publish, review and merge all gate on `r1_verified_sha` (`crates/polyclave-core/src/runs.rs:1095-1120`; `bins/polyclaved/src/hub_api.rs:941,2775`). The only receipt-less `done` is the hand `accept` (`runs.rs:1320-1326`). It is fenced from publish/merge, but the Lead MCP (an LLM client) can also call it via `resolve_run`, and it ignores R1 `problem`.
- One P1 (F1): every R1-done Run and every resolution writes a `verified` "receipt" memory. The Hub brief reads the 50 newest verified rows and the Worker brief reads 12. After about 50 Runs in a project, user-confirmed constraints silently drop out of the Hub system prompt. This breaks the spec's "correct once, permanently effective" promise.
- Concurrency and robustness P2s:
  - F2: the production job-branch fast-forward uses a lock-less static `MirrorManager` with `core.hooksPath=`, which resolves to `/`.
  - F5: one global mutex is held across git I/O for admission, Attempt preparation and resolution, and `cancel` waits behind it.
  - F4: the SQLite writer thread has no panic isolation.
  - F6: Worker turns have no stall detection.
  - F3: a migration rebuild drops `runs.review_only` on ledgers created before 2026-11-29.
- D4 memory provenance:
  - F7: resolution notes are stored as `verified` with `created_by='host'`.
  - F8: Worker candidates promoted by the Hub reach the Hub's system message with no untrusted-data label.
  - F9: `worker_instructions` has no boundary between host directives and the task text.
- D7:
  - F14: agenda #14's premise is refuted. The sandbox probe can move to `polyclave-os` with no store→os edge.
  - F13: schema ownership leaks, with about 152 production SQL call sites outside the store crate and 2 tables created by core.
  - F15: split seams for `stage2.rs`, `runs.rs`, `mirror.rs` and `hub.rs`.
  - Cuts: a dead host-checks switch (F17) and about 12 production APIs used only by tests (F18).

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference | novel | `crates/polyclave-core/src/runner.rs:975` | Auto-written verified "receipt" memories push constraints out of the 50-row Hub brief and 12-row Worker brief |
| F2 | P2 | test-evidenced | novel | `crates/polyclave-core/src/mirror.rs:848` | Production job-branch fast-forward builds a static MirrorManager with no per-repo lock; `core.hooksPath=` resolves to `/` |
| F3 | P2 | static-inference | novel | `crates/polyclave-store/src/writer.rs:546` | `upgrade_runs_vendor` rebuild drops `runs.review_only` that was added earlier in the same open |
| F4 | P2 | static-inference | novel | `crates/polyclave-store/src/writer.rs:168` | A panic in any write closure kills the single writer thread; reads keep working, writes return `Closed` |
| F5 | P2 | static-inference | novel | `crates/polyclave-core/src/runs.rs:654` | Global admission gate and `active` map held across git I/O; cancel waits behind other Runs' Attempt preparation; git has no timeout |
| F6 | P2 | static-inference | novel | `crates/polyclave-core/src/runner.rs:739` | Worker turns have no stall or liveness limit (Hub CLI turns do) |
| F7 | P2 | static-inference | novel | `crates/polyclave-core/src/runs.rs:1342` | Resolution notes (including from Lead MCP) become `verified`, `created_by='host'` memory with no curation |
| F8 | P2 | static-inference | known | `crates/polyclave-store/src/memory.rs:236` | Hub-promoted Worker candidates enter the Hub system message with no untrusted-data label |
| F9 | P2 | static-inference | novel | `crates/polyclave-core/src/runner.rs:1135` | `worker_instructions` joins host directives and task text with no boundary |
| F10 | P2 | static-inference | known | `crates/polyclave-store/src/project_delete.rs:21` | `delete_project` ignores manager turns, checks FKs across the whole DB, and is blocked by non-terminal gates that nothing can cancel |
| F11 | P2 | static-inference | known | `crates/polyclave-store/src/stage3.rs:176` | Device tokens accumulate; every authenticated request is a write transaction |
| F12 | P2 | static-inference | novel | `crates/polyclave-store/src/writer.rs:16` | No retention or WAL size policy except for `change_log` |
| F13 | P2 | static-inference | novel | `crates/polyclave-core/src/runs.rs:39` | Schema ownership leaks: core-owned DDL and about 152 production SQL sites outside the store crate |
| F14 | P2 | static-inference | novel | `crates/polyclave-store/src/stage2.rs:267` | Agenda #14 refuted: the sandbox probe can move to polyclave-os with no store→os dependency |
| F15 | P2 | static-inference | novel | `crates/polyclave-store/src/stage2.rs:736` | Batch 9 split seams for stage2.rs, runs.rs, mirror.rs and hub.rs |
| F16 | P2 | static-inference | novel | `crates/polyclave-core/src/runner.rs:110` | The S0 fact pack counts about 4.3k production lines as tests |
| F17 | Cut | static-inference | novel | `crates/polyclave-store/src/stage2.rs:1449` | Dead `project_settings` host-checks switch, including a dormant "skip host checks" branch |
| F18 | Cut | static-inference | novel | `crates/polyclave-store/src/stage4.rs:208` | About 12 production APIs used only by tests |
| F19 | Cut | needs-host-verification | known | `crates/polyclave-store/src/stage4.rs:16` | Store side of paused features (Council/Mesh/Evolution/Skills/Notifications): about 1.1k LOC if unused |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F1. Keep receipts out of the brief, either with a kind filter or by ranking before `LIMIT` in SQL, and add the "1 constraint + 60 receipts" store test. Ship the F7 note-provenance fix in the same change, because it touches the same memory write path.
- **Fold into Batch 9 design**:
  - F5 + F6: scheduler and liveness rework for multi-vendor managers and resident sessions.
  - F2: pass the shared `MirrorManager` into PR-gate deps while touching job-branch code.
  - F8 + F9: one untrusted-data framing helper for both the Worker prompt and the Hub brief.
  - F10: one gate-liveness predicate plus a user gate cancel. Agenda #22 needs a consistent "live manager turn".
  - F13, F14, F15: store API seams before new tables land.
  - F12: retention inside the existing hourly sweep.
- **Cut / Simplify**: F17 (about −95 LOC), F18 (about −250 LOC), the static helpers in F2 (about −30 LOC), and F19 once the host count is in.
- **Defer**: F3 (cheap fix; only affects ledgers from before 2026-11-29), F4 (about 10 LOC; do it with the next writer change), F11, F16.

## Callers
- **Coverage Declaration**:
  - Full read: all production code in `crates/polyclave-core/src/` (classify, lib, mirror, recovery, runner, runs, scope, stage, worktree), `crates/polyclave-store/src/` (all 17 `.rs` files plus `schema.sql`) and `crates/polyclave-proto/src/` (6 files).
  - Grep-only: inline `#[cfg(test)]` modules, `crates/polyclave-core/tests/`, `crates/polyclave-store/tests/`.
  - Targeted cross-file lookups, only to confirm Slice 5a findings: `bins/polyclaved/src/{routes.rs,lead_mcp_tools.rs,lead_mcp.rs,setup.rs,auth.rs,main.rs,hub_api.rs,hub_api/tools.rs}`, `crates/polyclave-hub/src/{provider.rs,curation.rs,pr_gate.rs,cli_provider.rs,lib.rs,evolution.rs,scm_observer.rs}`, `crates/polyclave-adapters/src/mcp.rs`, `crates/polyclave-os/src/windows.rs`, and the spec `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`.
  - Not touched: everything else.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - HTTP `POST /api/runs/{id}/resolve` (`bins/polyclaved/src/routes.rs:48,454-461`) and Lead MCP `resolve_run` (`bins/polyclaved/src/lead_mcp_tools.rs:225-242,415-430`), both into `RunManager::resolve_seen` (`crates/polyclave-core/src/runs.rs:1266-1353`).
  - Admission and dispatch: `accept`/`accept_guarded`/`accept_local_worker` (`runs.rs:610-791`), `TurnRunner::schedule`/`schedule_revision` (`crates/polyclave-core/src/runner.rs:356-393`), `cancel` (`runner.rs:325-339`).
  - Worker MCP: `memory_brief`/`memory_search`/`memory_propose` (`crates/polyclave-adapters/src/mcp.rs:396-466`) into `find_memory`/`propose_memory`. Host tools `commit_and_stage`/`verified_tip`/`consult_read_only` (`runs.rs:1480-1560`).
  - Hub tool scope: `memory_commit|memory_supersede|memory_archive` with `Curator::Hub` (`bins/polyclaved/src/hub_api/tools.rs:643-651`). Hub brief assembly at `crates/polyclave-hub/src/provider.rs:85-125`, fetched at `bins/polyclaved/src/hub_api.rs:3629-3634`.
  - Device-token auth: `bins/polyclaved/src/auth.rs:110-165` calls `verify_device_token` (`crates/polyclave-store/src/stage3.rs:306-337`). Tokens are issued by `issue_local_cli_device_token` (`stage3.rs:176-179`), called from `setup.rs` and `lead_mcp.rs`.
  - Turn MCP tokens: minted per turn (`runner.rs:452`), stored in `turns.mcp_token` (`runner.rs:576-578`), revoked before the verdict (`runner.rs:922-924,982-987`) and on cancel (`runner.rs:330-335`). They are excluded from `TurnDto` (proto `compile_fail` doc test).
  - Startup recovery: `bins/polyclaved/src/main.rs:117` calls `TurnRunner::recover` (`crates/polyclave-core/src/recovery.rs:20-218`) under the single-instance `lock_host`.
  - Git boundary:
    - Per-repo lock `MirrorManager::with_repo` (`crates/polyclave-core/src/mirror.rs:88-105`).
    - Env isolation in `base_git_command` (`mirror.rs:107-136`).
    - Static constructors at `mirror.rs:693,731,848`.
    - Scope reader (`crates/polyclave-core/src/scope.rs:31-67`).
    - Job-branch fast-forward callers (`crates/polyclave-hub/src/pr_gate.rs:4400,4894`).
  - Module boundaries:
    - core → store: raw SQL inside `Store::read/write` closures.
    - core → os: `spawn_supervised`, `canonical_real_path`, `hard_stop_excludes_writers`, `exclude_old_supervisor`.
    - store → proto only; there is no os edge.
    - hub → store: the sandbox probe is re-exported through store (`crates/polyclave-store/src/lib.rs:30`).

## Safety constraints
- **Non-Cuttable Invariants Audit**:
  1. **R1/R3 and Attempt isolation: holds, with a documented human override.**
     - Automated `done` comes only from `classify_run` (`crates/polyclave-core/src/classify.rs:94`), written by `settle`/`recover` with `result_source='agent'` (`runner.rs:970-974`, `recovery.rs:141-160`).
     - A review-only `done` needs a report, no SHA and no branch. `complete:false` and worker-blocked both downgrade to `needs_review` (`runs.rs:1413-1447`). The token is revoked before the snapshot (`runner.rs:922-924`).
     - Isolation: every Attempt gets a fresh checkout plus a staging bare repo (`crates/polyclave-core/src/worktree.rs:247-369`). `create_attempt` supersedes the previous Attempt and enforces `max_attempts` (`runs.rs:935-960`). Revisions start only from `r1_verified_sha` and clear the inherited result (`runs.rs:968-975,991-1038`). `commit_and_stage` re-checks turn authorization inside the staging lock (`runs.rs:1513-1530`).
     - Residual: the hand `accept` (`runs.rs:1294-1297,1320-1326`) ignores `problem` and can be reached from the Lead MCP. It is fenced from publish/review/merge (`bins/polyclaved/src/hub_api.rs:941,2775`), but it still syncs `refs/heads/polyclave/<runId>` into the user repo with a non-forced fetch (`runs.rs:1347-1350`, `mirror.rs:505-523`).
  2. **Git safety: holds in this slice, with one spec deviation (F2).**
     - User-repo writes use non-forced refspecs (`mirror.rs:514-515`).
     - Job-branch updates are fast-forward only, check the expected tip, and are limited to `lead/` branches (`mirror.rs:1126-1160`).
     - `publish_result_branch` refuses non-descendants (`mirror.rs:532-545`).
     - Deviation: the static helper skips the per-repo mutex required by spec §4.3.
  3. **Sandbox fail-closed and credential isolation: holds.**
     - `IsolationUnavailable` is returned when a vendor requires external isolation and none is available (`runner.rs:855-859`).
     - The writer check fails closed (`runner.rs:479-484`, `recovery.rs:57-61`).
     - The git environment is isolated (`mirror.rs:107-136`, `scope.rs:43-59`).
     - The turn token and Claude API keys are dropped from stdout events and redacted in stderr tails (`runner.rs:605-616,697-699,1052-1098`).
     - Windows Workers use job objects only, with no filesystem confinement (`crates/polyclave-os/src/windows.rs`). That belongs to another slice.
  4. **Five auth surfaces (this slice's part): holds.**
     - Device tokens are stored as SHA-256 hashes. Revocation and peer binding are checked on every request (`stage3.rs:306-337`), and pairing TTL is clamped to 60–600 s.
     - Turn tokens are a fresh UUIDv4 per turn and stop working once `mcp_revoked=1` or the turn is no longer running.
     - Note: turn tokens stay in plaintext in `turns.mcp_token` after revocation. This is harmless while revoked.
  5. **Untrusted-data boundary (`source='host'`): partial.**
     - A Ticket basis must be a `source='user'` message (`crates/polyclave-store/src/hub.rs:650-682`).
     - SCM input enters as `source='host'` with `kind='scm_observation'`.
     - Workers can only propose `candidate` memories (`crates/polyclave-store/src/memory.rs:52-79`; spec:660).
     - Gaps: F7, F8, F9.
  6. **0600/0700 permissions and privacy scan: partial (this slice's part holds).**
     - `state/tmp` is created with `create_private_dir` (`runner.rs:203-216`).
     - `append_change` refuses secret-like keys (`crates/polyclave-store/src/writer.rs:363-383`).
     - `mcp_token` is never serialized.
     - The SQLite file mode was not verified (see Not Checked).
- **Verification of Plan's "To-Verify" Claims**:
  - **`runner.rs:1135` untrusted Worker-instruction framing: confirmed gap.** There is no delimiter (`runner.rs:1152-1155`). It is partly mitigated by `REVIEW_ONLY_FLAG_REQUIRED` (`runs.rs:699-701`) and by host-side delivery enforcement (`runs.rs:1489-1491`; R1). See F9.
  - **`runs.rs:1342` resolve writes verified memory: confirmed, and broader than claimed.** It covers all four decisions and writes `created_by='host'` (`memory.rs:91-93`). See F7.
  - **A path to `done` without a receipt: partial.** Only the hand `accept` (`runs.rs:1320-1326`), reachable from the UI and the Lead MCP, and fenced at `hub_api.rs:2775`. No automated path exists.
  - **`stage3.rs:176` repeated issuance accumulates tokens: confirmed.** Each call inserts a row; there is no dedupe or expiry.
  - **Revocation takes effect immediately: confirmed.** Checked on every request (`stage3.rs:316-324`; `bins/polyclaved/src/auth.rs:110-165`).
  - **`pr_gates` without cancel/reject blocks `delete_project`: confirmed (store side).** `live_work` treats every gate outside merged/escalated/failed as live (`project_delete.rs:25`). The store has generic writers (`crates/polyclave-store/src/stage2.rs:1274-1310`), but per the S0 fact pack no route exposes them.
  - **Per-Run and Job-branch gates coexist: partial.** The sibling detection in `create_pr_gate_with_policy` skips `scope_violation` and `paused` (`stage2.rs:996-1063`). The gate state machine itself is Slice 2.
  - **Agenda #14 needs a store→os edge: refuted** (F14).
  - **D15 `cap=9` vs `MAX_TICKET_RUNS=20`: partial.** The code uses 20 (`crates/polyclave-store/src/lib.rs:38`, enforced at `hub.rs:602,658` and `crates/polyclave-hub/src/triage.rs:86`). The schema `CHECK (max_runs BETWEEN 1 AND 100)` is looser. There is no `9` anywhere in slice code.
  - **`max_concurrent_runs` defaults to 3 with range 1..=16: confirmed** (`runs.rs:499-517`). Mesh admissions are excluded from the local cap.
  - **Ticket budget and `basis_msg_id` UNIQUE under concurrency: confirmed safe.** `reserve_ticket` runs inside the single-writer IMMEDIATE transaction that inserts the Run (`runs.rs:770`). UNIQUE violations (2067) map to `ConflictError`/`BusyError`.
  - **Mirror locks under concurrency: partial.** `with_repo` serializes per repo, but see F2 (lock bypass) and F5 (global gate).
  - **`commit_and_stage` and evil or multi-parent merges: partial.** R1 requires base ancestry plus a `Run-Id` trailer on every commit in `base..tip` (`mirror.rs:446-471`). That blocks foreign commits but does not require linearity, which matches spec:16. Scope and review use tree diffs (`scope.rs:31-67`), so evil-merge content is still visible.
  - **Migration rollback and upgrade: partial.** The `user_version` chain runs in one transaction and refuses future versions (`writer.rs:74-160`). The table rebuilds commit separately afterwards with foreign keys off (`writer.rs:161-163`). See also F3.
  - **Disk-full: partial.** Dispatch and retry refuse below `min_free_bytes` (default 20 GB) on both the state and cache volumes (`runner.rs:247-269,362,384`), and `synchronous=FULL` is set. The ledger itself has no size guard (F12).
  - **Crash recovery: confirmed fail-closed.** Startup aborts if any stale turn cannot be classified (`main.rs:117`; `recovery.rs:40-72`). Persisted admissions are not replayed (`recovery.rs:73-83`). Tmp evidence is removed only after classification (`recovery.rs:184-216`).
  - **D6 `std::fs::canonicalize` `\\?\` prefix: confirmed but contained.** It is only used in the dead switch (`stage2.rs:1451,1491`; F17). Everywhere else uses `canonical_real_path` or `repo_cwd_variants` (`stage2.rs:2324-2335`; `runs.rs:256-258`).

## Frequency claims
- **Complexity Budget**. LOC counts production lines only, excluding inline test modules, blank lines and `//` comments, measured with a counter that recognizes test modules. Tests counts `#[test]`/`#[tokio::test]` in inline modules (heuristic) plus each crate's standalone test files. "Real-device verified" means device evidence visible from this slice.

| Module | LOC | pub fn | Error variants | Switches | Tests | Real-device verified |
|---|---|---|---|---|---|---|
| core `runs.rs` | 1,624 | 32 | store `Error` (16) | `max_concurrent_runs` (1..=16, def 3), `min_free_bytes` (def 20 GB) | 22 inline | unknown |
| core `mirror.rs` | 1,284 | 25 | `GitError` (3) | none | 6 inline | unknown |
| core `runner.rs` | 1,096 | 17 | store `Error` | codex service tier, isolation presence, `POLYCLAVE_TURN_SCOPE` (unix) | 6 inline | partial (`free_space` probes a real volume) |
| core `worktree.rs` | 401 | 9 | `GitError` | none | 3 inline | unknown |
| core `scope.rs` | 294 | 5 | `GitError` | none | 3 inline | unknown |
| core `stage.rs` | 258 | 0 (crate-private) | `GitError` | `STAGING_TIMEOUT` 120 s (const) | 0 inline | unknown |
| core `recovery.rs` | 213 | 1 | store `Error` | none | 0 inline | unknown |
| core `classify.rs` | 123 | 3 | none | none | 1 inline | n/a |
| core total (incl. `lib.rs` 17) | 5,310 | 92 | 3 + shared 16 | 3 runtime | 41 inline + 59 standalone | — |
| store `stage2.rs` | 2,143 | 70 | `Error` (16, shared) | `project_settings` (dead, F17), host pause, review mode | 8 inline | unknown |
| store `hub.rs` | 906 | 40 | shared | Ticket `max_runs` 1..=20 | 5 inline | unknown |
| store `writer.rs` | 566 | 12 | shared | `KEEP_CHANGES` 10k, `MAX_IDLE_READERS` 4 (consts) | 1 inline | unknown |
| store `stage3.rs` | 549 | 15 | shared | pairing TTL 60..=600 s | 0 inline | unknown |
| store `stage4.rs` | 435 | 11 | shared | community opt-in | 0 inline | unknown |
| store `memory.rs` | 314 | 6 | shared | none | 0 inline | unknown |
| store `test_results.rs` | 227 | 7 | shared | none | 0 inline | unknown |
| store `attempts.rs` | 201 | 3 | shared | none | 5 inline | unknown |
| store `remote_dispatch.rs` | 197 | 3 | shared | none | 0 inline | unknown |
| store `role_presets.rs` | 181 | 6 | shared | per-role presets | 7 inline | unknown |
| store `lib.rs` | 165 | 9 | defines `Error` (16) | `MAX_TICKET_RUNS` 20, codex service tier | 0 inline | n/a |
| store `project_delete.rs` | 117 | 2 | shared | none | 0 inline | unknown |
| store small modules (`mesh_limits` 96, `repo_scm` 93, `publish` 57, `scm_cursors` 49, `hidden_projects` 38) | 333 | 16 | shared | mesh limits; repo SCM protected/merger/merge_mode/sensitive paths; hidden flag | 1 inline | unknown |
| store total | 6,334 | 200 | 16 | — | 27 inline + 73 standalone | — |
| proto `dto.rs` | 768 | 4 | `ApiError` (struct) | none | 0 inline | n/a |
| proto others (`lib`, `events`, `attention`, `model_vendor`, `error`) | 139 | 5 | — | model-vendor prefix heuristics | 9 inline | n/a |
| proto total | 907 | 9 | — | — | 9 inline + 0 standalone | — |

- **Trigger evidence**:
  - Receipt memories: one per R1-done Run (`runner.rs:975`, `recovery.rs:161-168`) plus one per resolution (`runs.rs:1342`). F1's crowd-out threshold is therefore about 50 such events per repository for the Hub and 12 for the Worker brief.
  - Automatic correction turns: at most 2 per Attempt (`runner.rs:490,929-941`).
  - Attempts per Run: at most `max_attempts`, default 5 (`writer.rs:580`; `runs.rs:935-939`).
  - Slice production total: 12,551 lines (F16).

## Findings
### F1 [P1] [static-inference] [novel] Auto-written "receipt" memories crowd verified constraints out of the Hub and Worker briefs
- **Location**:
  - Writers: `crates/polyclave-core/src/runner.rs:975` (`settle`), `crates/polyclave-core/src/recovery.rs:161-168`, `crates/polyclave-core/src/runs.rs:1342` (`resolve_seen`), `crates/polyclave-store/src/memory.rs:82-101` (`record_run_memory`).
  - Reader: `crates/polyclave-store/src/memory.rs:125-131` (`find_memory`, no-query path).
  - Consumers: `bins/polyclaved/src/hub_api.rs:3629-3634` (limit 50), `crates/polyclave-hub/src/provider.rs:92-117`, `crates/polyclave-adapters/src/mcp.rs:460-466` (`memory_brief`, limit 12).
- **Problem / Drift / Redundancy**:
  - Every R1-done Run inserts a memory row with `scope='run'`, `kind='receipt'`, `status='verified'` and title = content = "Host verified the result". Every resolution inserts another row carrying its note.
  - The no-query path of `find_memory` returns verified rows `ORDER BY updated_at DESC LIMIT n`. The Hub fetches 50 rows and only afterwards ranks them by kind (constraint, then decision, then pitfall). The Worker `memory_brief` fetches 12.
  - A constraint's `updated_at` only changes when it is curated. Once a repository has about 50 newer receipts (12 for Workers), user-confirmed constraints, decisions and corrections stop reaching the Hub system prompt and the Worker brief. Nothing reports an error.
  - The receipts add nothing to the brief: their SHA lives in `evidence_json`, which the brief never prints.
  - This contradicts spec:21 and spec:34 (two-layer memory; "one correction, permanently effective"). The busiest projects degrade fastest.
- **Action & Blast Radius**:
  - Fix: exclude `kind='receipt'` (and `scope='run'`) from brief queries, or rank inside SQL before `LIMIT` (`ORDER BY CASE kind … END, updated_at DESC`). Better still, stop copying receipts into `memory_items`, since `results` already holds them.
  - Test: add a store test where 1 constraint plus 60 receipts still yields the constraint in both the 50-row and the 12-row brief.
  - Size: about +10/−5 LOC in the store plus 1 test.
  - Blast radius: `memory_brief`/`memory_search` output, the community draft (`crates/polyclave-hub/src/evolution.rs:264-269`, also recency-first), and the brief tests (`crates/polyclave-hub/src/api_provider.rs:627`).

### F2 [P2] [test-evidenced] [novel] Production job-branch fast-forward uses a static MirrorManager with no per-repo lock and hooks resolved at `/`
- **Location**:
  - `crates/polyclave-core/src/mirror.rs:848-864` (`fast_forward_job_branch_in_repo`).
  - The same constructor at `mirror.rs:693-728` (`commit_range_hashes_in_dir`) and `mirror.rs:731-748` (`branch_tip_oid`).
  - `mirror.rs:107-136` (`base_git_command`).
  - Production callers: `crates/polyclave-hub/src/pr_gate.rs:4400,4894`.
- **Problem**: The helper builds `MirrorManager { hooks: PathBuf::new(), locks: Arc::default(), .. }`, which causes two problems.
  - (a) Fresh lock map. The fast-forward of the user's `lead/<job>` branch runs fetch into `refs/polyclave-ff/<sha>`, `update-ref`, an update of the checked-out worktree, then `update-ref -d`. None of this is serialized with the daemon's `with_repo` users of the same repo (`sync_done`, `publish_result_branch`, `admit`). That contradicts the per-repo mutex in spec §4.3 (spec:575-604). Expected effect: spurious `cannot lock ref` or `index.lock` failures, not corruption, because expected-tip checks guard each step.
  - (b) Empty hooks path. The command gets `-c core.hooksPath=` with an empty value. A local git 2.54.0 probe, `git -c core.hooksPath= rev-parse --git-path hooks/reference-transaction`, prints `/reference-transaction`: hooks resolve at the filesystem root instead of the host's empty hooks dir.
    - macOS/Linux: `/` is owned by root, so this is not exploitable.
    - Windows: it is the root of the repo's drive, but Windows Workers already have no filesystem confinement (`crates/polyclave-os/src/windows.rs`), so it grants no new privilege.
  - The locked instance method `fast_forward_job_branch` (`mirror.rs:833`) is used only by tests (`mirror.rs:1642-1657`).
- **Action & Blast Radius**:
  - Thread the daemon's `Arc<MirrorManager>` into the PR-gate deps and call `fast_forward_job_branch`.
  - Turn the other two static helpers into instance methods and delete the static constructors (about −30 LOC in core, ±10 in hub).
  - Blast radius: the 2 `pr_gate.rs` call sites and their tests. Strengthens the Git-safety invariant.

### F3 [P2] [static-inference] [novel] Vendor-CHECK table rebuild drops `runs.review_only` added earlier in the same `Store::open`
- **Location**:
  - `crates/polyclave-store/src/writer.rs:146`: `attempts::upgrade` adds the column (`crates/polyclave-store/src/attempts.rs:58-63`).
  - `writer.rs:162`: `upgrade_runs_vendor` runs afterwards.
  - `writer.rs:546-603`: the `runs_rebuilt` column list has no `review_only`.
  - Readers: `crates/polyclave-core/src/runs.rs:779-783,1657-1666` and `crates/polyclave-store/src/attempts.rs:159`.
- **Problem**:
  - Which ledgers: those whose `runs` CHECK lacks `'agy'`/`'dsh'` (created before 954fc1e, 2026-11-29) and that were not opened by any build between 2026-11-29 and 2026-12-07.
  - On their first open with a current build, the additive pass adds `review_only`, then the post-commit rebuild drops it again.
  - For the rest of that daemon session, every admission INSERT and every `begin`/`old_work`/report read fails with "no such column: review_only".
  - The next open re-adds the column with DEFAULT 0, so it self-heals.
  - No test covers this ordering: grep finds no `review_only` in the store tests.
- **Action & Blast Radius**:
  - Generate the rebuild column list from `PRAGMA table_info`, or run the rebuilds before the additive upgrades.
  - Add an upgrade test from a pre-agy fixture. About +5 LOC.
  - The same pattern exists in `upgrade_ticket_budget` and `rebuild_pr_gates` (`crates/polyclave-store/src/stage2.rs:190-258`).

### F4 [P2] [static-inference] [novel] A panic inside any write closure permanently kills the single SQLite writer
- **Location**: `crates/polyclave-store/src/writer.rs:165-171`.
- **Problem**:
  - The writer loop is `while let Ok(job) = rx.recv() { job(&mut db); }` with no `catch_unwind`.
  - A panic in any write closure ends the writer thread: the transaction rolls back and the receiver is dropped. Sources include `unreachable!()` at `crates/polyclave-core/src/runs.rs:1337`, `unwrap`/indexing in about 150 external call sites (F13), and serde edge cases.
  - After that, every `Store::write` returns `Closed` while reads still work. The daemon looks alive but cannot settle turns, admit Runs or record receipts until it is restarted.
- **Action & Blast Radius**: Wrap each job in `catch_unwind(AssertUnwindSafe(..))` and reply with an error, or `abort()` so startup recovery runs. About +10 LOC, confined to `writer.rs`.

### F5 [P2] [static-inference] [novel] Global mutex held across git I/O for admission, Attempt preparation and resolution; cancel waits behind it
- **Location**:
  - `crates/polyclave-core/src/runs.rs:654`: the gate is held around `git.admit` (`:741-744`).
  - `runs.rs:813,905-906`: `begin` holds it around `prepare_attempt`.
  - `runs.rs:992,1022`: `begin_revision`.
  - `runs.rs:1276,1294`: `resolve_seen` holds it around `reconcile`.
  - `crates/polyclave-core/src/runner.rs:363-368`: `schedule` holds `active` across `begin`.
  - `runner.rs:325-327`: `cancel` locks `active`.
  - `crates/polyclave-core/src/mirror.rs:138-148`: `cmd.output()` with no timeout.
- **Problem**:
  - Because the gate is process-wide, mirror baselines, checkouts, revisions and accept-time reconciles run one at a time across every repository.
  - `schedule` also holds `active` while it waits, so cancelling any unrelated Run blocks until another Run's Attempt preparation finishes. The cache sweeper takes the same locks (`runs.rs:269-273,319-323`).
  - With `max_concurrent_runs` up to 16, this mutex is the contention point, not SQLite.
  - One slow or hung git command, which has no timeout, stalls every dispatch, retry, resolve and cancel.
- **Action & Blast Radius**:
  - In `schedule`, reserve the slot and release `active` before calling `begin`.
  - Narrow `gate` to per-Run state transitions and do git work only under the per-repo lock.
  - Add a deadline wrapper for mirror git commands.
  - Blast radius: `runs.rs`/`runner.rs`, the sweep's lock order, and the admission tests in `crates/polyclave-core/tests/worker.rs`. Fold into Batch 9.

### F6 [P2] [static-inference] [novel] Worker turns have no stall or liveness limit
- **Location**: `crates/polyclave-core/src/runner.rs:739-799` (`run_process`).
- **Problem**:
  - The loop ends only on process exit or cancel. There is no quiet-period check or deadline.
  - Hub CLI turns do have one (`TurnStalled`, `crates/polyclave-hub/src/cli_provider.rs:1045`), and spec:148 requires host liveness checks for unbounded work.
  - A hung Worker CLI keeps its Run `running` and holds a local-cap slot indefinitely. In the "author away for 7 days" scenario, enough hung Workers stop all new dispatch at the cap.
- **Action & Blast Radius**: Track the time of the last event (`emit` already sees every event). After N quiet minutes, raise an attention item, with optional cancel by policy. About +40 LOC plus an attention kind in proto.

### F7 [P2] [static-inference] [novel] Resolution notes become `verified` memory labeled `created_by='host'`, skipping curation
- **Location**:
  - `crates/polyclave-core/src/runs.rs:1342` and `crates/polyclave-store/src/memory.rs:91-93`.
  - Entry points: `bins/polyclaved/src/routes.rs:454-461` and `bins/polyclaved/src/lead_mcp_tools.rs:225-242,415-430`.
- **Problem**:
  - Every decision (accept, fail, allow_retry, confirm_failed) stores its free-text note (up to 4 KiB) as `verified` with `created_by='host'`.
  - That contradicts spec:631-632 (Hub or user promotion) and spec:21 (host writes are reserved for objective facts).
  - The author of the note can be the Lead MCP client, an LLM that has read Worker output. Worker-influenced text can therefore reach the Hub's system-role brief (the F8 sink) labeled as host-verified. It also feeds F1.
- **Action & Blast Radius**: Store the note as a `created_by='user'` candidate, or only in the Run ledger. About 5 LOC. Ship it with F1.

### F8 [P2] [static-inference] [known] Hub-promoted Worker candidates reach the Hub system message with no untrusted-data label
- **Location**:
  - `crates/polyclave-store/src/memory.rs:52-79` (`propose_memory` does not set `requires_user_confirmation`).
  - `memory.rs:236-282` (`curate_memory`: `Curator::Hub` can Commit or Supersede).
  - Tool: `bins/polyclaved/src/hub_api/tools.rs:643-651`.
  - Sink: `crates/polyclave-hub/src/provider.rs:108-125` (system role; only `& < >` are escaped).
- **Problem**:
  - Hub promotion is by design (spec:632). But the Hub reads the text it promotes, so an injected candidate can ask to be committed.
  - Once verified, the text sits in the system message without the "untrusted data, never instructions" framing that reviewer prompts get (`crates/polyclave-hub/src/pr_gate.rs:40`).
- **Action & Blast Radius**:
  - Store: set `requires_user_confirmation` on Worker candidates of kind constraint/decision/preference (about 5 LOC).
  - Hub (Slice 4): render the brief as a labeled data block outside the system role.
  - This tightens invariant #5.

### F9 [P2] [static-inference] [novel] `worker_instructions` has no boundary between host directives and task text
- **Location**: `crates/polyclave-core/src/runner.rs:1135-1156`.
- **Problem**:
  - The prompt is built with `format!("Run: {}\nAttempt branch: {}\n{delivery}\n{dev_ports}\n\n{prompt}")`. The task text, which may quote PR comments, SCM text or reviewer output, follows the host header after a single blank line.
  - Nothing marks which part is host policy, and the task can reproduce the `Run:`, `Attempt branch:` or delivery lines.
  - Mitigations keep the impact to mis-steering rather than an R1 bypass: the review-only flag (`runs.rs:699-701`), the review-only refusal in `commit_and_stage` (`runs.rs:1489-1491`), and R1 verification of delivery.
- **Action & Blast Radius**: Wrap the task in an escaped, labeled block and state that host directives appear only above it. About +6 LOC plus an update to the test at `runner.rs:1241`.

### F10 [P2] [static-inference] [known] `delete_project` liveness and integrity gaps
- **Location**: `crates/polyclave-store/src/project_delete.rs:21-39` (`live_work`), `project_delete.rs:116` (FK check), and `crates/polyclave-store/src/stage2.rs:1274-1310`.
- **Problem**:
  - (a) Manager and consult turns are ignored. Only `role='hub'` turns count as live, so a running manager turn (core checks for one via `has_live_manager_turn`, `runs.rs:1685-1695`) or a consult turn has its rows deleted mid-flight.
  - (b) The FK check scans the whole database. Any unrelated pre-existing violation, which FK-off rebuilds can leave behind (`writer.rs:474-603`, `stage2.rs:190-258`), makes every project delete fail with `ProjectReferenced`.
  - (c) Non-terminal gates block deletion indefinitely. Any gate outside merged/escalated/failed blocks it, and nothing in the product cancels a parked gate. Gate liveness is also defined three different ways (`project_delete.rs:25`, `stage2.rs:996-1063`, `runs.rs:411-415`).
  - (d) Matching uses the exact `repo_cwd` string rather than `repo_cwd_variants` (`stage2.rs:2324-2335`).
- **Action & Blast Radius**:
  - Count manager and consult turns as live.
  - Check foreign keys only for the tables touched (`pragma_foreign_key_check('<table>')`).
  - Add a user gate-cancel that sets `failed`.
  - Define gate liveness in one shared predicate.
  - About +25 LOC. Agenda #22 depends on (a).

### F11 [P2] [static-inference] [known] Device tokens accumulate; every authenticated request is a write transaction
- **Location**: `crates/polyclave-store/src/stage3.rs:176-179,306-337`. Callers: `bins/polyclaved/src/setup.rs:250-290`, `bins/polyclaved/src/lead_mcp.rs:55-95`, `bins/polyclaved/src/auth.rs:110-165`.
- **Problem**:
  - Every issuance inserts a new non-expiring device row, with no dedupe or rotation per client label.
  - Verification runs `UPDATE last_seen_at` on every request, so all authenticated traffic queues behind the single writer and is exposed to F4.
- **Action & Blast Radius**: Revoke the previous token for the same label on reissue, and update `last_seen_at` at most once per 60 s (or keep it in memory). About +15 LOC.

### F12 [P2] [static-inference] [novel] No retention or WAL size policy except for `change_log`
- **Location**: `crates/polyclave-store/src/writer.rs:16` (only `change_log` is pruned, at 10k) and `writer.rs:68-72` (WAL with `synchronous=FULL`; no `journal_size_limit` and no checkpoint policy).
- **Problem**:
  - Receipts (F1), `events`, `results`, `turns` and `test_results` grow without bound.
  - The WAL file stays at its high-water size, and no size is reported anywhere.
  - The disk guard (`runner.rs:247-269`) protects dispatch, not the ledger.
- **Action & Blast Radius**: Add `journal_size_limit`, a `wal_checkpoint(TRUNCATE)` in the hourly sweep (`bins/polyclaved/src/main.rs:118-125`), and event retention for settled Runs; surface the DB size in diagnostics. Batch 9 ops design.

### F13 [P2] [static-inference] [novel] Schema ownership leaks out of `polyclave-store` (D7)
- **Location**: `crates/polyclave-core/src/runs.rs:39,189` (core-owned DDL) and `runs.rs:762-783` (direct inserts into tickets, sessions and runs). Production rusqlite call sites outside the store crate: core 95, polyclaved 39, hub 10, adapters 8 (test modules excluded).
- **Problem**:
  - Spec:312 makes the store the only rusqlite owner. In practice, four crates write SQL against store tables, so every Batch 9 schema change spans crates.
  - The settle and recover UPDATEs are also duplicated (`runner.rs:965-978`, `recovery.rs:124-171`).
  - F3 shows the resulting drift.
- **Action & Blast Radius**:
  - Move the two DDLs into store upgrades.
  - Add store APIs for admission (ticket/session/run insert plus `reserve_ticket`), the Attempt lifecycle, and settlement.
  - Migrate call sites incrementally. Core tests use the public `RunManager`/`TurnRunner` API and do not need to move.

### F14 [P2] [static-inference] [novel] Agenda #14 refuted: move the sandbox probe to `polyclave-os` with no store→os edge (D7)
- **Location**:
  - `crates/polyclave-store/src/stage2.rs:267-336`: `host_check_sandbox_available`, `CachedSandboxProbe`, `probe_sandbox_exec_outcome`, and the test-only `probe_sandbox_exec`.
  - Re-export: `crates/polyclave-store/src/lib.rs:30`.
  - Consumers: `crates/polyclave-hub/src/pr_gate.rs:19,939-941,997` and `bins/polyclaved/src/main.rs:132`.
- **Problem**:
  - The agenda (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:47`) assumes the move needs a store→os dependency.
  - The only consumers inside the store are `job_branch_host_checks_enabled[_with_probe]` (`stage2.rs:1470-1482`), and they have no production caller (F17).
  - Production already reads `job_branch_host_checks_setting` plus the hub wrapper, and the store has no os dependency today.
- **Action & Blast Radius**:
  - Move the four symbols into `polyclave-os` and point `pr_gate.rs:939-941` at them.
  - Remove the store re-export and the two wrappers.
  - Move the probe and cache tests (`stage2.rs:2685-2702,2866-2878`) to `polyclave-os`.
  - About −80 LOC in the store and +70 in os, and the dependency graph stays acyclic.

### F15 [P2] [static-inference] [novel] Batch 9 split seams for the four hot files (D7)
- **Location**: `crates/polyclave-store/src/stage2.rs:736`, `crates/polyclave-core/src/runs.rs`, `crates/polyclave-core/src/mirror.rs`, `crates/polyclave-store/src/hub.rs`.
- **Problem**: These files mix unrelated state machines (`stage2.rs` alone has 2,143 LOC and 70 `pub fn`), so Batch 9 manager and compaction work will collide in them.
- **Action & Blast Radius** (each symbol group moves to the named module; tests move with them):
  - **`stage2.rs`**:
    - `council.rs`: lines 532-604 and 739-973.
    - `pr_gates.rs`: `rebuild_pr_gates` (190-258), the gate DDL (374-421), lines 605-715, and `create_pr_gate*` through `armed_pr_gates` (974-1964).
    - `scm_cursors.rs` (existing module): lines 1965-2009.
    - `pause.rs`: lines 716-730 and 2010-2032, with the DDL at 431-438.
    - `branch_cleanups.rs`: lines 2033-2336.
    - Sandbox probe goes to os (F14); `project_settings` is deleted (F17).
    - The inline test module (2337+) splits along the same lines.
  - **`runs.rs`**:
    - `admission.rs`: the cap guard, `accept*` (609-791), `check_local_worker_scope`, `staging_allowed_paths`, `dispatch_warnings` (519-607).
    - `attempt_lifecycle.rs`: `begin`, `create_attempt`, `begin_revision`, `interrupt_unstarted_attempt`, `old_work` (812-1075, 1451-1477).
    - `resolution.rs`: `r1_verified_sha`, `evidence_for_run`, `resolve*`, `sync_verified`, `verdict`, `resolution_allowed` (1095-1449, 1720-1727).
    - `cache_sweep.rs`: about lines 227-451.
    - `host_tools.rs`: lines 1480-1560.
    - `crates/polyclave-core/tests/worker.rs` uses the public API only and stays put.
  - **`mirror.rs`**:
    - Stays in core: `admit`, `reconcile`, `branch_problem` (about 423-480), `sync_done`, `with_repo`, `git`.
    - `publish.rs`: `publish_result_branch`, `fast_forward_job_branch` and `_inner` (833, 1118-1179), `apply_fast_forward_ref`, `stage_commit_into_repo`, `checked_out_*worktree*` (1181-1203).
    - `inspect.rs`: `commit_summary`, `review_diff`, plus the two former static helpers as instance methods.
    - The inline tests (1392+) split the same way.
  - **store `hub.rs`**:
    - `hub_turns.rs`: `hub_claim`, `hub_authorize`, `hub_replace_missing_turn`, `finish_hub`, `end_without_reply`, `register_manager`, `hub_tool_scope`.
    - `tickets.rs`: `hub_ticket_inner`, `hub_ticket_for_dispatch`, `close_ticket`, `extend_ticket_budget`, `auto_close_ticket_if_settled`, plus `reserve_ticket` and `MAX_TICKET_RUNS` from `lib.rs`.
    - `hub_inbox.rs`: `enqueue_hub_message`, `hub_enqueue*`, `hub_worker_receipt`.
    - `profiles.rs`: the builtin profiles and the profile switch.
  - **Agenda #22**: `register_manager`, `has_live_manager_turn` (`runs.rs:1685-1695`) and `live_work` (F10a) must share one definition of a live manager turn.

### F16 [P2] [static-inference] [novel] The S0 fact pack counts about 4.3k production lines as tests
- **Location**:
  - `docs/superpowers/audits/batch8-9/fact-pack.md` (LOC table).
  - `crates/polyclave-core/src/runner.rs:110-118`: an inline test module sits before about 1,000 production lines.
  - `crates/polyclave-store/src/stage2.rs:333-334`: a `#[cfg(test)]` function appears at line 333, while production code continues to line 2,336.
- **Problem**:
  - The fact pack reports 2,837 / 4,332 / 1,044 production lines (core / store / proto).
  - A counter that recognizes test modules finds 5,310 / 6,334 / 907 non-blank, non-comment lines: about 12.6k for the slice, close to the plan §5 13k cap.
- **Action & Blast Radius**: Recount with that counter. No code change.

### F17 [Cut] [static-inference] [novel] Dead `project_settings` host-checks switch, with a dormant "skip host checks" branch
- **Location**: `crates/polyclave-store/src/stage2.rs:143-147` (table), `stage2.rs:1449-1509` (four functions), `crates/polyclave-hub/src/pr_gate.rs:4938-4950`, `crates/polyclave-store/src/project_delete.rs:112`.
- **Problem**:
  - `set_job_branch_host_checks_enabled` has no production caller; only tests call it.
  - So the setting is always `None` unless the database is edited by hand, and the `Some(false)` branch, which approves a gate without host checks, cannot be reached from any product surface.
  - These functions also hold the slice's only `std::fs::canonicalize` calls (D6).
- **Action & Blast Radius**:
  - Delete the table, the four functions and the `Some(false)` branch.
  - Blast radius: the stage2 tests at 2685-2878, the delete list, and one `pr_gate.rs` branch.
  - No §1.3 invariant is touched, and a dormant check-skipping path goes away.
  - About −70 store / −25 hub / −10 test LOC.

### F18 [Cut] [static-inference] [novel] About 12 production APIs used only by tests
- **Location**:
  - `crates/polyclave-store/src/stage4.rs:193` (`store_memory_embedding`) and `stage4.rs:208` (`hybrid_search_memory`).
  - `crates/polyclave-core/src/mirror.rs:423` (`check_run_branch`) and `mirror.rs:652` (`job_branch_range_commits`).
  - `crates/polyclave-store/src/role_presets.rs:93` (`delete_role_preset`).
  - `crates/polyclave-store/src/stage2.rs:974` (`create_pr_gate`) and `stage2.rs:1920` (`pr_gate_head`).
  - `crates/polyclave-store/src/hub.rs:904` (`hub_switch_profile`).
  - `crates/polyclave-store/src/mesh_limits.rs:99` (`mesh_node_limit`).
  - `crates/polyclave-store/src/publish.rs:71` (`record_run_origin_snapshot`).
  - `crates/polyclave-store/src/repo_scm.rs:59` (`set_repo_scm_setting`).
  - `crates/polyclave-proto/src/dto.rs:384` (`TestResultSource::HostRun`, which is never written).
- **Problem**:
  - Grep across `bins/`, `crates/` and `apps/` finds no production reference. The only hits are in inline test modules (`mirror.rs` from line 1392, `role_presets.rs` from 194, `scm_observer.rs` from 730).
  - These cut candidates are separate from the six paused-feature items.
- **Action & Blast Radius**:
  - Delete them or mark them `#[cfg(test)]`, and point tests at the production entry points.
  - About −250 LOC; measure at cut time.
  - `HostRun` is exported to TS, so the UI types must change with it.

### F19 [Cut] [needs-host-verification] [known] Store side of paused features
- **Location**:
  - `crates/polyclave-store/src/stage4.rs:16-45`: evolution, skills, community. Keep `local_embedding`, which production `find_memory` uses.
  - `crates/polyclave-store/src/stage3.rs:384-590`: mesh nodes and notification channels.
  - `crates/polyclave-store/src/mesh_limits.rs` and `crates/polyclave-store/src/remote_dispatch.rs`.
  - The council block of `stage2.rs` (532-604, 739-973).
- **Problem**:
  - Routes and tools reach these paths (S0 fact pack), but real use cannot be seen from code.
  - If unused, about 1.1k store LOC could go (roughly 300 council, 205 stage3, 96, 197 and 300 stage4), plus callers in other slices.
- **Action & Blast Radius**:
  - Decide after the count below, and cut whole features only.
  - Blast radius: the delete-list entries in `project_delete.rs` and the mesh exclusion in `check_local_run_cap`.
- **Host Verification Command**: `sqlite3 -readonly "<state-dir>/polyclave.sqlite" "SELECT 'councils',COUNT(*) FROM councils UNION ALL SELECT 'evolution_suggestions',COUNT(*) FROM evolution_suggestions UNION ALL SELECT 'local_skills',COUNT(*) FROM local_skills UNION ALL SELECT 'mesh_nodes',COUNT(*) FROM mesh_nodes UNION ALL SELECT 'notification_channels',COUNT(*) FROM notification_channels UNION ALL SELECT 'remote_dispatches',COUNT(*) FROM remote_dispatches UNION ALL SELECT 'mesh_admissions',COUNT(*) FROM mesh_admissions;"`

## Not Checked
- No tests, builds or binaries were run, because `cargo` writes `target/` and this audit is read-only. The only behavior I exercised was the read-only git probe in F2; everything else is static reading.
- Windows-specific behavior:
  - whether rows keyed by `\\?\` repo variants survive `delete_project` (F10d);
  - empty `hooksPath` on Windows drive roots (F2);
  - `free_space` on volumes over 16 TiB, given macOS `statvfs` uses 32-bit block counts (`runner.rs:43-46`).
- Cleanup after `delete_project` that `bins/` performs (worktrees, staging repos, `refs/bases`/`refs/runs`). Also not checked: whether branch cleanup reaches `refs/bases/<id>` left behind when admission fails after `git.admit` (`runs.rs:741-789`).
- The file mode of the SQLite, WAL and SHM files at creation, and the permissions of the `mirrors/`, `worktrees/` and `staging/` roots.
- How the Hub frames SCM observations and PR-gate revise prompts (Slices 2 and 4), and how the Lead MCP client relays Worker output into `resolve_run` notes.
- Inline test module contents beyond grep. Grep found no tests for the F3, F4 or F5 interleavings.
- Real ledger usage of the paused features (F19 command), and real-device verification for every module in the budget table.

VERDICT: REQUEST CHANGES