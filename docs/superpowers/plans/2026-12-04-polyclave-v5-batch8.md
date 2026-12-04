# Polyclave v5 — batch 8: one Hub per project, the manager escalation loop, and Hub-reviewed councils

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** make the Hub the single long-lived owner of a project, route a twice-failed review to the project's `manager` before the user, and have the Hub review every council's proposals before they reach the user.

**Architecture:** store-level invariants and migrations in `polyclave-store`; the gate and council state machines in `polyclave-hub`; new Hub/manager tools and routes in `polyclaved`. No UI work in this batch beyond what the proto change regenerates (the UI pass is last, decision 26).

**Tech Stack:** Rust (tokio, axum, rusqlite), `ts-rs` generated `proto.ts`.

**Spec:** `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`, decisions 21 and 22 (and 15, which 22 makes concrete). Roadmap: `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`.

- **Base:** `main` at `7f17e42` or later.
- **Dispatch (`NEXT.md`, user 2026-12-02):** each Task is one Run, `codex` / `gpt-6.1-terra` / `medium`, reviewed by one `agy` / `gemini-4-hydrogen-medium` Run. Ask the user before dispatching. If a vendor hits its quota, stop and ask.
- **Order:** Task 1 first (Tasks 2 and 3 look up "the project's Hub" through its function). Tasks 2 and 3 then run in parallel; they touch different files except `writer.rs` migrations, so Task 3 rebases onto Task 2 and takes the next `user_version`. Task 4 is the lead's live check.
- **Ticket paths:** `crates`, `bins`, `apps/polyclave-app/ui/src/generated/proto.ts`, `PLAN-ISSUES.md`.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; for proto changes `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` after regenerating, `tsc --noEmit` and `npm run build` under `apps/polyclave-app/ui`; `bash scripts/privacy-scan.sh` must print `clean`; native macOS and Windows CI on the merged head.

## Global Constraints

- Batch 3 Hard rules 1–6 and the Batch 5/6B added rules apply unchanged (`2026-12-01-polyclave-v5-batch6.md`, "Hard rules"): refusals state their cause; existing tests change only where a Task names the exact test, recorded in `PLAN-ISSUES.md` with old and new assertion.
- Migrations: next free `PRAGMA user_version` after the current highest in `crates/polyclave-store/src/writer.rs` (10 at `7f17e42`). Each migration is idempotent and runs inside the existing migration transaction. A table whose `CHECK` changes is rebuilt following `rebuild_pr_gates` (`crates/polyclave-store/src/stage2.rs:96`).
- Host notices to a Hub or manager use `store.hub_enqueue_external` (`source='host'`), never `hub_enqueue` (batch 7C).
- R1, Attempt isolation, the per-Ticket `max_runs` budget and the Pause switch are unchanged.
- Keep macOS-only code under `#[cfg(target_os = "macos")]`; build paths segment by segment (`docs/LESSONS.md` 34, 35).

## Lead decisions taken in this plan (detail level; the user may overrule)

1. **Duplicate Hubs merge into the oldest** (`created_at`, then `id`). The local database on 2026-12-03 had no duplicates, so this only protects other installs.
2. **`POST /api/sessions` for a repository that already has a Hub returns that Hub** with status 200 and does not rename it.
3. **Manager choice:** among the repository's `manager` sessions, the first (by `created_at`, `id`) whose vendor differs from the Run's Worker vendor and from every reviewer vendor of the gate; else the first manager; with no manager, the report goes straight to the Hub.
4. **One manager plan per gate.** If the review after the manager's fix still asks for changes, the gate escalates to the Hub, which tells the user. No second manager round.
5. **A Direction-level council always reaches the user**, with the Hub's review attached. A Detail-level council may be decided by the Hub, unless escalation reasons exist or the Hub sets `needs_user`.

## Review Focus

1. A database that already holds two Hubs for one repository, with Tickets, Runs and messages under both: after the migration everything is under one Hub and no row is lost (Task 1 test `migration_merges_duplicate_hubs`).
2. Two concurrent `POST /api/sessions` for the same repository produce one Hub (Task 1 test `concurrent_register_creates_one_hub`).
3. The reviewer's escalation report is malformed JSON twice: the gate still escalates, with a report built from the raw reviewer comments and marked `generated_by: "host_fallback"` (Task 2 test `escalation_report_falls_back_after_two_bad_replies`).
4. A manager calls `resolve_gate_escalation` for a gate it was not assigned, or twice: refused with the cause, gate unchanged (Task 2 test `manager_resolution_is_single_use_and_scoped`).
5. The daemon restarts while a gate waits for its manager: the gate stays `escalated` with its report and assignee, and the manager can still resolve it (Task 2 test `escalation_survives_restart`).

