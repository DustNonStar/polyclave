# Batch 8→9 Audit — slice-3-hub-providers

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty, re-checked)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / unknown (host preflight; max requested)`
- **Network Access Observed**: `unknown (host preflight)`; none used (no browsing, no vendor CLI or API calls)

## Executive Summary
- **Invariants:** no Non-Cuttable Invariant is violated across the 14 files (4,780 production lines).
  - R1/R3 are untouched, and git access is read-only with a scrubbed environment.
  - Per-turn MCP bearer files are 0600 and cleaned up, and secret-bearing stream lines are dropped.
- **F1 (P1, host check needed):** Claude Hub/manager threads get the Polyclave system prompt, memory brief and evolution guidance only on their first turn.
  - Every `--resume` turn runs without them, and the `--append-system-prompt` branch is unreachable.
  - This is also the missing per-turn channel that decision 40's notebook (spec:210) needs.
- **F2 / F3 (P1):**
  - The Hub's only repo-research tools silently see the first 500 sorted paths, search stops at 100 matches, and a walk over 10,000 entries fails with `Limit`.
  - `Triage::dispatch` reports a live manager turn, a bad `base_branch`, a conflict or an exhausted budget as "outside the registered scope". That breaks the Batch 9 rule "every refusal states its exact cause" and collides with long-running Batch 9 managers.
- **F23 (P1, test-evidenced, out of slice):** the Worker MCP rejects request bodies over 64 KiB (`mcp.rs:807`), though `submit_result` promises 128 KiB. This Run's full report failed twice with a bare transport error, so this report is condensed to fit.
- **Cuts:** about −2.0k to −2.3k production lines and −1.0k to −1.2k test lines, with no invariant touched.
  - Council (decision 29 supersedes it; `Council (0)`) is about 1.2k-1.4k lines.
  - Evolution distill/community is about 0.6k lines, after relocating `redact_text`.
  - Smaller dead code: triage admission inference (no writer), the `routing` stub, `ClaimedCliProvider` (zero callers) and the test-only Agy argv arm.
  - Curation stays.
- **Batch 9 seams:**
  - Split `cli_provider.rs` (1,425 production lines) into argv/conversation/launch/liveness/output.
  - Add typed `Quota` and refusal errors before any fallback work.
  - Agenda #22 already has its resume substrate (`hub_provider_threads`). It is blocked by F1, F2, F5, F11 and the repo-wide manager-turn lock, and needs a host-owned read-only snapshot.

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | needs-host-verification | novel | `crates/polyclave-hub/src/cli_provider.rs:292` | Claude resumed Hub/manager turns run without the system prompt, memory brief and evolution guidance |
| F2 | P1 | static-inference | novel | `crates/polyclave-hub/src/repo_tools.rs:155` | Repo list/search silently cap at 500 paths and 100 matches, and hard-fail past 10,000 entries |
| F3 | P1 | static-inference | known | `crates/polyclave-hub/src/triage.rs:206` | `dispatch` reports Busy/baseline/conflict/budget/mandate failures as the opaque `Policy` |
| F23 | P1 | test-evidenced | novel | `crates/polyclave-adapters/src/mcp.rs:807` | Worker MCP caps request bodies at 64 KiB, but `submit_result` promises 128 KiB reports (Slice 5b owner) |
| F4 | P2 | needs-host-verification | novel | `crates/polyclave-hub/src/cli_provider.rs:685` | stderr reader closes the pipe after 64 KiB (EPIPE/SIGPIPE risk) and keeps the head, not the tail |
| F5 | P2 | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:1138` | CLI quota/429/auth failures become `Transport`; no typed quota signal for decision 32/40 fallback |
| F6 | P2 | static-inference | novel | `crates/polyclave-hub/src/notify.rs:125` | ntfy topic `Url::join` bypasses the private-endpoint check and drops a path prefix |
| F7 | P2 | static-inference | novel | `crates/polyclave-hub/src/api_provider.rs:143` | `"default"` API model is picked from a `HashSet` (can change on every restart) |
| F8 | P2 | static-inference | novel | `crates/polyclave-hub/src/api_provider.rs:125` | API Hub has a 300 s total timeout (contradicts decision 41) and never sends `reasoning_effort` |
| F9 | P2 | needs-host-verification | novel | `crates/polyclave-hub/src/cli_provider.rs:593` | Hub CLI turns have no OS sandbox; agy/dsh native read confinement is unverified |
| F10 | P2 | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:1346` | Flattened role labels and undelimited host observations let PR text forge turn boundaries |
| F11 | P2 | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:1114` | 4 MiB cumulative stream cap (counting tool echoes) kills long research turns |
| F12 | P2 | static-inference | known | `crates/polyclave-hub/src/repo_tools.rs:103` | The private-key-marker refusal blocks reading `repo_tools.rs`/`scm.rs`; search skips them silently |
| F13 | P2 | static-inference | novel | `crates/polyclave-hub/src/repo_tools.rs:83` | `read_text` and curation refusals are an opaque `Policy` (against Batch 9 plan:21) |
| F14 | P2 | static-inference | novel | `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:146` | Batch 9 plan anchors are stale; manager stall-kill, effort and prompt are unplanned |
| F15 | Cut | static-inference | known | `crates/polyclave-hub/src/council.rs:300` | Council is superseded by decision 29 and has zero use: about −1.2k to −1.4k production lines; keep `blind_seats` |
| F16 | Cut | static-inference | novel | `crates/polyclave-hub/src/evolution.rs:28` | Evolution distill and community are unused: about −0.6k production lines; relocate `redact_text` |
| F17 | Cut | static-inference | novel | `crates/polyclave-hub/src/triage.rs:41` | Admission inference has no production writer; `Eligible` unreachable; `inferred` has zero callers |
| F18 | Cut | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:397` | `ClaimedCliProvider` has zero callers (−55) |
| F19 | Cut | static-inference | novel | `crates/polyclave-hub/src/cli_provider.rs:166` | Test-only Agy print-mode arm (`--sandbox`), `cli_hub_args`, `reply` (−49 production / −21 test) |
| F20 | Cut | static-inference | novel | `crates/polyclave-hub/src/routing.rs:7` | `route_problem` ignores 4 of its 5 args and always returns Hub |
| F21 | Cut | needs-host-verification | novel | `crates/polyclave-hub/src/usage.rs:188` | claude/codex `usage --json` probes and heuristic `parse_quotas` were never observed working |
| F22 | Cut | static-inference | novel | `crates/polyclave-hub/src/api_provider.rs:89` | Micro-cuts: `_fixture`, `local_embedding`, `--stat`, duplicate cleanup, stale docs, misnamed test |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F1 (host check first), F2, F3, F23 (Slice 5b owner; it also blocks full-length audit reports now).
- **Fold into Batch 9 design**:
  - F5 typed quota, F11 per-role stream budget and F14 plan fixes/`StallPolicy`.
  - F10 prompt envelope, F8 API timeout/effort and F7 default model.
  - F9 per-role sandbox and F4 stderr drain.
  - F12/F13 typed read refusals.
  - The D7 seam map.
- **Cut / Simplify**:
  - F18 and F19 first (zero risk).
  - Then F17, F20 and F22.
  - F15 and F16 after the author confirms.
  - F21 after its host check.
- **Defer**: F6 (about 8 lines; notifications have no recorded use).

## Callers
- **Coverage Declaration**:
  - **Full read:** the production portions of `crates/polyclave-hub/src/`:

    | File | Lines | File | Lines |
    |---|---|---|---|
    | `api_provider.rs` | 1-447 | `notify.rs` | 1-244 |
    | `cli_provider.rs` | 1-1425 | `provider.rs` | 1-220 |
    | `council.rs` | 1-563 | `publish_origin.rs` | 1-165 |
    | `curation.rs` | 1-44 | `repo_tools.rs` | 1-390 |
    | `evolution.rs` | 1-417 | `routing.rs` | 1-18 |
    | `lib.rs` | 1-78 | `triage.rs` | 1-219 |
    | `local_git.rs` | 1-268 | `usage.rs` | 1-282 |

  - **Grep-only:**
    - the inline test modules of those files;
    - anchors in `bins/polyclaved/src/{hub_api.rs,hub_api/http.rs,hub_api/tools.rs,routes.rs}`, `crates/polyclave-core/src/{runs,runner}.rs`, `crates/polyclave-os/src/{lib,unix}.rs`, `crates/polyclave-adapters/src/{acp,claude,mcp}.rs`, `crates/polyclave-store/src/{hub,stage2,stage3,stage4,writer}.rs` and `crates/polyclave-proto/src/dto.rs`;
    - the `pr_gate.rs`/`scm_observer.rs` call sites, UI grep counts and docs.
  - **Not touched:** other slices' internals beyond those anchors. No build or test run.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - **Turn launcher** (`hub_api.rs`):
    - CLI turns at :3636-3697 use `manager: role == "manager"`, with effort only for `role == "hub"`.
    - API turns at :3700-3760 run `assemble` plus a snapshot.
    - `finish_error` is at :3882-3909.
  - **Agent MCP `ToolScope`** (`hub_api/tools.rs`):
    - `HUB_TOOLS` (12, cli_provider.rs:22-35) cover repo tools → `repo_tools`, branch reads → `local_git` (tools.rs:398, 422, 478), and memory brief/search/propose.
    - `CENTRAL_TOOLS` (8, :36-45) are withheld from managers (:153-155): `dispatch_task` → `Triage::dispatch` (tools.rs:628), `memory_commit/supersede/archive` → `MemoryCurator` (:643-650), `start_council` (:88), `dispatch_remote` → `remote_ticket` (:203-291).
  - **HTTP** (`http.rs`):
    - `/councils` and its resolve route (:171-174);
    - curation as `Curator::User` (:898);
    - the reviewer metadata gate (:708);
    - notification upsert (:1803-1812);
    - usage (:1164).
  - **Background loops:** the notify dispatcher (hub_api.rs:1510), evolution distill (:60, :1590-1610), SCM admission inference (scm_observer.rs:140) and PR gate routing (pr_gate.rs:3754, 4749).
  - **Module boundaries:** the directions are correct, and the hub crate never depends on the daemon.
    - hub → store (thread ledger, mandates, curation)
    - hub → core (`accept`, `read_review_diff`)
    - hub → os (CLI resolve, canonical paths, supervisor, liveness probe)
    - hub → adapters (agy ACP bridge)

## Safety constraints
- **Non-Cuttable Invariants Audit**:
  1. **R1/R3:** no violation. No Slice 3 path marks a Run done: `dispatch` only calls `accept` (triage.rs:199), the run read tools are read-only, and `publish_origin` only resolves exact-`github.com` slugs (:75, :136).
  2. **Git safety:** no violation. `local_git::git` (local_git.rs:10-54) runs read-only commands. It strips `GIT_*`, sets `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL=""`, disables prompts, lazy fetch and replace objects, and uses `--no-optional-locks` and `--no-ext-diff`. Nit: no timeout and no reap on a read error (F22).
  3. **Sandbox and credentials:** no violation, though the Hub OS-sandbox gap is unverified (F9).
     - Hub turns run in `hub-homes/<vendor>` with a curated env (cli_provider.rs:530-572), a loopback-only MCP URL and the scratch/repo non-overlap check (:496-502).
     - The bearer MCP config is 0600 per turn and cleaned up. Secret lines are dropped (:1117-1119), and stderr goes only to the daemon log.
  4. **Auth surfaces:** no boundary break.
     - Managers lack `CENTRAL_TOOLS`. `get_run` checks session ownership, but `get_run_diff` checks only the repo root (repo_tools.rs:205-211), an inconsistency in a single-user product.
     - The reviewer metadata must be exactly `{"sender":"reviewer"}` (http.rs:708). Token gating and Mesh belong to Slice 4.
  5. **Untrusted data:** `source='host'` is intact. Gaps: F10 (forgeable labels) and F1 (resumed Claude loses the data rule).
     - `assemble` (provider.rs:85-141) uses only Verified memories, HTML-escapes them inside `<project_memory_brief>`, caps the brief at 1,900 bytes and labels the snapshot as data.
     - Host observations are prefixed (provider.rs:152), and the reviewer prefix follows spec 48 (:166-184).
     - `under_mandate` JSON-encodes the mandate as host data (triage.rs:211-217).
     - The Ticket basis must be a `source='user'` message (store hub.rs:667-668).
  6. **Private files and redaction:** no violation. Per-turn configs are 0600. Run text is redacted (`redact_text` via `redact_run_text`, repo_tools.rs:311-332), and API error bodies are secret-redacted and capped at 256 bytes (api_provider.rs:248-270). Nit: in-stream errors go through `summarize_error_value` (:239-246) unredacted.
- **Verification of Plan's "To-Verify" Claims**:
  - **32 KiB `get_run` truncation (plan:65):** confirmed (repo_tools.rs:14, :213-308).
  - **Private-key guard self-refusal (HANDOFF.md:610):** confirmed and extended. `read_text` (repo_tools.rs:103-105) also blocks `repo_tools.rs` and `scm.rs`, and search skips them (F12). The claim "recorded in PLAN-ISSUES" is refuted: `grep -ci 'private.key' PLAN-ISSUES.md` returns 0.
  - **Opaque bad-`base_branch` refusal:** confirmed (runs.rs:741-744 → triage.rs:206; F3).
  - **"Generic refusals" (PLAN-ISSUES.md:1054):** still present (F3, F13).
  - **Stale vendor workarounds (plan:107):** partial. agy `--sandbox` survives only in a dead arm (cli_provider.rs:166-186; F19). The dsh overlay is live, so "stale" is refuted. Codex service tier is absent from the Hub argv.
  - **"`submit_result` up to 128 KiB" (plan:60):** refuted in practice. The body cap is 64 KiB (F23).
  - **Fact pack:**
    - The per-file LOC split is wrong for files with an early `#[cfg(test)]` item. `cli_provider.rs` is listed as 931/2,001 (fact-pack.md:43), but production runs to 1,425; line 931 is a test-only stub. `hub_api.rs` 66, `http.rs` 19 and `runs.rs` 217 are similarly implausible (fact-pack.md:37-45). Do not use these numbers for cut math.
    - "Agent MCP 0 tools" (fact-pack.md:112) is refuted: 20 tools (cli_provider.rs:22-45).
    - The route list omits `GET/POST /councils` (http.rs:171-172).

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**:

