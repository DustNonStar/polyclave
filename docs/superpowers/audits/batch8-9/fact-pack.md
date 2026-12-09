# Polyclave v5 — Batch 8→9 Audit S0 Fact Pack

> Generated mechanically by coordinator script (zero subjective judgments). Shared read-only factual input for all 5 audit models across Slices 1–7.

## 1. Baseline & Verification Gate

- **Code Baseline SHA**: `b33f4cd`
- **Pre-S0 Commit SHA**: `f3a49f2` (`git diff --stat b33f4cd..HEAD -- ':!docs'`: `EMPTY (code identical to b33f4cd)`)
- **CI Snapshot (`b33f4cd` / `1ee14dc`)**: macOS CI & `privacy-scan` green; Windows `check` intermittent on identical code tree (`48241790529` green on `1ee14dc`, `48244051042` red on `b33f4cd` at `concurrent_mcp_leads_share_one_daemon` `os error 32`; symptom sites `bins/polyclaved/tests/cli_daemon_lifecycle.rs:151` & `bins/polyclaved/src/daemon.rs:114`; root cause unverified on Windows).
- **Known Flaky Test Anchors (to verify)**: `crates/polyclave-core/tests/worker.rs:838` (Windows 10060), `scm_events_route_to_the_owning_hub_and_wake_it`, `apps/polyclave-app/ui/tests/hub-hygiene.mjs:121`.

## 2. Reproducible LOC Breakdown

- **Rust total** (`crates/`, `bins/`, `apps/polyclave-app/src-tauri/`, `tests/`): **108,319** lines = **29,773** prod + **38,315** inline `#[cfg(test)]` + **40,231** standalone test files.
- **UI total**: **7,264** lines (`ui/src` `.ts/.tsx/.css`, 38 files) + **4,043** lines (`ui/tests/*.mjs`, 26 files) + **129** lines (`ui/index.html`).

| Crate / Area | `.rs` Files | Prod Lines | Inline Test Lines | Standalone Test Lines | Total |
|---|---:|---:|---:|---:|---:|
| `apps/src-tauri` | 5 | 549 | 45 | 0 | 594 |
| `bins/polyclaved` | 25 | 4,200 | 10,589 | 16,889 | 31,678 |
| `crates/polyclave-adapters` | 10 | 5,033 | 372 | 6,791 | 12,196 |
| `crates/polyclave-core` | 14 | 2,837 | 4,970 | 3,487 | 11,294 |
| `crates/polyclave-hub` | 19 | 8,065 | 16,462 | 9,020 | 33,547 |
| `crates/polyclave-mesh` | 1 | 391 | 244 | 0 | 635 |
| `crates/polyclave-os` | 7 | 3,322 | 1,287 | 323 | 4,932 |
| `crates/polyclave-proto` | 6 | 1,044 | 297 | 0 | 1,341 |
| `crates/polyclave-store` | 21 | 4,332 | 4,049 | 3,480 | 11,861 |
| `tests` | 1 | 0 | 0 | 241 | 241 |

### Top 20 Largest Rust Files

| File | Total | Prod | Inline Test | Standalone Test |
|---|---:|---:|---:|---:|
| `bins/polyclaved/src/hub_api/tests.rs` | 10,711 | 0 | 0 | 10,711 |
| `crates/polyclave-hub/src/pr_gate/tests.rs` | 9,020 | 0 | 0 | 9,020 |
| `crates/polyclave-hub/src/pr_gate.rs` | 6,100 | 1,028 | 5,072 | 0 |
| `bins/polyclaved/src/hub_api.rs` | 5,491 | 66 | 5,425 | 0 |
| `crates/polyclave-hub/src/branch_cleanup.rs` | 4,582 | 127 | 4,455 | 0 |
| `crates/polyclave-adapters/tests/worker.rs` | 4,141 | 0 | 0 | 4,141 |
| `crates/polyclave-hub/src/scm.rs` | 3,127 | 2,036 | 1,091 | 0 |
| `crates/polyclave-store/tests/store.rs` | 3,037 | 0 | 0 | 3,037 |
| `crates/polyclave-store/src/stage2.rs` | 2,997 | 332 | 2,665 | 0 |
| `crates/polyclave-hub/src/cli_provider.rs` | 2,932 | 931 | 2,001 | 0 |
| `crates/polyclave-core/src/runs.rs` | 2,887 | 217 | 2,670 | 0 |
| `bins/polyclaved/src/hub_api/http.rs` | 2,266 | 19 | 2,247 | 0 |
| `crates/polyclave-adapters/tests/acp_bridge.rs` | 2,173 | 0 | 0 | 2,173 |
| `crates/polyclave-hub/src/scm_observer.rs` | 2,091 | 729 | 1,362 | 0 |
| `bins/polyclaved/src/lead_mcp_tests.rs` | 2,085 | 0 | 0 | 2,085 |
| `bins/polyclaved/src/hub_api/job_branch_tests.rs` | 2,041 | 0 | 0 | 2,041 |
| `crates/polyclave-os/src/unix.rs` | 2,016 | 1,302 | 714 | 0 |
| `crates/polyclave-core/src/mirror.rs` | 1,941 | 1,391 | 550 | 0 |
| `crates/polyclave-core/tests/worker.rs` | 1,794 | 0 | 0 | 1,794 |
| `bins/polyclaved/src/routes.rs` | 1,704 | 665 | 1,039 | 0 |

