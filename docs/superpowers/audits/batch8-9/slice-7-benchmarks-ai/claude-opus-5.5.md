# Batch 8→9 Audit — slice-7-benchmarks-ai

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty — re-run inside this Run, no output)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / unknown (host preflight)`
- **Network Access Observed**: `yes (unused)` — the Claude Worker Seatbelt profile permits outbound 80/443/53 (`crates/polyclave-adapters/src/claude.rs:429`, `:596-617`); no web browsing, package download or other network call was made. Every upstream or vendor detail that is not in the 5 in-repo research docs is marked `needs-online-verification`.
- **Run notes**: review-only Run `r916ea348`; no file was created, modified or committed. `memory_brief` / `memory_search` were deliberately not called (plan §1.4.5 leak path, see F8); no other slice's output was read. `docs/superpowers/audits/batch8-9/external-landscape.md` does not exist, so no frozen 8b snapshot was available.

## Executive Summary

- **Two P1 autonomy-pipeline breaks, both with workarounds, both small fixes.** **F1**: every zsh here-doc or here-string inside a Worker sandbox fails with `can't create temp file for here document: operation not permitted`, because zsh writes those files under `TMPPREFIX` (default `/tmp/zsh`), not `TMPDIR`, and the shared helper sets only `TMPDIR/TMP/TEMP` (`crates/polyclave-adapters/src/lib.rs:974-990`). Reproduced in this Run; it is the recorded cause of blocked Run `r9a3ea095` (`HANDOFF.md:1458`) and a hole in the 2026-11-30 temp-dir fix (`PLAN-ISSUES.md:660-664`). **F2**: Worker turns have no inactivity stop, and none of the 20 lead tools or 20 Hub tools can cancel a Run; the spec-45 cancel guard `ensure_cancel_allowed` (`crates/polyclave-core/src/runs.rs:1249`) has zero callers. `r72eb1bb0` hung twice for 20+ minutes at 0% CPU and ended with the user taking partial work (`HANDOFF.md:1280`, `:1338`). Reusing the Hub's spec-41 watchdog unchanged would not have caught it: a live child process alone counts as activity (`crates/polyclave-hub/src/cli_provider.rs:1005-1008`).
- **Delta vs the 5 research docs: the safety lessons are absorbed, the contract/ergonomics lessons are not.** R1 SHA checks, per-turn tokens, idempotent settlement, retry caps, supervisor identity, pairing/revoke, metadata-only push, isolated vendor homes and credential read-denies are all in code (8a.1). Still unabsorbed and still costing Runs: an in-turn review contract (T3 corrects a missing schema result twice before failing), a vendor CLI version probe, a worktree setup hook (Workers have no `node_modules`), durable ask → answer → continue (T3 `ask`; also the unimplemented spec-33/34 answer path), and the research cut list (Mesh, Council, Evolution, 4-value `ReviewMode`).
- **Crates: exactly one replacement clears the ≥ 300 net-LOC bar.** The 467-line hand-rolled HTTP/1.1 client in `bins/polyclaved/src/lead_http.rs:229-695` → `reqwest::blocking` (reqwest 0.12 is already linked into `polyclaved` through `polyclave-hub`/`polyclave-mesh`, and `blocking` is already compiled in the workspace for src-tauri): ≈ −365 prod, ≈ −33 test (F12). ACP, MCP, process supervision, TOML editing and GitHub SCM all miss the bar or touch invariants (8a.2). The large deletions are paused features, not crates (F13: ≈ 2.4k counted prod lines).
- **Vendor-CLI duplication is mostly avoided; the one duplicate is a fake.** Codex runs in its own `workspace-write` sandbox, every vendor resumes natively, and host Seatbelt is applied only to CLIs that need external isolation (`lib.rs:41-89`). But `consult` is advertised to every Worker as "Ask a depth-one read-only advisor" and returns one fixed host string, ignoring the question (`runs.rs:1552-1559`; live output in F4) — cut it until the spec-33/34 manager path exists.
- **Shared audit inputs need a re-baseline before synthesis.** The S0 fact pack counts ≈ 20.9k production lines as inline tests (recount: 50,651 prod / 17,437 inline / 40,231 standalone vs 29,773 / 38,315 / 40,231), reports "0 tools" for the Hub tool list (actual 12 base + 8 Hub-only), and omits the promised intervention statistics (F6; statistics supplied under Frequency claims). The Batch 9 plan names a non-existent `crates/polyclave-hub/src/tools.rs` (F11).

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | test-evidenced | novel | `crates/polyclave-adapters/src/lib.rs:974` | zsh here-docs fail in Worker sandboxes: `TMPPREFIX` unset → `/tmp/zsh` EPERM (blocked `r9a3ea095`) |
| F2 | P1 | static-inference | known | `crates/polyclave-core/src/runs.rs:1249` | No Worker-turn inactivity stop, no lead/Hub cancel; spec-45 guard is dead code (`r72eb1bb0` hung 2 × 20+ min) |
| F3 | P2 | static-inference | novel | `crates/polyclave-core/src/runs.rs:851` | Blocked Runs can continue in the same Attempt via WorkerChat, but no lead/Hub tool exposes it; all 5 blocks were failed and re-dispatched |
| F4 | P2 | test-evidenced | novel | `crates/polyclave-core/src/runs.rs:1552` | `consult` advertises an advisor but returns a fixed one-line stub and ignores the question |
| F5 | P2 | static-inference | known | `crates/polyclave-adapters/src/mcp.rs:224` | Review format contract checked only post hoc (`valid_review`), never when `submit_result` is called |
| F6 | P2 | test-evidenced | novel | `docs/superpowers/audits/batch8-9/fact-pack.md:14` | Fact pack: ≈ 20.9k prod lines counted as inline tests; "0 tools"; intervention stats missing |
| F7 | P2 | needs-host-verification | novel | `crates/polyclave-store/src/stage2.rs:1451` | Windows failures fixed point by point (4 of 5 merge-reviewer commits); same classes recur; no lint guard |
| F8 | P2 | static-inference | known | `crates/polyclave-core/src/runs.rs:1342` | Lead-written resolve notes stored as host-`verified` memory and served to later Workers |
| F9 | P2 | static-inference | novel | `crates/polyclave-adapters/src/acp.rs:800` | No vendor CLI version probe or record; ≈ 240 lines of English-phrase heuristics instead of captured protocol |
| F10 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:70` | Agenda #22 resident review sessions conflict with blind multi-slice review; fork a frozen prefix instead |
| F11 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:95` | Batch 9 plan lists non-existent `crates/polyclave-hub/src/tools.rs` |
| F12 | Cut | static-inference | novel | `bins/polyclaved/src/lead_http.rs:229` | 467-line hand-rolled HTTP/1.1 client → `reqwest::blocking` (≈ −365 prod) |
| F13 | Cut | static-inference | known | `crates/polyclave-mesh/src/lib.rs:1` | Research cut list never executed: Mesh, Council, Evolution/`/skills`, `ReviewMode` 4→2 ≈ 2.4k counted prod |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: **F1** — add `TMPPREFIX=<temp>/zsh` in `apply_temp_dir_env` and route Codex through the same helper (≈ +4 / −11 prod, +15 test). **F2** — a Worker inactivity stop that counts only output events, MCP calls and process-tree CPU growth (not mere child existence) and ends the turn `interrupted`, never `done`; plus a lead/Hub `cancel_run` wired to `ensure_cancel_allowed` (or delete the guard and amend spec 45).
- **Fold into Batch 9 design**: **F6** (coordinator action before cross-model synthesis, no code: regenerate the LOC split and tool inventory, use the intervention table below); **F3** `continue_run` for lead and Hub as the first step of the spec-33/34 answer path; **F5** in-turn review contract (validator moved to `polyclave-store::attempts`); **F8** resolve notes no longer auto-verified; **F9** CLI version probe + captured protocol corpus; **F10** fork-from-frozen-prefix for audits and variable preamble lines moved after the prompt; **F11** fix the Batch 9 file list; **F7** clippy `disallowed-methods` + one Windows-safe create-if-absent primitive.
- **Cut / Simplify**: **F4** remove the `consult` tool until the manager path exists; **F13** Mesh, Council, Evolution/community/`/skills`, `ReviewMode` → {Off, Heterogeneous} after Slices 3/4 confirm reachability; **F12** `lead_http.rs` → `reqwest::blocking`.
- **Defer**: F12 timing (after Batch 9; it touches the Lead MCP auth surface); unify the three notification paths (`crates/polyclave-hub/src/notify.rs`, `bins/polyclaved/src/lead_mcp_tools.rs:838-840`, `apps/polyclave-app/src-tauri/src/shell.rs:238`); container/cloud sandbox backend (rejected for now, 8a.4 row 17).

