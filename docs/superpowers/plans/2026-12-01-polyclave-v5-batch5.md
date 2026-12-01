# Polyclave v5 — batch 5: Hub can open gates by itself, refusals say why, gate hardening, UI follow-ups, README refresh

- **Base:** latest `main`. P0 batch 4 is closed and live-checked; see the last two sections of `HANDOFF.md`. The P0 priority queue in `HANDOFF.md` is now empty. This batch closes the open `detail` items in `PLAN-ISSUES.md` and the P1 README item, before P2 (the `agy` ACP and `dsh` model work).
- **Source:**
  - `PLAN-ISSUES.md` open items:
    - P0 batch 3 Part 4b nits;
    - P0 batch 4 review nits;
    - the Hub `run_pr_gate` tool finding from the batch 4 live check.
  - `HANDOFF.md` priority queue item 2 (P1 README).
- **Dispatch:**
  - One Polyclave Run per Task (`codex` / `gpt-6.1-terra` / `medium`). Each Task is reviewed by one `claude` / `claude-sonnet-5-5` / `medium` Run.
  - Tasks 1 and 2 touch different files and run in parallel from `main`.
  - Task 3 (UI) starts after Task 1 is merged, because it shows Task 1's reasons.
  - Task 4 (README) starts last, so it describes the merged behaviour.
  - Task 5 is the lead's live check.
- **Ticket paths:** the implementation Ticket's `allowed_paths` include `crates`, `bins`, `apps/polyclave-app/ui/src`, `apps/polyclave-app/ui/tests`, `apps/polyclave-app/ui/package.json`, `DESIGN.md`, `README.md`, `README.en.md` and `PLAN-ISSUES.md`. Batch 4 left `DESIGN.md` out by mistake.
- **Gates (host, every Task):** the same as batch 4:
  - fmt, clippy `-D warnings`, workspace tests;
  - for proto or UI changes: the proto check, `tsc`, build and browser tests;
  - the privacy scan;
  - native macOS and Windows CI on the merged head.

## Hard rules

These are batch 3's Hard rules 1–6 unchanged, including the standing test-literal authorization; read them in `docs/superpowers/plans/2026-11-30-polyclave-v5-p0-batch3.md`. In addition:

1. **A refusal states its cause.**
   - Every new or changed refusal text is a short sentence that says what to do.
   - It never contains a token, a raw upstream body, or a local path outside the repository.
2. **UI changes** ship with their `DESIGN.md` entry in the same commit (AGENTS.md).
3. **Browser tests** print one `"<name> <width>x<height> ok"` line per width, like the existing ones.

## Task 1 — The Hub opens gates by itself, and refusals say why

Commit `fix(hub): let the hub open gates with defaults and give every refusal a reason`.

Do:
1. **`run_pr_gate` tool** (`bins/polyclaved/src/hub_api/tools.rs`, `RunPrGateTool` about line 553, and its schema in the tool list):
   - `branch` and `pr_title` become optional. `prepare_pr_gate_run` already falls back to `polyclave/<runId>` and the instruction's first line.
   - The tool description says the host fills the repository, branch, title and reviewer when they are omitted.
   - Remove both fields from the schema's `required` list.
2. **Ticket creation** (`bins/polyclaved/src/hub_api/http.rs` `ticket`, about line 505, and the `create_or_update_ticket` tool): map `triage.explicit` errors to their causes instead of "Could not create ticket in the current state". Read `crates/polyclave-hub/src/triage.rs` `explicit` for the error kinds. At least:
   - `max_runs` out of range: "max_runs must be between 1 and <max>";
   - unknown or foreign message: "message not found in this session";
   - message already used: "this message already has a ticket";
   - Hub turn still running: "stop the Hub turn before creating a ticket".

   Keep the 409 or 400 status that fits each kind.
3. **PR gate HTTP refusals.** `map_hub_err` (`http.rs`, about line 540) returns the message for `Error::Refused(msg)`, keeping status 409 and code `conflict`. `POST /api/pr-gates/{run}/run` maps `PrGatePrepError::Invalid(msg)` and `NotFound` to `Refused` exactly as the tool does today. The paused host stays `Policy`; batch 3 pinned that test.
4. **Tests:**
   - the tool starts a gate with only `run_id` (fake SCM), and its schema no longer requires `branch` or `pr_title`;
   - each ticket refusal text;
   - an HTTP gate refusal carries the `Invalid` text.

   Do not change any existing test, except where an existing test asserts the generic ticket text; then record it in `PLAN-ISSUES.md` with the old and new text.

## Task 2 — Gate hardening (batch 3 and 4 review nits)

Commit `fix(hub): harden pr gate state against retries and races`.