## 3. HTTP Routes & Auth Middleware Surfaces

- Main router (`bins/polyclaved/src/routes.rs`): `/api` protected by `auth::require`; `/mesh` nested outside `/api` auth (`routes.rs:62-67`).
- Routes extracted from `routes.rs` (10) and `hub_api/http.rs` (37):

| Source | Path | Handler |
|---|---|---|
| `bins/polyclaved/src/routes.rs:37` | `/pairing/exchange` | `post(exchange_pairing` |
| `bins/polyclaved/src/routes.rs:41` | `/sessions` | `get(sessions` |
| `bins/polyclaved/src/routes.rs:42` | `/runs` | `get(runs` |
| `bins/polyclaved/src/routes.rs:43` | `/runs/wait` | `get(runs_wait` |
| `bins/polyclaved/src/routes.rs:44` | `/runs/{id}` | `get(run` |
| `bins/polyclaved/src/routes.rs:45` | `/runs/{id}/worker-chat` | `post(chat` |
| `bins/polyclaved/src/routes.rs:46` | `/runs/{id}/cancel` | `post(cancel` |
| `bins/polyclaved/src/routes.rs:47` | `/runs/{id}/retry` | `post(retry` |
| `bins/polyclaved/src/routes.rs:48` | `/runs/{id}/resolve` | `post(resolve` |
| `bins/polyclaved/src/routes.rs:53` | `/events` | `get(events` |
| `bins/polyclaved/src/hub_api/http.rs:136` | `/settings/scm-accounts` | `axum::routing::get(scm_accounts` |
| `bins/polyclaved/src/hub_api/http.rs:145` | `/settings/projects/delete` | `post(delete_project` |
| `bins/polyclaved/src/hub_api/http.rs:154` | `/tickets` | `axum::routing::get(tickets` |
| `bins/polyclaved/src/hub_api/http.rs:155` | `/tickets/{id}/extend` | `post(extend_ticket` |
| `bins/polyclaved/src/hub_api/http.rs:156` | `/tickets/{id}/close` | `post(close_ticket` |
| `bins/polyclaved/src/hub_api/http.rs:157` | `/profiles` | `axum::routing::get(profiles` |
| `bins/polyclaved/src/hub_api/http.rs:158` | `/sessions/{id}/profile` | `post(profile` |
| `bins/polyclaved/src/hub_api/http.rs:159` | `/sessions/{id}/messages` | `post(enqueue` |
| `bins/polyclaved/src/hub_api/http.rs:164` | `/sessions/{id}/cancel` | `post(cancel` |
| `bins/polyclaved/src/hub_api/http.rs:165` | `/sessions/{id}/tickets` | `post(ticket` |
| `bins/polyclaved/src/hub_api/http.rs:166` | `/sessions/{id}/manager` | `post(manager` |
| `bins/polyclaved/src/hub_api/http.rs:167` | `/sessions/{id}/repo-file` | `post(repo_file` |
| `bins/polyclaved/src/hub_api/http.rs:168` | `/usage` | `axum::routing::get(usage` |
| `bins/polyclaved/src/hub_api/http.rs:169` | `/sessions/{id}/memory` | `post(memory` |
| `bins/polyclaved/src/hub_api/http.rs:174` | `/councils/{id}/resolve` | `post(resolve_council` |
| `bins/polyclaved/src/hub_api/http.rs:179` | `/pr-gates` | `axum::routing::get(pr_gates` |
| `bins/polyclaved/src/hub_api/http.rs:180` | `/pr-gates/{id}` | `axum::routing::get(pr_gate` |
| `bins/polyclaved/src/hub_api/http.rs:181` | `/pr-gates/{id}/run` | `post(run_pr_gate` |
| `bins/polyclaved/src/hub_api/http.rs:182` | `/pr-gates/{id}/diff` | `axum::routing::get(pr_gate_diff` |
| `bins/polyclaved/src/hub_api/http.rs:183` | `/pr-gates/{id}/approve` | `post(approve_pr_gate` |
| `bins/polyclaved/src/hub_api/http.rs:188` | `/attention` | `axum::routing::get(attention_items` |
| `bins/polyclaved/src/hub_api/http.rs:189` | `/pause` | `axum::routing::get(pause_state` |
| `bins/polyclaved/src/hub_api/http.rs:190` | `/resume` | `post(resume` |
| `bins/polyclaved/src/hub_api/http.rs:195` | `/devices` | `axum::routing::get(devices` |
| `bins/polyclaved/src/hub_api/http.rs:196` | `/devices/{id}/revoke` | `post(revoke_device` |
| `bins/polyclaved/src/hub_api/http.rs:201` | `/mesh/nodes/{id}/revoke` | `post(revoke_mesh_node` |
| `bins/polyclaved/src/hub_api/http.rs:202` | `/mesh/limits` | `axum::routing::get(mesh_limits` |
| `bins/polyclaved/src/hub_api/http.rs:203` | `/mesh/nodes/{id}/concurrency` | `post(set_mesh_concurrency` |
| `bins/polyclaved/src/hub_api/http.rs:212` | `/notifications/test` | `post(test_notifications` |
| `bins/polyclaved/src/hub_api/http.rs:217` | `/evolution/distill` | `post(evolution_distill` |
| `bins/polyclaved/src/hub_api/http.rs:218` | `/evolution/suggestions/{id}/apply` | `post(evolution_apply` |
| `bins/polyclaved/src/hub_api/http.rs:227` | `/skills/{id}/rollback` | `post(rollback_local_skill` |
| `bins/polyclaved/src/hub_api/http.rs:228` | `/community/draft` | `axum::routing::get(community_draft` |
| `bins/polyclaved/src/hub_api/http.rs:229` | `/community/opt-in` | `post(community_opt_in` |
| `bins/polyclaved/src/hub_api/http.rs:230` | `/community/submit` | `post(community_submit` |
| `bins/polyclaved/src/hub_api/http.rs:2018` | `/health` | `axum::routing::get(mesh_health` |
| `bins/polyclaved/src/hub_api/http.rs:2019` | `/dispatch` | `axum::routing::post(mesh_dispatch` |

