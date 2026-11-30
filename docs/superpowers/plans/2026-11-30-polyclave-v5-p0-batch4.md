# Polyclave v5 — P0 batch 4: protected-branch mode per repository (second account or designated merger), preflight detection, batch 3 follow-ups

- **Base:** latest `main`. P0 batch 3 is closed; its report is the last section of `HANDOFF.md`.
- **Source:**
  - user decision 16 in `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` (2026-11-30);
  - the resolved `direction` item and the open `detail` items for batch 3 in `PLAN-ISSUES.md`.
- **Dispatch:**
  - One Polyclave Run per part (`codex` / `gpt-6.1-terra` / `medium`). Each Task is reviewed by one `claude` / `claude-sonnet-5-5` / `medium` Run.
  - The Tasks run in order, each from the previous one's verified branch, because they share `scm.rs`, `pr_gate.rs` and `proto.ts`.
  - Task 6 is a live check by the lead.
- **Gates (host, every part):** the same as batch 3:
  - fmt, clippy `-D warnings`, workspace tests;
  - for proto or UI changes: the proto check, `tsc`, build and browser tests;
  - the privacy scan;
  - native macOS and Windows CI on the merged head.

## What decision 16 means in code

- **Default, unchanged.**
  - The global `review_policy.scm_policy` stays as it is (`single_account` by default).
  - Polyclave never requires, and never silently sets, GitHub branch protection.
- **New per-repository setting:** "protected-branch mode", keyed by the GitHub `owner/repo` slug.
  - **Off.** The global policy applies.
  - **On, `second_account`.** The gate runs as `ScmPolicy::Strict` for that repository: the reviewer account approves the exact head on GitHub. This needs the reviewer token, so saving is refused without it.
  - **On, `designated_merger` with a GitHub login.** The gate runs as the new `ScmPolicy::DesignatedMerger`. Polyclave pushes, opens the PR, posts the review as `COMMENT` and requests a review from that login.
    - After the person approves in Polyclave, the gate waits for that login to approve and merge on GitHub.
    - Polyclave never merges in this mode. It records `merged` only when the merged head equals the reviewed SHA.
  - Turning the mode on without choosing (a) or (b) cannot be saved. "On but unconfigured" does not exist.
- **The one refusal.** A repository still on single-account, whose base branch on GitHub requires an approving review. The preflight finds it and fails before any push, telling the user to turn the mode on for that repository.
- **Applying protection on GitHub.** It is a separate action, which the person confirms. It is offered only when the mode is on, and it is never automatic. When GitHub refuses because of the repository's plan, the mode still applies in Polyclave.

## Hard rules

These are batch 3's Hard rules 1–6 unchanged, including the standing test-literal authorization; read them in `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch3.md`. In addition:

1. **New enum variants.**
   - `ScmPolicy::DesignatedMerger` and `PrGateStatus::AwaitingMerger` are additive.
   - An existing exhaustive `match` gets the new arm. That is not a test change.
2. **Read-only GitHub except where a Task names a write.** The writes this batch adds:
   - requesting a reviewer (Task 3);
   - one PR comment on approval (Task 3);
   - applying protection (Task 4, person-confirmed only).
3. **No merge in designated-merger mode.** No code path in that mode may call a merge or enable auto-merge. A test must prove it.
4. **UI.** Only the changes Task 5 names.

## Task 1 split (lead decision, in advance)

Task 1 is done in two parts, one Run and one commit each:
- **Part 1a — commit `feat(hub): store a protected-branch mode per repository`:** Do items 1–3 and their tests (proto, store, routes and validation).
- **Part 1b — commit `feat(hub): resolve the gate policy from the repository setting`. Base: Part 1a.** Do items 4–5 and their tests (effective policy, gate snapshot, defaults, `DesignatedMerger` escalation).

## Task 1 — Store and API: per-repository protected-branch mode

Commit `feat(hub): store a protected-branch mode per repository`.

