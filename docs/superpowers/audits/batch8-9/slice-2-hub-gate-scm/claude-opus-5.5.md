# Batch 8→9 Audit — slice-2-hub-gate-scm

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty, re-checked)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / unknown (host preflight)`
- **Network Access Observed**: `no` (no network or web tool used)
- **Path key**: bare names = `crates/polyclave-hub/src/`; `hub_api.rs`, `main.rs` = `bins/polyclaved/src/` (`http.rs` = `hub_api/http.rs`); `stage2.rs`, `hub.rs`, `project_delete.rs`, `attempts.rs` = `crates/polyclave-store/src/`; `mirror.rs`, `runs.rs` = `crates/polyclave-core/src/`; `dto.rs` = `crates/polyclave-proto/src/`; `spec` = `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`.

## Executive Summary
- **Parked gates have no exit (F1, P1):** no reject/cancel/supersede status, route or tool. A job-branch gate parked in `awaiting_checks` by a code-caused host-check failure resumes only on the *same* head and blocks any new gate for that branch, plus `delete_project` and ticket auto-close.
- **Unattended paths lack fault isolation and timeouts (F2, F3, P1):** one failing PR silently aborts every 30 s observer sweep (newest-first), starving merge detection and cleanup for all older gates; host checks and GitHub write/GraphQL calls have no timeout, so one hang wedges a gate or the observer until restart (and restart re-runs a hung check).
- **`by_risk`/`direct` can merge bytes no reviewer read (F4, P1, dormant by default):** review text excludes `yarn.lock`, `npm-shrinkwrap.json`, `generated/` and binaries, none of which counts as high risk — contrary to the decision-18 floor (`spec:86-93`).
- **§1.3 invariants hold in this slice:** no `main` rewrite, check sandbox fails closed, `source='host'` holds, tokens redacted. P2 hardening: reviewer framing, raw PR-comment forwarding, push-credential parity with core, Per-Run revise fast-forward (F5–F8).
- **Simplification:** ≈210 prod LOC cuttable (C1–C6); `pr_gate.rs` (≈6.1k prod LOC; S0 undercounts 6×) has clean Batch 9 seams; the duplicated Per-Run/Job-branch review loop (≈300 LOC) is the main coupling debt (F10).

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference | known (wider) | `pr_gate.rs:5168` | Parked gate has no reject/supersede; blocks branch, delete, ticket close |
| F2 | P1 | static-inference | novel | `scm_observer.rs:270` | One gate error aborts the whole observer sweep, unlogged |
| F3 | P1 | static-inference | novel | `pr_gate.rs:2001`, `scm.rs:537` | No timeout on host checks or GitHub writes/GraphQL |
| F4 | P1 | static-inference | novel | `pr_gate.rs:432,2838,3935` | Review-excluded files are not high risk → unreviewed auto-merge |
| F5 | P2 | static-inference | novel | `pr_gate.rs:93`, `hub_api.rs:660` | Reviewer prompt lacks untrusted delimiters; verdicts not reconciled |
| F6 | P2 | static-inference | novel | `scm_observer.rs:572,605` | Raw unbounded third-party PR text forwarded; Hub woken per event |
| F7 | P2 | needs-host-verification | novel | `pr_gate.rs:2221,2301` | Token push lacks core hooksPath/config hardening |
| F8 | P2 | static-inference | novel | `pr_gate.rs:3865` | Per-Run revise push lease-only, no fast-forward check |
| F9 | P2 | static-inference | known | `branch_cleanup.rs:1630` | Interrupted runs treated terminal; partial cleanup never retried |
| F10 | P2 | static-inference | known | `pr_gate.rs:3466`, `:4447` | Duplicated review loop and two report validators (D7) |
| F11 | P2 | static-inference | novel | `scm.rs:1724` | SCM nits: no comment pagination, unencoded query, stale comments |
| C1 | Cut | static-inference | novel | `pr_gate.rs:931,973` | Test-only HostCheckRunner shims and switch (≈−45 LOC) |
| C2 | Cut | static-inference | novel | `branch_cleanup.rs:761` | "kept: PR not merged" bookkeeping every poll (≈−60 LOC) |
| C3 | Cut | needs-host-verification | novel | `branch_cleanup.rs:1486` | One-time backfill branch (≈−45 LOC) |
| C4 | Cut | static-inference | known | `branch_cleanup.rs:1240` | Mirror preflight run 3× per run (≈−15 LOC) |
| C5 | Cut | static-inference | novel | `branch_cleanup.rs:347` | Identity fn `dir_or_git` (−4 LOC) |
| C6 | Cut | static-inference | known | `pr_gate.rs:1271` | Label-only `detect_sandbox_denial` heuristics (≈−40 LOC) |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F2 (per-gate isolation, ≈+20 LOC), F3 (client timeouts ≈2 LOC + per-check wall clock ≈30 LOC), F1 (reject/supersede status + route + lead tool, ≈+60 LOC), F4 (excluded ⇒ high risk, ≈+5 LOC).
- **Fold into Batch 9 design**: F10 + D7 seam map (split `pr_gate.rs`, one review loop, one prompt/report module for agenda #22), F5, F6, F7 (shared `git_cmd` with core hardening), F8.
- **Cut / Simplify**: C1, C2, C4, C5 now; C3 after host check; C6 optional.
- **Defer**: F9, F11.

## Callers
- **Coverage Declaration**: Full read (prod) `pr_gate.rs` 1–6098, `scm.rs` 1–2036, `scm_observer.rs` 1–729, `branch_cleanup.rs` 1–1969 | Grep-only `pr_gate/tests.rs`, inline test mods, targeted lookups (`hub_api.rs`, `http.rs`, `main.rs`, store, core `mirror.rs`/`runs.rs`, `provider.rs`, `triage.rs`, `polyclave-adapters/src/claude.rs`, `.github/workflows/check.yml`, spec/AGENTS/PLAN-ISSUES/HANDOFF anchors) | Not touched: other hub modules, UI, mesh, os.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - Gate task `spawn_pr_gate_task` (`hub_api.rs:2151-2190`; Err while non-terminal ⇒ Failed) → `execute_per_run_pr_gate` (`pr_gate.rs:3154`) / `execute_job_branch_gate` (`:4272`); resume `start_pr_gate_locked` (`hub_api.rs:2192-2345`).
  - Startup: `recover_job_branch_gates` (`hub_api.rs:2346`), `recover_stalled_pr_gates` (`pr_gate.rs:3082`, PerRun only), `reconcile_auto_merge` (`:6007`), scratch sweep (`main.rs:139`), one-time cleanup (`main.rs:135`); observer every 30 s (`hub_api.rs:1470`).
  - Human/lead: `approve_pr_gate` (`pr_gate.rs:5405`; JobBranch ⇒ 409), `pause_all` (`:5937`), `GET /api/maintenance/branch-cleanup` (`http.rs:184-187`). Gate routes are only list/get/run/diff/approve (`http.rs:179-183`); lead MCP only open/get/approve.
  - Reviewer `hub_api.rs:886-935` (no tools, echoed-files check, 2 retries); revise = `schedule_revision` as `TurnMode::WorkerChat` (`hub_api.rs:1064-1085`).
  - Auth surface in slice: GitHub PAT only (`scm.rs:29-53`, `pr_gate.rs:2221-2332`). Boundaries: `ScmClient` 2 prod impls; `HostCheckRunner`, `MirrorPusher`, `ReviewerExecutor`, `WorkerReviseExecutor` 1 each — legitimate I/O test seams, keep.

## Safety constraints
- **Non-Cuttable Invariants Audit**:
  1. R1/R3 & Attempt isolation — holds: gate heads are executor-verified `verified_result_sha`; `verify_job_branch_ticket_ownership` (`pr_gate.rs:4112-4192`); mirror read-only in checks. Edge F9(a) deletes an Interrupted run's `refs/bases/<runId>` → Retry fails closed (`mirror.rs:298`), no false `done`.
  2. Git red lines — hold for `main` (job-branch FF-only, `pr_gate.rs:4022`); Per-Run PR branch lease-push without FF (F8).
  3. Sandbox fail-closed — holds (non-macOS ⇒ NO_SANDBOX ⇒ human; `detect_sandbox_denial` only relabels an already-failed check). Gaps: no wall clock (F3); shared writable `CARGO_TARGET_DIR` (`pr_gate.rs:5044`) allows cross-gate cache poisoning (theoretical).
  4. Auth boundaries — only the PAT here: `SecretToken` zeroized/redacted, error bodies 256-char + redacted (`scm.rs:657-681`), log redirect followed without auth; F7 parity gap.
  5. Untrusted data — holds (`source='host'`, prefix `provider.rs:152`, admission never grants basis without a verified human `triage.rs:41-55`); weaknesses F5, F6.
  6. Private files / privacy — not affected (check scratch via `create_private_dir`, swept at start).
- **Verification of Plan's "To-Verify" Claims**:
  - `pr_gates` lacks cancel/reject, blocks `delete_project`: **confirmed, wider** (`dto.rs:598-614`, `project_delete.rs:25`; F1).
  - Per-Run vs Job-branch coexistence/duplication: **confirmed** (F10); creation serialized per branch (`stage2.rs:1103-1120`, unique index `:113-121`).
  - `git cherry` vs merge commits: **partial** — linearity (`branch_cleanup.rs:247`) not enforced (`mirror.rs:440-475`); only merge-only content misjudged.
  - Repeated mirror preflight: **confirmed** 3× (C4). Partial-error retry: **confirmed gap** (`branch_cleanup.rs:1748-1764`).
  - `detect_sandbox_denial` (`pr_gate.rs:1271`) as a safety risk: **refuted**, label only (C6).
  - Orphans: **partial** — remote PR branches never deleted; `polyclave-review-*` temp worktrees unswept after crash (`polyclave-check-*` are, `main.rs:139`).
  - Gate task Err ⇒ wedged gate: **refuted** (`hub_api.rs:2151-2190`).
- **D1 drift**: decision 18 floor vs F4 → worse, realign; decision 43 "never auto-merge until stable" (`spec:230`) vs `pr_gate.rs:3916-4019` → acceptable as opt-in, fix stale comment `:3899-3902`; AGENTS "never force-push" vs F8 → realign or document gate-branch exception.

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**:

| Module | LOC | pub fn | Error variants | Switches | Tests | Real-device verified |
|---|---|---|---|---|---|---|
| `pr_gate.rs` | ≈6,098 | 44 (36 `pub`) | crate `Error` (17) | settings: review/merge mode, `scm_policy`, revise rounds, job-branch host checks, extra sensitive paths, min free bytes; 6 env vars; `apply_ci_aligned_rules` (always true in prod) | 118 (`pr_gate/tests.rs`) | partial: local job-branch path (HANDOFF 8.x); GitHub per-Run path "least real use" (`PLAN-ISSUES.md:1053`) |
| `scm.rs` | 2,036 | 8 (7) | `ScmError` 10 | reviewer token present | 16 inline | no evidence |
| `scm_observer.rs` | 729 | 5 (4) | none | 30 s hardcoded; admission mode | 22 inline | no evidence |
| `branch_cleanup.rs` | 1,969 | 5 (3) | string `CleanupErrorEntry` | none (`refs/heads/main` hardcoded) | 15 inline | no evidence |

- **S0 corrections** (fact pack, not code): prod LOC was cut at the first `#[cfg(test)]` *attribute*, not the test module — `pr_gate.rs` 1,028 → ≈6,098 (attr at `:1029`), `branch_cleanup.rs` 127 → ≈1,969 (`:128`); hub prod total understated ≈6.9k; Slice 2 prod ≈10.8k (≤13k holds). Route table misses `/maintenance/branch-cleanup` (multi-line `.route(`).
- **Triggers**: observer every 30 s; per open per-Run PR ≥4 REST calls/poll (state, check-run pages, comments, reviews) ≈480/h; Escalated/Paused never retired ⇒ ≈10 lingering PRs exhaust a 5,000/h PAT. `review_plan` spawns one `git` per file; ≤24 chunks × 48,000 B; 2 retries/chunk. Mirror preflight 3×/run (C4).
- **Human interventions per job (job-branch path)**: 1 approval (by design, decision 43) + manual `scripts/lead/gate.sh` full suite (`cargo test --workspace`, `test:browser` always skipped, `pr_gate.rs:807-816`; known `PLAN-ISSUES.md:1077,1353`) + a branch rename after any code-caused host-check failure (F1).
- **"Author away 7 days" (D3)**: parked gates accumulate, one broken PR silently halts observation, Escalated PRs keep burning API quota, a hung check stays wedged — no unattended recovery.

