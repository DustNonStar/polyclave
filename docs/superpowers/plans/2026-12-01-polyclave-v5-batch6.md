# Polyclave v5 — batch 6B: refusal reasons, Ticket close, merge modes, 6A carry-overs, UI and README

- **Base:** latest `main` after Batch 6A (`HANDOFF.md`, "Lead handover: Claude → Gemini (after batch 6A)").
- **Source:**
  - `PLAN-ISSUES.md` open items from Batch 5 ("Batch 5 — items left for a later batch", the flaky `scm_events_route_to_the_owning_hub_and_wake_it`, and the profile switch with no reason);
  - the review nits in `docs/superpowers/reviews/2026-12-01-batch5/` and Batch 6A (`HANDOFF.md`, "Open items carried into batch 6B");
  - User decision 18 (2026-12-01): per-repository merge modes, and Tickets that close themselves after the merge;
  - Batch 6A completed `agy` over ACP (old Task 1), `dsh` Worker/Hub/Reviewer, `polyclaved mcp-lead`, and Seatbelt confinement for `agy` and `dsh` Workers (spec decisions 19 and 20). Task numbering below starts at Task 2 to match `NEXT.md` and prior references.
- **Dispatch:**
  - Each Task is one Polyclave Run (`codex` / `gpt-6.1-terra` / `medium`), reviewed by one `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id) Run (user, 2026-12-02).
  - Order: **Task 2** starts from `main`. **Task 3** (merge modes) starts after Task 2 is merged, because it reuses Task 2's Ticket close and `status_detail`. **Task 4** (UI and README) starts after Task 3 is merged, because it shows and describes Tasks 2 and 3. **Task 5** is the lead's live check.
- **Ticket paths:** `crates`, `bins`, `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `README.md`, `README.en.md` and `PLAN-ISSUES.md`.
- **Gates:** run on the host on every Task:
  - `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and `cargo test --locked --workspace`;
  - for proto or UI changes, `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`, `tsc --noEmit`, `npm run build`, and `npm run test:browser`;
  - `bash scripts/privacy-scan.sh` (must print `clean`);
  - native macOS and Windows CI on the merged head.
- **Platform & privacy reminders (`docs/LESSONS.md` lessons 34 and 35):**
  - Keep macOS-only imports and code under `#[cfg(target_os = "macos")]`, join paths segment by segment, and gate Unix-only symlink/permission/tty assertions appropriately so Windows CI stays green.
  - Reviewers must use repository-relative paths only (no local absolute paths, `file://` links, Windows user-profile literals, or long `task-`-prefixed filenames).

## Sandbox summary (spec decisions 19 and 20, completed in Batch 6A)

- **Codex Workers** run in `workspace-write`.
- **Claude, `agy`, and `dsh` Workers** run under the host macOS Seatbelt profile (`requires_external_isolation: true`, enforced; hosts without it, including Windows, refuse them). `agy` Workers run without nested `agy --sandbox`, may read the user's login keychain and use loopback ports (accepted risk, decision 19), and `agy` and `dsh` Workers get per-turn scratch dirs and scoped pseudo-terminals.
- **`dsh`** uses the user's own login (`~/.dsh/.credentials.yaml` linked on Unix / copied on Windows, `credentials` plugin re-enabled in the overlay) and layers `~/.dsh/profiles/headless/cordis.patch.yml` (decision 20).
- Batch 6B Task 2 adds `~/.config/gcloud` to the Seatbelt sensitive-read denials (`crates/polyclave-adapters/src/claude.rs:260`).

## Merge mode decision (user, 2026-12-01; spec decision 18)

Each repository chooses how an approved review turns into a merge:
- `human` (the default): the gate waits in `awaiting_human_approval` for the person, as decision 11 says today.
- `direct`: the host merges as soon as the safety floor below holds.
- `by_risk`: the host merges a low-risk gate as soon as the floor holds; a high-risk gate waits for the person.

**The safety floor.** No mode skips it. If any part fails, the gate waits for the person.
- Every selected reviewer returned `approve`.
- The head is the exact R1-verified `result_sha` the reviewers saw.
- The gate has no scope violations.
- **CI:** every check run GitHub reports for that exact head has completed successfully, and none is pending. If GitHub reports no check runs, the host waits one observer poll after the review finishes before treating the repository as having no CI. `local_only` gates have no GitHub checks; they need the host's own `host_run` result if the Ticket requires one.
- The host is not paused.

**High risk.** These rules are added to `host_high_risk_reason` (`crates/polyclave-hub/src/pr_gate.rs:1084`):
- any scope violation;
- a deleted or modified existing test file (a path under `tests/`, or a file name containing `test` or `spec`, that exists at the base);
- a per-repository list of extra sensitive path prefixes.

The Hub can still raise the risk, but it can never lower it.

