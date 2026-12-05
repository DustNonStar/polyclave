# Polyclave v5 — sidebar cleanup: unique project labels, hidden projects, and an honest "Needs you" count

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** the left sidebar must say which project is which, let the user put a hand-check scratch project away without losing anything, and stop counting work that is already finished. Three reported symptoms: three projects all named `repo`, a "Needs you" badge stuck at 82, and no way to hide a project.

**Architecture:** the hidden-project flag is host state, so it lives in `polyclave-store` behind two routes in `bins/polyclaved/src/hub_api/http.rs`; labels and counting are client-side derivations in `apps/polyclave-app/ui/src`. Nothing about hiding touches sessions, Tickets, Runs, turns, gates or history.

**Tech Stack:** Rust (axum, rusqlite), TypeScript (`tsc`, no framework), Playwright browser tests.

**Spec:** `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` (presentation state only; no spec decision changes). Roadmap: `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`.

- **Base:** `dot/sidebar-cleanup`, created from `main` at `2900cc8` and carrying this work list.
- **Dispatch:** Task 1 → Task 2 → Task 3, one Run each, `codex` / `gpt-6.1-terra` / effort `medium`; one review Run at the end, `agy` / `gemini-4-hydrogen-medium`. Task 2 starts from Task 1's commit and Task 3 from Task 2's, because all three touch `apps/polyclave-app/ui/src`; running them in parallel would collide.
- **Ticket paths (every Task):** `crates`, `bins`, `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `PLAN-ISSUES.md`.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; under `apps/polyclave-app/ui`: `npx tsc --noEmit`, `npm run build`, `npm run test:browser`; `bash scripts/privacy-scan.sh` must print `clean`; native macOS and Windows CI on the final branch head.

## Global Constraints

- Batch 3 Hard rules 1–6 and the Batch 5/6B added rules apply unchanged (`2026-12-01-polyclave-v5-batch6.md`, "Hard rules"): a refusal states its cause; an existing test changes only where a Task names it, recorded in `PLAN-ISSUES.md` with the old and new assertion.
- **Hiding is presentation state.** No route, job or migration may delete, resolve, archive or rewrite a session, Ticket, Run, attempt, turn, gate, message or memory row because a project is hidden.
- **One predicate set.** The sidebar total, the Review subtab badges and the "Needs you" navigation read the same three selectors and always agree with each other. The Review *browsers* (the Run, council and PR Gate pickers in `views/inspector.ts`) are not attention lists: they keep every item, hidden projects' included, so work stays reachable when its project is hidden.
- **Exact match.** A hidden project is matched by the exact `repo_cwd` string the sessions table stores (canonical, as `register` writes it). No prefix, glob or case folding.
- **No new dependencies**; no new `PRAGMA user_version` (the store uses an idempotent additive `upgrade`, as `repo_scm` and `scm_cursors` do).
- **i18n:** every new key exists in both `en` and `zh-CN` in `apps/polyclave-app/ui/src/i18n.ts`; `zhCN` stays a complete `Record<Key, string>` (a missing key fails `tsc`).
- macOS-only code under `#[cfg(target_os = "macos")]`; build paths segment by segment (`docs/LESSONS.md` 34).
- Reviews and reports use repository-relative paths only: no local absolute paths, no `file://` links (`docs/LESSONS.md` 35).
- Every AI agent adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38); never invent an address.

## Lead decisions taken in this plan (detail level; the user may overrule)