Do:
1. **Proto (`crates/polyclave-proto/src/dto.rs`):**
   - `ScmPolicy::DesignatedMerger` (serde `designated_merger`);
   - `ProtectedMode { SecondAccount, DesignatedMerger }` (snake_case);
   - `RepoScmSettingDto { repo_slug: String, protected_mode: Option<ProtectedMode>, merger_login: Option<String>, updated_at: String }`;
   - `PrGateStatus::AwaitingMerger`.

   Regenerate `proto.ts`.
2. **Store.**
   - New table `repo_scm_settings(repo_slug TEXT PRIMARY KEY, protected_mode TEXT, merger_login TEXT, updated_at TEXT NOT NULL)`, using the live-schema pattern.
   - Functions: `get_repo_scm_setting(slug)`, `list_repo_scm_settings()`, `set_repo_scm_setting(dto)`. Setting `protected_mode: None` deletes the row.
   - New nullable column `pr_gates.merger_login`.
3. **Routes:**
   - `GET /api/settings/repo-scm` lists every setting;
   - `PUT /api/settings/repo-scm` takes the body `RepoScmSettingDto` without `updated_at`.

   Validation, in order, each refusal a 400 or 409 with this exact text:
   - The slug matches `owner/repo`: 400 "repo_slug must be owner/repo".
   - `designated_merger` needs a `merger_login` matching GitHub's login rule (1–39 characters, alphanumeric or single hyphens, not starting or ending with a hyphen): 400 "a designated merger needs a GitHub login".
   - `second_account` needs the reviewer token to be present: 409 "add a reviewer account before choosing a second account". Check presence only; never read the value into a response or a log.
   - `merger_login` with `protected_mode` other than `designated_merger`: 400 "merger_login is only for a designated merger".
4. **Effective policy.** One function resolves it for a gate: `effective_scm_policy(repo_slug, stored_global, origin) -> (ScmPolicy, Option<String /* merger */>)`.
   - The order: local-only fallback exactly as today (no GitHub origin → `local_only`, unless the global policy is `strict`).
   - Otherwise the per-repository setting if present (`second_account` → `Strict`, `designated_merger` → `DesignatedMerger` with the login).
   - Otherwise the global policy.

   `prepare_pr_gate_run` and `pr_gate_defaults` both use this function. The gate snapshot stores the policy and `merger_login`. `PrGateDefaultsDto` gains `merger_login: Option<String>`.
5. **Until Task 3, `DesignatedMerger` gates escalate** `designated_merger_unavailable` before any push, with a Hub notice.

Tests (new):
- the PUT validation cases above;
- round trip and delete;
- the effective policy resolution: an override beats the global policy, the local fallback beats an override, and strict without an origin stays as batch 3 decided;
- the defaults route reports the override;
- a `DesignatedMerger` gate escalates without pushing (fake SCM records no push).

## Task 2 — Preflight: detect a required approving review on single-account

Commit `feat(hub): refuse single-account gates on branches that require an approving review`.

