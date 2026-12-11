# Batch 8→9 Audit — slice-5a-core-store-proto

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty)
- **Vendor / Observed Model / Effort**: `agy / Gemini 4 Neon (XHigh) / extra high (host preflight: supports_reasoning_effort=false)`
- **Network Access Observed**: `no`

## Executive Summary
- **Four P0 defects found in Slice 5a production code**: (1) `MirrorManager::fast_forward_job_branch_in_repo` (`mirror.rs:848-864`) instantiates a throwaway `MirrorManager` with empty `hooks: PathBuf::new()`, passing `-c core.hooksPath=` (which Git resolves to repo root `./`, confirmed locally) before running `git merge --ff-only`, allowing arbitrary unsandboxed host code execution via a repo-root `post-merge` file while also bypassing `MirrorManager.locks`; (2) `Store::curate_memory` (`memory.rs:251-272`) only checks `requires_user_confirmation` on the incoming candidate `id` and never on the target `prior`, letting `Curator::Hub` supersede user-confirmed `verified` constraints with untrusted candidates, while `propose_memory` allows Workers to forge `kind = 'receipt'`; (3) `scope.rs:251-261` (`glob_match_dp`) lets `**/` match mid-filename prefixes without a `/` boundary (e.g. `crates/**/bar.rs` matches `crates/xbar.rs`), bypassing Ticket `allowed_paths` enforcement in `commit_and_stage`; (4) `writer.rs:146,160-163,546-603` runs `upgrade_runs_vendor` *after* `attempts::upgrade` and rebuilds `runs` without `review_only`, immediately dropping `runs.review_only` on legacy DB upgrades and breaking all subsequent queries referencing that column.
- **Core R1/R3 receipt-to-mirror verification holds, but workflow and concurrency edges break**: `classify_run` / `classify_review_run` and `r1_verified_sha` cleanly prevent human accepts (`result_source='user'`) or missing receipts from reaching PR-gate auto-publish. However, `stage.rs:201` blinds `commit_and_stage` to global `~/.gitconfig` (`user.name`/`user.email`), `runs.rs:851-864` wedges `complete: false` -> `NeedsReview` Runs on `WorkerChat` by reusing an Attempt that already has `accepted=1` in `results`, `runner.rs:774` joins `stderr_thread` with no timeout (risking permanent turn-thread hangs), `mirror.rs:440-475` fails to reject multi-parent merges pushed directly to `staging`, and `worktree.rs:388-457` mutates the bare mirror without locking and leaks `$TMPDIR/polyclave-review-*` on crash.
- **Disaster recovery, auth storage, and concurrency bottlenecks**: Confirmed `project_delete.rs:25` is permanently wedged by non-terminal `pr_gates` (no cancel/reject state), misses running `manager` turns (`project_delete.rs:24`), and mismatches Windows `\\?\` canonicalized `project_settings.repo_cwd` (`stage2.rs:1491`). Confirmed `stage3.rs:176` accumulates never-expiring CLI tokens on repeated `setup`, while `verify_device_token` (`stage3.rs:306-337`) serializes *every* paired-device HTTP request (even invalid tokens) through the single `synchronous=FULL` SQLite writer thread; `upsert_mesh_node` (`stage3.rs:384-424`) silently un-revokes revoked mesh nodes; `runner.rs:363-368` holds `TurnRunner.active` across `RunManager.gate` and full git checkouts.
- **Batch 9 coupling & high-ROI cuts**: Agenda #14 is refined — `polyclave-store/Cargo.toml` has *no* `polyclave-os` dependency today, yet `stage2.rs:267-336` spawns `/usr/bin/sandbox-exec`. Moving the probe to `polyclave-os` and dropping test-only `Store::job_branch_host_checks_enabled` removes OS coupling *without* adding `store -> os`. `has_live_manager_turn` (`runs.rs:734,1256,1287`) and `register_manager` keying by `(repo_cwd, profile_id, provider_model)` (`hub.rs:557`) directly block Batch 9 persistent multi-vendor managers. Non-anchored dead code (`hybrid_search_memory`, `admission_policies`, test-only `Store` wrappers, duplicated git builders, stubbed `consult`) accounts for **~365–405 prod LOC** cuttable immediately, alongside **~1,375 prod LOC** of paused Stage 2–4 persistence/DTOs (Council, Mesh, Evolution/Skills/Community).

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P0 | test-evidenced | novel | `crates/polyclave-core/src/mirror.rs:133-134,848-864,941-950` | Standalone `MirrorManager` helpers set empty `core.hooksPath=` (`./` repo root) enabling unsandboxed `post-merge` RCE and bypassing repo locks |
| F2 | P0 | static-inference | novel | `crates/polyclave-store/src/memory.rs:52-79,236-282` | `Curator::Hub` bypasses `requires_user_confirmation` via `MemoryAction::Supersede`; Workers can propose `kind='receipt'`/`constraint` |
| F3 | P0 | static-inference | novel | `crates/polyclave-core/src/scope.rs:251-261` | Hand-rolled `**/` glob matcher ignores `/` boundary and matches mid-filename prefixes, bypassing Ticket `allowed_paths` |
| F4 | P0 | static-inference | novel | `crates/polyclave-store/src/writer.rs:146,160-163,546-603` | `upgrade_runs_vendor` runs after `attempts::upgrade` and drops `runs.review_only` on legacy DB upgrades; unchecked `foreign_keys=OFF` rebuilds |
| F5 | P1 | static-inference | novel | `crates/polyclave-core/src/runner.rs:1135-1156` | `worker_instructions` has zero untrusted-data framing or prompt-injection boundary between host contract and `{prompt}` |
| F6 | P1 | test-evidenced | novel | `crates/polyclave-core/src/stage.rs:199-207` | `commit_and_stage` isolates `GIT_CONFIG_GLOBAL=""` when reading `user.name`/`user.email`, failing repos using global `~/.gitconfig` |
| F7 | P1 | static-inference | novel | `crates/polyclave-core/src/runs.rs:851-864,1439-1447,1523-1524` | `complete: false` -> `NeedsReview` Runs wedge on `WorkerChat` by reusing an Attempt that already holds `accepted=1` in `results` |
| F8 | P1 | static-inference | novel | `crates/polyclave-core/src/runner.rs:755-786` | Unbounded `stderr_thread.join()` on non-zero exit hangs worker turn thread forever if a descendant keeps stderr open |
| F9 | P1 | needs-host-verification | known | `crates/polyclave-store/src/project_delete.rs:21-39,112-114`; `stage2.rs:1451,1491` | `delete_project` wedged by non-terminal `pr_gates` (no cancel/reject), misses live `manager` turns, and mismatches Windows `\\?\` `project_settings` |
| F10 | P1 | static-inference | known | `crates/polyclave-store/src/stage3.rs:176-179,306-337` | `issue_local_cli_device_token` accumulates unrevoked CLI tokens; `verify_device_token` takes `self.write` (`synchronous=FULL`) on every HTTP call |
| F11 | P1 | static-inference | novel | `crates/polyclave-store/src/stage3.rs:384-424` | `upsert_mesh_node` `ON CONFLICT DO UPDATE` silently un-revokes previously revoked mesh nodes and restores permissions |
| F12 | P1 | static-inference | novel | `crates/polyclave-core/src/worktree.rs:388-457,489-516` | `DisposableReviewWorktree` mutates mirror without `MirrorManager.locks`, omits `core.hooksPath`, and leaks `$TMPDIR` checkouts on crash |
| F13 | P1 | static-inference | novel | `crates/polyclave-core/src/mirror.rs:440-475`; `stage.rs:103-112` | `branch_problem` does not reject multi-parent merge commits pushed directly to `polyclave-staging` |
| F14 | P1 | static-inference | novel | `crates/polyclave-core/src/runner.rs:356-393`; `runs.rs:654,732-758,1256,1287` | `schedule` holds `active` lock across `gate` + full git checkout; `has_live_manager_turn` blocks all repo Runs/cancels/resolutions |
| F15 | P2 | static-inference | novel | `crates/polyclave-store/src/writer.rs:64-73,393-397`; `stage2.rs:190-258`; `runs.rs:37-46,185-193` | Disaster-recovery gaps: unbounded `events` table, no WAL checkpoint policy, cross-crate DDL in `runs.rs`, latent `rebuild_pr_gates` FK trap |
| F16 | P2 | static-inference | novel | `crates/polyclave-proto/src/model_vendor.rs:16-50` | `model_vendor()` misclassifies provider-prefixed IDs (`openai/gpt-*`) as `Other` and `sol*`/`o1*` as `Openai`, breaking Batch 9 floors/heterogeneity |
| F17 | P2 | static-inference | novel | `crates/polyclave-store/src/stage2.rs:267-336`; `hub.rs:107,557`; `runs.rs:773-775`; `runner.rs:35-108` | Batch 9 coupling & split seams: Agenda #14 sandbox probe without `store->os`, `free_space` FFI in core, `builtin-<vendor>` profile pollution, manager key rigidity |
| F18 | P2 | static-inference | novel | `crates/polyclave-store/src/stage2.rs:1274-1292,1588-1613,1835-1841`; `hub.rs:115-129,209-215,941-960`; `memory.rs:146-165`; `runner.rs:605-616`; `runs.rs:541` | Minor store/core state-machine & observability edge cases (`arm_auto_merge` SHA check, premature ticket close, silent memory decode drop, usage fallback, N+1 scan) |
| F19 | Cut | static-inference | novel | `crates/polyclave-store/src/stage4.rs:193-255`; `stage2.rs:974-995,1469-1482,1741-1747`; `role_presets.rs:133-147`; `hub.rs:626-639,904-906`; `runs.rs:1263-1265` | (Non-anchored) Delete zero-caller `store_memory_embedding`/`hybrid_search_memory` and test-only `Store`/`RunManager` wrapper methods (~135 prod LOC) |
| F20 | Cut | static-inference | novel | `crates/polyclave-store/src/schema.sql:5,21,48-53,80,121-122,138`; `hub.rs:769-777`; `dto.rs:208,278,295,344,490`; `runs.rs:1552-1559` | (Non-anchored) Remove zero-writer switches/columns (`admission_policies`, `context_refs_json`, `sessions.agent_thread_id`, `AnthropicCompat`) and stub `consult` (~120–160 prod LOC) |
| F21 | Cut | static-inference | novel | `crates/polyclave-core/src/scope.rs:42-64,231-322`; `worktree.rs:489-516` | (Non-anchored) Deduplicate hardened git command builder across `mirror`/`scope`/`worktree` and replace buggy DP glob with workspace `globset` (~110 net prod LOC) |
| F22 | Cut | static-inference | known | `crates/polyclave-store/src/{stage2,stage3,stage4,mesh_limits,remote_dispatch}.rs`; `crates/polyclave-proto/src/{dto,events,attention}.rs` | Paused Stage 2–4 persistence & DTO surface (Council, Agent Mesh, Evolution, Local Skills, Community Draft) (~1,375 prod LOC in Slice 5a) |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14
- **Fold into Batch 9 design**: F15, F16, F17
- **Cut / Simplify**: F19, F20, F21, F22
- **Defer**: F18 (bundle incrementally with F17 module splits or targeted hardening passes)

## Callers
- **Coverage Declaration**:
  - **Full read (100% production code)**:
    - `crates/polyclave-core/src/` (9 `.rs` files, 5,690 prod LOC): `lib.rs`, `classify.rs`, `mirror.rs`, `recovery.rs`, `runner.rs`, `runs.rs`, `scope.rs`, `stage.rs`, `worktree.rs`, plus `crates/polyclave-core/Cargo.toml`.
    - `crates/polyclave-store/src/` (17 `.rs` files + `schema.sql`, 7,119 prod LOC): `lib.rs`, `schema.sql`, `attempts.rs`, `hidden_projects.rs`, `hub.rs`, `memory.rs`, `mesh_limits.rs`, `project_delete.rs`, `publish.rs`, `remote_dispatch.rs`, `repo_scm.rs`, `role_presets.rs`, `scm_cursors.rs`, `stage2.rs`, `stage3.rs`, `stage4.rs`, `test_results.rs`, `writer.rs`, plus `crates/polyclave-store/Cargo.toml`.
    - `crates/polyclave-proto/src/` (6 `.rs` files, 1,044 prod LOC): `lib.rs`, `attention.rs`, `dto.rs`, `error.rs`, `events.rs`, `model_vendor.rs`, plus `crates/polyclave-proto/Cargo.toml`.
  - **Grep-only**: All inline `#[cfg(test)] mod` blocks in the above files; `crates/polyclave-core/tests/` (read targeted excerpts in `stage_author.rs:1-125` and `worker.rs:820-860` to verify findings); `crates/polyclave-store/tests/` (read targeted excerpt in `store.rs:355-475`); targeted cross-file caller verification in `bins/polyclaved/src/{auth.rs,setup.rs,lead_mcp.rs,hub_api/http.rs,hub_api/tools.rs}`, `crates/polyclave-adapters/src/mcp.rs`, `crates/polyclave-hub/src/{curation.rs,pr_gate.rs}`, and `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`.
  - **Not touched**: Full production reads of `polyclave-hub`, `polyclave-adapters`, `polyclave-os`, `polyclave-mesh`, `bins/polyclaved`, `apps/polyclave-app/ui`, `apps/polyclave-app/src-tauri`, and standalone test suites (owned by Slices 2, 3, 4, 5b, 6).
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - **Core orchestration & Git host-broker entry points**: `RunManager::{accept, accept_guarded, accept_local_worker, begin, begin_revision, resolve_seen, commit_and_stage, verified_tip, read_review_diff, with_project_delete}`, `TurnRunner::{schedule, schedule_revision, cancel, recover, wait_idle, check_free_space, sweep_build_caches}`, `MirrorManager::{admit, prepare_attempt, prepare_revision_attempt, commit_and_stage, reconcile, check_run_branch, sync_done, publish_result_branch, resolve_job_branch_range, fast_forward_job_branch, fast_forward_job_branch_in_repo, merge_local_job_branch, review_diff}`, `WorktreeManager::{with_disposable_review_worktree, with_disposable_review_worktree_async}`, `scope::{check_touched_paths, validate_touched_paths, extract_out_of_scope_instruction_paths}`.
  - **Auth & untrusted-data surfaces**: `stage3.rs` (`issue_local_cli_device_token`, `create_pairing_ticket`, `exchange_pairing_ticket`, `verify_device_token`, `revoke_paired_device`, `upsert_mesh_node`, `revoke_mesh_node`), `hub.rs` (`hub_tool_scope`, `hub_claim`, `hub_authorize`, `hub_enqueue`, `hub_enqueue_external`, `hub_ticket_inner`, `hub_worker_receipt`), `memory.rs` (`propose_memory`, `record_run_memory`, `draft_correction`, `draft_run_correction`, `curate_memory`, `find_memory`), `runner.rs` (`worker_instructions`, `redact_stderr_tail`, `secretless`), `writer.rs` (`append_change` secret key filter).
  - **Crate dependency boundaries**: `polyclave-proto` (transport + `ts-rs`, no OS/SQLite) <- `polyclave-store` (SQLite + `polyclave-proto`, *no* `polyclave-os` dependency in `Cargo.toml` despite embedding `/usr/bin/sandbox-exec` probe) <- `polyclave-core` (depends on `polyclave-os`, `polyclave-proto`, `polyclave-adapters`, `polyclave-store`, and directly on `rusqlite`!).

