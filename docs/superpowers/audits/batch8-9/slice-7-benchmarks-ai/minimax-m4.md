# Batch 8→9 Audit — slice-7-benchmarks-ai

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (docs-only delta vs `b33f4cd`; per the S0 fact pack the code outside `docs/` is identical — not reported as a defect)
- **Vendor / Observed Model / Effort**: `minimax / MiniMax-M4 / n/a (no effort control exposed to this session)`
- **Network Access Observed**: `no` (no web search and no page fetch were performed; every external fact below comes from the five in-repo research documents and is marked with its source and date)

## Executive Summary

- **The external-benchmark delta is small, and the valuable part is already absorbed.** The mechanisms the five historical documents flagged as worth borrowing are, with two exceptions, already in the code: host-side R1 verification, Attempt generations, host Seatbelt for claude/agy/dsh, vendor-native config-directory isolation (`CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GEMINI_HOME` / `AGY_HOME`), disposable-worktree reviewers, and per-turn host MCP tokens. The two unabsorbed ideas that would pay for themselves immediately are small: a worktree include list (fixes the missing-`node_modules` problem that cost a fix or CI round in every UI job) and an in-Run "your report is missing these sections, try again, at most twice" loop (T3 Code has it; Polyclave only sets `valid_review = false` and makes the coordinator re-run the whole Run).
- **No crate replacement clears the ≥300-line net-deletion bar without landing on a security-critical path.** The one genuine size candidate is the hand-rolled ACP bridge (`crates/polyclave-adapters/src/acp.rs`, 1,583 production lines, no inline tests). Every other candidate is either below the threshold or sits on R1 / auth / gate semantics where a rewrite costs more than it deletes. Verdicts and deletable-LOC estimates are in External Benchmarks.
- **One P1 on the AI-autonomy path (F1).** The Worker preamble (`crates/polyclave-core/src/runner.rs:1135`) still says nothing about how to verify when the sandbox cannot run the full suite, and the host never runs the gate itself (`host_run` is a reserved enum value with no producer). That combination is the documented cause of a recurring pattern of wasted Runs: ten non-productive dispatches across the seven 8.2–8.4c jobs.
- **The audit's own baseline has a defect (F2).** The S0 fact pack reports "Agent MCP (`hub_api/tools.rs`, 0 tools)". There are twenty (twelve for every agent caller, eight more for a Hub caller), and the Worker-facing host MCP server (`crates/polyclave-adapters/src/mcp.rs`) is not inventoried at all. Slice 4's five-surface auth matrix is built on that inventory.
- **The Hub has no compaction state at all (F5).** `sessions.rolling_summary` exists in the schema and the DTO, but no production code writes it, so every provider switch or thread rebuild replays the entire message history. This is the single most important "state that must survive compaction" gap in the D9 question, and it is already scheduled for Batch 9 (decision 40) — it should not slip a second time.

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | static-inference + doc-evidenced | known | `crates/polyclave-core/src/runner.rs:1135` | Worker preamble has no sandbox-limited verification contract and the host never runs the gate (`host_run` has no producer) → recurring wasted Runs |
| F2 | P2 | static-inference | novel | `docs/superpowers/audits/batch8-9/fact-pack.md` `4 vs `bins/polyclaved/src/hub_api/tools.rs:822` | Fact pack reports 0 Agent MCP tools (20 exist) and omits the Worker-facing host MCP server entirely |
| F3 | P2 | doc-evidenced | known | `HANDOFF.md` 8.2 job A / 8.2 job B / codex-service-tier | Fix-round review coverage decays: four fix commits merged with no re-review Run because Ticket budgets ran out |
| F4 | P2 | needs-host-verification | known | `bins/polyclaved/src/daemon.rs:114`, `bins/polyclaved/tests/cli_daemon_lifecycle.rs:151` | The same two Windows portability root causes recurred three times in six merges, and the baseline still shows the same test red on an identical tree |
| F5 | P2 | static-inference + doc-evidenced | known | `crates/polyclave-proto/src/dto.rs:294`, `bins/polyclaved/src/routes.rs:477` | `sessions.rolling_summary` has no writer; `hub_delta` replays every message on rebuild or profile switch |
| F6 | P2 | static-inference | novel | `bins/polyclaved/src/setup.rs:104` (`codex_config`) | Hand-rolled TOML section updater leaves an array-of-tables `polyclave` entry in place and appends a second one |
| F7 | Cut | static-inference | known | `crates/polyclave-hub/src/{evolution,council,curation,triage}.rs`, `crates/polyclave-mesh/src/lib.rs` | Paused / never-exercised subsystems still occupy Hub MCP tool surface, routes and UI; cutting them needs a user direction decision |

## Prioritized Action List

- **Must fix before Batch 9 (P0/P1)**: F1 — add the sandbox-limited verification contract to `worker_instructions` and make `host_run` real (or state explicitly that the host gate stays a manual lead step).
- **Fold into Batch 9 design**: F3 (reserve a re-review Run in the Ticket budget), F5 (compaction writer; already decision 40), F4 (a single Windows portability sweep instead of a third point fix).
- **Cut / Simplify**: F7 (mesh / evolution / council / curation / triage — needs a direction decision first), F6 (replace the hand-rolled TOML section updater with a comment-preserving editor, below the 300-line replacement threshold but a correctness risk).
- **Defer**: the ACP-bridge transport replacement (External Benchmarks 8a.2, candidate 1) — only after a real-payload regression suite exists; every external crate's maintenance status needs an online check before any of these are scheduled.

## Callers

- **Coverage Declaration**: Full read — the audit plan, the S0 fact pack, the five historical competitor/security documents, `Cargo.toml`, `apps/polyclave-app/ui/package.json`, `HANDOFF.md` sections 8.2–8.4c, `PLAN-ISSUES.md` open items (lines ~1040–1390). Grep-only — `Cargo.lock` (package names only), all of `crates/**/src` and `bins/**/src` (targeted patterns plus per-file line counts), `apps/polyclave-app/ui/src` (paused-feature reachability only). Not touched — the rest of `HANDOFF.md`, every test file (per the plan's unified test-reading rule), `apps/polyclave-app/src-tauri`, `scripts/`, `.github/workflows/`, and `docs/superpowers/specs/**` beyond the fact pack's mechanical index.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**: the three MCP tool surfaces (`bins/polyclaved/src/hub_api/tools.rs` agent/Hub tools, `bins/polyclaved/src/lead_mcp_tools.rs` lead tools, `crates/polyclave-adapters/src/mcp.rs` Worker-facing host server); the `polyclaved setup` config-writing entry point; the vendor-CLI launch boundary (`crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-adapters/src/{acp,claude,codex,agy,dsh}.rs`); and the two seams the D8 verdicts depend on — git CLI invocation versus a git library, and the SCM HTTP client versus an SDK.

## Safety constraints

- **Non-Cuttable Invariants Audit**: no recommendation in this report deletes or weakens any of the six invariants. (1) R1/R3/Attempt isolation — I recommend *against* replacing the git-CLI mirror plumbing with a library precisely because `receive.denyDeletes`, `denyNonFastForwards` and the per-commit `Run-Id` trailer scan are the R1 evidence path. (2) Git red lines — no force-push or history-rewrite suggestion appears anywhere in this report. (3) Sandbox fail-closed — the host Seatbelt layering is recommended for retention, and the queued worker-sandbox tightening is treated as the right direction. (4) Five auth surfaces — this slice flags the fact-pack tool-inventory error (F2) and defers the `setup` token-scope question to Slice 4 rather than judging it here. (5) Untrusted data — this report carries no instructions to the Hub and treats every quoted artifact as data. (6) Private file permissions and the privacy scan — this report contains no absolute local paths, no usernames, no e-mail addresses and no key-shaped literals.
- **Verification of Plan's "To-Verify" Claims**:
  - S0 fact pack `4 "Agent MCP (`hub_api/tools.rs`, 0 tools)" → **refuted**: `tool_list` (`bins/polyclaved/src/hub_api/tools.rs:822`) builds 12 tools for every agent caller and adds 8 more when `hub` is true; the dispatcher is `tool(&self, caller: &ToolScope, …)` at `tools.rs:511`.
  - `PLAN-ISSUES.md:1361` item 1 ("the Hub's host tools cannot read Run status, Attempt status, turn end reason") → **partial / stale**: a `get_run` tool now exists (`tools.rs:856`) exposing status, current Attempt status, `end_reason`, `report_present`, parsed `verdict`, `missing_sections` and `valid_review`. The event timeline is still absent.
  - `PLAN-ISSUES.md:1353` ("the Worker preamble should say how to verify when the full suite cannot run here") → **confirmed open**: `worker_instructions` (`runner.rs:1135`) contains only the Run id, the attempt branch, the delivery text, the dev-port range and the prompt.
  - `PLAN-ISSUES.md:1079` ("`host_run` exists only as a test-result source; nothing runs it") → **confirmed**: the only production reference is a read (`tools.rs:497`); the enum value is reserved in `crates/polyclave-store/src/test_results.rs:38` and every other occurrence is a test insert or a UI label.
  - Scheduled item "MAX_REVISE_ROUNDS 3 → 2" → **confirmed done**: `crates/polyclave-hub/src/pr_gate.rs:30` reads `const MAX_REVISE_ROUNDS: u32 = 2;`.
  - The 2026-12-02 research document's recommendation 3 ("use `CLAUDE_CONFIG_DIR` / `CODEX_HOME` rather than overriding `HOME`") → **confirmed absorbed**: `claude.rs:865`, `codex.rs:107`, `agy.rs:58-61`, `acp.rs:1306-1307`.

## Frequency claims

- **Complexity Budget (measured in this slice; "prod ≈" is the first `#[cfg(test)]` line minus one, i.e. an upper bound)**:

| Module | Total lines | prod ≈ | Basis |
|---|---:|---:|---|
| `crates/polyclave-adapters/src/acp.rs` | 1,583 | 1,583 | no `#[cfg(test)]` in the file (grep) |
| `crates/polyclave-adapters/src/mcp.rs` | 1,177 | 826 | `#[cfg(test)]` at :827 |
| `crates/polyclave-hub/src/scm.rs` | 3,128 | 2,036 | S0 fact pack |
| `crates/polyclave-hub/src/scm_observer.rs` | 2,092 | 729 | `#[cfg(test)]` at :730 (fact pack agrees) |
| `crates/polyclave-hub/src/pr_gate.rs` | 6,101 | 1,028 | S0 fact pack (`#[cfg(test)]` at :1029 agrees) |
| `crates/polyclave-hub/src/branch_cleanup.rs` | 4,583 | 127 | S0 fact pack (`#[cfg(test)]` at :128 agrees) |
| `crates/polyclave-core/src/mirror.rs` | 1,942 | 1,391 | S0 fact pack (`#[cfg(test)]` at :1392 agrees) |
| `crates/polyclave-core/src/classify.rs` | 230 | 134 | `#[cfg(test)]` at :135 |
| `crates/polyclave-core/src/scope.rs` | 382 | 323 | `#[cfg(test)]` at :324 |
| `crates/polyclave-core/src/worktree.rs` | 517 | 156 | `#[cfg(test)]` at :157 |
| `crates/polyclave-core/src/runner.rs` | 1,347 | 1,174 | `#[cfg(test)]` at :1175 (two earlier item-level attributes at :110, :149) |
| `crates/polyclave-hub/src/cli_provider.rs` | 2,933 | 931 | S0 fact pack (`#[cfg(test)]` at :932 agrees) |
| `crates/polyclave-hub/src/api_provider.rs` | 830 | 447 | `#[cfg(test)]` at :448 |
| `crates/polyclave-hub/src/evolution.rs` | 661 | 417 | `#[cfg(test)]` at :418 |
| `crates/polyclave-hub/src/triage.rs` | 422 | 219 | `#[cfg(test)]` at :220 |
| `crates/polyclave-hub/src/usage.rs` | 424 | 282 | `#[cfg(test)]` at :283 |
| `crates/polyclave-hub/src/notify.rs` | 476 | 244 | `#[cfg(test)]` at :245 |
| `crates/polyclave-mesh/src/lib.rs` | 636 | 391 | S0 fact pack |
| `crates/polyclave-os/src/unix.rs` | 2,017 | 1,302 | S0 fact pack (`#[cfg(test)]` at :1303 agrees) |
| `crates/polyclave-os/src/windows.rs` | 1,621 | 1,298 | `#[cfg(test)]` at :1298 |
| `crates/polyclave-os/src/lib.rs` | 801 | 574 | `#[cfg(test)]` at :575 |
| `bins/polyclaved/src/setup.rs` | 324 | 293 | `#[cfg(test)]` at :294 |
| `bins/polyclaved/src/hub_api/tools.rs` | 966 | not measured | — |

  The "prod ≈" method was validated against six independent fact-pack numbers (`pr_gate.rs`, `branch_cleanup.rs`, `mirror.rs`, `runs.rs`, `cli_provider.rs`, `scm_observer.rs`) — all agreed to the line.

- **Trigger & Intervention Evidence (HANDOFF 8.2–8.4c, seven jobs)**:

| Job | Worker commits | Non-productive dispatches | Review Runs | Fix commits never re-reviewed | Merge-reviewer interventions |
|---|---:|---:|---:|---:|---|
| 8.2 job A (hub-chat-fixes) | 5 | 0 recorded | 1 (changes requested, 8 findings) | 2 (`2bc6e34..41021e5`) | hand check at 1440/375; read the fix commits himself |
| 8.2 job B (hub-chat-layout) | 6 | 4 (3 stops + `r5ef10e78`, no commit) | 1 (changes requested, 2 findings) | 1 (`4fcaf98`) | authorized 2 main-test changes; hand check |
| agy-acp-1526 + agy-acp-capture | 5 + 1 | 1 (`r72eb1bb0` cancelled after two 20-minute hangs) | 0 | 0 | took the Worker's commits unchanged; wrote the real-payload fix himself |
| 8.3 project-delete | 4 | 2 (`rb9a7dac1`, `r95926195`) | 2 (changes requested → approve with nits) | 0 | Windows portability fix `dd80e01` |
| 8.4a cli-daemon-lifecycle | 3 | 0 | 1 (approve with nits, 4 nits) | 0 | Windows portability fix `8f480e7` |
| 8.4b cli-onboarding-tools | 3 | 3 (`rbdfea9a9`, `r8eaeea14`, `r9a3ea095`) | 1 (approve with nits) | 0 | authorized 2 main-test updates |
| 8.4c cli-setup-and-package | 4 | 0 | 1 (approve with nits, 1 finding) | 0 | lead quota exhausted before the ready line; Windows fix `1ee14dc` |

  Totals: ~25 productive Worker Runs, **10 non-productive dispatches (~29 % of dispatches)**, 7 review Runs (2 requested changes, 5 approved with nits), **4 fix commits merged with no re-review Run**, and **3 merge-reviewer Windows portability fixes for the same two root causes in 6 merges**. Three Tickets hit their budget ceiling (`t3cfea7fb` 6→8, `t45b417fe` 6→8, `t51677bdf` exhausted).

## Findings

### F1 [P1] [static-inference + doc-evidenced] [known] The Worker has no contract for "I cannot verify here", and the host never verifies for it

- **Location**: `crates/polyclave-core/src/runner.rs:1135` (`worker_instructions`); `crates/polyclave-store/src/test_results.rs:38` (`host_run` reserved, no producer); `bins/polyclaved/src/hub_api/tools.rs:497` (the only production read of a `host_run` row).
- **Problem / Drift / Redundancy**: `worker_instructions` builds the whole Worker preamble from five pieces — Run id, attempt branch, a delivery paragraph (three variants), the dev-port range, and the task prompt. It says nothing about what to do when the sandbox cannot run the project's own checks. Inside the sandbox there is no `node_modules`, no loopback for `claude`/`dsh` Workers, and nested `sandbox-exec` is refused, so the macOS Seatbelt tests in `polyclave-adapters` fail for every Worker. `PLAN-ISSUES.md:1353` records the consequence precisely: "a Worker that reads that as 'the workspace is red' stops and submits a partial slice — this explains a run of 'worker reported the work incomplete' on `run-cleanup` (`r007911ff` ran 100 s, 25 tool calls, then stopped after seeing it)". The same pattern recurs in the handover record: `r1c899001` and `r8c6c3309` ended as `needs_review` because the codex Worker called the work incomplete when it could not run `tsc` or the browsers; `r72eb1bb0` hung twice (0 % CPU, 20+ minutes each) on an existing polyclave-core test and had to be cancelled and resolved failed; 8.2 job A records that Workers could not compile the UI at all. The host-side counterpart is equally unused: `host_run` exists as a `test_results` source and is read by `tools.rs:497`, but nothing ever writes it, so "the host runs the gate at the exact `result_sha`" — the one source of test evidence that is not a Worker claim — never happens, and the lead runs `scripts/lead/gate.sh` by hand and accepts the result by hand for every Run (`PLAN-ISSUES.md:1079`).
- **Action & Blast Radius**: (a) Add to `worker_instructions` the exact fallback commands and one rule: "an environment limit is not a reason to submit a partial slice; only a real design conflict is" — roughly +10–15 lines, with the existing test `worker_instructions_include_dev_ports_and_loopback_bind` (`runner.rs:1241`) extended to assert the new text. (b) Make `host_run` real: when a Run reaches `done`, the host runs the per-repository gate commands in a fresh worktree at the exact `result_sha`, records them as `host_run` rows, and returns a failure to the Worker as a correction. This is the queued gate-pipeline job; the command set must be a per-repository setting reachable only with the local token, never taken from Ticket text (prompt-injection boundary). Cross-slice: `runner.rs` belongs to Slice 5a; this finding is filed here because the D9 friction log is this slice's scope and `PLAN-ISSUES.md:1353` assigns the decision to "gate-pipeline or the audit".
- **Severity note**: filed as P1 under the plan's "autonomy-pipeline break with a workaround" clause; the workaround (the lead hand-runs the gate and hand-accepts) is stable and documented, so a coordinator may reasonably downgrade it to P2. The hang in `r72eb1bb0` is the strongest argument for keeping it at P1.

### F2 [P2] [static-inference] [novel] The S0 fact pack's MCP inventory is wrong and incomplete

- **Location**: `docs/superpowers/audits/batch8-9/fact-pack.md` `4 ("Agent MCP (`hub_api/tools.rs`, 0 tools)") versus `bins/polyclaved/src/hub_api/tools.rs:511` (`tool` dispatcher) and `tools.rs:822` (`tool_list(hub: bool)`).
- **Problem / Drift / Redundancy**: `tool_list` returns twelve tools for every agent caller (`list_repo_files`, `read_repo_file`, `search_repo`, `get_run_diff`, `get_run`, `list_branches`, `branch_commits`, `read_branch_file`, `branch_ci_runs`, `memory_brief`, `memory_search`, `memory_propose`) and eight more for a Hub caller (`create_or_update_ticket`, `dispatch_task`, `memory_commit`, `memory_supersede`, `memory_archive`, `start_council`, `run_pr_gate`, `dispatch_remote`) — twenty in total, not zero. Separately, the Worker-facing host MCP server (`crates/polyclave-adapters/src/mcp.rs`, 826 production lines, an axum router over a `HostTools` trait) is not inventoried in `4 at all, although `worker_instructions` (`runner.rs:1135-1160`) names its tools `submit_result`, `report_blocked` and `commit_and_stage`. The mechanical extraction that produced the fact pack evidently did not match this file's tool-declaration shape.
- **Action & Blast Radius**: correct `4 of the fact pack (docs-only, no code change) before Slice 4's auth matrix is synthesized, and add the Worker-facing host server as a third MCP surface with its tool list. No production impact.

### F3 [P2] [doc-evidenced] [known] Review coverage decays on fix rounds because Ticket budgets do not reserve a re-review

- **Location**: `HANDOFF.md` 8.2 job A ("No re-review of the fix commits"), 8.2 job B ("No re-review of `4fcaf98`"), and the codex-service-tier section ("Ticket `t51677bdf` had no Run left for a re-review, so I checked the fix diff myself").
- **Problem / Drift / Redundancy**: every one of the last seven jobs had a review round that requested changes; in four cases the fix commits were merged without a second review Run, and the merge reviewer read the diff himself. The cause is arithmetic, not judgement: a Ticket's `max_runs` is guessed up front, three of the last Tickets hit the ceiling (`t3cfea7fb` 6→8, `t45b417fe` 6→8 at 7/8, `t51677bdf` exhausted), and the re-review Run is the first thing to be squeezed. The result is that the gate's "review is a gate, not a suggestion" property holds for the first round and degrades silently afterwards — and the audit itself (a `review_only` workload) is exposed to exactly this, since `submit_result` does not reject a malformed report and the coordinator must re-run the slice Ticket.
- **Action & Blast Radius**: reserve one Run for re-review in the Ticket budget by construction (budget = tasks + 1), or chain "fix round → re-review" as one gate-pipeline step so it cannot be skipped. Both are Batch 9 design items; the immediate mitigation is a playbook line that a fix commit may not be merged on a hand-read alone without recording why.

### F4 [P2] [needs-host-verification] [known] Two Windows portability root causes have now been point-fixed three times, and the gate is still intermittently red

- **Location**: `bins/polyclaved/src/daemon.rs:114` and `bins/polyclaved/tests/cli_daemon_lifecycle.rs:151` (symptom sites named in the plan's CI baseline); the three fixes are `dd80e01` (`std::fs::canonicalize` keeps the Windows extended-length verbatim prefix while `MirrorManager` uses `polyclave_os::canonical_real_path`), `8f480e7` (`write_private_file` on an already-open `daemon.log` → sharing violation) and `1ee14dc` (`lock_host` truncating an open `host.lock`).
- **Problem / Drift / Redundancy**: all three fixes landed in the last six merges and all three were written by the merge reviewer, not by a Worker — the class of defect is discovered at the gate rather than in a Run. Despite both known sites being fixed, the audit's CI baseline still records `concurrent_mcp_leads_share_one_daemon` failing with `os error 32` on `b33f4cd` (run `48244051042`) while the identical tree passed on `1ee14dc` (run `48241790529`). Either a third site exists or the test itself races. The practical consequence is governance, not correctness: the merge reviewer's playbook already contains "a flaky Windows network failure: rerun the failed job" as a routine step, so the Windows gate signal is routinely overridden by a human rerun.
- **Action & Blast Radius**: one sweep instead of a fourth point fix — enumerate every `write_private_file` call that can target an already-open path and every `std::fs::canonicalize` that should be `polyclave_os::canonical_real_path`, and give the lifecycle test a deterministic barrier instead of a timing assumption. This is a Slice 4 / 5b item; it is filed here because the recurrence rate is a D9 friction datum.
- **Host Verification Command**: `gh run view 48244051042 --log-failed` (to confirm the failing assertion is still the sharing violation), then `git log --oneline -5 -- bins/polyclaved/src/daemon.rs` to confirm both point fixes are present.

### F5 [P2] [static-inference + doc-evidenced] [known] The Hub has a compaction column and no compaction writer

- **Location**: `crates/polyclave-proto/src/dto.rs:294` (`pub rolling_summary: String`), `bins/polyclaved/src/routes.rs:477-478, 558, 588` (read-only), `crates/polyclave-hub/src/cli_provider.rs:1791, 2102` (the only inserts, both inside the test module), `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:202` ("当前代码从未写入它"), `PLAN-ISSUES.md:1164`.
- **Problem / Drift / Redundancy**: the schema, the DTO, the generated `proto.ts` and three route reads all carry `rolling_summary`, and no production code ever writes it. The spec's own reconstruction story ("the host can rebuild losslessly from `rolling_summary` plus recent `messages`") is therefore not implementable today; `hub_delta` replays every message on a rebuild or a profile switch (`PLAN-ISSUES.md:1164`). For a Hub that is meant to outlive a single vendor thread, this is the difference between a session that survives a model switch and a session that re-reads its whole history every time — in cost, in latency, and in the risk that an old instruction resurfaces as if it were current.
- **Action & Blast Radius**: Batch 9 decision 40 already specifies the shape (append-only `hub_summaries`, `covers_through_msg_id`, a fixed-section summary that is refused and retried once if a section is missing, `sessions.rolling_summary` mirroring the latest body). Until it lands, every provider switch pays a full replay; the audit should record that as a known cost rather than a surprise.

### F6 [P2] [static-inference] [novel] The hand-rolled Codex TOML updater can leave two `polyclave` MCP entries

- **Location**: `bins/polyclaved/src/setup.rs:89` (`codex_config`) and `setup.rs:104` (the `[[` branch that sets `skip = false`); `multiline_state` at `setup.rs:123`.
- **Problem / Drift / Redundancy**: `codex_config` removes an existing entry by scanning lines and skipping only the two headers `[mcp_servers.polyclave]` and `[mcp_servers.polyclave.env]`. A line that starts with `[[` sets `skip = false` unconditionally, so an array-of-tables spelling `[[mcp_servers.polyclave]]` is preserved, and the updater then appends a fresh `[mcp_servers.polyclave]` table at the end of the file — leaving two entries that resolve to the same server name. The parser is otherwise careful (it tracks quoted and multi-line strings, keeps comments, and re-reads the file to detect a concurrent change), and the failure needs an unusual hand-written config, so this is a maintainability and correctness risk rather than a live defect.
- **Action & Blast Radius**: replace the section scan with a comment-preserving TOML editor (see External Benchmarks 8a.2, candidate 5 — below the 300-line threshold, so this is a hygiene fix, not a crate-replacement win) or add the array-of-tables shape to the three `setup::tests` cases. Cross-slice: `setup.rs` belongs to Slice 4. Line anchors here were derived from an offset read starting at line 70 (±2).

### F7 [Cut] [static-inference] [known] Paused and never-exercised subsystems still occupy the Hub's tool surface, routes and UI

- **Location**: `crates/polyclave-hub/src/evolution.rs` (417 prod), `crates/polyclave-hub/src/triage.rs` (219 prod), `crates/polyclave-hub/src/curation.rs` (117 total), `crates/polyclave-hub/src/council.rs` (944 total), `crates/polyclave-mesh/src/lib.rs` (391 prod); Hub tools `start_council` and `dispatch_remote` in `bins/polyclaved/src/hub_api/tools.rs:900-960`; routes `/evolution/distill`, `/evolution/suggestions/{id}/apply`, `/skills/{id}/rollback`, `/community/*`, `/councils/{id}/resolve`, `/mesh/*` (fact pack `3); UI references in `views/settings.ts`, `views/inspector.ts`, `api/client.ts`, `i18n.ts`.
- **Problem / Drift / Redundancy**: the 2026-11-29 competitor review recommended freezing the mesh crate, the evolution engine and one of the two review systems, and the project's own spec has since superseded Council's anonymous design-stage role (decision 29: reports must be signed, no anonymity). `PRODUCT.md:37` still has to warn the reader that the memory vector is "a 128-dimension hashed byte-trigram count … Do not call it semantic search on the page". Meanwhile the Hub's tool list advertises `start_council` and `dispatch_remote` to every Hub turn, so a Hub that is told "use what you have" can reach a subsystem that has never run on two machines.
- **Action & Blast Radius**: this is a direction decision, not a unilateral cut — the mesh crate is also an auth surface (D4), so removing it reduces attack surface but changes a spec decision. If the user agrees: mesh ≈ 391 prod lines plus routes, store tables and UI; evolution ≈ 417 prod lines plus four routes; curation 117 and triage 219 prod lines. If the user prefers to keep them, the cheaper half-measure is to remove `start_council` and `dispatch_remote` from the Hub tool list until each has a real run behind it, which costs nothing and removes the "the model can reach an unproven subsystem" path.

## External Benchmarks (8a)

### 8a.1 Delta versus the five historical documents

**Already absorbed, and worth saying so** (each line is checkable in the code today):

| Borrowed idea | Source document | Where it lives now |
|---|---|---|
| Host-side completion verification, not agent self-report | 2026-11-24 prior art (zeroshot's SHA checks) + 2026-11-29 review | `classify.rs` (134 prod), `mirror.rs` (1,391 prod), `pr_gate.rs` (1,028 prod) |
| Reviewer cannot be trusted to stay read-only via a vendor "plan" mode | 2026-11-24 T3 probe, round 2 | reviewers run in disposable worktrees (`pr_gate.rs` review dispatch, per the 2026-12-07 gate-review note) |
| Per-turn host tool token, idempotent settlement, retry cap | 2026-11-25 Orca comparison `4 | per-turn token at `crates/polyclave-core/src/runner.rs:452`; revise cap `pr_gate.rs:30` |
| Supervisor process groups, start-time identity | 2026-11-25 Orca comparison `4 | `polyclave_os::ManagedChild` (used by `acp.rs`); Windows Job Objects in `polyclave-os/src/windows.rs` |
| Vendor-native config directories instead of overriding `HOME` | 2026-12-02 credential research, recommendation 3 | `claude.rs:865`, `codex.rs:107`, `agy.rs:58-61`, `acp.rs:1306-1307` |
| Do not mirror or symlink the user's whole agent config; do not install global hooks | 2026-11-25 Orca `5, 2026-12-02 `2 | isolated homes; host MCP injected per session, not written into the user's config by a Worker |

**Still unabsorbed, ranked by value for a single-author tool**:

1. **A worktree include list** (Paseo's `.worktreeinclude`, described in the 2026-11-29 review and the 2026-12-02 document). This is the direct fix for the one Worker limitation that cost a fix or CI round in every UI job: `node_modules` is absent in the Attempt worktree. Verdict: **borrow this one idea**.
2. **In-Run structured-output correction** (T3 Code's `agent(..., { returns: Schema })`: "格式不对会让 agent 改正，最多 2 次", 2026-11-24 prior art `3.1). Polyclave already parses the report (`crates/polyclave-hub/src/repo_tools.rs:260` computes `missing_sections`) but only records `valid_review = false` (`classify.rs:141`); the audit plan then requires the coordinator to re-run the whole slice Ticket. Verdict: **borrow this one idea** — the parser already exists, only the loop is missing.
3. **Per-worktree setup/teardown hooks** (Paseo's `paseo.json`). Verdict: **explicitly reject** — a per-repository hook that runs inside the Worker sandbox is a supply-chain surface, and the include list plus the Worker's own package manager covers the real need.
4. **E2EE relay, native mobile apps, plugin marketplace** (Paseo, Orca). Verdict: **explicitly reject** — Tailscale plus QR pairing is enough for one person on one machine; a third-party relay would re-introduce the push-payload privacy problem the project already refused (Orca's push gateway sends title and body, 2026-11-25 `3).
5. **Four-level runtime permission modes / an approval bridge** (T3 `runtimeMode`, vibe-kanban `ExecutorApprovalBridge`). Verdict: **explicitly reject** — already decided in the 2026-12-02 document `4.4: unattended Workers run fully automatically inside the sandbox and the hard gates live at delivery. A binary model is simpler and has fewer states to get wrong.
6. **"Unknown does not prove completion"** (herdr). Verdict: **already exceeded** — Polyclave refuses to settle (`Unreadable → Interrupted`) where herdr only declines to claim.

**What looks better or simpler today than in any of the five documents**: the whole product is now one Rust workspace with two direct dependency families (axum/tokio/rusqlite on the server, Tauri on the shell) and a UI with exactly two runtime dependencies; `polyclave-os` has **zero** external dependencies; there is no logging framework, no CLI framework and no git library — the last three are deliberate and each is defended below.

### 8a.2 Crate / dependency replacement (hard threshold: net deletion ≥ 300 lines)

| # | Hand-rolled subsystem | Prod LOC | Candidate | Est. net deletion | Verdict |
|---|---|---:|---|---|---|
| 1 | ACP bridge for `agy acp` (`crates/polyclave-adapters/src/acp.rs`) | 1,583 | an ACP client crate (e.g. the Agent Client Protocol Rust library) — **needs-online-verification** | 500–900 if the transport and JSON-RPC framing go; the permission policy, isolated home, token passing and update-to-line conversion stay | **Borrow / partial replace, but not before Batch 9.** This is the only real size candidate. Two preconditions: the crate's maintenance status must be checked online, and a real-payload regression suite must exist first — the 2026-12-09 `agy-acp-capture` job exists precisely because a *derived* payload fixture was wrong. |
| 2 | GitHub SCM client (`crates/polyclave-hub/src/scm.rs`) | 2,036 | a GitHub API SDK — **needs-online-verification** | 600–1,000 on paper | **Explicitly reject for now.** This file holds the reviewer token ≠ bot token split, the `expectedHeadOid` compare-and-swap, and the pause path that revokes auto-merge. Preserving those fail-closed semantics would eat most of the deletion, and a large dependency tree would enter an auth surface. |
| 3 | Host MCP server (`crates/polyclave-adapters/src/mcp.rs`) | 826 | an MCP Rust SDK — **needs-online-verification** | 300–500 | **Explicitly reject for now.** This is the R1 admission path: per-turn bearer token, idempotent settlement, `review_only` gating, `verified_tip`. An SDK's transport would still have to be wrapped in exactly those checks. |
| 4 | Git plumbing (`mirror.rs` 1,391, `worktree.rs` 156, `local_git.rs`, `branch_cleanup.rs` 127) | ~2,000 | a git library (libgit2 or gix bindings) — **needs-online-verification** | below threshold after keeping the mirror policy | **Explicitly reject.** R1 depends on exact `git` CLI semantics — the `Run-Id` trailer scan, and a host-owned bare mirror configured with `receive.denyDeletes` and `denyNonFastForwards`. Moving to a library changes who configures the mirror, which is the trust boundary itself. |
| 5 | Config-file editing (`bins/polyclaved/src/setup.rs`) | 293 | a comment-preserving TOML editor — **needs-online-verification** | 60–90 | **Reject on the threshold**, but fix F6 anyway: the hand-rolled scanner is a correctness risk and the replacement is cheap. |
| 6 | Keychain access via `/usr/bin/security` (`crates/polyclave-os/src/lib.rs:515-532`) | ~30 | a keyring crate (already present in `Cargo.lock` as a transitive dependency) — **needs-online-verification** | < 100 | **Reject on the threshold.** Note separately that Windows/Linux parity is a product question, not a crate question. |
| 7 | Windows process control (`crates/polyclave-os/src/windows.rs`, ~30 `unsafe` Win32 call sites, Job Objects) | 1,298 | a Windows bindings crate (already in `Cargo.lock` transitively) — **needs-online-verification** | 100–250 | **Reject on the threshold.** `polyclave-os` having zero dependencies is a deliberate property; do not trade it for a partial FFI cleanup. |
| 8 | Logging (`eprintln!` everywhere; no `log` or `tracing` reference in the workspace) | — | a logging facade + subscriber | negative (net addition) | **Explicitly reject** as a replacement; observability belongs to D6, not to a deletion argument. |
| 9 | CLI argument parsing (`setup.rs:21-52`, `main.rs` dispatch) | ~120 | a CLI framework | < 100 | **Reject on the threshold.** |
| 10 | macOS Seatbelt profile generation (`claude.rs`, `adapters/src/lib.rs`) | ~1,000 | — | — | **Nothing to replace it with.** This is the differentiator the 2026-12-02 document identified: none of the seven surveyed projects builds a host-level OS sandbox. |
| 11 | Memory vector (`crates/polyclave-store/src/stage4.rs:121`, 128-dimension hashed trigram) | — | a local embedding model (decision 25) | — | **Not a crate swap.** It is a model dependency the user has not chosen yet; `PRODUCT.md:37` already tells readers not to call it semantic search. Defer. |

### 8a.3 Vendor-CLI duplication

| Capability | Provided natively by the vendor CLI | Does Polyclave re-implement it? | Verdict |
|---|---|---|---|
| Session resume | yes — `--resume`, `exec resume`, `session/load` | **No** — it uses the vendor's own (`cli_provider.rs:139, 183`; `acp.rs:106, 143`) and stores the thread id (`attempts.agent_thread_id`, `sessions.agent_thread_id`) | Correct. Do not build a shadow thread store. |
| Sandbox / isolation | partly — Codex `workspace-write`, Claude bypass mode, `agy --sandbox` (proven insufficient) | **Layered, not duplicated** — host Seatbelt for claude/agy/dsh (spec decision 19), Codex keeps its own | Keep. The 2026-12-02 document shows no surveyed project does this; it is the product's strongest claim. |
| Worktree | no vendor provides it | `worktree.rs` plus per-Attempt staging | Not duplication; git provides the primitive, Polyclave provides the generation policy. |
| Review / merge gate | no vendor provides it | `pr_gate.rs` | Not duplication — this is the product. |
| Subagents | yes — Claude and Codex both spawn their own | **Neither disabled nor budgeted**: no occurrence of "subagent" in `crates/**/src` or `bins/**/src` | **Gap, and it is a decision, not a bug.** A Worker can spend quota outside the Ticket's `max_runs`. Either forbid it in the Worker preamble or count it; leaving it undefined is the only wrong answer. |
| MCP injection | vendors load the user's global MCP config | Isolated homes plus per-session injection of the host server | Not duplication; strictly better than Orca, which mirrors global config and installs global hooks. |
| Writing the user's vendor config | vendors own `.claude.json` / `.codex/config.toml` | `polyclaved setup` writes a persistent `polyclave` MCP entry into both | **Asymmetric on purpose** (CLI edition, spec decision 46). Consequence worth stating: the twenty lead tools are then present in *every* session of that user, not only in Polyclave Runs. Token scope and reachability belong to Slice 4. |

### 8a.4 Mechanism-level comparison

| Project + mechanism | Polyclave today | Verdict | Polyclave lines that would go |
|---|---|---|---|
| Paseo — `.worktreeinclude` copies untracked files into the worktree | Attempt worktree starts empty of untracked files; `node_modules` absent | **Borrow one idea** | none deleted; ~40 lines added in `worktree.rs`, and the "host runs `tsc` before CI" workaround goes away |
| T3 Code — schema output with up to 2 in-Run corrections | `submit_result` accepts anything; `valid_review = false` afterwards | **Borrow one idea** | the coordinator's "re-run the slice Ticket" path (process), plus the standalone `missing_sections` diagnostic if it becomes the correction payload |
| Paseo — `paseo.json` setup/teardown hooks per worktree | none | **Explicitly reject** (supply-chain surface inside the sandbox) | — |
| Orca — terminal-screen / hook based permission prompts with allow-once | none; unattended Workers, hard gates at delivery | **Explicitly reject** (already decided, 2026-12-02 `4.4) | — |
| Orca — push notifications carrying title and body through a third-party gateway | no push; opt-in count-only local notification (`crates/polyclave-hub/src/notify.rs`, 244 prod) | **Explicitly reject** (privacy) | — |
| herdr — "unknown does not prove completion" | `Unreadable → Interrupted`; the host refuses to settle | **Already exceeded** | — |
| PraisonAI — application-layer command blacklist as a "sandbox" | host Seatbelt, fail-closed | **Explicitly reject** (the surveyed project's own threat model calls its blacklist "not a security boundary") | — |
| vibe-kanban — unified approval bridge across vendors | none | **Explicitly reject** (blocking approvals cut unattended throughput) | — |
| T3 Code / Orca — per-session MCP injection, never writing user config | per-session injection for Workers; `polyclaved setup` writes user config for the lead | **Keep both, but note the asymmetry** (8a.3, last row) | — |
| AionUi — per-session skills symlink view | skills synchronised into isolated homes | **Equivalent** | — |

### 8b Network boundary (honest declaration)

No network access was used. Every competitor fact above is quoted from the five in-repo documents (dated 2026-11-24 to 2026-12-02) and may be stale; every crate and project maintenance status is **needs-online-verification**. If the coordinator wants current ecosystem facts, the plan's frozen-snapshot step (`docs/superpowers/audits/batch8-9/external-landscape.md`, ≤ 20 entries, dated) should run first and be fed to this slice again.

## AI First-Person Wishlist & Anti-Wishlist

### Role-based friction log

**Worker.**
- Cannot verify its own work, and is not told what to do instead → `r007911ff` (100 s, 25 tool calls, then stopped), `r1c899001` and `r8c6c3309` (ended `needs_review`, accepted by hand). See F1.
- Can hang with no way to be reached: `r72eb1bb0` hung twice at 0 % CPU for 20+ minutes on an existing test, and the handover records the general rule — "a Worker cannot receive messages mid-Run and the lead cannot cancel Runs; a Run stuck in a hung test needs the host (cancel via the API) or the user".
- Gets refused for scope reasons that were never in front of it: `rbdfea9a9` (schema), `r8eaeea14` (tool-count assertion), `r9a3ea095` (sandbox heredoc), `rb9a7dac1` and `r95926195` (missing enum variant and ownership rule), `r5594dc85` (a constraint read as wider than the task). Five of the ten non-productive dispatches are "the Ticket or the work list was wrong", not "the Worker was wrong".
- Derives a payload instead of capturing one: the `agy-acp-1526` fixture was wrong and cost a second job (`agy-acp-capture`). The lesson is already written down; it needs to become a preamble rule ("a protocol fix must be built on a captured payload").

**Reviewer.**
- A malformed report is not corrected in place; it costs a whole Run (`valid_review = false`, then re-dispatch).
- The reviewer's own sandbox blocks 12 of 25 loopback-dependent tests (`rc37863f9`: "12 loopback-dependent mock tests blocked by sandbox `os error 1`"), so a reviewer verifies less than it claims to.
- Fix rounds are not re-reviewed (F3).

**Hub / lead.**
- Cannot cancel a Run and cannot widen a Ticket's paths once created; a lead without shell access cannot move its own job branch to a Run's result branch (`PLAN-ISSUES.md:1361` items 3).
- Its own quota is a single point of failure: in 8.4c the lead's quota ran out after R1 verification but before the ready line, and the merge reviewer had to run the host gate, CI and the merge.
- Has no compaction state (F5), so every provider switch replays the whole history.
- Cannot read a Run's event timeline even now (F2's `get_run` covers status, attempt, end reason and report, not the timeline).

