# Polyclave v5 — batch 9: manager foundation, model floors, long sessions (compaction, notebook, Hub fallback), wider permissions, and deep-research runtime

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** build the complete `manager` foundation and long-session infrastructure that batches 10–12 (design phase, problem routing, milestone audits) build on: one manager per project and model vendor, enforced model floors, shared Hub/manager notebook + context compaction + Hub quota fallback, wider sandboxed manager permissions with web logging, and unlimited/liveness-monitored deep-research turns.

**Architecture:** store tables and migrations in `polyclave-store`; unified model-tier / model-vendor lookup and DTOs in `polyclave-proto`; compaction, notebook tools, Hub fallback, web/scratch tools, and background liveness runtime in `polyclave-hub` & `polyclave-adapters`; HTTP settings/session endpoints and wiring in `polyclaved`.

**Tech Stack:** Rust (tokio, axum, rusqlite with bundled FTS5), `ts-rs` generated `proto.ts`.

**Spec:** `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md` — decisions 27, 28, 39, 40 and sections 4.7.2, 4.7.3, 4.7.6. Roadmap: `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`.

- **Base:** `main` at the commit that adds this file, or later (`PRAGMA user_version = 11` from batch 8).
- **Dispatch (`NEXT.md`, user 2026-12-07):** each Task is one Run, `codex` / `gpt-6.1-terra` / effort `medium` (run the 5-question adversarial self-review from `docs/LESSONS.md` lesson 18 before `commit_and_stage`), reviewed by one `agy` / `gemini-4-hydrogen-medium` Run. The lead stays `dsh-cli` / default. Ask the user before dispatching. If codex hits its quota, stop and ask; do not switch vendors on your own.
- **Order:** Task 1 and Task 2 are independent and may run in parallel. Task 3 starts after Task 1 is merged (it binds scratch/web permissions and deep-research runtime to `manager_profiles`). Task 4 is the lead's live check. Each Task that migrates SQLite takes the next free `PRAGMA user_version` (starting at 12); the later-merged Task rebases and renumbers.
- **Ticket paths:** `crates`, `bins`, `apps/polyclave-app/ui/src/generated/proto.ts`, `PLAN-ISSUES.md`.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --offline --workspace --all-targets -- -D warnings`, `cargo test --locked --offline --workspace`; for proto changes regenerate and `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts`, then `tsc --noEmit` and `npm run build` under `apps/polyclave-app/ui`; `bash scripts/privacy-scan.sh` must print `clean`; native macOS and Windows CI on the merged head.

## Global Constraints

- Batch 3 Hard rules 1–6 and Batch 5/6B/8 rules apply unchanged: every refusal states its exact cause; an existing test changes only where a Task names it, recorded in `PLAN-ISSUES.md` with old and new assertion.
- Migrations: take the next free `PRAGMA user_version` after the highest in `crates/polyclave-store/src/writer.rs` (11 at batch 8 merge); idempotent; inside the existing migration transaction. Any existing test that pins `user_version == 11` is authorized to bump to the new version (record in `PLAN-ISSUES.md`).
- Host notices to a Hub or manager use `store.hub_enqueue_external` (`source='host'`), never `hub_enqueue`.
- R1, Attempt isolation, Ticket `max_runs` budget, Pause, and Hub no-network invariant are unchanged.
- Every AI agent adds its own `Co-authored-by:` trailer with its vendor's official identity (spec decision 38); never invent an address.
- macOS-only code under `#[cfg(target_os = "macos")]`; build paths segment by segment (`docs/LESSONS.md` 34, 35).

## Lead decisions taken in this plan (detail level; the user may overrule)

