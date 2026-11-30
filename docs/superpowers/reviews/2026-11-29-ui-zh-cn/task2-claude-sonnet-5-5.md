Verdict: CHANGES REQUESTED

Review of Task 2, `git diff 6be4cdd..HEAD` (fa14740, dd6a13f, d20e838). Reviewer: claude-sonnet-5-5. Files touched: `i18n.ts`, `chat.ts`, `flows.ts`, `settings.ts`, `motion/pet-stage.ts`. No test file, `package.json` or `proto.ts` changed. `git diff --check 6be4cdd..HEAD` is clean.

## Blocking

1. **A translated string is sent to the host API (check 2).** `apps/polyclave-app/ui/src/views/flows.ts:19`: the title field's default is `text.split('\n')[0]?.slice(0, 64) || t('flows.projectRule')`. The field value goes to `api.draftMemory(session, kind, ruleTitle, ...)` (`flows.ts:30`). When the message's first line is empty, a zh-CN user saves the memory record with the title `项目规则` instead of `Project rule`. Fix: keep the value as the English literal `'Project rule'`, which is also what 6be4cdd sent. Drop `flows.projectRule` from both dictionaries. If a localized suggestion is wanted, use it as a `placeholder` only.

## Should-fix

2. **Settings language switch can overwrite fresher data and misalign values (check 4).** `settings.ts:370-376` snapshots `input.value` for every `input, select` per section. `settings.ts:421-433` writes them back by index, with no check that the user changed the field. It then fires `change` on each.
   - A field the user never touched is overwritten with the stale DOM value. If the host, another client or a refresh changed `S.rolePresets`, `S.reviewPolicy` or the notification and device data while the dialog was open, the rebuilt control showed the fresh value and the restore puts the old one back.
   - Index mapping breaks when the count of inputs differs. This is the case when a node, device or channel was added or removed. Values land in the wrong fields, and `change` listeners then save or read those wrong values (for example the `seats[index] = fields.read()` handler on the seat inputs).
   - Fix: only restore dirty fields. At build time record each control's initial value, for example `el.dataset.pcInit = el.value`, and snapshot only fields where `value !== dataset.pcInit`. Key the snapshot by a stable identity (the label `for`/`aria-label`, or a `data-field` key) rather than by position. Skip the `change` dispatch for restored selects that have no listener.
3. **The snapshot selector misses `textarea` (check 4).** `settings.ts:373-374` and the restore loop only select `input, select`. No Settings section has a textarea today, but one added later would silently lose its text. Use `'input, select, textarea'`. Checkbox `checked` is also not preserved. None exist today, so a comment or a guard would do.
4. **Fragile coupling between option order and label arrays.**
   - `flows.ts:22-23` relabels the select options by index against a separate `kindLabels` array.
   - `settings.ts:335-336` does the same for review modes.
   - `settings.ts:313-314` does the same for efforts.
   - Reordering `KINDS` or the mode list would show wrong labels while the values stay correct. Pass a `names` map to `selectField`, as `segmented` already accepts, or build the labels from the same array.

## Nit

5. `flows.ts:171`: `t('flows.deviceHint', {})` passes an empty params object for no reason. Call `t('flows.deviceHint')`.
6. Terminology: `令牌` (device token, `flows.deviceHint`) next to bare `token` (`chat.contextTitle`, `settings.modeBlind` as `节省 token 盲评`). Pick one. The plan keeps product terms, so `token` for LLM tokens and `令牌` for credentials is defensible. Say so in the glossary.
7. `chat.runningCount`, `chat.reviewCount` and `chat.verifiedCount` give `3 运行中`, with no space or separator. Readable, but `3 个运行中` is more natural.
8. `settings.ts:406` and the theme keys keep `Deep Obsidian` and `Daylight Crystal` in English. That is acceptable as product names. Confirm that is intended.
9. `chat.ts:60-62`: `'Hub'` and `'Codex'`/`'Claude'` are left as literals. This is correct per the glossary and the vendor-name rule.

## What passed, with evidence

- **Check 1, English byte-identity.** I parsed the `en` and `zhCN` dictionaries at HEAD and at 6be4cdd.
  - `en` has 387 keys and `zhCN` has 387 keys. None is missing.
  - All 89 pre-existing keys are unchanged.
  - Every new English value, split at `{placeholders}`, appears verbatim in the 6be4cdd sources (chat.ts, flows.ts, settings.ts, pet-stage.ts, index.html). Eight values did not match as literals: `online`, `offline`, `rejected`, `rolled_back`, `daily heterogeneous`, `token saver blind`, `milestone cross review`, `codebase fact`. They are the raw enum values the old code displayed directly (`n.status`, `e.status`, `v.replaceAll('_', ' ')` in `dialog.ts:77`) and are byte-identical to the old output.
  - The `MeshNodeStatus` and `EvolutionStatus` ternaries (`settings.ts:202`, `settings.ts:266`) cover the whole union (`proto.ts:106`, `proto.ts:120`), so the fall-through branch is unreachable.
  - Placeholder sets match between en and zh for every key.
- **Check 2, nothing sent to the host or used as a selector.**
  - Option values, `data-value`, `data-tone`, `data-kind`, `data-focus-key`, ids and CSS classes are untouched.
  - The literals that go to the host stay English: `'Mobile client'` (`settings.ts:129`), `'Private ntfy'`, `'UnifiedPush'` and `'polyclave'` (`settings.ts:222`), and the `crates/...` path placeholders.
  - The one exception is finding 1.
- **Check 3, leftover literals.** Targeted greps of the four files found no remaining user-visible English except the intentional keeps above. A broad grep was too noisy to be exhaustive, so it is not a full proof.
- **Check 6.** Keys are whole-sentence with placeholders (`chat.ticketChip`, `flows.gateHint`, `flows.seatsSummary`). There are no concatenated translated fragments. `chat.ts` keeps the local `t =>` arrow parameter, which only shadows `t` inside that closure. `flows.ts` renamed the shadowing local to `ruleTitle`, so there is no clash.
- **Pet captions.** `pet-stage.ts` recomputes the caption on `onLangChange`, and the English strings are unchanged.
- **Chinese quality.** The sampled glossary terms (运行, 尝试, 评审, PR 门禁, 工单, 记忆, 席位) are used consistently, and placeholders are not reordered unnaturally. I found no wrong translation.
- **375 px risk.**
  - The longer strings are `chat.messagePlaceholder`, `flows.deviceHint` and `flows.gateHint`. They sit in wrapping paragraphs or placeholders.
  - The segmented labels `方向 · 用户选择` and `细节 · 安全时自动选择` are the widest. They are about as wide as the English originals (Chinese is usually narrower), but they are the likeliest to overflow inside `.seg`.
  - `chat.ticketChip` (`工单 {id} · {used}/{limit} 次运行`) is a chip that may truncate with a long id.
  - Check these by eye (see below).

## What I could not verify

- `tsc --noEmit`, `npm run build` and `npm run test:browser` did not run: `apps/polyclave-app/ui/node_modules` is missing in this sandbox. Type-correctness of `t()` keys and the dictionary exhaustiveness (`zhCN: { [K in keyof typeof en]: string }`) is checked only by my own script (equal key counts, no missing key).
- The language-switch behaviour in Settings was read from the code, not run. Findings 2 and 3 are reasoning from `settings.ts:369-433` and `app.ts:253-266`. I did not reproduce them in a browser.
- No 375 px or 1440 px rendering, and no screenshots. Overflow of the segmented controls and chips is unchecked.
- The Chinese was reviewed against the glossary, not by a native-speaker pass.
- `scripts/privacy-scan.sh` was not run.
