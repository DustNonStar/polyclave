# Polyclave v5 — hub-home-migrate: carry a vendor's Hub session state into its new home

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** worker-sandbox moved the Hub to `hub-homes/<vendor>` and left its session state behind in `isolated-homes/<vendor>`. A dsh Hub then failed with `session "session-202900f8-…" does not exist`, because `sessions/`, `llm-deepseek/` and `attachments/` still lived in the old home. The user copied them by hand to keep working; this job makes that automatic for every machine and every vendor.

**Scope:** one migration, run when the host creates `hub-homes/<vendor>`, and one test that proves a Hub turn needs it.

## Global Constraints

- **Copy, never move, never overwrite.** Originals stay where they are; an existing destination entry is left exactly as it is.
- Idempotent: running it twice is a no-op the second time.
- No new dependency. Nothing in a Worker-visible home may become writable because of this job.
- **Acceptance through the real path:** a test that starts a Hub turn with `--session-id` against a fake vendor whose session exists **only** in the old home, and that fails without the migration.
- Sizes are real: on this machine the dsh state is about 62 MB of `sessions/`, 20 KB of `llm-deepseek/` and 327 MB of `attachments/`. The copy runs once per vendor and reports how much it moved.

## Impact scan (lesson 44, before Task 1)

- `crates/polyclave-adapters/src/lib.rs`: `prepare_hub_home_from` / `prepare_home_under` — the place that builds the Hub home and where the migration belongs.
- The vendor-specific state names: dsh `sessions/`, `llm-deepseek/`, `attachments/`; check `claude`, `codex` and `agy` for their equivalents (Claude keeps project history under `projects/`; Codex and agy keep their own session directories) and drive them from one table, not four branches.
- `bins/polyclaved/src/hub_api.rs` (`:2541` area) — where the host calls `prepare_hub_home`; nothing else there should change.
- Tests beside `lib.rs`, plus the existing `hub_and_one_shot_reviewer_use_hub_home_separate_from_worker_home` in `bins/polyclaved/src/hub_api.rs`, which must keep passing.
- If a test outside that list contradicts the change: finish it, run the whole suite, and report every conflict in **one** `PLAN-ISSUES.md` entry.

## Task 1: migrate once, copy only

- [ ] **Step 1: failing test.** With a state directory whose `isolated-homes/dsh` holds `sessions/` and `llm-deepseek/`, `prepare_hub_home_from(..)` produces `hub-homes/dsh` containing both, byte-identical; the originals are still there; the source files' modification times are unchanged.
- [ ] **Step 2:** a second call changes nothing (no rewrite, no mtime change in the destination), and a destination entry that already exists with different content keeps its content.
- [ ] **Step 3:** implement in `prepare_home_under`, from one table of vendor state directories; skip a directory that does not exist; report the copied size in one line.
- [ ] **Step 4:** commit `feat(adapters): carry a vendor's hub session state into its own home`.

## Task 2: a Hub turn starts from the migrated state

- [ ] **Step 1: failing test.** A fake dsh whose `--session-id` lookup reads only `hub-homes/dsh/sessions` (the way the real CLI resolves a session) starts a Hub turn whose session exists only in `isolated-homes/dsh/sessions`; without the migration the fake exits with "session does not exist", with it the turn completes. Drive it through `spawn_supervised`, and assert the failing shape first.
- [ ] **Step 2:** commit `test(adapters): a hub turn starts from the migrated session state`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- One real Hub turn on a scratch daemon after the change, with the session created **before** the migration — the lesson from tonight: after moving where sessions live, run one real Hub turn before asking for a merge.