---

### Task 1: One Hub session per project

Commit `feat(store,daemon): one hub session per project and merge duplicate hubs`.

**Files:**
- Modify: `crates/polyclave-store/src/hub.rs` (new `project_hub`), `crates/polyclave-store/src/writer.rs` (migration), `bins/polyclaved/src/routes.rs:407-426` (`register`), `bins/polyclaved/src/hub_api/http.rs:1883` (`mesh_hub_session`).
- Test: `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces: `Store::project_hub(&self, repo_cwd: &str, name_if_new: &str) -> Result<(String /*session id*/, bool /*created*/)>`. `repo_cwd` is already canonical. One write transaction: return the existing `role='hub'` session for `repo_cwd`, else insert one with the `builtin-hub` profile exactly as `register` does today (insert the profile with `INSERT OR IGNORE` first) and append the `Inbox` change.
- Produces: unique index `idx_sessions_one_hub_per_repo ON sessions(repo_cwd) WHERE role = 'hub'`.

- [ ] **Step 1: Failing tests**
  - `project_hub_returns_the_same_session_for_one_repo`: two calls with the same repo give the same id; the second returns `created == false`; a different repo gives a new id.
  - `migration_merges_duplicate_hubs`: open a database at the previous `user_version` with hubs `h1` (older) and `h2` for `/r`; each has a Ticket, a Run, messages, a turn and a `hub_provider_threads` row; `h2` has a Run whose `request_id` equals one of `h1`'s. After `Store::open`: one Hub `h1`; every Ticket, Run, message and turn points at `h1`; the colliding Run's `request_id` is `"h2:" + old`; `h2`'s `hub_provider_threads` rows are gone; no other table lost a row; inserting a second hub for `/r` fails with a unique-constraint error.
  - `concurrent_register_creates_one_hub` (daemon): two `POST /api/sessions` for the same repo at once (barrier, no sleeps) both return 200 with the same `id`.
  - `mesh_dispatch_uses_the_project_hub`: a mesh `worker_run` for a repo that has a Hub records its Ticket and Run under that Hub; no session named the old mesh Hub name exists.
- [ ] **Step 2:** run them; they fail.
- [ ] **Step 3: Migration.** For every repo with more than one Hub: keep the oldest; repoint to it every column that references a Hub session — find them with `grep -n "REFERENCES sessions\|hub_session_id" crates/polyclave-store/src` (at `7f17e42`: `messages.session_id`, `turns.session_id`, `tickets.hub_session_id`, `runs.hub_session_id`, `remote_dispatch` and the `writer.rs` tables at lines 74, 305, 384) and the `hub_session_id` columns of stage 2–4 tables; prefix a colliding `runs.request_id` with `"<old hub id>:"`; delete the merged-away Hub's `hub_provider_threads` rows (its CLI threads rebuild from `messages`); delete the merged-away session; then create the unique index.
- [ ] **Step 4:** `register` calls `project_hub(repo, name)` and returns the session JSON it returns today. `mesh_hub_session` calls `project_hub(repo, "Hub")`; remove `MESH_HUB_SESSION_NAME` and its lookup.
- [ ] **Step 5:** gates pass; commit.

### Task 2: Revise limit 2, the reviewer's report and the manager loop

Commit `feat(hub,daemon): revise limit two, reviewer escalation report and manager fix loop`.

**Files:**
- Modify: `crates/polyclave-hub/src/pr_gate.rs` (constant at line 26, escalation at 1902-1917, `ReviewerExecutor` at 452), the host reviewer executor in `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/tools.rs` (new tool), `crates/polyclave-store/src/stage2.rs` and `writer.rs` (columns), `crates/polyclave-proto/src/dto.rs` (`PrGateDto` fields).
- Test: `crates/polyclave-hub/src/pr_gate.rs` tests, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces in `polyclave-proto`:
  ```rust
  pub struct EscalationOption { pub label: String, pub meaning: String, pub pros: String, pub cons: String }
  pub struct EscalationReport {
      pub what_happened: String,      // with exact evidence: file:line, SHAs, reviewer quotes
      pub why: String,                // cause, and which design assumption it exposes
      pub options: Vec<EscalationOption>, // 2..=3
      pub recommendation: String,     // which option and why, against the Ticket goal
      pub generated_by: String,       // "reviewer" | "host_fallback"
  }
  ```
  `PrGateDto` gains `escalation_report: Option<EscalationReport>`, `manager_session_id: Option<String>`, `manager_plan_used: bool`.
- Produces in `pr_gate.rs`:
  - `const MAX_REVISE_ROUNDS: u32 = 2;`
  - `ReviewerExecutor::write_escalation_report<'a>(&'a self, req: EscalationReportRequest) -> BoxFuture<'a, Result<EscalationReport>>`, where `EscalationReportRequest { spec: ReviewerSpec, gate_id, base_sha, head_sha, range_overview: String, review_history: Vec<String> /* every round's revise comments, oldest first */, ticket_goal: String }`. Same blind rules as a review: no Worker self-report text.
  - `pub fn assign_manager(store: &Store, gate: &PrGateDto, worker_vendor: Vendor, reviewer_vendors: &[Vendor]) -> Result<Option<String>>` (lead decision 3).
  - `pub async fn continue_gate_with_manager_plan(deps: &PrGateDeps, gate_id: &str, plan: &str) -> Result<PrGateDto>`: runs one `WorkerReviseExecutor::revise_pr(gate, plan)` round, then the same review loop. To make this possible, persist the admitted `RunPrGateRequest` as `request_json` on the gate at admission (derive `Serialize`/`Deserialize` on `RunPrGateRequest` and `ReviewerSpec`), and move the body of the review loop (`pr_gate.rs:1672` onward) into `async fn review_loop(deps: &PrGateDeps, req: &RunPrGateRequest, gate: PrGateDto) -> Result<PrGateDto>` that both entry points call.
- Produces in `tools.rs`: `pub(super) fn role_tool_list(role: &str) -> Vec<Value>` = `tool_list(role == "hub")` plus, for `"manager"`, the tool below. Switch the call sites at `hub_api.rs:2556`, `tools.rs:49`, `tools.rs:360`, `http.rs:91` to it; `tool_list` and its existing tests stay unchanged.
- Manager tool `resolve_gate_escalation`, input `{ gate_id: string, decision: "fix" | "needs_user", plan: string, reason: string }` (`plan` required for `fix`, `reason` for `needs_user`).

- [ ] **Step 1: Failing tests** (fakes for reviewer and Worker, as the existing gate tests do):
  - `revise_limit_is_two`: a reviewer that always returns `Revise` gets exactly 3 reviews and 2 revise rounds, then the gate is `escalated` with `escalation_report.generated_by == "reviewer"` and 2–3 options.
  - `escalation_report_falls_back_after_two_bad_replies`: `write_escalation_report` returns invalid output twice; the gate escalates with `generated_by == "host_fallback"`, `what_happened` containing every round's comments.
  - `escalation_goes_to_the_chosen_manager`: managers `m-codex` (older) and `m-claude`; Worker `codex`, reviewer `agy`; `manager_session_id == "m-claude"` and that session has one queued `source='host'` message containing the gate id and the four report sections. With no manager, the Hub gets that message instead.
  - `manager_fix_runs_one_more_round`: the manager calls `resolve_gate_escalation(fix)`; one `revise_pr` call receives the plan text; review approves; the gate proceeds as an approved gate does today (`awaiting_human_approval` in `human` mode).
  - `manager_fix_that_fails_escalates_to_hub`: as above but the review still asks for changes; the gate is `escalated`, `manager_plan_used == true`, the Hub has a host notice naming the gate, the manager and the remaining problem; no further `revise_pr` call.
  - `manager_needs_user_notifies_hub`: `needs_user` puts a host notice on the Hub containing the report and the manager's reason; gate stays `escalated`.
  - `manager_resolution_is_single_use_and_scoped`: a Hub caller, another manager, a second call, an unknown gate, and `fix` without `plan` each get a refusal that names its cause; the gate does not change.
  - `escalation_survives_restart`: after reopening the store, the gate keeps `escalated`, its report and its manager, and `resolve_gate_escalation(fix)` still works.
- [ ] **Step 2:** run them; they fail.
- [ ] **Step 3:** implement the interfaces above. Store columns via `ALTER TABLE pr_gates ADD COLUMN`: `request_json TEXT`, `escalation_report_json TEXT`, `manager_session_id TEXT`, `manager_plan_used INTEGER NOT NULL DEFAULT 0`. The report request retries invalid output at most twice (`MAX_SCHEMA_RETRIES` in `council.rs` is the pattern). The host reviewer executor's prompt asks for exactly the `EscalationReport` JSON and repeats the reviewer data boundary in `REVIEWER_SYSTEM_PROMPT`. `resolve_gate_escalation(fix)` returns at once and runs `continue_gate_with_manager_plan` in the background like `run_pr_gate`.
- [ ] **Step 4:** existing tests that assert 3 revise rounds: change only the round count, list each in `PLAN-ISSUES.md` with old and new assertion (this line authorizes it).
- [ ] **Step 5:** regenerate `proto.ts`; gates pass; commit.

### Task 3: The Hub reviews council proposals before the user sees them

Commit `feat(hub,daemon): councils wait for the hub's review before the user`.

