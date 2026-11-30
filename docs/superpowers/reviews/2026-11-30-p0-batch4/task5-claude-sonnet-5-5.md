# Review: P0 batch 4, Task 5 (UI: repository merge settings and awaiting-merger)

**Verdict: approve with nits**

Reviewed `git diff HEAD~3 HEAD~1`. I read the code, the test, DESIGN.md and the hand-check files. I did not run anything. The host ran tsc, build and the browser tests. I found no blocking defect. The nits are below, most useful first.

## Checklist

- **No "on but unconfigured" save: pass.** `settings.ts:420-421`: when the box is checked, Save needs a non-empty choice. `second_account` also needs `reviewer`. `designated_merger` needs a login matching GitHub's rule (`^(?=.{1,39}$)[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*$`), the same rule as the server. The slug must be `owner/repo`. The server still validates.
- **Second account and the accounts route: pass.** `second.disabled = !reviewer` (`settings.ts:381`). The hint shows only while the box is checked and `reviewer` is false (`:415`). `GET /api/settings/scm-accounts` (`http.rs:207-216`) returns only `{"reviewer_account": bool}` through `has_reviewer_token()`, and a test covers it. It never reads the token value.
- **Server errors as text: pass.** `textContent` is set in `.catch` (`:394`, `:403`). Nothing goes through `innerHTML`. `sync()` re-enables Save after an error.
- **Uncheck then save sends `protected_mode: null`: pass.** `merger_login` is also null (`:393`). The test asserts the body (`repo-scm-settings.mjs:80`).
- **Protection button: pass.** It is hidden unless the setting was saved with a mode and the box is still checked (`:416-417`, `:422`). It calls the route only after `window.confirm` returns true, and the confirmation names the repo and branch. The button is disabled while the request is in flight. The test covers cancel (no call) and accept (exact body).
- **PR gate dialog: pass, with nit 3.** The policy line shows single account, second account, designated merger with the login, or the local result branch. For `local_only` the field is labelled "Local result branch", is read-only and is dimmed. The `localOnly` const was moved above its first use.
- **awaiting_merger card: pass.** The status label is its own string (`inspector.ts:27`), in the review tone (`:249`). The hint shows "Waiting for {login} to merge on GitHub" (`:469`). The PR link is the existing one (`:456`). The approve button is gated on `awaiting_human_approval` only, so there is none.
- **i18n: pass.** All 20 new keys are in `en` and `zhCN`. `zhCN` is typed `{[K in keyof en]: string}`, so tsc catches a missing key. The translations read correctly.
- **Browser test: pass, with nit 6.** It covers every item-4 case: Save disabled until a choice is made; second account disabled without a reviewer token; the PUT body for each mode and for null; confirm before apply with nothing called on cancel; the awaiting_merger card with no approve button; overflow at 1440 and 375. It uses no fixed sleeps (`waitForResponse`, `waitFor`, `waitForFunction`). It is added to `test:browser`. It prints no "ok" line.
- **No other UI change: pass.** The `awaiting_merger` case was split off from `awaiting_human_approval` in `displayStatus`, which Task 5 requires.
- **No external request: pass.** Every new call goes through `call`/`request` to the loopback API. The test fulfils all routes itself.
- **375 px: pass.** `measurements.md` records zero overflowing elements and the page fits at both widths. The test asserts both too. I read the numbers but did not open the JPGs.

## Findings

1. **nit, `settings.ts:400`: `window.confirm` is not the app's dialog.**
   - Acceptable for this batch, but it departs from DESIGN.md. The Second Tap Rule (line 540) says "the pill opens a confirm row, the confirm row sends". Other flows use `openDialog`. DESIGN.md does not say a native confirm is allowed, and its entry says only "asks for confirmation".
   - A native confirm can't be styled and ignores the app's focus and Escape handling. My grep found no other `confirm(` call in `src`. It works in Tauri's WKWebView and WebView2, so it is not a functional defect.
   - Recommendation: replace it with a confirm row or `openDialog` in a follow-up, or add one line to DESIGN.md that names this exception.
2. **nit, `store.ts:66` / `app.ts:181`: an `awaiting_merger` gate is not in the attention list.** It waits on a person, but it never shows in "needs you". That fits "no approve button", and the plan does not ask for more. It is a decision for the lead, not a Task 5 defect.
3. **nit, `flows.ts:292`, `:207`: dialog details.**
   - For `local_only` the policy line repeats the field label ("Local result branch") instead of naming the mode.
   - No policy line shows when `defaults` is absent (a re-run, or a failed defaults request).
   - `opacity: .45` on the read-only value probably fails text contrast. DESIGN.md records it, so it is a design choice.
4. **nit, `settings.ts:420`, `:394`: save edge cases.** A new, unsaved card with the box unchecked can still Save, which sends `protected_mode: null` and deletes nothing. If the follow-up `repoScmSettings()` fails after a successful PUT, the error appears on a stale card though the save worked.
5. **nit, `settings.ts:424`: one failing request hides the whole section.** `Promise.all([repoScmSettings, scmAccounts])` shows only a message when either fails, with no editors. The UI and daemon ship together, so this is acceptable.
6. **nit, test.**
   - It prints no "ok" line, unlike the others.
   - It does not assert the error text, the "add a reviewer account first" hint, the apply result text, or the PR gate dialog's policy line and `local_only` relabel. Item 4 does not list these, but items 1 and 2 require them to work.
   - The `assert.match` inside the first `page.once('dialog', ...)` handler runs outside the main flow, so a failure there would surface as an unhandled rejection rather than a clean assertion.

## Defects

None found that block merge.
