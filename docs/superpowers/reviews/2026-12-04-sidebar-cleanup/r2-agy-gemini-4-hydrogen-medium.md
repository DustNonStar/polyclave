# Round-2 Review: Sidebar Cleanup (`dot/sidebar-cleanup`)

**Verdict:** APPROVE

**Branch head:** `be710a8` (base `2900cc8`; `2900cc8..HEAD` across 8 commits on `dot/sidebar-cleanup`)
**Scope reviewed:**
- `f83ecf4` `feat(store,daemon): persist hidden projects`
- `2f24589` `feat(ui): name colliding projects and hide projects from the sidebar`
- `9e8820f` `fix(ui): count only unresolved attention items`
- `18b689f` `docs(review): sidebar cleanup review (agy gemini-4-hydrogen-medium)`
- `be710a8` `fix(ui): refresh the review panel when a project is hidden and cover review nits`

**Work list:** `docs/superpowers/plans/2026-12-04-polyclave-v5-sidebar-cleanup.md`
**Round-1 report:** `docs/superpowers/reviews/2026-12-04-sidebar-cleanup/r1-agy-gemini-4-hydrogen-medium.md`

---

## Round-1 Findings Verification

| Round-1 Finding | Fixed? | Evidence (`path:line`) |
|---|---|---|
| `[medium]` `hideProject` updated only the sidebar, leaving Review tab and subtab badges stale (`apps/polyclave-app/ui/src/app.ts:81`) | Yes | `apps/polyclave-app/ui/src/app.ts:78-84` now calls `act.rerender()` (`app.ts:81`), which calls `renderSidebar`, `renderChat`, `renderModelSelect`, `renderStatus`, and `renderInspector` (`app.ts:65-68`), refreshing the Review tab and subtab badges immediately. |
| `[nit]` `projectsSection` omitted hidden paths that had no active hub session (`apps/polyclave-app/ui/src/views/settings.ts:466`) | Yes | `apps/polyclave-app/ui/src/views/settings.ts:465-482` builds `sessionRepos` from `new Set(hubSessions().map(s => s.repo_cwd))` (`settings.ts:466`) and appends `S.hiddenProjects.filter(repo => !sessionRepos.includes(repo)).sort()` (`settings.ts:467`), so no path appears twice. Clicking Show calls `act.hideProject(repo, !hidden)` (`settings.ts:475`), which updates `S.hiddenProjects` from `PUT /api/settings/hidden-projects` and redraws `#set-projects` in place, removing the orphan row once shown. |
| `[nit]` `sidebar-cleanup.mjs` did not exercise collapse interaction, 3-segment/backslash label edge cases, or older-daemon `404` fallback (`apps/polyclave-app/ui/tests/sidebar-cleanup.mjs:52-66`) | Yes | `apps/polyclave-app/ui/tests/sidebar-cleanup.mjs:53-56` clicks `.project-head` twice and checks `getComputedStyle(e).display === 'none'` on `.project-body`. Lines `74-85` test an orphan hidden path (`/orphan/repo`) with no session in Settings → Projects and verify clicking Show removes it. Lines `87-100` open a fresh page with `oldDaemon = true` (`GET /api/settings/hidden-projects` → `404`) and 3-segment/backslash paths (`/alpha/shared/repo`, `/beta/shared/repo`, `\gamma\shared\repo`, `/work/polyclave`), asserting the rendered labels `['alpha/shared/repo', 'beta/shared/repo', 'gamma/shared/repo', 'polyclave']` without weakening any existing assertion. |
| `[nit]` `attention-count.mjs` did not exercise hidden-project council exclusion (`apps/polyclave-app/ui/tests/attention-count.mjs:75-88`) | Yes | `apps/polyclave-app/ui/tests/attention-count.mjs:90-99` sets `includeHiddenCouncil = true` (mocking `/api/councils` to return `[c1, c2]` with `c2.repo_cwd === '/scratch/repo'`) and reloads the page (`page.goto`) for `hidden = true` (`#needs-count` = `10`, council badge `'1'`) and `hidden = false` (`#needs-count` = `13`, council badge `'2'`). Reloading on each iteration ensures the council list is freshly fetched rather than stale, and no existing assertions were weakened. |
| `[nit]` `DESIGN.md:654` had leftover Task 2 phrasing (`"Task 3 completes the count rules."`) | Yes | `DESIGN.md:654-656` now reads: `"Hiding is host-owned presentation state, reversible in Settings → Projects. It never deletes sessions, Tickets, Runs or history. The attention count and its badges exclude resolved failures, superseded gates and hidden projects; the Review browsers keep every item."` |