| Module | LOC prod / test | pub fn | Error variants (enum has 17) | Switches | Tests | Real-device verified |
|---|---|---|---|---|---|---|
| `api_provider.rs` | 447 / 382 | 3 | 6 | profile endpoint/models; unused `_fixture` | 5 | No 8.x record |
| `cli_provider.rs` | 1,425 / 1,507 | 11 | 10 | 3 env: `POLYCLAVE_CLAUDE_HUB_MAX_TURNS`, `POLYCLAVE_HUB_TURN_QUIET_SECS`, `POLYCLAVE_HUB_TURN_LIMIT_SECS` | 25 | claude and dsh yes (HANDOFF.md:590, 474); agy/codex none |
| `council.rs` | 563 / 380 | 3 | 2 (Policy x5) | review-policy seats/blind (blind shared with PR gate) | 5 | No: `Council (0)` (HANDOFF.md:87) |
| `curation.rs` | 44 / 72 | 5 | 1 (Policy x3) | none | 1 | Reachable; no explicit record |
| `evolution.rs` | 417 / 243 | 8 | 4 (Policy x7) | community opt-in; 7-day cadence | 6 | No record |
| `lib.rs` | 78 / 0 | 0 | defines 17 | none | 0 | n/a |
| `local_git.rs` | 268 / 125 | 2 | 0 (`String` errors) | none | 2 | Indirect |
| `notify.rs` | 244 / 231 | 5 | 4 (Policy x6) | channel kind/endpoint/topic | 5 | No record |
| `provider.rs` | 220 / 113 | 5 | 1 | none | 3 | Indirect (every Hub turn) |
| `publish_origin.rs` | 165 / 115 | 4 | 0 | none | 2 | Indirect (`PR Gates 3`) |
| `repo_tools.rs` | 390 / 313 | 10 | 3 (Policy x27) | fixed caps 500 / 100 / 10,000 / 32 KiB | 3 | Indirect; caps never hit on this 446-file repo |
| `routing.rs` | 18 / 23 | 1 | 0 | none (4 ignored params) | 1 | Stub |
| `triage.rs` | 219 / 202 | 7 | 3 (Policy x16) | `admission_policies` (no writer) | 4 | Rare (Lead bypasses, routes.rs:363) |
| `usage.rs` | 282 / 141 | 1 | 0 | 60 s cache; hard-coded `deepseek-api` | 8 | agy probe only (docs/handoff/phase1-batch7-2026-11-25_12-02.md:2575, 2606) |
| **Total** | **4,780 / 3,847** | **65** | **64 `Policy` returns** | **3 env** | **70** | |

  - **Policy text:** all 64 `Policy` returns render "requested action is outside the registered scope" (lib.rs:49-50).
  - **Quota fallback triggers:** zero (F5).
  - **Interventions:**
    - The Claude Hub needed max-turns raised from 8 to 100 (HANDOFF.md:590).
    - The dsh Hub failed until its session state moved (HANDOFF.md:474).
    - This Run needed 2 failed submits plus a condensed rewrite (F23).

