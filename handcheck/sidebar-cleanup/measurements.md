# Sidebar cleanup — hand check measurements

Measured 2026-12-04 on an isolated daemon built from `dot/sidebar-cleanup`
(`/tmp/polyclave-hc/sidebar-cleanup/target/debug/polyclaved`, `POLYCLAVE_PORT=4401`,
`POLYCLAVE_STATE_DIR=/tmp/polyclave-hc/sidebar-cleanup/state`,
`POLYCLAVE_UI_DIR` = the worktree's `apps/polyclave-app/ui/dist`), driving the real
browser build with Playwright (Chrome), viewports `1440 x 900` and `375 x 812`.

**Ledger:** a copy of the live local ledger, taken with SQLite's backup API. Every
`repo_cwd` was rewritten under `/tmp/polyclave-hc/sidebar-cleanup/fixtures/` and every
private repository slug was neutralised to `org/repo`, so no local user path and no
private repository name appears in a screenshot or in this file. The ledger holds
296 sessions (292 Runs: 75 failed, 61 of them with a resolution; 6 `needs_review`),
11 PR gates and 4 Hub projects — three of them with the basename `repo`.

## Item 1 — colliding project labels (1440)

| project `repo_cwd` (fixture) | label | `title` |
|---|---|---|
| `/tmp/polyclave-hc/sidebar-cleanup/fixtures/p0b3-bash/repo` | `p0b3-bash/repo` | full path |
| `/tmp/polyclave-hc/sidebar-cleanup/fixtures/p0b3-gh/repo` | `p0b3-gh/repo` | full path |
| `/tmp/polyclave-hc/sidebar-cleanup/fixtures/p0b4-free/repo` | `p0b4-free/repo` | full path |
| `/tmp/polyclave-hc/sidebar-cleanup/fixtures/polyclave` | `polyclave` | full path |

- `#project-count` = `4`; `#needs-count` = `23`.
- No label overflows its box (`scrollWidth <= clientWidth` for all four).
- Screenshot: `item1-desktop-labels.jpg`.

## Item 2 — hiding one project (1440)

- Clicking the eye-off button in the `p0b4-free/repo` row sends
  `PUT /api/settings/hidden-projects` with `{"repo_cwd":"/tmp/polyclave-hc/sidebar-cleanup/fixtures/p0b4-free/repo","hidden":true}`
  and the daemon answers with the new list `["/tmp/polyclave-hc/sidebar-cleanup/fixtures/p0b4-free/repo"]`.
- The row disappears; `#project-count` = `3`; `#needs-count` drops `23 -> 15`
  (that project held 8 attention items: unresolved Runs plus a gate).
- `GET /api/sessions` returned 296 rows and `GET /api/runs` 292 rows both before and
  after hiding, so nothing was deleted or rewritten.
- Screenshot: `item2-desktop-one-hidden.jpg`.

## Item 3 — Settings → Projects (1440)

- The section lists all four projects, including the hidden one, each with its label,
  its full path in mono, its state (`Shown` / `Hidden`) and a `Hide` / `Show` button.
- Pressing `Show` on the hidden row sends `{"hidden":false}`, the row disappears from
  the Settings list's hidden state, and the project returns to the sidebar:
  `#project-count` back to `4`, `#needs-count` back to `23`.
- Screenshot: `item3-desktop-settings-projects.jpg`.

## Item 4 — shown again (1440)

- Sidebar is back to four projects with the same labels and the same badge
  `#needs-count` of `23`. Screenshot: `item4-desktop-shown-again.jpg`.

## Item 5 — the honest count (1440)

- The badge is `#needs-count = 23`, and the Review subtabs read `Runs 20`,
  `Council` (no badge, 0) and `PR Gates 3` — 23 in total, from the same three selectors.
- On the same ledger the old rule counts 85: 81 Runs (`6 needs_review` + `75 failed`)
  plus 4 gates (`2 awaiting_human_approval` + `2 failed`). The new rule counts 23:
  20 Runs (`6 needs_review` + `14 failed` with no resolution) plus 3 gates
  (`2 awaiting_human_approval` + `1 failed` — `gf410a66d` is superseded by the later
  `merged` gate `gdaf455a1` for the same Run, `g5175b1df` is not).
- Screenshot: `item5-desktop-needs-you.jpg`.

## Items 6–7 — phone at 375 x 812

- `Workspace` pane, collapsed project rows: four labels as above, `#project-count = 4`,
  `#needs-count = 23`, `document.documentElement.scrollWidth = 375 = innerWidth`.
- After hiding `p0b4-free/repo`: three projects, `#needs-count = 15`, the
  "Project hidden" toast is visible above the status bar, still `scrollWidth = 375`.
- Screenshots: `item6-phone-labels.jpg`, `item7-phone-one-hidden.jpg`.

## Element sizes

| element | 1440 x 900 | 375 x 812 |
|---|---|---|
| `.project-head` | 227 x 32 px | 315 x 44 px |
| `.project-hide` (eye-off) | 32 x 32 px | 44 x 44 px |
| `.project-head .name` | 192 px wide, no overflow | 280 px wide, no overflow |
| `aside.navigation` | 276 x 866 px | 375 x 721 px |
| `documentElement.scrollWidth` | 1440 = `innerWidth` | 375 = `innerWidth` |

## What this does not show

- The phone SPA's own frames were not captured outside the `Workspace` pane.
- The hand-check ledger is a copy: the isolated daemon never ran a Worker, so no new
  Runs were produced during the check.
