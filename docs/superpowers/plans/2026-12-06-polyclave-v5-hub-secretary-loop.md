# Polyclave v5 — the lead as secretary: turns that do not wait, and parallel work that does not collide

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** make decisions 42–45 real (spec: D1 a lead that dispatches and ends its turn, D2 every result through the PR gate, D3 parallel jobs with a concurrency cap, D4 Hub turns not blocked by running Runs). Turn 930 ran for hours inside one turn, dispatching Run after Run and then doing gates and CI by hand, while the user's messages queued behind it.

**Order:** right after `hub-turn-liveness` (which also touches `crates/polyclave-store/src/hub.rs`), after `ci-noise`.

## Global Constraints

- One commit per Task, with the tests it names. No new dependency.
- A Hub turn still ends by activity, never by a wall clock (decision 41); nothing here reintroduces a time budget.
- One running turn per session stays a hard rule.
- Every change that lets a turn start while Runs are live must also keep the lead's own tools safe: a correction round or a manager turn must not be raced by a `resolve_run`, a cancel, or a dispatch on the same Ticket.

## Impact scan (lesson 44, written before Task 1)

Task 1 removes a refusal in `Store::hub_claim` (`crates/polyclave-store/src/hub.rs:272-276`: a hub session with a `pending` or `running` Run gets `Ok(None)`). The tests and fixtures it touches, authorized by name:

- `crates/polyclave-store/tests/store.rs`: every test that expects `hub_claim` to return `Ok(None)` while a Run is live — search `hub_claim` and the Run fixtures there; they are authorized to gain the new expectation (a claim while a Run is live), and the ones that assert the old refusal must be listed and changed with a comment saying which decision moved them.
- `bins/polyclaved/src/hub_api/tests.rs`: any test that dispatches a Run and then waits for the next turn (search `hub_claim`, `queued`, `kick`), and the `scm_events_route_to_the_owning_hub_and_wake_it` family, which depends on a Hub turn being claimable after an observation.
- `crates/polyclave-hub/src/pr_gate.rs` and `crates/polyclave-hub/src/cli_provider.rs` tests that assume a session is idle when a turn starts.
- No fixture outside `crates/polyclave-store`, `bins/polyclaved` and `crates/polyclave-hub` is expected. If one is needed, `tests/fixtures/` is in `allowed_paths` — name it in a `PLAN-ISSUES.md` entry rather than editing an unauthorized test.

If a change contradicts a test not on this list: finish the change, run the whole suite, and report every conflict in **one** `PLAN-ISSUES.md` entry (lesson 44), not one per Run.

## Task 1: a Hub turn may start while Runs run

**Files:** `crates/polyclave-store/src/hub.rs` (`hub_claim`, `:268-276` today), `bins/polyclaved/src/lead_mcp_tools.rs`, `crates/polyclave-core` where a Run's state is read, tests beside each.

- [ ] **Step 1: failing test.** With one Run of the session `running`, `hub_claim` still claims the next queued message and starts a turn; with a turn already running, it refuses as it does today.
- [ ] **Step 2: the serialization the change needs.** For every lead tool that changes a running Run — `resolve_run`, `cancel_run`, and a dispatch that reuses the same Ticket — a correction round or a manager turn in flight must either serialize behind it or refuse with its own error. Test each refusal, and test that a stale lock cannot deadlock the pair.
- [ ] **Step 3:** commit `feat(store,daemon): let a hub turn start while runs are running`.

## Task 2: claim every queued message, in order

**Files:** `crates/polyclave-store/src/hub.rs` (`hub_claim`, the `LIMIT 1` today), tests.

- [ ] **Step 1: failing test.** Three queued inputs (two user, one host, interleaved ids) produce one turn whose input list holds all three in id order; a message that arrives after the claim stays queued for the next turn.
- [ ] **Step 2:** implement, keeping the host observations' existing metadata and the user's own words in the same order they were written.
- [ ] **Step 3:** commit `feat(store): claim every queued hub message into one turn`.

## Task 3: a concurrency cap for local Runs

**Files:** `crates/polyclave-core` (the runner or the run manager), `bins/polyclaved` (where a Run is accepted), settings, tests.

- [ ] **Step 1: failing test.** With the cap at 2 and two Runs running, a third is refused with its own error naming the cap; when one finishes, the next is accepted. `max_runs` per Ticket and the mesh limit keep working.
- [ ] **Step 2:** default 2 jobs and 3 local Runs, configurable; read once per decision and logged when it refuses.
- [ ] **Step 3:** commit `feat(core,daemon): cap how many local runs run at once`.

## Task 4: the lead playbook says what the lead does not do

**Files:** `scripts/lead/README.md`.

- [ ] **Step 1:** rewrite the loop for decisions 42–44: discuss, plan, write Tickets and work lists, dispatch, report, end the turn; no code edits, no branch switching in the main checkout, no `gate.sh`, no push, no CI watching; results arrive as host notices and start a new turn. Keep the model policy and the dispatch recipes.
- [ ] **Step 2:** commit `docs: the lead dispatches and ends its turn`.