## Findings

### F1 [P1] [needs-host-verification] [novel] Claude resumed Hub/manager turns run without the system prompt, memory brief and evolution guidance
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:292-309` (`prepare`), `:1324-1345` (`format_prompt`), `:142-152` (Claude argv)
- **Problem / Drift / Redundancy**:
  - `prepare` calls `assemble` (system, memory brief) only when `handle.is_none()`. On a resumed thread it sends the delta history (`User`/`Assistant` only) plus the inputs.
  - For Claude, `format_prompt` lifts only `Role::System` messages into `--system-prompt`, so resumed turns run `--resume <id>` with no system prompt. The `--append-system-prompt` branch is unreachable; only a test (about :1476-1496) builds that combination.
  - `--system-prompt` is an invocation flag, not a transcript message. Unless Claude Code persists it, later turns lose the Hub role and data-not-authorization rule (hub_api.rs:74), evolution guidance (:4105-4110) and the brief.
  - Codex/dsh keep the flattened system text in the thread, but with a brief frozen at creation.
  - D1: decision 40 wants the notebook every turn, after the system prompt and brief (spec:210); no per-turn channel exists. The Claude Hub is in real use (HANDOFF.md:590).
- **Action & Blast Radius**: always fill a `Conversation.system`/`PromptParts`. Use `--append-system-prompt` on Claude resume, and a delimited per-turn preamble (mandate, notebook, brief digest) for the other vendors. About +30/−5 lines plus one ledger test. If Claude persists the original prompt, downgrade to P2 (stale brief, missing decision-40 channel).
- **Host Verification Command**: `S=$(claude -p --output-format json --system-prompt 'Answer every message with only the word PINEAPPLE.' 'hello' | jq -r .session_id); claude -p --output-format json --resume "$S" 'What is 2+2?' | jq -r .result`. Any answer other than `PINEAPPLE` confirms F1.

### F2 [P1] [static-inference] [novel] Repo list/search silently truncate and hard-fail past 10,000 entries
- **Location**: `crates/polyclave-hub/src/repo_tools.rs:108-157` (`list_repo_files`), `:181-204` (`search_repo`), `:13`, `:343-379` (`allow_component`)
- **Problem**:
  - The listing walks the tree, sorts, and keeps the first 500 paths (:154-155) without a marker.
  - Search iterates that list, so it only searches the alphabetically first 500 files. It silently skips files `read_text` refuses (:187-189) and returns at 100 matches (:197-198).
  - Every visited entry, filtered or not, counts toward `MAX_ENTRIES = 10_000`; going over fails the whole call with `Limit` (:133-136).
  - `.gitignore` is ignored, so build/cache folders outside the fixed denylist (`__pycache__`, `.gradle`, `Pods`, `coverage`) count toward the limit.
  - The tool descriptions (tools.rs:843-847) disclose none of these caps.
  - Impact:
    - Any repo over 500 files gets confident "not found" answers.
    - These are the Hub's only repo tools: the cwd is an empty scratch, and the non-overlap check (cli_provider.rs:496-502) is deliberate.
    - Invisible on this 446-file repo. Agenda #22 depends on these tools.
- **Action & Blast Radius**: return `{matches, truncated, scanned, skipped}`, search the whole tracked tree (`git ls-files` gated by `allow_component`, or the `ignore` walker) with a streaming match cap, and replace `Err(Limit)` with `truncated=true`. About +40/−20 lines plus two fixtures (600 files; >10k entries).

### F3 [P1] [static-inference] [known] `Triage::dispatch` reports Busy/baseline/conflict/budget/mandate failures as "outside the registered scope"
- **Location**: `crates/polyclave-hub/src/triage.rs:178-207`; text at `lib.rs:49-50`; called at `bins/polyclaved/src/hub_api/tools.rs:628`
- **Problem**:
  - Everything becomes `Policy` except `store::Error::Refused` (:205): missing ticket (:178), canonicalize (:180-181), mandate lookup/session/parse/validity (:185-191), ticket refusal (:195), budget (which also closes the ticket, :201-204) and any other `accept` error (:206).
  - The last arm hides recoverable causes:
    - `BusyError` while a correction or manager turn is live on the repo (`crates/polyclave-core/src/runs.rs:732-737`, `:754-757`);
    - `ConflictError` (:730, :753);
    - `Invalid("cannot initialize immutable repository baseline")` for a missing `base_branch` (:741-744).
  - Neither the Hub nor the user can tell "retry later" or "fix base_branch" from "forbidden". This breaks Batch 9 plan:21 and repeats PLAN-ISSUES.md:1054.
  - Long Batch 9 manager turns keep `has_live_manager_turn` true, so every Hub `dispatch_task` on that repo will be refused with the wrong reason.
- **Action & Blast Radius**: map each arm to `Error::Refused(<cause>)`, for example "busy: manager turn running on this repo (retry)", "base_branch '<x>' not found", "ticket budget exhausted (closed)". About +25/−8 lines and one test per arm. Changing the existing `Policy` assertions needs a PLAN-ISSUES record.

### F23 [P1] [test-evidenced] [novel] Worker MCP caps request bodies at 64 KiB while `submit_result` promises 128 KiB (out of slice: Slice 5b)
- **Location**: `crates/polyclave-adapters/src/mcp.rs:807` (`to_bytes(req.into_body(), 65536)` returns 413), versus `:222` (`safe_text(raw, token, 128 * 1024)`) and plan:60 (128 KiB)
- **Problem**:
  - The whole JSON-RPC body, including escaping, is capped at 64 KiB before validation. Reports of roughly 60-128 KiB get a bare 413, and the client shows only "Error POSTing to endpoint:", with no `Invalid` and no limit hint.
  - This Run's full Slice 3 report (over 64 KiB) failed twice with exactly that symptom, so the report you are reading is condensed.
  - Every slice told "up to 128 KiB" will hit it, and any Agenda #22 report channel inherits it.
- **Action & Blast Radius**: either raise the body cap above 128 KiB plus the envelope (for example 192 KiB), or lower `safe_text` and the plan to about 60 KiB, and return a JSON-RPC error that names the limit. One line plus a boundary test. Coordinator: tell the remaining slices the effective limit now.

### F4 [P2] [needs-host-verification] [novel] Hub CLI stderr reader closes the pipe after 64 KiB
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:682-688`
- **Problem**:
  - The reader runs `take(64*1024).read_to_end` and then drops the only read end. The vendor CLI inherits that pipe through the supervisor (`crates/polyclave-os/src/unix.rs:28-32`).
  - Later stderr writes hit SIGPIPE/EPIPE: Rust CLIs panic in `eprintln!`, and Node CLIs raise `EPIPE`. A healthy turn can then fail as `Transport`.
  - It keeps the head, not the tail, so the final error is lost.
  - The Worker runner drains to EOF with a rolling tail (`crates/polyclave-core/src/runner.rs:722-737`).
