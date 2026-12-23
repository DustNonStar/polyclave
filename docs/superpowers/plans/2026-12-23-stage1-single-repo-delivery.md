# Stage 1 work list, single-repository delivery

2026-12-23 UTC · stage 1 authorized by the user on 2026-12-22 (local date), starting with the wake trial. Design: [D37 §4.1](../specs/v5/37-host-autonomous-scheduling.md), [D50 §10](../specs/v5/50-durable-execution.md), [D17](../specs/v5/17-authorization.md), [D28 §7](../specs/v5/28-review-sampling.md), [roadmap](v5/58-roadmap.md). Stage 2 needs the user's confirmation.

Rules as in stage 0: small jobs that merge on their own, Runs through Polyclave, independent review, host gate, exact-head CI, privacy scan. The external lead merges with the checklist of the [lead handover](../../handoff/lead-handover-2026-12-23.md).

## Order

| Job | Runs | Needs |
|---|---:|---|
| A `s1-lead-wait` | 2 | none |
| B PerRun inventory, read-only, by the lead | 0 | none |
| C `s1-local-landing` | 2 | A, B |
| Small fix `s1-sweep-and-sandbox-test` | 2 | C |
| D `s1-explicit-gate-kind` | 2 | C |
| E `s1-hosted-job-delivery` | 2 | D |
| F `s1-three-tier-scope` | 2 | E |
| G `s1-project-check-list` (parallel track 1) | 2 | F |
| H `s1-old-test-rerun` (parallel track 2) | 1 | F |
| I `s1-stage-branch-and-receipt` (parallel track 3) | 1 | F |
| J `s1-ui-gate-kind` (parallel track 4) | 1 | F |
| K `s1-local-cleanup-and-integration` | 2 | G, H, I, J |
| L `s1-delivery-drill` | 1 | K |

Jobs from D on get their own section later. They follow the stage 1 row of the roadmap: smallest durable steps for one delivery, the three authorization scopes, the project check list, old-test rerun, then JobBranch from review to cleanup, local before hosted. PerRun is deleted only when every condition of D50 §10 is proven.

## Trial: how to wake an open Claude Code session

Checked on 2026-12-23 UTC against the official documentation and in the lead's own desktop session.