## 4. MCP Tools Inventory

- **Agent MCP (`hub_api/tools.rs`, 0 tools)**: 
- **Lead MCP (`lead_mcp_tools.rs`, 20 tools)**: `register_project`, `list_projects`, `set_project_hidden`, `get_review_policy`, `set_review_policy`, `get_repo_scm`, `list_attention`, `set_repo_scm`, `list_sessions`, `list_tickets`, `create_ticket`, `extend_ticket`, `close_ticket`, `dispatch_run`, `get_run`, `wait_runs`, `resolve_run`, `open_pr_gate`, `get_pr_gate`, `approve_pr_gate`

## 5. SQLite Schema & Foreign Keys (`crates/polyclave-store/src/schema.sql`)

- **Tables (13)**: `provider_profiles` (`:2`), `sessions` (`:12`), `hub_provider_threads` (`:25`), `messages` (`:34`), `admission_policies` (`:48`), `tickets` (`:55`), `runs` (`:70`), `attempts` (`:99`), `turns` (`:116`), `results` (`:147`), `memory_items` (`:159`), `events` (`:189`), `change_log` (`:197`)
- **Foreign key clauses (22)**:
  - `sessions` (`schema.sql:18`): `profile_id      TEXT NOT NULL REFERENCES provider_profiles(id),`
  - `hub_provider_threads` (`schema.sql:26`): `session_id         TEXT NOT NULL REFERENCES sessions(id),`
  - `hub_provider_threads` (`schema.sql:27`): `profile_id         TEXT NOT NULL REFERENCES provider_profiles(id),`
  - `messages` (`schema.sql:36`): `session_id      TEXT NOT NULL REFERENCES sessions(id),`
  - `messages` (`schema.sql:37`): `turn_id         INTEGER REFERENCES turns(id),`
  - `tickets` (`schema.sql:57`): `hub_session_id  TEXT NOT NULL REFERENCES sessions(id),`
  - `tickets` (`schema.sql:62`): `basis_msg_id    INTEGER UNIQUE REFERENCES messages(id),`
  - `runs` (`schema.sql:72`): `ticket_id           TEXT NOT NULL REFERENCES tickets(id),`
  - `runs` (`schema.sql:73`): `hub_session_id      TEXT NOT NULL REFERENCES sessions(id),`
  - `runs` (`schema.sql:74`): `worker_session_id   TEXT NOT NULL UNIQUE REFERENCES sessions(id),`
  - `attempts` (`schema.sql:101`): `run_id           TEXT NOT NULL REFERENCES runs(id),`
  - `turns` (`schema.sql:118`): `session_id       TEXT NOT NULL REFERENCES sessions(id),`
  - `turns` (`schema.sql:119`): `run_id           TEXT REFERENCES runs(id),`
  - `turns` (`schema.sql:120`): `attempt_id       INTEGER REFERENCES attempts(id),`
  - `turns` (`schema.sql:121`): `parent_turn_id   INTEGER REFERENCES turns(id),`
  - `results` (`schema.sql:149`): `run_id           TEXT NOT NULL REFERENCES runs(id),`
  - `results` (`schema.sql:150`): `attempt_id       INTEGER NOT NULL REFERENCES attempts(id),`
  - `results` (`schema.sql:151`): `turn_id          INTEGER NOT NULL REFERENCES turns(id),`
  - `memory_items` (`schema.sql:169`): `supersedes_id   TEXT REFERENCES memory_items(id),`
  - `memory_items` (`schema.sql:171`): `source_run_id   TEXT REFERENCES runs(id),`
  - `memory_items` (`schema.sql:172`): `source_turn_id  INTEGER REFERENCES turns(id),`
  - `events` (`schema.sql:191`): `turn_id          INTEGER NOT NULL REFERENCES turns(id),`

## 6. `POLYCLAVE_*` Environment Variables (Production Rust)

