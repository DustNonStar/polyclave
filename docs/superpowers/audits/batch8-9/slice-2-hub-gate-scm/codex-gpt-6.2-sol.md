# Batch 8→9 Audit — slice-2-hub-gate-scm

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty)
- **Vendor / Observed Model / Effort**: Codex / unknown (host preflight) / unknown (host preflight)
- **Network Access Observed**: no

## Executive Summary

- Cleanup can discard the only durable refs to unmerged merge content. Local dependency setup can touch paths outside the disposable checkout before Seatbelt applies.
- Failed GitHub revocation can clear an armed gate. An unreadable PR can starve the observer, and abandoned gates can block Delete Project.
- Job-branch gates review first but lack the full host suite and GitHub settlement. Share review execution before adding long-lived manager sessions.

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P0 | static-inference | known | `branch_cleanup.rs:247` | Patch-equivalence cleanup can discard unmerged merge content |
| F2 | P0 | static-inference | novel | `pr_gate.rs:1095` | Host-side dependency setup follows unchecked checkout ancestors |
| F3 | P1 | static-inference | novel | `pr_gate.rs:5970` | Revocation errors can clear the armed bit |
| F4 | P1 | static-inference | known | `project_delete.rs:25` | Nonterminal gates lack a general safe abandonment path |
| F5 | P1 | static-inference | known | `pr_gate.rs:809` | Job gates lack the full suite and GitHub settlement promised in the playbook |
| F6 | P1 | static-inference | novel | `scm_observer.rs:270` | One unavailable PR starves later gates |
| F7 | P1 | static-inference | novel | `pr_gate.rs:5657` | GitHub approval pins the head and omits the target base |
| F8 | P1 | static-inference | known | `branch_cleanup.rs:1748` | Mixed cleanup results permanently complete a one-time sweep |
| F9 | P1 | static-inference | novel | `branch_cleanup.rs:507` | Per-Run cleanup can remove a base while an Attempt ref survives |
| F10 | P1 | static-inference | novel | `pr_gate.rs:197` | Reviewer JSON approval can contradict its visible report |
| F11 | P1 | static-inference | novel | `pr_gate.rs:1990` | Host check waits indefinitely for pipe EOF or exit |
| F12 | P1 | static-inference | novel | `scm_observer.rs:387` | A wrong designated merger still settles the gate and Ticket |
| F13 | P2 | static-inference | novel | `scm.rs:657` | Redaction happens after clipping and misses observer data |
| F14 | P2 | static-inference | known | `pr_gate.rs:1271` | Child output is used as evidence for a sandbox diagnosis |
| F15 | P2 | static-inference | known | `pr_gate.rs:3459` | Configured revise limits can exceed Decision 22 |
| F16 | Cut | static-inference | novel | `pr_gate.rs:2092` | The touched-prefix command selector has only a test producer |
| F17 | Cut | static-inference | novel | `scm.rs:1531` | Both immediate merge paths duplicate the same GraphQL mutation |
| F18 | P2 | static-inference | known | `pr_gate.rs:3555` | Separate gate lifecycles duplicate review, planning, and escalation |

## Prioritized Action List

- **Must fix before Batch 9 (P0/P1)**: F1–F4, F6–F12. For F5, keep the merge reviewer and human workflow in service until the full SHA-bound host or CI path is implemented.
- **Fold into Batch 9 design**: F5, F13–F15, F18. Keep provider selection and escalation routing separate from gate state, host checks, and GitHub credentials.
- **Cut / Simplify**: F16, F17, plus the repeated mirror proof in F18 once cleanup uses a locked, immutable snapshot.
- **Defer**: Deleting legacy Per-Run entry points, automatic policy switches, migration of ownership-reporting APIs, and remote branch pruning until the replacement paths and historical rows have acceptance coverage.

## Callers

- **Coverage Declaration**: Full read `crates/polyclave-hub/src/{pr_gate,scm,scm_observer,branch_cleanup}.rs` production spans | Grep-only inline test modules and `crates/polyclave-hub/src/pr_gate/tests.rs` | Not touched remaining modules except the targeted caller, invariant, test-name and workflow lookups below. Code paths abbreviated to basenames in Findings are in this Hub source directory unless qualified.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: Gate list/read/diff/run/approve, Pause and Lead MCP delegation, daemon done-offer and recovery, both gate engines and reviewer/Worker executors, observer, and startup/confirmed-merge cleanup.

