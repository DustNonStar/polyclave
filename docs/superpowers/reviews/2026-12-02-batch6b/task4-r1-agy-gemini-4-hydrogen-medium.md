# Blind Code Review: Batch 6B Task 4 (`8af7741` / `a8f8f50`)

- **Reviewed commit:** `8af7741` (`fix(ui): honest settings hints, profile refusals, ticket close, gate detail and merge mode; docs: agy, dsh, mcp-lead, sandbox and merge modes`)
- **Plan reference:** `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md` — "Task 4 — UI nits, failed gate reason, merge mode and README"
- **Reviewer:** `agy` / Gemini 4 Hydrogen (Medium)
- **Verdict:** **APPROVE WITH NITS**

---

## Summary

The implementation covers all requested items in Batch 6B Task 4 cleanly:
- Settings hints and overwrite confirmation handle `api.scmAccounts()` and `api.repoScmSettings()` failures honestly without false disabling or misleading prompts.
- Repository automatic merge modes (`human`, `direct`, `by_risk`), `extra_sensitive_paths`, and `designated_merger` disablement/hinting are wired and covered by browser tests at `1440×900` and `375×812`.
- `request()` in `apps/polyclave-app/ui/src/api/sse.ts` no longer truncates error `message` strings at 200 characters.
- Inspector Ticket close adds a Second Tap confirmation row (`Done`, `Cancel ticket`, `Cancel` / `Escape`) gated on open status and absence of `pending`/`running` Runs, with browser test coverage at both widths.
- PR Gate cards render `awaiting_checks` and `status_detail`, `DESIGN.md` is updated, `i18n.ts` has `en` / `zh-CN` parity, and `README.md` / `README.en.md` are aligned on `agy`, `dsh`, `polyclaved mcp-lead`, merge modes, and the Worker sandbox model.

---

## Checklist Findings