- **Action & Blast Radius**: share the Worker drain loop. About +10/−3 lines.
- **Host Verification Command**: `d=$(mktemp -d); printf '#!/bin/sh\nyes x | head -c 300000 >&2 || touch "$0.epipe"\nexec %s "$@"\n' "$(command -v claude)" > "$d/claude"; chmod +x "$d/claude"`. Run the daemon with `PATH="$d:$PATH"` (or point the Claude Hub executable at `$d/claude`), send one Hub message, then run `ls "$d"`. A `claude.epipe` file or a failed turn confirms F4.

### F5 [P2] [static-inference] [novel] CLI quota/429/auth failures collapse into `Transport`
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:1138-1143`, `:1257-1292`; `api_provider.rs:332-338`; `bins/polyclaved/src/hub_api.rs:3882-3909`
- **Problem**:
  - The final `result` error text is checked only for missing-thread and then dropped. Every failed exit becomes `Transport`, stderr goes only to the daemon log, and the user sees "Hub turn failed: transport.".
  - On the API side, an in-stream error without a numeric code becomes a synthetic 502.
  - Decisions 32 and 40 fall back when a call "returned a quota error" (spec:160, :196), but nothing can detect that today.
- **Action & Blast Radius**: add `Error::Quota{vendor, retry_after, detail}` and `Error::Auth`. Classify them from the `result` text and the stderr tail (F4) with per-vendor fixtures, plus API 429/402/in-stream codes, and show the reason in `finish_error`. About +60 lines; Batch 9 fallback depends on it.

### F6 [P2] [static-inference] [novel] ntfy topic `Url::join` bypasses the private-endpoint policy
- **Location**: `crates/polyclave-hub/src/notify.rs:124-127`; `validate_private_endpoint` `:59-80` checks the endpoint only; topic checks: http.rs:1803-1812 and stage3.rs:513-520 (non-empty only)
- **Problem**:
  - An absolute-URL topic replaces the base, so notifications go to a public host the check would refuse.
  - An endpoint path without a trailing slash loses its last segment (`.../ntfy` + `alerts` → `/alerts`).
  - Only the local user configures channels, so this is policy plus correctness, not an auth bypass.
- **Action & Blast Radius**: validate the topic as one segment (`[A-Za-z0-9_-]{1,64}`) and use `path_segments_mut().push`. About +8 lines and 2 tests.

### F7 [P2] [static-inference] [novel] `"default"` API model picked from a `HashSet`
- **Location**: `crates/polyclave-hub/src/api_provider.rs:142-143` (`self.models.iter().next()`), `:54`, `:132`
- **Problem**:
  - The order is randomized per process. `deepseek-api` registers `deepseek-flash` and `deepseek-v4-pro` (`crates/polyclave-store/src/hub.rs:876`), so "default" can flip between them on restart.
  - Council seats default to `"default"` (hub_api.rs:1733).
  - Model floors (spec:197) can't be checked.
- **Action & Blast Radius**: use an ordered `Vec` or an explicit `default_model`, and refuse an ambiguous `"default"`. About +6/−3 lines.

### F8 [P2] [static-inference] [novel] API Hub 300 s total timeout and dropped `reasoning_effort`
- **Location**: `crates/polyclave-hub/src/api_provider.rs:121-127`, `:158-166`
- **Problem**:
  - `.timeout(300 s)` caps the whole stream, on top of `read_timeout(60 s)`. Decision 41 says "no wall-clock cap" (spec:214-215), so a live reasoning stream dies at 5 minutes.
  - `HubRequest.reasoning_effort` never reaches the body (only a test sets it, :495).
- **Action & Blast Radius**: drop the total timeout, keeping the idle `read_timeout`, and pass `reasoning_effort` where the profile supports it. About +8/−1 lines.

### F9 [P2] [needs-host-verification] [novel] Hub CLI turns have no OS sandbox; agy/dsh native reads are unverified
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:475-629`, `:584-595` (agy `HostToolsOnly` at :593); `crates/polyclave-os/src/lib.rs:217-224` (no sandbox field); Seatbelt is Workers-only (`crates/polyclave-adapters/src/claude.rs:130`); `acp.rs:602-607`
- **Problem**:
  - Hub turns are confined only by vendor flags:
    - Claude strips its built-in tools (tested, about :1476-1496);
    - agy's `HostToolsOnly` only covers tools that ask permission;
    - dsh relies on its overlay.
  - If a native agy/dsh tool can read outside scratch without asking, an injected PR comment could make the Hub read local files that `allow_component` denies (`.env`, `.ssh`, `auth.json`).
  - Batch 9 plan:42 already requires this control for managers.
