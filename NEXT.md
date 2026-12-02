# Next job: vendor quota/balance queries, then batch 6B (merge modes, UI and README)

**Immediate next item (user, 2026-12-02):** **Vendor quota / balance queries** for `agy`, `dsh`, `claude`, and `codex` (probe each CLI/adapter's exact non-interactive quota/balance mechanism — `agy usage --json`, `dsh` `deepseek-account`, `claude`, `codex` — then expose a unified host endpoint and UI display without leaking credentials). Ask the user to confirm the probe/plan before dispatching.

Batch 6A and Batch 6B Task 2 are closed (see `HANDOFF.md`, "Lead handover: Gemini → Mac Gemini (after batch 6B Task 2)"). The batch 6B work list (`docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md`) has been revised for Batch 6B:

1. **Task 1 dropped** (agy over ACP for the Hub and the PR Gate reviewer): completed in batch 6A Task A.
2. **Sandbox section replaced** with spec decisions 19 and 20 (`agy` and `dsh` Workers run under the host Seatbelt profile; `dsh` uses its own login and configured models).
3. **Dispatch models updated** to the current ones below.
4. **Batch 6A carry-overs folded into Task 2**:
   - a failed PR Gate records its reason (`status_detail`) on the gate;
   - Hub `agy-cli` / `dsh-cli` profiles can list and pick models (`dsh` from the user's headless profile, `agy` from `agy models`);
   - fix the flaky `scm_events_route_to_the_owning_hub_and_wake_it` (count only host messages);
   - add `~/.config/gcloud` to the Seatbelt sensitive-read denials;
   - clean up Batch 6A review nits (deduplicate `PassThroughIsolation` in `crates/polyclave-core/tests/worker.rs`, add negative tty assertion in the macOS Seatbelt PTY test);
   - close the 32 finished `active` Tickets once Ticket close exists (in Task 5).
5. **README** (Task 4) also covers `agy`, `dsh`, `polyclaved mcp-lead`, the Worker sandbox model (decisions 19 and 20), and merge modes.

Remaining tasks: refusal reasons, Ticket close, test debt, and 6A carry-overs (Task 2), per-repository merge modes and automatic Ticket close (Task 3, decision 18), UI and README (Task 4), live check (Task 5).

Models (user, 2026-12-02, current; all models default to `medium` effort unless the user specifies otherwise):
- Workers: `codex` / `gpt-6.1-terra` / effort `medium` (5-question adversarial self-review before committing).
- Reviewers: `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id). If a vendor hits its quota, stop and ask the user.

Ask the user before dispatching.
