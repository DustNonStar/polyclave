# Polyclave v5 — roadmap after batch 7 (2026-12-04)

**2026-12-14 update.** The [module roadmap](v5/58-roadmap.md) and [dependency table](v5/58-modules.csv) govern sequencing after 8.4c. The batch numbers below preserve the original scope and acceptance examples. Read the [design amendments](../specs/2026-11-26-polyclave-v5-rust-design.md) before deriving work lists. [NEXT.md](../../../NEXT.md) controls the start of implementation.

MiniMax Code capability discovery precedes the historical C1 blind evaluation and any Manager appointment. M01 brings project identity forward from 13.1. M10 groups authorized histories. M15 handles optional export and retrieval. Existing role guidance now lives in [role notes](../../lessons/README.md). The separate Mesh work remains conditional. No runtime hook or new model call follows from these documentation changes.

- **Source:** the 2026-12-03/04 design-versus-code audit and design sessions with the user; spec decisions 21–40 and section 4.7 (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`); open items in `PLAN-ISSUES.md`.
- **User's ordering rule (decision 26):** functions first. The UI pass, Windows and Linux checks, the native phone apps and the README contributors section come last.
- **The product goal behind batches 8–12 (decisions 27–35):** pin the design down at the start of a project, with one Hub, one deep-research `manager` per model vendor and signed reports, so that implementation needs as little rework as possible and nothing is built that the user did not want. Problems during implementation go to the manager that proposed that part of the design.
- **Each batch** gets its own detailed work list under `docs/superpowers/plans/` when it starts. Batch 8 is written out now (`2026-12-04-polyclave-v5-batch8.md`). Later batches are scoped here with enough detail to write their lists from.

## Original batch order and revised entry conditions

| Batch | Theme | Spec | Entry condition |
|---|---|---|---|
| 8 | One Hub per project; heterogeneity by model vendor; revise limit 2 with a signed report and the routing function | 21, 22, 36 | done (merged 2026-12-04) |
| 8.1 | Hub hygiene: desktop PUT over CORS, confirm a failed Run, withdraw a queued message, Hub turn idle timeout, orphan processes, the token in the log | — | merged 2026-12-05 |
| 8.1.1 | Hub turn liveness: a turn ends by activity, not by a wall clock | 41 | merged 2026-12-06 (`2026-12-05-polyclave-v5-hub-turn-liveness.md`) |
| 8.1.1a | CI noise: docs-only pushes skip CI, the two flaky tests fixed, push at milestones | — | merged 2026-12-06 (`2026-12-06-polyclave-v5-ci-noise.md`) |
| 8.1.1b | The lead as secretary: a turn that dispatches and ends, a turn that starts while Runs run, every queued message in one claim, a concurrency cap | 42, 44, 45 | merged 2026-12-06 (`2026-12-06-polyclave-v5-hub-secretary-loop.md`) |
| 8.1.2 | Worker sandbox: keep the sandbox, keep every permission work needs, tighten only what work does not | 19 (extends) | merged 2026-12-06 (`2026-12-06-polyclave-v5-worker-sandbox.md`) |
| 8.1.3 | Gate pipeline: every result through review, the host's push and CI, a stop for the human merge review | 43 | worker sandbox merged (`2026-12-06-polyclave-v5-gate-pipeline.md`) |
| 8.2 | Hub chat layout: the middle column is the conversation only, Runs become inline tags that open in the right panel, host notices collapse; hide-switch, hidden-session polling and cross-session "thinking" bugs | new decision | gate pipeline merged |
| 8.3 | Project delete: remove every Polyclave record of one project from Settings, in one transaction, refusing while work is live | new decision | hub chat layout merged |
| 8.4 | CLI edition: two editions on one daemon — one-step install, daemon lifecycle, first run and attention without a window | 46 | project delete merged (2–3 jobs, split as written when it comes up) |
| 9 | Manager foundation, model floors, notebook, compaction and fallback | 27, 28, 39, 40 | 8.4c and audit complete. Follow NEXT.md and M09 before implementation |
| 10 | Design phase: research tasks, signed reports, Hub integration, design decisions with owners | 29, 30, 31 | batch 9 merged |
| 11 | Problem routing: owners, priority list, quota fallback, two-stage consultation, manager↔Worker messages | 22, 32, 33, 34 | batch 10 merged |
| 12 | Milestone audits | 35 | batch 10 merged (may run beside 11) |
| 13 | Project identity in M01, authorized history in M10, optional export in M15 | 37, 23 | Verify each vendor format before export |
| 14 | Real embedding model for memory | 25 | the user has picked the model |
| Role notes (formerly also labelled 15) | Short guidance for each role | 47 | Documents available. Runtime preamble integration still pending |
| 15 | Optional Mesh and a two-daemon test | 10, 13, 26 | M16 after the end-to-end milestone and an explicit scope decision |
| 16 | Lead work inside Polyclave: Worker gates, `allowed_paths`, Task splitting | PLAN-ISSUES detail items | the user's own lead-job decision is settled |
| 17 | Non-code tasks | 24 | the user approves a short design note first |
| last | UI pass (usage page, design-phase screens), Windows checks and the Windows Claude Worker, Linux host, native phone apps, README contributors, agent and API expansion (MiniMax: superseded 2026-12-14, minimal path moved to M00 per spec 31) | 26, 38, 39 | all functional batches merged |

Superseded: the earlier batch 8 Task 3 ("the Hub reviews council proposals") is replaced by the design phase (batch 10). The existing blind council stays as it is; the design phase does not use it. CUA is dropped (decision 26). Self-hosting is the user's own test, not a batch.

## Batch 8 — foundations (detailed list: `2026-12-04-polyclave-v5-batch8.md`)

- Task 1: one Hub session per canonical `repo_cwd`; existing duplicates merged; mesh dispatch through the project Hub.
- Task 2: `ModelVendor` and `model_vendor()`; reviewers chosen by model vendor; unknown models are never heterogeneous.
- Task 3: `MAX_REVISE_ROUNDS = 2`; the reviewer writes a signed four-part `EscalationReport`; `route_problem()` exists and returns the Hub until batch 11.
- Task 4: lead live check.

## Batch 8.1.2 — worker sandbox (queued 2026-12-05, after hub turn liveness and before the chat layout)

A **user direction decision**: keep the Worker sandbox, keep every permission an agent needs to actually work, and tighten only what work does not need. The work list is written when hub-turn-liveness merges; Windows process isolation stays out of scope for now ("later", per the user).

- **Loosen what work needs.** Signal to the Worker's own children (already Task 6 of the liveness branch); loopback bind/inbound and outbound to `localhost:*` for every vendor the way `agy` has it, so `npm run test:browser` and a dev server can run; outbound `tcp :80` with the same localhost-by-IP exclusion `:443` already has.
- **Tighten what it does not.** Separate the Worker's vendor home from the one the Hub and the one-shot reviewer use (today they share `isolated-homes/<vendor>`, so a Worker can plant settings, skills or plugins an unsandboxed Hub turn then loads); `agy` and `dsh` Workers write only `polyclave-tmp` under staging like Claude; each vendor reads only its own login file, with other vendors' logins, shell histories, browser profiles, `~/Library/Cookies`, Mail and Messages denied while package-manager configs stay readable.
- **A limit to state plainly.** A same-user process's environment is readable through `sysctl KERN_PROCARGS2` and Seatbelt cannot block it (seven variants tried), so the daemon must start with a clean environment and pass the Codex Hub MCP token by a private file rather than in the environment.
- **Acceptance.** For every vendor, a live Worker run still logs in, edits, runs `cargo test` and `npm run test:browser`, starts and stops its own dev server, and fails cleanly rather than hanging on a refused action, plus profile unit tests for each rule change.

## Batch 8.2 — hub chat layout (queued 2026-12-05, after the worker sandbox and before batch 9)

A **direction change** for the UI; it needs a spec decision before a work list, and the user is asked before any dispatch.

- The middle column of a Hub session shows the conversation only: the user's messages and the Hub's replies, the way Claude Code reads. Run and task cards no longer sit in the middle at full size.
- A task mentioned in a message (or attached to one) is a small inline tag such as `@r2e6b1edc`; clicking it opens that Run's detail (status, attempt count, progress, Open) in the right panel.
- Host notices such as "Host verified Worker status" collapse into one compact line instead of taking a full block, so they never bury a Hub reply.
- Six bugs and three renderer items to close in the same batch: (1) a task card's vendor label is `r.vendor === 'codex' ? 'Codex' : 'Claude'` (`chat.ts:74`), so every `agy` and `dsh` Run says Claude — one mapping function (`codex` → Codex, `claude` → Claude, `agy` → Antigravity, `dsh` → DeepSeek) and a browser test over all four; (2) hiding the project whose session is open leaves that session in the window — it must move to a visible project (or the Global Hub) when the current project is hidden; (3) while the user sits in one session, another Hub's live "thinking" text appears in the middle column — a live turn must be filtered by its session; (4) a hidden project's still-selected session keeps loading its messages and memory (about every 180 ms live), and "Show" in Settings→Projects bounces the project back out of the sidebar within 250 ms — hiding must deselect, nothing may load for a hidden project, and the sidebar must follow the server's hidden list; (5) every reload selects the first Hub session in the list without checking the hidden list (`app.ts:114`), so the window opens a hidden project's session — the initial selection must skip hidden projects, remember the last visible choice, and a browser test must reload into a visible session without a single request to the hidden one; (6) the Global Hub overview lists hidden projects' sessions too, so all three call sites — sidebar, overview, initial selection — must share one "visible Hub sessions" helper, with a test asserting a hidden project has no overview card; (7) a safe local Markdown subset for agent, user and reviewer messages with an XSS test; (8) the merge reviewer gets its own sender label and style, and the Hub's prompt sees it as the reviewer; (9) the queued-message tray shows each message in full with its sender and the running turn's age, so a waiting message cannot be mistaken for a lost one.

## Batch 8.3 — project delete (queued 2026-12-05, after the hub chat layout and before batch 9)

A **new feature**, not a fix: the Settings project list gains a way to delete a project's entire Polyclave record. It needs a spec decision first, then a work list, and the user is asked before any dispatch.

- **Scope is one `repo_cwd`.** Deleting removes that project's sessions, messages, turns, Runs, Attempts, PR gates, tickets, memories, hidden marker and every other row that points at it — around 43 foreign-key edges — in one transaction that rolls back as a whole if any statement fails.
- **Nothing else is touched.** No other project's rows change, no repository files on disk are removed, and nothing on GitHub (pull requests, branches, comments) is touched.
- **Refuse while work is live.** A project with a pending or running Run, or a turn that is currently running, cannot be deleted; the refusal names the Run or turn.
- **The interface asks first and says what will go.** A second confirmation states how many records of each kind will be deleted and that it cannot be undone; the recommendation is to copy the database before deleting.
- **Tests.** After a delete, no table holds a row for that project and every other project's rows are unchanged; a live Run makes the request fail; a browser test covers the confirmation and the project disappearing from the list.
- **Manual check in the real Tauri window**, which is also where the new `DELETE` request proves the CORS fix from batch 8.1 (the desktop origin must be allowed for it).

First use: the three hidden hand-check projects under `/private/tmp/polyclave-hc/` (`p0b3-bash/repo`, `p0b3-gh/repo`, `p0b4-free/repo`) — 6 sessions, 22 Runs, 11 PR gates and 103 messages.

## Batch 9 — manager foundation (decisions 27, 28, 39, 40; spec 4.7.2 `manager_profiles`, `model_tiers`, `hub_summaries`, `session_notebooks`, `notebook_revisions`, 4.7.3, 4.7.6)

1. **Managers per model vendor.** Table `manager_profiles` (unique per project and model vendor); a manager is a `role='manager'` session bound to one profile and model. Settings: add, enable, disable a manager per project; default reasoning effort `high`. API managers (OpenAI-compatible, for example DeepSeek) are allowed. MiniMax was deferred to the last stage (decision 39); superseded 2026-12-14 by M00/M09 ([spec 31](../specs/v5/31-minimax.md)).
2. **Model floors (decision 39).** Table `model_tiers` (built-in rows plus user rows): model pattern → model vendor, tier, `manager_allowed`, `manager_default`. Merge it with the batch 8 `model_vendor()` mapping so there is one table. The host refuses a manager model below the floor, or one not in the table, when a manager is created or changed and when batch 11 picks a substitute, and says why.
   - OpenAI: Astra, Sol, Luna allowed; default Sol.
   - Anthropic: Fable, Opus, Sonnet allowed (order Fable > Opus > Sonnet > Haiku); default Opus. Haiku is refused.
   - Google: Carbon and Neon allowed (order Carbon > Neon > Hydrogen); default Neon. Hydrogen is refused as a manager (it may still be a Worker or reviewer).
   - DeepSeek: flash (v4.1) and pro (v4) allowed; default flash.
   - Settings offers only allowed models; the user can add a row for a new model.
3. **Wider permissions.**
   - Network: native web tools for codex, claude and agy managers; host `web_search` / `web_fetch` tools for API managers. Every URL a manager fetches through host tools, and every URL the CLI reports, is written to `manager_web_log` (record only, no blocking).
   - `scratch_clone` and `scratch_run` into `<state-dir>/manager-scratch/<project>/<model-vendor>/`, under the host sandbox: writable scratch, vendor home and state `tmp`; no keychain, no `~/.ssh`; network allowed. A Windows host refuses `scratch_run` until a Windows sandbox exists (fail closed).
   - Still forbidden: writing the project, `git push`, dispatching Workers.
4. **Long sessions: compaction, notebook, Hub model fallback (decision 40).** The Hub and every manager share one implementation.
   - Notebook: tables `session_notebooks` and `notebook_revisions`; tools `notebook_read` and `notebook_write({ body_markdown, expected_version })` for the Hub and managers; fixed sections (current goal, in progress, decided decision ids, waiting on the user, constraints and preferences, next step); limit 8000 characters by default, a write over the limit is refused; every write is a revision with its author; the user can read the history and edit; the notebook is placed in every turn's context after the system instructions and memory brief, before the summary. A manager's notebook is not visible to the Hub.
   - Compaction: table `hub_summaries` (append-only, versioned, `covers_through_msg_id`). The host estimates the context to send; above 60% of the target model's window (setting), or before a provider switch or thread rebuild, it runs one `mode='compact'` turn whose summary must contain the fixed sections (goal, decided decisions with ids, Tickets and Runs in progress, open user questions, preferences and constraints, next step); a summary missing a section is refused, retried once, then the previous summary is kept and the user is notified. `hub_delta` with `rebuild` or a new profile sends notebook + latest summary + messages after `covers_through_msg_id` instead of every message. `sessions.rolling_summary` mirrors the latest summary body. Messages are never deleted; tool `search_session_history({ query, limit? })` searches them (FTS5).
   - Hub model fallback: the Hub uses the decision 32 priority list and the decision 39 floors. On a quota error or `/api/usage` below the threshold, the host switches the Hub session to the next allowed model, writes a host message naming the old and new model and the reason, and notifies the user. Setting: automatic switch on (default) or off; manual switch stays.
5. **Deep-research runtime.** Manager turns run as background tasks with no time limit by default; Settings offers 15-minute steps up to 180 minutes. A liveness check replaces `CLI_TIMEOUT` for managers: no output for 15 minutes → mark stalled and notify the Hub and the user (the user may keep waiting or stop it). Progress lines are relayed to the Hub session.
6. **Tests to pin:** a rebuild after compaction sends notebook + summary + only later messages, never the compacted ones; no message row is deleted by compaction; a summary missing a section is refused and the previous one kept; a notebook write over the limit or with a stale `expected_version` is refused; the Hub cannot read a manager's notebook; a quota error on the Hub model switches to the next allowed model once and writes one host message; a manager on Luna, Sol or Astra is accepted and one on a lower OpenAI model is refused with a reason; Fable, Opus and Sonnet are accepted and Haiku refused; Gemini Carbon and Neon are accepted and Hydrogen refused; both DeepSeek models are accepted; an unknown model is refused; a new manager gets the vendor default; a manager cannot write outside its scratch (sandbox test with a positive control, as the batch 6A D4 test does); a Hub turn still has no network; an unlimited manager turn is not killed at 600 s; a stalled turn is reported once.

## Batch 10 — design phase (decisions 29, 30, 31; spec 4.7.2, 4.7.4, 4.7.5 A)

1. **Research tasks.** Hub tool `start_research({ topic, question, managers?, time_limit_minutes? })`; tables `research_tasks`, `research_assignments`. Each selected manager gets the question as a background turn and does not see the others' reports while working.
2. **Signed reports.** Manager tool `submit_report`; table `design_documents` (append-only, versioned with `supersedes_id`). The host writes the signature (model vendor, model, effort, time, research id, version); a manager cannot set it. The report body follows the nine-part template of spec 4.7.4; the host refuses a report missing a section and says which.
3. **Hub integration.** When every assignment is submitted (or the user ends collection early), the host sends all signed reports to the Hub in one host message. The Hub may ask one manager for a follow-up (a new report version).
4. **Design decisions.** Hub tool `record_decisions([{ id, title, chosen_option, rationale, proposed_by, based_on }])`; table `design_decisions` (versioned). The host computes the primary and secondary owner by decision 31 (heterogeneous to the planned Worker vendor first, then the priority list) and stores them; the Hub may not set owners directly. Table `task_decisions` links Tickets and Runs to decision ids; `create_or_update_ticket` and `dispatch_task` accept `decision_ids`.
5. **Final design into the repository.** After the user approves, the host commits the final design document into the project (`docs/design/<date>-<topic>.md`) through the same staged-commit path Workers use, with the signature block kept.
6. **Tests to pin:** a forged signature field is ignored; a report missing a template section is refused with the section named; owners follow decision 31 for one proposer, for two proposers, and when the only proposer shares the Worker's model vendor.

## Batch 11 — problem routing (decisions 22, 32, 33, 34; spec 4.7.5 B)

1. **Priority list.** Table `model_priority`; Settings drag-and-drop order.
2. **`route_problem()` filled in.** Primary owner → secondary owner → priority list; skip a manager that is disabled, shares the Worker's model vendor, or is out of quota (`/api/usage` below a threshold, or a quota error on its last call); a substitute receives the decision record, the original proposal and the original report; no manager → Hub.
3. **Two-stage consultation.** Worker tool `ask_manager({ decision_ids, approach, problem, cause, suggestion })`; table `consultations`. The host sends only `{approach, problem, cause}`; stores `answer_consultation` (immutable); then reveals `suggestion`; `decide_consultation({ choice, reason })` — a `reason` is required when choosing the Worker's suggestion. The final answer goes back to the Worker as a message.
4. **Messages through the host.** Manager↔Worker messages are relayed and stored by `polyclaved`; at most 3 round trips per consultation, then `escalated_to_hub`. Manager tool `escalate_to_hub`.
5. **Gate escalation through routing.** The batch 8 report is routed to the owning manager; the manager may send one fix plan, run as one more revise round on the same gate (persist the admitted `RunPrGateRequest` as `request_json` so the gate can continue; move the review loop into one function both entry points call); if that round still fails, the gate escalates to the Hub.
6. **Tests to pin:** the suggestion is invisible before the manager's first answer is stored; the stored answer cannot be overwritten; quota fallback picks the next heterogeneous manager; the 4th round trip escalates; a manager's fix plan gets exactly one more round.

## Batch 12 — milestone audits (decision 35; spec 4.7.5 C)

1. When decisions are recorded, the host reads the milestones from the final design and creates `milestone_audits` rows: major milestones enabled, minor ones disabled, each with an estimated token cost (from the managers' recent usage per report).
2. Settings lists the switches per project; the user can turn any off at any time.
3. When a milestone's Tickets are all `done`, an enabled audit sends every participating manager the current approved decision version and the implementation summary (merged gates, diffs, open issues); each submits an `audit` document; the Hub summarizes and discusses with the user. A direction change produces a new decision version.
4. **Tests to pin:** an audit compares against the latest approved version, not the first; a disabled audit never runs; turning a switch off mid-run stops before the next manager starts.

## Batch 13 — identity moved to M01, export remains optional (decisions 37, 23)

- **13.1 Project identity:** compute and store `project_id` (git common dir real path → normalized remote → root commit hash). Hub, managers, decisions and exports key on it. Test: two worktrees of one repository and a moved clone resolve to one project.
- **13.0 spike (before 13.2):** in a scratch copy of each vendor home, never the user's real one, check whether a session file placed in Codex `archived_sessions/` with the real `cwd` appears in the Codex app's archive under that project without writing `state_5.sqlite` or `session_index.jsonl`; which rollout fields must change; the same for Claude `~/.claude/projects/<encoded path>/`, agy and dsh. Write the answers into `PLAN-ISSUES.md`; an app that needs its index written is a `direction` question for the user.
- **13.2 Export:** Settings switch (off by default); per-vendor exporter after a Run's last turn; tokens stripped; `cwd` mapped by `project_id`; never overwrite an existing file; every write logged. Codex first, Claude second, agy and dsh where 13.0 found a format.

## Batch 14 — real embedding model (decision 25)

- Bring the user a short list when batch 13 ends (local, CPU-only, Chinese and English; for example `multilingual-e5-small`, `bge-small-zh-v1.5`, `bge-m3`) with size and speed.
- Task A: an `Embedder` trait in `polyclave-store`, the hashed trigram embedder kept as fallback, and an `embedding_model` id per memory row so a model change re-embeds instead of mixing vectors.
- Task B: the chosen model in-process (the runtime crate needs this plan's authorization when written), downloaded only after the user's consent, background re-embedding, hybrid FTS5 + cosine scoring.

## Batch 15 — Mesh (decisions 10, 13; kept by 26)

- This is a natural first use of the design phase: run `start_research` on "how to use `google/agentmesh` in Polyclave" with every manager, then record the decisions.
- Then close the adopted gaps and add a two-daemon test on one machine (two state directories and ports) for `worker_run`, `run_status`, token scope and the per-node concurrency limit. The user runs the real two-machine test.
- **Run preview (user decision, 2026-12-06).** LAN and phone preview is not a Worker feature: a Worker binds its dev server to `127.0.0.1` inside its reserved window and nothing more. The preview comes here, through the daemon: an authenticated **Preview** link on the Run page that proxies to that Run's reserved dev port, the same way remote access works — so a phone on the LAN reaches a Worker's dev server only through the daemon, with its token, and never by a port the Worker opened to the world.

## Batch 16 — lead work inside Polyclave

The three open `detail` items in `PLAN-ISSUES.md` (Workers cannot run the full gates; Ticket `allowed_paths` copied by hand; Task splitting and ordering by hand). Scope after the user's own lead-job decision.

## Batch 17 — non-code tasks (decision 24)

A one-page design note first, approved by the user: where the output goes, network use, write boundary, how the result is shown and closed. `local_only` stays as it is.

## Last

- UI: usage page (`dsh-cost-meter` ring, 24-hour DNA strip, per-turn sparkline), design-phase screens (research progress, signed reports, decisions with owners, consultations, audit switches), then a whole-UI pass against `DESIGN.md`.
- Windows live checks; a Windows sandbox for the Claude Worker and for `scratch_run`.
- Linux host support.
- Native iOS and Android Tauri apps (the Tailscale web page stays the phone client until then).
- README contributors section listing human and AI contributors (decision 38).
- Agent and API expansion: any other agent or API vendor the user adds then (decision 39). MiniMax no longer waits for this stage: since 2026-12-14 its minimal path is in M00 and full role support in M09 ([spec 31](../specs/v5/31-minimax.md)).
