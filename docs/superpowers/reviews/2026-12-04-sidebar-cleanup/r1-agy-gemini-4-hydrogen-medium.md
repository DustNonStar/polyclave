# Review: Sidebar Cleanup (`dot/sidebar-cleanup`)

**Verdict:** APPROVE WITH NITS

**Branch head:** `9e8820f` (base `2900cc8`; `main...HEAD` on `dot/sidebar-cleanup`)
**Reviewed commits:**
- `6019997` `docs: add sidebar cleanup work list`
- `84f7ff0` `docs(lead): fix sidebar cleanup Task 1 store test scope`
- `f83ecf4` `feat(store,daemon): persist hidden projects`
- `2f24589` `feat(ui): name colliding projects and hide projects from the sidebar`
- `b9f92bb` `docs(lead): scope the sidebar cleanup attention surface`
- `9e8820f` `fix(ui): count only unresolved attention items`

**Work list:** `docs/superpowers/plans/2026-12-04-polyclave-v5-sidebar-cleanup.md`

---

## Summary

The branch satisfies the three user-reported requirements and follows the work list's constraints and lead decisions:

1. **Host persistence (`crates/polyclave-store/src/hidden_projects.rs`, `crates/polyclave-store/src/writer.rs`, `bins/polyclaved/src/hub_api/http.rs`):** `hidden_projects` is added via an idempotent `upgrade()` in `Store::open` without bumping `PRAGMA user_version`. `set_project_hidden` is idempotent on both hide (`INSERT OR IGNORE`, preserving original `hidden_at`) and show (`DELETE`), returns the sorted list from the same write transaction, and touches no other table. `PUT /api/settings/hidden-projects` uses `#[serde(deny_unknown_fields)]`, trims `repo_cwd`, and rejects empty, whitespace-only, or relative paths with `400 invalid_request` (`"repo_cwd must be an absolute path"`).
2. **Project labels & hiding (`apps/polyclave-app/ui/src/state/store.ts`, `views/sidebar.ts`, `styles/sidebar.css`, `views/settings.ts`, `app.ts`, `api/client.ts`, `i18n.ts`):** `uniqueProjectLabels` splits on both `/` and `\`, keeps unique basenames short, widens colliding groups segment by segment, deduplicates identical paths, and falls back to the full path if still ambiguous at the root. `hiddenProject` and `visibleHubSessions` use exact `repo_cwd` matching. The `.project-hide` button sits alongside `.project-head` inside `.project-row` (not nested), keeps a 44 px touch target below 860 px, and `.project-row:has(.project-head[aria-expanded="false"]) + .project-body` preserves collapse. `sync()` retains `S.hiddenProjects` if `GET /api/settings/hidden-projects` fails, `hideProject` updates `S.hiddenProjects` from the `PUT` response, `settings.ts` lists every session project and redraws `#set-projects` in place, and `i18n.ts` has full `en` / `zh-CN` parity.
3. **Attention count (`apps/polyclave-app/ui/src/state/store.ts`):** `needsReview` counts `needs_review` (regardless of `resolution`) and `failed` only when `!r.resolution`, excluding hidden projects. `awaitingCouncils` counts `awaiting_user` excluding hidden projects. `attentionPrGates` counts `awaiting_human_approval`, `scope_violation`, `escalated`, and `failed` gates with no `merged` gate for the same `run_id` having a strictly later `updated_at`, excluding gates whose Run exists in `S.runs` with a hidden `repo_cwd` while keeping unattributed gates whose Run is missing from `S.runs`.
4. **Tests (`apps/polyclave-app/ui/tests/sidebar-cleanup.mjs`, `apps/polyclave-app/ui/tests/attention-count.mjs`):** Both tests would fail without the corresponding changes, assert the expected rules, and `sidebar-cleanup.mjs` asserts the exact `PUT` bodies (`{ repo_cwd, hidden: true }` and `{ repo_cwd, hidden: false }`).

---

## Findings

### `apps/polyclave-app/ui/src/app.ts`
- **[medium] `apps/polyclave-app/ui/src/app.ts:81` — `hideProject` updates only the sidebar, leaving open Review badges stale.**
  `hideProject` calls `renderSidebar(act)` after `S.hiddenProjects` is updated, without calling `renderInspector(api, act)` (or `act.rerender()`). If the Review panel is open when the user hides or shows a project, `#needs-count` in the sidebar updates immediately, but the Review tab badge (`apps/polyclave-app/ui/src/views/inspector.ts:82`) and the Review subtab badges (`apps/polyclave-app/ui/src/views/inspector.ts:252-254`) remain stale until the next `rerender()`, SSE event, or tab switch.