`POLYCLAVE_AUTOCRLF_TEST`, `POLYCLAVE_BANG_PROBE`, `POLYCLAVE_BROWSER_CHANNEL`, `POLYCLAVE_CACHE_DIR`, `POLYCLAVE_CHROMIUM`, `POLYCLAVE_CLAUDE_HUB_MAX_TURNS`, `POLYCLAVE_CLI_NOTIFY`, `POLYCLAVE_COMMUNITY_API_BASE`, `POLYCLAVE_DAEMON_URL`, `POLYCLAVE_DEV_PORTS`, `POLYCLAVE_DISCOVERY_CHILD`, `POLYCLAVE_EXTRA_PATH`, `POLYCLAVE_HUB_TURN_LIMIT_SECS`, `POLYCLAVE_HUB_TURN_QUIET_SECS`, `POLYCLAVE_MCP_TOKEN`, `POLYCLAVE_MESH_KEY`, `POLYCLAVE_NO_AUTOSTART`, `POLYCLAVE_NO_KEYCHAIN`, `POLYCLAVE_PORT`, `POLYCLAVE_PRINT_TOKEN`, `POLYCLAVE_PUBLISH_TOKEN`, `POLYCLAVE_STATE_DIR`, `POLYCLAVE_TAILSCALE_ORIGIN`, `POLYCLAVE_TEST_GATE`, `POLYCLAVE_TEST_KILL_SCOPE_CHILD`, `POLYCLAVE_TEST_SCOPE_CHILDREN_OWNER`, `POLYCLAVE_TOKEN`, `POLYCLAVE_TURN_SCOPE`, `POLYCLAVE_UI_DIR`, `POLYCLAVE_UPDATE_PROTO`

## 7. `PLAN-ISSUES.md` Open-Candidate Headings (Mechanical Index)

- `PLAN-ISSUES.md:9` — ## Batch 8 Task 3 review — authorized existing-test change
- `PLAN-ISSUES.md:13` — ## [detail, open] Batch 8 Task 3 — escalation report attempt count
- `PLAN-ISSUES.md:523` — ## [detail] Batch 2 Item 2.2 added a required pusher capability and touched four fixtures
- `PLAN-ISSUES.md:542` — ## [detail] Batch 2 Item 2.4 added a `pr_gates` intent column and changed what a failed enable means
- `PLAN-ISSUES.md:550` — ## [detail] Batch 2 Item 2.5 rebuilt the `test_results` table in place and changed what a failed poll records
- `PLAN-ISSUES.md:590` — ## [detail] Blind review of Item 2.4 found a pause/arm race and a reconcile abort; both fixed
- `PLAN-ISSUES.md:604` — ## [detail] Batch 3 Item 3.2 introduced one configuration value and made the QR nullable
- `PLAN-ISSUES.md:655` — ## [detail] Batch 3 self-review found one wedge: a failed remote check left the gate unapprovable
- `PLAN-ISSUES.md:751` — ## [detail] P0 batch 2 Task 6 authorized browser fixture change
- `PLAN-ISSUES.md:754` — ## [detail] Task 2 invalid blocked argument response
- `PLAN-ISSUES.md:757` — ## [detail] P0 batch 3 Task 1 standing test-literal authorization
- `PLAN-ISSUES.md:1009` — ## [detail, carried to batch 6] Batch 5 CI — `scm_events_route_to_the_owning_hub_and_wake_it` is flaky under load
- `PLAN-ISSUES.md:1013` — ## [detail, carried to batch 6] Batch 5 live check — switching a Hub profile with an unknown model gives no reason
- `PLAN-ISSUES.md:1018` — ## [detail, recorded] Batch 6 planning — where each open item went
- `PLAN-ISSUES.md:1048` — ## [direction, open] Polyclave's own development bypasses the Hub and the PR Gate
- `PLAN-ISSUES.md:1077` — ## [detail, open] Workers cannot run the full gates, so the lead runs them by hand
- `PLAN-ISSUES.md:1086` — ## [detail, open] Ticket `allowed_paths` are copied by hand and go wrong
- `PLAN-ISSUES.md:1101` — ## [detail, open] Splitting Tasks and ordering parallel work are done by hand
- `PLAN-ISSUES.md:1134` — ## Batch 6B Task 2 item 8 — authorized existing test changes
- `PLAN-ISSUES.md:1141` — ## Batch 6B Tasks 3–4 — standing test-literal additions and authorized browser test extension
- `PLAN-ISSUES.md:1148` — ## [detail, scheduled 2026-12-04] 2026-12-03 user decisions that need code (spec decisions 21–26)
- `PLAN-ISSUES.md:1177` — ## Batch 8 Task 1 — authorized existing-test changes
- `PLAN-ISSUES.md:1184` — ## Batch 8 Task 2 — authorized existing test changes
- `PLAN-ISSUES.md:1205` — ## [direction, queued 2026-12-05] Hub chat layout: conversation only, inline Run tags, quiet host notices
- `PLAN-ISSUES.md:1225` — ## [detail, open] A decision note is lost when the Review panel re-renders
- `PLAN-ISSUES.md:1254` — ## [direction, 2026-12-05] Hub turns end by activity, not by a wall clock (spec decision 41)
- `PLAN-ISSUES.md:1266` — ## [detail, open] `scm_events_route_to_the_owning_hub_and_wake_it` is flaky on a loaded runner
- `PLAN-ISSUES.md:1272` — ## [direction, queued 2026-12-05] Worker sandbox: keep the sandbox, keep every permission work needs
- `PLAN-ISSUES.md:1291` — ## [direction, queued 2026-12-05] The lead as secretary, every result through the gate, parallel jobs, turns that do not wait (D1–D4)
- `PLAN-ISSUES.md:1304` — ## [direction, queued 2026-12-06] CLI edition: two editions on one daemon (spec decision 46)
- `PLAN-ISSUES.md:1339` — ## [detail, open] `connect_loopback` busy-spins on a refused connection
- `PLAN-ISSUES.md:1353` — ## [detail, open, gate-pipeline or the audit] Workers cannot run the full workspace tests inside their sandbox
- `PLAN-ISSUES.md:1361` — ## [detail, open, for the pre-Batch-9 audit] Hub visibility and branch handoff gaps