## Safety constraints

- **Non-Cuttable Invariants Audit**:
  1. R1 receipt, Ticket provenance and fresh revise Attempts/Runs remain essential (`core/src/runs.rs:1095`, `stage2.rs:1405`, `hub_api.rs:991,1052,1075`). No gate sets a Run to `done`. F1/F9 threaten R3 refs.
  2. Preserve admitted origin, exact SHA, lease, no rewrite, expected head and fast-forward (`pr_gate.rs:2375,3164,4022`, `scm.rs:1462,1525`). Cleanup stays local. F3/F7/F12 affect remote proof.
  3. Keep sandbox fail-closed and the environment allowlist. F2 precedes Seatbelt (`pr_gate.rs:1159,1721,1891`).
  4. Gate routes inherit API auth and validate head (`routes.rs:62`, `hub_api/http.rs:1442`). Delete Project is local-token-only. Full HTTP/MCP/Lead/Tauri/Mesh matrix is split across slices.
  5. Keep reviewer tool isolation and SCM/notice `source='host'` (`hub_api.rs:898`, `scm_observer.rs:123`, `pr_gate.rs:2702`). See F10/F13.
  6. Retain zeroizing secret wrapper, one-shot credential helper, suppressed Git stderr, private modes and privacy scan (`scm.rs:29`, `pr_gate.rs:1493,2326`).

- **Verification of Plan's "To-Verify" Claims**:
  - **Confirmed** — cancel/reject gap, `project_delete.rs:25` and `hub_api/http.rs:179–183` (F4).
  - **Confirmed** — separate gate keys and push/review order, `stage2.rs:1026,1103` and `pr_gate.rs:3378,3555,4272` (F5/F18).
  - **Confirmed** — cherry omits merges and R1 checks trailers without enforcing linearity, `branch_cleanup.rs:247` and `mirror.rs:440–474` (F1).
  - **Confirmed** — repeated mirror preflight, `branch_cleanup.rs:581,1240,1341` (F18).
  - **Partial** — error-only startup retry exists, mixed results suppress retry, `branch_cleanup.rs:1510,1748,1975` (F8).
  - **Confirmed** — `detect_sandbox_denial` only changes the diagnosis, `pr_gate.rs:1271,5168`. Real misclassification frequency is unknown (F14).
  - **Partial** — unknown Run refs are retained deliberately, and disposable review worktrees have drop cleanup (`branch_cleanup.rs:1581`, `worktree.rs:442`). Interrupted confirmed cleanup and partial Attempt deletion can leave orphaned state (F8/F9).

## Frequency claims

- **Complexity Budget / Trigger & Intervention Evidence**:

| Module | LOC | pub fn | Error variants | Switches | Tests | Real-device verified |
|---|---:|---:|---:|---|---:|---|
| `pr_gate.rs` | 6,100 / 6,098 | 35 + 5 crate | 0 owned, 3 check dispositions | Kind, SCM/review/merge policy, revise cap, host-check preference/probe, platform/toolchain env | 118 external | Historical macOS Seatbelt smoke. `HANDOFF.md:881` |
| `scm.rs` | 3,127 / 2,036 | 7 + 1 crate | 10 | SCM policy, credential, merge capability, fixture URL | 16 | No live GitHub evidence here. |
| `scm_observer.rs` | 2,091 / 729 | 4 + 1 crate | 0 owned, 5 event kinds | Inference policy, wake, cadence, SCM policy | 22 | Fixture evidence by source. |
| `branch_cleanup.rs` | 4,582 / 1,969 | 3 + 2 crate | 0 owned, 3 cherry outcomes | Gate kind, merge proof/keep, startup/backfill markers | 15 | Historical deletion of 538 refs, with cherry as the check. `HANDOFF.md:1044–1047` |