### State that must survive compaction or crash recovery

1. **The Hub's rolling summary** — exists as a column, has no writer (F5). Without it, "the host can rebuild the session losslessly" is not true.
2. **The vendor thread identity** — `sessions.agent_thread_id` and `attempts.agent_thread_id`, plus `hub_provider_threads(session_id, profile_id, agent_thread_id, last_synced_msg_id)`. This is what makes `--resume` incremental instead of a full replay, and it is already persisted.
3. **Ticket, Run, Attempt and PR-gate state** — in SQLite, with the authoritative mirror as the external check. This is the part that is genuinely durable.
4. **Open user questions and decisions** — today they live in the conversation, which is exactly what a compaction loses; the Batch 9 summary format names them as a required section, which is the right instinct.
5. **A Run's "why it stopped"** — `end_reason`, `blocked_reason`, `worker_claim`, test results. Present and now readable through `get_run`; the timeline is not.

### Top 5 wishlist (ROI ≈ frequency × Runs saved ÷ implementation complexity)

1. **In-Run report correction, at most two retries.** *Frequency*: every `review_only` Run that misses a section. *Saved*: one full Run per malformed report, plus the coordinator's re-dispatch. *Complexity*: low — `missing_sections` is already computed (`repo_tools.rs:260`). **Trade-off**: delete the coordinator-side "invalid format → re-run the slice Ticket" path, and fold the standalone `missing_sections` diagnostic into the correction payload so one field serves both.
2. **Make `host_run` real: the host runs the repository's gate commands at the exact `result_sha`.** *Frequency*: every Run. *Saved*: the lead's hand-run gate and hand-accept, plus the "Worker says incomplete" class of `needs_review`. *Complexity*: medium (a host-side worktree at the verified SHA, a per-repository command setting, a correction path back to the Worker). **Trade-off**: delete the lead's hand-run `scripts/lead/gate.sh` step and delete the "host-only checks" exception list that codex Workers currently trip over. Guardrail: the command set is a local-token-only per-repository setting, never Ticket text.
3. **A worktree include list.** *Frequency*: every UI Run (8.2 job A and job B both lost a round to it). *Saved*: one fix or CI round per UI job. *Complexity*: low. **Trade-off**: delete the "host runs `tsc` before CI" workaround and delete the per-job lesson that a UI Run must cite where each API property is declared. Guardrail: never copy `.env` or credentials (the 2026-12-02 document's warning); prefer a shared cache or symlink over copying `node_modules` per Attempt.
4. **Long-lived read-only reviewer/manager sessions with `--resume`** (agenda item 22). *Frequency*: every review Run, including all 32+ of this audit's. *Saved*: prompt-cache cost and re-reading the repository context, on every Run. *Complexity*: medium — `hub_provider_threads` already exists for Hub sessions. **Trade-off**: delete the one-shot `review_only` Run-per-review pattern and delete the per-Run full-context re-read in the reviewer preamble.
5. **A machine-readable work-list header that creates the Ticket** (`allowed_paths` plus a reserved re-review Run). *Frequency*: every job; three of the last Tickets hit their ceiling and `allowed_paths` went wrong three times (`PLAN-ISSUES.md:1086`). *Saved*: the five "blocked with no changes" dispatches and the `extend_ticket` round-trips. *Complexity*: low-medium. **Trade-off**: delete hand-typed `allowed_paths` (replaced by a hard dispatch check) and delete the common-case `extend_ticket` call by budgeting tasks + 1 re-review up front.

### Anti-wishlist — what must never be automated

1. **Direction changes.** Spec decisions, `direction` items in `PLAN-ISSUES.md`, new features, and the cut decision in F7. The user decides; the Hub may present options.
2. **Irreversible deletes.** `delete_project` (8.3), branch and mirror pruning, anything under the state root, and any history rewrite. `delete_project`'s two-click confirm that names what disappears is the right shape.
3. **Merging to `main` and arming auto-merge.** Decision 43 is explicit: never auto-merge until the user switches it on after the pipeline has run cleanly.
4. **Quota and spend.** Never silently switch vendor or model on a 429 (the audit plan forbids it); never auto-extend a Ticket budget; never auto-retry past the cap; never let a Worker spend outside its Ticket — which today includes vendor-side subagents (8a.3).
5. **Promoting a memory candidate into a project rule** that changes how future Workers behave. Keep `memory_commit` reviewable.
6. **Writing into the user's global vendor configuration.** `polyclaved setup` must keep showing the diff and asking; never write silently, never overwrite another entry.
7. **Accepting incomplete evidence.** `Unreadable → Interrupted` stays; a human resolves `needs_review`.
8. **Turning audit text into memory.** `resolve_run` on audit Runs stays a content-free placeholder, so no report becomes "verified memory" for later Workers.

## Not Checked

- **No crate or project maintenance status was verified** — this slice ran offline. Every external claim is marked needs-online-verification, and all competitor facts come from the five in-repo documents (2026-11-24 → 2026-12-02).
- **No competitor project was cloned, run or fetched.**
- **Windows was not reproduced.** F4 needs a host run; the command is in the finding.
- **No test file was read** (per the plan's unified test-reading rule), so "no test covers X" statements are limited to what the handover record reports.
- **Prod/test splits were not measured** for `council.rs`, `curation.rs`, `local_git.rs`, `repo_tools.rs`, `hub_api/tools.rs` and `lead_mcp_tools.rs`; the F7 LOC estimates for those are total-line figures.
- **One observation left for Slice 5a**: `crates/polyclave-core/src/runs.rs:1014-1020` passes the previous Attempt's `agent_thread_id` into the next Attempt. Whether inheriting the vendor conversation across an Attempt generation is intended (it is consistent with preserving native memory, and inconsistent with "the old worktree is never reused") was not verified here.
- **The lead-MCP token scope written by `polyclaved setup`** was not assessed; it belongs to Slice 4.
- **The 8.2–8.4c Run counts** are derived from the commit and Run lists in the handover record; a commit was used as a proxy for one productive Run.

VERDICT: REQUEST CHANGES