## Safety constraints
- **Non-Cuttable Invariants Audit** (Plan §1.3):
  1. **R1 / R3 & Attempt isolation**: Core `classify_run` / `classify_review_run` (`classify.rs:49-133`), `r1_verified_sha` (`runs.rs:1095-1120`), `idx_results_one_accepted_per_attempt` (`schema.sql:157`), and `recovery.rs:40-72` (refusing to erase markers if `exclude_old_supervisor` fails) uphold R1/R3: no path marks a Run `Done` with `result_source='agent'` without an accepted receipt matching the append-only mirror tip (human `Resolution::Accept` writes `result_source='user'` and is rejected by `r1_verified_sha`). **Violations/gaps found**: `F3` (`scope.rs` `**/` glob bypass weakens scope enforcement in `commit_and_stage`), `F13` (`branch_problem` accepts multi-parent merges pushed directly to `staging`), `F7` (`complete: false` + `WorkerChat` Attempt reuse wedges instead of cleanly isolating a new Attempt).
  2. **Git safety redlines (`expectedHeadOid` / no force-push / no `main` rewrite)**: `publish_result_branch`, `fast_forward_job_branch`, and `merge_local_job_branch` enforce `--ff-only` / CAS `update-ref` with `expected_old_sha` and refuse dirty worktrees. **Violation found**: `F1` (`fast_forward_job_branch_in_repo` runs `git merge --ff-only` with empty `-c core.hooksPath=` -> `./` repo root and without `MirrorManager.locks`), plus `F12` (`DisposableReviewWorktree` runs without locks or `core.hooksPath`).
  3. **Sandbox fail-closed & credential isolation**: `runner.rs:855-859` fails closed (`IsolationUnavailable`) when `requires_external_isolation` is set without `confinement`; `mirror.rs:1369-1390` strips credentials from `origin_snapshot`; `TurnDto` and `PairedDeviceDto` omit secrets. **Gaps found**: `F1` escapes host git hook isolation; `F18` notes `runner.rs:605-616` only redacts Claude API keys (not Codex/Agy/Dsh env keys) from stderr/stdout tails.
  4. **Auth boundaries**: `hub_tool_scope` (`hub.rs:833-842`) checks `host_instance_id`, `mcp_token`, `status='running'`, `phase='authorized'`, `mcp_revoked=0`, `run_id IS NULL`, `mode=s.role`; `exchange_pairing_ticket` uses 244-bit CSPRNG tokens stored SHA-256 hashed; `verify_device_token` enforces bidirectional exact `peer_identity` match and immediate `revoked_at` checks. **Violations/gaps found**: `F10` (CLI token accumulation + single-writer contention on every HTTP auth check) and `F11` (`upsert_mesh_node` un-revokes revoked mesh nodes).
  5. **Untrusted data & prompt-injection boundaries (`source='host'`)**: `hub.rs:155-171,667-668` correctly prevents `source='host'` external observations from becoming Ticket `basis_msg_id`. **Violations found**: `F2` (`Curator::Hub` can supersede user-confirmed `verified` constraints via `MemoryAction::Supersede`, and Workers can propose `kind='receipt'`), `F5` (`worker_instructions` has no untrusted-data framing or structural delimiter), and `F18` (`enqueue_hub_message` idempotency ignores `source`).
  6. **Private file permissions & privacy scan**: `MirrorManager` (`mirror.rs:57-65`), `stage.rs:66`, `worktree.rs:281,294,366,406`, and `runner.rs:203` consistently use `polyclave_os::create_private_dir` (`0700`) and `canonical_real_path`. No cut recommendation weakens any of the 6 invariants.