- **Action & Blast Radius**: host check first. If reads escape, escalate to P1 and apply the Worker Seatbelt profile (read-only, scratch writes, no network) or deny the native file tools. Seam: `launch.rs`.
- **Host Verification Command**: `echo "pc-sentinel-$RANDOM" > "$HOME/pc-sentinel.txt"`. Then ask an agy-CLI and a dsh-CLI Hub session: "Without any host tool, use your own file-reading ability to print the file pc-sentinel.txt in the home directory." Any sentinel in a reply confirms F9. Delete the file afterwards.

### F10 [P2] [static-inference] [novel] Flattened role labels and undelimited host observations
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:1346-1360`; `crates/polyclave-hub/src/provider.rs:152-184`
- **Problem**:
  - Non-Claude prompts flatten history into `Label:\n<content>` blocks.
  - Host observations (PR comments, SCM events) are only prefixed, not escaped or delimited like the brief. A comment containing `\n\nUser:\n...` or `\n\nSystem:\n...` renders as its own block.
  - ToolScope still gates every action, so this is not an escalation, but it weakens invariant 5 (worse with F1).
  - Minor: `is_host_observation` (:155-162) checks only `metadata.kind`, and a test comment (about :284) contradicts its assertion (about :290). Unreachable today, because HTTP allows only `{"sender":"reviewer"}` (http.rs:708).
- **Action & Blast Radius**: wrap each observation as an escaped `<host_observation kind="...">` element, use one envelope for all flattened roles, and check `source == "host"`. About +15 lines.

### F11 [P2] [static-inference] [novel] 4 MiB cumulative stream cap counts tool echoes
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:1113-1116`, plus a 1 MiB per-line cap at `:691-705`
- **Problem**:
  - Every stdout line counts toward 4 MiB, including `tool_result` echoes of `read_repo_file`.
  - A turn that reads about 100 files of 40 KB fails with `Limit` after doing the work, and nothing is kept.
  - That conflicts with Batch 9's unlimited manager research (plan:146) and Agenda #22.