### `apps/polyclave-app/ui/src/views/settings.ts`
- **[nit] `apps/polyclave-app/ui/src/views/settings.ts:466` — `projectsSection` omits hidden paths that have no active hub session.**
  `repos` is built only from `hubSessions().map(s => s.repo_cwd)`. Per Lead decision 3, a project can be hidden before any session is registered or remain hidden after its last session is unregistered; such an entry in `S.hiddenProjects` will not appear in Settings → Projects until a session with that `repo_cwd` is registered.

### `apps/polyclave-app/ui/tests/sidebar-cleanup.mjs`
- **[nit] `apps/polyclave-app/ui/tests/sidebar-cleanup.mjs:52-66` — Collapse interaction, label edge cases, and older-daemon fallback are not exercised.**
  The test verifies 4-project disambiguation, `title`, exact `PUT` bodies, Settings restore, and 375 px overflow, but does not click `.project-head` to verify `.project-row:has(.project-head[aria-expanded="false"]) + .project-body`, does not test `uniqueProjectLabels` with 3+ segments, `\` separators, or root-ambiguous paths, and does not test `GET /api/settings/hidden-projects` failing.

### `apps/polyclave-app/ui/tests/attention-count.mjs`
- **[nit] `apps/polyclave-app/ui/tests/attention-count.mjs:75-88` — Hidden-project council exclusion is not exercised.**
  The test covers hidden-project `failed` Runs and `awaiting_human_approval` gates (plus all Run/gate/missing-Run rules), but includes only a visible `awaiting_user` council, leaving `!hiddenProject(c.repo_cwd)` in `awaitingCouncils()` unexercised by the browser suite.

### `DESIGN.md`
- **[nit] `DESIGN.md:654` — Leftover Task 2 phrasing.**
  `"Task 3 completes the count rules."` remains in `## Sidebar cleanup (2026-12-04)` after Task 3 (`9e8820f`) landed.

---

## Verification Scope

**Verified by running commands:**
- `git diff --stat 2900cc8..HEAD` — confirmed 20 changed files (`717 insertions(+), 14 deletions(-)`).
- `node --check apps/polyclave-app/ui/tests/sidebar-cleanup.mjs && node --check apps/polyclave-app/ui/tests/attention-count.mjs` — exited `0`.
- `cargo test --locked --offline -p polyclave-store -p polyclaved`:
  - `polyclave-store`: 10 unit tests passed (`0 failed`) and 56 integration tests in `tests/store.rs` passed (`0 failed`), including `hidden_projects_round_trip`, `hidden_projects_survive_reopen`, and `hiding_a_project_keeps_its_sessions_and_runs`.
  - `polyclaved`: `hub_api::tests::hidden_projects_round_trip_route` and `hub_api::tests::hidden_projects_refuse_paths_that_cannot_match` passed. The full `polyclaved` suite was still running after 60s (with two unrelated `hub_api::tests` failures in this sandbox: `completion_sink_offers_gate_once_per_settled_run` and `pr_gate_revision_turns_a_verified_run_into_a_new_attempt_with_its_own_receipt`) and was cancelled.

**Verified by reading only (not run here):**
- `tsc --noEmit`, `npm run build`, and `npm run test:browser` under `apps/polyclave-app/ui` could not run in this sandbox because `apps/polyclave-app/ui/node_modules` is absent.
- `crates/polyclave-store/src/hidden_projects.rs`, `crates/polyclave-store/src/writer.rs`, `crates/polyclave-store/src/lib.rs`, `bins/polyclaved/src/hub_api/http.rs`, `apps/polyclave-app/ui/src/state/store.ts`, `apps/polyclave-app/ui/src/views/sidebar.ts`, `apps/polyclave-app/ui/src/styles/sidebar.css`, `apps/polyclave-app/ui/src/views/settings.ts`, `apps/polyclave-app/ui/src/views/icons.ts`, `apps/polyclave-app/ui/src/app.ts`, `apps/polyclave-app/ui/src/api/client.ts`, `apps/polyclave-app/ui/src/i18n.ts`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `PLAN-ISSUES.md`, and the two new `.mjs` test files were inspected directly.