- LOC = total / span before the main test declaration. S0's production/test attribution differs from those boundaries. Counts include inherent functions and exclude test-only functions. No tests executed. All 10 SCM errors have production constructors. The coverage retry handles malformed replies, while provider I/O failure exits the loop. `scm.rs:56,526,976,1240`, `hub_api.rs:898–934`.
- At 30-second observer ticks 2/10/100 a persistently unreadable first gate still blocks older rows. A gate can fetch 50 check pages per poll. Review calls are bounded per head by chunks × seats × rounds × two replies. Resume reuses only passed non-skipped command rows for the same gate/head. Completed startup markers suppress later sweep I/O. `hub_api.rs:898,1471`, `scm.rs:1688`, `stage2.rs:1210`.
- D3 agenda. A1/A2 confirmed (F5). A3 partial, fix dispatch requires a local job branch (`hub_api.rs:991`). A4 refuted for Lead MCP (`lead_mcp_tools.rs:363`), though fixes consume Ticket runs. A5 partial, cleanup/remote settlement gaps remain. A6 and full dispatch/recovery are outside this slice. B7–B10a/C11 are playbook/relay items. D15 is planning allowance 9 versus initial cap 20 and extended total 100 (`polyclave-store/src/lib.rs:38`, `hub.rs:601`). D16 is F1/F8/F18. E17–E19 still require full checks, 1440/375 evidence and a stability criterion.
- The audit agenda records about 18 touches in 45 minutes for gate-cleanup, three being owner decisions. 8.3 and each 8.4 job record at least one merge reviewer intervention. 8.4c records a quota stop and reviewer takeover. In seven days unattended, human approval waits by design. Failed checks, abandoned gates, remote errors and incomplete cleanup can also accumulate. Provider resolution does not establish quota availability. `2026-12-08-pre-batch9-audit-agenda.md:8`, `HANDOFF.md:1382,1427,1472,1496`, `pr_gate.rs:3188`.

## Findings

### F1 [P0] [static-inference] [known] Cleanup can discard unmerged merge content

- **Location**: `branch_cleanup.rs:247,549,563,1259,1633` (`cherry_status`), `polyclave-core/src/mirror.rs:440–474`.
- **Problem / Drift / Redundancy**: C1/C2 retains unmerged work (`HANDOFF.md:917`). R1 imposes no linear history. Cherry ignores merge commits, so all ordinary commits can match main while a merge tip holds unique resolution changes. Cleanup can remove the only durable refs to that tip.
- **Action & Blast Radius**: Require ancestry or explicit proof for uncontained merges before project/mirror deletion. Preserve linear patch equivalence and CAS. Add a unique merge-tree regression. +30–60 LOC.

### F2 [P0] [static-inference] [novel] Dependency setup crosses the checkout boundary

- **Location**: `pr_gate.rs:1095–1142,1866,1933` (`prepare_ui_node_modules`), `worktree.rs:418`.
- **Problem / Drift / Redundancy**: Git materializes the reviewed tree. Prerequisite and lockfile reads follow links, and the mutation checks only the last component. A linked ancestor resolves outside the checkout before Seatbelt applies. This conflicts with `PLAN-ISSUES.md:1430`.
- **Action & Blast Radius**: Verify every path component or sandbox setup. Test external sentinel preservation and offline reuse. +20–45 LOC.

### F3 [P1] [static-inference] [novel] Pause can forget remote auto-merge

- **Location**: `pr_gate.rs:2823,5970–5982,6047–6076`, `scm.rs:639–654,1496–1521`.
- **Problem / Drift / Redundancy**: A permission/GraphQL rejection of disable can leave GitHub armed while both paths clear durable intent. This contradicts `stage2.rs:1900`. Mutation wrappers also accept valid envelopes with missing data. An immediate merge can settle on that acknowledgement (`pr_gate.rs:5805`).
- **Action & Blast Radius**: Validate operation-specific results and retain intent until confirmed remote-off/terminal. Serialize observer settlement with Pause and compare expected state. Cover rejected disable and merge/Pause ordering. +35–80 LOC.

### F4 [P1] [static-inference] [known] Abandoned gates can block Delete Project