Do:
1. **The single-account branch of `GitHubScmClient::preflight_repo` (`crates/polyclave-hub/src/scm.rs`, about line 465) also reads, with the bot token:**
   - classic protection, `GET /repos/{o}/{r}/branches/{base}/protection`;
   - rules, `GET /repos/{o}/{r}/rules/branches/{base}` (the `pull_request` rule's `parameters.required_approving_review_count`).

   A 404 means none. A 403 (for example "Upgrade to GitHub Pro", or no admin rights) means "unknown", never a failure. The required count is the larger of the two readings.
2. **When the count is at least 1,** add the issue: "branch '<base>' requires an approving review; single-account cannot provide one. Turn on protected-branch mode for <owner/repo> with a second account or a designated merger." Fill `branch_protected`, `approval_required` and `required_approving_review_count` in the report.
3. **Backstop at approval.** If a single-account gate still meets `BLOCKED` at approval (protection that was unreadable, or added later), read the PR's `reviewDecision` through GraphQL. When it is `REVIEW_REQUIRED`, the 409 text says: "GitHub requires an approving review on this branch; single-account cannot provide one. Turn on protected-branch mode for <owner/repo>." Keep the existing text for other blocked states.

Tests (new, with the fake GitHub server in `scm.rs` tests):
- protection requiring 1 review → the preflight fails with the issue and no push happens;
- a rule requiring 1 review → the same;
- both 403 → it passes;
- 404 for both → it passes;
- approval with `BLOCKED` plus `REVIEW_REQUIRED` gives the new text;
- `BLOCKED` with another decision keeps the old text.

## Task 3 split (lead decision, in advance)

Task 3 is too large for one Worker turn. It is done in two parts, one Run and one commit each.

- **Part 3a — commit `feat(hub): open a designated-merger gate and wait for the merger`.** Do items 1–3.
- **Part 3b — commit `feat(hub): record a designated merger's merge from the observer`.** Base: Part 3a. Do items 4–5.

## Task 3 — Designated-merger mode

Do:
1. **Preflight, for `DesignatedMerger`.**
   - What the single-account preflight checks (push access, not archived).
   - `GET /repos/{o}/{r}/collaborators/{login}/permission` gives `write`, `maintain` or `admin`. Otherwise the issue is "<login> cannot merge into <owner/repo>".
   - The login is not the bot's login. Otherwise the issue is "the designated merger must be a different account".
   - No approval-count check: the merger supplies the approval.
2. **Open.**
   - Push and open the PR exactly as single-account does. The review is posted as `COMMENT` with the verdict first line.
   - Then `POST /repos/{o}/{r}/pulls/{n}/requested_reviewers` with `{"reviewers":["<login>"]}`. A failure here is a Hub notice, not a gate failure.
   - Auto-merge is never armed.
3. **Approval in Polyclave** (same `expected_sha` check as today).
   - Instead of merging: post one PR comment, "Approved in Polyclave for merge at <full sha>. @<login> please review and merge.", set `PrGateStatus::AwaitingMerger`, and send a Hub notice `pr_gate:<id>:awaiting_merger`.
   - Re-approving at the same head while awaiting or merged returns 200 and posts nothing.
4. **Observer (`crates/polyclave-hub/src/scm_observer.rs`, where `pr_state.merged` is handled, about line 298).** For a `DesignatedMerger` gate:
   - merged with the merged head equal to the gate's `head_sha` and the gate in `AwaitingMerger` → `Merged`, with the Hub notice "merged by <merged_by login>";
   - merged before Polyclave approval (gate still `AwaitingHumanApproval`) → `Escalated` with the reason `merged_without_host_approval` and a Hub notice. The merge is recorded, not undone;
   - merged at another head → the existing head-mismatch escalation;
   - a PR closed without merge → `Escalated`, reason `closed_by_merger`.
5. **Tests** (fake SCM):
   - the preflight issues;
   - a requested-reviewer call is made with the login;
   - approval posts one comment, sets `AwaitingMerger` and never calls merge or auto-merge (Hard rule 3; assert the fake recorded neither);
   - an idempotent re-approve;
   - each observer case above.

## Task 4 — Apply protection on GitHub (person-confirmed)

Commit `feat(hub): apply github branch protection on request`.

Do:
1. **Route** `POST /api/settings/repo-scm/apply-protection` with the body `{ "repo_slug": "...", "base_branch": "...", "confirm": true }`.
   - Refused with 409 "turn on protected-branch mode first" unless the repository's mode is on.
   - Refused with 400 "confirm must be true" unless `confirm` is literally `true`.
   - Not callable from any Hub or Worker MCP tool.
2. **Read existing protection** with the bot token.
   - **Present:** `PATCH .../protection/required_pull_request_reviews` with `required_approving_review_count: 1`, keeping its other fields as read. Nothing else changes.
   - **Absent:** `PUT .../protection` with `required_status_checks: null`, `enforce_admins: false`, `required_pull_request_reviews: {required_approving_review_count: 1}` and `restrictions: null`.
3. **Responses.**
   - A 403 whose message mentions upgrading or the plan → 409 "GitHub does not offer branch protection for this repository's plan; protected-branch mode still applies in Polyclave".
   - Another 403 → 409 "the GitHub account cannot change branch protection here".
   - Success → 200 with the resulting `required_approving_review_count`.
   - Never return a raw GitHub body.
4. **Tests** (fake GitHub):
   - the PATCH-when-present path keeps the existing checks;
   - the PUT-when-absent body;
   - the plan 403 message, the other 403, the mode-off refusal and the missing confirm.

## Task 5 — UI: repository merge settings and the awaiting-merger state

Commit `feat(ui): set protected-branch mode per repository`.

Do:
1. **Settings (`apps/polyclave-app/ui/src/views/settings.ts`): a "Repository merge" section.**
   - It lists the saved settings, and offers to add one for a slug. Suggest the slugs of known sessions' GitHub origins through the defaults of their latest done Run; a free `owner/repo` field is enough when none is known.
   - Per repository:
     - a "Protected branch" switch;
     - when on, a required choice: "Second GitHub account" (disabled, with the hint "add a reviewer account first", when the reviewer token is absent) or "Designated merger" with a login field;
     - Save stays disabled until the choice is valid.
   - Server errors show their text.
   - An "Also turn on protection on GitHub" button opens a confirmation dialog naming the repository and branch, then calls the Task 4 route and shows its result text.
2. **Gate dialog and cards.**
   - The PR gate dialog's policy line shows the effective mode, including "designated merger: <login>".
   - A gate in `AwaitingMerger` shows "Waiting for <login> to merge on GitHub" and a link to the PR, with no approve button.
   - The Batch 3 nit: for `local_only`, the repository field is labelled "Local result branch" and looks read-only.
3. **i18n:** every new string in English and Simplified Chinese.
4. **New browser test `tests/repo-scm-settings.mjs`** (fake API):
   - Save is disabled until a choice is made;
   - the second-account option is disabled without a reviewer token;
   - the PUT body for each mode;
   - the confirmation dialog appears before the apply call, and nothing is called on cancel;
   - an `AwaitingMerger` gate card;
   - no horizontal overflow at 1440 and 375.

   Add it to `test:browser`.

## Task 6 — Batch 3 follow-ups (small)

Commit `fix: close batch 3 review follow-ups`.

Do:
1. Re-approving a merged single-account or strict GitHub gate at its own head returns 200, as a local gate does. Today it returns 409 "The host refused this operation".
2. `PUT /api/settings/review-policy` without `auto_gate_on_done` keeps the stored value instead of turning it off.
3. Remove `.expect("local slug")` in the defaults derivation. A missing local slug falls back to `local/<repository directory name>`, with the directory name taken from `repo_cwd`.
4. The gate-defaults in-flight marker in `apps/polyclave-app/ui/src/views/flows.ts` is keyed by Run id, and is cleared after 15 seconds if the request never settles.
5. Tests:
   - re-approve parity;
   - the policy PUT keeps the flag;
   - a browser-test case for a click on a second Run while the first Run's defaults are pending.

## Task 7 — Live check (lead, on the host)

On the private acceptance sandbox, whose `main` requires 1 approving review:
1. **Single-account.** The preflight refuses before any push: no new branch or PR appears on GitHub, and the Hub notice carries the new text.
2. **Designated merger.** It needs a second, real GitHub account with write access. The lead asks the user for one. Without it, this stays fixture-only and is reported as such.
3. **Apply protection.**
   - On the sandbox, where protection exists, it is a no-op PATCH: verify the checks list is unchanged afterwards.
   - On a free-plan organization's private repository, the lead only reads the 403 path with a dry call on a scratch repository the user names. Never on a real project without the user's yes.
4. **Record** the results in `HANDOFF.md`, keeping what was verified only with fakes separate.

## Done means

- All gates are green on every Task and on the merged head, including native macOS and Windows CI.
- Each Task has been reviewed.
- Task 7 has been run and recorded.
- `PLAN-ISSUES.md` holds every lead decision taken during the batch.
