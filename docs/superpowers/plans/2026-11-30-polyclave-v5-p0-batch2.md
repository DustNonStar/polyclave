# Polyclave v5 — P0 batch 2: host-derived risk, blocked Workers, ticket budgets, weekly Evolution, CUA removal, review mode on the gate DTO

- **Base:** latest `main` (P0 batch 1 merged at `b7b25f2`).
- **Source:** owner decisions of 2026-11-29 (`HANDOFF.md`, "Confirmed product boundaries" and "Priority queue"), the 2026-11-30 dogfooding observations, and the open follow-ups in the P0 batch 1 report (`HANDOFF.md`, last section).
- **Not in this batch:** removing the review diff cap (chunked review with a file-coverage receipt) and the single-account / local-branch PR Gate mode. Both reshape `crates/polyclave-hub/src/pr_gate.rs` and go together in P0 batch 3.
- **Dispatch:** one Polyclave Run per Task (`codex` / `gpt-6.1-terra` / `medium`). Tasks 1, 2, 3 and 4 run in parallel from `main`. Task 5 runs from `main`; Task 6 starts from Task 5's verified branch (both regenerate `proto.ts`). Each Task is reviewed by a `claude` / `claude-sonnet-5-5` / `medium` Run.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; for UI or proto changes `cargo test --locked -p polyclave-proto generated_types_match_source_control`, `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` after regeneration, `npx tsc --noEmit`, `npm run build`, `npm run test:browser` under `apps/polyclave-app/ui`; `bash scripts/privacy-scan.sh`. Native macOS + Windows CI on the merged branch head.

## Hard rules