Do:
1. **No second approval comment.** Designated-merger approval (`crates/polyclave-hub/src/pr_gate.rs`, about line 1998) records the posted comment before setting `AwaitingMerger`, in a new nullable `pr_gates.merger_comment_sha` column holding the SHA it approved. A retry after a store failure that finds the column equal to the head does not comment again. (Batch 4 Task 3 N1.)
2. **The observer wins over a still-running review.** When the observer escalates (`merged_without_host_approval`, `closed_by_merger`, a head mismatch), later status writes from the running gate task must not overwrite `Escalated`. Add a guarded store write, `set_pr_gate_status_unless_terminal`, that refuses to change `Escalated`, `Merged` or `Failed`, and use it on the review and revise path. (N5.)
3. **A PR closed while `Reviewing` or `ReviseRequested`** escalates as `closed_unmerged` for every GitHub policy (single-account, strict, designated merger), with a Hub notice. (N6.)
4. **Auto gate:**
   - a Run with no Ticket never starts an automatic gate; it gets the offer notice only. (Batch 3 Part 4a.)
   - the gate-start mutex becomes per Run, keyed by Run id, instead of hub-wide. (Part 4a.)
5. **Tests** for each item, including a direct test of the completion sink that offers a gate exactly once per settled Run (Part 4a: "the completion sink is not tested"). New column via the live-schema pattern, with no `user_version` change.

## Task 3 — UI follow-ups

Commit `fix(ui): confirm in place, explain gate modes and refusals`.

Do:
1. **Replace the native `confirm`** for "Also turn on protection on GitHub" (`apps/polyclave-app/ui/src/views/settings.ts`) with the Second Tap pattern in `DESIGN.md`:
   - the first tap turns the button into a confirm row naming the repository and branch, with Confirm and Cancel;
   - Confirm sends;
   - Escape or Cancel restores the button.

   Remove the exception line from `DESIGN.md` and describe the row there.
2. **PR gate dialog** (`apps/polyclave-app/ui/src/views/flows.ts`):
   - the `local_only` policy line reads "Merge: local result branch only" instead of repeating the field label;
   - on a re-run (no defaults), show the gate's own `scm_policy` and `merger_login` as the policy line;
   - the read-only repository field uses the existing disabled style from the stylesheet instead of `opacity: .45`. Name the token in `DESIGN.md`.
3. **Refusal texts:** every gate, ticket and settings call shows the server's message text (Task 1) in its error line, never only "failed".
4. **Repository merge section:**
   - a new, unsaved card with the box unchecked keeps Save disabled;
   - if the reload after a successful save fails, show "Saved; reload to refresh" instead of an error on the stale card;
   - if one of the two initial requests fails, still render the editors from the one that succeeded.
5. **`tests/repo-scm-settings.mjs`:**
   - prints its ok lines;
   - asserts the "add a reviewer account first" hint, a server error text, the apply result text, the confirm row (no call on Cancel), and the gate dialog's policy line for `designated_merger` and `local_only`;
   - moves the dialog assertion out of the event handler.

   Update `tests/pr-gate-defaults.mjs` only where the `local_only` line text changes. That is the one authorized change to an existing test.
6. **i18n** in English and Simplified Chinese. **Hand check** at 1440 and 375 per AGENTS.md, by the lead.

## Task 4 — README refresh (P1), Chinese and English kept in step

Commit `docs: refresh the readme for gates, sandboxing and adapter limits`.

Do, in both `README.md` and `README.en.md`, with the same content in each language:
1. Remove the stale `x-agentmesh-node` sentence (`README.md:126`). Mesh routes no longer use that header; check `bins/polyclaved/src/auth.rs`.
2. Update the verification table:
   - the Claude Worker `Bash` tool inside Seatbelt is live-verified (batch 3 Task 5, `CLAUDE_CODE_TMPDIR`);
   - Windows has no Claude Seatbelt confinement;
   - `agy` R1 MCP is pending the ACP migration;
   - `dsh` has no `--model` flag.
3. **A "PR Gate modes" section** describing, from the merged code:
   - single-account, the default: one token, a `COMMENT` review, your approval, a merge at `expectedHeadOid`;
   - the preflight refusal when GitHub requires an approving review;
   - free-plan private repositories, where protection reads return 403 and are treated as unknown;
   - per-repository protected-branch mode: second account (`strict`) or designated merger;
   - local-only for repositories without a GitHub origin;
   - applying protection on GitHub on request;
   - `auto_gate_on_done`.
4. **Clarify:**
   - where `allowed_paths` is enforced (the staging commit and the PR Gate scope check, versus the mirror);
   - the two sources of `done` (host-verified versus a hand `accept`);
   - the failure path "R1 failed → `needs_review`" in the Mermaid diagram.
5. Trim internal jargon on the first screen: replace Stage, Batch and Attempt names with plain words. No content about unshipped features.

## Task 5 — Live check (lead, on the host)

1. **The Hub opens a gate by itself.** On the free-plan scratch repository, ask the Hub "open the PR gate for <run>" and see it start a gate with only the Run id.
2. **Designated merger, end to end,** on the private acceptance sandbox with the second account as merger. It needs the user to merge on GitHub as that account; the lead asks first.
   - The PR is requested for review from the merger.
   - Approving in Polyclave posts one comment and shows "Waiting for … to merge on GitHub".
   - After the merger merges, the observer records `merged` and names the merger.
3. **A ticket refused** for `max_runs` over the limit shows the new text.
4. **Record** the results in `HANDOFF.md`.

## Done means

- All gates are green on every Task and on the merged head, including native macOS and Windows CI.
- Each Task has been reviewed.
- Task 5 has been run and recorded.
- The open `detail` items in `PLAN-ISSUES.md` named above are marked resolved, or carried forward with a reason.
