Verdict: revise

Reviewed `git diff HEAD~1 HEAD` (5 files). Read-only review; I could not run node. Spec checks mostly pass, but the dialog opens asynchronously with no guard, which fails the "cannot open twice or late" requirement.

## Findings

### 1. Important: late or double dialog open is unguarded (`apps/polyclave-app/ui/src/views/flows.ts:178-183`)
`openPrGateDialog` now fires `api.prGateDefaults(...)` and opens the dialog in the `.then`. Nothing tracks in-flight requests or cancels a stale one.
- Double click on "Open PR Gate" (`inspector.ts:611`) starts two requests. Both resolve and call `openDialog`, which does `content.replaceChildren(...)` on the single shared `#modal` (`dialog.ts:19`). The second silently replaces the first, so anything typed into the first is lost.
- Slow response: the user clicks, then switches panel or session, or opens another dialog (token, council, and so on). The late response calls `openDialog` anyway. It pops the PR gate dialog over the new context, or overwrites the other dialog's content and any typed input. It can also show a Run the user is no longer looking at.
- The button is not disabled during the fetch, so there is no feedback either.
- Fix: keep a module-level in-flight token or Run id and ignore a second call. On resolve, drop the result if the token is stale, if the selected Run or panel changed, or if another dialog is already open. Optionally disable the button while loading.
- No test covers any of this.

### 2. Nit: the failure fallback test checks very little (`tests/pr-gate-defaults.mjs`, `failure` variant)
The 500 case only asserts that the slug is empty and editable and that submitting is refused. It skips the branch, title, mode and reviewer assertions (`if (variant !== 'failure')`), so it does not prove the old defaults (`polyclave/<id>`, first instruction line, reviewer preset) are used. The code does fall back correctly: every `defaults?.x ??` chain reaches the old expression.

### 3. Nit: gaps in test coverage
- Nothing proves a re-run never requests the defaults. The code is right (`if (rerun) { showPrGateDialog(...); return; }`) and `pr-gate-rerun.mjs` is unchanged, but the new test does not assert that no `pr-gate-defaults` request is made on a re-run.
- Null `reasoning_effort` and an empty model are not exercised; the fixture only uses `high` and `host-model`. By code reading, null effort maps to `'default'`, which matches `PrGateReviewerDto` (`reasoning_effort: ReasoningEffort | null`, `model: string`). A server `model: ""` would pass `??` as an empty field, and submit then substitutes `'default'`. That is acceptable.
- The 375 px overflow probe only flags elements with `overflow-x: visible` and `scrollWidth > clientWidth`. Together with the document-level `scrollWidth <= innerWidth` check it is acceptable, but weaker than it looks.

### 4. Nit: a read-only slug has no visual cue (`flows.ts:192-194`)
For `local_only`, `slug.readOnly = true` is set with no styling or hint beyond the browser default. Cosmetic; not required by the spec.

## Checks that pass
- Defaults load only for a new gate: a re-run goes straight to `showPrGateDialog` with `rerun` set and no `defaults`, and keeps the old behaviour (`rerun?.repo_slug`, `rerun?.branch`). In that path `localOnly` is false, so the slug is still required.
- Fields match `PrGateDefaultsDto`: `scm_policy`, `repo_slug: string | null`, `branch`, `pr_title`, `review_mode`, `reviewer {vendor, model, reasoning_effort|null}`. Null effort becomes `'default'`. Defaults take priority over the preset and stored policy.
- `local_only`: the slug shows `local/...` read-only, owner/repo validation is skipped, and the payload omits `repo_slug` via the spread.
- Null `repo_slug` under strict: the field is editable and empty, the hint shows (only when `defaults` exists, the policy is not `local_only` and the slug is null), and the owner/repo check still runs.
- Failed defaults call: the rejection handler opens the dialog with the old behaviour. The error is swallowed silently, which is fine.
- i18n: `flows.githubOriginMissing` is in both `en` and `zhCN`; `zhCN` is typed `{ [K in keyof typeof en]: string }`, so a missing key would fail tsc.
- `client.ts` adds only `prGateDefaults`, a GET on the Run route. No external request, no other UI change.
- No existing test file is modified; `package.json` only appends the new test to `test:browser`.
- The new test covers strict, local, missing and failure at 1440 and 375, asserts the exact POST body (including the `repo_slug` omission for local) and checks the hint for the missing case.