1. Do not rename, weaken, skip or delete a test. Do not change an existing test except where a Task below authorizes it by name; record every such change in `PLAN-ISSUES.md` as a `detail` item (test name, file:line, old vs new expectation, why it still proves its point).
2. No new dependencies. No SQLite `user_version` bump: schema changes use the live-schema upgrade pattern (`crates/polyclave-store/src/mesh_limits.rs`, `attempts.rs`, the `review_mode` column in `stage2.rs`).
3. `crates/polyclave-proto` and `proto.ts` change only in Tasks 5 and 6, and `proto.ts` is only ever regenerated, never hand-edited.
4. One commit per Task with the exact message below, made through the host `commit_and_stage` tool.
5. If the code contradicts this list, stop and report the conflict in the receipt (Task 2's tool once it exists, `not_done` otherwise) instead of working around it. Never exit without a receipt.

## Task 1 — The host decides high risk; the Hub can raise it, never lower it

- **Commit:** `fix(hub): derive pr gate high risk on the host`
- **Problem:** `is_high_risk` comes only from the caller (`bins/polyclaved/src/hub_api/tools.rs:150`, `hub_api.rs:1313`, `hub_api/http.rs:843`). The Hub LLM can pass `false` for a change to CI, credentials or the sandbox and get one reviewer instead of two. Owner decision 2026-11-29: "do not let Hub LLM lower `is_high_risk`".
- **Do:**
  1. Add a pure function in `crates/polyclave-hub/src/pr_gate.rs`: `pub fn host_high_risk_reason(touched_paths: &[String]) -> Option<&'static str>`. It returns a short reason when any of these holds (paths use `/`, compare case-insensitively):
     - a path under `.github/` or `scripts/`;
     - a file named `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `pnpm-lock.yaml`, `AGENTS.md` or `REVIEWER.md`;
     - a path with a segment containing `auth`, `credential`, `keychain`, `sandbox`, `seatbelt`, `secret`, `token` or `migration`;
     - more than 40 touched paths.
  2. In `admit_pr_gate`, the effective value is `req.is_high_risk || host_high_risk_reason(&req.touched_paths).is_some()`, and every use of `req.is_high_risk` in admission uses the effective value. A caller's `true` is always kept.
  3. When the host raised it, the refusal for too few distinct-vendor reviewers keeps `Error::ReviewerVendor` (unchanged message).
- **Tests (new):** each rule in item 1 on its own makes the reason `Some`; ordinary source paths give `None`; a request with `is_high_risk: false` touching `.github/workflows/check.yml` and one different-vendor reviewer is refused, and with two different-vendor reviewers is admitted; a caller's `true` on ordinary paths still needs two.

## Task 2 — A Worker that is blocked says so and is not re-prompted

- **Commit:** `feat(adapters,core): let a blocked worker report the conflict instead of a result`
- **Problem:** On 2026-11-30 a Codex Worker found a real conflict between the work list and a test, stopped without a receipt (it had nothing to commit), and the host's two correction rounds ("Finish the requested changes…", `crates/polyclave-core/src/runner.rs:338`) buried the question; the Run ended `failed` with "no accepted result after 2 corrections". `AGENTS.md` tells Workers to stop on a conflict, so stopping must be a supported outcome.
- **Do:**
  1. New MCP tool `report_blocked` next to `submit_result` (`crates/polyclave-adapters/src/mcp.rs`): one required string `reason` (1..=4000 chars after trim), description "Call this instead of submit_result when you cannot finish because the request conflicts with the code, a test or a rule, or you need a decision. Explain the conflict and what you need." It is accepted at most once per turn and stored as a receipt-like row on the attempt (reuse the receipts storage with a distinct kind, or an additive column; no `user_version` bump).
  2. When a turn ends and the attempt has a blocked report and no accepted result: no correction round; the Run settles `needs_review` with detail `worker blocked: <reason>` (reason truncated to 500 chars in the detail; the full text stays in the stored report and in the Run's evidence). Recovery after restart gives the same verdict.
  3. A turn that calls `submit_result` successfully after `report_blocked` settles from the result as today (the result wins).
  4. Worker instructions (`runner.rs`, next to the `submit_result` sentence) add: "If you cannot finish because of a conflict or a missing decision, call report_blocked with the reason instead of stopping silently."
  5. The tests' fake Worker (`tests/fixtures/fake_agent.rs`) gets an opt-in way to call `report_blocked`, inactive for existing callers.
- **Tests (new):** blocked report with no commit → `needs_review`, the detail above, zero correction turns; blocked report then a valid `submit_result` → `done`; empty or over-long `reason` rejected; a second `report_blocked` in the same turn rejected; recovery gives the same verdict.

## Task 3 — A person can extend a Ticket's Run budget

- **Commit:** `feat(daemon): let the owner extend a ticket run budget`
- **Problem:** Fix and review rounds exhaust a Ticket (`budget_exceeded`, `bins/polyclaved/src/routes.rs:153`), and the only way on is a new Ticket, which loses the link between a Task and its fix rounds.
- **Do:**
  1. `POST /api/tickets/{id}/extend` with body `{"add_runs": n}`, `1 <= n <= 20`; raises `max_runs` by `n` for an open Ticket and returns the Ticket. Closed or unknown Ticket → 409 / 404 as the other ticket routes do. Total `max_runs` never exceeds 100 (409 beyond it).
  2. Only the local owner token may call it: it is **not** exposed as a Hub tool and not reachable from a Worker or Hub MCP scope.
  3. The change is recorded in the change log like other ticket updates. No UI change (UI frozen).
- **Tests (new):** extend an open Ticket and dispatch a Run that was previously refused for budget; bounds (`0`, `21`, total over 100) refused; unknown Ticket; the Hub tool list does not contain an extend tool.

## Task 4 — Evolution runs weekly and only with real history

- **Commit:** `fix(hub): run evolution weekly and only after enough real runs`
- **Problem:** The scheduler ticks every 6 hours (`bins/polyclaved/src/hub_api.rs:926`), and `distill_local_suggestions` (`crates/polyclave-hub/src/evolution.rs:26`) always creates a routing suggestion, so an empty database gets a template suggestion ("Keep Flash-first routing…"). Owner decision 2026-11-29: weekly, with a minimum real-run threshold, no fake template suggestions.
- **Do:**
  1. Scheduler interval `7 * 24 * 3600` seconds (a named constant).
  2. `pub const EVOLUTION_MIN_SETTLED_RUNS: i64 = 10`. `distill_local_suggestions` returns an empty list, creating nothing, unless the database holds at least that many Runs in a settled status (`done`, `failed`, `needs_review`) created since the newest existing suggestion (or ever, if there is none).
  3. The routing suggestion is created only when there is something observed to say: at least one `failed` or `needs_review` Run in that window. Remove the "Keep Flash-first routing for low-latency Hub turns" template branch.
  4. The manual distill route (`bins/polyclaved/src/hub_api/http.rs` around line 1169) uses the same rule and returns an empty list below the threshold.
- **Authorized test changes:** tests that call distill on a fixture database with fewer than 10 settled Runs (for example `stage4_cua_reclaim_evolution_skills_and_opt_in_community_routes` in `bins/polyclaved/src/hub_api/tests.rs` and `stage4_cua_mutex_hybrid_memory_evolution_and_skills_work` in `crates/polyclave-store/tests/store.rs`; the browser tests use a fake API and need no change) may seed enough settled Runs in their fixture so their existing assertions still hold. Do not change their assertions. List each in `PLAN-ISSUES.md`.
- **Tests (new):** empty database → nothing created; 9 settled Runs → nothing; 10 with one failed → routing suggestion; 10 all `done` → no routing suggestion; window counts only Runs after the newest suggestion; the scheduler constant is 7 days.

## Task 5 — Strip the empty CUA shell

- **Commit:** `refactor: remove the host cua lock`
- **Owner decision (2026-11-29):** drop the host-level CUA lock; UI testing is delegated to CUA-capable CLI agents.
- **Do:** remove
  - routes `/api/cua`, `/api/cua/acquire`, `/api/cua/release`, `/api/cua/reclaim` and their handlers (`bins/polyclaved/src/hub_api/http.rs:139-142`, `1113-1160`);
  - `CuaLockDto` (`crates/polyclave-proto/src/dto.rs:684`), its export (`lib.rs:77`) and `ChangeTopic::Cua` (`events.rs:22`); regenerate `proto.ts`;
  - the CUA methods and `read_cua` in `crates/polyclave-store/src/stage4.rs` (**keep the file**: it also holds Evolution and `local_embedding`); the table: stop creating `cua_lock_state` and drop it on open with `DROP TABLE IF EXISTS cua_lock_state` (no `user_version` bump);
  - the UI: the Settings CUA card, the status-bar CUA indicator, the client calls and store state (`src/views/settings.ts`, `src/views/statusbar.ts`, `src/api/client.ts`, `src/state/store.ts`, `src/app.ts`), and the now-unused `i18n.ts` keys in both languages.
- **Authorized test changes (remove only the CUA parts, keep every other assertion):**
  - `crates/polyclave-store/tests/store.rs` `stage4_cua_mutex_hybrid_memory_evolution_and_skills_work`: delete the CUA mutex block (around lines 736-750); keep the memory, evolution and skills assertions; the test name may stay.
  - `bins/polyclaved/src/hub_api/tests.rs` `stage4_cua_reclaim_evolution_skills_and_opt_in_community_routes`: delete the CUA acquire / busy / reclaim requests and assertions (around lines 2543-2575); keep the rest.
  - `apps/polyclave-app/ui/tests/offline-browser.mjs`: delete the `/api/cua/reclaim` fixture route (around line 69) and the `cua-reclaim` click and its assertions (around line 186); keep the pairing, notification and evolution steps.
  - Record each removed block in `PLAN-ISSUES.md` with what it asserted.
- **Tests (new):** the four CUA routes now return 404; opening a database that has `cua_lock_state` drops it and keeps every other stage-4 table; `ChangeTopic` no longer serializes a `cua` value.

## Task 6 — The gate DTO carries its review mode; merge-state errors keep their cause

- **Commit:** `fix(hub,ui): expose the gate review mode and keep merge state errors`
- **Base:** Task 5's verified branch.
- **Problem (P0 batch 1 final review):** the approval card picks the review-off copy from `reviews.length == 0` (`apps/polyclave-app/ui/src/views/inspector.ts:473`) because `PrGateDto` has no `review_mode`, so a legacy no-review gate shows the off text although its approval still arms auto-merge. In the off approval path a `get_pr_merge_state_status` error is swallowed into "(unknown)" (`crates/polyclave-hub/src/pr_gate.rs` around 1534).
- **Do:**
  1. `PrGateDto` gains `review_mode: Option<ReviewMode>` filled from `pr_gates.review_mode` (`NULL` → `None`); regenerate `proto.ts`.
  2. `inspector.ts` shows `inspector.approvalExplanationReviewOff` only when `review_mode === 'off'`; every other gate keeps `inspector.approvalExplanation`.
  3. Off approval path: when `get_pr_merge_state_status` fails, return the 409 with `GitHub merge state could not be read (<scm error kind>); approve again later` instead of "(unknown)". A successful read that yields no state keeps "(unknown)". Never log or return a token or a raw response body.
- **Authorized test change:** `apps/polyclave-app/ui/tests/review-off-approval.mjs` (added in batch 1): its fixture gates gain `review_mode` (`'off'` for the no-review gate, `'daily_heterogeneous'` for the reviewed one); assertions unchanged.
- **Tests (new):** DTO round-trip with `review_mode` `off`, a reviewed mode and `None`; a browser case where a gate with no reviews and `review_mode: null` shows the reviewed copy, not the off copy; off approval with a failing merge-state read returns the new 409 message and writes nothing.

## Done means

All gates green on every Task and on the merged branch head (native macOS + Windows CI); each Task reviewed; `HANDOFF.md` gets the batch report, separating what was verified only with fakes from what was exercised for real.
