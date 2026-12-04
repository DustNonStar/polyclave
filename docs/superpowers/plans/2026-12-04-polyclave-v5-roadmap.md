# Polyclave v5 — roadmap after batch 7 (2026-12-04)

- **Source:** the 2026-12-03 design-versus-code audit with the user, spec decisions 21–26 (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`), and the open items in `PLAN-ISSUES.md`.
- **User's ordering rule (decision 26):** finish the functions first. The UI pass, Windows and Linux checks, the native phone apps and the README contributors section come last.
- **Each batch** gets its own work list under `docs/superpowers/plans/` when it starts. Only batch 8 is written out in detail now (`2026-12-04-polyclave-v5-batch8.md`). Later batches are scoped here so the order and the entry conditions are clear.

## Order

| Batch | Theme | Spec | Entry condition | Size |
|---|---|---|---|---|
| 8 | One Hub per project; revise limit 2 with the manager loop; the Hub reviews council proposals | 21, 22 | `main` at `7f17e42` or later | 3 Tasks + live check |
| 9 | Run sessions exported into the vendors' own history (Codex first) | 23 | batch 8 merged; spike 9.0 answered | spike + 2–3 Tasks |
| 10 | Real embedding model for memory | 25 | the user has picked the model (9 and 10 can swap) | 2 Tasks |
| 11 | Mesh against `google/agentmesh`, and a two-daemon test | 10, 13, 26 | batch 8 Task 1 merged (mesh uses the project Hub) | spike + 2 Tasks |
| 12 | Lead work moves into Polyclave: Worker gates, `allowed_paths`, Task splitting | PLAN-ISSUES detail items | the user's own lead-job work (PLAN-ISSUES, "owned by the user") is settled | to be scoped |
| 13 | Non-code tasks | 24 | the user approves a short design note first | design + 2–3 Tasks |
| last | UI pass (usage page charts), Windows live checks and the Windows Claude Worker, Linux host, native phone apps, README contributors | 26 | all functional batches merged | several batches |

Not scheduled: CUA (dropped, decision 26). Self-hosting (the Hub driving Polyclave's own work) is the user's own test, not a batch; batch 8 makes it possible, because the Hub then owns the project and the escalation path.

## Batch 8 — Hub and escalation flow (detailed list: `2026-12-04-polyclave-v5-batch8.md`)

- Task 1: one Hub session per canonical `repo_cwd`, existing duplicates merged, mesh dispatch through the project Hub.
- Task 2: `MAX_REVISE_ROUNDS = 2`; after the second failed revise the reviewer writes a four-part report; the project's `manager` either sends one fix plan back to the Worker or escalates to the Hub, which tells the user.
- Task 3: a council ends in `awaiting_hub`; the Hub reviews the blind proposals and either decides (detail level only) or brings its review to the user.
- Task 4: live check by the lead.

## Batch 9 — export Run sessions to the vendors' own history (decision 23)

- **9.0 spike (lead or one research Run, no code merged):** for Codex, answer with evidence from a scratch copy of the vendor home, never the user's real one:
  1. Does a `rollout-*.jsonl.zst` copied into `archived_sessions/` with the real `cwd` appear in the Codex app's archive under that project, without touching `state_5.sqlite` or `session_index.jsonl`?
  2. Which fields of the rollout must change (`cwd`, session id, token-bearing config or env lines)?
  3. The same two questions for Claude's `~/.claude/projects/<encoded path>/` (no archive exists on disk), agy and dsh.
  Write the answers into `PLAN-ISSUES.md` as a `detail` item. If an app needs its index written, stop: that is a `direction` question for the user.
- **Then:** a Settings switch (off by default), a host exporter per vendor that runs after a Run's last turn, strips tokens, maps `cwd`, never overwrites a file that exists, and logs every write. Codex first; Claude second; agy and dsh only where 9.0 found a format.

## Batch 10 — real embedding model (decision 25)

- Blocked on the user's model choice. Bring the user a short list when batch 9 ends (local, CPU-only, Chinese and English; for example `multilingual-e5-small`, `bge-small-zh-v1.5`, `bge-m3`), with size and speed.
- Task A: an `Embedder` trait in `polyclave-store` with the current hashed trigram embedder as the fallback, and a stored `embedding_model` id per memory row so a model change re-embeds instead of mixing vectors.
- Task B: the chosen model in-process (the runtime crate needs this plan's authorization when written), downloaded only after the user's consent in Settings, re-embedding in the background, and hybrid FTS5 + cosine scoring.

## Batch 11 — Mesh (decision 10; kept by decision 26)

- **Spike:** compare `crates/polyclave-mesh` with the current `google/agentmesh` design (identity, deny-by-default policy, attenuable tokens, relay). Record each gap as keep, adopt or out of scope in `PLAN-ISSUES.md`; the user decides any `direction` gap.
- **Then:** close the adopted gaps, and add a two-daemon test on one machine (two state directories and ports) for `worker_run`, `run_status`, token scope and the per-node concurrency limit (decision 13). The user runs the real two-machine test.

## Batch 12 — lead work inside Polyclave

The three open `detail` items in `PLAN-ISSUES.md`: Workers cannot run the full gates; Ticket `allowed_paths` are copied by hand; Task splitting and ordering are manual. Scope it only after the user's own lead-job decision, because the right fix depends on whether the lead stays external.

## Batch 13 — non-code tasks (decision 24)

Write a one-page design note first and get the user's approval: where the output goes, whether the task may use the network, its write boundary, how it is shown and closed. `local_only` stays as it is.

## Last

- Usage page: `dsh-cost-meter` ring, 24-hour DNA strip, per-turn sparkline; then a whole-UI pass against `DESIGN.md`.
- Windows: live checks; decide how a Claude Worker can be confined on Windows.
- Linux host support.
- Native iOS and Android Tauri apps (the Tailscale web page stays the phone client until then).
- README contributors section.