## Findings
### F1 [P1] [static-inference] [known] Parked gate has no terminal action (reject / cancel / supersede)
- **Location**: `dto.rs:598-614` (`PrGateStatus`), `pr_gate.rs:5168-5211`, `hub_api.rs:2256-2285`, `stage2.rs:1103-1120`, `project_delete.rs:25`, `hub.rs:122`
- **Problem / Drift / Redundancy**: only approve/run exist. A host-check failure parks a job-branch gate in `awaiting_checks` (no worker bounce); resume needs that status *and* the same `head_sha`, and creation refuses a second active gate for the `job_branch` in the repo (any ticket) — a fixed head can never be gated (workaround: new branch name or manual SQL). The gate also blocks `delete_project` (`NOT IN merged,escalated,failed`) and ticket auto-close; the two disagree on `scope_violation` (`hub.rs:122` settled, `project_delete.rs:25` not).
- **Action & Blast Radius**: terminal `superseded`/`rejected` statuses, `POST /api/pr-gates/{id}/reject`, lead MCP `reject_pr_gate`; job-branch create supersedes an `awaiting_checks` gate whose head is an ancestor of the new head; one store terminal-status const. ≈+60 LOC (proto, store, hub, UI label).

### F2 [P1] [static-inference] [novel] One failing PR silently starves the whole SCM observer
- **Location**: `scm_observer.rs:247-283` (`poll_once`), `:716` (`let _ = self.poll_once()`), `stage2.rs:1942` (`created_at DESC`)
- **Problem / Drift / Redundancy**: any per-gate error (`get_pr_state`, check/comment listing, store) is `?`-returned, aborting the sweep; the loop drops it unlogged. A permanent error on the newest PR (repo renamed ⇒ 301 with redirects disabled `scm.rs:538`; 404; revoked scope) stops merge detection, CI evidence, `auto_merge_checked_gate`, ticket close and cleanup for every older gate, invisibly. Only Merged/Failed are skipped (`:252`). `reconcile_auto_merge` (`pr_gate.rs:6030-6045`) shows the right per-gate pattern.
- **Action & Blast Radius**: per-gate `match`/`continue` + `eprintln!` + gate detail; retire Escalated gates with a closed PR; back off on repeated errors. ≈+20 LOC, observer only.