- **Location**: `project_delete.rs:25`, `pr_gate.rs:3082,5618,6095`, `scm_observer.rs:452–524`.
- **Problem / Drift / Redundancy**: Decision 49 `277` requires finishing or canceling. Ticket cancellation changes no gate (`hub.rs:580`). Local human waits have no reject path. Closed unmerged ordinary PR waits lack a terminal transition. A crash after writing unarmed `Approved` leaves it outside startup recovery. Resume only clears Pause.
- **Action & Blast Radius**: Add local-authorized abandon with task synchronization and durable remote disarm. Recover unarmed approvals and align admission, close and deletion predicates. Test real routes. +60–120 LOC plus wire/UI.

### F5 [P1] [static-inference] [known] Job gates lack the documented host/CI loop

- **Location**: `pr_gate.rs:809,3378,3555,4923,5446`, `hub_api.rs:1830–1843`.
- **Problem / Drift / Redundancy**: Decision 43 `226–230` and `scripts/lead/README.md:90–94` specify review-first job publication and CI. Per-Run publishes first. JobBranch is local-only at approval and skips workspace/browser checks. Windows has no sandboxed runner. Local Per-Run writes `Merged` on result-branch publication before integration (`hub_api.rs:1884`).
- **Action & Blast Radius**: Implement confined full SHA-bound checks and a job publication/settlement path. Preserve human hand checks until coverage and opt-in. Move `job_branch_gate_real_path_reviews_two_commits_runs_checks_and_stops_at_approval` with job orchestration. +100–250 LOC plus wiring.

### F6 [P1] [static-inference] [novel] One unavailable PR starves older gates

- **Location**: `scm_observer.rs:247–285,452–468,716`, `scm.rs:1688–1741`, `stage2.rs:1938`.
- **Problem / Drift / Redundancy**: Newest-first iteration exits on PR state/first check-page/comments/reviews failure. Spawn drops the error. `AwaitingChecks` also skips notification processing. Comment and review reads fetch one page. The test at `scm_observer.rs:974` isolates merge errors only.
- **Action & Blast Radius**: Split per-gate settlement from bounded notification pagination and report failed reads. Keep incomplete evidence fail-closed. Test a failing newest gate and successful older gate. +40–90 LOC.

### F7 [P1] [static-inference] [novel] Merge precondition omits the approved base

- **Location**: `pr_gate.rs:2488–2519,3251,3410,5521,5638–5688`, `scm.rs:195,1637`.
- **Problem / Drift / Redundancy**: Decision 11 `60` ties merge to a reviewed range. A PR can retain the exact head after its target changes. Initial base ancestry is verified, but neither current approval nor observer validates the live base. The DTO omits it.
- **Action & Blast Radius**: Record and verify target ref and reviewed range before host merge or cleanup proof. Use the fetched base tip for ancestry. Retain `expectedHeadOid`. Test same head and changed base. +35–70 LOC.

### F8 [P1] [static-inference] [known] Partial cleanup has no durable retry

- **Location**: `branch_cleanup.rs:661,1437,1510,1748,1932`, `pr_gate.rs:5805–5819`, `scm_observer.rs:251,387`.
- **Problem / Drift / Redundancy**: Error-only retry exists. A deletion plus any error marks the sweep complete, and some I/O failures become keeps. After confirmed merge, a failed close or interrupted cleanup is followed by a terminal skip. Job cleanup reads live `main` instead of the recorded approved base and does not prune the job branch.
- **Action & Blast Radius**: Persist pending cleanup and retry with fresh evidence. Use the recorded merge/base. Keep unknown refs intact. Test mixed results and interrupted settlement. +40–90 LOC plus state.

### F9 [P1] [static-inference] [novel] Cleanup can remove a retained Attempt's base

- **Location**: `branch_cleanup.rs:420–459,507–536,1132,1555`, `mirror.rs:291–301`.
- **Problem / Drift / Redundancy**: Project deletion bypasses the post-delete Attempt check. A checked-out or CAS-refused Attempt can survive while its immutable base is removed. Core subsequently rejects validation. Startup's global Run-ID fallback also lacks the repo ownership check used at `1848`.
- **Action & Blast Radius**: Check zero surviving Attempts and ownership before base deletion. Interlock with Core lifecycle and recheck worktree state plus old OID. Test retained Attempt and two-project lookup. +20–55 LOC.

### F10 [P1] [static-inference] [novel] Machine approval can contradict the review report