---

## New Findings

None.

---

## Full-Scope Checklist

1. **Unique project labels & `title`:** `uniqueProjectLabels` (`apps/polyclave-app/ui/src/state/store.ts:63-83`) splits on `/` and `\`, keeps unique basenames short, widens colliding groups segment by segment, deduplicates identical paths, and falls back to the full path if still ambiguous at the root. `apps/polyclave-app/ui/src/views/sidebar.ts:47,52` sets `title: repo` on `.project-head` and renders `labels.get(repo) ?? repo`.
2. **Host-persisted, reversible hiding:** `crates/polyclave-store/src/hidden_projects.rs` + `crates/polyclave-store/src/writer.rs:140` + `bins/polyclaved/src/hub_api/http.rs` persist `hidden_projects` without touching sessions, Tickets, Runs, or attempts. `apps/polyclave-app/ui/src/views/sidebar.ts:28,79` filters `visibleHubSessions()` and wires `.project-hide`; `apps/polyclave-app/ui/src/views/settings.ts:463-484` lists both session repos and orphan hidden repos with reversible Show/Hide toggles.
3. **Attention count selectors:** `needsReview`, `awaitingCouncils`, `attentionPrGates`, and `totalNeedsCount` (`apps/polyclave-app/ui/src/state/store.ts:88-103`) implement the three selectors, exclude hidden projects by exact `repo_cwd` (keeping unattributed PR gates whose Run is missing from `S.runs`), and drive both `#needs-count` and the Review subtab badges.
4. **Invariants & constraints:** `git diff 2900cc8..HEAD -- Cargo.toml Cargo.lock` is empty (no new dependencies); `crates/polyclave-store/src/writer.rs:120-147` leaves `PRAGMA user_version` unchanged; `crates/polyclave-store/tests/store.rs` and `bins/polyclaved/src/hub_api/tests.rs` only add new tests without modifying existing ones.

---

## Verification Scope

**Verified by running commands:**
- `git diff --stat 2900cc8..HEAD` — 21 changed files (`825 insertions(+), 14 deletions(-)`), including the two review reports and work list; `git show --stat be710a8` — 5 files (`49 insertions(+), 5 deletions(-)`).
- `git diff 2900cc8..HEAD -- Cargo.toml Cargo.lock` — empty (no dependency changes).
- `node --check apps/polyclave-app/ui/tests/sidebar-cleanup.mjs && node --check apps/polyclave-app/ui/tests/attention-count.mjs` — exited `0`.
- `cargo test --locked --offline -p polyclave-store` — 10 unit tests passed (`0 failed`), 56 integration tests in `crates/polyclave-store/tests/store.rs` passed (`0 failed`), including `hidden_projects_round_trip`, `hidden_projects_survive_reopen`, and `hiding_a_project_keeps_its_sessions_and_runs`.
- `cargo test --locked --offline -p polyclaved hidden_projects` — 2 tests passed (`0 failed`; 136 filtered out in unit tests): `hub_api::tests::hidden_projects_round_trip_route` and `hub_api::tests::hidden_projects_refuse_paths_that_cannot_match`. (An earlier full `cargo test --locked --offline -p polyclaved` run was cancelled after observing two unrelated `hub_api::tests` failures in this sandbox: `completion_sink_offers_gate_once_per_settled_run` and `pr_gate_revision_turns_a_verified_run_into_a_new_attempt_with_its_own_receipt`.)

**Verified by reading only (not run here):**
- `tsc --noEmit`, `npm run build`, and `npm run test:browser` under `apps/polyclave-app/ui` could not run in this sandbox because `apps/polyclave-app/ui/node_modules` is absent.
- Inspected `apps/polyclave-app/ui/src/app.ts`, `apps/polyclave-app/ui/src/views/settings.ts`, `apps/polyclave-app/ui/src/views/sidebar.ts`, `apps/polyclave-app/ui/src/state/store.ts`, `apps/polyclave-app/ui/tests/sidebar-cleanup.mjs`, `apps/polyclave-app/ui/tests/attention-count.mjs`, `crates/polyclave-store/src/writer.rs`, `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `DESIGN.md`, and `PLAN-ISSUES.md` directly.