## Callers
- **Coverage Declaration**: Full read: the 5 research docs (`docs/superpowers/research/2026-11-24-prior-art-and-direction.md`, `docs/superpowers/research/2026-11-24-t3-probe-results.md`, `docs/superpowers/research/2026-11-25-orca-comparison.md`, `docs/superpowers/reviews/2026-11-29-competitor-review/deepseek.md`, `docs/superpowers/research/2026-12-02-agent-credential-and-isolation-comparison.md`), `docs/superpowers/plans/2026-12-09-batch8-9-full-audit.md`, `docs/superpowers/audits/batch8-9/fact-pack.md`, `Cargo.toml`, `apps/polyclave-app/ui/package.json`, `HANDOFF.md:1122-1500` (8.2–8.4c only). | Grep-only: `Cargo.lock`; targeted reads (line ranges cited in the findings) of `crates/polyclave-adapters/src/{lib,claude,codex,agy,dsh,acp,mcp}.rs`, `crates/polyclave-core/src/{runs,runner,worktree,classify}.rs`, `crates/polyclave-store/src/{attempts,memory,stage2,stage4,test_results,lib,mesh_limits,remote_dispatch}.rs`, `crates/polyclave-hub/src/{pr_gate,repo_tools,cli_provider,usage,notify,council,evolution,scm}.rs`, `crates/polyclave-mesh/src/lib.rs`, `crates/polyclave-proto/src/dto.rs`, `crates/polyclave-os/src/unix.rs`, `bins/polyclaved/src/{routes,lead_http,lead_mcp,lead_mcp_tools,daemon,setup,main,service,hub_api}.rs`, `bins/polyclaved/src/hub_api/{http,tools}.rs`, crate `Cargo.toml` files, cited `PLAN-ISSUES.md` entries, `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`, `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md`, v5 spec decisions 1, 3, 29, 33–36, 40, 41, 45, `README.md:231`, `PRODUCT.md:37`. | Not touched: `apps/polyclave-app/ui/src/`, `apps/polyclave-app/ui/tests/`, `handcheck/`, `.github/workflows/`, `scripts/`, `packaging/`, standalone test files beyond targeted grep, `HANDOFF.md` outside 8.2–8.4c.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - *Worker MCP*: `crates/polyclave-adapters/src/mcp.rs:707-779` `definitions` (up to 8 tools: `memory_brief`, `memory_search`, `commit_and_stage` for host-staging vendors, `submit_result`, `report_blocked`, `report_progress`, `consult`, `memory_propose`); handlers `:197-260` (`submit_result`), `:341-371` (`report_blocked`), `:387-395` (`consult`), `:447` (`query_memory`).
  - *Hub tools*: `bins/polyclaved/src/hub_api/tools.rs:822` `tool_list` — 12 base tools + 8 Hub-only (`create_or_update_ticket`, `dispatch_task`, `memory_commit`, `memory_supersede`, `memory_archive`, `start_council`, `run_pr_gate`, `dispatch_remote`); no cancel or continue.
  - *Lead MCP*: `bins/polyclaved/src/lead_mcp_tools.rs:31-303` (20 tools; no cancel or continue); transport `bins/polyclaved/src/lead_http.rs:229-695`; loopback pin `bins/polyclaved/src/lead_mcp.rs:138-139,191`.
  - *HTTP control routes*: `bins/polyclaved/src/routes.rs:387-406` (`chat`, served as `/api/runs/{id}/worker-chat` → `TurnMode::WorkerChat`; refuses `done`/`failed` at `:393-395`), `:407-417` (`cancel`, never refused for the person), `:418` (`retry`).
  - *Turn lifecycle*: `crates/polyclave-core/src/runner.rs:356` (`schedule`), `:1135-1155` (`worker_instructions`); `crates/polyclave-core/src/runs.rs:812-900` (`begin`, WorkerChat continuation), `:1249-1261` (`ensure_cancel_allowed`), `:1287-1342` (resolve → `record_run_memory`), `:1430-1436` (blocked → `needs_review`), `:1552-1559` (`consult_read_only`).
  - *Review contract*: `crates/polyclave-hub/src/pr_gate.rs:30` (`MAX_REVISE_ROUNDS = 2`), `:32-33` (`REVIEW_REQUIRED_HEADINGS`), `:164` (`missing_review_sections`); `crates/polyclave-hub/src/repo_tools.rs:14,255-279` (`MAX_RUN_REPORT_BYTES`, `valid_review`, report truncation); `crates/polyclave-store/src/attempts.rs:77,125` (verdict parsers).
  - *Host gate*: `crates/polyclave-hub/src/pr_gate.rs:703-809` (`ci_aligned_host_checks`, `NO_SANDBOX_REASON`, `is_ci_only_host_check`); `crates/polyclave-store/src/test_results.rs:7,38,55` (`host_run` source reserved); `crates/polyclave-proto/src/dto.rs:378-400,750`.
  - *Sandbox / env boundary*: `crates/polyclave-adapters/src/lib.rs:41-89` (`VendorCapabilities`), `:238-246` (`private_dir`), `:963-990` (temp env), `:373-396,755` (isolated homes + skills sync); `codex.rs:44-53,93-105`; `claude.rs:48-74,418-432,596-617,712-728,765-793,862-865`; `agy.rs:53`; `dsh.rs:204`.
  - *Module seams that constrain fixes*: `polyclave-adapters` depends on `polyclave-store` but not on `polyclave-hub` (so the review validator must move into the store, F5); `cli_provider.rs` reuses the adapters' stream parsers (good seam); `mcp-lead` is synchronous by choice although `polyclaved` already links tokio and reqwest (F12).

