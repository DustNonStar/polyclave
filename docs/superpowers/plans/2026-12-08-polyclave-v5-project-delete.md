# Polyclave v5 — 8.3 Delete a project

**Goal:** delete every Polyclave record and Polyclave-owned file of one project, refusing while it has live work, never touching the user's repository, and working when the repository path no longer exists (spec decision 49).

**Spec:** roadmap section "Batch 8.3"; decision 49 (approved by the user 2026-12-05).

- **Base:** latest `main`, on `lead/project-delete`. Tasks run in order, each on top of the previous.
- **Dispatch:** each Task is one Worker Run (`codex` / `gpt-6.1-terra`; D1 and D2 `high`, D3 `medium`); one `review_only` Run for the job (`agy` / `gemini-4-hydrogen-medium`). Paste the fixed block from `scripts/lead/README.md` ("A Run") into every Run. One Ticket for the whole job, 6 Runs (3 Tasks, 1 review, 2 fixes).
- **Ticket paths:** `crates/polyclave-store/src`, `crates/polyclave-store/tests`, `crates/polyclave-core/src`, `crates/polyclave-hub/src`, `bins/polyclaved/src`, `bins/polyclaved/tests`, `crates/polyclave-proto/src`, `apps/polyclave-app/ui/src` (including `src/generated/proto.ts`), `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json` (only to add tests to `test:browser`), `DESIGN.md`, `PLAN-ISSUES.md`.
- **Gates:** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; under `apps/polyclave-app/ui`: `npx tsc --noEmit`, `npm run build`, `npm run test:browser`; `bash scripts/privacy-scan.sh` prints `clean`; native macOS and Windows CI.
- **Hand check (merge reviewer):** Settings → Projects at 1440 and 375, overflow check at 375; then delete `p0b3-bash`, `p0b3-gh` and `p0b4-free` through the UI, restart the daemon, and confirm the startup log no longer has a worktree-check failure for them.

## Global constraints

- No new dependencies. No schema change other than what D1 states (no new columns, no changed CHECKs).
- Production code never runs git against, reads or writes the user's repository, its branches or its remote during a delete.
- No test goes into `bins/polyclaved/src/hub_api/tests.rs` (size limit); daemon tests go in a new file.
- Every new test fails on the `main` it starts from; the report says how that was checked.

### Up-front test authorizations (AGENTS.md rule 4)

The commit body must name each test it changes and give the reason. No assertion may be removed or loosened.
- `apps/polyclave-app/ui/tests/hidden-projects.mjs`, `tests/sidebar-cleanup.mjs`: selector or fixture changes forced by the new Settings → Projects markup, and a fake-API handler for the delete route.
- `apps/polyclave-app/ui/tests/i18n-zh-cn.mjs`: add the new strings to its fixture or expected key list.
- Any store test that lists the tables a migration must keep (for example `migration_merges_duplicate_hubs`): not expected to change. If one must change, stop and report.

### Impact scan

**Tables to delete for the project, and how each row is reached:**

| Reached via | Tables |
|---|---|
| `repo_cwd` | `sessions` (Hub, manager, worker), `tickets`, `runs`, `memory_items` (scope `project`), `councils`, `admission_policies`, `project_settings`, `project_branch_cleanups`, `merge_branch_cleanups`, `hidden_projects` |
| session | `hub_provider_threads`, `messages`, `turns`, `hub_input_requests`, `hub_thread_ack`, `remote_dispatches` |
| message | `hub_api_replay`, `tickets.basis_msg_id` |
| turn | `hub_input_recovery`, `hub_turn_profiles`, `events`, `results`, `turns.parent_turn_id` |
| Run | `attempts`, `results`, `hub_consumed_receipts`, `mesh_admissions`, `run_publish_origins`, `test_results`, `pr_gates`, `memory_items` (scope `run`, via `source_run_id`) |
| Ticket | `councils.ticket_id`, `pr_gate_fix_commits` |
| gate | `pr_reviews`, `pr_gate_checks`, `pr_gate_fix_commits`, `merge_branch_cleanups.gate_id` |
| council | `council_proposals`, `council_checkpoints` |
| triggers | `memory_items_fts` follows the deletes through its triggers |

**Tables needing a rule:**
- **Global `memory_items`:** keep the row; set its `source_run_id`, `source_turn_id` and `supersedes_id` to NULL where they point into this project.
- **`change_log`:** delete this project's rows (it has no foreign key), as in point 3.

**Tables to keep:**
- **Keyed by repository slug (shared by every clone of a repository):** `repo_scm_settings`, `scm_observer_cursors`, `scm_review_cursors`.
- **Global:**
  - `provider_profiles`, `host_pause_state`, `host_codex_settings`;
  - `review_policy`, `role_presets`;
  - `local_run_settings` and `local_run_disk_settings` (created in `crates/polyclave-core/src/runs.rs:39,189`, outside the store crate);
  - the stage3 and stage4 tables.
- **`mesh_nodes.allowed_repos`** is node configuration, so it stays.

**Files:**
- **Mirror:** `<state>/mirrors/<sha256(repo path)[..16]>.git` (`crates/polyclave-core/src/mirror.rs:205`). It must be computed from the stored `repo_cwd`, because the repository path may no longer exist.
- **Worktrees:** `<state>/worktrees/<run>-a<n>` (`crates/polyclave-core/src/worktree.rs:239`, `runs.rs:239`), plus `attempts.worktree_path`.
- **Not verified:** whether `staging/`, `commit-stage/` or per-Run Worker homes hold per-Run files. Task D2 has to check and report.