1. **Single `model_tiers` source of truth.** Built-in rows live in `polyclave-proto` (merging with `model_vendor()`), and user-added rows live in SQLite `model_tiers` (`source = 'user'`). Lookup checks user rows first (longest/exact pattern match), then built-in rows, then CLI default fallback (only for vendor identification; unknown models are always refused as managers/Hub).
2. **Project key before batch 13.** Until batch 13 computes `project_id`, `manager_profiles.project_id` stores the canonical `repo_cwd` (same key `sessions.repo_cwd` and `idx_sessions_one_hub_per_repo` use). Batch 13 migrates both together.
3. **Default priority list for Hub fallback.** If `model_priority` has no user-configured rows yet, Hub fallback derives a default ordered list from enabled `provider_profiles` filtered through Decision 39 floors (never falling back to a below-floor model).
4. **Compaction token estimation.** Use deterministic character-based estimation (`chars / 4` plus per-message overhead) against a configurable model context-window table so compaction triggers are 100% deterministic in offline tests without external tokenizer downloads.
5. **Manager Seatbelt & Windows fail-closed.** On macOS, `scratch_run` runs under a dedicated Seatbelt profile allowing writes only to `<state-dir>/manager-scratch/<project-hash>/<model-vendor>/`, the vendor's isolated home, and state `tmp`, allowing network, and denying Keychain and `~/.ssh` reads. On Windows, `scratch_run` returns a clear policy refusal until a Windows sandbox exists.

## Review Focus

1. Model floor enforcement across all 4 vendors + unknown models (OpenAI Astra/Sol/Luna vs lower; Anthropic Fable/Opus/Sonnet vs Haiku; Google Carbon/Neon vs Hydrogen; DeepSeek flash/pro; unknown refused with reason).
2. Compaction & rebuild: no message row is ever deleted; rebuild after compaction sends notebook + latest summary + only post-summary messages; a summary missing a fixed section is refused, retried once, and falls back to the previous summary with a user notice.
3. Notebook isolation & concurrency: stale `expected_version` and >8000 char writes are refused; the Hub cannot read a manager's notebook.
4. Hub model fallback: a quota error switches once to the next allowed model, writes one `source='host'` message naming old/new model and reason, and respects the auto-switch toggle.
5. Manager sandbox & runtime: `scratch_run` positive + negative controls (cannot write outside scratch or read `~/.ssh`); Hub turns still have no network; an unlimited manager turn is not killed at 600 s; a stalled turn reports once after the liveness window.

---

### Task 1: Model tiers and per-vendor managers (`model_tiers`, `manager_profiles`)

Commit `feat(proto,store,daemon): add model tiers with floor enforcement and per-vendor managers`.

**Files:**
- Modify: `crates/polyclave-proto/src/model_vendor.rs`, `crates/polyclave-proto/src/dto.rs`, `crates/polyclave-proto/src/lib.rs`.
- Create: `crates/polyclave-store/src/managers.rs`.
- Modify: `crates/polyclave-store/src/lib.rs`, `crates/polyclave-store/src/writer.rs` (migration to next `user_version`), `bins/polyclaved/src/hub_api/http.rs`, `bins/polyclaved/src/routes.rs`.
- Test: `crates/polyclave-proto/src/model_vendor.rs`, `crates/polyclave-store/tests/store.rs`, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces in `polyclave-proto`:
  - `ModelTierEntry { model_pattern, model_vendor, tier: u8, manager_allowed: bool, manager_default: bool, source: String }`
  - `builtin_model_tiers() -> &'static [ModelTierEntry]` implementing Decision 39:
    - OpenAI: Astra (1), Sol (2, default), Luna (3) allowed; lower OpenAI patterns disallowed.
    - Anthropic: Fable (1), Opus (2, default), Sonnet (3) allowed; Haiku (4) disallowed.
    - Google: Carbon (1), Neon (2, default) allowed; Hydrogen (3) disallowed as manager (still valid for Worker/Reviewer).
    - DeepSeek: flash / v4.1-flash (1, default), pro / v4-pro (1) allowed.
    - MiniMax: deferred (not manager-allowed yet).
  - `check_manager_model_allowed(cli: Option<Vendor>, model: &str, user_tiers: &[ModelTierEntry]) -> Result<ModelTierEntry, String>` (explicit refusal reason naming model, vendor, and floor; unknown models refused).
  - `ManagerProfileDto` and HTTP request/response DTOs.
