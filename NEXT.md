# Next job: batch 6B — refusal reasons, Ticket close, merge modes, UI and README

Batch 6A is closed (see `HANDOFF.md`, "Lead handover: Claude → Gemini (after batch 6A)"). The batch 6B work list is `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6.md`, written before batch 6A. Before dispatching, the lead revises it:

1. **Drop Task 1** (agy over ACP for the Hub and the PR Gate reviewer): done in batch 6A Task A.
2. **Replace the "Sandbox decision" section** with spec decisions 19 and 20: agy and dsh Workers run under the host Seatbelt profile; dsh uses its own login and configured models.
3. **Update Dispatch models** to the current ones below.
4. **Add the batch 6A carry-overs** to Task 2 (or a new task):
   - a failed PR Gate records its reason on the gate;
   - Hub `agy-cli` / `dsh-cli` profiles can list and pick models (dsh from the user's headless profile, agy from `agy models`);
   - fix the flaky `scm_events_route_to_the_owning_hub_and_wake_it` (count only host messages);
   - add `~/.config/gcloud` to the Seatbelt sensitive-read denials;
   - close the 32 finished `active` Tickets once Ticket close exists.
5. **README** (Task 4) also covers `agy`, `dsh`, `polyclaved mcp-lead`, the Worker sandbox model (decisions 19 and 20) and merge modes.

Remaining tasks after the revision: refusal reasons and Ticket close (Task 2), per-repository merge modes and automatic Ticket close (Task 3, decision 18), UI and README (Task 4), live check (Task 5).

Models (user, 2026-12-01, current):
- Workers: `agy` / `gemini-4-hydrogen-medium` (effort is part of the model id); every Worker runs the 5-question adversarial self-review before committing.
- Reviewers: `claude` / `claude-sonnet-5-5` / effort `medium`. If a vendor hits its quota, stop and ask the user.

Ask the user before dispatching.
