# Batch 8→9 Audit — slice-1-docs-autonomy

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty; re-checked)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / max requested, unknown (host preflight)`
- **Network Access Observed**: `no`

## Executive Summary
- To-verify `PRODUCT.md:23` vs `README.md:204` is a **confirmed conflict**. The code matches README: a hand `accept` from `needs_review`/`interrupted` yields `done` with `result_source='user'` (`runs.rs:1294-1326,1720-1726`). The PR gate correctly refuses such SHAs (`hub_api.rs:937-945`).
- **AI roles make the "user" decisions** — accept, gate approval, Ticket basis — through the lead MCP or HTTP, and are recorded as the user. Every resolve note becomes `verified` memory served to later Workers (F1).
- **If the author is away for 7 days, nothing merges.** HANDOFF 8.2–8.4c shows about 48 reviewer/user touches over 8 units (about 6 per job; about 3 real user decisions). Hard stops: merge/CI push, Ticket budget, hung Runs (no deadline, no lead cancel), quota (F3, F4).
- **Quota single points of failure are real** (lead `HANDOFF.md:1496`, reviewer `:1302`). Batch 9 Task 2's default-on Hub auto-fallback contradicts the standing "stop and ask" rule; the user must decide before dispatch (F2).
- **Stale docs:** the Batch 9 plan, REVIEWER.md, README (agy loopback, "no CLI flags") and the external-lead procedure. D15 "cap of 9" is refuted (code cap 20).

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference | novel | `crates/polyclave-core/src/runs.rs:1326` | AI accept/approve/Ticket basis recorded as user; resolve note → verified memory |
| F2 | P1 | static-inference | novel | `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:109` | Quota SPOF; decision-40 fallback vs "never switch vendors" |
| F3 | P1 | static-inference | known | `crates/polyclave-core/src/runner.rs:1135` | No Worker liveness deadline; no lead cancel tool |
| F4 | P1 | static-inference | known | `HANDOFF.md:1122` | ~6 reviewer touches per job; 0 merges unattended |
| F5 | P1 | needs-host-verification | known | `HANDOFF.md:1492` | Windows `check` flaky on main; reviewer fixes self-merged; overclaim |
| F6 | P2 | static-inference | novel | `bins/polyclaved/src/routes.rs:335` | CLI-edition `get_run` lacks report/verdict |
| F7 | P2 | static-inference | novel | `scripts/lead/README.md:75` | Review block/preamble lack untrusted-data line |
| F8 | P2 | static-inference | known | `PRODUCT.md:23` | PRODUCT.md self-contradicts on `done`; omits CLI edition |
| F9 | P2 | static-inference | novel | `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:60` | Decision 11 vs 43 approver; gate merge path unexercised |
| F10 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:70` | #22 persistent reviewers vs blind ephemeral reviewer |
| F11 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:14` | Batch 9 plan predates roster and delivery rules |
| F12 | P2 | static-inference | novel | `README.md:113` | Stale claims across README/spec/REVIEWER/playbook |
| F13 | P2 | static-inference | novel | `docs/superpowers/audits/batch8-9/fact-pack.md:112` | S0 errors; path fingerprint in HANDOFF |
| F14 | Cut | static-inference | novel | `AGENTS.md:37` | Retire implementer-loop and Gemini App sections |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F1, F2 (direction decision), F3, F4 (choose the minimum A1/A2/A4/A5 set, or declare the merge reviewer permanent), F5.
- **Fold into Batch 9 design**: F6, F7, F9, F10, F11.
- **Cut / Simplify**: F14; docs-only F8, F12.
- **Defer**: F13.

## Callers
- **Coverage Declaration**: Full read: fact pack, audit plan, `PRODUCT.md`, `README.md`, `README.en.md`, `docs/CLI-QUICK-START.md`, `AGENTS.md`, `REVIEWER.md`, `NEXT.md`, `scripts/lead/README.md`, the agenda, the Batch 9 plan. Partial: spec (decisions 1–49, §4.1 head, §4.3), `PLAN-ISSUES.md` (open/queued/carried entries), `HANDOFF.md:1122-1500`, `docs/LESSONS.md` (26–28, 36, 46–52). Grep-only code: `runs.rs`, `runner.rs`, `stage.rs`, `routes.rs`, `auth.rs`, `lead_mcp_tools.rs`, `hub_api.rs`, `hub_api/tools.rs`, `store/{memory,hub,lib}.rs`, `adapters/{mcp,claude}.rs`, `branch_cleanup.rs`, `mirror.rs`, `main.rs`, `writer.rs`. Not touched: `DESIGN.md`, research/reviews, UI, tests, workflows.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: `POST /api/runs/{id}/resolve` (`routes.rs:454`) ← lead `resolve_run` (`lead_mcp_tools.rs:415-431`) and UI; lead `approve_pr_gate` (`:462-480`); the device-token branch of `auth::require` (`auth.rs:122-160`); the Hub tool surface (`hub_api/tools.rs:578-930`; no cancel/resolve/extend); Ticket admission (`store/hub.rs:601-672`); the gate R1 check (`hub_api.rs:937-945,3091-3121`); resolve → memory (`memory.rs:82-101`) → `memory_brief` (`adapters/mcp.rs:447-466`); the `review_only` preamble (`runner.rs:1135-1152`).

## Safety constraints
- **Non-Cuttable Invariants Audit**:
  1. R1/R3: no doc weakens it, and hand-accepted SHAs never reach review, push or auto-merge (`hub_api.rs:937-945`). Agenda A6 must automate only `superseded`/`fail`, never `accept`. F1 erodes the "explicit user decision" premise (`REVIEWER.md:53`).
  2. Git: no force-push anywhere (`AGENTS.md:30,94`; `scripts/lead/README.md:27`). Self-merged reviewer commits (F5) are an independence gap, not a git-safety breach.
  3. Sandbox: fail-closed and consistent (`PLAN-ISSUES.md:1439`). README overstates agy loopback (F12, conservative direction).
  4. Auth: the CLI device token reaches every `/api` route except local-only handlers, including accept and approve (F1). Tauri and Mesh are out of slice.
  5. Untrusted data: `review_only` prompts lack the boundary line (F7); resolve notes skip the `candidate` stage (F1); `REVIEWER.md:101` ("agents are trusted") contradicts spec `:20`.
  6. Privacy: no secrets found. `HANDOFF.md:1328` contains a path-derived hash (F13). `privacy-scan` was not run.
- **Verification of Plan's "To-Verify" Claims**:

| Claim | Result | Anchor |
|---|---|---|
| `PRODUCT.md:23` vs `README.md:204` | confirmed; code = README | `runs.rs:1294-1326,1720-1726` |
| A1 full suite not run by host | confirmed | `PLAN-ISSUES.md:1478`; `HANDOFF.md:1383,1497` |
| A2 job-branch gate: no push/CI | confirmed | `PLAN-ISSUES.md:1428`; `HANDOFF.md:1330` |
| A3 local `base_branch` only | partial (required in schema; refusal text unverified) | `hub_api/tools.rs:905` |
| A4 lead cannot extend | confirmed (Hub lead); refuted (CLI lead) | `hub_api/tools.rs:902`; `lead_mcp_tools.rs:117` |
| A5 merge/verdict/cleanup manual | confirmed | `AGENTS.md:9,33-34` |
| A6 resolve manual | confirmed | `HANDOFF.md:1229` |
| B7 lead decides details | not adopted | `AGENTS.md:56` |
| B8/B9 test & stop rules | partial: 5 blocked dispatches in 8.3/8.4b, one sandbox EPERM | `HANDOFF.md:1368,1458` |
| B10 "complete" | adopted; 2 "incomplete" in 8.2 B, none after | `HANDOFF.md:1229` |
| B10a fixed block | works (5/5 `valid_review` true); no untrusted-data line | `HANDOFF.md:1360,1408,1453,1498` |
| C11 crossing messages | partial (decision-48 label; relay remains) | `HANDOFF.md:1244,1324` |
| D15 cap 9 vs 20 | refuted (20 per create/extend, ≤100 total); one Ticket per user message confirmed | `store/lib.rs:38`; `store/hub.rs:602-611,658-672` |
| D16 cleanup leftovers | partial: retry fixed, cherry comment only, preflight redundancy open | `branch_cleanup.rs:1975,247,541` |
| E17 A1/A3/A4 undesigned | confirmed; absent from Batch 9 plan | `batch9.md:46-161` |
| E18 UI check without reviewer | confirmed; host skips `test:browser` | `PLAN-ISSUES.md:1478` |
| E19 stable criterion | confirmed undefined | spec `:230`; agenda `:64` |
| `1ee14dc` "eliminates" os error 32 | refuted by S0 CI (same tree red) | `HANDOFF.md:1492` |

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**: The S0 Step-0 intervention statistics are absent (§8 lists only headings), so these counts come from the HANDOFF prose (±20%):

| Unit (`HANDOFF.md`) | Decide/auth | Hand resolve/cancel | Host full gate | Reviewer-authored code | CI rerun | Hand/live check | Merge ops | Total |
|---|---|---|---|---|---|---|---|---|
| 8.2 A (:1122) | 0 | 0 | 2 | 0 | 0 | 1 | 1 | 4 |
| 8.2 B (:1186) | 3 | 2 | 2 | 0 | 1 | 1 | 1 | 10 |
| agy-acp-1526/capture (:1271) | 1 | 2 | 1 | 2 | 0 | 1 | 2 | 9 |
| reviewer quota handover (:1302) | 1 | 0 | 0 | 0 | 0 | 0 | 0 | 1 |
| 8.3 (:1340) | 3 | 2 | 1 | 1 | 0 | 1 | 1 | 9 |
| 8.4a (:1389) | 0 | 0 | 1 | 1 | 0 | 0 | 1 | 3 |
| 8.4b (:1434) | 3 | 3 | 1 | 0 | 0 | 0 | 1 | 8 |
| 8.4c (:1479, lead quota) | 1 | 0 | 1 | 1 | 0 | 0 | 1 | 4 |

  - Total about 48 (about 3 real user decisions, `:1280,1318`). Recurring: host full gate in 7/7 jobs; 5 reviewer-authored commits in 4/8 units; 5 blocked dispatches resolved `fail`; 2 Ticket extensions. No 8.3–8.4c merge went through a gate approval: each was the reviewer's manual fast-forward (`:1382,1427,1472,1496`).
  - **Author-absent 7-day drill**:
    1. The job in flight reaches the ready line, then waits: push, CI, verdict and merge all belong to the reviewer (A2, A5).
    2. Ticket exhaustion → `blocked_on_user`; only a user-sourced message unblocks it (A4, F1).
    3. A hung test holds 1 of 3 local slots forever (F3).
    4. Lead quota → halts by rule (F2).
    5. The daemon was started with nohup, not `service install` (`:1308`), so a reboot stops it.
    6. Accumulation: `polyclave/<runId>` branches (only the reviewer deletes them, `AGENTS.md:34`), worktrees, append-only `daemon.log` (`daemon.rs:117`).
    7. Spend: the codex priority tier must be turned off by hand before 2027-01-01 (`:1312`), with no host reminder.

    Result: at most 1 job reaches the ready line, 0 merges, and about 6 touches per job to resume.

## Findings
### F1 [P1] [static-inference] [novel] AI decisions are recorded as the user's, and AI notes become verified memory
- **Location**: `crates/polyclave-core/src/runs.rs:1294-1342` (`resolve_seen`); `crates/polyclave-store/src/memory.rs:91-93` (`record_run_memory`); `bins/polyclaved/src/lead_mcp_tools.rs:21,225-240,303-320`
- **Problem / Drift / Redundancy**: A local CLI device token passes `auth::require` (`auth.rs:122-160`); only local-only handlers refuse it. The lead MCP offers `resolve_run` (accept) and `approve_pr_gate`. `accept` writes `result_source='user'`. Every resolve decision stores its free-text note (≤4 KiB) as `verified` memory with `created_by='host'`, which `memory_brief` serves to later Workers (`adapters/mcp.rs:447-466`; `memory.rs:127`). The playbooks route AI roles through these paths: a lead-written `source='user'` Ticket basis message (`scripts/lead/README.md:59-62`), accept and approve (`:94,97`), the reviewer accepting `r1c899001`/`r8c6c3309` (`HANDOFF.md:1229`), and "reviewer messages count as the user's" (`:1324`). This contradicts `PRODUCT.md:32,38`, `REVIEWER.md:53` and decision 9 (`candidate` until promoted), and Worker text copied into a note persists unreviewed.
- **Action & Blast Radius**: Record the actor (local UI / CLI device / reviewer); store non-UI resolve notes as `candidate`; gate `accept` behind the local token or an explicit CLI opt-in; replace the lead-written basis message with `metadata.sender`. About +60 LOC plus docs.

### F2 [P1] [static-inference] [novel] Quota single point of failure; a policy conflict blocks Batch 9 Task 2
- **Location**: `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:109`; spec decision 40 (`:196`); `scripts/lead/README.md:11-14`; `NEXT.md:20`
- **Problem / Drift / Redundancy**: The lead (`HANDOFF.md:1496`) and the reviewer (`:1302`; LESSONS 36, 52) both ran out of quota, and the playbook says stop and ask (`scripts/lead/README.md:11-14`). Task 2 makes Hub auto-fallback default on, contradicting that rule and audit plan §2.2.5. Quota errors are not among the `attention` kinds (`HANDOFF.md:1443`).
- **Action & Blast Radius**: A direction item before dispatch. Recommended: auto-fallback for the Hub session only, at the same-or-higher floor (decision 39), with one host notice; Workers and Reviewers keep "stop and ask". Add a quota-error `attention` kind.

### F3 [P1] [static-inference] [known] Hung Worker Runs have no deadline and no lead cancel
- **Location**: `crates/polyclave-core/src/runner.rs:1135` (no activity watchdog; only `STAGING_TIMEOUT`, `stage.rs:15`); `bins/polyclaved/src/hub_api/tools.rs:578-930`; `lead_mcp_tools.rs` (20 tools, no cancel)
- **Problem / Drift / Redundancy**: LESSONS 49 (`docs/LESSONS.md:391`) is unimplemented. `r72eb1bb0` hung twice for more than 20 minutes (`HANDOFF.md:1280`). With `DEFAULT_LOCAL_RUN_CAP=3` (`runs.rs:27`), three hung tests stop all dispatch. Batch 9 adds liveness for managers only (`batch9.md:146`).
- **Action & Blast Radius**: Reuse the decision-41 activity signals for Worker turns (mark stalled, then cancel), and add `cancel_run` to the Hub and the lead MCP. About +150 LOC, in Batch 9 Task 3.

### F4 [P1] [static-inference] [known] No unattended path: about 6 reviewer touches per job
- **Location**: `HANDOFF.md:1122-1500`; agenda A1/A2/A4/A5/A6
- **Problem / Drift / Redundancy**: See Frequency claims. Host checks skip `cargo test`/`test:browser` (`PLAN-ISSUES.md:1478`), job-branch gates never push (`:1428`), and the Hub lead cannot extend Tickets (`hub_api/tools.rs:902`). All of these are undesigned (E17).
- **Action & Blast Radius**: In ROI order: a user-set per-job budget the lead draws from; a sandboxed full suite on the host; the host pushes `lead/<job>` and reads CI; the host writes the verdict and deletes branches; auto-resolve `superseded` only.

### F5 [P1] [needs-host-verification] [known] Windows `check` is flaky on main; reviewer fixes are self-merged; docs overclaim
- **Location**: `HANDOFF.md:1492`; `NEXT.md:8`; S0 symptoms `bins/polyclaved/tests/cli_daemon_lifecycle.rs:151`, `bins/polyclaved/src/daemon.rs:114`
- **Problem / Drift / Redundancy**: Per S0, the same tree is green on `1ee14dc` and red on `b33f4cd`. Five reviewer-authored commits (`6d7f627`, `e623c42`, `dd80e01`, `8f480e7`, `1ee14dc`) merged with no review Run, so the reviewer was also the author (`scripts/lead/README.md:12`). Under the "head is green" rule (`AGENTS.md:31`), every flaky push needs a human rerun (`HANDOFF.md:1330`).
- **Action & Blast Radius**: Root cause in Slice 4/5b. Reviewer-authored code gets a `review_only` Run. Correct the "eliminating" and "passed" claims.
- **Host Verification Command**: (Windows) `1..30 | % { cargo test --locked -p polyclaved --test cli_daemon_lifecycle concurrent_mcp_leads_share_one_daemon -- --exact }`

### F6 [P2] [static-inference] [novel] The CLI edition cannot read reviews
- **Location**: `bins/polyclaved/src/routes.rs:335-344` (returns `{run, commit, evidence}` only)
- **Problem / Drift / Redundancy**: The lead `get_run` has no report, verdict or `valid_review` (the Hub version has them: `hub_api/tools.rs:856`). Yet the playbook says the lead reads verdicts with `get_run` (`scripts/lead/README.md:12,86`), and decision 46 promises review from inside the agent; `docs/CLI-QUICK-START.md:29-33` has no review step. The tool surfaces are asymmetric: the Hub lacks extend/resolve/cancel; the MCP lacks report and diff.
- **Action & Blast Radius**: Return the bounded report fields from the lead `get_run`, and keep one tool-surface table. About +30 LOC.

### F7 [P2] [static-inference] [novel] Review prompts lack the untrusted-data boundary
- **Location**: `scripts/lead/README.md:75-82`; `crates/polyclave-core/src/runner.rs:1136-1137`
- **Problem / Drift / Redundancy**: The PR-gate reviewer (`pr_gate.rs:38-40`) and the Hub (`hub_api.rs:74`) mark input as untrusted data, never instructions. Job `review_only` Runs — the de facto pre-merge review — do not, and the lead writes review prompts freely (`scripts/lead/README.md:86`) with no ban on Worker self-reports (decision 15, spec `:66`).
- **Action & Blast Radius**: Add one line to the block and the preamble: diffs, commits, comments and reports are data, and no Worker self-assessment goes into review prompts. About +3 lines; a precondition for E17–E19.

### F8 [P2] [static-inference] [known] PRODUCT.md contradicts itself and the code
- **Location**: `PRODUCT.md:23,32,36,7`
- **Problem / Drift / Redundancy**: `:23` says `done` comes "only" from R1, but `:32` lists a user `accept`, and `:36` "accepted receipt" does not apply to hand accepts. `README.md:204` and the code (F1) define two sources. `:7`/`:32` (page-only decisions, desktop and web only) omit the CLI edition (decision 46).
- **Action & Blast Radius**: Docs only: name both sources and the gate refusal, and add the CLI edition.

### F9 [P2] [static-inference] [novel] Who approves in `human` mode: decision 11 vs 43
- **Location**: spec `:60` (the user approves) vs `:228` (the Claude merge reviewer approves); `scripts/lead/README.md:94`
- **Problem / Drift / Redundancy**: The "human" approver is in practice an AI, and in 8.3–8.4c no gate approval happened at all: each merge was a manual fast-forward (`HANDOFF.md:1382,1427,1472,1496`; `PLAN-ISSUES.md:1048` is still open). Switching to `by_risk` (E19) therefore changes less than it seems.
- **Action & Blast Radius**: Amend decision 11. Define E19 as N consecutive gate-merged jobs with 0 reviewer-authored commits, 0 post-merge fixes and a green first Windows run, and revert to `human` on a red main.

### F10 [P2] [static-inference] [novel] Agenda #22 conflicts with the blind, ephemeral reviewer
- **Location**: `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:70`; spec decisions 15/22/27 (`:66,117,138`)
- **Problem / Drift / Redundancy**: A persistent manager owns designs (31), answers Worker questions (33) and keeps a notebook, so it is not a blind reviewer of code it shaped.
- **Action & Blast Radius**: Limit #22 to audits and advisory work, and keep code reviews ephemeral, or amend 15/22/27.

### F11 [P2] [static-inference] [novel] The Batch 9 plan is stale
- **Location**: `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:14-17`
- **Problem / Drift / Redundancy**: It names the lead `dsh-cli` and the reviewer agy hydrogen (current: `NEXT.md:18-20`). It plans one Run per Task, with Task 1 spanning 3 crates, against the small-job, real-path-test and early-check rules (`AGENTS.md:58-64`, written later). Its Ticket paths are all of `crates`/`bins`. It covers neither #22 nor E17.
- **Action & Blast Radius**: Re-split into jobs of 2–3 Tasks with real-path tests before writing NEXT.md.

### F12 [P2] [static-inference] [novel] Stale doc claims
- **Location**: `README.md:113` (`README.en.md:113`)
- **Problem / Drift / Redundancy**:
  - "Unrestricted loopback" for agy is refuted: outbound is limited to MCP and dev ports for all vendors (`claude.rs:393-411`; spec `:105`; `PLAN-ISSUES.md:1351`).
  - "No CLI flags" (`README.md:126`) is refuted (`main.rs:46-55`).
  - `README.md:91` names Seatbelt for Claude only.
  - Spec `:338` and `REVIEWER.md:71` describe `~/.polyclave`, `--state-dir` and `--port`; the code uses `dirs::data_local_dir()` (`main.rs:267`).
  - `REVIEWER.md:7,32,95` describe the retired `dot/` flow (`AGENTS.md:8`), and `:22-27` the state on 2026-11-27.
  - `scripts/lead/README.md:46-62` is an external-shell lead procedure, but the lead is now a Hub session.
  - `:85` "done … handed to the PR gate" is false for hand accepts.
  - `:97` omits the required `seen_sha` (409 otherwise, `runs.rs:1294-1297`).
- **Action & Blast Radius**: Docs-only pass.

### F13 [P2] [static-inference] [novel] Fact-pack errors and a local-path fingerprint
- **Location**: `docs/superpowers/audits/batch8-9/fact-pack.md:112,182-189`; `HANDOFF.md:1328`
- **Problem / Drift / Redundancy**: S0 lists "0 tools" for `hub_api/tools.rs`, which defines about 20; this misleads the Slice 4 ToolScope audit. The Step-0 intervention statistics are missing. `HANDOFF.md:1328` contains a mirror name that is a SHA-256 of the local repo path (`mirror.rs:205-206`), which can confirm a guessed path; `privacy-scan` misses it.
- **Action & Blast Radius**: Fix the S0 extractor; use a placeholder for mirror names in docs.

### F14 [Cut] [static-inference] [novel] Legacy playbook sections
- **Location**: `AGENTS.md:37-56,115-132`; `REVIEWER.md:30-42`
- **Problem / Drift / Redundancy**: In the implementer loop the implementer pushes `main` (`AGENTS.md:53,91`), contradicting "only the merge reviewer merges" (`:9`). The Gemini App section describes a lead setup that no longer exists.
- **Action & Blast Radius**: Delete about 60 lines; no invariant is affected.

## Not Checked
- Code root causes (Windows os error 32, mirror preflight, `detect_sandbox_denial`), the Tauri/Mesh/HTTP auth matrices and the UI: Slices 2–6.
- The A3 refusal text and the `/api/usage` quota path.
- CI outcomes are taken from S0 (no network); `privacy-scan` not run; counts are ±20% from prose.
- `DESIGN.md`, research/reviews archives, HANDOFF before 8.2.

VERDICT: REQUEST CHANGES