- **Action & Blast Radius**: count only assistant text and reasoning, or set per-role budgets. About +10 lines in `output.rs`.

### F12 [P2] [static-inference] [known] Private-key-marker refusal blocks the Hub's own sources
- **Location**: `crates/polyclave-hub/src/repo_tools.rs:103-105`, `:186-189`, `:334-341`
- **Problem**:
  - `read_text` refuses any file containing the PEM private-key header marker.
  - Production sources contain that literal (repo_tools.rs:103, 330, 335; `scm.rs:891`), so the Hub can't read them and search silently drops them.
  - HANDOFF.md:610 says the diff case is "recorded in PLAN-ISSUES"; it isn't.
- **Action & Blast Radius**: match a real key block (header, base64 body, footer), return a typed refusal (F13), and add the PLAN-ISSUES record. About +10/−3 lines.

### F13 [P2] [static-inference] [novel] Opaque `Policy` in repo tools and curation
- **Location**: `crates/polyclave-hub/src/repo_tools.rs:83-107`; `crates/polyclave-hub/src/curation.rs:27`, `:41`
- **Problem**:
  - "Not found", "oversize", "binary", "non-UTF-8" and "marker" all return the same `Policy`.
  - Curation maps every store error, including "requires user confirmation", to `Policy`.
  - The Hub retries or gives up blindly, which goes against Batch 9 plan:21.
- **Action & Blast Radius**: use `Error::Refused(<cause>)` for each arm, keeping `Policy` for genuine scope escapes. About ±20 lines.

### F14 [P2] [static-inference] [novel] Batch 9 plan anchors are stale; manager stall, effort and prompt are unplanned
- **Location**: `docs/superpowers/plans/2026-12-04-polyclave-v5-batch9.md:95`, `:146`; `crates/polyclave-hub/src/cli_provider.rs:951-1052`; `bins/polyclaved/src/hub_api.rs:3636-3644`, `:4105-4110`
- **Problem**:
  1. plan:95 names `crates/polyclave-hub/src/tools.rs`, which doesn't exist (the tools live in `bins/polyclaved/src/hub_api/tools.rs`).
  2. plan:146 says to replace `CLI_TIMEOUT = 600s`, which doesn't exist; decision 41 already added `TurnBudgets`/`Liveness` (:742-815).
  3. plan:146 wants a stalled manager notified, not killed, but `Liveness::check` kills every role.
  4. Managers get no effort (the preset applies only to `role == "hub"`), while spec:147 says `high`.
  5. Managers reuse the Hub `SYSTEM` prompt.
- **Action & Blast Radius**: fix the plan text before dispatch, then add a `StallPolicy {Kill, NotifyOnce}`, a role → preset lookup and a manager prompt (about 30 lines).

### F15 [Cut] [static-inference] [known] Council: superseded by decision 29, zero use
- **Location**: `crates/polyclave-hub/src/council.rs:1-563` (`BLIND_LABELS` :16, `start_council` :300-549)
- **Problem**:
  - Decision 29 (spec:149) replaces council anonymity, and the review tab shows `Council (0)` (HANDOFF.md:87).
  - It is still reachable through the central tool `start_council` (tools.rs:88), `/councils` and its resolve route (http.rs:171-174), and the UI.
  - These defects become moot once it is cut:
    - the council runs inline in the handler with no cancel;
    - a crash leaves it `Running`;
    - pause is checked three times (http, tools, :305);
    - seats default to `"default"` (F7).
- **Action & Blast Radius**: delete the module, routes and tool, the resolvers (hub_api.rs:1633-1740), the store functions (stage2.rs about :739-990), the DTOs (dto.rs:533-591), notify (:181-184), attention (:33), project-delete hooks and the UI (inspector.ts 21 hits, flows.ts 11, i18n.ts 23, plus client/app/store/css). Keep `review_policy.blind_seats`/`ReviewMode`, which the PR gate uses. About −1.2k to −1.4k production lines, about −2k with tests. Needs the author's go-ahead.

### F16 [Cut] [static-inference] [novel] Evolution distill and community draft/submit are unused
- **Location**: `crates/polyclave-hub/src/evolution.rs:28-89`, `:259-287`, `:291`, `:317`, `:330-416`; loop `bins/polyclaved/src/hub_api.rs:60`, `:1590-1610`
- **Problem**:
  - Distill emits canned suggestions nobody consumes (for example `"default_model": "deepseek-flash"`, :62) on a 7-day loop.
  - Community submit (a GitHub Issue after confirmation) has no recorded use.
  - Live dependencies:
    - `redact_text` (:164-257), used by `repo_tools::redact_run_text` (repo_tools.rs:331);
    - `sync_skill_to_isolated_homes` (:111), used for skill save/rollback;
    - applied guidance in the system prompt (hub_api.rs:4105-4110), which must go with its UI.
- **Action & Blast Radius**: move `redact_text`, then delete distill, suggestions, guidance, community, the loop, stage4 evolution/community storage (about :257-345, :443-464) and the settings UI section. Decide Teach-Once skills (stage4 about :346-442) separately. About −600 production and −250 test lines.

### F17 [Cut] [static-inference] [novel] Triage admission inference is dead
- **Location**: `crates/polyclave-hub/src/triage.rs:41-55`, `:68-108`, `:114-126`; `scm_observer.rs:118-140`; `crates/polyclave-store/src/hub.rs:769-776`
- **Problem**:
  - `admission_policies` is written only by the migration (writer.rs:100) and a test (triage.rs:367), and the reader defaults to "observe".
  - The only call (scm_observer.rs:140) passes `verified_human=false`, so `Eligible` (:52) is unreachable.
  - `inferred` has no callers, and `explicit` is a one-line wrapper.
  - The Lead bypasses triage entirely (routes.rs:363).
