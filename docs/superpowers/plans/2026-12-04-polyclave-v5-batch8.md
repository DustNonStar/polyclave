# Polyclave v5 — batch 8: one Hub per project, model-vendor heterogeneity, revise limit two with the reviewer's report

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** lay the three foundations the design-phase work (batches 9–12) builds on: one long-lived Hub per project, "heterogeneous" decided by model vendor instead of CLI tool, and a revise limit of two that ends in a signed four-part report sent through a single problem-routing function.

**Architecture:** store invariants and migrations in `polyclave-store`; the model-vendor table in `polyclave-proto`; the gate state machine in `polyclave-hub`; routes and tools in `polyclaved`. The routing function is introduced now with only its final fallback (the Hub); batch 11 fills in owners, the priority list and quota fallback without changing its callers.

**Tech Stack:** Rust (tokio, axum, rusqlite), `ts-rs` generated `proto.ts`.

**Spec:** `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` — decisions 21, 22, 27, 33, 36 and section 4.7.1. Roadmap: `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`.

- **Base:** `main` at the commit that adds this file, or later.
- **Dispatch (`NEXT.md`, user 2026-12-02):** each Task is one Run, `codex` / `gpt-6.1-terra` / `medium`, reviewed by one `agy` / `gemini-4-hydrogen-medium` Run. Ask the user before dispatching. If a vendor hits its quota, stop and ask.
- **Order:** Task 1 and Task 2 are independent and may run in parallel. Task 3 starts after Task 2 is merged (its report reviewer must be heterogeneous by model vendor). Task 4 is the lead's live check. Each Task takes the next free `PRAGMA user_version`; the later-merged Task rebases and renumbers.
- **Ticket paths:** `crates`, `bins`, `apps/polyclave-app/ui/src/generated/proto.ts`, `PLAN-ISSUES.md`.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; for proto changes regenerate and `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`, then `tsc --noEmit` and `npm run build` under `apps/polyclave-app/ui`; `bash scripts/privacy-scan.sh` must print `clean`; native macOS and Windows CI on the merged head.

## Global Constraints

- Batch 3 Hard rules 1–6 and the Batch 5/6B added rules apply unchanged (`2026-12-01-polyclave-v5-batch6.md`, "Hard rules"): a refusal states its cause; an existing test changes only where a Task names it, recorded in `PLAN-ISSUES.md` with old and new assertion.
- Migrations: the next free `PRAGMA user_version` after the highest in `crates/polyclave-store/src/writer.rs` (10 at `7f17e42`); idempotent; inside the existing migration transaction. A table whose `CHECK` changes is rebuilt as `rebuild_pr_gates` does (`crates/polyclave-store/src/stage2.rs:96`).
- Host notices to a Hub or manager use `store.hub_enqueue_external` (`source='host'`), never `hub_enqueue` (batch 7C).
- R1, Attempt isolation, the Ticket `max_runs` budget and Pause are unchanged.
- Every AI agent adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38); never invent an address.
- macOS-only code under `#[cfg(target_os = "macos")]`; build paths segment by segment (`docs/LESSONS.md` 34, 35).

## Lead decisions taken in this plan (detail level; the user may overrule)

1. **Duplicate Hubs merge into the oldest** (`created_at`, then `id`). The local database on 2026-12-03 had none, so this protects other installs only.
2. **`POST /api/sessions` for a repository that already has a Hub returns that Hub** (200), without renaming it.
3. **Unknown model → vendor `other`, and `other` is never heterogeneous** to anything, including another `other` (decision 36: refuse rather than allow).
4. **Until batch 11, the routing function returns the Hub.** The report and the routing record are stored now, so batch 11 changes only the function body.
5. **The escalation report is written by a reviewer that already reviewed this gate** (the first selected reviewer of the last round), so it has the context; it never sees the Worker's self-report.

## Review Focus