- **Location**: `pr_gate.rs:38,62–109,164–211`, `hub_api.rs:661–680,898–934,3953–3979`.
- **Problem / Drift / Redundancy**: Approving JSON with a request-changes report passes the sections-only check and can satisfy the automatic floor. The prompt labels repository data untrusted but interpolates raw overview, work list, patch and prior reviews. Default work lists include Run instructions.
- **Action & Blast Radius**: Generate the displayed verdict from a single validated verdict or enforce agreement. Frame and bound each untrusted input separately from the sourced mandate. Test contradictory verdict through provider-to-gate approval. +15–40 LOC.

### F11 [P1] [static-inference] [novel] A host check has no owned deadline

- **Location**: `pr_gate.rs:1807,1948–2009,5124–5159` (`run_check_inner`).
- **Problem / Drift / Redundancy**: A child or descendant holding a pipe open blocks EOF and prevents reaping. The gate and disposable worktree stay live. The daemon rejects retry while the task is running (`hub_api.rs:2278`).
- **Action & Blast Radius**: Reuse process-scope supervision with deadline, descendant cancellation and bounded drain. Record retryable failure after cleanup. Verify through the real host-check path with a barrier-controlled child. +40–100 LOC.

### F12 [P1] [static-inference] [novel] Wrong designated merger still settles the gate

- **Location**: `scm_observer.rs:341–442` (`poll_once`).
- **Problem / Drift / Redundancy**: Decision 16 `74` designates an account. The code writes `Merged` and closes the Ticket before comparing `merged_by`. Wrong/missing actor prevents cleanup only. Non-designated early external settlement is explicitly covered by a legacy fixture at `1349`.
- **Action & Blast Radius**: Verify actor, head and base first, and persist a separate unconfirmed outcome with refs intact. Extend designated-merger tests to assert state and Ticket. +15–35 LOC.

### F13 [P2] [static-inference] [novel] Secret redaction misses clipped and observer text

- **Location**: `scm.rs:657–679,1755–1777`, `scm_observer.rs:558–619`.
- **Problem / Drift / Redundancy**: An echoed token can straddle the cutoff before replacement. Ordinary observer text bypasses success redaction used by read-only tools. A display marker substring alone can suppress real human events. No credential exposure observed.
- **Action & Blast Radius**: Redact before clipping and constrain success fields passed to Hub/ledger. Identify self-reviews by host receipt or verified actor. Preserve `source='host'`. +20–50 LOC.

### F14 [P2] [static-inference] [known] Sandbox diagnosis conflates wrapper and child

- **Location**: `pr_gate.rs:1271,2064,5168`, `pr_gate/tests.rs:8683`.
- **Problem / Drift / Redundancy**: A silent ordinary 65/71 exit is formatted generically and labeled a sandbox denial. Truncation can omit genuine diagnostics. The check stays failed. The existing test codifies the silent-status heuristic.
- **Action & Blast Radius**: Separate wrapper evidence from untrusted child hints and preserve failed status. Add an ordinary silent failure case. −10 to +20 LOC.

### F15 [P2] [static-inference] [known] Revision cap and seats drift from Decision 22

- **Location**: `pr_gate.rs:2919,3459,4441`, `role_presets.rs:153`, `hub_api.rs:2437`.
- **Problem / Drift / Redundancy**: Decision 22 `113–116` sets two rounds and one manager correction. Policy allows ten and resumes with live settings. Escalation stores a route. Initial risk determines seat count before final repository risk or revised paths are considered.
- **Action & Blast Radius**: Clarify the cap, persist admitted policy and re-evaluate reviewer requirements for the exact head. Route one manager correction through durable Ticket state. +35–75 LOC plus state.

### F16 [Cut] [static-inference] [novel] Remove dormant production touched-prefix selection

- **Location**: `pr_gate.rs:710,731,2092`, `pr_gate/tests.rs:6377`.
- **Problem / Drift / Redundancy**: Every production command sets `None`. Repo grep finds one `Some` producer in a fixture. Actual prerequisite I/O and failure handling use `check_disposition` independently.
- **Action & Blast Radius**: Use the unconditional production list and keep fixture selection in its fake. Preserve the removed-prerequisite fail-closed behavior. −14 to −20 production LOC.

