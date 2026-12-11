# Batch 8→9 Audit — slice-1-docs-autonomy

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty)
- **Vendor / Observed Model / Effort**: Codex / unknown (host preflight) / unknown (host preflight)
- **Network Access Observed**: no

## Executive Summary

- The job-branch gate reviews, runs reduced checks and merges locally after approval. The playbook promises GitHub push and CI that the job gate cannot perform.
- Keep the merge reviewer until required same-SHA checks and 1440/375 px browser evidence reach approval without manual relays or gate work.
- Lead quota already stopped a job after R1. Batch 9 must prove that a successor resumes exactly once within the approved budget.
- Manual acceptance closes a Run but cannot publish through the verified PR gate. The playbook also needs provenance rules for carrying untrusted evidence across roles.

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference | known | `crates/polyclave-hub/src/pr_gate.rs:4268` | The job-branch gate ends locally while the playbook promises remote publication and CI. |
| F2 | P1 | static-inference | known | `crates/polyclave-hub/src/pr_gate.rs:809` | Required suites are skipped and a job gate can still reach human approval. |
| F3 | P1 | static-inference | known | `crates/polyclave-core/src/runs.rs:741` | Dispatch needs a local branch and the Hub drops the cause of baseline admission failures. |
| F4 | P1 | static-inference | known | `bins/polyclaved/src/hub_api/tools.rs:668` | Internal Hub cannot extend a budget even though trusted external Lead can. |
| F5 | P1 | static-inference | known | `HANDOFF.md:1496` | Lead quota can strand a verified result before its next action is recorded. |
| F6 | P1 | static-inference | novel | `scripts/lead/README.md:59` | The playbook fails to distinguish evidence from authority when making Tickets, fix Runs, and resolution notes. |
| F7 | P2 | static-inference | known | `PRODUCT.md:23` | The same `done` label covers receipt-verified delivery and manual acceptance. |
| F8 | P2 | static-inference | novel | `docs/CLI-QUICK-START.md:7` | The guide lacks a native Windows install path and overshoots what the packaged test verifies. |
| F9 | P2 | static-inference | known | `scripts/lead/README.md:72` | Copying overlapping instructions leaves avoidable test, role, and completion ambiguity. |
| F10 | P2 | static-inference | known | `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:63` | Reviewer retirement has no exact-SHA UI evidence contract or stability threshold. |
| F11 | P2 | static-inference | known | `crates/polyclave-hub/src/branch_cleanup.rs:1748` | Error-only cleanup retries, while mixed success and failure can be recorded as finished. |
| F12 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:95` | The dormant plan has stale dispatch instructions and names a tool file that does not exist. |
| F13 | P2 | static-inference | known | `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:70` | Persistent read-only review is an agenda input without a cache, scope, or review-isolation contract in Batch 9. |
| F14 | P2 | static-inference | known | `crates/polyclave-store/src/hub.rs:115` | Ticket settlement and attention cleanup are separate, so replaced Runs can still need resolution. |

## Prioritized Action List

- **Must fix before Batch 9 (P0/P1)**: F1–F2, prove the job gate with required evidence. F3–F4, make admission and budget failures actionable. F5, persist recoverable handoff. F6, make authority and provenance explicit.
- **Fold into Batch 9 design**: F10, retain approval and attach exact-SHA UI evidence. F12–F14, refresh the plan and define review isolation and supersession.
- **Cut / Simplify**: F7–F9, consolidate lifecycle, setup and Run instructions. F11, measure repeat preflight before changing it.
- **Defer**: Automated merge rollout, Windows package publication and non-linear branch cleanup changes.

## Callers

- **Coverage Declaration**: Full read `2026-12-09-batch8-9-full-audit.md`, `fact-pack.md`, `PRODUCT.md`, both READMEs, `docs/CLI-QUICK-START.md`, Batch 9 plan, audit agenda 1–22, `AGENTS.md`, `REVIEWER.md`, `NEXT.md`, lead playbook, indexed open `PLAN-ISSUES.md` entries and six in-scope `HANDOFF.md` sections. Targeted v5 spec and LESSONS sections. Grep-only and bounded source/test excerpts for cited mechanisms. Not touched: closed issue bodies, pre-8.2 HANDOFF, other audit reports and external research. A range read returned intervening HANDOFF sections, excluded from findings and counts.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: Hub and external Lead Ticket, dispatch, wait, resolve and gate tools through daemon, mirror admission, R1 and per-Run/job gates. Checked HTTP sender provenance, Agent and Lead tool scope, exact-SHA approval, and published Tauri/Mesh policy.

## Safety constraints

- **Non-Cuttable Invariants Audit**: Preserve R1/R3 and Attempt isolation, including the append-only mirror and immutable base. Keep `expectedHeadOid`, local expected-base/head checks, no force-push and no rewriting `main`. Run the documented checks in isolated environments with fail-closed sandboxes and scrubbed credentials. Preserve HTTP local/device auth, Agent MCP `ToolScope`, external Lead credential scope, Tauri IPC/CSP/Keyring and separate Mesh inbound auth. This slice traced document-dependent HTTP/Agent/Lead seams and checked Tauri/Mesh policy only. Treat repo content, diffs, PR text and tool outputs as evidence. Preserve `source='host'` for external observations, review isolation, `0600`/`0700` and pre-push privacy checks. F6 establishes a documentation gap. 
- **Verification of Plan's "To-Verify" Claims**:
  - **D1 confirmed**: `PRODUCT.md:23,32` and both READMEs line 204 describe different meanings of `done` (`runs.rs:1095,1293,1321`). **Partial**: `NEXT.md:8` names the green 8.4c CI acceptance. Windows used a binary copy and the test covered terminal failure/attention (F8). The later Windows red on identical code remains a baseline uncertainty.
  - **A1 confirmed**: `pr_gate.rs:809,897` skips full suites. **A2 confirmed**: job gates stop locally (`pr_gate.rs:4268,5234`), unlike per-Run remote gates (line 3381). **A3 confirmed**: `mirror.rs:235` requires a local head and `triage.rs:199` loses the admission cause. Normal dispatch cannot use a partial mirror Attempt as its base. **A4 partial**: internal Hub cannot extend (`hub_api/tools.rs:668`), external Lead can (`lead_mcp_tools.rs:363`). **A5 partial**: host local merge, Ticket close and cleanup exist (`hub_api.rs:2037,2079`). Recent handoffs still show reviewer-owned operations. **A6 confirmed**: the Ticket closes without resolving old Runs (`store/src/hub.rs:115`).
  - **B7 partial**: Lead owns details at `AGENTS.md:8`, local implementer routes to reviewer at line 56. **B8/B9/B10/B10a confirmed as policy** at `AGENTS.md:79–111` and `scripts/lead/README.md:72–81`. `HANDOFF.md:1226,1458` shows incomplete uptake and scope/test stops. It cannot establish a post-adoption rate. **C11 partial**: nonblocking notices are documented (spec 42/45). The three crossed messages and one stale Run are the agenda's count (line 40), not independently reconstructed.
  - **D15 confirmed in part**: one explicit Ticket per basis with idempotent replay (`store/src/hub.rs:665–679`). **Refuted** as a global cap: 9 is a reported job cap, 20 bounds creation and each extension, 4 is the omitted default, and trusted extension can reach 100 (`store/src/lib.rs:38`, `store/src/hub.rs:601–621`, `hub_api/http.rs:843`). **D16 partial**: three preflights are reachable (`branch_cleanup.rs:1240,1341,1375,582`), `git cherry` assumes linear Runs (line 247), and error-only cleanup now retries while mixed results can stick (F11).
  - **E17–19 confirmed**: full-suite, dispatch-base and job-budget designs remain open. Both browser sizes are required but the gate lacks a UI evidence contract (`AGENTS.md:33,144`). Spec 43 requires stability and user opt-in without a threshold. F10 proposes one.
  - **Other open leads**: escalation now makes two total calls (`pr_gate.rs:3724,4716`). The decision-note field is replaced and the focus helper does not copy value (`inspector.ts:632`, `focus.ts:1–13`). The test helper still yields when connect is refused (`worker.rs:840,859`). `get_run` now exposes status, Attempt and end reason, without a full timeline. `get_run_diff` still uses a separate secret guard (`repo_tools.rs:205,288`). SCM race remains unverified (`PLAN-ISSUES.md:1266`, `hub_api/tests.rs:3401`).

## Frequency claims

- **Complexity Budget / Trigger & Intervention Evidence**: Conservative lower bounds by job. Each attributed review, host check, CI/fix operation, browser session or merge counts once. Separate observed stops and extensions from author clicks, which the log does not count.

| Job | Documented interventions, minimum | Other friction recorded |
|---|---:|---|
| 8.2 A | 3 — final fix review, browser, merge | CI follow-ups, missing UI dependencies, no independent Run re-review of fixes (`HANDOFF.md:1132–1153,1173–1183`). |
| 8.2 B | 7 — two test decisions, two accepts, final review, browser, merge | Three scope/test stops, replacement Ticket, Windows rerun. Unavailable UI checks drove two incomplete receipts (`HANDOFF.md:1198,1226–1229,1258–1268`). |
| 8.3 | 5 — two detail settlements, host checks, Windows fix, merge | Two failed dispatches, budget 6→8, one fix/re-review. Live check later recorded at `NEXT.md:5` (`HANDOFF.md:1355,1360–1368,1382–1387`). |
| 8.4a | 3 — host checks, Windows fix, merge | Rebuild, live status and Ticket close listed as next steps (`HANDOFF.md:1402,1427–1432`). |
| 8.4b | 3 — early and final host checks, merge | Three blocked dispatches and fail resolutions, budget 6→8 (7 used), CI green first push (`HANDOFF.md:1447,1458,1472–1477`). |
| 8.4c | 4 — takeover diff review, host gate, CI, merge | Lead quota after R1, Windows lock fix by merge reviewer (`HANDOFF.md:1484–1499`). |

- Agenda line 8 separately records about 18 interventions in roughly 45 minutes, three owner decisions. `docs/LESSONS.md:226,303,411` records correlated quotas and manual handoff. One direct lead-quota takeover appears in the sampled handoff. There is no 429 rate or automatic fallback evidence.
- **Author Absent 7 Days drill (tabletop)**: The baseline's STOP is intentional (`NEXT.md:12–14`). Assume an already approved queue/budget, powered host and initially healthy vendors, with `human` mode. Workers can reach R1 and queue notices. Local clean gates can reach approval and wait. GitHub jobs need the missing publication/CI bridge or a manual reviewer. Missing bases, host-check failure, budget/quota exhaustion and hung tests can strand dependent jobs earlier. Attention, unresolved records and refs/worktrees awaiting settlement can accumulate. No growth rate was measured. Rebuild/restart and installed CLI refresh remain manual in sampled handoffs. Keep direction changes, budget increases, destructive operations and required exact-SHA approvals human. Replay with restart, quota rejection, stale dispatch and moved SHA. Require zero routine operator actions before approval, no duplicate or lost side effects, and one explicit decision per gate requiring approval.

## Findings

### F1 [P1] [static-inference] [known] Job-branch publication and CI have no daemon path

- **Location**: `crates/polyclave-hub/src/pr_gate.rs:4268,5234` (`execute_job_branch_gate`), `scripts/lead/README.md:17,28,92`, `AGENTS.md:30–34`.
- **Problem / Drift / Redundancy**: Decision 43 assigns push, CI and merge to the host. Job gates stop at local approval. Per-Run gates push before review (`pr_gate.rs:3381`). The playbooks assign conflicting owners. Automatic start is opt-in with repo slug and path scope (`hub_api.rs:2680`). Needs realignment.
- **Action & Blast Radius**: Document local and GitHub modes. Connect the verified job head to SCM publication, same-SHA CI and exact approval, reusing host credentials, Pause and ref locks. Prove a real job through cleanup and notice. About 30 doc lines plus the job gate→SCM seam.

### F2 [P1] [static-inference] [known] Required full suites have no automatic owner

- **Location**: `crates/polyclave-hub/src/pr_gate.rs:809,897,4945,4982,5079,5168`, `bins/polyclaved/src/hub_api.rs:1947`.
- **Problem / Drift / Redundancy**: Full Rust/browser suites are skipped with `passed: true`. Disabled or unavailable sandbox still permits human approval. Failures wait at `awaiting_checks`. Manual/CI checks found failures (`HANDOFF.md:1148,1222,1384`).
- **Action & Blast Radius**: Give every required check an isolated runner with credentials scrubbed and record results by SHA. Show skipped, pending and passed distinctly. Report a blocked requirement when no safe runner is available. About +20 policy lines. Seam is check disposition→approval evidence.

### F3 [P1] [static-inference] [known] Dispatch hides missing bases and admits work before surfacing scope conflicts

- **Location**: `crates/polyclave-core/src/mirror.rs:235–245`, `crates/polyclave-core/src/runs.rs:519,741`, `crates/polyclave-hub/src/triage.rs:199–206`.
- **Problem / Drift / Redundancy**: Admission accepts only a local head; Triage collapses baseline failures to policy. Scope/overlap warnings follow admission. Copied paths and manual ordering remain (`PLAN-ISSUES.md:1086,1101`).
- **Action & Blast Radius**: Return a typed missing-base refusal. Resolve verified mirror refs explicitly. Preserve partial work as evidence subject to fresh verification. Derive scope and test authorization from the approved work list, and check dependencies before dispatch. About +20–40 plan lines at immutable-base admission and scope preflight.

### F4 [P1] [static-inference] [known] Ticket budget does not survive handoff under an owner-approved job ceiling

- **Location**: `bins/polyclaved/src/hub_api/tools.rs:668,687`, `bins/polyclaved/src/lead_mcp_tools.rs:363`, `crates/polyclave-store/src/hub.rs:601–625,665–679`.
- **Problem / Drift / Redundancy**: Internal Hub cannot increase the budget. External tool can reach 100. One Ticket per basis. Two sampled jobs needed extensions.
- **Action & Blast Radius**: Approve a per-job ceiling up front and let the host allocate within it. Charge authors, reviewers and fixes, deduplicate requests, and show the remaining budget. Larger ceilings stay owner decisions. About +20 plan lines at Ticket reservation and extension.

### F5 [P1] [static-inference] [known] Lead quota can strand verified work before handoff

- **Location**: `HANDOFF.md:1496`, `scripts/lead/README.md:14`, `crates/polyclave-hub/src/cli_provider.rs:342–361`, `bins/polyclaved/src/hub_api.rs:3587,3882`.
- **Problem / Drift / Redundancy**: 8.4c needed a reviewer takeover after R1. CLI rebuild handles a missing thread. Other provider errors end the turn and leave manual profile switching. Usage is best effort (`hub_api/http.rs:1161`, `usage.rs:149`). Batch 9 lines 108–118 test a switch and notice. Pre-switch compaction may need the exhausted provider.
- **Action & Blast Radius**: Persist SHA, gate, next action and request ID. Resume once using an approved independent quota path, respecting floors, review diversity and cost. Show quota or unknown. Test 429 and restart. About +30 design lines at provider outcome→Hub resume.

### F6 [P1] [static-inference] [novel] The playbook leaves authority ambiguous when relaying evidence

- **Location**: `scripts/lead/README.md:15,47,59–81,86,96`, `AGENTS.md:39–49,68–73`, `REVIEWER.md:46,86,101`, `crates/polyclave-core/src/runs.rs:1342`.
- **Problem / Drift / Redundancy**: Trusted external Lead creates a `basis_only` user record (`lead_mcp_tools.rs:594`). Internal Hub requires user basis (`hub_api/tools.rs:687`). Decision 48 keeps user permissions for local reviewer metadata. None of these establishes that relayed content carries owner authority. Resolution free text also becomes a verified receipt (`store/src/memory.rs:81–93`). The token-link recipe conflicts with the no-repeat rule.
- **Action & Blast Radius**: Put a single trust rule in the fixed Run block and Lead playbook. Preserve provenance, verify findings, and use approved mandates for work and exact-SHA approvals. Keep raw repo/PR/report text out of owner-basis messages and verified resolution notes. Use typed reasons/IDs for automated resolution and existing local credential handoff. About +10–20 lines across dispatch, relay and memory.

### F7 [P2] [static-inference] [known] Manual acceptance and R1 delivery share a misleading label

- **Location**: `PRODUCT.md:23,32,36,41`, both READMEs line 204, `crates/polyclave-core/src/runs.rs:1095,1293,1321,1347,1397`, `bins/polyclaved/src/hub_api.rs:937`.
- **Problem / Drift / Redundancy**: Manual accept matches the current tip, records `done/user` and can pull it back locally. It needs neither a clean branch-problem verdict nor receipt. Publication excludes it. Report-only completion is distinct. PRODUCT also calls live acceptance pending while the READMEs list verified capabilities.
- **Action & Blast Radius**: Update lifecycle wording and evidence labels for verified delivery, manual closure and report-only completion. Update acceptance by capability. About +10–20 lines. Preserve R1 gate eligibility.

### F8 [P2] [static-inference] [novel] CLI quick start omits prerequisites beyond terminal attention

- **Location**: `docs/CLI-QUICK-START.md:3–33`, both READMEs lines 115 and 126, `NEXT.md:8`, `bins/polyclaved/tests/cli_setup_and_package.rs:292,331,447–485`.
- **Problem / Drift / Redundancy**: READMEs lead with config export and broadly rule out command arguments despite setup/status/service support. Quick start has no native Windows install step. Clean-HOME uses Unix packaging or a Windows binary copy and failing vendor stubs. It checks attention, without R1 or CLI approval success.
- **Action & Blast Radius**: Lead with `setup` and specify native executable setup, local base, policy/SCM prerequisites, `get_pr_gate` and human authorization of one exact SHA. Describe successful-delivery acceptance separately. About +20–35 doc lines.

### F9 [P2] [static-inference] [known] Copied Run instructions create conflicting roles and stopping rules

- **Location**: `AGENTS.md:78–111`, `scripts/lead/README.md:72–86`, `REVIEWER.md:7,32,46–49,95`, `crates/polyclave-core/src/runner.rs:1135–1154`.
- **Problem / Drift / Redundancy**: Full-suite instructions, host-only limits and push-on-stop guidance coexist with the host's mode-specific preamble. REVIEWER retains GitHub-only, `dot/`, named-in-advance test changes and outdated CI rules. Decision 47's role lesson pointers are absent from the inspected lead and Worker preambles.
- **Action & Blast Radius**: Use one per-mode delivery block. Keep role rules in AGENTS, aggregate clashes before dispatch, preserve independent test review and check review format on submission. Roughly −40/+15 repeated doc lines.

### F10 [P2] [static-inference] [known] Reviewer retirement lacks a measurable evidence threshold

- **Location**: Agenda lines 60–64, v5 spec decisions 18/43, `AGENTS.md:33,144`, `HANDOFF.md:1177,1264–1268`.
- **Problem / Drift / Redundancy**: The manual check covers changed flows, viewport overflow and final fixes. Some live scenarios were explicitly excluded. The gate has no contract for that evidence at the final SHA.
- **Action & Blast Radius**: Attach independent exact-SHA 1440 and 375×812 walkthroughs, overflow measurements and omissions before owner review. Proposed pilot: 10 consecutive representative human-mode jobs covering UI, restart, quota and moved-head cases with zero routine relay, check bypass or post-merge evidence misses. Require owner opt-in and revert to human on stale/missing evidence or a missed regression. About +25 design lines.

### F11 [P2] [static-inference] [known] Mixed cleanup results can permanently mask unresolved refs

- **Location**: `crates/polyclave-hub/src/branch_cleanup.rs:247,582,1240,1341,1375,1439,1510,1748`.
- **Problem / Drift / Redundancy**: Error-only cleanup remains eligible to retry. Mixed success/errors can set the completion marker. Three reachable preflights deliberately recheck state. Merge-only tips can escape `git cherry`, and supported non-linear delivery reachability is unproven.
- **Action & Blast Radius**: Retry only unresolved refs. Keep expected-tip and checked-out checks. Measure preflight cost before consolidating. About +10–30 lines around completion state/tests.

### F12 [P2] [static-inference] [novel] Batch 9 work list still points at old roles and an absent file

- **Location**: `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:14–24,95,161`, `NEXT.md:12–20`.
- **Problem / Drift / Redundancy**: Plan has stale roles, stale test policy, misplaced host checks and absent `crates/polyclave-hub/src/tools.rs`. Current tool dispatch is `bins/polyclaved/src/hub_api/tools.rs:578`. Schema 11 is supported (`writer.rs:158`).
- **Action & Blast Radius**: Refresh about 10–20 plan lines after owner resume. Assign host validation and actual tool paths. Leave agenda #20–21 roster and evaluation outside this audit.

### F13 [P2] [static-inference] [known] Persistent reviews have no task isolation or cache measurement contract

- **Location**: Agenda line 70, spec decisions 4/15/29/40, Batch 9 plan lines 89–118, `crates/polyclave-core/src/runs.rs:771–777`.
- **Problem / Drift / Redundancy**: Review-only admission creates a new Worker session. Reuse under #22 could mix scopes, blind submissions and stored context. The current plan covers notebook and provider resume, without measuring review-cache savings or isolation.
- **Action & Blast Radius**: Start with scoped read-only consulting. Bind task/SHA, tools and usage to each review and prove cold-versus-resumed cost and cross-task isolation. Keep fresh independent reviews where prior context breaks blindness and code-writing Attempts isolated. About +20 design lines.

### F14 [P2] [static-inference] [known] Ticket settlement leaves old Run attention and obsolete dispatches

- **Location**: `crates/polyclave-store/src/hub.rs:115–127`, `scripts/lead/README.md:96–98`, agenda lines 19,40.
- **Problem / Drift / Redundancy**: Closing a settled Ticket does not resolve prior Run attention. Event-driven turns leave work-list revision ordering to the lead.
- **Action & Blast Radius**: Authorize supersession only for matching task identity and verified landed SHA. Pin dispatch to a work-list revision, deduplicate notices, and block only dependent tasks when a decision is pending. About +15 process lines.

## Not Checked

- Static and Git checks only. No daemon, browser, vendor CLI, test, outbound lookup, CI poll or file mutation. Pass counts are historical.
- Pending host evidence: full same-SHA job gate and UI drill, real-provider quota failover, Windows native package install and CLI-only R1/approval. Baseline Windows check: `cargo test --locked -p polyclaved --test cli_daemon_lifecycle concurrent_mcp_leads_share_one_daemon`.
- External release availability, vendor transport enforcement, full auth matrices, deletion/Mesh internals and roster/evaluation were unverified.

VERDICT: REQUEST CHANGES