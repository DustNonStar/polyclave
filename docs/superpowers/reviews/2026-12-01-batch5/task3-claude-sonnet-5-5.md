# Batch 5 Task 3 review (commit 27d0a10)

**Verdict: approve with nits**

No blocking defects. The native `confirm` is gone (`grep confirm(` over `src` finds nothing) and the other Task 3 items are implemented. The findings below are minor. I could not run node, so this is a read of the diff only.

## Checked and fine
- **Confirm row** (`apps/polyclave-app/ui/src/views/settings.ts:402-411`):
  - It is a `role=group` whose accessible name is the repository-and-branch sentence.
  - Confirm sends the repo and branch captured when the row opened, so the label and the request cannot drift.
  - Cancel and Escape both call `restore`, which puts the button back and focuses it.
  - Escape is ignored while the request is in flight, and both buttons are disabled then.
  - The test checks that no call is sent on Cancel or Escape, that the group name matches `org/repo.*main`, and the exact body sent on Confirm.
- **Policy line** (`views/flows.ts:208,298`):
  - It is derived from `defaults ?? rerun` for `scm_policy` and `merger_login`.
  - `local_only` reads "Merge: local result branch only".
  - A re-run shows the gate's own policy and merger.
  - The test covers `designated_merger` and `local_only` on a re-run.
- **Repository-merge edge cases** (`views/settings.ts:399-433`):
  - A new, unchecked card cannot Save (`!setting && !toggle.checked`).
  - A reload failure after a successful save shows "Saved; reload to refresh" and leaves Save disabled.
  - `Promise.allSettled` still renders the editors when one initial request fails, and the failure text is shown.
- **i18n:** the three new keys (`settings.confirm`, `settings.savedReload`, `flows.mergeLocal`) exist in both English and Simplified Chinese, and the `zhCN` type enforces the key set.
- **`tests/repo-scm-settings.mjs`:**
  - There are no fixed sleeps. The waits use `waitFor`, `waitForFunction` and `waitForResponse`.
  - The dialog assertions are now in the main flow, not an event handler.
  - It prints an ok line per viewport.
  - It asserts the reviewer-first hint, the server error text, the apply result text, the confirm row, and both policy lines.
- **`tests/pr-gate-defaults.mjs`:** it is untouched. It never asserted the policy-line text, so no authorized edit was needed.
- **Scope:** only `DESIGN.md`, `PLAN-ISSUES.md`, i18n, `base.css`, `flows.ts`, `settings.ts` and the test changed. There is no external request.
- **`DESIGN.md`:** updated in the same commit. The exception line is removed and the confirm row is described.

## Findings

1. **nit, `views/settings.ts:430-434`.** When only `api.scmAccounts()` fails, `reviewer` stays `false`. The card then shows "add a reviewer account first" and disables "Second GitHub account". That claim may be false; the account was never read. The failure message is shown, but the hint is misleading.
   - **Suggestion:** treat the reviewer state as unknown when the request fails, or word the message to say the accounts could not be read.
2. **nit, `views/settings.ts:430`.** When `repoScmSettings()` fails, the editors render with an empty list. The user can then Save a repository that already has a setting, and the PUT silently overwrites it. This is acceptable for the plan's "still render" rule, but a note in the message would help.
3. **nit, `styles/base.css:50`, `DESIGN.md:645`.**
   - The plan said to use an existing disabled style. The commit adds a new class, `.field--readonly`, and groups it with `button:disabled`.
   - The Disabled spec in DESIGN.md (line 461: transparent, no edge, Text Tertiary) does not match the `opacity: .45` the code uses. This mismatch was already there.
   - The new `DESIGN.md` text does name the class and says it shares the disabled opacity style, so the plan's "name the token" requirement is met.
4. **nit, test coverage.** Two edge cases have no assertion: the "Saved; reload to refresh" path, and one initial request failing. The plan's item 5 does not require them, so this is not a defect.
5. **nit, `views/flows.ts` error lines (e.g. 34, 65, 294).**
   - They show `e.message` when `e` is an `Error`. That is correct once the API layer surfaces the server's message.
   - Only the settings path is asserted in the test. Gate and ticket calls are not exercised.
6. **nit, test setup.** The gate fixture is set to `status: 'failed'` and then back to `awaiting_merger` after `page.close()`. The reset sits after the viewport loop's assertions, so a failing assertion leaves state dirty. That is harmless, because each run creates a fresh page and the process exits on failure.