- Produces in `polyclave-store`:
  - Table `model_tiers (model_pattern TEXT PRIMARY KEY, model_vendor TEXT NOT NULL, tier INTEGER NOT NULL, manager_allowed INTEGER NOT NULL, manager_default INTEGER NOT NULL, source TEXT NOT NULL CHECK (source IN ('builtin', 'user')))`
  - Table `manager_profiles (project_id TEXT NOT NULL, model_vendor TEXT NOT NULL, session_id TEXT NOT NULL UNIQUE REFERENCES sessions(id), profile_id TEXT NOT NULL REFERENCES provider_profiles(id), model TEXT NOT NULL, reasoning_effort TEXT NOT NULL DEFAULT 'high', enabled INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL, PRIMARY KEY (project_id, model_vendor))`
  - Store methods: `upsert_manager_profile`, `set_manager_enabled`, `list_manager_profiles`, `list_model_tiers`, `upsert_user_model_tier`.
  - When creating a manager with no explicit model, pick the vendor's `manager_default` model and `reasoning_effort = "high"`; create its bound `role='manager'` session atomically. Supports both CLI and OpenAI-compatible API profiles (e.g. DeepSeek).
- Produces in `polyclaved`:
  - `GET/PUT /api/settings/managers` (add/update/enable/disable per-project manager, enforcing floors with 400/409 + clear cause).
  - `GET/POST /api/settings/model-tiers` (list built-in + user tiers; add user tier row).

- [ ] **Step 1: Failing tests**
  - OpenAI Luna/Sol/Astra accepted; lower OpenAI model refused with reason.
  - Anthropic Fable/Opus/Sonnet accepted; Haiku refused with reason.
  - Google Carbon/Neon accepted; Hydrogen refused as manager with reason.
  - DeepSeek flash and pro both accepted; unknown model refused with reason.
  - Creating a manager without an explicit model gets the vendor default (`Sol`, `Opus`, `Neon`, `flash`) and effort `high`.
  - Adding a user `model_tiers` row allows a newly declared model to be used as a manager.
  - Unique `(project_id, model_vendor)` enforced; enable/disable persists across reopen; API-profile manager (DeepSeek) supported.
- [ ] **Step 2:** implement; regenerate `proto.ts`; record any `user_version` test updates in `PLAN-ISSUES.md`.
- [ ] **Step 3:** gates pass; commit.

---

### Task 2: Long sessions — notebook, context compaction, and Hub model fallback (Decision 40)

Commit `feat(store,hub,daemon): add session notebooks, context compaction, and hub model fallback`.

**Files:**
- Create: `crates/polyclave-store/src/long_session.rs`, `crates/polyclave-hub/src/compaction.rs`.
- Modify: `crates/polyclave-store/src/lib.rs`, `crates/polyclave-store/src/writer.rs`, `crates/polyclave-store/src/hub.rs` (`hub_delta`), `crates/polyclave-proto/src/dto.rs`, `crates/polyclave-hub/src/provider.rs`, `crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-hub/src/tools.rs`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`.
- Test: `crates/polyclave-store/tests/store.rs`, `crates/polyclave-hub/src/compaction.rs`, `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces in `polyclave-store`:
  - `session_notebooks (session_id TEXT PRIMARY KEY REFERENCES sessions(id), body_markdown TEXT NOT NULL, char_limit INTEGER NOT NULL DEFAULT 8000, version INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL)`
  - `notebook_revisions (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL REFERENCES sessions(id), version INTEGER NOT NULL, body_markdown TEXT NOT NULL, author TEXT NOT NULL, turn_id INTEGER REFERENCES turns(id), created_at TEXT NOT NULL, UNIQUE(session_id, version))`
  - `hub_summaries (id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL REFERENCES sessions(id), version INTEGER NOT NULL, covers_through_msg_id INTEGER NOT NULL, body_markdown TEXT NOT NULL, written_by_vendor TEXT NOT NULL, written_by_model TEXT NOT NULL, turn_id INTEGER REFERENCES turns(id), created_at TEXT NOT NULL, UNIQUE(session_id, version))`
  - `messages_fts` virtual FTS5 table (+ sync triggers) for `search_session_history({ query, limit? })` scoped strictly to the calling `session_id` (messages are never deleted).
  - `hub_delta` update: on `rebuild` or new provider profile, return notebook + latest `hub_summaries` body + messages with `id > covers_through_msg_id` (never replaying already-compacted messages). Every new summary mirrors its body into `sessions.rolling_summary`.