1. A database with two Hubs for one repository, each holding Tickets, Runs, messages and turns: after migration everything is under one Hub and no row is lost (Task 1 `migration_merges_duplicate_hubs`).
2. Two concurrent `POST /api/sessions` for one repository: one Hub (Task 1 `concurrent_register_creates_one_hub`).
3. A Claude Code Worker and an `agy` reviewer running `claude-opus-5.5`: refused as not heterogeneous (Task 2 `agy_claude_model_is_not_heterogeneous_to_claude_worker`).
4. The reviewer returns malformed report JSON twice: the gate still escalates, with a host-built report marked `generated_by: "host_fallback"` (Task 3 `escalation_report_falls_back_after_two_bad_replies`).
5. The daemon restarts after the escalation: the report and its routing record survive and are readable (Task 3 `escalation_report_survives_restart`).

---

### Task 1: One Hub session per project

Commit `feat(store,daemon): one hub session per project and merge duplicate hubs`.

**Files:**
- Modify: `crates/polyclave-store/src/hub.rs` (new `project_hub`), `crates/polyclave-store/src/writer.rs` (migration), `bins/polyclaved/src/routes.rs` (`register`, around line 407), `bins/polyclaved/src/hub_api/http.rs` (`mesh_hub_session`, around line 1883).
- Test: `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces: `Store::project_hub(&self, repo_cwd: &str, name_if_new: &str) -> Result<(String /*session id*/, bool /*created*/)>`. `repo_cwd` is canonical. One write transaction: return the `role='hub'` session for `repo_cwd`, else insert one with the `builtin-hub` profile exactly as `register` does today (profile via `INSERT OR IGNORE` first) and append the `Inbox` change.
- Produces: `CREATE UNIQUE INDEX idx_sessions_one_hub_per_repo ON sessions(repo_cwd) WHERE role = 'hub'`.

- [ ] **Step 1: Failing tests**
  - `project_hub_returns_the_same_session_for_one_repo`: two calls, same repo → same id, second `created == false`; another repo → new id.
  - `migration_merges_duplicate_hubs`: a database at the previous `user_version` with hubs `h1` (older) and `h2` for `/r`, each with a Ticket, a Run, messages, a turn and a `hub_provider_threads` row; `h2` has a Run whose `request_id` equals one of `h1`'s. After `Store::open`: one Hub `h1`; every Ticket, Run, message and turn points at `h1`; the colliding Run's `request_id` is `"h2:" + old`; `h2`'s `hub_provider_threads` rows are gone; no other table lost a row; inserting a second hub for `/r` fails on the unique index.
  - `concurrent_register_creates_one_hub` (daemon): two `POST /api/sessions` for the same repo behind a barrier (no sleeps) both return 200 with the same `id`.
  - `mesh_dispatch_uses_the_project_hub`: a mesh `worker_run` for a repo with a Hub records its Ticket and Run under that Hub; no separate mesh Hub session exists.
- [ ] **Step 2:** run; they fail.
- [ ] **Step 3: Migration.** Per repo with more than one Hub: keep the oldest; repoint every column that references a Hub session (find them with `grep -n "REFERENCES sessions\|hub_session_id" crates/polyclave-store/src`; at `7f17e42`: `messages.session_id`, `turns.session_id`, `tickets.hub_session_id`, `runs.hub_session_id`, `remote_dispatch`, the `writer.rs` tables near lines 74, 305 and 384, and the `hub_session_id` columns of stage 2–4 tables); prefix a colliding `runs.request_id` with `"<old hub id>:"`; delete the merged-away Hub's `hub_provider_threads` rows (threads rebuild from `messages`); delete the merged-away session; create the unique index.
- [ ] **Step 4:** `register` calls `project_hub(repo, name)` and returns the same JSON as today. `mesh_hub_session` calls `project_hub(repo, "Hub")`; remove `MESH_HUB_SESSION_NAME` and its lookup.
- [ ] **Step 5:** gates pass; commit.

### Task 2: Heterogeneity by model vendor

Commit `feat(proto,hub): decide heterogeneous reviewers by model vendor`.

**Files:**
- Create: `crates/polyclave-proto/src/model_vendor.rs`.
- Modify: `crates/polyclave-proto/src/lib.rs` (export), `crates/polyclave-hub/src/pr_gate.rs` (`is_distinct_reviewer` at line 971, its two callers near 1275 and 1287, `lookup_author_launch` at 926).
- Test: `crates/polyclave-proto/src/model_vendor.rs` unit tests, `crates/polyclave-hub/src/pr_gate.rs` tests.

**Interfaces:**
- Produces in `polyclave-proto`:
  ```rust
  #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
  #[serde(rename_all = "snake_case")]
  pub enum ModelVendor { Openai, Anthropic, Google, Deepseek, Minimax, Other }
  pub fn model_vendor(cli: Vendor, model: &str) -> ModelVendor;
  pub fn is_heterogeneous(a: ModelVendor, b: ModelVendor) -> bool; // a != b && neither is Other
  ```
- Mapping (case-insensitive, on the model id after `normalize_reviewer_model`):
  - prefix `gpt-`, `o1`, `o3`, `o4`, `sol` → `Openai`; prefix `claude-`, or containing `opus` / `sonnet` / `haiku` → `Anthropic`; prefix `gemini-` → `Google`; prefix `deepseek` → `Deepseek`; prefix `minimax` → `Minimax`.
  - model `default` (or empty): `codex` → `Openai`, `claude` → `Anthropic`, `agy` → `Google`, `dsh` → `Deepseek`.
  - anything else → `Other`.
- Produces in `pr_gate.rs`: `fn is_distinct_reviewer(spec: &ReviewerSpec, author: ModelVendor) -> bool { is_heterogeneous(model_vendor(spec.vendor, &spec.model), author) }`, with `author = model_vendor(run.vendor, run.model or "default")` from `lookup_author_launch`.

- [ ] **Step 1: Failing tests**
  - `model_vendor_maps_known_models`: `(Agy, "claude-opus-5.5") → Anthropic`, `(Agy, "gemini-4-neon-medium") → Google`, `(Agy, "default") → Google`, `(Codex, "gpt-6.1-terra") → Openai`, `(Claude, "default") → Anthropic`, `(Dsh, "deepseek-v4.1-flash") → Deepseek`, `(Codex, "mystery-1") → Other`.
  - `other_is_never_heterogeneous`: `is_heterogeneous(Other, Other) == false`, `is_heterogeneous(Other, Google) == false`.
  - `agy_claude_model_is_not_heterogeneous_to_claude_worker`: a Run by `claude`/`default`, reviewer `agy`/`claude-opus-5.5`, `DailyHeterogeneous` → admission refused with `Error::ReviewerVendor`.
  - `agy_gemini_reviews_claude_worker`: same Run, reviewer `agy`/`gemini-4-hydrogen-medium` → admitted.
- [ ] **Step 2:** run; they fail.
- [ ] **Step 3:** implement as above. The refusal text for `ReviewerVendor` names the author's model vendor and each refused reviewer's model vendor.
- [ ] **Step 4:** regenerate `proto.ts`; gates pass; commit.

### Task 3: Revise limit two, the reviewer's signed report, and the routing function

Commit `feat(hub,store): revise limit two with a signed escalation report and problem routing`.

**Files:**
- Modify: `crates/polyclave-hub/src/pr_gate.rs` (constant at line 26; escalation near 1902-1917; `ReviewerExecutor` at 452), the host reviewer executor in `bins/polyclaved/src/hub_api.rs`, `crates/polyclave-store/src/stage2.rs` and `writer.rs`, `crates/polyclave-proto/src/dto.rs` (`PrGateDto`).
- Create: `crates/polyclave-hub/src/routing.rs`.
- Test: `crates/polyclave-hub/src/pr_gate.rs` tests, `crates/polyclave-hub/src/routing.rs` tests.

**Interfaces:**
- Produces in `polyclave-proto`:
  ```rust
  pub struct EscalationOption { pub label: String, pub meaning: String, pub pros: String, pub cons: String }
  pub struct EscalationReport {
      pub what_happened: String,          // with exact evidence: file:line, SHAs, reviewer quotes
      pub why: String,                    // cause, and which design assumption it exposes
      pub options: Vec<EscalationOption>, // 2..=3
      pub recommendation: String,         // which option and why, against the Ticket goal
      pub author_model_vendor: ModelVendor,
      pub author_model: String,
      pub generated_by: String,           // "reviewer" | "host_fallback"
  }
  pub enum RouteTarget { Manager { session_id: String, reason: String }, Hub { session_id: String } }
  ```
  `PrGateDto` gains `escalation_report: Option<EscalationReport>` and `escalation_route: Option<RouteTarget>`.
- Produces in `pr_gate.rs`:
  - `const MAX_REVISE_ROUNDS: u32 = 2;`
  - `ReviewerExecutor::write_escalation_report<'a>(&'a self, req: EscalationReportRequest) -> BoxFuture<'a, Result<EscalationReport>>`, where `EscalationReportRequest { spec: ReviewerSpec, gate_id: String, base_sha: String, head_sha: String, range_overview: String, review_history: Vec<String> /* each round's revise comments, oldest first */, ticket_goal: String }`. Same data boundary as `REVIEWER_SYSTEM_PROMPT`; no Worker self-report text.
- Produces in `routing.rs`: `pub fn route_problem(store: &Store, project_repo: &str, hub_session_id: &str, decision_ids: &[String], worker: ModelVendor) -> Result<RouteTarget>`. In this batch it always returns `RouteTarget::Hub { session_id: hub_session_id }`; its doc comment states the batch 11 order (primary owner → secondary owner → priority list, skipping the Worker's model vendor and unavailable quota → Hub).

- [ ] **Step 1: Failing tests** (fake reviewer and Worker, as the existing gate tests do):
  - `revise_limit_is_two`: a reviewer that always returns `Revise` gets exactly 3 reviews and 2 revise rounds; the gate ends `escalated` with `escalation_report.generated_by == "reviewer"`, 2–3 options, the author fields set from the reviewer spec.
  - `escalation_report_falls_back_after_two_bad_replies`: `write_escalation_report` returns invalid output twice; the gate escalates with `generated_by == "host_fallback"` and `what_happened` containing every round's comments.
  - `escalation_routes_through_route_problem`: `escalation_route == Hub { session_id }` and the Hub has one queued `source='host'` message containing the gate id and the four report sections, each under its own heading.
  - `escalation_report_survives_restart`: after reopening the store the gate keeps its report and route.
  - `route_problem_returns_hub_until_batch_11`: unit test on `routing.rs`.
- [ ] **Step 2:** run; they fail.
- [ ] **Step 3:** implement. Store columns via `ALTER TABLE pr_gates ADD COLUMN escalation_report_json TEXT` and `escalation_route_json TEXT`. Invalid report output is retried at most twice (`MAX_SCHEMA_RETRIES` in `council.rs` is the pattern). The host reviewer prompt asks for exactly the `EscalationReport` JSON (without the author fields, which the host fills in).
- [ ] **Step 4:** existing tests that assert 3 revise rounds: change only the round count, and list each in `PLAN-ISSUES.md` with old and new assertion (this line authorizes it).
- [ ] **Step 5:** regenerate `proto.ts`; gates pass; commit.

### Task 4: Lead live check

On the rebuilt local daemon, fixtures under `/tmp/polyclave-hc/batch8/`:
1. Register the same repository twice in the browser: one Hub.
2. A `local_only` gate on a scratch repository whose Worker is Claude Code: an `agy` reviewer on `claude-opus-5.5` is refused with a reason naming both model vendors; `agy` on `gemini-4-hydrogen-medium` is accepted.
3. With a fake reviewer that always asks for changes: two revise rounds, then a four-part report in the Hub's queue.

Report in `HANDOFF.md` in the standard format, screenshots and measurements in `handcheck/batch8/`. Stop every host and fake you started.