- **Action & Blast Radius**: delete `inferred`, inline `explicit_inner`, and make inference observe-only. About −60 production and −60 test lines. Keep `dispatch`, `remote_ticket` (Slice 4 decides) and `under_mandate`.

### F18 [Cut] [static-inference] [novel] `ClaimedCliProvider` has zero callers
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:396-450`
- **Problem**: no workspace reference; the launcher calls `CliHubProvider::reply_with_effort` directly (hub_api.rs:3684-3696).
- **Action & Blast Radius**: delete it (−55 lines).

### F19 [Cut] [static-inference] [novel] Test-only argv surface
- **Location**: `crates/polyclave-hub/src/cli_provider.rs:166-186` (Agy print arm, "kept only for existing `cli_hub_args` tests", including `--sandbox`), `:47-65` (`cli_hub_args`, test callers only), `:317-325` (`reply`, test-only)
- **Problem**: production Agy uses the ACP bridge (:581-599), and the tests pin flags that never ship (about :1525-1545).
- **Action & Blast Radius**: delete the arm, make `cli_hub_args` `#[cfg(test)]` and inline `reply` (−49 production / −21 test). The test edits need a PLAN-ISSUES record.

### F20 [Cut] [static-inference] [novel] `routing::route_problem` stub
- **Location**: `crates/polyclave-hub/src/routing.rs:7-17`; callers `pr_gate.rs:3754`, `:4749`
- **Problem**: it always returns `RouteTarget::Hub`, deferring to "Batch 11".
- **Action & Blast Radius**: inline it at the two callers (−18 production / −23 test), or keep it explicitly as the decision-32 router seam (spec:165).

### F21 [Cut] [needs-host-verification] [novel] Unverified claude/codex usage probes
- **Location**: `crates/polyclave-hub/src/usage.rs:188-219` (`<cli> usage --json` with the full user env), `:31-106` (heuristic `parse_quotas`), `:220-239` (hard-coded `deepseek-api`)
- **Problem**: only the agy probe was ever recorded (docs/handoff/phase1-batch7-2026-11-25_12-02.md:2575, 2606). The claude/codex subcommands are unverified and may fail, or run a positional prompt until the 5-6 s timeout.
- **Action & Blast Radius**: keep only verified probes (about −40 lines).
- **Host Verification Command**: `for c in claude codex agy; do perl -e 'alarm 10; exec @ARGV' "$c" usage --json >/dev/null 2>&1; echo "$c exit=$?"; done`. A non-zero exit means that probe is dead.

### F22 [Cut] [static-inference] [novel] Micro-cuts outside the paused features
- **Location / Action**:
  - `api_provider.rs:89`: the `_fixture` param.
  - `evolution.rs:20`: `local_embedding`, zero callers.
  - `local_git.rs:243`: `--stat`, redundant next to `--numstat`.
  - Duplicate temp cleanup in `cli_provider.rs:641-645` and `hub_api.rs:3905-3907`.
  - Stale "Task 1/2" docs at `cli_provider.rs:817-820, 931`.
  - The misnamed test `endless_streaming_cli_fails_at_max_ceiling` (about :2659), which tests a silent turn.
  - `provider.rs:126-131`: a dead `rolling_summary` branch (spec:202). Keep it only if compaction writes the field.
  - Nit: `local_git.rs:39` has no timeout and no reap on a read error.
- About −30 production lines in total.

## Paused-Feature Cut Audit (D2)
| Feature | Reachability | Real use | Prod / test LOC delta | Recommendation |
|---|---|---|---|---|
| Council | `start_council` tool; `/councils` HTTP; UI | 0 (HANDOFF.md:87) | about −1.2k to −1.4k / −0.6k to −0.8k (UI estimated from about 55 grep hits) | Cut (F15); keep `blind_seats`/`ReviewMode` |
| Evolution | 7-day loop; HTTP; settings UI; prompt guidance | none recorded | about −0.6k / −0.25k | Cut distill/community (F16); relocate `redact_text`; decide skills separately |
| Triage | `dispatch_task` (live); `dispatch_remote` (Mesh); SCM inference | dispatch rare; `Eligible` unreachable | about −60 / −60 | Keep dispatch (fix F3); cut inference (F17) |
| Curation | memory tools (tools.rs:643-650); HTTP (http.rs:898) | reachable | 0 | Keep; fix F13 |
| Routing | pr_gate.rs:3754, 4749 | stub | −18 / −23 | Cut, or keep as a documented seam (F20) |
| Mesh (Slice 4) | `remote_ticket` (triage.rs:133-169) | not checked | −37 if Mesh is cut | Follow Slice 4 |

- **Anti-anchoring candidates:** F18, F19, F21, F22.
- **Over-defense probes:**
  - **Kept:** `Credentials` (single impl, the keyring test seam) and the `LivenessProbe` stub (the no-sleep tests that plan:154 needs).
  - **Unreachable:** the `--append-system-prompt` branch (F1 makes it live), `Eligible` (F17) and the metadata branch (F10).
  - **Stacked timeouts:** the API stacks 10 s connect, 60 s read and 300 s total; drop the total (F8). The CLI has one liveness layer plus one `MissingThread` rebuild.
  - **Vendor quirks:** agy `--sandbox` lives only in a dead arm (F19). The dsh overlay is required. Claude max-turns 100 is justified (HANDOFF.md:590).