### F17 [Cut] [static-inference] [novel] Use one strict-head merge mutation

- **Location**: `scm.rs:1525–1590` (`merge_pull_request` / `merge_single_account`).
- **Problem / Drift / Redundancy**: Both live paths send identical GraphQL with expected head. Only SingleAccount selects the method and can return no-method 409. Transport and error handling already converge.
- **Action & Blast Radius**: Share one mutation/validator and retain squash and SingleAccount fallback order. Move `single_account_merge_chooses_allowed_method_and_pins_head` and `single_account_merge_rebase_fallback_and_no_method` with it. −10 to −20 LOC before F3.

### F18 [P2] [static-inference] [known] Split gate execution from Batch 9 provider lifetimes

- **Location**: `pr_gate.rs:2751,3489,4064,4486`, `branch_cleanup.rs:541,581,1240,1341`.
- **Problem / Drift / Redundancy**: Both gate engines build plans, run chunks, anonymize and escalate separately. Cleanup can preflight identical inputs three times, then recheck each Attempt. Independent observations give no coherent snapshot. Shared paths could remove 150–250 production LOC after parity tests.
- **Action & Blast Radius**:
  - `pr_gate/review` gets `ReviewPlan`, `review_plan`, `coverage`, prompt/receipt and disposable chunk execution. Reuse one plan per immutable base/head. Move `chunk_verdicts_are_aggregated_into_one_seat_review` and `reviewer_prompt_includes_required_sections_mandate_work_list_and_truncates_oversized`. Keep replay and remote posting at the gate edges.
  - `pr_gate/checks` gets `ci_aligned_check_disposition`, `RealHostCheckRunner` and scratch/sandbox. Move `ci_aligned_host_checks_match_github_workflows`, `job_branch_gate_restart_during_awaiting_checks_reruns_unfinished_check_without_duplicate_review` and `job_branch_host_checks_sandbox_denies_network_and_credentials_and_allows_cache_write`. Move OS probing with the Store dependency decision at `stage2.rs:267`.
  - `pr_gate/publish` gets `GitMirrorPusher`/`remote_git`/`confirm_review_base` and `publish_token_never_reaches_argv_stderr_errors_events_or_the_database`. Settlement gets `merge_or_arm_approved_gate`/`pause_all`/`reconcile_auto_merge` and `pause_revokes_an_auto_merge_that_is_still_in_flight`. Job orchestration retains `verify_job_branch_ticket_ownership` and daemon integration at `job_branch_tests.rs:46`.
  - `scm/github/{transport,readonly,pulls}` gets `SecretToken`/HTTP redaction, `read_branch_data`/log decoding, and PR methods respectively. Move `readonly_tools_use_github_and_report_404` and `full_pr_lifecycle_review_pinning_auto_merge_and_token_redaction`. Split observer check evidence from comment cursors with `every_check_run_page_is_read_so_a_page_two_failure_is_evidence` and `a_large_review_id_does_not_hide_later_comments_with_smaller_ids`. Retain `ScmClient` for GitHub, LocalOnly and fakes.
  - `branch_cleanup/{refs,merge,startup}` gets `safe_delete_ref`/proofs, `cleanup_after_merge_observation` and `prune_absent_run_mirror_bases`. Use one locked base/inventory, with CAS and a final Attempt check. Move `per_run_cleanup_keeps_divergent_agent_ref_and_base`, `job_branch_confirmed_merge_deletes_merged_and_cherry_merged_and_keeps_unmerged_and_checked_out` and `error_only_cleanup_retries_and_clean_project_is_recorded_once`.
  - Keep `ReviewerExecutor` one-shot and transfer escalation at `EscalationReportRequest` / `routing::route_problem` with `escalation_routes_through_route_problem`. Managers own model floors, compaction and notebook. Cache savings are unmeasured.

## Not Checked

- Live GitHub and vendor behavior, prompt-injection effectiveness, macOS supervision and Windows reparse behavior were not exercised. Test coverage was inspected by grep only. No builds, daemons, browsers, external network calls or file changes were made.
- Other modules were inspected only for Slice 2 callers and invariants. Other audit reports were not read. Verified the clean Attempt worktree and docs-excluded baseline.

VERDICT: REQUEST CHANGES