### 1. Settings (`apps/polyclave-app/ui/src/views/settings.ts`, `apps/polyclave-app/ui/tests/repo-scm-settings.mjs`)
- **Pass — `api.scmAccounts()` failure:** `reviewer` remains `null` on rejection. `second.disabled` checks `reviewer === false`, so `"Second GitHub account"` stays enabled. `sync()` sets `hint.hidden = false` and displays `t('settings.reviewerUnavailable')` (`"Could not read the reviewer account"`) instead of `"add a reviewer account first"`.
- **Pass — `api.repoScmSettings()` failure:** `settingsUnavailable` is set to `true` on rejection. Clicking Save opens a confirmation group with `t('settings.overwriteWarning')`, `Confirm`, and `Cancel` (plus `Escape` restore) before calling `saveNow()`.
- **Pass — Merge mode & `extra_sensitive_paths`:** The three choices (`human`, `direct`, `by_risk`), `extra_sensitive_paths` comma-separated input, and `designated_merger` disablement + `"The designated merger always merges on GitHub"` hint are wired in `repoMergeSection()` and tested at `1440×900` and `375×812` in `apps/polyclave-app/ui/tests/repo-scm-settings.mjs`.
- **Nit 1:** In `apps/polyclave-app/ui/src/views/settings.ts`, the overwrite confirmation `<span>` inside `saveSlot` omits `style: 'min-width:0;overflow-wrap:anywhere'` (unlike `applySlot`'s confirmation `<span>`), though `.actions` flex wrapping still keeps `scrollWidth <= innerWidth` in the `375×812` test.
- **Nit 2:** `apps/polyclave-app/ui/tests/repo-scm-settings.mjs` asserts the default `'human'` value and selects `'by_risk'`, but does not explicitly exercise selecting and saving `'direct'`.

### 2. Profile Switch Errors & Ticket Close (`apps/polyclave-app/ui/src/api/sse.ts`, `apps/polyclave-app/ui/src/api/client.ts`, `apps/polyclave-app/ui/src/views/inspector.ts`, `apps/polyclave-app/ui/styles/inspector.css`, `apps/polyclave-app/ui/tests/ticket-close.mjs`)
- **Pass — Full refusal messages:** `apps/polyclave-app/ui/src/api/sse.ts` removes `.slice(0,200)` from `body.message`, preserving full daemon refusal strings.
- **Nit 3:** `apps/polyclave-app/ui/src/app.ts` routes `api.switchProfile(...).catch(act.problem)` to the common problem handler rather than an inline error slot on the profile selector control itself, and there is no dedicated browser test exercising a profile-switch refusal.
- **Pass — Ticket close in inspector:** `apps/polyclave-app/ui/src/views/inspector.ts` shows `"Close"` on tickets with `status !== 'done' && status !== 'cancelled'` when no Run for that ticket is `pending` or `running`. Clicking `"Close"` opens a Second Tap `actions` group with `"Done"` (`done`), `"Cancel ticket"` (`cancelled`), and `"Cancel"` (with `Escape` restore and focus return). `.ticket-row` in `apps/polyclave-app/ui/src/styles/inspector.css` adds `flex-wrap: wrap`.
- **Pass — Browser test:** `apps/polyclave-app/ui/tests/ticket-close.mjs` is wired into `apps/polyclave-app/ui/package.json` (`test:browser`) and verifies `1440×900` and `375×812` widths, busy-run hiding, `Cancel`, `409` refusal display, `done`/`cancelled` transitions, and `scrollWidth <= innerWidth`.
- **Nit 4:** `apps/polyclave-app/ui/tests/ticket-close.mjs` tests `Cancel` button click, but not pressing `Escape` to dismiss the Second Tap row.

### 3. Gate Card, `DESIGN.md`, `i18n.ts`, and `README.md` / `README.en.md`
- **Pass — Gate card:** `prGatesSection()` in `apps/polyclave-app/ui/src/views/inspector.ts` renders `t('inspector.waitingChecks')` (`"Waiting for checks, then merging automatically"`) when `active.status === 'awaiting_checks'` and renders `active.status_detail` when present.
- **Pass — `DESIGN.md`:** Appends a `# Batch 6B Task 4` section accurately summarizing Ticket close, repository merge settings, and PR Gate card additions.
- **Pass — `i18n.ts`:** All 12 new keys in `en` have matching `zhCN` translations in `apps/polyclave-app/ui/src/i18n.ts`.
- **Pass — `README.md` & `README.en.md`:** Both files have matching updates covering `agy` (Worker, `host_tools_only` Hub, ACP PR Gate reviewer), `dsh` (Worker, Hub, PR Gate reviewer using user login and configured models), `polyclaved mcp-lead` (`mcp-setup --json`, `POLYCLAVE_TOKEN`), the three merge modes (`human`, `direct`, `by_risk`) + safety floor + high-risk rules + automatic Ticket closing, and the Worker sandbox model (Codex `workspace-write`, Claude/`agy`/`dsh` macOS Seatbelt profile, `.config/gcloud` denied, `agy` keychain/loopback, `dsh` login/headless profile layering).

### 4. Verification
- `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`: **passed** (exit code `0`, clean).
- `npx --prefix apps/polyclave-app/ui tsc --noEmit` and `npm --prefix apps/polyclave-app/ui run build`: **not run in this review worktree** — `apps/polyclave-app/ui/node_modules` is absent in the worktree and `npx` failed with `EPERM` writing to the npm cache under sandbox restrictions.

---

## Recommendations

1. Add `style: 'min-width:0;overflow-wrap:anywhere'` to the `saveSlot` overwrite-warning `<span>` in `apps/polyclave-app/ui/src/views/settings.ts` for consistency with `applySlot`.
2. Optionally cover `'direct'` merge mode selection in `apps/polyclave-app/ui/tests/repo-scm-settings.mjs` and `Escape` dismissal in `apps/polyclave-app/ui/tests/ticket-close.mjs`.
3. Confirm `npm --prefix apps/polyclave-app/ui run typecheck && npm --prefix apps/polyclave-app/ui run build && npm --prefix apps/polyclave-app/ui run test:browser` pass in an environment with `apps/polyclave-app/ui/node_modules` installed before merging.