**Startup log:** the failing check is at `crates/polyclave-hub/src/branch_cleanup.rs:1465`.

**Main tests that could conflict:**
- **No conflict:** the store tests `hidden_projects_round_trip`, `hidden_projects_survive_reopen` and `migration_merges_duplicate_hubs` (`crates/polyclave-store/tests/store.rs:14,57,1641`). They cover migration only and the new code is additive.
- **Could need a change:**
  - `tests/hidden-projects.mjs` and `tests/sidebar-cleanup.mjs`: the Settings → Projects markup and the fake API.
  - `tests/i18n-zh-cn.mjs`: new strings.
  - I haven't read these files line by line, so the work list authorizes the change class up front.
- **Size limit:** nothing goes into `bins/polyclaved/src/hub_api/tests.rs`.

---

### Task D1: `Store::delete_project` in one transaction

Commit `feat(store): delete every record of one project in one transaction`.

- `Store::delete_project(repo_cwd: &str) -> Result<DeletedProject>` on the single writer, in one transaction. It returns the deleted Run IDs and attempt worktree paths, for D2's file cleanup.
- Collect the project's session, Ticket, Run, attempt, turn, message, gate and council IDs first, then delete children before parents in an order that satisfies every foreign key. The test enables `PRAGMA foreign_keys`.
- Global `memory_items`: keep the row; set `source_run_id`, `source_turn_id` and `supersedes_id` to NULL where they point into the project.
- `change_log`: delete rows whose `entity_id` belongs to the project, then append one `project_deleted` entry carrying `repo_cwd`.
- Keep the slug-keyed tables, the global tables and other projects' rows.
- `Store::project_live_work(repo_cwd) -> Option<LiveWork>`: a non-terminal Run, a running Hub turn, a non-terminal PR gate, or a council that is `running` or `awaiting_user`. `delete_project` checks it inside the same transaction and returns a typed refusal.
- Tests (new `crates/polyclave-store/tests/project_delete.rs`):
  - **No residue:** build two projects with at least one row in every table of the scan for each. Delete one. Enumerate every table from `sqlite_master` at test time; for each project-tied table, assert zero rows reachable from the deleted project and an unchanged row count for the other. The test fails if a table appears in `sqlite_master` that is neither in the "deleted" list nor in the "kept" list, so a future table can't be silently skipped.
  - The FTS search no longer finds the deleted project's memory text; global memory survives with NULL source references.
  - Each live-work kind refuses with nothing deleted.
  - Deleting an unknown `repo_cwd` is an error and changes nothing.

### Task D2: daemon route and file cleanup

Commit `feat(daemon): delete a project and its Polyclave-owned files`.

- Route `POST /api/settings/projects/delete` with `{ repo_cwd }`. Local token only; a paired-device token gets 403. Live work gives 409 with the reason; an unknown project gives 404.
- After the store commit:
  - drop any in-memory Hub/session state for the deleted sessions;
  - remove the mirror (the `MirrorManager` path from the stored `repo_cwd`, without canonicalizing a path that may be gone) and every returned worktree path, using the existing safe-removal helpers;
  - remove only paths under the state root.
- File cleanup failures are logged and reported in the response; they don't roll back the store.
- The Worker checks `staging/`, `commit-stage/` and any per-Run Worker home for per-Run files, removes those keyed by the deleted Run IDs, and lists what it found in the report.
- Never touch Hub homes (`<state>/hub-homes/<vendor>`).
- The one-time branch-cleanup check (`crates/polyclave-hub/src/branch_cleanup.rs:1465`) no longer visits a deleted project.
- Tests (new file under `bins/polyclaved/tests` or a new module beside `hub_api`, not `hub_api/tests.rs`). Each test fails on `main` because the route is missing:
  - Register two projects through the real registration path, create a Ticket, a Run with an attempt and worktree, and memory in each, then delete one through the route. Assert:
    - zero rows in every project-tied table for it;
    - unchanged rows for the other;
    - its mirror and worktree are gone and the other's remain;
    - the user's scratch repository and its refs are byte-for-byte unchanged.
  - The same delete after the scratch repository directory has been removed.
  - A paired-device token gets 403.
  - Live work gets 409 with nothing removed.
  - After restarting the store or daemon, no worktree-check log line for the deleted project.

### Task D3: Settings → Projects confirm flow

Commit `feat(ui): delete a project from Settings with a confirm step`.

- Add the lines for UI Runs (tsc if node_modules exists, cite where each API or proto property is declared, test harness rules, textContent, no fixed sleeps, container before absence).
- Each project row in Settings → Projects gets "Delete" (hidden projects too).
- The confirm step:
  - names the project and its path;
  - says that every Polyclave record, mirror and worktree is deleted and that the repository is not touched;
  - needs a second click on a clearly destructive button.
- Cancel changes nothing.
- On 409 show the reason; on success the project leaves the sidebar, the Global Hub overview and Settings without a reload. The selection then moves to a visible session, else the Global Hub.
- Add zh-CN strings.
- Add the client method in `src/api/client.ts`; a proto DTO only if needed (then regenerate `proto.ts`).
- Tests (new `tests/project-delete.mjs`, registered in `test:browser`, at 1440 and 375):
  - cancel sends no request;
  - confirm sends one request with the right `repo_cwd` and the project disappears from the sidebar and overview;
  - a 409 shows its reason and keeps the project;
  - at 375 the dialog and its buttons fit without horizontal overflow.
- Add a short section to `DESIGN.md` on destructive confirms.