1. **Hidden projects are stored host-side** in a new table `hidden_projects(repo_cwd TEXT PRIMARY KEY, hidden_at TEXT NOT NULL)`, created by an idempotent `upgrade()` module next to `repo_scm::upgrade` in `Store::open`, not by a `user_version` bump. A bump would force a rebuild of every existing ledger for one boolean; the additive path is what `repo_scm_settings` and `scm_cursors` already do.
2. **One route pair:** `GET /api/settings/hidden-projects` returns the hidden `repo_cwd`s; `PUT /api/settings/hidden-projects` takes `{repo_cwd, hidden}` and returns the full list. Returning the whole list means the client never merges two responses to learn the truth.
3. **Refuse only what cannot match:** empty or whitespace-only `repo_cwd`, and a `repo_cwd` that is not absolute, are `400 invalid_request` with the reason in the message. An absolute path with no session is accepted: a project can be hidden before it is registered, and unregistering the last session of a hidden project must not silently drop the setting.
4. **Labels widen only where they collide.** For each basename shared by two or more projects, add parent segments until the labels are unique *within that group* (`p0b3-bash/repo`, `p0b3-gh/repo`, `p0b4-free/repo`); if the group is still ambiguous at the filesystem root, use the full path. A project whose basename is unique keeps the plain basename. Every project head keeps the full `repo_cwd` in `title`.
5. **The hide control is in the row, not behind a menu:** an eye-off icon button next to the project head (32 px hit area, 44 px on touch widths), plus a Show/Hide button per project in Settings → Projects. No context menu, no swipe, no long press.
6. **Hiding never changes the selection.** The open pane keeps working; the project reappears from Settings. Hiding is reversible and says so in the Settings row.
7. **Hidden projects are excluded from the attention surface** — the total, the Review subtab badges and the "Needs you" navigation. The Review browsers keep listing every item: a hidden project must not become unreachable, and "hidden" means "stop nagging me", not "lose my history". A badge that says 23 while the same selector's list shows 82 rows is the bug this task fixes.
8. **A failed gate is superseded only by a `merged` gate for the same run with a strictly later `updated_at`.** A later *failed* or *paused* gate proves the gate still needs a person; only a merge proves the work landed.
9. **`needs_review` counts whether or not a resolution exists.** It is a live hand-off, not a failure; only `failed` loses its place once a resolution is recorded.

## Review Focus

1. Four projects, three of them named `repo`: the labels read `p0b3-bash/repo`, `p0b3-gh/repo`, `p0b4-free/repo` and `polyclave`; every head's `title` is its full `repo_cwd`; no label is ellipsised at 375 px (Task 2 `sidebar-cleanup.mjs`).
2. Hiding one of them removes its section, drops the PROJECTS count by one, and leaves `GET /api/sessions` and `GET /api/runs` byte-identical in length; Settings still lists it and Show restores it (Task 1 store test, Task 2 browser test).
3. The local database's 82 becomes 23: 14 unresolved failed Runs, 6 `needs_review`, 0 councils, 2 `awaiting_human_approval`, and 1 `failed` gate whose run never merged (`gf410a66d` is superseded by `gdaf455a1` for `r34cca00f`; `g5175b1df` is not) (Task 3 `attention-count.mjs`).
4. A hidden project's failed Run and awaiting gate leave the count and come back when it is shown again (Task 3).
5. A `needs_review` Run with a resolution still counts; a `failed` Run with any resolution does not (Task 3).

---

### Task 1: Hide a project on the host

Commit `feat(store,daemon): persist hidden projects`.