### F3 [P1] [static-inference] [novel] No timeouts on host checks or GitHub write/GraphQL calls
- **Location**: `pr_gate.rs:1807-2087` (`spawned.wait()` `:2001`; the file's only `Duration` is the 6 h scratch age); `scm.rs:537-541` (client), `:545-655` (`rest_json`, `rest_optional`, `graphql`); only `readonly_request` has 20 s (`:431`).
- **Problem / Drift / Redundancy**: a hung check (e.g. `cargo clippy` waiting on the shared `CARGO_TARGET_DIR` lock held by another/orphaned check, or a looping `build.rs`) keeps the gate in `awaiting_checks` with a live task ⇒ resume refused "already running" (`hub_api.rs:2278-2285`); restart re-runs it (`recover_job_branch_gates`). A stalled GitHub connection hangs the gate task, `pause_all` disarm (holding the per-gate lock) and the single observer loop.
- **Action & Blast Radius**: `Client::builder().timeout(30s).connect_timeout(10s)` ≈2 LOC; per-check wall clock with process-group kill and `timed out` detail ≈30 LOC.

### F4 [P1] [static-inference] [novel] Review-excluded files auto-merge unseen under `by_risk`/`direct`
- **Location**: `pr_gate.rs:432-451` (exclusions), `:2838-2880` (`host_high_risk_reason`), `:2883-2917`, `:3935-3984`; `spec:86-93`
- **Problem / Drift / Redundancy**: `yarn.lock`, `npm-shrinkwrap.json`, `generated/` paths and binaries are dropped from reviewer text (names only, `:3530-3537`) yet are not high risk (lockfiles missing from the list; generated/binary never checked; `ReviewFile.excluded` ignored). Only an all-excluded diff escalates (`:2774`, `:4092`), so one harmless visible file plus a swapped binary or a `yarn.lock` pointing at a hostile tarball merges with no human once the visible part is approved. Decision 18 lists dependency files as high risk and makes "all reviews approve" a floor no mode skips → worse, realign. Dormant: default `merge_mode=human`, decision 43 bars auto-merge until stable (`spec:230`) → P1 not P0.
- **Action & Blast Radius**: `excluded.is_some()` ⇒ high risk + floor failure (`await_human_approval_with_detail`); one const for both lists. ≈+5 LOC.

### F5 [P2] [static-inference] [novel] Reviewer prompt framing and verdict reconciliation (D4)
- **Location**: `pr_gate.rs:38-50`, `:92-108` (`build_reviewer_prompt`), `:197-212`; `hub_api.rs:660-681` (`parse_review_outcome`)
- **Problem / Drift / Redundancy**: the system prompt marks repo/PR/commit/diff/first-round text untrusted, but the user prompt concatenates mandate, overview, raw `Files:` paths (newlines allowed) and raw patch with no nonce delimiters, then appends "Anonymized first-round reviews:" *after* the patch (forgeable). The outcome trusts JSON `verdict` only; the report's final verdict line is required but never compared, so `approve` + a request-changes report passes. Mitigants: no tools, echoed-files check, heterogeneous seats.
- **Action & Blast Radius**: nonce-fenced blocks; cross-reviews before the patch; compare with `parse_review_report_verdict` (`attempts.rs:125`), downgrade mismatch to revise. ≈+15 LOC.

### F6 [P2] [static-inference] [novel] Observer forwards raw, unbounded third-party PR text and wakes the Hub per event
- **Location**: `scm_observer.rs:572-575`, `:605-608`, `:127-171`; `provider.rs:152`; `triage.rs:48-54`
- **Problem / Drift / Redundancy**: any non-bot account's comment/review body is queued verbatim behind the "[host observation, not from the user]" prefix; admission defaults to Proposal (`verified_human=false`). Basis boundary holds; residual is injection pressure and a paid Hub wake per comment.
- **Action & Blast Radius**: cap bodies (≈2 KiB), quote-fence as untrusted, coalesce wakes per sweep. ≈+15 LOC.

### F7 [P2] [needs-host-verification] [novel] Token-bearing push lacks core git hardening
- **Location**: `pr_gate.rs:2221` (`PUBLISH_CREDENTIAL_HELPER`), `:2301-2332` (`clean_git`, `remote_git`) vs `mirror.rs:133-134`
- **Problem / Drift / Redundancy**: push runs in the mirror without pinning `core.hooksPath` or neutralizing repo-local `url.*.insteadOf`/`protocol.*`; the helper answers any host. Whoever can write mirror config/hooks can redirect the token or run a hook holding it. Seatbelt workers cannot (`polyclave-adapters/src/claude.rs:741-743`); other vendors and reviewer CLIs unverified.
- **Action & Blast Radius**: reuse core `base_git_command` flags + `-c protocol.allow=never -c protocol.https.allow=always`; helper checks `host=github.com`. ≈+10 LOC.
- **Host Verification Command**: from a Codex/agy/dsh Run and a reviewer turn: `git -C <run-mirror> config --local url.x.insteadOf y` and `touch <run-mirror>/hooks/pre-push` — both must be denied.

### F8 [P2] [static-inference] [novel] Per-Run revise push is lease-only, no fast-forward check
- **Location**: `pr_gate.rs:3864-3874` → `push_verified_sha` (`:2366-2456`, `--force-with-lease`); job-branch uses `verify_strict_fast_forward` (`:4351`, `:4830`)
- **Problem / Drift / Redundancy**: revise heads come from a WorkerChat turn; R1 checks trailers on `base..tip`, not descent from the previous PR head, so rewritten history is lease-pushed. Never `main`, but AGENTS.md says never force-push → realign.
- **Action & Blast Radius**: `verify_strict_fast_forward(mirror, current_head, new_head)`, escalate on failure. ≈+5 LOC.

### F9 [P2] [static-inference] [known] branch_cleanup edge cases
- **Location**: `branch_cleanup.rs:1204-1207`, `:1629-1631`, `:1896-1898`, `:247`, `:1748-1764`, `:802-835`
- **Problem / Drift / Redundancy**: (a, novel) `Interrupted` — the retryable state, also set by user `allow_retry` (`runs.rs:1329-1335`, `:833-835`) — is treated as terminal: with a cherry-merged/empty tip its refs incl. `refs/bases/<runId>` are deleted and a later Retry fails closed (`mirror.rs:298`). (b) linearity unenforced, low impact. (c) mixed error/deletion results recorded once, never retried; later failed/abandoned runs leak refs. (d) run-not-found / missing-repo paths return without a report ⇒ redone + logged every 30 s.
- **Action & Blast Radius**: keep refs while Interrupted with retry budget; record (d); idempotent periodic retry. ≈+15 LOC.

### F10 [P2] [static-inference] [known] Duplicated review loop / validators — Batch 9 seam map (D7)
- **Location**: `pr_gate.rs:3466-3780` vs `:4447-4798`; `pr_gate.rs:112-212` vs `attempts.rs:101-135`
- **Problem / Drift / Redundancy**: review rounds, cross-review and escalation report are written twice (≈300 LOC each); two fence/verdict parsers diverge; every fix (e.g. F5) lands twice.
- **Action & Blast Radius**: split `pr_gate.rs` (prod lines → module, tests from `pr_gate/tests.rs`): `prompt.rs` 30–212+653–663 (5; merge store validator; agenda #22 seam) · `review_plan.rs` 252–606 (12) · `host_checks.rs`+`macos_sandbox.rs` 703–2168 (25) · `publish.rs` 2170–2532 (16; move `clean_git` into a shared `git_cmd` with core `base_git_command`) · `risk.rs` 214–225+2837–2917 · `review_loop.rs` (shared, ≈−250 LOC) · `per_run.rs` 3154–4020 · `job_branch.rs` 4022–5248 (5) · `merge.rs` 2791–2835+5250–6097 (24). Also `scm.rs` → `scm/github_readonly.rs` (400–525, 685–975, 1787–1877) + trait/DTOs + writes; `branch_cleanup.rs` → ref primitives / merge cleanup / one-time migration. Batch 9 multi-vendor manager and Hub fallback touch `select_reviewers_for_gate` (`:2919-2998`) and `ReviewerExecutor`; agenda #22 needs a reusable reviewer session (today one-shot per chunk, `hub_api.rs:886-935`).

### F11 [P2] [static-inference] [novel] SCM / gate nits
- **Location / Problem**: `scm.rs:1724-1741` comments/reviews first page only (30) — busy PRs lose events; `scm.rs:1354-1357` `head=`/`base=` query unencoded though `encode_query` exists (`:1803`); `scm_observer.rs:526-547` conflict dedupe (`last_event_etag="conflict"`) never reset; `pr_gate.rs:2799-2811` `AutoMergeLocks` never evicts; `scm.rs:1785` doc comment on the wrong fn; `pr_gate.rs:807` skip reason "left to the host gate and CI" misleading for job-branch gates.
- **Action & Blast Radius**: paginate, encode, reset on clean, fix comments/wording. ≈+20 LOC.

### Cut candidates (D2 anti-anchoring; none touches §1.3)
- **C1 [Cut] [static-inference] [novel]** test-only HostCheckRunner surface: `skip_reason_for_check` (`pr_gate.rs:973-979`, `:2108-2118`), `ci_aligned_skip_reason` shim (`:931-937`), default `check_disposition` chain, `apply_ci_aligned_rules` (always true in prod), `with_commands`/`with_sandbox_probe` (0 prod refs), `run_check` (prod calls only `run_check_in_context`, `:5130`). Reachability: tests only; blast: ≈33 sites in `pr_gate/tests.rs`. ≈−45 LOC.
- **C2 [Cut] [static-inference] [novel]** `record_unconfirmed_github_merge`/`keep_after_unconfirmed_github_merge` (`branch_cleanup.rs:750-788`): runs for every open per-Run PR each poll (`scm_observer.rs:308,349,378,413,446`; `pr_gate.rs:5824,5837`) to persist "kept: PR not merged"; read only by its own dedupe and manual `GET /api/maintenance/branch-cleanup` (`HANDOFF.md:932`). Keep the confirmed-merge report only. ≈−60 LOC + `unconfirmed_reason`.
- **C3 [Cut] [needs-host-verification] [novel]** one-time C1→C2 backfill (`branch_cleanup.rs:1486-1529`), dead once every project row is flagged. ≈−45 LOC. Host: `sqlite3 <state-dir>/polyclave.sqlite "SELECT count(*) FROM project_branch_cleanups WHERE json_extract(report_json,'$.mirror_bases_pruned') IS NOT 1"` → 0.
- **C4 [Cut] [static-inference] [known]** `local_mirror_preflight` up to 3× per run (`branch_cleanup.rs:1240`, `:1341`, `:582`): compute once, pass down. ≈−15 LOC, ⅔ fewer git spawns.
- **C5 [Cut] [static-inference] [novel]** identity fn `dir_or_git` (`branch_cleanup.rs:347-349`). −4 LOC.
- **C6 [Cut] [static-inference] [known]** (optional) `detect_sandbox_denial` (`pr_gate.rs:1271-1310`): ≈40 LOC of heuristics that only relabel an already-failed check (tested `pr_gate/tests.rs:8683`); output containing "sandbox-exec:" mislabels a real failure. Use exit status + excerpt.

## Not Checked
- Real GitHub runs of the per-Run path (none evidenced); API-budget numbers are estimates.
- Host reproduction: sandboxed-check hang/orphans across restart (F3); mirror-config writability for non-Claude workers/reviewers (F7); C3 DB state.
- Windows/Linux: host checks fail closed to a human (NO_SANDBOX); not exercised on real devices.
- Tests read by grep only; none run (read-only Run). Out of slice: UI rendering of gate states, `hub_api.rs` beyond cited lines (Slice 4), store schema/migrations (Slice 5a).
- `CARGO_TARGET_DIR` cross-gate poisoning: theoretical, not probed.

VERDICT: REQUEST CHANGES