## Safety constraints
- **Non-Cuttable Invariants Audit** (every recommendation in this report was checked against plan §1.3; none weakens an invariant):
  1. *R1/R3 and Attempt isolation* — F2's inactivity stop must end the turn `interrupted` and leave settlement to `classify_run` (`crates/polyclave-core/src/classify.rs:35`), which never upgrades unknown to `done`; F3's `continue_run` is the existing WorkerChat path, which keeps the same Attempt and still needs a host-verified `result_sha` for `done` (`runs.rs:851-900`); Wishlist #3 runs host checks at the exact `result_sha`, which strengthens R1. Rejected on this ground: `polyclave-verify` as a separate binary (8a.4 row 19).
  2. *Git red lines* — nothing proposed pushes, force-pushes or rewrites `main`; F13 deletions are ordinary reviewed commits; merges stay human (Anti-Wishlist #2).
  3. *Sandbox fail-closed, credential isolation* — F1 adds no write root: `TMPPREFIX` points inside the already-writable `<staging>/polyclave-tmp`. Wishlist #3's host-gate sandbox must be a dedicated profile with network off after setup and the credential read-denies of `claude.rs:48-74`. Rejected on this ground: replacing `polyclave-os` process identity with `sysinfo`/`process-wrap` (8a.2), container/cloud sandboxes (8a.4 row 17), vendor config mirroring (row 10).
  4. *Five auth surfaces* — F12 must keep `parse_loopback_port` (`lead_mcp.rs:191`), loopback-only targets, no proxy and no redirects; F2/F3 lead tools ride the existing Lead MCP bearer and repeat `check_local_worker_scope` exactly as `routes.rs:396-397` does; F13 removes the Mesh inbound surface (`bins/polyclaved/src/hub_api/http.rs:1709-1781,2016-2247`) — fewer surfaces, none weakened.
  5. *Untrusted data / `source='host'`* — F8 is itself an invariant-5 concern: lead-authored free text is stored as `status='verified'`, `created_by='host'` (`crates/polyclave-store/src/memory.rs:84-93`) and injected into later Worker briefs (`mcp.rs:447`); the fix narrows trust. F5's validator returns host-authored rejection text only. Wishlist #3's setup step executes repository-controlled install logic, so it runs inside the dedicated sandbox (with install scripts disabled where the tool allows) and its profile is a user decision (Anti-Wishlist #5).
  6. *Private files and privacy scan* — F7's create-if-absent primitive must keep `polyclave_os::write_private_file` `0600/0700` semantics. This report contains no absolute local paths, user names, e-mail addresses or secret-shaped literals (commit SHAs abbreviated).
- **Verification of Plan's "To-Verify" Claims**:
  - D8b (plan `:146`) "claude/agy/dsh Seatbelt hard-codes `allow_network: true`; only the Codex shell is offline" → **confirmed**: `claude.rs:429` (Worker profile used for claude/agy/dsh), outbound rules `:596-617`; Codex `sandbox_workspace_write.network_access=false` (`codex.rs:48`).
  - Plan `:41` "`resolve_run` notes reach `verified` memory via `runs.rs:1342` and leak through `memory_brief`" → **confirmed**: `runs.rs:1342` → `Store::record_run_memory` inserts `status='verified'`, `created_by='host'` (`memory.rs:84-93`); `memory_brief` serves up to 12 items within 6,000 bytes (`mcp.rs:447`), unscoped when no scope is given (`memory.rs:122-152`).
  - Fact pack §2 "29,773 prod + 38,315 inline" (`fact-pack.md:14`) → **refuted**: a brace-matched recount gives 50,651 prod + 17,437 inline (identical 68,088 sum); e.g. `crates/polyclave-hub/src/pr_gate.rs` has 6,100 prod lines (first `#[cfg(test)]` at `:1029`, real tests in the external `mod tests;` at `:6099`), not 1,028.
  - Fact pack §4 "Agent MCP (`hub_api/tools.rs`, 0 tools)" (`fact-pack.md:112`) → **refuted**: `hub_api/tools.rs:822` defines 20 tools (12 base + 8 Hub-only); the Worker MCP surface is `crates/polyclave-adapters/src/mcp.rs:707-779` (up to 8 tools).
  - Fact pack §4 "Lead MCP 20 tools" (`fact-pack.md:113`) → **confirmed** (`lead_mcp_tools.rs:31-303`).
  - Plan §5 S0 item 5 "HANDOFF 8.2–8.4c intervention statistics" (plan `:163`) → **partial**: `fact-pack.md:182-190` lists headings only; computed below under Frequency claims.
  - Fact pack flaky anchor "`crates/polyclave-core/tests/worker.rs:838` (Windows 10060)" (`fact-pack.md:10`) → **partial**: at `b33f4cd` line 838 is the doc comment of the `connect_loopback` bounded-retry helper (the mitigation); HANDOFF cites the failing site as `worker.rs:880` at earlier revisions (`HANDOFF.md:1256`, `:1262`); `PLAN-ISSUES.md:1339` records the helper's busy-spin. Root cause is Slice 5a/5b scope.
  - Fact pack CI note "`b33f4cd` Windows red at `concurrent_mcp_leads_share_one_daemon`, `os error 32`" (`fact-pack.md:9`) → **partial (consistent; CI log not re-read offline)**: the same test and error class were already fixed twice (`8f480e7`, `HANDOFF.md:1429`; `1ee14dc`, `:1492`); the cited symptom site `bins/polyclaved/src/daemon.rs:114` is only the error-formatting closure, so the third open path is unidentified (F7).
  - `HANDOFF.md:1338` "A Worker cannot receive messages mid-Run and the lead cannot cancel Runs" → **partial**: "lead cannot cancel" confirmed (no cancel among the 20 lead or 20 Hub tools); "cannot receive messages" holds mid-turn, but between turns a `needs_review`/`interrupted` Run accepts a WorkerChat turn on the same Attempt (`runs.rs:851-900`; HTTP `routes.rs:387-406`) — the gap is that no lead/Hub tool exposes it (F3).
  - Spec decision 45 (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:235-238`) "lead tools that change a running Run, including cancel, serialize or refuse safely" → **confirmed drift**: `runs.rs:1249-1261` exists with zero callers (`git grep` hits only the definition, the comment at `routes.rs:409` and `HANDOFF.md:390`).
  - Spec decisions 33/34 (`design.md:162-171`) "Worker questions go to a responsible manager; the host returns the final answer to the Worker as an instruction; at most 3 rounds per question, then the lead" → **not implemented**: `report_blocked` ends the turn and the Run settles `needs_review` (`runs.rs:1430-1436`); `consult` is a stub (F4); there is no host route that returns an answer to the blocked Worker except the UI's WorkerChat (F3).
  - Agenda 13a and `HANDOFF.md:1134`, `:1171`, `:1254` "Workers cannot run tsc/build/browser tests (no `node_modules`)" → **confirmed as recorded**; no worktree setup hook exists (`git grep -i` for `worktreeinclude`, `setup hook`, `post_create` over `crates/` and `bins/` finds no production hit).
  - `HANDOFF.md:1255` "codex Workers report `incomplete` for host-only checks despite rule 10" → **confirmed as recorded**: `r1c899001`, `r8c6c3309` ended `needs_review` and were accepted by the merge reviewer (`HANDOFF.md:1229`).
  - Agenda 10a "`rd0114b4d` wrong verdict words → `valid_review` false" (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:31`) → **confirmed mechanism**: review-only `submit_result` checks only "no SHA" and "non-empty report" (`mcp.rs:224-236`); headings and verdict are evaluated later (`repo_tools.rs:255-271`) (F5). Plan §2.2.2's "coordinator validates manually because `submit_result` does not reject" is **confirmed** by the same lines.
  - `PRODUCT.md:37` "vector recall is not semantic" → **confirmed**: 128-dim FNV hashed-trigram `local_embedding` (`crates/polyclave-store/src/stage4.rs:121-122`).
  - `README.md:231` "Mesh only tested in one process over loopback, never across two machines" → **confirmed as documented**; `deepseek.md:129` made the same point.
  - Batch 9 plan `:95` "Modify `crates/polyclave-hub/src/tools.rs`" → **refuted**: file absent; Hub tools are in `bins/polyclaved/src/hub_api/tools.rs` (F11).
  - External facts inside the 5 docs (e.g. Orca does not check results, `docs/superpowers/research/2026-11-25-orca-comparison.md:18`; T3 corrects a missing schema result twice, `docs/superpowers/research/2026-11-24-t3-probe-results.md:85`) → used as dated evidence; their current state is `needs-online-verification`.

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence** — this is a process slice, so the primary budget is rework frequency and human intervention, computed from `HANDOFF.md:1122-1500` (8.2–8.4c) because the fact pack omits it:

| Signal (8.2–8.4c) | Count | Evidence |
|---|---:|---|
| Distinct Run ids cited | 30 | 16 delivering Worker Runs, 7 review Runs, 5 blocked, 1 hung, 1 without commit |
| Worker dispatches without usable delivery | 7 of 23 (30%) | blocked `rb9a7dac1`, `r95926195` (`:1368`); blocked `rbdfea9a9`, `r8eaeea14`, `r9a3ea095` (`:1458`); hung `r72eb1bb0` (`:1280`); no commit `r5ef10e78` (`:1247`) |
| of which decision-type blocks (answerable in one message) | 4 | memory-ownership rule, missing `ChangeTopic::ProjectDeleted`, `register_project` schema, exact tool-count test |
| of which environment hazards fixable in code | 2 | zsh here-doc EPERM `r9a3ea095` (F1); in-sandbox test hang `r72eb1bb0` (F2) |
| Blocked Runs resolved `fail` and re-dispatched cold | 5 of 5 | `:1368`, `:1458`; none continued in place (F3) |
| Ticket budget extensions caused by blocks | 2 | `t3cfea7fb` 6→8 (`:1368`); `t45b417fe` 6→8, 7/8 used (`:1458`) |
| Runs ending `needs_review` "incomplete" over host-only checks | 2 | `r1c899001`, `r8c6c3309` (`:1229`) |
| Mid-job authorization stops (test conflicts, scope) | 3 | B1 × 2, B3 × 1 (`:1226-1228`) |
| Merge-reviewer code commits after Worker delivery | 5 | `6d7f627` (`:1281`), `e623c42` (`:1293`), `dd80e01` (`:1384`), `8f480e7` (`:1429`), `1ee14dc` (`:1492`) |
| of which Windows-only | 4 | `6d7f627`, `dd80e01`, `8f480e7`, `1ee14dc` |
| User intervention on a stuck Run | 1 (2 hangs) | `r72eb1bb0`, user took the work as is (`:1280`, follow-up `:1320`) |
| Quota / vendor-window handovers | 3 | Claude quota out (`:1302`), dsh window ended 2026-12-09 01:20 UTC (`:1310`), lead agy quota (`:1496`) |
| Deltas merged without re-review | 2 | `2bc6e34..41021e5` (`:1146`), `4fcaf98` (`:1251`) |
| Heterogeneous review catching a real auth bug | 1 | `rbcc14cf7`: paired-device loopback token got 200 instead of 403 (`:1360`) |
| UI jobs paying an extra fix or CI round (no `node_modules`) | every UI job | `:1134`, `:1148-1153`, `:1171`, `:1254` |

  - **Rework rate**: 7 of 23 Worker dispatches (30%) produced nothing usable and 2 more delivered "incomplete"; 4 of the 7 were questions answerable in one message (F3), 2 were environment hazards fixable in code (F1, F2), 1 made no commit.
  - **LOC re-baseline** (brace-matched `#[cfg(test)] mod … { … }` bodies; "standalone" = `tests/` directories and external `mod tests;` files):

| Area | Prod (recount) | Inline test (recount) | Standalone test | Prod (fact pack) | Prod delta |
|---|---:|---:|---:|---:|---:|
| `bins/polyclaved` | 12,032 | 2,757 | 16,889 | 4,200 | +7,832 |
| `crates/polyclave-hub` | 15,615 | 8,912 | 9,020 | 8,065 | +7,550 |
| `crates/polyclave-core` | 5,731 | 2,076 | 3,487 | 2,837 | +2,894 |
| `crates/polyclave-store` | 6,933 | 1,448 | 3,480 | 4,332 | +2,601 |
| `crates/polyclave-adapters` | 5,033 | 372 | 6,791 | 5,033 | 0 |
| `crates/polyclave-os` | 3,323 | 1,286 | 323 | 3,322 | +1 |
| `crates/polyclave-proto` | 1,044 | 297 | 0 | 1,044 | 0 |
| `apps/src-tauri` | 549 | 45 | 0 | 549 | 0 |
| `crates/polyclave-mesh` | 391 | 244 | 0 | 391 | 0 |
| `tests` (fixtures) | 0 | 0 | 241 | 0 | 0 |
| **Total** | **50,651** | **17,437** | **40,231** | **29,773** | **+20,878** |

  - Largest per-file distortions (prod recount vs fact pack): `crates/polyclave-hub/src/pr_gate.rs` 6,100 vs 1,028; `bins/polyclaved/src/hub_api.rs` 4,147 vs 66; `bins/polyclaved/src/hub_api/http.rs` 2,207 vs 19; `crates/polyclave-hub/src/branch_cleanup.rs` 1,969 vs 127; `crates/polyclave-store/src/stage2.rs` 2,336 vs 332; `crates/polyclave-core/src/runs.rs` 1,755 vs 217.
  - **Complexity budget of the modules this slice proposes to replace or cut** (`fn` counts are whole-file, including inline tests):

| Module | Prod LOC | fn (pub) | Tests | Real-device verified | Proposal |
|---|---:|---:|---|---|---|
| `bins/polyclaved/src/lead_http.rs` (HTTP client part `:229-695`) | 667 (467) | 26 (10) | 28 inline + `lead_mcp_tests.rs:301-333` | macOS loopback only | F12 Replace |
| `crates/polyclave-adapters/src/acp.rs` (heuristics `:800-1038`) | 1,582 (239) | 55 (17) | fixtures; one derived fixture shipped (`HANDOFF.md:1293`) | agy 1.5.25/1.5.26 smoke | F9 shrink after corpus |
| `crates/polyclave-mesh/src/lib.rs` + `crates/polyclave-store/src/{mesh_limits,remote_dispatch}.rs` + routes | ≈ 1,150 | 36 (23) | 244 inline | never across two machines (`README.md:231`) | F13 Cut |
| `crates/polyclave-hub/src/council.rs` + routes | ≈ 680 | 18 (2) | 380 inline | n/a | F13 Cut |
| `crates/polyclave-hub/src/evolution.rs` + `/evolution`, `/skills` routes | ≈ 575 | 15 (7) | 244 inline | n/a | F13 Cut |
| `consult` tool + `consult_read_only` | ≈ 25 | 1 | stub assertions | live stub output (F4) | F4 Cut |

## Findings

### F1 [P1] [test-evidenced] [novel] zsh here-docs and here-strings fail in Worker sandboxes because `TMPPREFIX` is never redirected
- **Location**: `crates/polyclave-adapters/src/lib.rs:974-990` (`apply_temp_dir_env`; reached via `apply_staging_temp_env` from `claude.rs:862`, and directly from `agy.rs:53` and `dsh.rs:204`); inline copy in `crates/polyclave-adapters/src/codex.rs:93-105` (`codex_worker`)
- **Problem / Drift / Redundancy**:
  - zsh creates here-document and here-string temp files from `$TMPPREFIX` (default `/tmp/zsh`); it ignores `TMPDIR`. Both helpers set only `TMPDIR`, `TMP`, `TEMP` (plus `CLAUDE_CODE_TMPDIR` for Claude). Claude Worker write roots are the worktree, `<staging>/polyclave-tmp` and `/private/tmp/claude-<uid>` (`claude.rs:712-728`); Codex excludes both `/tmp` and `$TMPDIR` (`codex.rs:49-50`) and adds `<staging>/polyclave-tmp` as its only extra writable root (`PLAN-ISSUES.md:662`).
  - Evidence from this Run (Claude Worker, login shell zsh, `TMPPREFIX` empty): `zsh -c 'cat <<<ok'` → `zsh:1: can't create temp file for here document: operation not permitted`; `TMPPREFIX="${TMPDIR%/}/zsh" zsh -c 'cat <<<ok'` → `ok`. The harness's own shell tool failed the same way on an ordinary here-doc, and this Run had to fall back to `python3 -I -c` one-liners.
  - Recorded cost: `r9a3ea095` blocked on "sandbox heredoc `/tmp` EPERM", was resolved `fail`, and contributed to extending Ticket `t45b417fe` (`HANDOFF.md:1458`). The 2026-11-30 fix (`PLAN-ISSUES.md:660-664`) assumed here-docs follow `TMPDIR` — true for bash, false for zsh — and its follow-up "share one temp-dir helper between the Codex and Claude adapters" is still open: `codex.rs:93-105` repeats `private_dir` (`lib.rs:238-246`) and the env loop of `lib.rs:974-990` line for line. The same class (zsh touching `/tmp` outside the write roots) already bit once with Claude's cwd file (`docs/handoff/phase1-batch7-2026-11-25_12-02.md:2060`). No document mentions `TMPPREFIX`.
  - Why P1: an autonomy-pipeline break with a workaround (§7.1). Here-docs are how agents write multi-line commit messages, scripts and patch bodies; each failure costs tool calls or, as in `r9a3ea095`, a whole Run.
- **Action & Blast Radius**: In `apply_temp_dir_env`, also drop any inherited `TMPPREFIX` and push `TMPPREFIX=<temp>/zsh` (a prefix, not a directory: zsh appends a random suffix, so the files land directly inside the private temp dir). Replace `codex.rs:93-105` with `apply_temp_dir_env(&temp, &mut env, &[])`, closing the PLAN-ISSUES follow-up. Add one unit test asserting every vendor's command env carries `TMPPREFIX` under its temp dir, and add `zsh -c 'cat <<<ok'` to the existing macOS Seatbelt probes. Delta ≈ +4 / −11 prod, +15 test. No new write root (invariant 3 intact). The agy/dsh/Codex halves depend on which shell each CLI's command tool uses (`needs-host-verification`); the 2026-12-09 handover lists codex as the Worker vendor (`HANDOFF.md:1310`), so `r9a3ea095` was plausibly a Codex occurrence.
- **Host Verification Command**: for each vendor, dispatch a throw-away review-only Run with the prompt "run `zsh -c 'cat <<<ok'` and `bash -c 'cat <<<ok'` and report both outputs"; before the fix zsh fails and bash prints `ok`; after the fix both print `ok`.

### F2 [P1] [static-inference] [known] Worker turns have no inactivity stop, and neither the lead nor the Hub can cancel a Run
- **Location**: `crates/polyclave-core/src/runs.rs:1249-1261` (`RunManager::ensure_cancel_allowed`, zero callers); `bins/polyclaved/src/lead_mcp_tools.rs:31-303` and `bins/polyclaved/src/hub_api/tools.rs:822` (no cancel tool); `crates/polyclave-hub/src/cli_provider.rs:742-749,1000-1008` (Hub-only watchdog)
- **Problem / Drift / Redundancy**:
  - The spec-41 activity watchdog (`design.md:214-221`: probe after 10 quiet minutes, stop after 15 minutes without activity, "Send a message to continue") exists only for Hub provider turns (`cli_provider.rs:742-746`). `git grep` for quiet/inactivity/watchdog over `crates/polyclave-core/src` and `crates/polyclave-adapters/src` finds nothing; the timeouts in `runner.rs` are shutdown and drain waits (`:290-301`, `:747-769`). Per-command shell timeouts differ by vendor CLI (`needs-online-verification`), and the dsh Worker in `r72eb1bb0` evidently had none.
  - Spec decision 45 (`design.md:235-238`) requires lead tools that change a running Run — explicitly including cancel — to serialize or refuse safely. The guard implementing that (`runs.rs:1249-1261`) is never called; the only cancel is HTTP `cancel` (`routes.rs:407-417`), deliberately never refused for the person (`:408-410`). None of the 20 lead tools or 20 Hub tools cancels.
  - Even reused verbatim, the Hub watchdog would not have caught the recorded hang: `probe_is_working` treats any live child as work (`has_child = self.probe.children() > 0`, `cli_provider.rs:1005-1008`), and a hung test binary is a live child at 0% CPU.
  - Recorded cost: `r72eb1bb0` hung twice for 20+ minutes at 0% CPU in `released_worker_cancels_without_correction_and_removes_only_turn_files`, and the user took the partial work (`HANDOFF.md:1280`); the handover had to teach `curl` cancel/resolve (`:1327`); the lesson "the lead cannot cancel Runs" (`:1338`) and the "treat this test as host-only" follow-up (`:1320`) exist only as prose.
- **Action & Blast Radius**:
  - (a) Worker inactivity stop: reuse `polyclave_os::scope_children`/`tree_cpu_time` (`cli_provider.rs:833-874`) and the spec-41 thresholds, but for Workers count only new output events, MCP calls or process-tree CPU growth as activity — not the mere existence of a child. On expiry kill the turn's process group and end the turn `interrupted` with spec 41's message, never `done`; the Run lands in `needs_review`, where F3 applies. Move `TurnBudgets` (`cli_provider.rs:749`) and the probe into `polyclave-core` so Hub and Worker share one implementation (and decide separately whether the Hub should also stop counting idle children). ≈ +120 prod (mostly moved), +80 test.
  - (b) Add a lead `cancel_run(run_id)` (and the Hub equivalent) that calls `ensure_cancel_allowed`, then the same `runner.cancel` + `wait_for_cancelled_staging` as `routes.rs:412-413`. ≈ +40 prod, +40 test. Cancelling is recoverable (the Run can be retried into a new Attempt, `routes.rs:418`), so it is safe to automate; if the user prefers human-only cancel, delete `ensure_cancel_allowed` (−13 prod) and amend spec 45 instead. Either way the drift disappears.
  - (c) Until (a) lands, list `released_worker_cancels_without_correction_and_removes_only_turn_files` as host-only in the Worker instructions.

### F3 [P2] [static-inference] [novel] A blocked Run can be continued in place, but only the UI can do it
- **Location**: `crates/polyclave-core/src/runs.rs:851-900` (`begin`, `TurnMode::WorkerChat`), `:1430-1436` (blocked → `needs_review`); `bins/polyclaved/src/routes.rs:387-406` (`chat`)
- **Problem / Drift / Redundancy**: `report_blocked` records the reason (`mcp.rs:341-371`) and the Run settles `needs_review` with `detail = "worker blocked: …"` (`runs.rs:1430-1436`). For `needs_review`, `begin` accepts a WorkerChat turn on the *same* Attempt and worktree unless the previous Attempt was cancelled or superseded (`runs.rs:851-863`, `:868-900`); host-staging vendors also need the commit-stage dir that Attempt preparation creates (`runs.rs:871-878`, `crates/polyclave-core/src/worktree.rs:366`). So the remedy for a decision block is one more turn carrying the answer, with the Worker's vendor session resumed (`claude.rs:793` notes that resume reuses the prompt cache). That is also what spec decisions 33/34 design: the host returns the final answer to the Worker as an instruction, at most 3 rounds per question before escalating (`design.md:162-171`). Only HTTP `chat` reaches it today; the lead and Hub cannot, and the current habit — resolving `fail` first — forecloses it (`routes.rs:393-395` refuses `failed`). Result in 8.2–8.4c: 5 of 5 blocked Runs failed and re-dispatched cold, 2 Ticket extensions, 4 of them pure decision questions (Frequency claims).
- **Action & Blast Radius**: add lead tool `continue_run(run_id, text)` and the Hub equivalent under the Ticket's scope, calling exactly what `routes.rs:391-401` does (`check_local_worker_scope` + `runner.schedule(id, WorkerChat, text)`), serialized per spec 45 and capped at 3 continuations per blocked question per spec 34. ≈ +50 prod, +40 test. It removes the resolve-`fail` → `extend_ticket` → `dispatch_run`-with-the-answer ritual, stops decision blocks from spending Ticket budget, and is the delivery half of the spec-33/34 manager loop (the manager stage can slot in front later). R1 is unchanged: `done` still needs a verified `result_sha` from that Attempt. Per-vendor behaviour of a blocked turn without any commit needs a host check.
- **Host Verification Command**: on a scratch repository, dispatch a Run whose prompt forces `report_blocked`; then `curl -s -X POST -H "Authorization: Bearer <owner-token>" -H 'Content-Type: application/json' -d '{"text":"<answer>"}' http://127.0.0.1:<daemon-port>/api/runs/<run-id>/worker-chat` and confirm that the same Attempt branch receives the commit and the Run reaches `done`.

### F4 [P2] [test-evidenced] [novel] `consult` is a stub advertised to every Worker as an advisor
- **Location**: `crates/polyclave-core/src/runs.rs:1552-1559` (`consult_read_only`); tool definition `crates/polyclave-adapters/src/mcp.rs:766-770`; handler `:387-395`
- **Problem / Drift / Redundancy**: The tool description is "Ask a depth-one read-only advisor", but the implementation ignores `_question` and returns a fixed host string. Live call from this Run returned: "Run r916ea348 uses base ac80b89… and Attempt 1." (full 40-hex base SHA abbreviated here). A Worker that trusts the description spends a call and may plan around an answer that never comes. The designed route for Worker questions (spec decisions 33/34, `design.md:162-171`: two-stage manager answer relayed by the host) does not exist yet, and vendor-native subagents already cover "ask a read-only helper" inside one Worker (current vendor features: `needs-online-verification`).
- **Action & Blast Radius**: drop the `consult` entry from `definitions` (`mcp.rs:766-770`), its handler arm (`:387-395`) and `consult_read_only` until the manager path exists; keep the consult turn-mode plumbing (`mcp.rs:129,133`) only if Batch 9 needs it. ≈ −25 prod and the stub-asserting tests. No invariant touched.

### F5 [P2] [static-inference] [known] The review contract is validated only after the Run ends
- **Location**: `crates/polyclave-adapters/src/mcp.rs:224-236` (`submit_result`, review-only branch); `crates/polyclave-hub/src/repo_tools.rs:255-271` (`valid_review`); `crates/polyclave-hub/src/pr_gate.rs:32-33,164`
- **Problem / Drift / Redundancy**: For review-only Runs, `submit_result` rejects only a SHA or an empty report. Required headings and a parseable verdict line are computed later, when someone reads the Run, so a malformed review is a wasted Run that looks complete: `rd0114b4d` (agenda `:31`); the audit plan needs coordinator-side manual validation (plan §2.2.2). The research already named the cure: T3 rejects a missing structured result in-turn and asks for a correction up to twice (`t3-probe-results.md:85`); zeroshot forces reviewer conclusions through Claude `--json-schema` / Codex `--output-schema` (`prior-art-and-direction.md:38`).
- **Action & Blast Radius**: move `REVIEW_REQUIRED_HEADINGS` and `missing_review_sections` from `pr_gate.rs` into `crates/polyclave-store/src/attempts.rs`, next to `parse_verdict_line` (`:77`) and `parse_review_report_verdict` (`:125`) — `polyclave-adapters` already depends on `polyclave-store`, not on `polyclave-hub`. In `submit_result`, return `isError` naming the missing sections or "no verdict line"; after 2 rejections in one turn (mirroring `MAX_REVISE_ROUNDS = 2`, `pr_gate.rs:30`) accept the report and let `valid_review=false` stand. ≈ +25 prod net (mostly moved), +30 test. Deletes plan §2.2.2's manual check and most of agenda item 10a. Later option: a typed `verdict` enum argument instead of text parsing.

### F6 [P2] [test-evidenced] [novel] S0 fact pack mis-splits production code, mislabels the tool inventory and omits intervention statistics
- **Location**: `docs/superpowers/audits/batch8-9/fact-pack.md:14,17-28` (LOC), `:112` (tool count), `:182-190` (§8)
- **Problem / Drift / Redundancy**: (1) Prod and inline-test totals are off by ≈ 20,878 lines (Frequency claims table). The pattern — `pr_gate.rs` listed with exactly 1,028 prod lines while its first `#[cfg(test)]` sits at `:1029` — is consistent with counting everything after the first `#[cfg(test)]` attribute as test, although `pr_gate.rs` keeps its tests in an external `mod tests;` at `:6099`. (2) "Agent MCP (`hub_api/tools.rs`, 0 tools)": that file defines 20 Hub tools; the Worker MCP surface (up to 8 tools) is in `crates/polyclave-adapters/src/mcp.rs`. (3) §8 lists headings only, although plan `:163` promised intervention statistics. Every slice reads this file, and plan `:165` caps slices at 13k prod lines: re-counted, Slice 5a's scope (core + store + proto) is ≈ 13.7k prod lines, and Slice 4's `bins/polyclaved` alone is ≈ 12.0k vs 4.2k listed.
- **Action & Blast Radius**: the coordinator fixes the generator (count brace-matched `mod` bodies; treat external `mod tests;` files as standalone), re-issues the table and tool inventory, and weighs slice findings against "not read" coverage. No code change.

### F7 [P2] [needs-host-verification] [novel] Windows failures are fixed point by point; the same classes recur and nothing prevents reintroduction
- **Location**: `crates/polyclave-store/src/stage2.rs:1451`, `:1491`, `:2326-2335` (raw `std::fs::canonicalize` and a hand-written `\\?\` strip); `bins/polyclaved/src/daemon.rs:114-124` (`start_on_demand`); no `clippy.toml` in the repository
- **Problem / Drift / Redundancy**: 4 of the 5 merge-reviewer code commits in 8.2–8.4c are Windows-only point fixes in recurring classes: verbatim-prefix paths from `std::fs::canonicalize` (`dd80e01`, `HANDOFF.md:1384`); `ERROR_SHARING_VIOLATION` (`os error 32`) from re-creating a file another process holds open (`8f480e7`, `:1429`; `1ee14dc`, `:1492`); copy-versus-link credential semantics (`6d7f627`, `:1281`). The fact pack reports `b33f4cd` Windows CI red again at `concurrent_mcp_leads_share_one_daemon` with `os error 32` (`fact-pack.md:9`), so a third open path remains unidentified (the cited `daemon.rs:114` is only the error-formatting closure). `polyclave_os::canonical_real_path` is the agreed helper (comment at `crates/polyclave-core/src/runs.rs:256`), yet `stage2.rs` still calls `std::fs::canonicalize` three times — whether the `:1451`/`:1491` setting lookups miss on Windows is Slice 5a scope. The underlying `os error 32` recurrence is a P1-class cross-platform failure owned by Slices 4/5b; this finding is the prevention mechanism.
- **Action & Blast Radius**: add `clippy.toml` with `disallowed-methods` for `std::fs::canonicalize` and `std::path::Path::canonicalize` (reason: "use polyclave_os::canonical_real_path"; tests that need the raw call opt out with `#[allow]`); the host gate and CI already run clippy with `-D warnings` (`pr_gate.rs:703-800`), so a reintroduction fails on macOS too (≈ 6 config lines). Route the three `stage2.rs` calls through `canonical_real_path` (≈ −10 prod; drops the manual prefix strip). Add one `polyclave_os` "ensure private file exists, never truncate" primitive (create-new, tolerate `AlreadyExists`) and replace the three hand-written copies of the `8f480e7`/`1ee14dc` pattern (`daemon.rs:118-124`, `bins/polyclaved/src/main.rs:304`, `bins/polyclaved/src/service.rs:62`) (≈ −15 prod). Windows support stays (user decision, spec decision 1, `design.md:42`); this borrows the lesson instead of cutting the platform.
- **Host Verification Command**: on `windows-latest`, run `cargo test -p polyclaved --test cli_daemon_lifecycle concurrent_mcp_leads_share_one_daemon` 20 times in a loop, and run `cargo test -p polyclave-store` with the checkout placed under a directory junction.

### F8 [P2] [static-inference] [known] Lead-written resolve notes become host-verified memory
- **Location**: `crates/polyclave-core/src/runs.rs:1342` → `crates/polyclave-store/src/memory.rs:84-93`; served by `crates/polyclave-adapters/src/mcp.rs:447` (`memory_brief`) and `crates/polyclave-store/src/memory.rs:122-152`
- **Problem / Drift / Redundancy**: Every resolve stores its free-text note as a receipt with `status='verified'`, `created_by='host'`; `memory_brief` returns up to 12 items within 6,000 bytes to every later Worker in the repository, unscoped by Run or Ticket. The note is written by the lead or a person, not verified by the host, so this blurs the `source='host'` boundary (invariant 5) and spends the brief budget on per-Run trivia; the audit plan had to impose content-free resolve notes to keep slices blind (plan `:41`).
- **Action & Blast Radius**: store resolve notes as Run metadata (or as `candidate` memory that needs promotion) and exclude receipts from `memory_brief` unless the reader works under the same Ticket. ≈ ±10 prod, +10 test. Removes the plan §1.4.5 workaround.

### F9 [P2] [static-inference] [novel] No vendor CLI version probe; protocol drift handled by phrase heuristics
- **Location**: `crates/polyclave-adapters/src/acp.rs:800-1038` (`is_missing_session_rpc_error`: 18 phrases × 8 wrapper shapes); no CLI version captured per Attempt
- **Problem / Drift / Redundancy**: The research recommended probing each CLI's version before launch (`prior-art-and-direction.md:39`, from zeroshot and AionUi). Polyclave records model and effort but not the CLI version behind a transcript, so an upgrade surfaces as an unexplained failure. In 8.2, agy 1.5.26 changed the MCP permission payload; a derived (not captured) fixture shipped and the lead stayed denied until a one-off host capture (`HANDOFF.md:1293`, lesson `:1336`). The standing rule "re-run the agy smoke check after each major agy upgrade" (`PLAN-ISSUES.md:1351`) depends on someone noticing the upgrade. Meanwhile ≈ 240 lines guess "missing session" from English error phrases.
- **Action & Blast Radius**: run `<cli> --version` at daemon start and whenever the resolved binary's mtime changes; store the version on each Attempt, show it in `get_run`, and warn when it differs from the newest captured corpus. Keep a host-captured payload corpus per vendor and version under the adapter test fixtures, produced by an explicit host-only capture command, and match captured error codes instead of phrases (≈ +60 prod for the probe; ≈ −150 prod in `acp.rs` once the corpus covers each wrapper).

### F10 [P2] [static-inference] [novel] Agenda #22 resident review sessions conflict with blind multi-slice review
- **Location**: `docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md:70` (item 22); `crates/polyclave-core/src/runner.rs:1135-1155` (`worker_instructions`)
- **Problem / Drift / Redundancy**: Item 22 proposes routing reviews and multi-slice audits to persistent per-vendor manager sessions to keep the prompt cache. A resident session accumulates earlier slices' findings, which breaks the frozen-prompt, no-carry-over rule (plan `:41`) and dilutes the independence that heterogeneous review relies on (spec decision 36, `design.md:174-176`). Separately, `worker_instructions` puts the variable `Run:` and `Attempt branch:` lines (and the per-worktree port range) before the frozen prompt, so two Runs with identical prompts diverge at the first line of the user message.
- **Action & Blast Radius**: (1) In `worker_instructions`, emit the fixed delivery text and the prompt first and the Run id, branch and ports last (≈ 3 lines). The expected gain is modest — this slice's ≈ 209 KB of shared input is read through tools, not the prompt — and the cache-hit effect is `needs-host-verification`. (2) For audits, prefer forking one frozen shared-context checkpoint per slice (a session that has read only the plan and fact pack, then resume-with-fork per slice; vendor fork flags `needs-online-verification`) over a resident session: every slice starts from the same read-only context and cannot see its siblings. (3) Keep #22 for advisory Hub consultations, where carry-over is the point.

### F11 [P2] [static-inference] [novel] Batch 9 plan lists a file that does not exist
- **Location**: `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:95`
- **Problem / Drift / Redundancy**: The task's file list says "Modify … `crates/polyclave-hub/src/tools.rs`"; that file does not exist — the Hub tool list is `bins/polyclaved/src/hub_api/tools.rs:822`. A Ticket whose `allowed_paths` is copied from this list would stop on scope, the B3 pattern (`HANDOFF.md:1228`); allowed paths are already typed by hand (`PLAN-ISSUES.md:1086`).
- **Action & Blast Radius**: fix the path before Batch 9 Tickets are cut, and reject `allowed_paths` entries that match no tracked path when a Ticket is created (one check in `create_ticket`, ≈ +15 prod).

### F12 [Cut] [static-inference] [novel] Replace the hand-rolled lead HTTP client with `reqwest::blocking`
- **Location**: `bins/polyclaved/src/lead_http.rs:229-695` (`DeadlineStream` `:229-332`, `http_json_call` `:346-395`, `read_http_response_for_path` `:401`, header/status/line/chunked parsing `:524-695`)
- **Problem / Drift / Redundancy**: 467 lines implement request writing, status and header parsing, bounded line reads, chunked decoding and per-socket deadlines because `mcp-lead` is synchronous. Yet `polyclaved` already links reqwest 0.12 through `polyclave-hub` (`crates/polyclave-hub/Cargo.toml:16`) and `polyclave-mesh` (`crates/polyclave-mesh/Cargo.toml:10`), the `blocking` feature is already compiled in the workspace for src-tauri (`apps/polyclave-app/src-tauri/Cargo.toml:18`), and the binary already depends on tokio (`bins/polyclaved/Cargo.toml:22`). Hand-written HTTP parsing in a bearer-carrying client is where subtle bugs hide (chunk-size overflow, header edge cases), and it carries its own parser tests (`lead_mcp_tests.rs:301-333`).
- **Action & Blast Radius**: `reqwest::blocking::Client` with an explicit timeout, `no_proxy()`, redirects disabled and HTTP/1 only; keep `parse_loopback_port` (`lead_mcp.rs:191`) and the bearer header unchanged. Long polls (`wait_runs`) run in ≤ 5–10 s slices that check the cancel flag between slices. Estimated net ≈ −365 prod and ≈ −33 test, clearing the ≥ 300 bar. Costs: the blocking client owns a background runtime thread; compile impact is small because the crate is already built. Upstream maintenance status: `needs-online-verification`. Timing: after Batch 9 — the Lead MCP is an auth surface and this is churn, not a fix.

### F13 [Cut] [static-inference] [known] Execute the research cut list: Mesh, Council, Evolution/`/skills`, `ReviewMode` 4→2
- **Location**: `crates/polyclave-mesh/src/lib.rs` (391 prod), `crates/polyclave-store/src/{mesh_limits,remote_dispatch}.rs` (128 + 241), `bins/polyclaved/src/hub_api/http.rs:1709-1781,2016-2247`, `bins/polyclaved/src/hub_api.rs:1234-1250,1525-1585`; `crates/polyclave-hub/src/council.rs` (563) + `hub_api/http.rs:1233-1350`; `crates/polyclave-hub/src/evolution.rs` (416) + `hub_api/http.rs:1857-2015` (including `/skills` at `:224-227`, `:1893`); `crates/polyclave-proto/src/dto.rs:44-49` (`ReviewMode`)
- **Problem / Drift / Redundancy**: The 2026-11-29 review's cut list (`deepseek.md:181-189`: Mesh crate and routes; all of `evolution.rs` including the 128-dim hashed "vector" and the `/evolution`, `/skills` routes; Council folded into the PR gate as a reviewer-selection strategy; `ReviewMode` 4→2 as `Off` + `Heterogeneous`) was never executed, and spec decision 29 (`design.md:149`) already removed Council's distinguishing anonymous presentation. Mesh keeps an inbound auth surface that has never run across two machines (`README.md:231`, `deepseek.md:129`). Counted prod: Mesh ≈ 1.15k (crate 391, store 369, `http.rs` ≈ 305, `hub_api.rs` ≈ 77), Council ≈ 680 (563 + ≈ 118 routes), Evolution/community/skills ≈ 575 (416 + ≈ 159 routes) — ≈ 2.4k in total, plus `ReviewMode` referenced ≈ 23 times in 10 prod files. The filesystem skills view already exists (isolated-home skills sync, `crates/polyclave-adapters/src/lib.rs:373-396,755`), so the DB-backed `/skills` store with rollback duplicates it.
- **Action & Blast Radius**: after Slices 3/4 confirm reachability, delete the Mesh crate, its store modules (with a migration dropping their tables) and routes; delete the Council module and routes (PR-gate reviewer selection covers the need); delete the Evolution/community/`/skills` endpoints; collapse `ReviewMode` to `{Off, Heterogeneous}`. Net ≈ −2.4k prod plus ≈ 870 inline test lines in these modules. Shrinks the invariant-4 surface list and weakens nothing. Requires the user's go (Anti-Wishlist #1).

## External Benchmarks (8a)

### 8a.1 Delta vs prior research

**Absorbed well (keep; do not re-litigate):**

| Lesson | Source (in-repo doc) | Polyclave mechanism today |
|---|---|---|
| Drive each CLI directly with structured streams and native resume | `prior-art-and-direction.md:36` | Claude `stream-json` + `--resume`/`--session-id` (`claude.rs:765-778`); Codex `exec --json` / `exec resume` (`codex.rs:40-44`); agy over ACP `session/load` (`acp.rs:1430`) |
| Verify the delivered SHA, not the agent's claim | `prior-art-and-direction.md:37` (zeroshot); `orca-comparison.md:18` (Orca does not) | R1: receipt SHA equals mirror tip, base ancestry, `Run-Id` trailers (spec decision 1, `design.md:16`); `expectedHeadOid`; unknown never becomes `done` (`classify.rs:35`, `deepseek.md:117`) |
| Per-turn token, idempotent settlement, capped retries | `orca-comparison.md:51-56` | per-turn MCP bearer and idempotent settlement (spec decision 3, `design.md:18`); `max_attempts` (`runs.rs:1330`); `MAX_TICKET_RUNS = 20` (`crates/polyclave-store/src/lib.rs:38`) |
| Supervisor that dies with the host; pid reuse checked by start time; "unknown" never auto-retries | `orca-comparison.md:20,35` | `polyclave-os` `boot_epoch`/`process_identity` (`crates/polyclave-os/src/unix.rs:1161,1194`), Windows Job Objects |
| One-time pairing ticket → long-lived credential; host-side revoke; no content in push | `orca-comparison.md:61` | device pairing; metadata-only ntfy/UnifiedPush (`crates/polyclave-hub/src/notify.rs:1`) |
| Isolated vendor homes, per-launch MCP config, no mirroring of the user's agent config | credential doc §4 (`agent-credential-and-isolation-comparison.md:197-220`); `orca-comparison.md:65` | `CLAUDE_CONFIG_DIR` (`claude.rs:865`), `CODEX_HOME` (`codex.rs:107`), `GEMINI_HOME` (`acp.rs:1306`); `--strict-mcp-config` (`claude.rs:765-778`); skills-only sharing (`lib.rs:373-396`) |
| Deny reads of other credentials inside the sandbox | credential doc §4 | `ALWAYS_DENIED_HOME_SUBPATHS` (`claude.rs:48-74`) |
| A reviewer that cannot write (T3 "plan mode" is not read-only) | `t3-probe-results.md:97` | `review_only` Runs reject SHAs (`mcp.rs:224-230`); Hub provider read-only sandbox with shell disabled (`cli_provider.rs:66-90`) |
| Provenance on created objects | `t3-probe-results.md:98` (`createdBy`/`creationSource`) | `created_by` on memory (`memory.rs:84-93`); host vs worker test sources (`dto.rs:378-400`) |
| Fake-done scenarios as regression tests | `deepseek.md:215-222` | `crates/polyclave-core/tests/recovery.rs:110,344,477`, `crates/polyclave-core/tests/git.rs:140,266,294` |
| Heterogeneous review pays for itself | `deepseek.md:77-88` | caught a paired-device loopback token getting 200 instead of 403 in 8.3 (`HANDOFF.md:1360`) |
| LICENSE, packaging, quick start | `deepseek.md:203-205` | MIT `LICENSE`; 8.4c `polyclaved setup`, `package-cli.sh`, Homebrew, `docs/CLI-QUICK-START.md` (`HANDOFF.md:1489-1492`) |

**High-value gaps still unabsorbed (each cost Runs in 8.2–8.4c):**

| Gap | Source | Cost evidence | Lands in |
|---|---|---|---|
| In-turn structured result contract (reject, correct ≤ 2 times) | `t3-probe-results.md:85`; `prior-art-and-direction.md:38` | `rd0114b4d`; plan §2.2.2 manual validation | F5, Wishlist #2 |
| CLI version probe | `prior-art-and-direction.md:39` | agy 1.5.26 derived fixture (`HANDOFF.md:1293`) | F9, Wishlist #5 |
| Worktree setup hook (dependencies ready before the Worker starts) | Paseo `.worktreeinclude` / `paseo.json` setup (`deepseek.md:103`) | "a fix or CI round in every UI job" (`HANDOFF.md:1254`); 2 `incomplete` Runs (`:1229`) | Wishlist #3 |
| Durable ask → answer → continue | T3 `ask` survives a restart (`t3-probe-results.md:87`); spec decisions 33/34 | 5 blocked Runs re-dispatched cold, 2 Ticket extensions | F3, Wishlist #1 |
| Activity-based liveness for every agent process | Paseo/herdr completion signals (`deepseek.md:111`); spec 41 covers the Hub only | `r72eb1bb0` 2 × 20+ min | F2 |
| Execute the cut list | `deepseek.md:181-189` | ≈ 2.4k prod and the Mesh inbound surface still shipped | F13 |

**Better or simpler today (offline judgement; vendor specifics `needs-online-verification`):**
- One host-enforced verdict contract beats heading/regex parsing after the fact; Polyclave already owns the submission channel (`submit_result`), so it needs no per-vendor `--json-schema`/`--output-schema` support at all — simpler than zeroshot's per-vendor flags.
- A recorded CLI version plus a captured protocol corpus beats phrase heuristics (F9).
- Forking one frozen read-only checkpoint per slice beats resident sessions for blind review (F10).
- Codex's native `workspace-write` sandbox is already used (`lib.rs:41-89`); if Claude/agy/dsh gain an equivalent with configurable read-denies, the Seatbelt profile could shrink to a verifier — revisit only with captured evidence.

### 8a.2 Crate / dependency replacement (hard threshold: net deletion ≥ 300 LOC)

| Hand-rolled subsystem | Prod size | Candidate crate (lock status) | Est. net deletion | Verdict |
|---|---:|---|---:|---|
| Lead HTTP/1.1 client, `bins/polyclaved/src/lead_http.rs:229-695` | 467 | `reqwest` 0.12 `blocking` (in lock; already linked into `polyclaved`) | ≈ −365 prod, −33 test | **Replace** (F12); maintenance `needs-online-verification` |
| ACP bridge, `crates/polyclave-adapters/src/acp.rs` | 1,582 | `agent-client-protocol` (absent) | < 300: permission policy (`:43-76`), stream redactor (`:749`), session recovery and vendor quirks stay | **Reject** (below the bar; F9 shrinks it instead) |
| MCP servers, `crates/polyclave-adapters/src/mcp.rs` + `bins/polyclaved/src/lead_mcp.rs` | 826 + 610 | `rmcp` (absent) | < 300: tool schemas, per-turn token checks and scope logic stay | **Reject** |
| Process enumeration and identity, `crates/polyclave-os/src/unix.rs:568-1027,1161,1194` (+ Windows Job Objects) | ≈ 460 + Windows | `sysinfo`, `process-wrap` / `command-group` (absent) | maybe ≈ 300, unproven | **Reject**: start-time identity and `guard_parent` (`unix.rs:490`) are supervisor-safety code next to invariant 3; crate semantics `needs-online-verification` |
| TOML config writer, `bins/polyclaved/src/setup.rs:89-157` | ≈ 70 | `toml_edit` (in lock 0.19/0.20/0.25, transitive) | < 70 | **Reject** on threshold (adopt only if `setup` grows) |
| GitHub SCM, `crates/polyclave-hub/src/scm.rs` | 2,037 | `octocrab` (absent) | < 300: most of the file is gate/observer policy, not HTTP | **Reject** |
| Hashed-trigram "embedding", `crates/polyclave-store/src/stage4.rs:121-122` | ≈ 90 | none — FTS5 only | ≈ −90 | **Cut** with F13 (not a crate swap; `PRODUCT.md:37` already says it is not semantic) |
| SSE, DTO TypeScript bindings | — | axum SSE (`routes.rs:661-662`), generated `proto.ts` | — | already on crates |
| Two reqwest majors in the lock (0.12.28 and 0.13.5) | — | converge on one | build time only | Defer (track) |

### 8a.3 Vendor-CLI duplication

| Capability | Vendor-native (per the 5 docs and adapter code) | Polyclave today | Verdict |
|---|---|---|---|
| Isolation | Codex `workspace-write` with network off | delegated for Codex (`codex.rs:46-50`); host Seatbelt only where `requires_external_isolation` (`lib.rs:41-89`) | Keep — no duplication |
| Worktree | CLIs can create worktrees (`needs-online-verification`) | host-owned worktree, append-only mirror, per-Attempt staging (`worktree.rs:366`) | Keep — R1/R3 need host-owned refs (invariant 1) |
| Resume | Claude `--resume`, Codex `exec resume`, ACP `session/load` | uses them (`claude.rs:765-793`, `codex.rs:40-44`, `acp.rs:1430`) | Keep — no duplication |
| Review | vendor review commands (`needs-online-verification`) | PR gate: heterogeneous reviewers + host checks (`pr_gate.rs:703-809`) | Keep the gate; reject vendor review commands as the gate (same vendor, unverifiable output) |
| Subagents | in-CLI subagents (`needs-online-verification`) | `consult` stub (`runs.rs:1552`) | Cut the stub (F4) |
| Structured output | Claude `--json-schema`, Codex `--output-schema` (`prior-art-and-direction.md:38`); native schema on claude/codex/agy (`t3-probe-results.md:109-112`) | text headings + verdict regex | Borrow the contract, enforce it in `submit_result` (F5) |
| Memory | per-vendor instruction files | cross-vendor `memory_items` + FTS5 | Keep cross-vendor; stop auto-verifying notes (F8); drop the hashed vector (F13) |
| Compaction | CLI-native compaction continues (spec 40, `design.md:204`) | Batch 9 adds a 6-section `mode='compact'` turn (`2026-12-04-polyclave-v5-batch9.md:108`) | Keep it Hub-only; feed it a host-computed ledger (Wishlist #4) |
| Turn liveness | per-command shell timeouts, inconsistent across CLIs (`needs-online-verification`) | spec-41 watchdog for the Hub only | Own one turn-level, CPU-gated inactivity stop for all turns (F2) |
| Approvals | `approval_policy=never`, `bypassPermissions` | ACP permission policy (`acp.rs:43-76`) | Keep — the policy is the boundary |
| Usage / quota | `<cli> usage --json` | thin probe (`crates/polyclave-hub/src/usage.rs:188-221`) | Keep |

### 8a.4 Mechanism-level comparison

| # | Project + Mechanism X | vs Polyclave Z | Verdict | Polyclave files / LOC deleted |
|---|---|---|---|---|
| 1 | Paseo `--host`: the same daemon reachable from another machine (`deepseek.md:129`) | Mesh crate, store and routes | **Replace**: run a second `polyclaved` and treat it as an ordinary remote | ≈ 1.15k prod (`crates/polyclave-mesh/src/lib.rs` 391; `crates/polyclave-store/src/{mesh_limits,remote_dispatch}.rs` 369; `hub_api/http.rs:1709-1781,2016-2247`; `hub_api.rs:1234-1250,1525-1585`) |
| 2 | Paseo committee as a plain skill prompt (`deepseek.md:123`); review keeps PR gate, Council becomes a reviewer-selection strategy (`deepseek.md:185`) | Council module and routes | **Replace** with PR-gate reviewer selection | ≈ 680 prod (`council.rs` 563; `hub_api/http.rs:1233-1350`) |
| 3 | Paseo `.worktreeinclude` / `paseo.json` setup and teardown (`deepseek.md:103`) | none; Workers run without `node_modules` | **Borrow one idea**: a per-repo setup command run by the host once per Attempt from the base lockfile, outside the Worker sandbox | the "host runs tsc before CI" ritual (`HANDOFF.md:1171`); most of the `is_ci_only_host_check` carve-out (`pr_gate.rs:809`) |
| 4 | T3 schema correction × 2, then fail (`t3-probe-results.md:85`) | post-hoc `valid_review` | **Borrow one idea** (F5) | plan §2.2.2 manual validation; most of agenda 10a |
| 5 | T3 `ask` survives a restart and the answer resumes the run (`t3-probe-results.md:87`) | `report_blocked` → fail → re-dispatch | **Borrow one idea**: `continue_run` (F3) | the resolve/extend/re-dispatch ritual |
| 6 | T3 resume re-runs only the failed step (`t3-probe-results.md:86`) | Attempt n+1 from a clean base | **Explicitly reject**: step replay needs side-effect journaling; Polyclave's unit of retry is a whole verified Attempt, which is exactly what R1 checks | — |
| 7 | Orca long-lived `codex app-server` JSON-RPC (`orca-comparison.md:29`; phase-2 evaluation `:59`) | `codex exec --json` + `exec resume` | **Explicitly reject for Workers**: a long-lived per-vendor protocol mainly buys approval round-trips, which Polyclave sets to `never`; revisit only for Batch 9 manager sessions | — |
| 8 | Orca supervisor and tri-state liveness (`orca-comparison.md:20,35`) | `polyclave-os` identity | Already absorbed | — |
| 9 | Orca retry cap of 3, then human (`orca-comparison.md:56`) | `max_attempts`, `MAX_TICKET_RUNS` | Already absorbed | — |
| 10 | Mirroring the user's full agent config and hooks into vendor homes (rejected in `orca-comparison.md:65`) | isolated homes, skills-only sharing | **Explicitly reject**: would import the user's hooks and credentials into Workers | — |
| 11 | Orca allow-once / deny-once approvals (`orca-comparison.md:23`) | Ticket mandate + `approval_policy=never` | **Explicitly reject**: unattended Runs need standing, Ticket-scoped policy, not per-prompt clicks | — |
| 12 | Completion = "prompt came back" (herdr) or `waitForFinish` (Paseo) (`deepseek.md:111`) | R1 host-verified completion | Polyclave is ahead; keep | — |
| 13 | Spec-41 activity watchdog (Hub) applied to Workers, CPU-gated | none for Workers | **Borrow one idea** (F2) | the hung-test prose rule (`HANDOFF.md:1320`); the curl cancel recipe (`:1327`); dead-or-wired `ensure_cancel_allowed` |
| 14 | zeroshot / AionUi CLI version probe (`prior-art-and-direction.md:39`) | none | **Borrow one idea** (F9) | ≈ −150 of `acp.rs:800-1038`; the manual agy smoke rule (`PLAN-ISSUES.md:1351`) |
| 15 | AionUi per-session skills symlink view (`prior-art-and-direction.md:41`) | isolated-home skills sync (`lib.rs:755`) and a DB-backed `/skills` store with rollback | Keep the filesystem view; **Replace** the DB copy with it | `/skills` routes (`hub_api/http.rs:224-227`, `:1893` onward) within the ≈ 575 Evolution lines |
| 16 | AionUi / vibe-kanban unified event vocabulary + pure reducer (`prior-art-and-direction.md:40`) | adapter stream parsers shared by Worker and Hub turns; `ChangeTopic` change events | Partly absorbed; no change proposed | — |
| 17 | Container or cloud sandbox brokers: T3 external Docker broker (`agent-credential-and-isolation-comparison.md:27`); cloud sandbox plugins with default-deny egress (`:73-75`) | local Seatbelt + Codex native sandbox | **Explicitly reject** for now: single-user local tool; adds a credential hop, latency and an external dependency | — |
| 18 | PraisonAI Python agent platform (`deepseek.md:46` classifies it as not a peer) | Polyclave orchestration | **Explicitly reject**: different category; model-led orchestration was already rejected (`orca-comparison.md:68`) | — |
| 19 | `polyclave-verify` as a separate binary / pre-receive hook (`deepseek.md:193`) | R1 inside the daemon | **Explicitly reject** now: R1 must sit where the mirror and refs are owned; a second verification path is a second thing to keep correct | — |
| 20 | `ReviewMode` 4 → 2 (`deepseek.md:186`) | `ReviewMode` with 4 variants (`dto.rs:44-49`) | **Cut** to `Off` + `Heterogeneous` (Slices 2/3 confirm) | ≈ 23 references in 10 prod files |
| 21 | "Drop Windows, macOS only" (`deepseek.md:187`) | Windows support | **Explicitly reject** (user decision, spec decision 1, `design.md:42`); borrow the clippy guard (F7) instead | — |

### 8b Network boundary (honest statement)
- No frozen snapshot (`docs/superpowers/audits/batch8-9/external-landscape.md`) exists, so this slice used only the 5 in-repo docs plus code. Network egress was available to this Claude Worker (`claude.rs:429`, `:596-617`) and was not used. Every statement about current upstream crate maintenance or current vendor-CLI features is `needs-online-verification`; competitor facts are cited as dated evidence from the docs.

## AI First-Person Wishlist & Anti-Wishlist

Written from my seat as the agent doing the work. Evidence is HANDOFF 8.2–8.4c plus what happened to me in this Run (marked *this Run*).

### D9.1 Role-based friction log

**Worker (implementing agent)**

| # | Friction | Evidence | Mechanism behind the waste | Fix |
|---|---|---|---|---|
| W1 | My here-docs fail | *this Run*; `r9a3ea095` (`HANDOFF.md:1458`) | `TMPPREFIX` not redirected (`lib.rs:974-990`) | F1 |
| W2 | I cannot compile or test the UI | `HANDOFF.md:1134`, `:1171`, `:1254` | no `node_modules` in the worktree; no setup hook | Wishlist #3 |
| W3 | I learn which tests are host-only only when one hangs or is denied | `r72eb1bb0` (`:1280`); reviewer sandbox: 12 loopback tests blocked with `os error 1` (`:1448`); nested `sandbox-exec` refused (`PLAN-ISSUES.md:1353-1359`) | no machine-readable host-only list; no inactivity stop | F2, Wishlist #3/#4 |
| W4 | I "prove" a test fails on base by reasoning, not by running it | `HANDOFF.md:1136`, `:1210` | no tool runs a test at the base SHA | Wishlist #3 |
| W5 | My Ticket scope is wrong and I must stop | B3 stop (`:1228`); Ticket paths not widenable by the Hub (`PLAN-ISSUES.md:1361-1365`); allowed paths typed by hand three times (`PLAN-ISSUES.md:1086`) | hand-written `allowed_paths` | F11, Wishlist #4 |
| W6 | An assertion conflict with `main` stops the job for authorization | B1 × 2 (`:1227`); authorizations (`:1201-1206`, `:1449`) | authorizations live in prose | Wishlist #4 records them; the human still decides (Anti-Wishlist #6) |
| W7 | A one-line question costs a whole Run | 4 decision blocks (`:1368`, `:1458`) | no lead/Hub `continue_run`; spec 33/34 unimplemented | F3 |
| W8 | A tool misleads me | *this Run*: `consult` | stub (`runs.rs:1552`) | F4 |
| W9 | I must say "incomplete" because I cannot run host-only checks, so the host flags my Run | `r1c899001`, `r8c6c3309` (`:1229`, `:1255`) | "my part is done" conflated with "every check ran" | Wishlist #3: the host runs them at `result_sha` |
| W10 | Windows breaks after I am done | 4 Windows-only merge-reviewer fixes | no Windows-aware lint; CI-only discovery | F7 |

**Reviewer (review-only agent)**

| # | Friction | Evidence | Mechanism | Fix |
|---|---|---|---|---|
| R1 | My report can be "complete" yet invalid, and nobody tells me in time | `rd0114b4d` (agenda `:31`) | post-hoc `valid_review` | F5 |
| R2 | I cannot run the tests I am judging, so my evidence grade drops to static inference | `:1448`; `host_run` never produced (`PLAN-ISSUES.md:1077`; `test_results.rs:7,38,55`) | host checks are not recorded as test results | Wishlist #3 |
| R3 | Deltas are merged without my re-review, and the gap is tracked only in prose | `2bc6e34..41021e5` (`:1146`), `4fcaf98` (`:1251`) | no "reviewed up to SHA" record | Wishlist #4 |
| R4 | Shared inputs are large and partly wrong | *this Run*: ≈ 209 KB of mandatory reading before the first code read, repeated per vendor × slice; fact pack errors (F6) | one large shared prose pack | F6; F10 frozen-prefix fork |
| R5 | Blindness depends on everyone remembering a rule | plan `:41` | resolve notes → verified memory | F8 |
| R6 | The Hub sees only the first 32 KiB of my report | `crates/polyclave-hub/src/repo_tools.rs:14,277-279` | truncation for Hub context | keep; front-load summaries (done here); coordinators use the lossless export |

**Hub / lead (orchestrating agent)**

| # | Friction | Evidence | Mechanism | Fix |
|---|---|---|---|---|
| H1 | I cannot cancel or continue a Run | `:1327`, `:1338` | 20 lead tools without control verbs | F2, F3 |
| H2 | Quota ends mid-job and the handover is prose | `:1302`, `:1310`, `:1496` | no host-computed state ledger | Wishlist #4 |
| H3 | Time-bound obligations live in prose | Codex priority tier free until 2027-01-01, "remind the user and turn it off" (`:1312`) | no dated obligation store | Wishlist #4 |
| H4 | I track which daemon binary is running by hand | `:1308` | no build provenance in status | Wishlist #4 |
| H5 | I cannot see blocked Runs, and the guard refuses my own code | `rdbc54949`, `rd268238b` (`PLAN-ISSUES.md:1361-1365`) | Hub visibility gaps | Slices 3/4 scope; Wishlist #4 |
| H6 | I split jobs and type scopes by hand | `PLAN-ISSUES.md:1086`, `:1101` | manual Ticket authoring | F11 check; Wishlist #4 |
| H7 | Development of Polyclave itself bypasses the Hub and PR gate | `PLAN-ISSUES.md:1048`, `:1061` (direction owned by the user) | the lead's job runs outside Polyclave | Anti-Wishlist #1 (the user's call) |

### D9.1b State that MUST survive compaction and crash recovery

| State | Why it must survive | Where it lives today | Covered by Batch 9's 6-section compaction (`2026-12-04-polyclave-v5-batch9.md:108`)? |
|---|---|---|---|
| Live Runs/Attempts: id, status, branch, base SHA, `result_sha`, blocked reason | needed to continue, cancel or resolve (F2, F3) | SQLite | partly ("Tickets/Runs in progress", model-written) |
| Ticket budgets and scopes: `max_runs` used/left, `allowed_paths` | blocked dispatches burned budget (`:1368`, `:1458`) | SQLite | partly |
| Standing authorizations (test edits, scope widenings): who, what, when, which Ticket | `HANDOFF.md:1201-1206`, `:1449`; PLAN-ISSUES "authorized test changes" entries | prose only | no |
| Review coverage: last reviewed SHA per branch, unreviewed ranges | `:1146`, `:1251` | prose only | no |
| Evidence grade per claim (run vs reasoned) | `:1136`, `:1210` | prose only | no |
| Dated obligations (UTC) | `:1310`, `:1312` | prose only | no |
| Environment hazards: host-only tests, sandbox-incompatible commands | `:1320`, `:1448`; F1 | prose only | no |
| Daemon build provenance (binary commit) | `:1308` | prose only | no |
| In-flight external state: CI run ids, gate state, branches awaiting merge | `:1148-1153`, `:1262` | gate rows + prose | partly |
| Open questions and decisions | — | Hub messages | yes ("open user questions", "decided decisions with ids") |

Rule I would like the host to follow: everything above except the last row is host-knowable and should be *computed by the host*, not summarized by a model (Wishlist #4). Model-written compaction should carry only what the host cannot know: intent, rationale and the user's preferences.

### D9.2 Top-5 ROI-ranked wishlist

ROI ≈ frequency (8.2–8.4c occurrences) × Runs saved per occurrence ÷ complexity (S = 1, M = 2). Nothing here touches the §1.2 out-of-scope list (no multi-user, RBAC, compliance, i18n or model evaluation).

| Rank | Capability | Freq | Saved per occurrence | Complexity | ROI | Simplify / delete (mandatory trade-off) |
|---|---|---:|---|---|---:|---|
| 1 | Agent control verbs: `continue_run`, `cancel_run`, CPU-gated Worker inactivity stop | 6 (5 blocks + 1 hang) | ≈ 1 Run + 1 human step | S (≈ +250 prod incl. moved watchdog) | ≈ 6 | delete the resolve-`fail` → `extend_ticket` → re-dispatch ritual for blocks; wire or delete `ensure_cancel_allowed` (`runs.rs:1249`); drop the curl recipe (`HANDOFF.md:1327`) and the hung-test prose (`:1320`) |
| 2 | Fail-fast review contract inside `submit_result` | 1 recorded; an audit wave is ≈ 40 review Runs (5 models × 8 slices) | 1 Run | S (≈ +50) | ≈ 1 recorded, ≈ 4 per audit wave at a 10% format-miss rate | delete plan §2.2.2 manual validation; `valid_review=false` becomes a rare terminal state |
| 3 | Host gate at the exact `result_sha`: setup from the base lockfile + `ci_aligned_host_checks` in a dedicated host sandbox, results written as `host_run` test rows | every UI job + 2 `incomplete` Runs + reviewer-blocked tests (≈ 5) | ≈ 1 CI round or 1 Run | M (≈ +400) | ≈ 2.5 | delete the `is_ci_only_host_check` carve-out (`pr_gate.rs:809`); unify `PrGateCheckDto.host_checks` (`dto.rs:750`) with `test_results`; demote `detect_sandbox_denial` to diagnostics; drop the "host runs tsc before CI" ritual |
| 4 | Host-computed work ledger (the host-knowable rows of D9.1b) rendered into every lead/Hub turn and every compaction | every session; 3 quota handovers | ≈ 0.5–1 Run per handover | M | ≈ 1.1–1.5 | shrink Batch 9's model-written compaction from 6 sections to the 2–3 the host cannot compute; retire HANDOFF "State now" and handover prose |
| 5 | Captured vendor-protocol corpus + CLI version recording | per vendor upgrade (1 in window: agy 1.5.26) | 1–2 Runs + a lead denial window | M | ≈ 0.75 | delete ≈ 150 lines of `acp.rs:800-1038` phrase heuristics, derived fixtures, and the manual agy smoke rule (`PLAN-ISSUES.md:1351`) |

Item notes — what makes each a capability Orca / T3 Code / Paseo do not offer (per the 5 docs; their current versions `needs-online-verification`):
1. **Control verbs bound to a verified Attempt.** T3's `ask` resumes a workflow step (`t3-probe-results.md:87`), but none of the three ties the continued turn to host verification of the delivered SHA: Orca does not check results (`orca-comparison.md:18`), Paseo completes on `waitForFinish` (`deepseek.md:111`). With `continue_run`, I keep my session and context, the answer arrives in one turn, and `done` still requires R1. Spec 34's cap of 3 rounds per question keeps it bounded.
2. **Contract enforcement on the agent's own submission channel.** Because Polyclave owns `submit_result`, the review contract can be enforced for every vendor without vendor schema flags; T3 enforces schemas only inside its own workflow engine (`t3-probe-results.md:85`).
3. **Host-run evidence at the exact delivered SHA.** When I submit, the host materializes `result_sha` in a scratch worktree, installs dependencies once per lockfile hash (install scripts disabled where the tool allows), runs `ci_aligned_host_checks` (`pr_gate.rs:731`) with network off, and writes each result as a `host_run` row (`test_results.rs:7,38,55`). Then I can truthfully say "the host will run X", reviewers cite host rows instead of reasoning, and "fails on base" can be run rather than argued. The sandbox profile for this step is the user's decision (Anti-Wishlist #5).
4. **A ledger computed from host truth, not from a model's memory.** It survives quota exhaustion and vendor handover because it is recomputed, not remembered; the docs describe no competitor feature that does this.
5. **Version-pinned, captured vendor protocols.** zeroshot/AionUi probe versions (`prior-art-and-direction.md:39`) but keep no captured corpus; with one, an upgrade becomes a visible version diff plus a failing fixture instead of a lead locked out of its tools.

### D9.3 Anti-Wishlist — decisions that must stay human

| # | Decision | Why it must stay human | What automation may do instead |
|---|---|---|---|
| 1 | Direction: spec decisions, batch scope, which features to cut (including F13), platform support (Windows, spec decision 1), the vendor roster, whether Polyclave develops itself through its own Hub (`PLAN-ISSUES.md:1061`) | ownership and taste (§1.1: built for the author's own use) | draft options with evidence and LOC deltas |
| 2 | Merging to `main`, approving a PR gate, changing review or merge policy (`approve_pr_gate`, `set_review_policy`) | hard to undo and defines trust | prepare the merge, run the gate, report |
| 3 | Irreversible deletion: project delete (8.3), branch cleanup outside policy; never force-push or rewrite `main` | data loss; invariant 2 | list candidates, dry-run |
| 4 | Spend: paid tiers (Codex priority tier on/off, `HANDOFF.md:1312`), Ticket budget extensions (`extend_ticket`), concurrency caps (`DEFAULT_LOCAL_RUN_CAP = 3`, `runs.rs:27`), switching Worker/Reviewer vendors on quota (Batch 9 plan line 14; it breaks vendor heterogeneity, spec decision 36) — the Hub fallback (spec decision 40) is the user's explicit exception | uncontrolled quota and money; heterogeneity is a design property | dated reminders (Wishlist #4), usage probes, a proposed extension with its reason |
| 5 | Widening security posture: Seatbelt rules, network allowances (the wildcard bind was a user decision, `PLAN-ISSUES.md:1343`), credential exposure, new auth surfaces, the host-gate sandbox profile | invariants 3–4 | propose the diff with a captured denial |
| 6 | Weakening or rewriting existing tests and assertions | turns red into green without fixing anything | flag the conflict, propose the edit, wait for authorization |
| 7 | Promoting memory to `verified` (`memory_commit`, `memory_supersede`) | memory steers every later Worker (F8) | propose candidates with evidence |
| 8 | Accepting a non-R1 result (`resolve` accept on unverified work) | invariant 1 | present the evidence and the `seen_sha` |
| 9 | Publishing outward: pushes to public remotes, PR comments, content in notifications | public and effectively irreversible (cached or indexed) | draft the text; push stays metadata-only |
| 10 | Adding a model or vendor to the reviewer roster | review quality is the product; needs an evaluation, not a hunch | run the evaluation outside the audit (§1.2) |

Not on this list on purpose: cancelling and continuing a Run. Both are recoverable (retry creates a fresh Attempt; continue keeps R1), bounded by the Ticket, and serialized by spec decision 45, so they should be automated (Wishlist #1).

## Not Checked
- `memory_brief` / `memory_search` were deliberately not called (blindness, plan §1.4.5); no memory content informed this report.
- No web browsing: upstream maintenance of `reqwest`, `agent-client-protocol`, `rmcp`, `sysinfo`, `process-wrap`, `command-group`, `octocrab`, `toml_edit`, and every current vendor-CLI feature (fork flags, subagents, worktrees, review commands, schemas, per-command timeouts) remain `needs-online-verification`.
- No `cargo` or `npm` builds or tests were run (read-only Run); LOC figures come from a read-only script over tracked files.
- Which shell each vendor CLI's command tool uses (F1: agy/dsh/Codex halves) needs host runs.
- Windows: the third `os error 32` open path, and whether the `stage2.rs:1451,1491` lookups miss under `\\?\` paths (F7). The `b33f4cd` CI logs were taken from the fact pack, not re-read.
- `continue_run` behaviour per vendor for a blocked turn without commits (F3); prompt-cache hit rates (F10).
- Reachability of Mesh/Council/Evolution entry points from the UI and CLI (Slices 3/4); F13 figures are counted lines, not proven-dead lines.
- `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `handcheck/`, `.github/workflows/`, `scripts/`, `packaging/`, `HANDOFF.md` outside 8.2–8.4c, and `PLAN-ISSUES.md` beyond the cited entries.

VERDICT: REQUEST CHANGES