**Files:**
- Create: `crates/polyclave-store/src/hidden_projects.rs`.
- Modify: `crates/polyclave-store/src/lib.rs` (module list, next to `mod repo_scm;`), `crates/polyclave-store/src/writer.rs` (`Store::open`, in the additive-upgrade block at lines 131–140, after `crate::repo_scm::upgrade(&migration)?;`), `bins/polyclaved/src/hub_api/http.rs` (router near `.route("/settings/repo-scm", …)` at line 136, and the handlers below `repo_scm_settings`).
- Test: `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces in `polyclave-store`:
  ```rust
  pub(crate) fn upgrade(db: &Connection) -> Result<()>;
  impl Store {
      pub fn list_hidden_projects(&self) -> Result<Vec<String>>;            // ordered by repo_cwd
      pub fn set_project_hidden(&self, repo_cwd: &str, hidden: bool) -> Result<Vec<String>>; // returns the list
  }
  ```
  `upgrade` runs `CREATE TABLE IF NOT EXISTS hidden_projects(repo_cwd TEXT PRIMARY KEY, hidden_at TEXT NOT NULL);` and nothing else. `set_project_hidden` inserts with `now()` when `hidden` is true (idempotent: a repeat keeps the original `hidden_at`) and deletes when false (idempotent: deleting a missing row succeeds). Both go through one `Store::write` so the returned list is read in the same transaction.
- Produces in `polyclaved`: `GET /api/settings/hidden-projects` → `Json<Vec<String>>`; `PUT /api/settings/hidden-projects` body `{"repo_cwd": String, "hidden": bool}` (`deny_unknown_fields`) → `Json<Vec<String>>`.

- [ ] **Step 1: Failing tests (store).**
  - `hidden_projects_round_trip`: empty list on a fresh store; hide `/tmp/a` and `/tmp/b` → both listed, sorted; hiding `/tmp/a` again leaves one row and the original timestamp; showing `/tmp/a` → only `/tmp/b`; showing `/tmp/b` twice → empty list, no error.
  - `hidden_projects_survive_reopen`: hide a path, drop the store, `Store::open` the same file, the path is still listed, and a second `open` does not fail on the existing table.
  - `hiding_a_project_keeps_its_sessions_and_runs`: start from the file's existing `fixture()` (a Hub, a Ticket, a Run and an attempt at `repo`), record `hub_tickets()` plus `SELECT COUNT(*)` for `sessions`, `tickets`, `runs` and `attempts` through `store.read`, hide `repo`, show `repo`, and assert every count is unchanged. `polyclave-store` cannot import `RunManager` (`polyclave-core` depends on it, not the reverse), so this test counts rows; the Run-level assertion belongs to `bins/polyclaved/src/hub_api/tests.rs` in Task 2's browser test, which reads `/api/runs` and `/api/sessions` over HTTP.
- [ ] **Step 2:** run them; they fail to compile.
- [ ] **Step 3:** implement the module, register the upgrade, add the two routes. The `PUT` handler trims the path, rejects empty and non-absolute (`400`, `invalid_request`, `"repo_cwd must be an absolute path"`), then returns the store's fresh list. `Store::set_project_hidden` itself accepts any non-empty string (the route owns the absolute-path rule), so the store tests can use the fixture's `repo`.
- [ ] **Step 4: Failing tests (daemon).** In `hub_api/tests.rs`, using `test_hub()` + `daemon_router`:
  - `hidden_projects_round_trip_route`: `GET` → `[]`; `PUT {"repo_cwd":"/tmp/one","hidden":true}` → 200 with `["/tmp/one"]`; a second `PUT` for `/tmp/two` → both; `PUT {"repo_cwd":"/tmp/one","hidden":false}` → `["/tmp/two"]`.
  - `hidden_projects_refuse_paths_that_cannot_match`: `""`, `"   "`, `"relative/repo"` → `400` with those exact messages; an unknown key in the body → `400`; a missing `hidden` → `400`.
- [ ] **Step 5:** implement; `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked -p polyclave-store -p polyclaved`; commit.

### Task 2: Unique project labels and the hide control

Commit `feat(ui): name colliding projects and hide projects from the sidebar`.

**Files:**
- Modify: `apps/polyclave-app/ui/src/state/store.ts` (`S`, `hubSessions`, `Actions`), `apps/polyclave-app/ui/src/app.ts` (`sync`, the `act` object near line 60), `apps/polyclave-app/ui/src/api/client.ts` (after `repoScmSettings`), `apps/polyclave-app/ui/src/views/sidebar.ts`, `apps/polyclave-app/ui/src/views/settings.ts` (a `projectsSection` and one `sections` entry in `openSettings`), `apps/polyclave-app/ui/src/views/icons.ts` (`paths`), `apps/polyclave-app/ui/src/styles/sidebar.css`, `apps/polyclave-app/ui/src/i18n.ts`, `apps/polyclave-app/ui/package.json` (`test:browser`), `DESIGN.md`.
- Test: `apps/polyclave-app/ui/tests/sidebar-cleanup.mjs` (new).

**Interfaces:**
- Produces in `state/store.ts`:
  ```ts
  export const S: { …; hiddenProjects: string[] };
  /** Enough trailing segments to make every colliding basename unique. */
  export function uniqueProjectLabels(paths: string[]): Map<string, string>;
  export const hiddenProject = (repo: string): boolean;
  export const visibleHubSessions = (): SessionDto[];
  export interface Actions { …; hideProject(repo_cwd: string, hidden: boolean): Promise<void> }
  ```
  `uniqueProjectLabels` splits on both `/` and `\` (the existing `basename` helper already does), groups by last segment, and for a group with more than one member grows the suffix one segment at a time until the members differ; if two members are the same path the map has one entry; if a group is still ambiguous when the shortest member runs out of segments, that member keeps the full path.
- Produces in `api/client.ts`: `hiddenProjects(): Promise<string[]>`, `setProjectHidden(repo_cwd: string, hidden: boolean): Promise<string[]>` (`PUT`, same path).
- Produces in `app.ts`: `sync()` loads `hiddenProjects` with the other settings and keeps `S.hiddenProjects` when the call rejects (a daemon older than this change); `hideProject` calls `api.setProjectHidden`, replaces `S.hiddenProjects` with the returned list, re-renders the sidebar and tells `settings.projectHidden`/`settings.projectShown`.
- Sidebar: the project row becomes `<div class="project-row">` holding the existing `<button class="project-head">` (now with `flex: 1`, and `title` = full `repo_cwd`) and a new `<button class="project-hide" aria-label=… title=…>` with `icon('eyeOff')`; a click calls `act.hideProject(repo, true)` and must not toggle the collapse. The PROJECTS count is the number of visible projects.

- [ ] **Step 1: Failing browser test.** `tests/sidebar-cleanup.mjs`, modelled on `tests/needs-you-approval-first.mjs` (mock `**/api/*`, `sessionStorage` token of 32 `f`s, `127.0.0.1:4310`):
  - Four sessions: `polyclave` at `/work/polyclave`, and three Hubs at `/scratch/p0b3-bash/repo`, `/scratch/p0b3-gh/repo`, `/scratch/p0b4-free/repo`.
  - At 1440: `.project-head .name` texts are exactly `polyclave`, `p0b3-bash/repo`, `p0b3-gh/repo`, `p0b4-free/repo`; each head's `title` is its full path; `#project-count` is `4`.
  - Hiding: click the hide button in the `p0b3-gh/repo` row; the mock records `PUT /api/settings/hidden-projects` with `{"repo_cwd":"/scratch/p0b3-gh/repo","hidden":true}` and answers `["/scratch/p0b3-gh/repo"]`; the row disappears, `#project-count` is `3`, `GET /api/sessions` was not re-posted and no `DELETE` was issued.
  - Settings: open Settings, section `set-projects` lists the hidden project with its full path and a Show button; clicking Show calls `PUT … {"hidden":false}` and the row returns in the sidebar behind the dialog.
  - At 375: repeat the label and hide checks; assert `document.documentElement.scrollWidth === 375`.
  - Print `sidebar-cleanup ok` and exit non-zero on any assertion.
- [ ] **Step 2:** add the test to `test:browser`; run it; it fails.
- [ ] **Step 3:** implement `uniqueProjectLabels` + `hiddenProjects` + `visibleHubSessions` + `hideProject`, the sidebar row and the eye-off icon, then the Settings section (title "Projects", one row per project: label, mono full path, "Shown"/"Hidden" state, and a `Show`/`Hide` button; a refusal prints under the row).
- [ ] **Step 4:** i18n keys, in both languages: `sidebar.hideProject`, `sidebar.projectHidden`, `settings.projects`, `settings.projectShown`, `settings.projectHidden`, `settings.showProject`, `settings.hideProject`, `settings.projectsHint`, `settings.projectPath`, `settings.projectVisible`, `settings.projectHiddenState`.
- [ ] **Step 5:** `DESIGN.md` — extend "### Navigation" with the project row (label rule, `title`, eye-off control, 44 px touch target) and append a `## Sidebar cleanup (2026-12-04)` section stating that hiding is presentation state, reversible from Settings, and never deletes.
- [ ] **Step 6:** `npx tsc --noEmit`, `npm run build`, `npm run test:browser`; commit.

### Task 3: An honest attention count

Commit `fix(ui): count only unresolved attention items`.

**Files:**
- Modify: `apps/polyclave-app/ui/src/state/store.ts` (`needsReview`, `awaitingCouncils`, `attentionPrGates`, `totalNeedsCount`, near lines 63–68), `apps/polyclave-app/ui/package.json`.
- Test: `apps/polyclave-app/ui/tests/attention-count.mjs` (new).

**Interfaces:**
- `needsReview()`: `status === 'needs_review'`, or `status === 'failed' && !resolution`.
- `awaitingCouncils()`: unchanged (`status === 'awaiting_user'`).
- `attentionPrGates()`: `awaiting_human_approval | scope_violation | escalated`, or `failed` with no `merged` gate for the same `run_id` whose `updated_at` is strictly later.
- All three drop items whose project is hidden: a Run by its `repo_cwd`, a council by its `repo_cwd`, a gate by the `repo_cwd` of its `run_id` (a gate whose Run is not in `S.runs` is kept — never hide what cannot be attributed).
- `totalNeedsCount()` stays the sum of the three lengths.

- [ ] **Step 1: Failing browser test** `tests/attention-count.mjs`, same mock shape, one session at `/work/polyclave` that stays visible plus a second hidden one at `/scratch/repo` (mock `GET /api/settings/hidden-projects` → `["/scratch/repo"]`). One fixture per rule, all in one page:
  - `failed` with `resolution: 'fail'` → not counted (this is the 58-of-72 case).
  - `failed` with `resolution: null` → counted.
  - `needs_review` with `resolution: 'accept'` → counted.
  - `awaiting_user` council → counted.
  - gate `awaiting_human_approval`, `scope_violation`, `escalated` → each counted.
  - gate `failed` at T, same run's gate `merged` at T+1h → not counted.
  - gate `failed` at T, same run's gate `pending` at T+1h → counted (a later failure proves the gate still needs a person).
  - gate `failed` at T, same run's gate `merged` at T−1h → counted (the merge came before the failure).
  - a `failed` gate with no other gate for its run → counted.
  - a hidden project's `failed` Run and `awaiting_human_approval` gate → not counted; `#needs-count` equals the expected total; then flip the mock's hidden list to `[]`, reload, and both are counted.
  - Assert the count equals `needsReview().length + awaitingCouncils().length + attentionPrGates().length` indirectly by clicking `#needs-you` and checking the Review subtab badges match the total. At 375 assert no horizontal overflow.
- [ ] **Step 2:** add the test to `test:browser`; run it; it fails.
- [ ] **Step 3:** implement the four selectors; run `npx tsc --noEmit`, `npm run build`, `npm run test:browser`; commit.

---

## Verification before the review Run

- `scripts/lead/gate.sh dot/sidebar-cleanup sidebar-cleanup`: FMT_OK, CLIPPY_OK, `failed 0`, PROTO_CONSISTENT, TSC_OK, BUILD_OK, browser exit 0.
- Hand check at 1440 and 375 on an isolated daemon (`POLYCLAVE_STATE_DIR`/`POLYCLAVE_PORT`/`POLYCLAVE_UI_DIR`), with the four project paths rewritten under `/tmp/polyclave-hc/sidebar-cleanup/` so no local user path reaches a screenshot; screenshots in `handcheck/sidebar-cleanup/`, numbers in `measurements.md`.
- Problem 3 of the request (stale items, PR gates awaiting approval) is **out of scope**: the lead lists what it would resolve and waits for the user.
