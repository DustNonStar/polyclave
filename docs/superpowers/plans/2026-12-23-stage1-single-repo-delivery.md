# Stage 1 work list, single-repository delivery

2026-12-23 UTC · stage 1 authorized by the user on 2026-12-22 (local date), starting with the wake trial. Design: [D37 §4.1](../specs/v5/37-host-autonomous-scheduling.md), [D50 §10](../specs/v5/50-durable-execution.md), [D17](../specs/v5/17-authorization.md), [D28 §7](../specs/v5/28-review-sampling.md), [roadmap](v5/58-roadmap.md). Stage 2 needs the user's confirmation.

Rules as in stage 0: small jobs that merge on their own, Runs through Polyclave, independent review, host gate, exact-head CI, privacy scan. Only the merge reviewer merges.

## Order

| Job | Runs | Needs |
|---|---:|---|
| A `s1-lead-wait` | 2 | none |
| B PerRun inventory, read-only, by the lead | 0 | none |
| C onwards: durable delivery steps, then callers one by one | to be planned | A, B |

Jobs from C on get their own section after B. They follow the stage 1 row of the roadmap: smallest durable steps for one delivery, the three authorization scopes, the project check list, old-test rerun, then JobBranch from review to cleanup, local before hosted. PerRun is deleted only when every condition of D50 §10 is proven.

## Trial: how to wake an open Claude Code session

Checked on 2026-12-23 UTC against the official documentation and in the lead's own desktop session.

| Way | Result |
|---|---|
| A command started with `run_in_background` that ends when something happens | **Chosen.** The end of the command started a new turn in the idle desktop session every time in stage 0. The documentation gives no time limit for the desktop app, and does not state the wake itself, so a manual check stays as fallback. Costs no model use while waiting |
| `claude -p --resume <id>` | Not for an open session. The [documentation](https://code.claude.com/docs/en/sessions) warns that two processes write one transcript and messages can be missing later. The host cannot prove that a session is closed |
| Channels | Research preview. Own channels need a development flag, delivery guarantees and desktop support are not documented. Look again when it is stable |

So the host does not start or resume a vendor client. It offers a wait that ends, and the client's own mechanism does the rest. Any client that can wait for a command can use it. The wait dies with the session, therefore the position must be stored on the host.

## Job A · s1-lead-wait

Today `wait_runs` needs the Run ids in advance, and events during an absence are not reported again. The journal `change_log` already has an increasing sequence.

**A1 `feat(daemon): tell the external lead what needs it next`**

- `GET /api/controller/wait?repo_cwd=&epoch=&timeout=` (1..300 s) and `POST /api/controller/ack` with `repo_cwd`, `epoch`, `cursor`, behind the existing local authentication.
- One stored position per project, the last journal sequence that the lead confirmed. Reading never moves it. An ack only moves it forward, never past the journal head, and only for the current epoch in `external_hub` mode. A repeated ack is harmless.
- Items come from the present state of what changed after the position, one per object, only for this project: a Run that ended and is not resolved and whose Ticket is active, a gate that needs attention, a Ticket that waits for the user. Use the shared attention rules in `polyclave-proto`. Something already handled is not reported.
- One wake per Ticket: a `done` Run is held back while another Run of its Ticket is pending or running. Anything that needs attention answers at once. An answer contains everything known, held items too.
- The answer has the cursor to acknowledge and per item sequence, topic, id, status, Ticket id. No instructions, reports, titles, paths or secrets.
- No stored position yet, or a trimmed journal: answer at once with the open items of the project, at most 50 plus the total, and say `resync`.
- Another mode or epoch, also while waiting: a distinct conflict answer. It never answers with items for a lead that has lost control.
- Waiting changes no state, starts no Run and wakes no Hub. Shutdown ends a wait at once.

**A2 `feat(cli): add polyclaved wait`**

- `polyclaved wait [--repo <path>] [--ack <cursor>] [--timeout-secs <n>]`. Default repository is the current folder, default time 3 hours. It acknowledges first if asked, then waits, prints one JSON line and ends.
- Exit codes: 0 items, 124 time over, 5 control lost, 4 daemon not reachable for two minutes, 2 usage. A daemon restart in between does not end the wait. It never starts a daemon.
- Real path test: a real daemon process, a Run that ends, the command prints it and ends. Without ack a second call prints the same item, with ack it waits. A daemon restart during the wait loses nothing.
- Short section in `scripts/lead/README.md`: start it in the background after each dispatch, one at a time, treat a wake as a hint and read the state.

Paths A1: `crates/polyclave-store/`, `crates/polyclave-proto/src/attention.rs`, `bins/polyclaved/src/`. Paths A2: also `bins/polyclaved/tests/` and `scripts/lead/README.md`.

Out of scope: starting or resuming vendor clients, the internal Hub wake, notification channels, CI events, any page change.

## Budget, trial limits

| Line | Limit |
|---|---:|
| Worker | 20 |
| Review | 15 |
| Infrastructure faults | 4 |
| All | 36 |

The lead raises a limit itself if needed and records the reason in HANDOFF.md.