- Produces in `polyclave-hub` & `polyclaved`:
  - Tools exposed to both `hub` and `manager` sessions: `notebook_read`, `notebook_write({ body_markdown, expected_version })`, `search_session_history({ query, limit? })`. Enforce `char_limit` (default 8000), fixed headings, optimistic concurrency (`expected_version`), and strict session scoping (Hub cannot read a manager's notebook).
  - Context assembly order: system instructions → `<project_memory_brief>` → session notebook → latest summary → post-summary messages.
  - Compaction engine: when estimated context exceeds configured threshold (default 60% of model window) or before provider switch / thread rebuild, run one `mode='compact'` turn requiring the 6 fixed sections (goal, decided decisions with ids, Tickets/Runs in progress, open user questions, preferences/constraints, next step). Missing section → refuse & retry once → keep previous summary and notify user via `source='host'`.
  - Hub model fallback: on quota error or `/api/usage` below threshold (when auto-switch setting is on, default on), switch Hub session to the next allowed model (Decision 32 priority list + Decision 39 floors), write one `source='host'` message naming old model, new model, and reason, and emit an attention notification. Manual switch remains available and also enforces Decision 39 floors for Hub models.
  - HTTP routes for reading/editing session notebook & revisions, reading summary versions, and configuring compaction threshold / notebook limit / Hub auto-fallback toggle.

- [ ] **Step 1: Failing tests**
  - Rebuild after compaction sends notebook + summary + only later messages, never compacted messages.
  - No message row is deleted by compaction; `search_session_history` finds compacted messages by FTS5.
  - A summary missing a required section is refused, retried once, and keeps the previous summary with a host notice.
  - A notebook write over `char_limit` or with stale `expected_version` is refused; every accepted write appends a `notebook_revisions` row.
  - The Hub cannot read a manager's notebook (refused / isolated by session).
  - A quota error on the Hub model switches to the next allowed model once, writes one `source='host'` message naming old/new model and reason, and respects auto-switch off; below-floor Hub models are refused.
- [ ] **Step 2:** implement; regenerate `proto.ts`; record any `user_version` or `turns.mode` test updates in `PLAN-ISSUES.md`.
- [ ] **Step 3:** gates pass; commit.

---

### Task 3: Manager wider permissions and deep-research runtime (Decision 28)

Commit `feat(adapters,hub,daemon): add manager web/scratch tools and unlimited liveness runtime`.

**Files:**
- Create: `crates/polyclave-hub/src/manager_tools.rs`.
- Modify: `crates/polyclave-store/src/managers.rs` (`manager_web_log`, research time-limit setting), `crates/polyclave-store/src/writer.rs`, `crates/polyclave-adapters/src/claude.rs` / `codex.rs` / `agy.rs` (manager Seatbelt / native web flags), `crates/polyclave-hub/src/cli_provider.rs` (remove 600 s `CLI_TIMEOUT` for managers; add liveness check & optional time limit), `crates/polyclave-hub/src/provider.rs`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/http.rs`.
- Test: `crates/polyclave-hub/src/manager_tools.rs`, `crates/polyclave-hub/src/cli_provider.rs`, `crates/polyclave-adapters/tests/worker.rs` (or new manager sandbox test), `bins/polyclaved/src/hub_api/tests.rs`.

**Interfaces:**
- Produces in `polyclave-store`:
  - `manager_web_log (id INTEGER PRIMARY KEY AUTOINCREMENT, manager_session_id TEXT NOT NULL REFERENCES sessions(id), url TEXT NOT NULL, at TEXT NOT NULL)`
  - Setting `manager_research_time_limit_minutes` (`NULL` = unlimited default; else 15-minute steps up to 180).
- Produces in `polyclave-hub` & `polyclave-adapters`:
  - Manager-only MCP tools (never exposed to `hub` or `worker`):
    - `web_search` / `web_fetch` (for API managers; logs every fetched URL to `manager_web_log`; web content tagged as untrusted). CLI managers (`codex`, `claude`, `agy`) use native web tools and any CLI-reported URLs are also logged to `manager_web_log`.
    - `scratch_clone({ url, ref? })` into `<state-dir>/manager-scratch/<project-hash>/<model-vendor>/`.
    - `scratch_run({ cwd, command, timeout_minutes? })` inside the manager scratch directory under host Seatbelt sandbox on macOS (writable: scratch dir + vendor isolated home + state `tmp`; network allowed; Keychain & `~/.ssh` denied). Fail closed on Windows until a Windows sandbox exists.
    - Explicitly forbidden for managers: writing project `repo_cwd`, `git push`, dispatching Workers.
    - Hub turns retain `network_access = false` (no network).
  - Deep-research background runtime:
    - Manager turns run in background without blocking Hub conversation and relay progress lines to the project Hub session.
    - Replace fixed `CLI_TIMEOUT = 600s` for `role == 'manager'` turns with: (a) optional user time limit (default `None` / unlimited; 15-min steps up to 180 min), and (b) a 15-minute output liveness check (configurable in tests via injected duration) that marks the turn stalled once and notifies the Hub (`source='host'`) and user without killing it until the user stops it.
  - HTTP route to inspect/clean `<state-dir>/manager-scratch/<project-hash>/<model-vendor>/` and read `manager_web_log`.

- [ ] **Step 1: Failing tests**
  - Manager sandbox test (with positive control inside scratch + negative controls refusing writes outside scratch, project `repo_cwd`, and reading `~/.ssh`).
  - Hub turn still has no network / no `web_search` / `scratch_run` tools.
  - `web_fetch` / CLI web URLs are logged to `manager_web_log`.
  - Manager `scratch_run` refuses `git push` and paths outside scratch; Windows compile-time/runtime fail-closed test.
  - An unlimited manager turn is not killed at 600 s (verified with injectable clock/timeout, no real sleeps).
  - A stalled manager turn (no output past liveness threshold) reports stalled exactly once and relays progress lines when active.
- [ ] **Step 2:** implement; regenerate `proto.ts` if DTOs changed.
- [ ] **Step 3:** gates pass; commit.

---

### Task 4: Lead live check

On the rebuilt, signed local `polyclaved` with isolated fixtures under `/tmp/polyclave-hc/batch9/`:
1. Verify live SQLite migration cleanly upgrades from `user_version = 11` with all existing Hubs preserved.
2. Verify manager creation and Decision 39 model floor refusals (accept `Sol`/`Opus`/`Neon`/`flash`; refuse `Haiku`, `Hydrogen`, and an unknown model with exact cause).
3. Verify notebook write/version-conflict/limit refusal, Hub isolation from manager notebook, compaction preserving all message rows, and Hub quota fallback writing one `source='host'` notice.
4. Verify manager `scratch_run` sandbox boundary (write inside scratch succeeds; write to project `repo_cwd` and read `~/.ssh` fail) and liveness/progress relay.

Report in `HANDOFF.md` in the standard format, with measurements/screenshots (if any UI inspected) in `handcheck/batch9/`. Stop every isolated host and fake started.
