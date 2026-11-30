Verdict: CHANGES REQUESTED

Scope: `2ea5aa0..HEAD` (e5b31f7, 65591f9), 9 files under `apps/polyclave-app/ui`. `git diff --check 2ea5aa0..HEAD` is clean (no output). No test file is touched, and no dependency or `package.json` change is present. There are no blocking defects. The should-fix items below are real regressions or leftovers, so I am not passing it as is.

## Blocking

None.

## Should-fix

1. **`applyStaticI18n` overwrites text that other code sets dynamically, so the page shows the wrong state after a language switch.**
   - `index.html:81` puts `data-i18n` on `#pet-caption`. `motion/pet-stage.ts:411-420` rewrites that caption per pet state.
   - `index.html:71` puts `data-i18n="conversation.thinking"` on `#live-state`. `views/chat.ts:192` toggles it between `Writing` and `Thinking`.
   - `app.ts:253` calls `applyStaticI18n()` on every switch, which resets both to the fixed key text. Switch language while a turn is writing and the badge says `Thinking`/`思考中` until the next frame. The pet caption says `Partners resting` whatever the pet is doing.
   - Fix: drop `data-i18n` from `#pet-caption` and `#live-state`. Set their initial text from `t()` in code, or skip the elements `applyStaticI18n` shouldn't own. `#pet-caption` and the `Writing` string are out of the Task 1 file list, so also record that they still need translating in a later task.
   - `#title` (`index.html:59`), `#auto` and `#memory-chip` have the same problem. They are only repaired because `act.rerender()` and the explicit `#auto` code run right after. That is fragile, so the same fix applies.

2. **A leftover untranslated user-visible string in a Task 1 file.**
   - `views/sidebar.ts:63` still has the literal `'Hub'` in the `t-meta` ternary.
   - It looks identical in zh-CN only because the glossary keeps Hub.
   - Fix: use `t('nav.hub')`.

3. **A new element and a new English string were added, which goes beyond "display only".**
   - `index.html:93` adds `<label class="sr" for="prompt" data-i18n="conversation.message">Message</label>`. It did not exist at 2ea5aa0.
   - It changes the English accessibility tree: the textarea gains an accessible name and a screen-reader-only node appears. The `conversation.message` key (`i18n.ts:21`) has no baseline string behind it.
   - Fix: remove the label and the key. If the accessibility gain is wanted, split it into its own change that the owner approves.

## Nit

4. **Switching language rebuilds the Settings dialog.**
   - `app.ts:261-267` re-runs `openSettings` while it is open. Scroll position and focus are restored, but any state the user changed and has not saved, or any async-loaded state, is rebuilt from scratch.
   - The `#set-language` guard means only Settings gets this treatment. Other open dialogs (for example the token or pairing dialog) keep their old language until reopened.
   - Fix: acceptable for now; note it. Task 2 should confirm there is no unsaved-input loss.

5. **Duplicate or ambiguous zh strings.**
   - `i18n.ts:95` (`nav.workspaceAreas`) is `工作区`, identical to the button `nav.workspace` at `i18n.ts:96`. Use `工作区导航`.
   - `i18n.ts:120` (`inspector.title`) and `i18n.ts:98` (`nav.inspect`) are both `检查`. This is fine, but consider `检查器` for the landmark.

6. **zh wording.**
   - `i18n.ts:161` `{count} 个运行中` reads awkwardly. Prefer `{count} 项运行中`, or `运行中 {count}`.
   - `i18n.ts:138-139` mix Chinese with the untranslated theme names `Deep Obsidian` and `Daylight Crystal`. They are proper names, so this is acceptable. Confirm the owner wants them kept.
   - `i18n.ts:99` `代理` for agents is not in the glossary. Confirm it.

7. **Key naming is confusing.**
   - `sidebar.run` (`i18n.ts:88`, "Running") sits next to `sidebar.running` (`i18n.ts:69`, "{count} running"). Rename the first to `sidebar.runStatus.running`, or similar.
   - `views/sidebar.ts:74` re-implements the `runLabel` map from `state/store.ts:92`. A short comment tying the two together would help.

8. **`#pause-toggle` (`index.html:63`) keeps its English text and title.** It is overwritten by `renderStatus`, which runs at startup, so this is not a defect. Adding `data-i18n` would match the other static nodes.

