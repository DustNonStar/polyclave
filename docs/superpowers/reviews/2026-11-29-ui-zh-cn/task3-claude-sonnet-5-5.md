Verdict: CHANGES REQUESTED

Review of `git diff d20e838..HEAD` (1b68d69, fde3738, 02f1656, 27d4c9d, f2260fd). Paths are under `apps/polyclave-app/ui/`. I could not read the Task 2 review file (branch `polyclave/r12ae92b6` is not in this worktree), so item 4 is judged from the finding list in the brief.

## Blocking

1. **User-visible English is left in the inspector in zh-CN: `runLabel` is not translated.**
   - `src/state/store.ts:92-94` returns `Queued / Running / Needs review / Interrupted / Verified / Failed` as fixed English.
   - `src/views/inspector.ts` calls it in four places: the topology worker foot (`runLabel(r.status)` near line 127), the run picker option (~line 549), the Review header chip (`text: runLabel(r.status)`, ~line 556) and the `Verified` state.
   - The sidebar already has `sidebar.runStatus.*` keys, and the comment at `sidebar.ts:74` says the two lists must stay aligned. Inspector run status is therefore English while the sidebar shows Chinese for the same run.
   - Fix: add `inspector.runStatus.*` keys, or reuse the `sidebar.runStatus.*` keys, and have inspector.ts (or `runLabel` itself) call `t()`. Keep the English values equal to the current map. Fall back to `status.replaceAll('_', ' ')` as before. Add an assertion for the translated chip to the browser test.
   - `store.ts` is outside the plan's Task 3 file list. If that is the reason it was skipped, inspector.ts needs a local `displayRunStatus()`. Either way, leaving it is a gap against "no user-visible English".

## Should-fix

1. **`tests/i18n-zh-cn.mjs` never asserts a single translated inspector or evidence string.**
   - The test checks `lang`, `暂停`, `语言` and `pc-lang`. After the reload it only checks `noOverflow(page, '.evidence')`. That check would pass unchanged if evidence.ts and inspector.ts were reverted to English.
   - Fix: after `.evidence` is visible at both viewports, assert a Chinese string. Examples: `await page.locator('.evidence').innerText()` matches `/交付已验证/`, and `#inspect-tabs` contains `评审`. The runLabel fix above gives a third one. Also assert that the `needs_review` run's tab (`r1`) still opens with `data-focus-key` selectors, which proves selectors are not translated.
2. **Test gap on the reviewer decision "no stored preference = English".**
   - `openPage(..., 'en-US', null)` only covers an English browser. No case opens `locale: 'zh-CN'` with `preference = null` and expects `lang="en"`.
   - Fix: add `openPage(width, height, 'zh-CN', null)` and assert `html[lang=en]` and `Pause`. (The plan text for Task 3 item 1 says the opposite. The plan is out of date against the owner decisions, and the test follows the decisions, which is right. Say so in the report.)
3. **The 375 px overflow check covers less than the plan asks for.**
   - Plan item 3 lists the status bar, mobile nav, Settings dialog and approval card. The test checks `.statusbar`, `.mobile-nav` and `#modal` before the reload and `.evidence` after it. The decision card (`.card.decision`, which holds `确认接受 {sha}` / `标记失败` / `允许重试`) is not checked. The PR Gate card and the Council cards are not in the fixture at all.
   - Fix: also call `noOverflow` on `#inspect-panel` (or the actual inspector container id) and on `.card.decision` in the approval-card flow. Better, add a `pr_gates` fixture in `awaiting_human_approval`, so `批准 {sha}` and `等待你批准 {sha}` are measured. Item 2 below is the risk this covers.
   - `noOverflow` only flags elements with `overflow-x: visible`, so the pill, chip and sha elements that are `nowrap` are caught only when their visible parent overflows. That is acceptable, but at present nothing in the inspector is measured in Chinese.
4. **Check the 375 px risk for `nowrap` elements.**
   - `.sha` (`styles/inspector.css:75`) and `.pill-tag` (`base.css:100`) are `nowrap`. New zh values are longer in a few places, for example `{count} 个待解决问题`, `自动合并已就绪`, `等待人工批准`. I could not run the page, so this is unverified. The extra pill test above would confirm it.

## Nit

1. Terminology is inconsistent for the same concept:
   - verified: `已验证` (`evidence.verified`, `inspector.status.verified`, `sidebar.runStatus.done`) against `已核验` (`chat.verifiedCount`, changed by 02f1656 from the first draft). Pick `已验证` everywhere. This is the 02f1656 edit that introduced the split.
   - pending: `inspector.status.pending` = `待处理`, but `evidence.statusPending` = `等待中`. Both label the same test status.
   - decision: `inspector.yourDecision` = `你的决策`, `evidence.yourDecision` = `你的决定`.
   - Council: `inspector.noCouncils` says `暂无盲评会。启动评审会…` (mixed `盲评会` and `评审会`; the glossary term is `评审会`).
2. `inspector.head` = `头部` reads as "head of a body". `HEAD` or `最新提交` is clearer next to `分支` and `基线`.
3. `inspector.status.proposed` = `建议`. `已提议` is closer to the state meaning.
4. `evidence.reference` builds its tail from `{suffix}` parts (`，它验证了 {sha}`). Fine for zh, but it hard-codes comma punctuation inside the sub-keys. Acceptable; noted only.
5. `src/views/inspector.ts` (waiting card, `text: waiting.vendor`) shows the raw vendor id where the rest of the file uses `vendorLabel`. This is pre-existing and not a translation issue.