## 8. `HANDOFF.md` Recent Sections (8.2–8.4c)

- `HANDOFF.md:1122` — ## 8.2 job A — hub-chat-fixes
- `HANDOFF.md:1186` — ## 8.2 job B — hub-chat-layout (spec decision 48, option A)
- `HANDOFF.md:1340` — ## 8.3 project-delete — delete a project and its Polyclave-owned files (`lead/project-delete`)
- `HANDOFF.md:1389` — ## 8.4a cli-daemon-lifecycle — daemon metadata, status/stop, mcp-lead autostart, and macOS launchd service (`lead/cli-daemon-lifecycle`)
- `HANDOFF.md:1434` — ## 8.4b cli-onboarding-tools — UI-less project onboarding, policy tools, and wait_runs attention (`lead/cli-onboarding-tools`)
- `HANDOFF.md:1479` — ## 8.4c cli-setup-and-package — polyclaved setup, CLI packaging, quick start, and spec-46 clean-HOME acceptance (`lead/cli-setup-and-package`)

## 9. Workspace & UI Dependencies Summary

- **UI `dependencies`**: `qrcode-generator@2.0.4`
- **UI `devDependencies`**: `jsqr@1.4.0`, `playwright@1.56.1`, `typescript@5.9.3`

```text
polyclave-adapters v0.1.0 (crates/polyclave-adapters)
├── axum v0.8.9
├── polyclave-os v0.1.0 (crates/polyclave-os)
│   [dev-dependencies]
├── polyclave-proto v0.1.0 (crates/polyclave-proto)
├── polyclave-store v0.1.0 (crates/polyclave-store)
│   [dev-dependencies]
├── rusqlite v0.37.0
├── serde v1.0.229
├── serde_json v1.0.154
├── thiserror v2.0.21
├── tokio v1.54.1
└── uuid v1.29.3
[dev-dependencies]
├── tempfile v3.27.0
├── tokio v1.54.1 (*)
└── tower v0.5.3

polyclave-app v0.1.0 (apps/polyclave-app/src-tauri)
├── dirs v6.0.0
├── polyclave-os v0.1.0 (crates/polyclave-os) (*)
├── reqwest v0.12.28
├── serde v1.0.229 (*)
├── serde_json v1.0.154 (*)
├── tauri v2.12.7
│   [build-dependencies]
├── tauri-plugin-notification v2.8.1
│   [build-dependencies]
└── zeroize v1.9.2
[build-dependencies]
├── png v0.17.16
└── tauri-build v2.7.6

polyclave-core v0.1.0 (crates/polyclave-core)
├── polyclave-adapters v0.1.0 (crates/polyclave-adapters) (*)
├── polyclave-os v0.1.0 (crates/polyclave-os) (*)
├── polyclave-proto v0.1.0 (crates/polyclave-proto) (*)
├── polyclave-store v0.1.0 (crates/polyclave-store) (*)
├── rusqlite v0.37.0 (*)
├── serde v1.0.229 (*)
├── serde_json v1.0.154 (*)
├── sha2 v0.10.9
├── thiserror v2.0.21 (*)
└── uuid v1.29.3 (*)
[dev-dependencies]
├── tempfile v3.27.0 (*)
└── tokio v1.54.1 (*)

polyclave-hub v0.1.0 (crates/polyclave-hub)
├── futures-util v0.3.34
├── globset v0.4.22
├── polyclave-adapters v0.1.0 (crates/polyclave-adapters) (*)
├── polyclave-core v0.1.0 (crates/polyclave-core) (*)
├── polyclave-os v0.1.0 (crates/polyclave-os) (*)
├── polyclave-proto v0.1.0 (crates/polyclave-proto) (*)
├── polyclave-store v0.1.0 (crates/polyclave-store) (*)
├── reqwest v0.12.28 (*)
├── serde v1.0.229 (*)
├── serde_json v1.0.154 (*)
├── sha2 v0.10.9 (*)
├── thiserror v2.0.21 (*)
├── tokio v1.54.1 (*)
└── zeroize v1.9.2
[dev-dependencies]
├── axum v0.8.9 (*)
├── tempfile v3.27.0 (*)
└── tokio v1.54.1 (*)

polyclave-mesh v0.1.0 (crates/polyclave-mesh)
├── polyclave-proto v0.1.0 (crates/polyclave-proto) (*)
├── reqwest v0.12.28 (*)
├── serde v1.0.229 (*)
├── serde_json v1.0.154 (*)
├── sha2 v0.10.9 (*)
├── thiserror v2.0.21 (*)
└── zeroize v1.9.2
[dev-dependencies]
├── axum v0.8.9 (*)
└── tokio v1.54.1 (*)

polyclave-os v0.1.0 (crates/polyclave-os) (*)

polyclave-proto v0.1.0 (crates/polyclave-proto) (*)

polyclave-store v0.1.0 (crates/polyclave-store) (*)

polyclaved v0.1.0 (bins/polyclaved)
├── async-stream v0.3.6
├── axum v0.8.9 (*)
├── dirs v6.0.0 (*)
├── polyclave-adapters v0.1.0 (crates/polyclave-adapters) (*)
├── polyclave-core v0.1.0 (crates/polyclave-core) (*)
├── polyclave-hub v0.1.0 (crates/polyclave-hub) (*)
├── polyclave-mesh v0.1.0 (crates/polyclave-mesh) (*)
├── polyclave-os v0.1.0 (crates/polyclave-os) (*)
├── polyclave-proto v0.1.0 (crates/polyclave-proto) (*)
├── polyclave-store v0.1.0 (crates/polyclave-store) (*)
├── rusqlite v0.37.0 (*)
├── serde v1.0.229 (*)
├── serde_json v1.0.154 (*)
├── tokio v1.54.1 (*)
├── tower-http v0.6.11
└── uuid v1.29.3 (*)
[dev-dependencies]
├── http-body-util v0.1.5
├── tempfile v3.27.0 (*)
└── tower v0.5.3 (*)
```