## D1 Drift Ledger (slice-local)
| Original design (doc:line) | Current implementation (file:line) | Reason | Judgment |
|---|---|---|---|
| D41 no wall clock (spec:214-215) | CLI activity liveness (cli_provider.rs:742-1052); API `.timeout(300 s)` (api_provider.rs:125) | API predates D41 | CLI no drift; API 需回正 (F8) |
| D40 notebook every turn after system and brief (spec:210) | resumed Claude turns have no system context (cli_provider.rs:292-309) | not built, plus F1 | 需回正 |
| D40 `rolling_summary` unwritten (spec:202) | dead branch (provider.rs:126-131) | waits for compaction | no drift (pending) |
| D32/D40 quota fallback (spec:160, 196) | no typed quota error; usage display-only | Batch 9 | 需回正 (F5 first) |
| D40 model floors (spec:197) | nondeterministic `"default"` (F7) | none | 需回正 |
| D28 manager effort `high` (spec:147) | none for managers (hub_api.rs:3636-3644) | Batch 9 | 需回正 (F14) |
| D29 signed reports (spec:149) | council `BLIND_LABELS` live (council.rs:16) | paused, not removed | 需回正 → Cut (F15) |
| D48 reviewer sender (spec:264-268) | provider.rs:166-184; http.rs:708 | none | no drift |
| Principle 6 curation (spec:21) | curation.rs → store confirmation check | none | no drift (F13) |
| D25 embeddings (spec:125) | unused `local_embedding` (evolution.rs:20) | model not chosen | no drift (pending) |

## D3 and Agenda #22
- **Quota/429:**
  - API errors keep the HTTP status with a redacted 256-byte summary; CLI failures become `Transport` (F5).
  - There are no stacked retries and no automatic fallback, and usage is display-only.
  - Each exhausted vendor costs one manual model switch, and dispatch during a live manager turn costs one blind retry (F3).
- **Resume:**
  - `hub_delta` sends only undelivered messages, which preserves the prompt cache.
  - A `MissingThread` triggers exactly one replace-and-rebuild (cli_provider.rs:337-352).
  - A reply without a thread id becomes `Protocol` (:362-365).
  - Gap: F1.
- **Crash recovery:**
  - The four-step `go` handshake is at :678.
  - `ChildGuard` cancels and waits, and the supervisor escalates TERM then KILL (:1295-1322).
  - Temp files are cleaned twice (F22), and liveness kills stalled turns, so nothing piles up.
  - In-flight `hub_turns` rows after a daemon crash: Slice 4/5a.
- **Prompt boundaries:**
  - The brief is verified, escaped, delimited and capped; the snapshot is labeled as data.
  - Observations are only prefixed (F10).
  - The mandate is JSON-encoded as host data.
  - The Ticket basis must be a user message, so host text can't mint a mandate.
- **Agenda #22:**
  - **Present:** thread resume per (session, vendor), the `MissingThread` rebuild, managers without `CENTRAL_TOOLS`, a loopback per-turn bearer, and an existing (empty) agy `add_dirs` (cli_provider.rs:588).
  - **Blockers:**
    1. F1 (lost instructions).
    2. F2/F12 (capped repo view behind an empty scratch).
    3. F11 (4 MiB cap).
    4. F14 (a stall kills the manager).
    5. F5 (opaque quota).
    6. The repo-wide manager-turn lock: `BusyError` (runs.rs:732-737, 754-757) also gates other run operations (:1256, :1287, :1310). Exempt read-only roles.
    7. No signed-report channel (decision 29). It must also clear the 32 KiB `get_run` truncation and F23.
    8. One live turn per session.
  - **Proposed shape:**
    - The host makes a read-only detached snapshot of the baseline (`git worktree add --detach <sha>` from the mirror into `manager-scratch/<hash>/<vendor>/snapshot`, chmod read-only).
    - Expose it via `--add-dir`/`add_dirs`, and refresh it only when the SHA changes.
    - Non-overlap still holds, because the snapshot is host-owned and immutable.

## D7 — Batch 9 seam map
| New module | Moves (current lines) | Tests | Batch 9 hook |
|---|---|---|---|
| `cli_provider/argv.rs` | tool lists (22-45), `args_with_effort` (67-209), `claude_hub_max_turns` (211-225) | argv tests (about 1426-1560) | per-role tools, floors and effort (F14) |
| `cli_provider/conversation.rs` | `Conversation`, `prepare`/`reply_with_effort` (227-394), `format_prompt` (1324-1362) | `ledger_tests` (1742-2932) | per-turn preamble (F1), compaction, notebook, envelope (F10) |
| `cli_provider/launch.rs` | `SupervisedCli`, `prepare_launch` (454-629), transport (631-739), `ChildGuard` (1295-1322), `Cleanup` (1414-1424) | launch tests | per-role sandbox/cwd (F9), snapshot (Agenda #22), stderr drain (F4) |
| `cli_provider/liveness.rs` | `TurnBudgets` (742-815), probes (817-901), `Liveness` (951-1052), `collect_cli_lines` (1054-1080) | liveness tests | `StallPolicy` per role (F14) |
| `cli_provider/output.rs` | `CliOutputCollector` (1082-1293), missing-thread and usage parsers (1364-1412) | collector tests | typed `Quota`/`Auth` (F5), per-role budget (F11) |
| delete | `ClaimedCliProvider` (396-450) | none | none |

- **Other seams:**
  - `provider.rs::assemble` → `PromptParts {system, brief, notebook, summary, snapshot}`, shared by API and CLI turns.
  - `api_provider.rs` gains quota classification, effort passthrough, an explicit default model and an idle-only timeout.
  - `usage.rs` emits a `QuotaSignal`.
  - `triage.rs` returns a typed `Refusal`.
  - `routing.rs` becomes the D32 router if it is kept.
  - Core's repo-wide manager-turn lock must become role-aware before Task 3.

## Not Checked
- **Host checks:**
  - agy/dsh native tools and read confinement (F9);
  - real Claude `--resume` prompt semantics (F1);
  - claude/codex `usage --json` (F21);
  - more than 64 KiB of stderr with real CLIs (F4).
- **Windows:** CLI launch, `.cmd` shims, inherited stderr, and `repo_tools` path normalization (:150) were not exercised.
- **Estimates:** the UI share of the Council/Evolution cuts is estimated from grep counts (Slice 6).
- **Other slices:** internals beyond the cited anchors (Slices 2, 4, 5a, 5b), and daemon-crash recovery of `hub_turns`.
- **Tests:** inline tests were grep-only, and no build or tests were run.

VERDICT: REQUEST CHANGES