## What I checked

1. **English byte-identity: PASS (mechanical, not exhaustive).**
   - I extracted every `inspector.*` and `evidence.*` en value (248 keys) from `src/i18n.ts` and compared each literal fragment (split on `{placeholders}`) against the `d20e838` text of inspector.ts and evidence.ts. All fragments were found, except three that are explained: `truncatedLines` / `truncatedBytes` (the old code concatenated `'Full diff is never silently hidden.'` onto two prefixes, and the new values reproduce the joined sentence) and `inspector.tabs` (copied from `index.html` `aria-label="Inspector tabs"`).
   - Every `inspector.status.*` en value equals `value.replaceAll('_', ' ')`, so `displayStatus` (`inspector.ts:18-60`) is byte-identical to the old rendering, with the same fallback for unknown values.
   - zh and en placeholder sets match for all 248 keys. The `zhCN` type (`i18n.ts:640`) is `{ [K in keyof typeof en]: string }`, so a missing key fails `tsc`.
   - Limit: a fragment check cannot prove ordering or very short fragments (`branch`, `base`, `head`). I read those call sites by eye.
2. **Host values and selectors are never translated: PASS.**
   - `api.approvePrGate(active.id, active.head_sha)` (`inspector.ts:479`), `api.run(active.run_id)` (`:492`, `:516`, `:526`), `api.resolve(r.id, d, text, d === 'accept' ? sha : null)` (`:573`), `api.resolveCouncil(active.id, selectedLabel, …)` (`:332`; `selectedLabel` is `p.label`, not a translated string), `api.cancelRun`, `api.retry`, `api.workerChat`, `api.archiveMemory`, `api.repoFile` all receive ids, SHAs, enum codes and user text only. The memory filter stores the raw kind (`S.memFilter = k`, `:660`) and shows `displayStatus(k)`. Selectors use `data-focus-key` and `data-*` attributes that are unchanged. `grep` finds no code that compares `textContent` with a translated string. The approval card and PR Gate button labels are `t()` text on buttons that call the same API with the same arguments. `inspector.ts` sends no review mode or reviewer vendor/model (that is `openPrGateDialog` in `flows.ts`, reviewed under Task 2).
3. **Leftover English:** only the blocking item above (via `runLabel`) and the host-supplied strings that are not UI text (`r.detail`, `rv.comments`, `e.message` from the host, `act.tell(e.message)`). A scan of `text:`, `title`, `placeholder`, `aria-label` and `button(` in both files finds no other bare English literal. evidence.ts keeps `'CI'` as a product term, as the glossary allows.
4. **02f1656 against the Task 2 findings:**
   - Project rule literal: `flows.ts` default title is back to `'Project rule'` and the `flows.projectRule` key is removed in both languages. Resolved.
   - Dirty-only, key-based restore: `settings.ts` now stores `Map<field key, {value, change}>`, filters on `input.value !== input.dataset.pcInit`, and restores by `data-field`. Seat cards use `'review-mode.' + seat.id` with `crypto.randomUUID()` ids, and seats are carried over through `previousSeats`. `textarea` is now included. Resolved. (`crypto.randomUUID` is already used in `api/client.ts:53`, so it adds no new secure-context requirement.) `card.dataset.seatState` is serialised at draw time and so is stale after a `change`, but the changed fields are restored from the dirty map, so the result is consistent.
   - Names maps instead of index relabelling: `selectField` takes `names?: Partial<Record<T, string>>` (`dialog.ts`), and the three call sites (kind, effort, review mode) pass maps. Option values stay the English enum. Resolved.
   - Nits: `{count} 个运行中 / 个待评审` fixed. `flows.deviceHint` no longer passes `{}`. The verified-count wording moved to `已核验`, which is the inconsistency in the nit list above.
5. **Test file:** `tests/i18n-zh-cn.mjs` is new, and `git diff --stat -- tests` shows no other test file touched. `package.json` changes only the `test:browser` script (appends `&& node tests/i18n-zh-cn.mjs`). Waits are language-neutral: `#conn-dot[data-state=online]`, `document.documentElement.lang`, and `.evidence` `waitFor`, all with timeouts. There are no fixed sleeps. The language radio is found by the visible name `简体中文`, which is stable by design. The reload assertion checks `pc-lang` in `localStorage`, so persistence is really tested. Gaps are listed under should-fix.
6. **Chinese quality:** matches the glossary for Run `运行`, Attempt `尝试`, PR Gate `PR 门禁`, Council `评审会`, Reviewer `评审者`, Evidence `证据`, Approve `批准`, and keeps Worker, Hub, SHA, PR, CI and R1 untranslated. Sentences are natural. Nits are above.

## What I could not verify

- I could not run `npm run build`, `tsc` or `test:browser`: the worktree has no `node_modules` or `dist`, and the sandbox blocks `npm`. The new test, its pass/fail state and the 375 px overflow behaviour are unmeasured. The `en` identity result above is static.
- I could not read the Task 2 review, so I did not check for findings outside the brief's list.
- `store.ts` `runLabel` consumers outside inspector.ts (chat.ts, sidebar.ts) were not reviewed beyond noting they exist.
