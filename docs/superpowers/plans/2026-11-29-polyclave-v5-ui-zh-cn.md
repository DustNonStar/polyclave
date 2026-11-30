# Polyclave v5 — Simplified Chinese (zh-CN) UI

- **Base:** latest `main`.
- **Owner decision (2026-11-29):** add a Chinese UI now. This is a scoped exception to "keep UI frozen": strings and a language switch only; no layout redesign, no new features.
- **Dispatch:** each Task is one Polyclave Run (`codex`, `gpt-6.1-terra`, effort `medium`). Task N+1 starts from Task N's verified run branch. Each Task is reviewed by a `claude` Run (`claude-sonnet-5-5`, effort `medium`) before the next Task starts.
- **Gates (host side, after every Task):** `npx tsc --noEmit`, `npm run build`, `POLYCLAVE_BROWSER_CHANNEL=chrome npm run test:browser` under `apps/polyclave-app/ui`; `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`; `bash scripts/privacy-scan.sh`.

## Hard rules

1. **Do not change any existing test file.** Existing browser tests assert English text and run in Chrome with the machine's own language (which may be `zh`). So with no stored preference the UI is **English**; Chinese and "follow system" are explicit, persisted choices (reviewer decision 2026-11-29 after the Task 1 host gate failed on a zh machine).
2. **No new dependencies.** Hand-written dictionaries only.
3. **Display only.** Translate what the page shows (text, `title`, `aria-label`, `placeholder`). Never translate values sent to the host API, enum values, CSS classes, `data-*` values, ids, or anything a test selects by attribute.
4. **Keep the English dictionary byte-identical to today's strings**, so English output does not change.
5. Host error messages and model/agent output stay as the host sends them (out of scope).
6. Rust code is not touched. No `proto.ts` change.
7. One commit per Task with the exact message below, made through the host `commit_and_stage` tool. Stage only the files the Task names.
8. If `node_modules` is missing in your worktree, do not try to install (network is off). Say in your receipt that `tsc`/`build` were not run; the host runs them.

## Design

- `apps/polyclave-app/ui/src/i18n.ts` (new):
  - `export type Lang = 'en' | 'zh-CN'`.
  - `const en = { ... } as const` holding every UI string by key (dotted keys grouped by view, e.g. `status.pause`, `settings.language.title`).
  - `const zhCN: { [K in keyof typeof en]: string } = { ... }` so `tsc` fails if a key is missing.
  - `t(key: keyof typeof en, params?: Record<string, string | number>): string` with `{name}` placeholder substitution.
  - `getLangPref(): 'auto' | Lang`, `setLangPref(p)`, `currentLang(): Lang`. Storage key `pc-lang` (`en` | `zh-CN` | `auto`); every `localStorage` access wrapped in try/catch like `app.ts` does for `pc-theme`. No stored value → `en`. Stored `auto` → `zh-CN` when `navigator.language` starts with `zh`, else `en`. Keys are descriptive dotted names (`status.pause`), never numbered.
  - `applyStaticI18n(root: ParentNode = document)`: sets `document.documentElement.lang`, and for every element with `data-i18n` / `data-i18n-title` / `data-i18n-aria-label` / `data-i18n-placeholder`, sets that text/attribute from `t()`.
  - `onLangChange(cb)` subscriber list; `setLangPref` notifies subscribers.
- `index.html`: add `data-i18n*` attributes to the static strings (keep the English text in place as the fallback).
- `app.ts`: call `applyStaticI18n()` at startup and on language change, then `act.rerender()`, and re-render any open Settings dialog.
- Plurals and word order: use whole-sentence keys with placeholders, never string concatenation of translated fragments.

## Glossary (zh-CN)

| English | zh-CN |
|---|---|
| Run | 运行 |
| Attempt | 尝试 |
| Worker | Worker（keep） |
| Reviewer | 评审者 |
| Hub | Hub（keep） |
| PR Gate | PR 门禁 |
| Needs you | 待你处理 |
| Workspace / Inspect | 工作区 / 检查 |
| Pause / Resume / Paused | 暂停 / 恢复 / 已暂停 |
| running / thinking / to review / done / failed | 运行中 / 思考中 / 待评审 / 已完成 / 失败 |
| Approve | 批准 |
| Settings | 设置 |
| Project / Session / Ticket | 项目 / 会话 / 工单 |
| Role presets / Review mode / Reasoning effort | 角色预设 / 评审模式 / 思考强度 |
| Council | 评审会 |
| Device / Pairing | 设备 / 配对 |
| Evidence | 证据 |

Keep product and vendor names (`Polyclave`, `Claude`, `Codex`, `Gemini`, `DeepSeek`), `SHA`, `PR`, `CI`, `R1`, `MCP` untranslated. Chinese copy is short and plain; no trailing full stop on buttons and labels.

## Tasks

### Task 1 — i18n core, language switch and shell strings
- **Commit:** `feat(ui): add zh-CN locale core, language switch and shell strings`
- **Files:** `apps/polyclave-app/ui/src/i18n.ts` (new), `apps/polyclave-app/ui/index.html`, `apps/polyclave-app/ui/src/app.ts`, `src/views/sidebar.ts`, `src/views/statusbar.ts`, `src/views/dialog.ts`, `src/views/elements.ts`, `src/views/model-select.ts`, `src/views/qr.ts`, and in `src/views/settings.ts` **only** the new Language card.
- **Do:** build `i18n.ts` as designed; move every user-visible string in the listed files (except settings.ts) to keys; add a Settings card "Language" / "语言" with a segmented control `English` / `简体中文` / `Follow system`（跟随系统）, `English` selected when nothing is stored (same control style as the existing motion setting), which calls `setLangPref` and updates the page without a reload.

### Task 2 — Hub chat, flows and settings
- **Commit:** `feat(ui): translate hub chat, flows and settings to zh-CN`
- **Files:** `src/i18n.ts`, `src/views/chat.ts`, `src/views/flows.ts`, `src/views/settings.ts`.
- **Do:** move every user-visible string in these three views to keys, with zh-CN entries.

### Task 3 — Inspector, evidence and the zh-CN browser test
- **Commit:** `feat(ui): translate inspector and evidence, add zh-CN browser test`
- **Files:** `src/i18n.ts`, `src/views/inspector.ts`, `src/views/evidence.ts`, `apps/polyclave-app/ui/tests/i18n-zh-cn.mjs` (new), `apps/polyclave-app/ui/package.json` (append `&& node tests/i18n-zh-cn.mjs` to `test:browser` only).
- **Do:** translate the two views. Write the new test in the style of `tests/role-presets-review-modes.mjs` (same fixture host approach). It must check, at 1440×900 and 375×812:
  1. With no stored preference the page is English (`<html lang="en">`, status bar `Pause`).
  2. Choosing `简体中文` in the Settings Language card switches to Chinese without a reload (`<html lang="zh-CN">`, status bar `暂停`, Settings shows `语言`), and the choice survives a reload (`pc-lang`).
  3. With Playwright `locale: 'zh-CN'` and `pc-lang=auto` the page is Chinese; with `locale: 'en-US'` and `pc-lang=auto` it is English.
  4. At 375 px with zh-CN, no element in the status bar, mobile nav, Settings dialog or approval card has `scrollWidth > clientWidth` with visible overflow.

## Done means

- Every Task commit passes the host gates above; existing browser suites unchanged and green.
- The receipt for each Run lists what was verified inside the sandbox and what was not.
- After Task 3, the host hand check saves `handcheck/ui-zh-cn/` screenshots (desktop 1440 and phone 375, zh-CN) and `measurements.md`.