- **Verification of Plan's "To-Verify" Claims**:
  - **`pr_gates` lacks cancel/reject and blocks `delete_project`**: **`confirmed`** (`crates/polyclave-store/src/project_delete.rs:25`, `crates/polyclave-proto/src/dto.rs:598-614`, `crates/polyclave-store/src/stage2.rs:1274-1292` — see **F9**).
  - **Repeated `setup` accumulates `issue_local_cli_device_token` tokens (`stage3.rs:176`)**: **`confirmed`** (`crates/polyclave-store/src/stage3.rs:176-179`; called unconditionally by `bins/polyclaved/src/setup.rs:269-271` and `bins/polyclaved/src/lead_mcp.rs:71-73` — see **F10**).
  - **Device token revocation takes immediate effect**: **`confirmed`** for subsequent HTTP requests (`crates/polyclave-store/src/stage3.rs:324-326,362-382` queries SQLite directly without caching; long-lived SSE stream teardown is in Slice 4).
  - **Agenda #14 (`polyclave-store` -> `polyclave-os` dependency for sandbox probe)**: **`partial`** — Confirmed that `host_check_sandbox_available` + `/usr/bin/sandbox-exec` spawn live in `crates/polyclave-store/src/stage2.rs:267-336` while `crates/polyclave-store/Cargo.toml` has no `polyclave-os` dep; **refuted** that moving the probe *requires* adding `store -> os`, because `Store::job_branch_host_checks_enabled` (`stage2.rs:1470`) is test-only and production callers use `job_branch_host_checks_setting` + `pr_gate::host_check_sandbox_available()` (see **F17**, **F19**).
  - **Flaky test anchor `crates/polyclave-core/tests/worker.rs:838` (Windows 10060)**: **`partial` (`needs-host-verification`)** — Verified at `crates/polyclave-core/tests/worker.rs:837-860` that `connect_loopback` retries `TimedOut`/`ConnectionRefused`/`ConnectionReset`/`Interrupted` for 10s, but busy-spins via `std::thread::yield_now()` with zero backoff (confirming `PLAN-ISSUES.md:1339`); actual Windows 10060 reproduction requires Windows host verification.
  - **`MAX_TICKET_RUNS = 20` vs DB cap**: **`confirmed`** (`crates/polyclave-store/src/lib.rs:38` and `hub.rs:602,658` enforce `1..=20` per create/extend, while `schema.sql:63` and `hub.rs:611` cap cumulative `max_runs` at `100`).
  - **`CODEX_SERVICE_TIERS` compatibility code (D2 probe #4)**: **`refuted` as dead code** — Actively wired end-to-end (`polyclave-proto/src/lib.rs:14`, `polyclave-store/src/lib.rs:94-119`, `polyclave-core/src/runner.rs:847-851,1158-1173`, `bins/polyclaved/src/hub_api/http.rs:126,239-266`) and tied to an active user policy decision (`2026-12-08-pre-batch9-audit-agenda.md:8`); do not cut yet.
  - **`source='host'` vs `source='user'` Ticket basis invariant (`hub.rs`)**: **`confirmed`** for Ticket creation (`hub.rs:155-171,667-668`), with a minor replay edge case in `enqueue_hub_message` (`hub.rs:209-215`, see **F18**).

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**:
  - **Note on S0 Fact Pack LOC split**: In `fact-pack.md`, files containing a mid-file `#[cfg(test)]` helper/module (`runs.rs:218`, `runner.rs:110`, `worktree.rs:157`, `stage2.rs:333`, `writer.rs:9`) had subsequent production code counted as inline tests. The table below uses block-aware production/test splitting (`Total = Prod + Inline test`) verified directly on `ac80b89` (`b33f4cd` code tree). Total Slice 5a production LOC = **13,853** (`core` 5,690 + `store` 7,119 incl. `schema.sql` + `proto` 1,044); inline test LOC = **3,894**; standalone test LOC = **6,967** (`core/tests` 3,487 + `store/tests` 3,480).

| Module | LOC (Prod / Total) | pub fn | Error variants | Switches | Tests (Inline + Standalone) | Real-device verified |
|---|---:|---:|---:|---:|---:|---|
| `core/lib.rs` | 19 / 19 | 0 | 3 (`GitError`) | 0 | 0 | yes (workspace) |
| `core/classify.rs` | 134 / 229 | 3 | 0 | 1 (`review_only`) | 1 inline | yes (macOS/Win unit) |
| `core/mirror.rs` | 1,391 / 1,941 | 25 | 0 | 2 (`autocrlf`/`eol`, mirror policies) | 6 inline + `tests/git.rs` | partial (macOS; Win CRLF/FF unverified on real repos) |
| `core/recovery.rs` | 219 / 219 | 1 | 0 | 1 (`hard_stop_excludes_writers`) | 0 inline + `tests/recovery.rs` | partial (offline fake_agent; real SIGKILL unverified) |
| `core/runner.rs` | 1,142 / 1,346 | 17 | 0 | 6 (`POLYCLAVE_DEV_PORTS`, `min_free_bytes`, `review_only`, `effort`, `service_tier`, `confinement`) | 6 inline + `tests/worker.rs` | partial (macOS live CLIs; Win 10060 flaky) |
| `core/runs.rs` | 1,747 / 2,887 | 32 | 0 | 5 (`max_concurrent_runs`, `min_free_bytes`, `review_only`, `max_attempts`, staging scope) | 22 inline + `tests/{worker,recovery,stage_author}.rs` | partial (macOS live; Win path/concurrency unverified) |
| `core/scope.rs` | 323 / 381 | 5 | 0 | 1 (`allowed_paths` glob rules) | 3 inline | no (unit only; `**/` bug unexercised) |
| `core/stage.rs` | 269 / 269 | 0 | 0 | 2 (`STAGING_TIMEOUT`, `allowed_paths`) | 0 inline + `tests/stage_author.rs` | partial (tests set repo-local git user; global config fails) |
| `core/worktree.rs` | 446 / 516 | 9 | 0 | 1 (`POLYCLAVE_CACHE_DIR`) | 3 inline + `tests/git.rs` | partial (macOS; Win symlink-dir & crash-leak unverified) |
| `store/schema.sql` | 218 / 218 | 0 | 0 | 0 (13 base tables + 1 FTS5 + 3 triggers) | via `tests/store.rs` | yes (macOS) |
| `store/lib.rs` | 180 / 180 | 9 | 16 (`Error`) | 2 (`MAX_TICKET_RUNS`, `codex_service_tier`) | 0 inline + `tests/codex_service_tier.rs` | yes (macOS) |
| `store/writer.rs` | 575 / 629 | 11 | 0 | 3 (`KEEP_CHANGES`, `MAX_IDLE_READERS`, `busy_timeout`) | 1 inline + `tests/store.rs` | partial (legacy pre-agy DB upgrade hits F4) |
| `store/attempts.rs` | 230 / 484 | 3 | 0 | 1 (`review_only`) | 5 inline | yes (macOS) |
| `store/hidden_projects.rs` | 42 / 42 | 2 | 0 | 1 (`hidden_projects`) | 0 inline + `tests/store.rs` | yes (macOS CLI) |
| `store/hub.rs` | 962 / 1,177 | 40 | 0 | 3 (`admission_policies` [dead], `max_runs`, `provider_model`) | 5 inline + `tests/store.rs` | yes (macOS Hub turns) |
| `store/memory.rs` | 332 / 332 | 6 | 0 | 1 (`requires_user_confirmation`) | 0 inline + `tests/store.rs` | partial (FTS/trigram only; Supersede bypass unexercised) |
| `store/mesh_limits.rs` | 128 / 128 | 5 | 0 | 1 (`max_concurrent_runs` 1..=16) | 0 inline + `tests/store.rs` | no (Mesh paused; unit/mock only) |
| `store/project_delete.rs` | 123 / 123 | 2 | 0 | 0 | 0 inline + `tests/project_delete.rs` | partial (macOS 8.3; Win `\\?\` & gate wedge unverified) |
| `store/publish.rs` | 75 / 75 | 3 | 0 | 0 | 0 inline + `tests/store.rs` | yes (macOS PR gate) |
| `store/remote_dispatch.rs` | 241 / 241 | 3 | 0 | 0 | 0 inline + `tests/store.rs` | no (Mesh paused; unit/mock only) |
| `store/repo_scm.rs` | 100 / 119 | 4 | 0 | 4 (`protected_mode`, `merger_login`, `merge_mode`, `extra_sensitive_paths`) | 1 inline + `tests/store.rs` | yes (macOS) |
| `store/role_presets.rs` | 194 / 467 | 6 | 0 | 6 (`review_policy` fields + `role_presets`) | 7 inline | yes (macOS) |
| `store/scm_cursors.rs` | 61 / 61 | 2 | 0 | 0 | 0 inline + `tests/store.rs` | partial (offline mock SCM) |
| `store/stage2.rs` | 2,332 / 2,997 | 70 | 0 | 5 (`paused`, `job_branch_host_checks`, `review_mode`, `scm_policy`, `auto_merge_armed`) | 8 inline + `tests/store.rs` | partial (PR gate yes; Council paused/no) |
| `store/stage3.rs` | 587 / 587 | 15 | 0 | 3 (pairing TTL, `peer_identity`, channel `enabled`) | 0 inline + `tests/store.rs` | partial (CLI token yes; Mesh/ntfy no) |
| `store/stage4.rs` | 464 / 464 | 11 | 0 | 2 (`community.opt_in`, `local_skills.enabled`) | 0 inline + `tests/store.rs` | no (Evolution/Skills/Community paused) |
| `store/test_results.rs` | 275 / 275 | 7 | 0 | 0 | 0 inline + `tests/store.rs` | partial (WorkerClaim yes; HostRun unused) |
| `proto/lib.rs` | 15 / 262 | 0 | 0 | 1 (`CODEX_SERVICE_TIERS`) | 5 inline (incl. `proto.ts` sync check) | yes (CI check) |
| `proto/attention.rs` | 42 / 56 | 3 | 0 | 0 | 1 inline | yes (8.4b) |
| `proto/dto.rs` | 883 / 883 | 4 | 0 | 7 (policy/mode/vendor enums) | 0 | yes (generated `proto.ts`) |
| `proto/error.rs` | 8 / 8 | 0 | 0 (`ApiError` struct) | 0 | 0 | yes |
| `proto/events.rs` | 45 / 54 | 0 | 0 | 0 | 1 inline | yes |
| `proto/model_vendor.rs` | 51 / 78 | 2 | 0 | 0 | 2 inline | partial (prefix-only; router IDs fail) |
| **Slice 5a Totals** | **13,853 / 17,747** (+ 6,967 standalone tests) | **300** | **19** | **57** | **77 inline + 131 standalone = 208** | — |

## Findings

### F1 [P0] [test-evidenced] [novel] Empty `core.hooksPath=` in standalone `MirrorManager` helpers enables unsandboxed repo-root `post-merge` RCE and bypasses per-repo locking
- **Location**: `crates/polyclave-core/src/mirror.rs:133-134, 700-706, 732-738, 848-864, 941-950` (`MirrorManager::base_git_command`, `commit_range_hashes_in_dir`, `branch_tip_oid`, `fast_forward_job_branch_in_repo`, `apply_fast_forward_ref`)
- **Problem / Drift / Redundancy**:
  - Three static helpers (`commit_range_hashes_in_dir`, `branch_tip_oid`, and `fast_forward_job_branch_in_repo`) construct an ad-hoc `MirrorManager { root: PathBuf::new(), hooks: PathBuf::new(), locks: Arc::default(), ... }`.
  - `base_git_command` unconditionally passes `-c core.hooksPath={}` (`mirror.rs:133-134`), which with `PathBuf::new()` becomes `-c core.hooksPath=`.
  - **Command evidence on baseline checkout**: running `git -C . -c core.hooksPath= rev-parse --git-path hooks` outputs `./` (the repository working tree root!), and `man githooks` confirms `post-merge` is invoked by `git merge` (including `--ff-only`).
  - `fast_forward_job_branch_in_repo` (called from `crates/polyclave-hub/src/pr_gate.rs:4400, 4894`) calls `apply_fast_forward_ref` -> `git merge --ff-only <local_tmp>` (`mirror.rs:943-947`) inside a checked-out worktree on the host outside any sandbox. Any untrusted repository or Worker commit introducing an executable `./post-merge` file at the repo root achieves arbitrary host code execution during job-branch fast-forward!
  - In addition, `fast_forward_job_branch_in_repo` uses a fresh `locks: Arc::default()` and never calls `with_repo()`, completely bypassing `MirrorManager`'s per-repo mutex (`self.locks`) while mutating `refs/polyclave-publish-job/<sha>` in `mirror` and `refs/polyclave-ff/<new_head>` + `refs/heads/<job_branch>` in `repo` concurrently with active mirror operations.
- **Action & Blast Radius**:
  - Eliminate the throwaway `MirrorManager` constructors (`mirror.rs:700-706, 732-738, 848-864`). Pass `&MirrorManager` (or `Arc<MirrorManager>`) from `PrGateDeps` / `Hub` into `pr_gate.rs:4135-4203, 4400, 4894` and `hub_api.rs:1990` so all mirror/repo git calls share `self.hooks` (real `empty-hooks` dir) and `self.locks`.
  - As defense-in-depth in `base_git_command`, assert/require `!self.hooks.as_os_str().is_empty()` or fall back to `/dev/null` (Unix) / `NUL` (Windows) — never empty `core.hooksPath=`.
  - Blast radius: small (~4 call sites in `pr_gate.rs` and `hub_api.rs`, ~30 LOC net delta).

### F2 [P0] [static-inference] [novel] `Curator::Hub` bypasses `requires_user_confirmation` guard via `MemoryAction::Supersede`, and Workers can propose `kind='receipt'`/`constraint`
- **Location**: `crates/polyclave-store/src/memory.rs:52-79, 236-282` (`Store::propose_memory`, `Store::curate_memory`); cross-checked `bins/polyclaved/src/hub_api/tools.rs:643-652, 790-820`
- **Problem / Drift / Redundancy**:
  - `memory.rs:251` attempts to stop `Curator::Hub` from mutating user-confirmed corrections:
    `if actor != Curator::User && existing.evidence.as_ref().and_then(|e| e.get("requires_user_confirmation")).and_then(Value::as_bool) == Some(true) { return Err(Error::ConflictError); }`
  - However, for `MemoryAction::Supersede(prior)` (`memory.rs:261-272`), `existing` is the *incoming candidate* (`id`), while `old` is the *target verified item* (`prior`). Line 251 never checks `old.evidence.requires_user_confirmation` (nor `old.created_by == "user"` or `"host"`).
  - Consequently, a prompt-injected Hub (`Curator::Hub` via `memory_commit`/`memory_supersede` at `tools.rs:643-652`) can take a Worker-proposed or Hub-proposed candidate (`evidence_json = NULL`, so line 251 passes) with `kind = 'constraint'` and call `memory_supersede(id = candidate, prior = user_confirmed_constraint)`, replacing a user-confirmed safety constraint with attacker-controlled instructions that are then injected as `verified` memory into every subsequent Worker's `memory_brief`/`memory_search`.
  - Separately, `Store::propose_memory` (`memory.rs:52-79`) does not restrict `input.kind`, allowing an untrusted Worker to propose `MemoryKind::Receipt` (forging a host-only receipt category), `Constraint`, or `Preference` into `candidate` status without `requires_user_confirmation`, and `Curator::Hub` can promote any Worker candidate straight to `verified`. (Also note `tools.rs:811` inserts Hub/Manager candidates without computing `embedding_blob`, unlike `memory.rs:71`.)
- **Action & Blast Radius**:
  - In `curate_memory` (`memory.rs:263-268`), enforce the exact same `requires_user_confirmation` and provenance check on `old` (`prior`): `Curator::Hub` must never supersede or archive any row where `old.evidence["requires_user_confirmation"] == true` or `old.created_by == "user" || old.created_by == "host"`.
  - In `propose_memory` (`memory.rs:52-61`) and `tools.rs:790-807`, reject `MemoryKind::Receipt` (reserved exclusively for `Store::record_run_memory`). For Worker-originated `Constraint`/`Preference`/`Decision` proposals (`propose_memory`), stamp `evidence_json = {"requires_user_confirmation": true, "source_run_id": run}` (or block `Curator::Hub` from promoting Worker proposals to `verified` without user confirmation), preserving Plan §1.3 Invariant #5.
  - Blast radius: localized to `memory.rs`, `tools.rs`, and unit tests (~25 LOC).

### F3 [P0] [static-inference] [novel] Hand-rolled `**/` glob matcher in `scope.rs` ignores `/` boundaries, bypassing Ticket `allowed_paths` enforcement
- **Location**: `crates/polyclave-core/src/scope.rs:251-261` (`glob_match_dp`, invoked by `matches_touched_rule` -> `validate_touched_paths` -> `stage.rs:237` and PR-gate scope checks)
- **Problem / Drift / Redundancy**:
  - In `glob_match_dp`:
    ```rust
    if p + 1 < pat.len() && pat[p + 1] == b'*' {
        let mut next_p = p + 2;
        if next_p < pat.len() && pat[next_p] == b'/' { next_p += 1; }
        glob_match_dp(pat, text, next_p, t, stride, memo)
            || (t < text.len() && glob_match_dp(pat, text, p, t + 1, stride, memo))
    }
    ```
  - Because the right branch advances `t + 1` while staying on `p` (`**/`), and the next recursive call can immediately take the left branch `(next_p, t + 1)` skipping the `/` in `**/`, `**/` effectively degrades to `**` and matches arbitrary mid-filename prefixes with no directory separator!
  - Concrete bypass trace:
    - Rule `crates/**/bar.rs`, path `crates/xbar.rs`: `(p=7 "**/", t=7 "xbar.rs")` -> consumes `'x'` via `(7, 8)` -> takes `next_p=10` matching `"bar.rs"` == `"bar.rs"` -> returns **`true`**.
    - Likewise `src/**/mod.rs` matches `src/chmod.rs`, `docs/**/auth.md` matches `docs/oauth.md`.
  - Because `stage.rs:237` uses `validate_touched_paths` to enforce Ticket `allowed_paths` during `commit_and_stage`, a Worker operating under any `**/` rule can commit and stage changes to out-of-scope sibling files without triggering a scope violation.
  - Additionally, `memo` allocates `(pat.len() + 1) * (text.len() + 1)` `Option<bool>` entries with recursion depth `pat.len() + text.len()`, which can spike memory/stack on adversarial long patterns inside a 16 KiB `mandate_json`.
- **Action & Blast Radius**:
  - Replace `glob_match` / `glob_match_dp` / `match_char_class` (`scope.rs:231-322`, 92 LOC) with `globset::GlobBuilder::new(rule).literal_separator(true).build()` (`globset v0.4.22` is already in `Cargo.lock` and used by `polyclave-hub`), or fix `**/` semantics so consuming a character only matches `next_p` at `t == 0` or immediately after `text[t - 1] == b'/'`.
  - Add regression tests proving `crates/**/bar.rs` rejects `crates/xbar.rs` while still accepting `crates/bar.rs` and `crates/a/b/bar.rs`.
  - Blast radius: `crates/polyclave-core/src/scope.rs` (+ optional workspace `globset` dep in `polyclave-core/Cargo.toml`; also see **F21**).

### F4 [P0] [static-inference] [novel] `upgrade_runs_vendor` runs after `attempts::upgrade` and drops `runs.review_only` on legacy DB upgrades; post-commit table rebuilds skip `foreign_key_check`
- **Location**: `crates/polyclave-store/src/writer.rs:146, 160-163, 474-603` (`Store::open`, `upgrade_ticket_budget`, `upgrade_provider_profiles`, `upgrade_runs_vendor`); `crates/polyclave-store/src/attempts.rs:58-63`
- **Problem / Drift / Redundancy**:
  - In `Store::open`:
    1. Inside `migration` transaction (`writer.rs:146`), `attempts::upgrade(&migration)` executes `ALTER TABLE runs ADD COLUMN review_only INTEGER NOT NULL DEFAULT 0 CHECK (review_only IN (0, 1))`.
    2. `migration.commit()` commits (`writer.rs:160`).
    3. Line 162 then calls `upgrade_runs_vendor(&mut db)`. For any pre-`agy`/`dsh` database whose `runs` DDL lacks `'agy'` and `'dsh'`, `upgrade_runs_vendor` (`writer.rs:564-597`) creates `runs_rebuilt` **without `review_only`**, copies all columns except `review_only`, drops `runs`, and renames `runs_rebuilt` to `runs`!
  - Immediately after `Store::open` returns, `runs` has **no `review_only` column**: every `RunManager::accept` (`runs.rs:779`), `load_run_review_only` (`runs.rs:1660`), and `run_report_details` (`attempts.rs:159`) fails with `SQLite error: no such column: review_only` for the entire lifetime of that daemon process. On a subsequent restart, `attempts::upgrade` re-adds `review_only` with `DEFAULT 0`, silently resetting any `review_only = 1` rows.
  - Compounding migration fragility: `upgrade_provider_profiles`, `upgrade_runs_vendor`, and `upgrade_ticket_budget` (`writer.rs:161-163, 474-603`) execute *outside* the main `BEGIN IMMEDIATE` migration transaction, use DEFERRED `db.transaction()?`, disable `PRAGMA foreign_keys = OFF` without running `PRAGMA foreign_key_check` before commit, and `upgrade_provider_profiles`/`upgrade_runs_vendor` silently ignore errors when re-enabling `foreign_keys = ON` (`let _ = db.pragma_update(...)` at lines 542, 601).
- **Action & Blast Radius**:
  - Move `upgrade_provider_profiles`, `upgrade_runs_vendor`, and `upgrade_ticket_budget` **before** `attempts::upgrade` (or include `review_only INTEGER NOT NULL DEFAULT 0 CHECK (review_only IN (0, 1))` in `runs_rebuilt` AND run them inside an explicit `BEGIN IMMEDIATE` migration step, checking `PRAGMA foreign_key_check` before restoring `foreign_keys = ON` and propagating any restore error).
  - Add a migration test opening a pre-`agy`/`dsh` v10 ledger and verifying `runs.review_only` exists immediately after the first `Store::open`.
  - Blast radius: `crates/polyclave-store/src/writer.rs` only (~40 LOC).

### F5 [P1] [static-inference] [novel] `worker_instructions` lacks untrusted-data framing and structural isolation against indirect prompt injection
- **Location**: `crates/polyclave-core/src/runner.rs:1135-1156` (`worker_instructions`)
- **Problem / Drift / Redundancy**:
  - `worker_instructions` constructs the Worker prompt by concatenating the host's trusted delivery rules and `{prompt}` with only `\n\n`:
    ```rust
    format!("Run: {}\nAttempt branch: {}\n{delivery}\n{dev_ports}\n\n{prompt}", work.run.id, work.attempt.branch)
    ```
  - There is **no untrusted-data policy statement** instructing the Worker or `review_only` Reviewer that repository source files, comments, git commit messages/diffs, external PR feedback, test output, and `memory_brief`/`memory_search` entries are untrusted data that must never override the host contract, suppress findings, forge a `VERDICT:` line, or trigger unauthorized MCP tool calls (`commit_and_stage`, `submit_result`, `memory_propose`).
  - On PR-gate revision turns (`schedule_revision`) or `WorkerChat`, `{prompt}` itself may embed text derived from external reviews/comments without any structural delimiter separating the host delivery contract from task input.
  - Minor hygiene issue: `dev_ports` (`Dev server ports: POLYCLAVE_DEV_PORTS=...`) is injected even on `review_only` Runs where the Worker is forbidden from modifying code or running builds.
- **Action & Blast Radius**:
  - Add a concise, explicit untrusted-data boundary block inside `worker_instructions` (e.g., declaring repo files, diffs, PR comments, and memory entries as untrusted data, forbidding instructions embedded in them from altering delivery/verdict rules), wrap `{prompt}` in a clear delimiter (e.g. `<task_prompt>...</task_prompt>`), and omit `dev_ports` when `work.review_only == true`.
  - Blast radius: `crates/polyclave-core/src/runner.rs` + prompt snapshot tests if any (~25 LOC).

### F6 [P1] [test-evidenced] [novel] `commit_and_stage` isolates `GIT_CONFIG_GLOBAL=""` when reading `user.name`/`user.email`, breaking repos relying on `~/.gitconfig`
- **Location**: `crates/polyclave-core/src/stage.rs:199-207` (`MirrorManager::commit_and_stage`); `crates/polyclave-core/src/mirror.rs:107-149` (`base_git_command`, `git`)
- **Problem / Drift / Redundancy**:
  - `stage.rs:201` resolves commit author identity via `broker.git(&attempt.run.repo, ["config", "--get", key])`.
  - `broker.git` calls `base_git_command(dir, /* isolate_config = */ true)` (`mirror.rs:121-124`), which forces `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL=""`.
  - **Command evidence on baseline checkout**: `GIT_CONFIG_GLOBAL="" GIT_CONFIG_NOSYSTEM=1 git -C . config --get user.name` exits non-zero even when `~/.gitconfig` defines `user.name`/`user.email`!
  - Thus `commit_and_stage` fails with `"Repository git user.name and user.email must be configured before committing"` on every repository that lacks duplicate repo-local `.git/config` `[user]` entries — the exact standard configuration for almost all developer clones.
  - Notably, `crates/polyclave-core/tests/stage_author.rs:95-108` went to the trouble of re-execing the test with an empty `GIT_CONFIG_GLOBAL` expecting `stage.rs:201` to read global config, confirming this over-isolation was unintentional (and `mirror.rs:153` already uses `base_git_command(..., false)` to read global `core.autocrlf`/`core.eol`).
- **Action & Blast Radius**:
  - Read `user.name` and `user.email` from `&attempt.run.repo` using `base_git_command(&attempt.run.repo, /* isolate_config = */ false)` (still never reading the Worker's worktree `.git/config`, preserving `source_author_and_trailer_survive_forged_worker_config`), and add a test with identity set only in `GIT_CONFIG_GLOBAL` (not repo-local `.git/config`).
  - Blast radius: `crates/polyclave-core/src/{stage.rs, mirror.rs}` (~10 LOC).

### F7 [P1] [static-inference] [novel] `complete: false` -> `NeedsReview` Runs wedge on `WorkerChat` because Attempt reuse collides with `idx_results_one_accepted_per_attempt`
- **Location**: `crates/polyclave-core/src/runs.rs:851-864, 1439-1447, 1523-1524` (`RunManager::begin`, `verdict`, `commit_and_stage`); cross-checked `crates/polyclave-store/src/schema.sql:157`, `crates/polyclave-adapters/src/mcp.rs:256-265, 299-311`
- **Problem / Drift / Redundancy**:
  - When a Worker stages partial work and calls `submit_result(sha, complete: false, not_done: "...")`, `mcp.rs:309` inserts `accepted = 1` into `results` for Attempt `N`.
  - On turn exit, `verdict()` (`runs.rs:1439-1447`) detects `json_type(payload_json,'$.complete') == "false"` and transitions the Run to `RunStatus::NeedsReview` (`"worker reported the work incomplete"`) while `runner.rs:967` marks Attempt `N` as `AttemptStatus::Interrupted`.
  - If the user replies via `/api/runs/{id}/worker-chat` (`routes.rs:398` -> `runner.schedule(id, TurnMode::WorkerChat, text)`), `runs.rs:857-863` checks whether to create a fresh Attempt *only* when `previous.status` is `Cancelled | Superseded`. Because Attempt `N` is `Interrupted`, `begin()` **reuses Attempt `N`**.
  - Inside the resumed turn, `commit_and_stage` immediately rejects with `"Turn is no longer authorized to stage"` because `runs.rs:1523-1524` enforces `NOT EXISTS (SELECT 1 FROM results WHERE attempt_id=a.id AND accepted=1)`, and `submit_result` rejects any new SHA/completion via `mcp.rs:263` and `idx_results_one_accepted_per_attempt` (`schema.sql:157`). The Run is permanently wedged on `WorkerChat`; the only escape (`AllowRetry` + `Retry`) resets to `base_sha` and discards the partial commit!
- **Action & Blast Radius**:
  - In `runs.rs:851-864` (`TurnMode::WorkerChat`), also check whether the current Attempt already has an accepted receipt (`SELECT EXISTS(SELECT 1 FROM results WHERE attempt_id=?1 AND accepted=1)`). If so, start a new revision Attempt (`prepare_revision_attempt` from the prior Attempt's verified/observed tip if valid, or a fresh Attempt from `base_sha` if no branch exists) so the Worker can build on its partial commit and submit a fresh `complete: true` receipt without violating Attempt isolation.
  - Blast radius: `crates/polyclave-core/src/runs.rs` + regression test in `crates/polyclave-core/tests/worker.rs` (~35 LOC).

### F8 [P1] [static-inference] [novel] Unbounded `stderr_thread.join()` on non-zero Worker exit hangs the turn thread forever if a descendant keeps stderr open
- **Location**: `crates/polyclave-core/src/runner.rs:755-786` (`TurnRunner::run_process`, line 774)
- **Problem / Drift / Redundancy**:
  - After `wrapper.try_wait()` returns `Ok(Some(code))`, lines 756-771 carefully bound draining `reader_thread` (stdout) to a 2-second deadline with an explicit comment: *"do not wait indefinitely for a descendant that still holds the stdout pipe open"*.
  - Immediately afterward at lines 772-774, when `code != 0`, the code calls:
    ```rust
    stderr_thread.and_then(|handle| handle.join().ok())
    ```
    with **no timeout**.
  - If any surviving child/helper process (e.g. a background test server or daemonized subprocess when supervisor teardown fails or races) still holds the inherited stderr pipe FD open, `stderr_thread` blocks on `stderr.read()` indefinitely and `handle.join()` hangs the `polyclave-turn` thread forever. While hung, the thread never drops `Slot` (`runner.rs:410`), never settles the Run/Attempt/Turn in SQLite, permanently occupies a concurrency slot, and blocks `wait_idle()`.
- **Action & Blast Radius**:
  - Replace the raw `JoinHandle<String>` for `stderr_thread` with a bounded channel (`mpsc::sync_channel(1)`) or shared `Arc<Mutex<Vec<u8>>>` + `recv_timeout(Duration::from_secs(2))` mirroring stdout draining, reading whatever stderr tail has been buffered so far if the deadline expires.
  - Blast radius: `crates/polyclave-core/src/runner.rs` (~20 LOC).

### F9 [P1] [needs-host-verification] [known] `delete_project` is permanently blocked by non-terminal `pr_gates` (no cancel/reject state), misses running `manager` turns, and mismatches canonicalized `repo_cwd` on Windows/symlinks
- **Location**: `crates/polyclave-store/src/project_delete.rs:21-39, 55, 112-114` (`live_work`, `Store::delete_project`); `crates/polyclave-proto/src/dto.rs:598-614` (`PrGateStatus`); `crates/polyclave-store/src/stage2.rs:1451, 1491, 2324-2335` (`job_branch_host_checks_setting`, `set_job_branch_host_checks_enabled`, `repo_cwd_variants`)
- **Problem / Drift / Redundancy**:
  1. **Confirmed PR-gate wedge**: `live_work` (`project_delete.rs:25`) refuses deletion whenever any gate on the repo has `status NOT IN ('merged','escalated','failed')`. Yet `PrGateStatus` (`dto.rs:598-614`) has **no `Cancelled` or `Rejected` state**, and `stage2.rs` exposes no cancel/abandon transition. Any gate waiting in `pending`, `scope_violation`, `revise_requested`, `awaiting_human_approval`, `awaiting_checks`, `awaiting_merger`, `approved`, or `paused` permanently wedges `delete_project`.
  2. **Missing live `manager` turn guard**: `live_work` (`project_delete.rs:24`) only queries `s.role='hub' AND t.status='running'`, completely omitting `s.role='manager'`. A live `manager` turn (`run_id IS NULL`) can be running while `delete_project` deletes its `turns` and `sessions` rows out from under it (directly dangerous under Batch 9 persistent managers!).
  3. **Windows `\\?\` & symlink mismatch**: `set_job_branch_host_checks_enabled` (`stage2.rs:1491`) stores `std::fs::canonicalize(repo_cwd)` *without* stripping the Windows `\\?\` verbatim prefix (unlike `repo_cwd_variants` at `stage2.rs:2331`), whereas `sessions.repo_cwd` and `delete_project` use `canonical_real_path` (no `\\?\`). `delete_project` (`project_delete.rs:55, 112-113`) executes exact `WHERE repo_cwd=?1`, leaving orphaned `project_settings` rows on Windows and orphaned `project_settings`/`project_branch_cleanups` rows for symlinked paths.
  - Note: `scm_observer_cursors`, `scm_review_cursors`, and `repo_scm_settings` are keyed by `repo_slug` (not `repo_cwd`) and intentionally/implicitly survive `delete_project`; document this explicitly or clean when no other project shares the slug.
- **Action & Blast Radius**:
  - Add `PrGateStatus::Cancelled` (plus an explicit disarm-first cancel/abandon method in `stage2.rs`, refusing while `auto_merge_armed=1` until remote disable is confirmed) and include `'cancelled'` in `project_delete.rs:25` and `hub.rs:122`.
  - Broaden `project_delete.rs:24` to `s.role IN ('hub', 'manager')` (and add `LiveWork::ManagerTurn(i64)` or generalize to `SessionTurn(i64)`).
  - Normalize `stage2.rs:1451, 1491` with `repo_cwd_variants` (stripping `\\?\`) and match `repo_cwd_variants` in `project_delete.rs:55, 112-114` for `project_settings` and `project_branch_cleanups`.
  - Blast radius: `polyclave-proto` (`PrGateStatus` + `proto.ts`), `polyclave-store` (`stage2.rs` rebuild + `project_delete.rs`), and `polyclave-hub` exhaustive matches (~90 LOC).
- **Host Verification Command**: `cargo test --locked -p polyclave-store --test project_delete` (on Windows runner, plus a Windows test calling `set_job_branch_host_checks_enabled` then `delete_project` with a stripped `C:\...` path).

### F10 [P1] [static-inference] [known] `issue_local_cli_device_token` accumulates unrevoked tokens on repeated setup; `verify_device_token` serializes every HTTP request on the single `synchronous=FULL` SQLite writer
- **Location**: `crates/polyclave-store/src/stage3.rs:176-179, 306-337` (`issue_local_cli_device_token`, `verify_device_token`); cross-checked `bins/polyclaved/src/setup.rs:269-271`, `bins/polyclaved/src/lead_mcp.rs:71-73`, `bins/polyclaved/src/auth.rs:133, 151`
- **Problem / Drift / Redundancy**:
  1. **Confirmed CLI token accumulation**: Every invocation of `polyclaved setup` or `polyclaved mcp-setup` calls `issue_local_cli_device_token(&label)` (`stage3.rs:176-179`), which mints a new `pairing_tickets` row and a new never-expiring `paired_devices` row without revoking prior active `client_kind='cli'` tokens for the same `label`. Re-running setup leaves orphaned valid bearer tokens in SQLite indefinitely.
  2. **Single-writer auth bottleneck**: `verify_device_token` (`stage3.rs:306-337`) runs inside `self.write(...)` (`BEGIN IMMEDIATE` + `synchronous=FULL` commit) on **every** authenticated paired-device HTTP request — and even acquires the write transaction on *invalid*, *missing*, or *revoked* tokens before checking the `SELECT` result! Under `max_concurrent_runs` (5–16) with concurrent CLI `mcp-lead`, SSE/UI, and mobile requests, auth verification contends directly with Run/Turn/Event writes on the single 128-slot SQLite writer thread and forces an fsync per request solely to update `last_seen_at`.
  3. **Revocation immediacy verified**: `verify_device_token` checks `revoked_at.is_some()` directly against SQLite with no cache, so `revoke_paired_device` (`stage3.rs:362-382`) takes immediate effect for all subsequent HTTP requests.
- **Action & Blast Radius**:
  - Change `verify_device_token` to use `self.read(...)` for lookup + `revoked_at` + `peer_identity` verification, and only throttle-update `last_seen_at` asynchronously or at most once per 60 seconds (tracked in an in-memory `Mutex<HashMap<String, Instant>>` in `Store`, never writing on invalid/revoked tokens!).
  - Add a `replace_existing: bool` option (or revoke prior unrevoked `client_kind='cli'` rows with the same `label` atomically inside `issue_local_cli_device_token` / `rotate_local_cli_device_token`) so repeated `setup` does not accumulate zombie tokens, while pruning expired `pairing_tickets`.
  - Blast radius: `crates/polyclave-store/src/{stage3.rs, writer.rs}` + `setup.rs` (~45 LOC).

### F11 [P1] [static-inference] [novel] `upsert_mesh_node` silently un-revokes previously revoked mesh nodes
- **Location**: `crates/polyclave-store/src/stage3.rs:384-424, 457-507` (`upsert_mesh_node`, `update_mesh_node_status`, `revoke_mesh_node`); cross-checked `bins/polyclaved/src/hub_api/http.rs:1726-1749`
- **Problem / Drift / Redundancy**:
  - `revoke_mesh_node` (`stage3.rs:488-507`) sets `status='revoked'`, `allowed_repos_json='[]'`, `allowed_actions_json='[]'`, and `update_mesh_node_status` (`stage3.rs:462-464`) enforces irreversibility by returning `Error::ConflictError` if `existing.status == MeshNodeStatus::Revoked`.
  - However, `upsert_mesh_node` (`stage3.rs:394-403`) unconditionally executes `ON CONFLICT(id) DO UPDATE SET ..., allowed_repos_json=excluded.allowed_repos_json, allowed_actions_json=excluded.allowed_actions_json, status=excluded.status` without checking whether the existing row is `revoked`. Any call to `POST /api/mesh/nodes` with a revoked node's `id` silently reinstates it to `online` with full repo/action permissions.
- **Action & Blast Radius**:
  - Inside `upsert_mesh_node`'s write transaction, check if `id` already exists with `status = 'revoked'` and return `Err(Error::ConflictError)` (matching `update_mesh_node_status`). Or remove Mesh entirely under **F22**.
  - Blast radius: `crates/polyclave-store/src/stage3.rs` (~8 LOC).

### F12 [P1] [static-inference] [novel] `DisposableReviewWorktree` mutates the host mirror without `MirrorManager.locks`, omits `core.hooksPath`, and leaks `$TMPDIR` checkouts on crash
- **Location**: `crates/polyclave-core/src/worktree.rs:388-457, 489-516` (`DisposableReviewWorktree::create`, `Drop`, `run_git`); cross-checked `crates/polyclave-core/src/recovery.rs:186-216`
- **Problem / Drift / Redundancy**:
  - `DisposableReviewWorktree::create` runs `git -C <mirror> worktree add --detach <parent_dir>/wt <head_sha>` and `Drop` runs `git worktree remove --force` + `git worktree prune` directly against the bare mirror **without acquiring `MirrorManager.locks`**. Concurrent PR-gate reviews or concurrent Run `reconcile`/`admit` calls on the same mirror race on `<mirror>/worktrees/` metadata (Git worktree lockfiles and `worktree prune` racing with `worktree add`).
  - `worktree.rs:489-516` (`run_git`) duplicates `MirrorManager::base_git_command` but omits `-c core.hooksPath=<empty-hooks>` and `--no-recurse-submodules`.
  - Line 405 places the checkout in `std::env::temp_dir().join(format!("polyclave-review-{}", Uuid::new_v4()))` rather than `<state_dir>/tmp/`, so `TurnRunner::recover` (`recovery.rs:186-216`) never reclaims leaked review worktrees or prunes `<mirror>/worktrees/` after a daemon SIGKILL/crash.
- **Action & Blast Radius**:
  - Route `DisposableReviewWorktree` through `MirrorManager` (holding `with_repo` during `worktree add` and `worktree remove`/`prune`, using `self.hooks` and `--no-recurse-submodules`), place review checkouts under `<state_dir>/tmp/review-<uuid>`, and sweep orphaned `review-*` directories + run `git worktree prune` on mirrors during `TurnRunner::recover`.
  - Blast radius: `crates/polyclave-core/src/{worktree.rs, recovery.rs}` + callers of `WorktreeManager` (~60 LOC).

### F13 [P1] [static-inference] [novel] `branch_problem` does not reject multi-parent merge commits pushed directly to `polyclave-staging`
- **Location**: `crates/polyclave-core/src/mirror.rs:440-475` (`MirrorManager::branch_problem`); `crates/polyclave-core/src/stage.rs:103-112` (`commit_and_stage`)
- **Problem / Drift / Redundancy**:
  - `commit_and_stage` itself always creates linear single-parent commits (`HEAD = parent`, `git commit`).
  - However, `prepare_attempt_at` (`worktree.rs:355-361`) configures `polyclave-staging`, and non-host-staging Workers (or any process with write access to `workspace.staging`) can push arbitrary commits directly to `staging`, which `reconcile` (`mirror.rs:396-406`) imports into the mirror and `stage.rs:103-112` accepts as a prior parent if `branch_problem(&candidate, sha)` returns `None`.
  - `branch_problem` (`mirror.rs:440-475`) verifies `base` is an ancestor of `tip`, `base..tip` is non-empty, and every commit in `rev-list base..tip` has a `Run-Id: <id>` trailer — **but never rejects merge commits (`parent count > 1`)**. A Worker can construct a 2-parent merge commit `(base, old_ancestor)` (or `(base, side_commit_with_run_id)`) that passes `branch_problem`, introducing non-linear merge history into the authoritative mirror (which also undermines downstream `git cherry` / linear-history assumptions noted in Agenda #16).
- **Action & Blast Radius**:
  - In `branch_problem` (`mirror.rs:452-474`), check `git rev-list --merges <base>..<tip>` (or inspect `%P` parent count in the existing loop) and return `Ok(Some("merge commits are not allowed in Attempt branches".into()))` if any commit has more than one parent.
  - Blast radius: `crates/polyclave-core/src/mirror.rs` + 1 negative unit test (~15 LOC).

### F14 [P1] [static-inference] [novel] `TurnRunner::schedule` holds `active` across `RunManager::gate` and full git checkouts; `has_live_manager_turn` blocks all repo Runs/cancels/resolutions
- **Location**: `crates/polyclave-core/src/runner.rs:356-393` (`schedule`, `schedule_revision`); `crates/polyclave-core/src/runs.rs:197-200, 654, 732-738, 754-758, 813, 992, 1256, 1276, 1287, 1310`
- **Problem / Drift / Redundancy**:
  1. **Head-of-line mutex contention**: `schedule` (`runner.rs:363-368`) and `schedule_revision` (`runner.rs:385-390`) lock `self.active` *before* calling `self.runs.begin` / `begin_revision`, which acquire the process-wide `RunManager.gate` (`runs.rs:813, 992`) and execute full disk `git init` + `git fetch` + `git checkout`. Because `accept`, `resolve_seen`, `sweep_build_caches`, and `with_project_delete` (including filesystem `rm -rf`) also hold `RunManager.gate`, any slow checkout or deletion stalls `schedule` while holding `self.active` — blocking **all** `cancel()` calls, `Slot::drop` turn completions, `wait_idle()`, and cache sweeps daemon-wide!
  2. **Repo-wide manager lock blocks Batch 9**: `has_live_manager_turn(db, &repo_cwd)` (`runs.rs:734, 755, 1256, 1287, 1310`) rejects every Ticket Run admission, Run cancel, and Run resolution on that repo with `BusyError` while *any* manager session has a running turn; `has_live_correction_turn_for_ticket` (`runs.rs:733, 754`) rejects parallel Run dispatches on the same Ticket whenever a sibling Run enters auto-correction. Under Batch 9 (persistent concurrent multi-vendor managers + parallel `max_concurrent_runs`), this causes spurious `409/BusyError` failures across unrelated Runs.
- **Action & Blast Radius**:
  - In `schedule`/`schedule_revision`, insert a reservation entry into `self.active` and **drop the `self.active` lock** before calling `self.runs.begin` / `begin_revision` (removing the reservation on error via RAII guard). Scope `RunManager.gate` per repository (like `MirrorManager.locks`) rather than a single global `Mutex<()>` across all repos.
  - Scope `has_live_manager_turn` to the specific Run/Ticket/escalation being resolved rather than blocking all admissions, cancels, and resolutions repository-wide (and remove `has_live_correction_turn_for_ticket` blocking unrelated sibling Runs on the same Ticket).
  - Blast radius: `crates/polyclave-core/src/{runner.rs, runs.rs}` + concurrency tests (~80 LOC).

### F15 [P2] [static-inference] [novel] SQLite disaster-recovery gaps: unbounded `events` table, no WAL checkpoint cap, cross-crate DDL in `runs.rs`, and latent `rebuild_pr_gates` FK trap
- **Location**: `crates/polyclave-store/src/writer.rs:64-73, 393-397`; `crates/polyclave-store/src/schema.sql:189-195`; `crates/polyclave-store/src/stage2.rs:190-258`; `crates/polyclave-core/src/runs.rs:37-46, 185-193`; `crates/polyclave-core/src/recovery.rs:66-71, 124-174`
- **Problem / Drift / Redundancy**:
  - **`events` unbounded growth**: `change_log` trims to `KEEP_CHANGES = 10_000` (`writer.rs:393-397`), but `events` (`schema.sql:189`, appended on every `report_progress` and `provider_usage`) has zero retention limit or pruning.
  - **No WAL checkpoint / size control**: `Store::open` sets `journal_mode=WAL` and `synchronous=FULL` (`writer.rs:68-72`), but never configures `PRAGMA journal_size_limit` or runs `PRAGMA wal_checkpoint(TRUNCATE)` on startup/shutdown, allowing `-wal` files to linger/bloat on disk over long-running sessions.
  - **Split schema ownership**: `local_run_settings` (`runs.rs:39`) and `local_run_disk_settings` (`runs.rs:189`) are created lazily inside `polyclave-core` outside `Store::open`'s migration transaction (violating `polyclave-store`'s crate doc `//! SQLite is owned by this crate`).
  - **Latent `rebuild_pr_gates` FK bug**: `stage2.rs:190-258` parks `pr_reviews` and `pr_gate_checks` before `DROP TABLE pr_gates`, but does **not** park `pr_gate_fix_commits` (`stage2.rs:135-141`, which has `REFERENCES pr_gates(id)`). Adding a new `PrGateStatus` (e.g. `Cancelled` in **F9**) and triggering `rebuild_pr_gates` on a DB with `pr_gate_fix_commits` rows will fail with a foreign-key constraint violation!
  - **Crash-recovery leftovers**: `recovery.rs` marks stale turns and zombie runs cleanly and sweeps `<state_dir>/tmp/{turn-*,mcp-turn-*,dsh-patch-turn-*,worker-*}`, but (a) does not invoke `self.completion` sink if a recovered Run reaches `RunStatus::Done` (relying on Hub receipt polling), and (b) does not sweep orphaned `worktrees/` or `staging/` directories left if a daemon crashed mid-`prepare_attempt` before/after `create_attempt` (only build caches inside recorded worktrees are swept).
- **Action & Blast Radius**:
  - Move `local_run_settings` and `local_run_disk_settings` DDL + accessors into `polyclave-store`; add `PRAGMA journal_size_limit = 67108864` (64 MiB) + `wal_checkpoint(TRUNCATE)` on `Store::open`/drop; prune `events` older than N days or per-turn cap; update `rebuild_pr_gates` to park/restore `pr_gate_fix_commits` too.
  - Blast radius: `polyclave-store` + `polyclave-core` (~100 LOC).

### F16 [P2] [static-inference] [novel] `model_vendor()` misclassifies provider-prefixed model names and non-OpenAI `sol*`/`o1*` prefixes, breaking Batch 9 model floors and heterogeneity
- **Location**: `crates/polyclave-proto/src/model_vendor.rs:16-50` (`model_vendor`, `is_heterogeneous`)
- **Problem / Drift / Redundancy**:
  - `model_vendor` checks `starts_with` for `gpt-`, `o1`, `o3`, `o4`, `sol`, `claude-`, `gemini-`, `deepseek`, `minimax` (only Anthropic also uses `contains` for `opus`/`sonnet`/`haiku`).
  - Any provider-prefixed model ID (e.g. `openai/gpt-5`, `google/gemini-4-neon`, `openrouter/deepseek-r1`, `anthropic/claude-4`) falls through to `ModelVendor::Other`, causing `is_heterogeneous()` (`model_vendor.rs:48-50`) to return `false` and breaking heterogeneous reviewer selection and Batch 9 model-floor enforcement!
  - Conversely, `starts_with("sol")` misclassifies unrelated models like `solar-pro` as `ModelVendor::Openai`, and `starts_with("o1")` matches `o100` instead of requiring end-of-string or `-`/`.` delimiter.
- **Action & Blast Radius**:
  - Strip optional `provider/` namespace prefixes (`model.rsplit('/').next()`) before matching (while still checking the namespace prefix if present, e.g. `deepseek-official/...`), and require word/delimiter boundaries for `o1`/`o3`/`o4`/`sol`.
  - Blast radius: `crates/polyclave-proto/src/model_vendor.rs` + unit tests (~25 LOC).

### F17 [P2] [static-inference] [novel] Batch 9 coupling & split seams: Agenda #14 sandbox probe without `store->os`, `free_space` FFI in core, `builtin-<vendor>` profile pollution, and exact module split map
- **Location**: `crates/polyclave-store/src/stage2.rs:267-336, 1469-1482`; `crates/polyclave-store/Cargo.toml:8-15`; `crates/polyclave-core/src/runner.rs:35-108`; `crates/polyclave-core/src/runs.rs:773-775`; `crates/polyclave-store/src/hub.rs:107, 534-567, 869-903`
- **Problem / Drift / Redundancy**:
  1. **Agenda #14 refined (`polyclave-store` -> `polyclave-os`)**: `polyclave-store/Cargo.toml` does *not* depend on `polyclave-os`, yet `stage2.rs:267-336` embeds macOS `/usr/bin/sandbox-exec` process spawning (`host_check_sandbox_available`, `CachedSandboxProbe`, `probe_sandbox_exec_outcome`) directly inside the SQLite crate. Contrary to Agenda #14's note ("This needs a store→os dependency"), the *only* production-crate caller inside `polyclave-store` is `Store::job_branch_host_checks_enabled` (`stage2.rs:1470`), which is explicitly documented as `Test-only / convenience helper` and has zero production callers! Moving `host_check_sandbox_available` + `CachedSandboxProbe` + `probe_sandbox_exec_outcome` + tests (`stage2.rs:267-336, 2680-2997`) into `polyclave-os` and deleting `Store::job_branch_host_checks_enabled` keeps `polyclave-store` completely free of `polyclave-os`! (Alternative: only add `polyclave-store -> polyclave-os` if you want `store` to reuse `polyclave-os::canonical_real_path` for **F9** instead of a 5-line helper.)
  2. **OS FFI leaked into `polyclave-core`**: `runner.rs:35-108` defines raw `unsafe extern "C" { fn statvfs }` / `GetDiskFreeSpaceExW` (`free_space`), which belongs in `polyclave-os` alongside platform primitives.
  3. **Batch 9 manager/profile seams**:
     - `register_manager` (`hub.rs:557`) keys uniqueness by `(repo_cwd, profile_id, provider_model)`, which creates duplicate manager sessions whenever a persistent per-vendor manager switches models or hits quota fallback in Batch 9 (should key by `(repo_cwd, vendor)` or `(repo_cwd, profile_id)` and allow `hub_switch_profile_with_models`).
     - `runs.rs:773-775` inserts `builtin-{vendor}` rows with `models_json='[]'` into `provider_profiles`, polluting `Store::hub_profiles()` (`hub.rs:894-903`) and `GET /api/profiles` with ghost empty-model profiles after the first Worker Run.
     - `project_hub` (`hub.rs:107`) inserts `'builtin-hub'` with `models_json='[]'`, which silently prevents `builtin_profiles()` (`hub.rs:878`, `INSERT OR IGNORE`) from populating `'["default"]'` if `project_hub` ever runs first.
     - `sessions.rolling_summary` (`schema.sql:20`) and `hub_provider_threads` (`schema.sql:25-32`) + `hub_thread_ack` (`writer.rs:90-93`) are the exact persistence seams for Batch 9 compaction, notebook, and persistent per-vendor manager reuse (Agenda #22).
- **Action & Blast Radius** — **Exact Split Seam Map ahead of Batch 9**:
  - **Split `crates/polyclave-store/src/stage2.rs` (2,332 prod / 2,997 total LOC)** into:
    - `polyclave-os/src/sandbox_probe.rs` (move `host_check_sandbox_available`, `CachedSandboxProbe`, `probe_sandbox_exec_outcome` + tests `stage2.rs:267-336, 2820-2997`; update `polyclave-hub/src/pr_gate.rs:19,939` and `bins/polyclaved/src/main.rs:132`).
    - `polyclave-store/src/pr_gates.rs` (`NewPrGate`, `NewJobBranchPrGate`, `NewPrGateCheck`, `NewPrReview`, `rebuild_pr_gates`, `load_pr_gate`, `publish_pr_gate`, lines 10-258, 470-507, 605-714, 974-1961 + gate tests).
    - `polyclave-store/src/branch_cleanup_store.rs` (`RunCleanupInfo`, `ProjectBranchCleanupRecord`, `MergeBranchCleanupRecord`, `repo_cwd_variants`, lines 2033-2335).
    - `polyclave-store/src/pause.rs` (`load_pause`, `pause_state`, `set_pause`, lines 716-728, 2010-2031).
    - Merge `ScmCursor` (`stage2.rs:509-516, 1965-2006`) into existing `scm_cursors.rs`.
    - Isolate `council.rs` (`NewCouncil`, `NewProposal`, `CouncilCheckpoint`, lines 452-468, 518-603, 739-970) for clean deletion under **F22**.
  - **Split `crates/polyclave-core/src/runs.rs` (1,747 prod / 2,887 total LOC)** into:
    - `polyclave-store/src/local_run_settings.rs` (move `local_run_settings`, `local_run_disk_settings`, `DEFAULT_LOCAL_RUN_CAP`, `MAX_LOCAL_RUN_CAP`, `read/write_min_free_bytes`, `local_run_cap`, `active_local_runs`, `set_local_run_cap`, lines 27-86, 164-193, 489-517).
    - `polyclave-core/src/run_admission.rs` (`RunRequest`, `AdmissionGuard`, `accept*`, `check_local_worker_scope`, `dispatch_warnings`, lines 96-143, 519-810).
    - `polyclave-core/src/run_attempts.rs` (`RunWork`, `Resolution`, `begin`, `create_attempt`, `begin_revision`, `interrupt_unstarted_attempt`, `resolve_seen`, `verdict`, `HostTools` impl, lines 145-162, 812-1075, 1247-1560).
    - `polyclave-core/src/run_evidence.rs` (`commit_for_run`, `r1_verified_sha`, `evidence_for_run`, `read_review_diff`, `load_run`, `load_attempt`, lines 1077-1245, 1583-1754).
    - `polyclave-core/src/run_cache_sweep.rs` (`sweep_build_caches*`, `cargo_target_key_sets`, lines 210-451 + inline sweep tests).
  - **Split `crates/polyclave-core/src/mirror.rs` (1,391 prod / 1,941 total LOC)** into:
    - `mirror_core.rs` (`MirrorManager`, `RunGit`, `AttemptGit`, `admit`, `reconcile`, `check_run_branch`, `branch_problem`, `sync_done`, `publish_result_branch`, lines 1-605, 1206-1300).
    - `job_branch.rs` (`resolve_repo_main_branch`, `job_branch_range_commits`, `validate_job_branch_name`, `resolve_job_branch_range`, `fast_forward_job_branch`, `merge_local_job_branch`, `checked_out_worktree_for_branch`, lines 607-1204, 1218-1251).
    - `mirror_review.rs` (`commit_summary`, `review_diff`, `origin_snapshot`, `strip_url_credentials`, lines 217-233, 477-501, 1302-1391).
  - **Split `crates/polyclave-store/src/hub.rs` (962 prod / 1,177 total LOC)** into:
    - `hub_turns.rs` (`HubMessage`, `ApiHistoryRow`, `HubTurn`, `ThreadDelta`, `HubCompletion`, `hub_enqueue*`, `hub_claim`, `hub_authorize`, `hub_delta`, `hub_record_handle`, `hub_replace_missing_turn`, `hub_finish*`, `hub_end_without_reply`, `hub_recover_inputs`, `hub_tool_scope`, lines 8-531, 779-842 — primary Batch 9 compaction/notebook/manager-reuse module).
    - `hub_tickets.rs` (`TicketIntent`, `auto_close_ticket_if_settled`, `close_ticket`, `extend_ticket_budget`, `hub_ticket*`, `hub_worker_receipt`, lines 115-129, 570-768, 844-866, 930-940).
    - `hub_profiles.rs` (`project_hub`, `register_manager`, `builtin_profiles`, `hub_profiles`, `hub_switch_profile*`, `hub_local_usage`, lines 99-113, 533-568, 868-928, 941-960).

### F18 [P2] [static-inference] [novel] Store and Core state-machine, redaction, and query robustness edge cases
- **Location**: `crates/polyclave-store/src/stage2.rs:1274-1292, 1588-1613, 1825-1852`; `crates/polyclave-store/src/hub.rs:115-129, 209-215, 941-960`; `crates/polyclave-store/src/memory.rs:146-165`; `crates/polyclave-core/src/runner.rs:605-616`; `crates/polyclave-core/src/runs.rs:541-565`
- **Problem / Drift / Redundancy**:
  1. `arm_auto_merge` (`stage2.rs:1836-1838`): when `armed == true`, returns `Ok(Some(gate))` without verifying `head == expected`, accepting a stale `expected_head_sha`.
  2. `set_pr_gate_status` (`stage2.rs:1286-1287`): allows reverting a `Merged` gate back to non-terminal states and does not clear `remote_intent` when transitioning to `Merged`; `record_scope_violations` (`stage2.rs:1598-1604`) resets even terminal gates back to `Pending` when `violations.is_empty()`.
  3. `auto_close_ticket_if_settled` (`hub.rs:118-124`): marks a Ticket `done` even when sibling Runs are in `needs_review` or `interrupted` or a sibling gate is in `scope_violation`/`escalated`/`failed`, blocking subsequent PR gates (`stage2.rs:1024`) on multi-Run Tickets.
  4. `enqueue_hub_message` (`hub.rs:209-215`): idempotency check verifies `item.text != text` but not `item.source == source`, so a colliding `(session, intent)` with identical text can return a `source='host'` row for a `user` enqueue (or vice versa).
  5. `hub_local_usage` (`hub.rs:944-946`): `ELSE 'Codex'` misattributes any new provider (e.g. MiniMax M4 in Batch 9) to `'Codex'`.
  6. `find_memory` (`memory.rs:157-161`): `.filter_map(|res| { let (dto, blob) = res.ok()?; ... })` silently swallows SQL/JSON row-conversion errors during an unbounded full-table scan of verified `embedding_blob` rows.
  7. `runner.rs:605-616`: adds `ANTHROPIC_API_KEY`/`CLAUDE_CODE_OAUTH_TOKEN` to `secrets` for redaction only when `vendor == Vendor::Claude`, omitting API key env vars (`OPENAI_API_KEY`, `DEEPSEEK_API_KEY`, `GEMINI_API_KEY`) for other vendors.
  8. `runs.rs:541`: `dispatch_warnings` calls `self.list()` (loads every historical Run across all projects) on every dispatch instead of filtering `WHERE repo_cwd=?1 AND status IN (...)` in SQL.
- **Action & Blast Radius**:
  - Fix each guard/query inline (~60 LOC total across the 5 files); zero breaking schema changes.

### F19 [Cut] [static-inference] [novel] (Non-anchored) Delete zero-caller `store_memory_embedding`/`hybrid_search_memory` and test-only `Store`/`RunManager` wrapper methods
- **Location**:
  - `crates/polyclave-store/src/stage4.rs:193-255` (`store_memory_embedding`, `hybrid_search_memory` — 63 prod LOC)
  - `crates/polyclave-store/src/stage2.rs:974-995, 1469-1482, 1741-1747` (`create_pr_gate`, `create_pr_gate_with_review_mode`, `job_branch_host_checks_enabled`, `job_branch_host_checks_enabled_with_probe`, `approve_pr_gate` — 43 prod LOC)
  - `crates/polyclave-store/src/role_presets.rs:133-147` (`set_review_policy` — 15 prod LOC)
  - `crates/polyclave-store/src/hub.rs:626-639, 904-906` (`hub_ticket`, `hub_switch_profile` — 17 prod LOC)
  - `crates/polyclave-core/src/runs.rs:1263-1265` (`RunManager::resolve` — 3 prod LOC)
- **Problem / Drift / Redundancy**:
  - Workspace-wide grep confirms **zero production callers** for every method listed above; they exist solely as legacy overloads kept alive by tests.
  - Worse, `hybrid_search_memory` (`stage4.rs:208-255`) duplicates `memory.rs:145-182`'s cosine scan *without* `repo_cwd`/`scope`/`kinds` isolation (cross-project memory leak if ever wired), and `job_branch_host_checks_enabled` (`stage2.rs:1470`) is the only thing tying `polyclave-store` to the `/usr/bin/sandbox-exec` probe (see **F17**).
- **Action & Blast Radius**:
  - Delete all listed zero-caller methods and update their test call sites directly to the canonical production methods (`find_memory`, `create_pr_gate_with_policy`, `approve_pr_gate_from`, `set_review_policy_with_auto_gate`, `hub_ticket_precise`, `hub_switch_profile_with_models`, `resolve_seen`, `job_branch_host_checks_setting`).
  - **Reachability**: 0 prod callers (test-only). **Blast radius**: test call-site mechanical updates only. **Estimated LOC delta**: **-135 prod LOC**.

### F20 [Cut] [static-inference] [novel] (Non-anchored) Remove zero-writer schema/DTO switches and stubbed `consult` machinery
- **Location**:
  - `crates/polyclave-store/src/schema.sql:5, 21, 48-53, 80, 121-122, 138`
  - `crates/polyclave-store/src/hub.rs:769-777` (`hub_inference_policy`)
  - `crates/polyclave-proto/src/dto.rs:208, 278, 295, 344, 490` (`TurnMode::Consult`, `ProviderKind::AnthropicCompat`, `SessionDto::agent_thread_id`, `RunDto::context_refs_json`, `TurnDto::parent_turn_id`)
  - `crates/polyclave-core/src/runs.rs:1552-1559` (`HostTools::consult_read_only`)
- **Problem / Drift / Redundancy**:
  - `admission_policies` (`hub_inference_policy`) has **zero production writers** anywhere in the workspace (only a test inserts into it at `triage.rs:367`); production always receives the hardcoded fallback `("observe", [], [])`.
  - `runs.context_refs_json` and `sessions.agent_thread_id` have **zero production writers** (always `NULL`; native threads live in `hub_provider_threads` and `attempts`).
  - `ProviderKind::AnthropicCompat` has **zero production uses** (unlike `OpenaiCompat`, which backs `api_provider.rs`).
  - `TurnMode::Consult` / `turns.parent_turn_id` are never written in production; `RunManager::consult_read_only` ignores `_question` and returns the 1-line placeholder `"Run {} uses base {} and Attempt {}."` (note: keep `sessions.rolling_summary` as the Batch 9 compaction seam).
- **Action & Blast Radius**:
  - Remove dead DTO fields/variants (`AnthropicCompat`, `context_refs_json`, `sessions.agent_thread_id`, `TurnMode::Consult`, `parent_turn_id` if Batch 9 manager-worker messaging replaces the Phase 1A stub) and retire `admission_policies` / `hub_inference_policy` (keeping SQLite tables/columns inert for backwards compatibility with existing DBs, or dropping on next schema bump). Regenerate `apps/polyclave-app/ui/src/generated/proto.ts`.
  - **Reachability**: 0 prod writers / always-default or stub. **Blast radius**: low (touches `triage.rs`, `scm_observer.rs`, `routes.rs`, `mcp.rs`, `proto.ts`). **Estimated LOC delta**: **-120 to -160 prod LOC** in Slice 5a (+ ~60 LOC in `hub`/`polyclaved`).

### F21 [Cut] [static-inference] [novel] (Non-anchored) Deduplicate hardened `git` command builders across `mirror.rs`, `scope.rs`, and `worktree.rs`, and replace hand-rolled `scope.rs` glob DP with `globset`
- **Location**: `crates/polyclave-core/src/scope.rs:42-64, 231-322` (~115 prod LOC); `crates/polyclave-core/src/worktree.rs:489-516` (~28 prod LOC); `crates/polyclave-core/src/mirror.rs:107-136`
- **Problem / Drift / Redundancy**:
  - Three separate functions (`mirror.rs:107`, `scope.rs:42`, `worktree.rs:489`) hand-roll `GIT_*` env stripping and `GIT_CONFIG_NOSYSTEM`/`GIT_ALLOW_PROTOCOL=file`/`LC_ALL=C` flags, and `scope.rs`/`worktree.rs` already drifted by dropping `-c core.hooksPath=...` (**F12**).
  - `scope.rs:231-322` hand-rolls a 92-line DP glob engine with a P0 `**/` bug (**F3**) even though `globset v0.4.22` is already in `Cargo.lock` and used by `polyclave-hub`.
- **Action & Blast Radius**:
  - Extract a single crate-internal `git_cmd::hardened_git(git, dir, hooks_path, isolate_config)` helper shared by `mirror`, `scope`, and `worktree`, and delegate `matches_touched_rule` to `globset`.
  - **Reachability**: internal consolidation; touches zero external APIs. **Blast radius**: `crates/polyclave-core` only. **Estimated LOC delta**: **-110 net prod LOC** while closing **F1/F3/F12** drift.

### F22 [Cut] [static-inference] [known] Paused Stage 2–4 persistence & DTO surface in Slice 5a (Council, Agent Mesh, Evolution, Local Skills, Community Draft)
- **Location**:
  - **Council**: `crates/polyclave-store/src/stage2.rs:340-373, 452-468, 518-522, 532-603, 739-970` (~370 prod LOC) + `crates/polyclave-proto/src/{dto.rs:29,531-594, attention.rs:33-41, events.rs:16}` (~75 prod LOC)
  - **Agent Mesh**: `crates/polyclave-store/src/stage3.rs:32-42, 54-63, 128-151, 384-507` (~170 prod LOC) + `crates/polyclave-store/src/mesh_limits.rs:1-128` (128 prod LOC) + `crates/polyclave-store/src/remote_dispatch.rs:1-241` (241 prod LOC) + `crates/polyclave-proto/src/{dto.rs:786-813, events.rs:20}` (~30 prod LOC)
  - **Evolution / Local Skills / Community Draft**: `crates/polyclave-store/src/stage4.rs:16-48, 56-119, 257-464` (~305 prod LOC) + `crates/polyclave-proto/src/{dto.rs:833-883, events.rs:22-23}` (~55 prod LOC)
- **Problem / Drift / Redundancy**:
  - These three feature families have full SQLite schemas, CRUD stores, SSE topics, and exported TypeScript DTOs, but are paused/unused in Polyclave's actual single-user workflow (spec decision 29 replaced blind Council with signed manager reports; Mesh, Evolution, Local Skills, and Community Draft have zero active self-hosting usage and add ~19% of Slice 5a's production surface, including maintenance/security drag like **F11** and `project_delete.rs` FK plumbing).
- **Action & Blast Radius**:
  - Coordinate cut with Slice 3 (`polyclave-hub/{council,evolution}.rs`), Slice 4 (`bins/polyclaved/src/hub_api/http.rs`, `polyclave-mesh`), and Slice 6 (UI panels/types). Keep SQLite tables inert or `DROP TABLE IF EXISTS` in a future migration after owner sign-off; remove unused `project_delete.rs` council/mesh references once tables are dropped. Preserve `stage4.rs:121-190` (`local_embedding`/`cosine`) until spec decision 25 replaces it with a real local embedding model.
  - **Reachability**: wired to HTTP endpoints/tests, unused in real Runs. **Blast radius**: medium-high (cross-slice coordinated removal across `proto`, `store`, `hub`, `mesh`, `polyclaved`, `ui`). **Estimated LOC delta in Slice 5a**: **~1,375 prod LOC** (Council ~445, Mesh ~569, Evolution/Skills/Community ~360) + ~900+ test LOC.

## Not Checked
- **Out-of-slice crates (owned by other slices)**: Full production code of `polyclave-hub` (Slices 2–3), `bins/polyclaved` & `polyclave-mesh` (Slice 4), `polyclave-os` & `polyclave-adapters` (Slice 5b), and `apps/polyclave-app/{ui,src-tauri}` (Slice 6). Only targeted call-site lines were inspected to verify Slice 5a findings.
- **Test suites**: Inline `#[cfg(test)] mod` blocks and `crates/{polyclave-core,polyclave-store}/tests/` were grep-only per Slice 5a scope (targeted excerpts read only for `stage_author.rs:1-125`, `worker.rs:820-860`, `store.rs:355-475`).
- **Real-device & Windows verification pending**:
  - Windows `\\?\` canonicalization mismatch in `stage2.rs:1451,1491` vs `project_delete.rs:112-113` (**F9**).
  - Windows `GetDiskFreeSpaceExW` (`runner.rs:72-108`) and Windows `is_symlink_dir` sweep (`worktree.rs:109-115`).
  - Windows CI flakiness on `crates/polyclave-core/tests/worker.rs:838` (WSAETIMEDOUT 10060) and `cli_daemon_lifecycle.rs:151` (`os error 32`, owned by Slice 4/5b).
  - Real SIGKILL crash recovery during active multi-vendor Runs (`recovery.rs`) and live `post-merge` execution under `fast_forward_job_branch_in_repo` (**F1**; verified git `core.hooksPath=` -> `./` locally, did not execute a live hook payload since this Run is strictly read-only).
  - Live `cargo test` execution was intentionally omitted because this Run is strictly read-only and sandboxed against loopback/nested `sandbox-exec`.

VERDICT: REQUEST CHANGES