## 10. Spec Decisions Mechanical Index (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`)

> File mappings are intentionally omitted here (or treated as unverified hints) so each slice verifies implementation independently.

- `:14` — ### 1.1 从 v4 继承的核心原则（不变）
- `:16` — 1. **R1 — 推送不等于完成**：只有当本轮唯一有效令牌签收了唯一的 `submit_result`、远端/宿主裸镜像目标分支 tip 与签收 SHA 一致、`base_sha` 是其祖先、区间提交非空且全区间每个
- `:17` — 2. **四步启动握手**：先落库 `prepared` 轮次，启动受控包装器并将操作系统进程标识落库更新为 `authorized` 后，才向控制管道发送 `go` 放行；`go` 之前崩溃 100% 判定为 `nev
- `:18` — 3. **每轮独立一次性 MCP 令牌与幂等结算**：每个任务轮次签发仅在当前轮次有效的 MCP Bearer Token；相同 `(session_id, request_id)` 幂等受理，相同 `submit_re
- `:19` — 4. **物理隔离用户全局 Agent 配置（同时持久保留隔离原生记忆）**：启动外部 CLI 时使用私有隔离目录 `<state-dir>/isolated-homes/<vendor>/`，仅通过系统链接或受控同步共
- `:20` — 5. **信任模型与视觉语言**：安全边界防“Agent 幻觉、越界修改、误操作、本机任意网页跨站请求和间接提示词注入”，不防同机恶意用户态提权；桌面端定稿采用统一三栏的深空黑曜（Deep Obsidian）/ 白昼冷晶
- `:21` — 6. **双层记忆与分权防污染**：在持久保留外部 Agent 原生记忆与 Prompt Cache 的同时，于 `polyclave.sqlite` 内置纯本地跨项目 SQLite FTS5 记忆库，经宿主 HTTP 
- `:23` — ### 1.2 横向吸收自外部项目的工程设计
- `:42` — 1. **后端全栈 Rust 重写与双平台原生支持**（2026-11-26 用户决定）：追求原生执行效率与无外部运行时依赖，放弃 Node 26 后端，在当前仓库演进重写为纯 Rust 后端工作区（Cargo Work
- `:43` — 2. **客户端采用 Tauri v2（Rust 外壳）+ 轻量原生 Web/TypeScript 界面**（2026-11-26 用户决定）：利用 Rust 原生 Tauri v2 负责多端原生能力（守护进程自动拉起、
- `:44` — 3. **守护进程与薄客户端解耦（方案 A）**（2026-11-26 用户决定）：后端守护进程 `polyclaved` 独立监听 `127.0.0.1:4310`（HTTP + SSE）；桌面 Tauri 客户端启动
- `:45` — 4. **主控会话本地主权原则（Canonical Hub Ledger）**（2026-11-26 用户决定）：
- `:50` — 5. **中枢集中调度（信息流开放、控制流收口）**（2026-11-26 用户决定）：平时子智能体完成后，宿主核证结果并将交付摘要自动回传给主控会话，由主控会话在 `Ticket` 预算（`max_runs`）内决定下
- `:51` — 6. **主控升级为“主动值守的个人管家 Bot（Personal Superagent）” + 纯私有 Tailscale 触达**（2026-11-26 用户决定）：主控不仅是被动聊天框，而是具备统一事件收件箱（Ev
- `:52` — 7. **三类可直聊会话角色（`hub` / `manager` / `worker`）与全写操作 Worktree 隔离**（2026-11-26 用户决定）：保留主控管家（`hub`）、各家常驻顾问（`manager
- `:53` — 8. **稳健里程碑切分（阶段 1A → 阶段 1B）**（2026-11-26 用户决定）：先交付 **阶段 1A（`polyclave-core` 执行底座 + 双平台进程/存储/本地裸镜像 R1/Worker 闭环
- `:54` — 9. **双层记忆系统与外部 Agent 原生记忆留存**（2026-11-26 用户决定）：
- `:57` — 10. **跨设备零信任互联与多机联邦（引入 `google/agentmesh`，阶段 3 落地）**（2026-11-26 用户决定）：
- `:60` — 11. **PR 门禁按入库 `origin` 快照发布精确 R1 SHA + 合并前显式人工批准**（2026-11-27 用户决定）：Run 受理时快照去凭证的 `origin`，推送仅限精确 R1 核验的 `res
- `:61` — 12. **宿主受限 `commit_and_stage` MCP 工具**（2026-11-27 用户决定）：沙箱 Worker（Codex `workspace-write`、Claude Seatbelt）无需直接
- `:62` — 13. **Mesh 跨机 `worker_run` 预算采用 A + C 方案**（2026-11-27 用户决定）：远端 Run 计入主控 Ticket `runs_used`，接收端按来源节点强制并发上限（默认 3
- `:63` — 14. **单条端到端用户故事里程碑收窄**（2026-11-27 用户决定）：在跑通“Mac 真实任务 → 中途重启恢复 → 异构 Reviewer 要求修改 → 返工提交新 SHA → 手机端查看 diff/测试/未
- `:64` — 15. **遇阻四段式上报协议、异构盲审隔离与 2 轮返工熔断**（2026-11-27 用户决定）：
- `:68` — 16. **GitHub 合并账号与分支保护：默认不设，可按仓库开启**（2026-11-30 用户决定）：
- `:77` — 17. **Worker 使用各自 agent 自带的沙箱**（2026-12-01 用户决定）：
- `:81` — 18. **按仓库选择合并方式；合并后工单自动关闭**（2026-12-01 用户决定，放宽第 11 条）：
- `:100` — 19. **agy 与 dsh Worker 改由宿主 Seatbelt 隔离**（2026-12-01 用户决定，修订第 17 条中 agy 的部分，并扩展到 dsh）：
- `:106` — 20. **dsh 使用自己的登录与已配置的全部模型**（2026-12-01 用户决定；取代同日“经私有 overlay 传入 key”的方案，因实测 overlay 不接受内联 key）：
- `:110` — 21. **一个项目只有一个主控会话；主控先审核各家方案再与用户讨论**（2026-12-03 用户决定）：
- `:113` — 22. **返工上限 2 轮，超限交给 `manager` 出方案**（2026-12-03 用户决定，具体化第 15 条中的“返工熔断”）：
- `:118` — 23. **Run 会话导出到厂商自己的历史目录（PLAN-ISSUES 方案 A）**（2026-12-03 用户决定）：
- `:122` — 24. **非代码任务（后续功能，先记录）**（2026-12-03 用户决定）：
- `:125` — 25. **记忆检索改用真正的 embedding 模型**（2026-12-03 用户决定）：替换现有 128 维字符三元组哈希向量，与 FTS5 关键词检索做混合打分；具体模型由用户后续挑选，倾向本地运行、不使用云端
- `:126` — 26. **范围与顺序调整**（2026-12-03 用户决定）：
- `:134` — 27. **角色总览：一个主控 + 每个模型厂商一个 manager + 按任务派发的 Worker 与 Reviewer**（2026-12-04 用户决定）：
- `:140` — 28. **manager 权限扩大**（2026-12-04 用户决定，取代第 7 条中 `manager` “严格只读看仓”的部分）：
- `:149` — 29. **方案文件与调研报告必须署名，不做匿名**（2026-12-04 用户决定，设计阶段取代 council 的匿名呈递）：
- `:153` — 30. **设计阶段流程**（2026-12-04 用户决定，具体化第 21 条）：用户与主控对话确定要做什么 → 主控把调研题目派给所选 manager → 各 manager 按统一模板独立调研并提交署名报告 → 主
- `:154` — 31. **设计决定归属**（2026-12-04 用户决定）：
- `:158` — 32. **模型优先列表与额度替补**（2026-12-04 用户决定）：
- `:162` — 33. **Worker 问题上报与两段式提问**（2026-12-04 用户决定）：
- `:167` — 34. **manager 与 Worker 经宿主直接发消息**（2026-12-04 用户决定）：
- `:171` — 35. **里程碑审核**（2026-12-04 用户决定）：
- `:174` — 36. **按模型厂商判断异构**（2026-12-04 用户决定）：
- `:177` — 37. **跨厂商识别同一项目**（2026-12-04 用户决定）：同一个项目在 Codex、Claude Code 等不同 agent 的历史中出现时，Polyclave 要能自动识别为同一项目。识别依据依次为：gi
- `:178` — 38. **AI 贡献者署名**（2026-12-04 用户决定）：每一个参与本项目的 AI（Claude、Gemini、ChatGPT/Codex、DeepSeek 等）都有资格列在贡献者中。各 AI 在自己的提交中用
- `:179` — 39. **manager 的模型下限与默认模型**（2026-12-04 用户决定，强制执行）：
- `:194` — 40. **主控是会话不是模型；上下文压缩与记事本**（2026-12-04 用户决定）：
- `:214` — 41. **主控回合按活动判定，不按时间结束**（2026-12-05 用户决定，取代第 4 项 hub-hygiene 的超时预算）：
- `:222` — 42. **主控是用户的秘书**（2026-12-05 用户决定）：
- `:226` — 43. **每个 Worker 结果都走 PR gate 流水线**（2026-12-05 用户决定）：
- `:231` — 44. **并行工作用标准 git 流程**（2026-12-05 用户决定）：
- `:235` — 45. **主控回合不被运行中的 Run 阻塞**（2026-12-05 用户决定）：
- `:239` — 46. **两个版本，同一个守护进程**（2026-12-06 用户决定）：
- `:244` — 1. **一步安装**：`polyclaved setup` 之类的命令签发令牌并把 MCP 条目写进 Claude Code 与 Codex 自己的配置——先展示将写入的差异、写前征得同意、绝不覆盖既有条目；配套可安装
- `:245` — 2. **守护进程生命周期**：`mcp-lead` 今天遇到未运行的守护进程只会报错；改为按需启动（同一二进制、脱离终端、仅 loopback、沿用既有锁保证单实例），并提供可选的登录自启（macOS 用 launch
- `:246` — 3. **无界面的首次运行**：注册项目（仓库路径 → 项目 + Hub 会话，校验与 UI 相同）、列出与隐藏项目、读写审查策略与 SCM 策略。UI 引导能做的事，工具都能做。
- `:247` — 4. **无界面的注意力**：Run 失败、停滞或需要批准时，CLI 用户靠什么知道——至少 `wait_runs` 的结果里要有，另可选系统通知；不允许静默等待。
- `:248` — 5. 一份简短的“CLI 快速开始”：安装、setup、第一次派发、批准、合并。
- `:252` — 47. **每个角色从自己的错误里学习，而不只是主控**（2026-12-06 用户决定）：
- `:264` — 48. **合并审查者作为消息发送者**（2026-12-08 用户决定，选项 A）：
- `:271` — 49. **删除项目**（2026-12-05 用户决定）：
- `:334` — ### 4.1 状态目录与 SQLite Schema（`polyclave-store`，闭合全部 P0 约束）
- `:565` — ### 4.2 跨平台进程管控与文件系统适配（`polyclave-os`）
- `:575` — ### 4.3 宿主托管本地裸镜像、Attempt 世代与崩溃恢复（闭合 `[P0-3]` / `[P0-5]`）
- `:577` — 1. **宿主托管的只追加本地裸镜像（R1/R3 在真实项目上的统一落地）**：
- `:582` — 2. **三类会话的取消、直聊与 Attempt 世代边界**：
- `:589` — 3. **修复 `check_run_branch` 与全区间 `commit_summary`**：
- `:592` — 4. **统一判定表（`classify_run`，仅针对当前有效 `current_attempt` 分支 `agent/<runId>/a<current>`）**：
- `:605` — ### 4.4 主控与顾问引擎、内置记忆系统、只读看仓工具及 Worker 适配器（`polyclave-hub` & `polyclave-adapters`）
- `:662` — ### 4.5 Loopback 安全鉴权、SSE 流控与 Tauri v2 + 轻量 TS 界面
- `:682` — 1. **品牌标识 · 竖立六角彩色像素棱镜钻石（`9×15`）**：顶部 `1px` 细白光束直入 `1-3-3-5-5-5-3-3-1` 全对称白心，外圈严格按 **红 → 橙 → 黄 → 绿 → 蓝 → 靛 → 紫
- `:683` — 2. **双主题统一三栏与克制光学色板**：
- `:686` — 3. **对话内嵌公式与代码芯片**：采用 **无边框 + 与 UI 同系中性淡灰底**（暗色 `#24262E` / 亮色 `#E1E7F0`），仅等宽字体着色——暗色 **淡蓝紫 `#9EB4FA`**、亮色 **淡
- `:687` — 4. **七彩棱镜输入框、全局底部极光与 Agent 像素伙伴**：输入框上下配备 `1.5px` 全七彩折光边线、切工水晶 `Auto` 档位、迷你液位试管与七彩角向渐变停止/发送环；桌面全局底部配备跨三栏与半透底栏的
- `:688` — 5. **右栏四标签与底栏 / Settings 用量体系**：右栏 `拓扑` 展示主控 → 子代理 DAG（含厂商/模型、Token · 花费、分段上下文条与低对比度光学连线）及底部快捷核查卡；底栏右下角以双环圆圈（外
- `:689` — 6. **物理动效与净室合规边界**：UI 光学质感与动效体系参考 `RMvdesi/obsidian-prism`（四档二阶阻尼弹簧曲线、全局底部极光着色器、512K 高硼硅流体舱、`CSS.highlights` 零
- `:691` — ### 4.6 测试、双平台 CI 与实机门禁
- `:693` — 1. **纯 Rust 确定性离线测试夹具**：
- `:697` — 2. **真实 CLI 门禁（必须实跑关掉，不再悬空）**：