**Files:**
- Modify: `crates/polyclave-hub/src/council.rs:529-549` and `format_blind_summary` (277), `crates/polyclave-store/src/stage2.rs` (councils table at 149), `writer.rs`, `crates/polyclave-proto/src/dto.rs:547` (`CouncilStatus`, `CouncilDto`), `bins/polyclaved/src/hub_api/tools.rs` (new Hub tool).
- Test: `council.rs` tests, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- `CouncilStatus::AwaitingHub` (serialized `awaiting_hub`). Rebuild `councils` with the new status in its `CHECK` and two new columns: `hub_session_id TEXT`, `hub_review_json TEXT`.
- `CouncilDto` gains `hub_review: Option<HubCouncilReview>`, with `pub struct HubCouncilReview { pub assessment: String /* per label */, pub recommended_label: String, pub needs_user: bool, pub reason: String }`.
- Hub tool `review_council`, input `{ council_id, assessment, recommended_label, needs_user: boolean, reason }`, Hub role only, only for a council in `awaiting_hub` whose `hub_session_id` is the caller.
- `pub fn apply_hub_review(store: &Store, council_id: &str, hub_session: &str, review: HubCouncilReview) -> Result<CouncilDto>` in `council.rs`.

- [ ] **Step 1: Failing tests:**
  - `council_waits_for_hub_review`: a Detail council with no escalation reasons ends `awaiting_hub` (no longer auto-decided) and the Hub has one host message with the blind proposals; no vendor or model name appears in it.
  - `hub_decides_detail_council`: `review_council(needs_user=false, recommended_label="方案乙")` on a Detail council with no escalation reasons ends `decided` with `chosen_label == "方案乙"` and the review stored.
  - `direction_council_always_reaches_user`: the same call on a Direction council ends `awaiting_user` with the review stored; the user's existing `POST /api/councils/{id}/resolve` still decides it.
  - `escalated_detail_council_reaches_user`: Detail with escalation reasons, or `needs_user=true`, ends `awaiting_user`.
  - `review_council_is_scoped`: another Hub, a manager, an unknown label, and a council not in `awaiting_hub` each get a refusal that names its cause.
