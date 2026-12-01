Verdict: revise (small, README facts only; the three tests are acceptable with nits)

Scope: `d34944d` (tests), `2bd9fa4` and `9be12f3` (README.md, README.en.md). Reviewed by reading the diffs and the code at HEAD; I could not run cargo.

## (a) Tests in `d34944d`

No existing test is changed; the commit only appends tests. No test uses a sleep. Waits use a oneshot channel, `Notify`, the hub stream, and 10 s timeouts.

### Finding A1 (Medium): the completion-sink test cannot detect a double offer
`bins/polyclaved/src/hub_api/tests.rs`, `completion_sink_offers_gate_once_per_settled_run`.
- `gate_offer_counts` counts rows in `hub_input_requests` with `request_id = 'pr_gate_offer:<run>'`. `offer_pr_gate_for_done_locked` (`hub_api.rs` ~1460) already makes that request id idempotent, and the existing `done_gate_offer_is_idempotent_and_disabled_by_default` covers that.
- If the sink fired twice per settle, the count would still be 1 and the test would pass. The final manual `offer_pr_gate_for_done` call only re-proves the existing dedup.
- The test does prove that the sink is wired and offers after a real settle: (1, 0) is only reached if the sink runs.
- The title's "once per settled Run" is therefore only partly exercised. To pin it down, count sink invocations, for example with a counting sink, or compare the number of `hub_enqueue` attempts.

### Finding A2 (Low): weak barrier in the same test
- The test breaks on any stream event for session `"hub"`, not on the offer itself. An earlier hub-session event, such as a run or turn status event, can satisfy it before the sink task (spawned via `runtime.spawn`, `hub_api.rs:800`) has enqueued the offer. The `(1, 0)` assertion could then be flaky.
- Poll the store until the offer row exists, or wait for the specific event, under the 10 s timeout.

### Finding A3 (Info, passes): observer escalation during in-flight review
`pr_gate.rs`, `observer_escalation_during_inflight_review_keeps_escalated`.
- The reviewer blocks on `started` (oneshot) and `release` (`Notify`). The test confirms the gate is `Reviewing`, escalates through the store, and releases the reviewer.
- It then asserts that the final status is `Escalated`, that auto-merge is not armed, and that the SCM saw no `enable` or `merge`.
- Without `set_pr_gate_status_unless_terminal` and the `gate.status != Approved` early return (from `9ba386c`), the final `set_pr_gate_status(Approved)` would overwrite `Escalated`, so the test would fail. It does exercise the fix.
- Nit: it escalates by calling `store.set_pr_gate_status` directly, not through the `scm_observer` function. That is the same store transition, so I accept it.

### Finding A4 (Info, passes): designated-merger retry
- A persistent SQLite trigger fails the `awaiting_merger` write after the comment has been posted and `merger_comment_sha` recorded. The test then drops the trigger and retries.
- It asserts that the comment vector holds exactly one entry with the exact text. Without the `merger_comment_sha` guard, the retry would post a second comment, so the test is a real regression test.
- Nit: the trigger is named `fail_awaiting_merger_once`, but it fails on every write until it is dropped. The name is misleading, not wrong.

## (b) README refresh (`2bd9fa4`, `9be12f3`)

Both languages carry the same structure and content. I checked the Chinese `auto_gate_on_done` line (README.md:103) against the English one and they agree.

### Finding B1 (Medium): `result_source = host` does not exist
- README.en.md `done` bullet (~line 192) and README.md `done` bullet (~line 192) say `result_source = host` for host-verified results.
- The code stores `'agent'` or `'user'` only: `ResultSource { Agent, User }` (`polyclave-proto/src/dto.rs:169`) and the `CHECK (result_source IN ('agent','user'))` (`schema.sql:91`).
- `user` is correct; `host` is wrong. Fix both files to `agent`, or drop the field name.

### Finding B2 (Medium): the agy live-verification claim has no record on this branch
- The verification table says `agy` runs over ACP via `polyclaved __agy-acp-bridge` with only the host MCP, commits through host staging, and was "live-verified 2026-12-01" (README.en.md ~line 212, README.md ~line 212).
- The code matches: `211440a`, `5bd29b5`, `10951d0`, `7589759`.
- HANDOFF.md ends at line 2184 with the batch 4 live checks. It has no agy ACP live record, and the batch 5 plan still lists agy as pending the ACP migration (plan line 107).
- Either append the live-check record to HANDOFF.md, or soften the README to "fakes only" until it exists. As written, the README asserts something the repository cannot back.
- The same applies to "`dsh` ... still pushes its own branch". I found no record of it.

### Finding B3 (Low): apply-protection precondition omitted
- The README says `POST /api/settings/repo-scm/apply-protection` requires `confirm: true`, which matches `http.rs:313-325`.
- HANDOFF (batch 4, Task 7) also records a 409 "turn on protected-branch mode first" when the mode is off. The README omits it, though the section places the feature under protected-branch mode.

### Finding B4 (Low): Mermaid diagram incomplete
- The syntax is valid: edge labels `|Pass|`, `|Failed / Unknown|`, quoted nodes, and `<br/>`.
- The only branch off R1 is `needs_review`. `interrupted` and the case where R1 itself fails are not shown, and `Review --> Gate` is the only forward path. This is acceptable but loose.

### Checked and correct
| Claim | Evidence |
|---|---|
| Tailscale header `Tailscale-User-Login`; `x-agentmesh-node` removed | `auth.rs:73-76`; no remaining `x-agentmesh` in README.md or README.en.md |
| `allowed_paths` is enforced at staging commit, not in the mirror | `stage.rs:226` calls `validate_touched_paths`; `mirror.rs` has no path check |
| `auto_gate_on_done` needs at least one declared `allowed_paths` entry | `hub_api.rs:1478-1487` |
| Seatbelt claims, `CLAUDE_CODE_TMPDIR` private temp, `ls ~/.ssh` and loopback denial, Windows has no confinement | `claude.rs:261-300`, `claude.rs:397-399`, HANDOFF ~2057-2066 |
| Free-plan 403 treated as unknown; preflight refusal; `strict` second-account merge; `local_only` live | HANDOFF 2159-2184 |
| `designated_merger` live hand-merge pending | HANDOFF 2183 |
| `dsh` has no `--model` flag | `dsh.rs:10-11`, `runner.rs:414` |

### Not verified
- "Windows refuses to start Claude Workers": inferred from `default_claude_isolation` returning `None` on non-macOS.
- "Not exposed to MCP" for apply-protection: I found no MCP tool for it.