**Where it applies.** The mode applies where Polyclave merges itself: single-account, `strict` and `local_only`. A `designated_merger` repository always waits for that person on GitHub; its setting is ignored, and the UI says so.

**Tickets close themselves.** When a gate becomes `merged`, by any mode or by the designated merger, the host closes the Ticket as `done` if no Run under it is `pending` or `running` and no other gate under it is open. It then tells the Hub.

## Hard rules

Batch 3's Hard rules 1–6 apply unchanged, including the standing test-literal authorization. Batch 5's three added rules also apply:
- a refusal states its cause;
- UI changes ship with `DESIGN.md`;
- browser tests print one `ok` line per width.

In addition:
1. **No token on disk for agy.** No path, new or old, may write a token-bearing `mcp_config.json` or settings file for `agy`. The bearer token reaches agy only inside the ACP `session/new` or `session/load` parameters.
2. **Existing tests:** change them only where a Task names the exact test. Record each change in `PLAN-ISSUES.md` with the old and new assertion.

## Task 2 — Refusal reasons, Ticket close, test debt and Batch 6A carry-overs

Commit `fix(hub): refusal reasons, manual ticket close, gate failure detail, profile models and test debt`.

Do:
1. **Profile switch** (`crates/polyclave-store/src/hub.rs:750-763`, `POST /api/sessions/{id}/profile` in `bins/polyclaved/src/hub_api/http.rs:106`):
   - an unknown model gives 409 `"model <m> is not offered by profile <p>; choose one of: <list>"`;
   - a running turn gives 409 `"stop the Hub turn before switching profile"`;
   - an unknown profile gives 404 `"profile not found"`.
2. **Ticket tool refusals** (`bins/polyclaved/src/hub_api/tools.rs:412`, `ticket_tool`, batch 5 Task 1 nit 3):
   - a missing `title` or `mandate`, a non-`active` status on create, and the update branch's `.map_err(|_| Error::Policy)` each return `Refused` with their cause.
   - Keep `Policy` only for real policy refusals, such as a session the caller does not own.
3. **One constant** for the Ticket budget bound (nit 4): `MAX_TICKET_RUNS = 20`, defined in `polyclave-store`, used by `triage.rs`, `store/hub.rs` (`max_runs` and `add_runs`) and the refusal texts. The SQL `CHECK` stays as it is.
4. **Gate notices after a lost race** (batch 5 Task 2 nit 1, `crates/polyclave-hub/src/pr_gate.rs` and `crates/polyclave-store/src/stage2.rs:828-855`):
   - skip the `"awaiting human approval"` notice when the guarded write returned a different status.
   - Document the terminal early return on `begin_revise_round` and `await_human_approval` (`crates/polyclave-store/src/stage2.rs`, nit 2).
5. **Close a Ticket by hand.** Today only the Hub's `create_or_update_ticket` tool can move a Ticket to `done` or `cancelled` (`bins/polyclaved/src/hub_api/tools.rs:668`). The host has no HTTP route for it, so finished Tickets stay `active`.
   - Add `POST /api/tickets/{id}/close` with body `{"status": "done" | "cancelled"}`, next to `/tickets/{id}/extend` (`bins/polyclaved/src/hub_api/http.rs:104`).
   - Add a store method beside `extend_ticket_budget` (`crates/polyclave-store/src/hub.rs:493`) that moves `active`, `proposed` or `blocked_on_user` to the given status, and publishes the Ticket change the way `publish_ticket` does.
   - Refusals, each with its reason:
     - 409 `"this ticket still has a pending or running run"` while any Run under it is `pending` or `running`;
     - 409 `"this ticket is already <status>"` when it is already `done` or `cancelled`;
     - 404 `"ticket not found"`.
   - A closed Ticket refuses dispatch and `extend`, exactly as a `done` Ticket does today.
6. **Failed PR Gate reason on the gate** (Batch 6A carry-over):
   - Add nullable `status_detail TEXT` to `pr_gates` (`crates/polyclave-store/src/stage2.rs:174` and `rebuild_pr_gates` at `:88`, using live-schema `ALTER TABLE` without bumping `user_version`).
   - Add `pub status_detail: Option<String>` to `PrGateDto` (`crates/polyclave-proto/src/dto.rs:663`) and regenerate `apps/polyclave-app/ui/src/generated/proto.ts`.
   - Record the sanitized failure reason on the gate whenever it transitions to `PrGateStatus::Failed` (`bins/polyclaved/src/hub_api.rs:1767`, `crates/polyclave-hub/src/pr_gate.rs:1341, 1348, 1975`).