- [ ] **Step 2:** run them; they fail.
- [ ] **Step 3:** implement. `start_council` stores `hub_session_id`; when proposals are complete it sets `awaiting_hub` and sends `format_blind_summary` plus the instruction "review each proposal, recommend one label, and say whether the user must decide" to the Hub. With no `hub_session_id` (a council started outside a Hub), keep today's behavior. Update the `start_council` tool description in `tools.rs:686` to match.
- [ ] **Step 4:** existing tests that assert a Detail council auto-decides (`council.rs:811` and any like it): change them to call `apply_hub_review` first; record each in `PLAN-ISSUES.md` (this line authorizes it).
- [ ] **Step 5:** regenerate `proto.ts`; gates pass; commit.

### Task 4: Lead live check

On the rebuilt local daemon, with fixtures under `/tmp/polyclave-hc/batch8/`:
1. Register the same repository twice in the browser: one Hub.
2. A `local_only` gate on a scratch repository with a fake reviewer that always asks for changes and one `manager`: two revise rounds, a four-part report in the manager's queue, the manager's `fix` runs one more round.
3. A Detail council from the Hub: it waits for the Hub's review, then decides; a Direction council reaches the user with the Hub's review.

Report in `HANDOFF.md` in the standard format, with screenshots and measurements in `handcheck/batch8/`. Then stop every host and fake you started.