## Checks against the brief

1. **English dictionary byte-identical: PASS.**
   - I compared every removed line against its `en` value in `i18n.ts:3-92`. All match, including these:
     - the em dashes in `conversation.messagePlaceholder`, `status.resumeTitle` and `status.reason`;
     - `Settings · Usage & limits`, with the HTML entity `&amp;` mapped to a literal `&`;
     - the ` (default)` suffix, with its leading space kept in `model.defaultSuffix` (`i18n.ts:38`);
     - the `status.tokens`, `status.balance`, `status.noBalance` and `status.quota` compositions, which reproduce the old concatenations exactly, including the 24 h and 5-hour wording and `toLocaleString`/`toFixed(2)`.
   - `sidebar.needs` reproduces `Needs you, N waiting`, and the no-count branch gives `Needs you`.
   - The only English text without a baseline is the `<label>` in finding 3.
2. **API values, enums, classes, ids and test selectors untouched: PASS.**
   - The `data-tone`, `data-pane`, `data-value`, `data-paused` and `aria-pressed` values are unchanged.
   - Run statuses are used only as map keys at `views/sidebar.ts:74`, and the fallback is the old `runLabel`.
   - `setConnectionText` adds `data-i18n` to `#connection` but leaves its id and role alone.
   - The `Settings · Usage & limits` and button texts that existing tests may select stay English under the default `en`.
3. **Every user-visible string goes through `t()` or `data-i18n`: mostly.**
   - Leftovers in the Task 1 files: `sidebar.ts:63` (`'Hub'`) and the dynamic `#live-state` `Writing` string at `chat.ts:192`, which is not a Task 1 file.
   - `elements.ts` has no user-visible literals, which I checked by grep. `dialog.ts`, `qr.ts` and `model-select.ts` are covered.
   - Out of Task 1 scope but visible in zh mode: `chat.ts:122` and `chat.ts:173`, the pet captions, inspector tab names (`inspector.ts:16`) and the rest of the Settings dialog.
4. **Live switching: PASS with caveats.**
   - There is no reload. `setLangPref` notifies subscribers, `applyStaticI18n` runs, and `html lang` is updated (`i18n.ts:202`).
   - title and aria-label attributes are handled (`i18n.ts:203`).
   - The theme button, usage button, auto pill, model-select aria-labels (`model-select.ts:97-98`) and a full `act.rerender()` are refreshed.
   - The open Settings dialog is rebuilt (`app.ts:261`). See findings 1 and 4 for the caveats.
   - Every `localStorage` access in `i18n.ts:188` and `i18n.ts:193` is in try/catch.
   - With no stored value the language is `en`. `pc-lang` accepts `en`, `zh-CN` and `auto`, and the segmented order is English / 简体中文 / Follow system (`settings.ts:384`), as the reviewer decision requires.
   - `auto` uses `navigator.language.toLowerCase().startsWith('zh')`, which is fine.
5. **Chinese quality: good overall.**
   - The glossary is followed: 待你处理, 设置, 检查, 已暂停, 暂停 and 恢复. Buttons and labels have no trailing full stop.
   - Sentence-level messages (`app.turnIncomplete`, `sidebar.noProjects`) keep stops, which is fine.
   - See findings 5 and 6.
   - Overflow risk at 375 px is low: the longest strings are `已暂停 · 恢复` and `设置 · 用量与限制`, and both are shorter than their English forms. The textarea placeholder wraps. Unverified, see below.
6. **Placeholders and dependencies: PASS.**
   - `t()` uses a replacer function (`i18n.ts:198`), so `$` in values is safe. An unknown placeholder stays visible.
   - `status.count` and the quota strings are whole-sentence keys. The one concatenation left is the model label (`' · ' + m`), which is data, not translated text.
   - No new dependencies, and no existing test is changed.

## Could not verify

- I did not run `npx tsc --noEmit`, `npm run build` or the browser suites. The `zhCN: { [K in keyof typeof en]: string }` type should catch missing keys, but I have not seen it compile.
- I did not view the UI at 375 px or 1440 px, so overflow claims are judged from string length only.
- I did not confirm that no existing test selects the `Message`-less textarea or the `#vial-wrap` title. I only checked that `git diff` touches no test file.
- I did not check `motion/pet-stage.ts` beyond the caption write at lines 411-420.