7. **Hub `agy-cli` and `dsh-cli` model discovery and selection** (Batch 6A carry-over):
   - Extend `GET /api/profiles` (`bins/polyclaved/src/hub_api/http.rs:612`) and `POST /api/sessions/{id}/profile` (`crates/polyclave-store/src/hub.rs:750`) so `agy-cli` discovers models from `agy models` (with `"default"` always included; fallback to `["default"]` if unavailable) and `dsh-cli` discovers configured `provider/model` entries from the user's headless profile (`crates/polyclave-adapters/src/dsh.rs:54`, plus `"default"`; fallback to `["default"]`).
   - `hub_switch_profile` validates against the discovered/effective list (returning item 1's 409 with the offered list on an unknown model).
8. **Seatbelt sensitive-read denial & Batch 6A review nits**:
   - Add `".config/gcloud"` to the denied home subpaths in `crates/polyclave-adapters/src/claude.rs:260` and cover it in `crates/polyclave-adapters/tests/worker.rs`.
   - Deduplicate the three `PassThroughIsolation` definitions in `crates/polyclave-core/tests/worker.rs:1366, 1483, 1595`.
   - Add a negative assertion for another session's tty in the macOS Seatbelt PTY test.
9. **Tests:**
   - The batch 5 Task 1 nits:
     - (1) `gate_tool_accepts_run_id_alone_and_schema_marks_defaults_optional` also asserts the gate's `branch` is `polyclave/<runId>` and its title is the instruction's first line. This is an authorized strengthening of that test.
     - (2) an MCP `create_or_update_ticket` refusal comes back as an `isError` text.
     - (7) the HTTP gate route's `"run not found"` text.
   - **Flaky test** `scm_events_route_to_the_owning_hub_and_wake_it` (`bins/polyclaved/src/hub_api/tests.rs:2163`): count only `source == "host"` messages for the other Hub. This is the one authorized change to that test; record it in `PLAN-ISSUES.md`.
   - **Completion sink** `completion_sink_offers_gate_once_per_settled_run` (`bins/polyclaved/src/hub_api/tests.rs:6768`, batch 5 tests review A1, A2):
     - count sink invocations with a counting wrapper, or count `hub_enqueue` attempts, and assert exactly one per settle;
     - wait for the offer row itself instead of any Hub event.
     This is the one authorized change to that test; record it in `PLAN-ISSUES.md`.
   - Each new refusal text above, `status_detail` on failed PR Gates, `agy-cli`/`dsh-cli` profile model discovery and switch validation, and `.config/gcloud` Seatbelt denial.
   - Ticket close: `done` and `cancelled` both succeed; each refusal returns its text; a closed Ticket refuses dispatch and `extend`.

## Task 3 — Per-repository merge modes and automatic Ticket close

Commit `feat(hub): merge by repository mode and close tickets after the merge`.

Do:
1. **Setting** (`crates/polyclave-store/src/repo_scm.rs:7`, table `repo_scm_settings`):
   - add the nullable columns `merge_mode` (`human` | `direct` | `by_risk`; null means `human`) and `extra_sensitive_paths` (a JSON array of path prefixes). Use the live-schema pattern, with no `user_version` change.
   - Extend `RepoScmSettingDto` (`crates/polyclave-proto/src/dto.rs:68`) and `GET`/`PUT /api/settings/repo-scm`. Regenerate `proto.ts`.
   - `PUT` refuses an unknown mode, or a path prefix that is empty, absolute or contains `..`, each with its reason.
2. **Risk** (`host_high_risk_reason`, `crates/polyclave-hub/src/pr_gate.rs:1084`): add the three rules from the decision above.
   - Return a distinct reason for each: `"outside the ticket's allowed paths"`, `"changes an existing test"`, `"repository sensitive path"`.
   - Base the test-file rule on the base tree in the mirror, not on the Worker's report.
3. **Automatic merge.** Where the running gate today writes `AwaitingHumanApproval` after the reviews (`crates/polyclave-hub/src/pr_gate.rs`), consult the repository's mode.
   - `direct`, or `by_risk` with a low-risk gate: the gate goes to a new status, `awaiting_checks`. When the safety floor holds, the host runs the same merge path `approve_pr_gate` uses, with `expected_head_sha` set to the gate head and the actor recorded as `host:auto`.
   - When the floor fails (a check failed, a scope violation appeared), the gate goes to `awaiting_human_approval` with the reason in `status_detail` (from Task 2) and a Hub notice.
   - The observer (`crates/polyclave-hub/src/scm_observer.rs:180`, `record_check_runs`) re-checks `awaiting_checks` gates on each poll.
   - Add `awaiting_checks` to the `pr_gates` status CHECK through `rebuild_pr_gates` (`crates/polyclave-store/src/stage2.rs:88`), carrying every column (including `status_detail`).
4. **Ticket auto-close.** After a gate becomes `Merged` (`pr_gate.rs` and `scm_observer.rs`), close its Ticket as `done` under the rule in the decision above, using Task 2's store method. Enqueue a Hub notice: `"Ticket <id> closed: PR #<n> merged"`.
5. **Tests:**
   - each mode × low or high risk × floor holds or fails gives the right status;
   - `designated_merger` ignores the mode;
   - each new risk rule, including a modified test file and an extra sensitive path;
   - CI: one failing check returns the gate to `awaiting_human_approval` with `status_detail`; no checks merges after one poll;
   - the Ticket closes after a merge, and stays open while another Run is running;
   - the settings route refuses bad input with its reason.

   Do not change any existing test, except those that assert the full `pr_gates` CHECK list; list each one in `PLAN-ISSUES.md`.

## Task 4 — UI nits, failed gate reason, merge mode and README

Commit `fix(ui): honest settings hints, profile refusals, ticket close, gate detail and merge mode; docs: agy, dsh, mcp-lead, sandbox and merge modes`.

Do:
1. **Settings** (`apps/polyclave-app/ui/src/views/settings.ts`, batch 5 Task 3 nits 1, 2 and 4):
   - When `api.scmAccounts()` fails, do not show `"add a reviewer account first"` and do not disable `"Second GitHub account"`. Show `"Could not read the reviewer account"` instead.
   - When `repoScmSettings()` fails, saving a repository asks for confirmation that it may overwrite an existing setting.
   - `tests/repo-scm-settings.mjs` asserts the `"Saved; reload to refresh"` path and the one-request-failed path.
2. **Profile switch errors** show the server's text from Task 2 in the session's profile control.
3. **Close a Ticket from the inspector.**
   - In the Tickets list (`apps/polyclave-app/ui/src/views/inspector.ts`), an open Ticket with no pending or running Run gets a `"Close"` button that uses the Second Tap confirm row with Done and Cancel ticket choices.
   - A refusal shows the server's text.
   - Add a `DESIGN.md` entry and a browser test with `ok` lines at 1440 and 375.
4. **Merge mode and gate detail:**
   - In the repository merge section (`apps/polyclave-app/ui/src/views/settings.ts`):
     - a three-way choice: `"Ask me every time"` (default), `"Merge when checks pass"`, `"Merge low-risk changes; ask for high-risk ones"`;
     - an editor for the extra sensitive paths;
     - for `designated_merger`, the choice is disabled with `"The designated merger always merges on GitHub"`.
   - The gate card shows `"Waiting for checks, then merging automatically"` for `awaiting_checks`, and renders `status_detail` when a gate fails or falls back from `awaiting_checks` to approval.
   - Extend `tests/repo-scm-settings.mjs` with `ok` lines at both widths.
5. **README.md and README.en.md**, the same content in each:
   - the verification table and vendor docs cover `agy` (Worker, Hub with `host_tools_only`, and PR Gate reviewer over ACP), `dsh` (Worker, Hub, and PR Gate reviewer using the user's login and configured models), and `polyclaved mcp-lead` over stdio;
   - the `"PR Gate modes"` section gains the three merge modes, the safety floor, the risk rules and automatic Ticket closing;
   - a sandbox section that states the Worker sandbox model from spec decisions 19 and 20 (Codex in `workspace-write`; Claude, `agy`, and `dsh` under the host macOS Seatbelt profile; `agy` keychain/loopback notes and `dsh` login/headless profile layering).
6. i18n in English and Simplified Chinese. The lead runs the hand check at 1440 and 375.

## Task 5 — Live check (lead, on the host)

1. **Refusals & Hub model selection.** Check the profile switch refusal texts, a Ticket tool refusal, and switching a Hub session on `agy-cli` / `dsh-cli` to a discovered non-`default` model live.
2. **Failed PR Gate `status_detail`.** Trigger or inspect a failed gate and verify `status_detail` is recorded on the gate and rendered in the UI.
3. **Merge modes**, on the free-plan scratch repository:
   - `direct`: a small change merges by itself after checks, and its Ticket closes;
   - `by_risk`: a change to a test file stops at `awaiting_human_approval` with `"changes an existing test"`; a docs change merges by itself;
   - `human`: a gate waits for approval as before.
   - Set the scratch repository back to its previous mode afterwards.
4. **Close the stale Tickets.** Close the 32 finished `active` Tickets (`HANDOFF.md`) as `done` through `POST /api/tickets/{id}/close`, and check that the inspector no longer offers Dispatch for them.
5. **UI hand check.** Capture and check 1440 px and 375 px views for the Task 4 changes.
6. **Record** the results in `HANDOFF.md`.

## Done means

- All gates are green on every Task and on the merged head, including native macOS and Windows CI.
- Each Task has been reviewed by `agy` / `gemini-4-hydrogen-medium`.
- Task 5 has been run and recorded.
- The `PLAN-ISSUES.md` items named under Source are marked resolved, or carried forward with a reason.
