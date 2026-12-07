# Polyclave v5 — hub-migrate-hub-only: the one-time copy takes the Hub's state, not the Worker's history

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task.

**Goal:** `hub-home-migrate` copies a vendor's whole state directories once. On this machine that is 23 MB for claude, 150 MB for codex and 1.0 GB for agy — mostly Worker history the Hub never reads, copied on that vendor's first Hub turn. Copy only what a Hub session actually resumes from.

**What the Hub resumes from** (read it in the code, do not guess):
- **dsh and claude** keep their session under the Hub's cwd, `<state>/hub-read-only` — copy the entries a Hub thread created there, not the whole `sessions/` or `projects/` tree the Workers fill.
- **codex and agy** resume by thread id recorded in the store's `hub_provider_threads` table (`crates/polyclave-store/src/hub.rs`), so the copy is the thread's own transcript file, found by that id.

## Global Constraints

- One commit. No new dependency. Copy-only, never overwrite, and the marker from `hub-home-migrate` still makes it run once.
- The migration may consult the store for the thread ids it needs; if that is awkward from the adapters crate, take the ids as a parameter from the caller that already has the store open (`bins/polyclaved/src/hub_api.rs`) — do not open a second connection.
- Timing in tests from events, never sleeps.

## Task 1: copy the Hub's session, not the Worker's history

- [ ] **Step 1: failing test.** A state directory with Worker-only history in `isolated-homes/<vendor>` — a claude `projects/` entry no Hub thread used, a codex session file with an id that is not in `hub_provider_threads` — and one Hub session that is in the store. After `prepare_hub_home_from` (or the caller's equivalent), the Hub's session is present and byte-identical in `hub-homes/<vendor>`, and the Worker-only history is **absent**.
- [ ] **Step 2:** narrow the copy: dsh and claude copy the Hub cwd entries under `hub-read-only`; codex and agy copy the transcript of each thread id in `hub_provider_threads`. Everything else stays behind.
- [ ] **Step 3:** a vendor with no Hub thread and no Hub cwd copies nothing and still writes the marker.
- [ ] **Step 4:** keep every existing migration test green: copy, idempotence, never-overwrite, one-run marker.
- [ ] **Step 5:** commit `fix(adapters): copy the hub's own session, not the worker's history`.

## Verification

- `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`.
- Report the copied byte count before and after for claude, codex and agy on this machine (the sizes above are the before).