| Way | Result |
|---|---|
| A command started with `run_in_background` that ends when something happens | **Chosen.** The end of the command started a new turn in the idle desktop session every time in stage 0. The documentation gives no time limit for the desktop app, and does not state the wake itself, so a manual check stays as fallback. Costs no model use while waiting |
| `claude -p --resume <id>` | Not for an open session. The [documentation](https://code.claude.com/docs/en/sessions) warns that two processes write one transcript and messages can be missing later. The host cannot prove that a session is closed |
| Channels | Research preview. Own channels need a development flag, delivery guarantees and desktop support are not documented. Look again when it is stable |

So the host does not start or resume a vendor client. It offers a wait that ends, and the client's own mechanism does the rest. Any client that can wait for a command can use it. The wait dies with the session, therefore the position must be stored on the host.

## Job A · s1-lead-wait

Today `wait_runs` needs the Run ids in advance, and events during an absence are not reported again. The journal `change_log` already has an increasing sequence.

**A1 `feat(daemon): tell the external lead what needs it next`**

- `GET /api/controller/wait?repo_cwd=&epoch=&timeout=` (1..300 s) and `POST /api/controller/ack` with `repo_cwd`, `epoch`, `cursor`, behind the existing local authentication.
- One stored position per project, the last journal sequence that the lead confirmed. Reading never moves it. An ack only moves it forward, never past the journal head, and only for the current epoch in `external_hub` mode. A repeated ack is harmless.
- Items come from the present state of what changed after the position, one per object, only for this project: a Run that ended and is not resolved and whose Ticket is not done or cancelled, a gate that needs attention, a Ticket that waits for the user. Use the shared attention rules in `polyclave-proto`. Something already handled is not reported.
- One wake per Ticket: a `done` Run is held back while another Run of its Ticket is pending or running. Anything that needs attention answers at once. An answer contains everything known, held items too.
- The answer has the cursor to acknowledge and per item sequence, topic, id, status, Ticket id. No instructions, reports, titles, paths or secrets.
- No stored position yet, or a trimmed journal: answer at once with the open items of the project, at most 50 plus the total, and say `resync`.
- Another mode or epoch, also while waiting: a distinct conflict answer. It never answers with items for a lead that has lost control.
- Waiting changes no state, starts no Run and wakes no Hub. Shutdown ends a wait at once.

**A2 `feat(cli): add polyclaved wait`**

- `polyclaved wait [--repo <path>] [--ack <cursor>] [--timeout-secs <n>]`. Default repository is the current folder, default time 3 hours. It acknowledges first if asked, then waits, prints one JSON line and ends.
- Exit codes: 0 items, 124 time over, 5 control lost, 4 daemon not reachable for two minutes, 2 usage. A daemon restart in between does not end the wait. It never starts a daemon.
- Real path test: a real daemon process, a Run that ends, the command prints it and ends. Without ack a second call prints the same item, with ack it waits. A daemon restart during the wait loses nothing.
- Short section in `scripts/lead/README.md`: start it in the background after each dispatch, one at a time, treat a wake as a hint and read the state.

Paths A1: `crates/polyclave-store/`, `crates/polyclave-proto/src/attention.rs`, `bins/polyclaved/src/`. Paths A2: also `bins/polyclaved/tests/` and `scripts/lead/README.md`.

Out of scope: starting or resuming vendor clients, the internal Hub wake, notification channels, CI events, any page change.

## B · PerRun inventory, done by the lead on 2026-12-23 UTC

Read on af600068, no code run. The kind is never given by a caller. A gate is a job gate only if the branch or the base of the Run starts with `lead/`, everything else becomes PerRun. The ledger of the owner holds three gates, all PerRun and `local_only`: two wait for a human, one is escalated.

- Local projects: job gates can already review, check, merge, settle and clean up. Only PerRun can gate a Run without a lead branch, publish a result without moving the base, and run without a review. An approval of a PerRun gate publishes a branch, an approval of a job gate moves the base branch. Changing the default changes what an approval does, so it needs a decision of the user first.
- Hosted projects: only PerRun gates push, open a pull request, approve and merge. An approval of a hosted job gate answers 409. Moving the default first would strand hosted projects.
- Confirmed gaps in local delivery, all from an interruption between two writes: (1) a published result is recorded as `merged` before its settlement journal exists, after a crash in between the Ticket is not closed, no notice is sent and a new approval returns early. (2) A job merge that moved the job branch but not the base can never be repeated, because the retry sees another old job tip than the stored intent. (3) A gate left in `approved` is not picked up again and raises no attention.

Order from here: C closes these gaps, D makes the kind explicit and recorded at admission, then the shared step record for hosted job delivery, then the callers in the order automatic, Hub tool, MCP, page.

## Job C · s1-local-landing

**C1 `fix(delivery): record a local publication and its settlement in one step`**

- After the result branch moved, write `merged`, `result_published_sha`, the approval record and the settlement journal in one transaction. Reuse the atomic checkpoint for local results that exists and is unused, or remove it. Do not keep two ways.
- An old gate that is `merged` with a published result and no journal stays readable and is never settled by itself.
- A gate in `approved` that waits for the human decision reaches `awaiting_human_approval` in one write, or is picked up at startup, for both kinds and only if `local_only`. The approval of the reviewers for that exact commit must still be there. It never merges anything.
- Test: a stop after the branch moved and before the record. A new approval completes it, the Ticket closes once and the notice comes once.

**C2 `fix(delivery): let a repeated approval finish an interrupted local merge`**

- If the stored intent matches the gate, the job branch is at its old tip or at the approved head and the base is at its expected commit, a new approval by the same approver for the same head goes on from there. All checks run again: authorization window, ownership of commits, review, host checks, clean checkouts.
- Any other state of the branches is refused and changes nothing. Startup never finishes a partial merge, it raises one notice that says what is missing.
- Test through the approval route: stop after the job branch moved, restart, approve again, both branches are at the head, the Ticket closes once. With a base that moved in between it is refused.

Out of scope: hosted delivery, a change of the default kind, new page elements.

Tests that store or compare paths also run once with the temporary folder behind a link, as on macOS and in CI.

## Small fix · s1-sweep-and-sandbox-test

**Task 1 `fix(core): do not mark build cache sweep partial when a removal failed`**

- In `TurnRunner::sweep_build_caches` (`crates/polyclave-core/src/runner.rs`), `partial` is currently set to `tally.busy || build_dirs.kept.contains_key("busy")`, so a busy item hides a failed removal when zero bytes were freed and prevents the failure from being counted.
- Apply the same rule as `BuildDirSweep::only_interrupted()`: `partial` is `true` only when a busy gate interrupted work **and** nothing eligible failed (`tally.retained == 0 && build_dirs.eligible == build_dirs.removed`, i.e. `done == eligible` once both passes are combined). Found by review Run `r8219a43d`.
- Real-path test through `TurnRunner::sweep_build_caches()` (and maintenance result accounting if applicable): when both a busy item and a failed removal occur in the same sweep with zero bytes freed, `partial` is `false` and `done < eligible`; when only a busy item is skipped and nothing failed, `partial` remains `true`.
- Paths: `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/src/runs.rs`, `crates/polyclave-core/src/runs/tests/build_sweep.rs`, `crates/polyclave-core/tests/`.

**Task 2 `fix(tests): fail fast or skip hub_close_cancels_active_workers_and_waits_for_settlement in blocked sandboxes`**

- First diagnose why `hub_close_cancels_active_workers_and_waits_for_settlement` (`bins/polyclaved/src/hub_api/tests.rs`) hangs inside a restricted Worker sandbox (it cost 60 and 10 minutes in Job C).
- Make the test skip or fail fast when the sandbox blocks the required primitive (e.g., loopback bind, nested sandbox-exec, or worker spawn), **without weakening** any assertion, timeout semantics, or coverage on the host.
- Note: `bins/polyclaved/src/hub_api/tests.rs` is ~397 KB (near the 400 KB privacy-scan limit). Keep edits to `tests.rs` minimal or move/place new helpers/tests under `bins/polyclaved/src/hub_api/tests/`.
- Real-path test: verify the existing test still exercises the full `Hub::close()` cancellation and settlement path on the host, and add a targeted regression test proving the sandbox-blocked path returns promptly instead of hanging.
- Paths: `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api/tests/`.

## Job D · s1-explicit-gate-kind

Today callers cannot pass an explicit `kind` (`per_run` or `job_branch`) when opening a PR gate; `prepare_pr_gate_run_with_resume` infers it from `job_branch` or a `lead/` prefix. Job D makes `kind` explicit at admission while keeping every existing default unchanged when `kind` is omitted (changing the default for local projects requires a separate user decision).

**D1 `feat(gate): accept explicit gate kind at admission without changing defaults`**

- Add `kind: Option<PrGateKind>` to `PrGateRunInputs` (`bins/polyclaved/src/hub_api.rs`) and `RunPrGateBody` (`bins/polyclaved/src/hub_api/http.rs`), and pass explicit `Some(...)` from `offer_pr_gate_for_done_locked`.
- In `prepare_pr_gate_run_with_resume`, honor explicit `kind` and refuse contradictions:
  - Resuming an existing gate with a mismatched `kind` is refused.
  - Explicit `per_run` with `job_branch` or a `lead/` branch is refused; explicit `per_run` on a `lead/`-based Run (without `job_branch` or `lead/` branch) is admitted as `per_run` instead of being forced to `job_branch`.
  - Explicit `job_branch` requires a valid `lead/` job branch and preserves all existing job-branch checks (including refusing `review_mode: off`).
  - Omitting `kind` preserves the exact existing default inference for both local and hosted projects.
- Real-path HTTP tests through `POST /api/pr-gates/{id}/run` (put new tests in a new file under `bins/polyclaved/src/hub_api/tests/` because `tests.rs` is near the 400 KB limit): explicit `job_branch`, explicit `per_run` on a `lead/`-based Run, contradictory `kind` requests refused without creating/mutating a gate, and omitted `kind` preserving defaults.
- Paths: `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/hub_api/job_branch_tests.rs`, `bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api/tests/`.

**D2 `feat(gate): expose explicit gate kind on Hub tool and lead MCP open_pr_gate`**

- Expose optional `kind` (`"per_run"` | `"job_branch"`) on:
  - Hub tool `run_pr_gate` (`RunPrGateTool` and its schema in `bins/polyclaved/src/hub_api/tools.rs`);
  - Lead MCP tool `open_pr_gate` (schema, argument validation, and forwarding in `bins/polyclaved/src/lead_mcp_tools.rs`).
- Real-path tests:
  - `bins/polyclaved/src/lead_mcp_tests.rs`: schema exposes `kind`, `open_pr_gate` forwards `kind` in the POST body and rejects invalid values/types.
  - Hub tool test (`bins/polyclaved/src/hub_api/tests/`): `hub.call_tool(..., "run_pr_gate", ...)` forwards explicit `kind` and rejects invalid/contradictory `kind`.
- Paths: `bins/polyclaved/src/hub_api/tools.rs`, `bins/polyclaved/src/lead_mcp_tools.rs`, `bins/polyclaved/src/lead_mcp_tests.rs`, `bins/polyclaved/src/hub_api/tests/`.

Out of scope: hosted JobBranch approval/merge execution (Job E), changing any default gate kind, UI/page changes.

## Job E · s1-hosted-job-delivery

Join the host's existing review, privacy scan, native Git push, PR open, CI check, merge, and settlement pieces for hosted (`ScmPolicy != LocalOnly`) `JobBranch` gates so the host can publish and merge GitHub job branches itself after human approval. Local `JobBranch` gates keep their existing behavior unchanged.

**E1 `feat(delivery): publish and open PR for hosted job-branch gates`**

- In `crates/polyclave-hub/src/pr_gate.rs`, extract/reuse the hosted publication path used by `execute_per_run_pr_gate` (`confirm_review_base`, `publication_stopped`, `check_publication_source`, `publication::draft`, `push_verified_sha`, `open_or_find_pr`, `record_pr_opened`, sanitized review publication via `link_published_review`, `request_designated_review`) so `execute_job_branch_gate` runs it when `req.scm_policy != ScmPolicy::LocalOnly` after reviews and host checks pass, before entering `AwaitingHumanApproval`.
- Preserve idempotency across interruptions/restarts: do not duplicate PRs or already-linked reviews, never force-push or overwrite a moved remote branch, never auto-merge before human approval, and keep `ScmPolicy::LocalOnly` `JobBranch` gates unchanged.
- Real-path test through `execute_job_branch_gate` (fake `ScmClient` + `GitPusher` + real bare mirror, under `crates/polyclave-hub/src/pr_gate/`): review + host checks pass -> baseline verified -> `lead/<job>` pushed -> PR opened and recorded -> approved reviews published -> `AwaitingHumanApproval`; privacy/draft refusal escalates without pushing; restart/resume after PR open does not duplicate PR or reviews.
- Paths: `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/src/stage2/`.

**E2 `feat(delivery): allow approving and merging hosted job-branch gates through the host`**

- Lift the 409 block for hosted `JobBranch` gates in `bins/polyclaved/src/hub_api.rs` (`approve_pr_gate_by`) and `crates/polyclave-hub/src/pr_gate.rs` (`merge_or_arm_approved_gate`), while keeping the 409 guard for `LocalOnly` gates inside `merge_or_arm_approved_gate` so local gates stay on `approve_local_pr_gate`.
- For hosted `JobBranch` approval in `merge_or_arm_approved_gate`, enforce all existing safety gates (exact-SHA match, authorization window, not paused, no scope violations, approved reviews for `expected_sha`, host checks passed when recorded/required, PR open at `expected_sha`, CI checks satisfied) and complete delivery through `checkpoint_hosted` + `settlement::settle` (closing the Ticket once and cleaning up the merged job branch and Run branches).
- Real-path HTTP test through `POST /api/pr-gates/{gate_id}/approve` in a new file under `bins/polyclaved/src/hub_api/tests/` (keeping `tests.rs` under the 400 KB limit): approving a hosted `JobBranch` gate merges (or arms auto-merge when CI is pending), records `Delivery::Hosted`, settles and closes the Ticket once; stale SHA, missing PR, global pause, or failed checks are refused without merging; restart after GitHub merge replays settlement cleanly without re-merging.
- Paths: `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/`, `crates/polyclave-hub/src/settlement.rs`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/job_branch_tests.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api/tests/`.

Out of scope: switching default gate kinds, UI/page changes, deleting `PerRun`.

## Job F · s1-three-tier-scope

Implement the first version of D17's three-tier file scope (explicit `allowed_paths`, pre-authorized `expandable_paths`, and `protected` zone) so Tickets can safely expand into pre-approved adjacent modules/tests without cancelling and recreating the Ticket, while protected files can never be unlocked by ordinary expansion. Also fix the non-blocking `resume_gate_id` nit from Job E (`r60eb0361`).

**F1 `feat(scope): add three-tier file scope classification and protected-zone guard`**

- In `crates/polyclave-core/src/scope.rs`, add three-tier scope classification (`ScopeTier`: `Allowed`, `Expandable`, `Protected`, `OutOfScope`) and default protected-zone patterns (credentials/env files, `.github/workflows/**`, `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `migrations/**`) plus custom `protected_paths` and `forbidden_paths`.
- Protected and forbidden rules always override `expandable_paths` (widening an expandable directory never unlocks a protected or forbidden file); preserve exact directory-boundary, literal-path, and rename-both-ends semantics.
- Fix the Job E nit in `bins/polyclaved/src/hub_api.rs` (`prepare_pr_gate_run_with_resume`): derive `local` for `pr_gate_deps` from `review_gate.and_then(|g| g.scm_policy).unwrap_or(effective_policy)`.
- Real-path tests in `crates/polyclave-core/tests/three_tier_scope.rs` (including mirror diff with renames and protected-over-expandable precedence) and a regression test in `bins/polyclaved/src/hub_api/tests/hosted_job_delivery.rs` for the `resume_gate_id` nit.
- Paths: `crates/polyclave-core/src/scope.rs`, `crates/polyclave-core/tests/`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/tests/`.

**F2 `feat(tickets): support pre-authorized scope expansion within expandable_paths`**

- Support optional `expandable_paths` and `protected_paths` in Ticket mandates (backwards-compatible when omitted) across `crates/polyclave-store/src/hub.rs`, HTTP ticket creation (`bins/polyclaved/src/hub_api/http.rs`), and lead MCP `create_ticket` (`bins/polyclaved/src/lead_mcp_tools.rs`).
- Add `POST /api/tickets/{id}/expand-scope` (local auth, active ticket check, control-mode/epoch check) that validates requested paths against `expandable_paths` and the protected-zone guard from F1, atomically appends approved paths to `allowed_paths`, and records an audit trail (`before_paths`, `after_paths`, `reason`, `source`).
- Real-path HTTP tests in `bins/polyclaved/src/hub_api/tests/three_tier_scope.rs` and MCP schema/forwarding test in `bins/polyclaved/src/lead_mcp_tests.rs`: valid expansion succeeds and unlocks `commit_and_stage`/scope checks; protected path inside an expandable dir is refused; out-of-expandable path is refused; closed/cancelled ticket is refused.
- Paths: `crates/polyclave-store/src/hub.rs`, `crates/polyclave-store/tests/`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api/tests/`, `bins/polyclaved/src/lead_mcp_tools.rs`, `bins/polyclaved/src/lead_mcp_tests.rs`.

Out of scope: stage-level pre-approval of protected actions (later Stage 1/2 job), UI/page changes.

## Job G · s1-project-check-list (parallel track 1)

Implement D37's per-project check list (`verification_policy`) so non-Polyclave repositories register their own checks instead of falling back to hardcoded `ci_aligned_host_checks()`, while preserving current Polyclave repository behavior when no custom list is registered.

**G1 `feat(store): persist per-project verification check lists and onboarding suggestions`**

- Add a dedicated store module `crates/polyclave-store/src/project_checks.rs` (wired in `crates/polyclave-store/src/lib.rs` and schema migration in `crates/polyclave-store/src/schema.rs` or `stage2.rs`):
  - Persist per-project check entries: `id`, `name`, `program`, `args: Vec<String>`, `cwd` (relative repo path, validated non-escaping), `is_test: bool`, `required_platforms: Vec<String>` (e.g. `macos`, `windows`, `linux`), `trigger_paths: Vec<String>`, `executor` (`host` | `ci`), `confirmed: bool`, `updated_at`.
  - Provide CRUD/replace API (`get_project_checks`, `set_project_checks`) and a deterministic read-only suggestion helper (`suggest_project_checks(repo_root)`) that inspects `Cargo.toml`, `package.json`, `pyproject.toml`, `go.mod` and returns unconfirmed suggestions (never executes commands).
  - Real-path unit tests in `crates/polyclave-store/tests/project_checks.rs`: schema upgrade, CRUD roundtrip, path-traversal rejection in `cwd`, suggestion detection without command execution.
- Paths: `crates/polyclave-store/src/project_checks.rs`, `crates/polyclave-store/src/lib.rs`, `crates/polyclave-store/src/schema.rs`, `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/tests/project_checks.rs`.

**G2 `feat(gate): enforce registered project check lists in host checks and HTTP API`**

- In `crates/polyclave-hub/src/pr_gate.rs` (and a new helper file under `crates/polyclave-hub/src/pr_gate/` if needed):
  - Resolve host check commands from the project's confirmed `project_checks` when registered (filtering by `executor == host`, current platform, and `trigger_paths` against touched files), falling back to `ci_aligned_host_checks()` for legacy/unconfigured Polyclave repos.
  - Enforce D37 guards: an explicitly configured empty list or missing required host checks blocks auto-merge and surfaces a clear gap; a candidate diff cannot weaken its own check list (check lists come from host store / target branch, never from unapproved candidate files).
- In `bins/polyclaved/src/hub_api.rs` and `bins/polyclaved/src/hub_api/http.rs`: add `GET /api/projects/checks?repo_cwd=...`, `PUT /api/projects/checks` (behind local auth, `deny_unknown_fields`), and `GET /api/projects/checks/suggest?repo_cwd=...`.
- Real-path tests in `crates/polyclave-hub/src/pr_gate/tests/project_checks.rs` and `bins/polyclaved/src/hub_api/tests/project_checks.rs` (wired with 1 line in `tests.rs`).
- Paths: `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api/tests/`.

## Job H · s1-old-test-rerun (parallel track 2, disjoint in `polyclave-core`)

Implement D28 §7's old-test rerun engine in `polyclave-core` (strictly disjoint from Jobs G, I, J; wired into `pr_gate` in Job K).

**H1 `feat(core): add D28 old-test rerun detector and isolated baseline-test runner`**

- Add `crates/polyclave-core/src/old_test_rerun.rs` (1-line `pub mod old_test_rerun;` in `crates/polyclave-core/src/lib.rs`):
  - Given `base_sha..head_sha` in a git repo/mirror, classify modified existing test files into:
    1. **Standalone test files** (`tests/**`, `*_tests.rs`, `*_test.rs`, `*.test.*`, `*.spec.*`, `*.mjs` under `tests/`) that were modified/deleted alongside product code changes -> eligible for mechanical baseline-file overlay rerun.
    2. **Inline test modules inside product files** (e.g. `#[cfg(test)]` in `src/*.rs`) -> cannot be mechanically overlaid; explicitly reported as `manual_review_required` (never claimed covered).
  - Provide an isolated worktree runner (`run_old_tests_against_candidate`) that checks out `head_sha` in a temp worktree, overlays the `base_sha` versions of the modified standalone test files, runs the configured test command (bounded timeout, no mutation of main repo), and returns a structured report (`overlaid_files`, `manual_review_files`, `passed`, `failed`, `compile_error`, `commit_rationale_excerpt`, `output_tail`).
  - Real-path integration tests in `crates/polyclave-core/tests/old_test_rerun.rs` using a real scratch git repo + `cargo test` (or fast deterministic test runner fixture):
    - Counterexample modeled on `2cd28937`: candidate weakens both product code and standalone test so candidate passes its own test, but overlaying baseline test fails and is caught!
    - Inline `#[cfg(test)]` change in a product file is flagged `manual_review_required` and not reported as covered.
    - Pure additive new test file or untouched existing tests produce an empty rerun set cleanly.
- Paths: `crates/polyclave-core/src/lib.rs`, `crates/polyclave-core/src/old_test_rerun.rs`, `crates/polyclave-core/tests/old_test_rerun.rs`.

## Job I · s1-stage-branch-and-receipt (parallel track 3, disjoint in `polyclave-proto` + `polyclave-hub/src/stage_delivery.rs`)

Implement D08's stage-branch delivery verification and structured failure receipts (strictly disjoint from Jobs G, H, J; wired into `pr_gate` in Job K).

**I1 `feat(delivery): add D08 stage-branch combination verifier and structured failure receipt`**

- Add `crates/polyclave-proto/src/delivery_receipt.rs` (1-line `pub mod delivery_receipt;` in `crates/polyclave-proto/src/lib.rs`, Rust-only types without touching `generated/proto.ts` so UI stays disjoint from Job J):
  - `FailureCategory` (`ScopeViolation`, `ProtectedAction`, `HostCheckFailed`, `OldTestRegression`, `ReviewBlocked`, `CiFailed`, `TargetMoved`, `MergeConflict`, `Interrupted`, `PolicyRefused`), `ProtectedActionTier` (`Ordinary`, `Expandable`, `Protected`), and `StructuredFailureReceipt` (`category`, `summary`, `affected_paths`, `expected_sha`, `observed_sha`, `recoverable`, `next_action`, `evidence_refs`, `recorded_at`).
- Add `crates/polyclave-hub/src/stage_delivery.rs` (1-line `pub mod stage_delivery;` in `crates/polyclave-hub/src/lib.rs`):
  - Support two delivery targets: `DeliveryTarget::PerTicketMain { main_branch }` and `DeliveryTarget::StageBranch { stage_branch, base_main }`.
  - Implement isolated combination verification (`verify_stage_combination`) using a scratch worktree/bare mirror: integrate ticket candidate commits one-by-one onto `stage_branch` (detecting target movement and merge conflicts cleanly with `StructuredFailureReceipt`), verify the resulting combined tree SHA is reproducible and clean, and enforce that the full gate runs on the actual combined tree SHA before stage promotion to `main`.
  - Real-path tests in `crates/polyclave-hub/tests/stage_delivery.rs` with real local scratch git repos: sequential integration of 2 tickets onto a stage branch, conflict detection returning `FailureCategory::MergeConflict` without mutating the stage branch, moved-base detection returning `FailureCategory::TargetMoved`, and per-ticket main target verification.
- Paths: `crates/polyclave-proto/src/lib.rs`, `crates/polyclave-proto/src/delivery_receipt.rs`, `crates/polyclave-hub/src/lib.rs`, `crates/polyclave-hub/src/stage_delivery.rs`, `crates/polyclave-hub/tests/stage_delivery.rs`.

## Job J · s1-ui-gate-kind (parallel track 4, pure UI in `apps/polyclave-app/ui/`)

Expose explicit PR gate `kind` (`per_run` | `job_branch`) in the Polyclave UI (strictly disjoint from Rust tracks G, H, I) as the UI step of the PerRun -> JobBranch caller migration.

**J1 `feat(ui): display PR gate kind badge and allow explicit kind selection on gate run`**

- In `apps/polyclave-app/ui/src/` (`views/inspector.ts`, `views/chat.ts`, `views/evidence.ts`, `i18n.ts`, `styles/` as needed):
  - Display the gate's `kind` clearly (`Job branch` / `Per run` with zh-CN translations) on PR gate cards and approval dialogs so users can always distinguish a per-run publication from a job-branch merge before approving.
  - When triggering `api.runPrGate(id, body)` from the UI, allow selecting explicit `kind` (`per_run` or `job_branch`) when appropriate while keeping the default omitted/unchanged when the user does not override it.
  - Keep zero external requests and zero overflow at 375x812 and 1440px.
- Real-path browser test in `apps/polyclave-app/ui/tests/pr-gate-kind.mjs` (registered in the UI test runner if needed): verifies `job_branch` and `per_run` badges render cleanly at 1440px and 375px without overflow, and verifies explicit `kind` is sent in the `POST /api/pr-gates/{id}/run` request body.
- Paths: `apps/polyclave-app/ui/src/`, `apps/polyclave-app/ui/tests/`.

## Job K · s1-local-cleanup-and-integration

Close the remaining Stage 1 delivery loop gaps uncovered by the Job L drill and wire D28 old-test rerun into `pr_gate`.

**K1 `fix(delivery): delete merged local lead/<job> branch safely during settlement`**

- In `crates/polyclave-hub/src/branch_cleanup.rs`, `crates/polyclave-hub/src/settlement.rs`, `crates/polyclave-core/src/mirror.rs`, and `bins/polyclaved/src/hub_api/job_branch_tests.rs`:
  - Allow `cleanup_after_merge_observation` to delete the merged local `lead/<job>` branch (only when it still points at the verified `merged_sha` and is not checked out) after `LandingProof::Local` merges as well as `LandingProof::HostedPr`.
  - Fix the crash-recovery bug uncovered by Job L: when settlement resumes at the `Cleanup` step (after `lead/<job>` was already deleted, e.g. if storing the cleanup receipt failed after branch deletion), `verify_local_job_delivery` must accept an absent `lead/<job>` branch once `main` is verified at the approved `merged_sha` (keeping strict refusal if `lead/<job>` exists at a different commit or `main` is not at `merged_sha`).
  - Update `interrupted_local_merge_requires_fresh_matching_approval` in `bins/polyclaved/src/hub_api/job_branch_tests.rs` (naming it and the contract reason in the commit body!) to assert `lead/restart` is cleanly deleted after successful approval & settlement, and add a crash-recovery test proving `settlement_resumes_only_unfinished_steps_after_merge` succeeds cleanly when `lead/<job>` is already absent at `Cleanup` resume.
- Paths: `crates/polyclave-hub/src/branch_cleanup.rs`, `crates/polyclave-hub/src/settlement.rs`, `crates/polyclave-core/src/mirror.rs`, `bins/polyclaved/src/hub_api/job_branch_tests.rs`.

**K2 `feat(gate): wire D28 old-test rerun into job-branch host checks and polish H nits`**

- In `crates/polyclave-core/src/old_test_rerun.rs`: fix the 2 non-blocking nits from Job H review `r4aa79f58` (`read_tail` maps `io::ErrorKind::NotFound` to `Ok(String::new())` on pre-spawn `Duration::ZERO` timeout; `Scratch::drop` uses `polyclave_os::remove_tree` for Windows read-only loose objects).
- In `crates/polyclave-hub/src/pr_gate.rs` and `crates/polyclave-hub/src/pr_gate/tests/project_checks.rs` (or a new file `crates/polyclave-hub/src/pr_gate/tests/old_test_rerun.rs` wired with 1 line in `pr_gate/tests.rs`):
  - During `execute_job_branch_gate` (when host checks run), run `detect_old_test_changes` on `base_sha..head_sha`; if modified standalone test files exist alongside product changes, run `run_old_tests_against_candidate` using the matched test command(s) and attach the summary (`overlaid_files`, `manual_review_files`, `status`, `commit_rationale`) to the review/gate evidence so Reviewers see any baseline-test regression or inline-test manual-review items (never silently claiming inline tests are mechanically covered, never blocking on `NotNeeded`).
  - Real-path test in `crates/polyclave-hub/src/pr_gate/tests/old_test_rerun.rs` proving `execute_job_branch_gate` surfaces a baseline-test regression (`Failed`) and inline-test `manual_review_files` without mutating the repo.
- Paths: `crates/polyclave-core/src/old_test_rerun.rs`, `crates/polyclave-hub/src/pr_gate.rs`, `crates/polyclave-hub/src/pr_gate/tests.rs`, `crates/polyclave-hub/src/pr_gate/tests/`.

## Job L · s1-delivery-drill

Real-daemon Stage 1 exit-criteria integration drill in `bins/polyclaved/tests/stage1_delivery_drill.rs` (5 consecutive local `JobBranch` deliveries without manual merge or leftover `lead/<job>` branches + revocation/epoch conflict, duplicate `request_id` idempotency, target-moved & stale-SHA approval refusal, and daemon restart recovery without duplicate settlement). Rebased onto Job K so all 6 tests pass green on host and native CI.

## Budget, trial limits

| Line | Limit |
|---|---:|
| Worker | 40 |
| Review | 25 |
| Infrastructure faults | 4 |
| All | 69 |

The lead raises a limit itself if needed and records the reason in HANDOFF.md. (Raised from 20/15/36 to 40/25/69 on 2026-12-23 UTC to cover parallel Jobs G–J and final integration Job K.)
