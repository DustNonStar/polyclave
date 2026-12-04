# Batch 8 Task 1 Code Review (`f3b23ef..afff1e08a5e5c502c43588fd28ee36782b7776bb`)

**Verdict:** `APPROVE`

Independent review of Batch 8 Task 1 ("One Hub session per project") against `docs/superpowers/plans/2026-12-04-polyclave-v5-batch8.md` (Global Constraints, Lead decisions 1–2, Review Focus 1–2, and Task 1).

## Checklist

1. **`Store::project_hub(&self, repo_cwd: &str, name_if_new: &str) -> Result<(String, bool)>` (`crates/polyclave-store/src/hub.rs`)**
   - Runs inside a single `self.write` transaction.
   - Queries `SELECT id FROM sessions WHERE role='hub' AND repo_cwd=?1` and returns `Ok((id, false))` if a Hub already exists, without renaming it (Lead decision 2).
   - Otherwise inserts `builtin-hub` via `INSERT OR IGNORE INTO provider_profiles(...)`, generates a new `'s'`-prefixed session ID, inserts the `role='hub'` session, appends `ChangeTopic::Inbox` with the full session JSON, and returns `Ok((id, true))`.
   - Verified by `project_hub_returns_the_same_session_for_one_repo` in `crates/polyclave-store/tests/store.rs`.

2. **Migration at `PRAGMA user_version = 11` (`crates/polyclave-store/src/writer.rs`)**
   - Uses `version <= 10` inside the existing `migration` transaction (`db.transaction()? ... migration.commit()?`) and updates `PRAGMA user_version` to `11` (`else if version > 11` rejects unsupported future versions). Reopening a v11 store is idempotent.
   - `merge_project_hubs` selects the oldest Hub per `repo_cwd` using `ORDER BY k.created_at, k.id LIMIT 1` (Lead decision 1).
   - Deletes merged-away Hub rows from `hub_thread_ack` before `hub_provider_threads` (respecting the composite foreign key `(session_id, profile_id)`).
   - Resolves colliding `request_id`s across `runs` (`hub_session_id`), `hub_input_requests` (`session_id`), and `remote_dispatches` (`hub_session_id`) by prefixing `<old_hub_id>:<request_id>` (with an incrementing numeric suffix if that candidate already exists on either `old` or `keep`).
   - Resolves colliding running Hub turns (`idx_turns_running_session`: `status = 'running' AND run_id IS NULL AND mode != 'consult'`) by marking `old`'s conflicting running turn as `status = 'interrupted'`, `end_reason = 'host_lost'`, `ended_at = COALESCE(ended_at, now)` only when `keep` already has such a running turn.
   - Repoints every table referencing a Hub session (`messages.session_id`, `turns.session_id`, `tickets.hub_session_id`, `runs.hub_session_id`, `hub_input_requests.session_id`, `remote_dispatches.hub_session_id`), deletes the merged-away `sessions` row, and creates `CREATE UNIQUE INDEX IF NOT EXISTS idx_sessions_one_hub_per_repo ON sessions(repo_cwd) WHERE role='hub'`.
   - Checked all `REFERENCES sessions` and `CREATE TABLE` definitions in `crates/polyclave-store/src`; no other tables reference a Hub session.

3. **Review Focus 1 & 2**
   - **Review Focus 1 (`migration_merges_duplicate_hubs` in `crates/polyclave-store/tests/store.rs`):** Exercises a v10 database with duplicate Hubs `hub` (older) and `h2` for `repo`, each with Tickets, Runs, messages, `hub_input_requests`, `remote_dispatches`, `hub_provider_threads`, `hub_thread_ack`, and running Hub turns, including colliding `request_id`s (`same` / `request`). Verifies all rows are preserved under `hub`, colliding `request_id`s are prefixed with `h2:`, `h2`'s `hub_provider_threads`/`hub_thread_ack` rows are removed, `h2`'s conflicting running turn is marked `interrupted` (`host_lost`), `h2` is deleted, and inserting a second Hub for `repo` fails on `idx_sessions_one_hub_per_repo`.
   - **Review Focus 2 (`concurrent_register_creates_one_hub` in `bins/polyclaved/src/routes.rs`):** Synchronizes two `POST /api/sessions` requests for the same repository behind a `tokio::sync::Barrier` with no sleeps, and asserts both return HTTP 200 with identical JSON bodies and only one Hub row exists in `sessions`.

4. **`routes.rs` and `hub_api/http.rs`**
   - `register` in `bins/polyclaved/src/routes.rs` canonicalizes `repo_cwd` via `polyclave_os::canonical_real_path`, calls `app.store.project_hub(&repo, &input.name)`, and reads back the Hub session row to return the unchanged JSON shape.
   - `mesh_hub_session` in `bins/polyclaved/src/hub_api/http.rs` delegates to `store.project_hub(&repo_text, "Hub").map(|(id, _)| id)` (with `repo_text` already canonicalized via `polyclave_os::canonical_real_path` in `mesh_worker_run`), and `MESH_HUB_SESSION_NAME` is removed.
   - `mesh_dispatch_uses_the_project_hub` in `bins/polyclaved/src/hub_api/tests.rs` verifies a mesh `worker_run` for a repo with an existing Hub records both the Ticket and Run under that Hub and creates no second Hub session.

5. **Existing test updates (`PLAN-ISSUES.md`)**
   - All existing-test edits are recorded in `PLAN-ISSUES.md` under `## Batch 8 Task 1 — authorized existing-test changes`:
     - Version bump assertions (`10` -> `11`) in `crates/polyclave-store/src/role_presets.rs` (2 tests) and `crates/polyclave-store/tests/store.rs` (6 tests), preserving all upgrade and data-retention assertions.
     - Second Hub fixture `repo_cwd` adjustments (`repo` -> `repo-second` in `fts_multi_word_nul_safety_tag_bounds_and_hub_receipt_edge_cases`; `repo_cwd` -> `repo_cwd || '-second'` in `two_hub_sessions_with_the_same_request_id_get_two_remote_runs`), preserving the intended multi-Hub idempotency/FTS coverage while respecting the new per-repo unique index.
     - Expected default Hub name update (`Mesh remote` -> `Hub`) in `mesh_worker_run_and_run_status_work_end_to_end_through_dispatch_remote`.

6. **Windows compatibility**
   - No platform-specific code or non-portable path construction was introduced; `routes.rs` and `hub_api/http.rs` continue to use `polyclave_os::canonical_real_path`, and store changes operate purely on SQLite text columns.

## Verification

### Directly verified in this review
- `cargo fmt --all -- --check`: passed (exit 0).
- `cargo test --locked -p polyclave-store`: passed (10 unit tests in `src/lib.rs`, 53 integration tests in `tests/store.rs`, 0 failed).
- `cargo test --locked -p polyclaved --bin polyclaved concurrent_register_creates_one_hub`: passed (1 passed, 135 filtered out).
- `cargo test --locked -p polyclaved --bin polyclaved mesh_dispatch_uses_the_project_hub`: passed (1 passed, 135 filtered out).
- `cargo test --locked -p polyclaved --bin polyclaved two_hub_sessions_with_the_same_request_id_get_two_remote_runs`: passed (1 passed, 135 filtered out).

### Not run here (requires host / CI)
- `cargo clippy --locked --workspace --all-targets -- -D warnings`
- Full `cargo test --locked --workspace`
- `bash scripts/privacy-scan.sh`
- Native macOS and Windows CI
