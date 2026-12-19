# A-class follow-up group 5a · `a-recovery`: budget block versus pause, frozen council seats, replay by real phase

**Why (user, 2026-12-18: "写第 5 组清单").** Step 1 of the development order in `NEXT.md`. A-class follow-up group 5 from `docs/superpowers/reviews/2026-12-17-a-class-followup/astra-review.md` ("优先修复与验收" item 5: 恢复、并发与使用体验). Group 5 has six rows, so it is split into two jobs of three Tasks each (AGENTS.md delivery rule 1). This job takes the three recovery and concurrency rows: S5a-C08, S3-C04, S3-C10. The other three rows (R36, S3-C05, R70) are `a-config-notify` (`docs/superpowers/plans/2026-12-18-polyclave-v5-a-config-notify.md`). Tracking keys and acceptance come from `docs/superpowers/plans/v5/57-tracks.csv` and `57-members.csv` (R16 准入补偿, R02 恢复归属, R43 恢复输入). The review's links point at main `ff32a8d`; line numbers below are for main `6300b51`. Locate code by function name where they drift.

**Starting point.** main `6300b51`. The merge reviewer checked each finding against this commit:
- **S5a-C08.** `crates/polyclave-core/src/runs/reservation.rs` `release_unstarted` (~60–92) gives a Run back to the Ticket (`runs_used-1`) but leaves a Ticket in `blocked_on_user`. A Ticket enters `blocked_on_user` for two different reasons: budget exhaustion (`crates/polyclave-store/src/hub.rs` ~1601, ~1617; `remote_dispatch.rs` ~260; `crates/polyclave-hub/src/triage.rs`) and a deliberate pause by the lead or user (`bins/polyclaved/src/hub_api/tools.rs` ~651, the ticket status update). The store cannot tell them apart, so a refund never unblocks a budget block, and `extend_ticket_budget` (~1501–1524) would unblock a manual pause that happens to sit at its limit.
- **S3-C04.** A council plan freezes seats as `RolePresetDto` (vendor, model, effort) only (`crates/polyclave-hub/src/council/replay.rs` `effective_seats` ~51–62; `Plan`). On resume, `bins/polyclaved/src/hub_api.rs` `resolve_policy_council_participants` (~2352–2390) takes the first available participant with the same vendor (`available.iter().find(|p| p.vendor == seat.vendor)`), and a missing model becomes `"default"`. With two profiles of one vendor (two `openai_compat` profiles, or two Manager sessions), a resumed council can run a seat on a different profile than the one that produced its checkpoints.
- **S3-C10.** `bins/polyclaved/src/hub_api.rs` ~4519–4526 maps `Error::NotStarted | Error::Profile | Error::Credential | Error::CancelledBeforeStart` to end reason `never_started`. `crates/polyclave-store/src/hub.rs` `end_without_reply` (~940–990) requeues the inputs of a `never_started` turn. An API Hub turn (`crates/polyclave-hub/src/api_provider.rs` ~140–160) re-reads the profile and credential on every round of its tool loop, so a turn that already executed tools and then fails a later round's profile or credential check is requeued and its tools can run twice. In the other direction, refusals that happen before anything was sent (the DSH change `bce0ed0`) can end as `exit` and lose their automatic retry.

## Dispatch

New Ticket, budget 5 Runs (three Workers, one review, one fix). Workers `agy` / `gemini-helium-high` / `high` (user, 2026-12-18 late). Review `dsh` / `deepseek-official/deepseek-flash` / `max`, `review_only`. Branch `lead/a-recovery` from main `6300b51`. Workers run only the tests they add or touch (a full `cargo test --workspace` hangs in Worker sandboxes on host-only tests); the host gate runs the rest. Send the early check line after Task 1; post the ready line when the work is done. Every Gemini commit carries the Gemini co-author line from AGENTS.md rule 6. Test fixtures must not contain literal home or user paths; build them at run time (`scripts/privacy-scan.sh` scans every commit). Never call any RunPod or GitHub MCP tool.

### Task 1 · S5a-C08 — a refund lifts a budget block, never a pause

Commit: `fix(core,store): tell budget blocks from pauses when Runs are refunded`

Allowed paths: `crates/polyclave-store/src/hub.rs`, `crates/polyclave-store/src/remote_dispatch.rs`, `crates/polyclave-store/src/writer.rs`, `crates/polyclave-store/src/schema.sql`, `crates/polyclave-store/src/lib.rs`, `crates/polyclave-store/tests/**`, `crates/polyclave-core/src/runs/reservation.rs`, `crates/polyclave-core/tests/**`, `crates/polyclave-hub/src/triage.rs`, `bins/polyclaved/src/hub_api/tools.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. Record why a Ticket is blocked: budget or pause. An additive column or table with a migration; existing `blocked_on_user` rows count as budget blocks when `runs_used >= max_runs`, otherwise as pauses.
2. Every budget path (store `hub.rs`, `remote_dispatch.rs`, `triage.rs`) records "budget". The ticket status update in `tools.rs` records "pause".
3. `release_unstarted` lifts a budget block back to `active` once `runs_used < max_runs` after the refund, with a Ticket change event. A paused Ticket stays paused after a refund.
4. `extend_ticket_budget` lifts only a budget block. A paused Ticket stays paused, with its new limit.
5. Do not change the public ticket status values. The reason may be shown in the Ticket DTO only as an additive field.

**Acceptance through the real path.** In an isolated store, through the production dispatch path: a Ticket at its limit is blocked by a dispatch, then a Run that never started is interrupted and refunded, and the Ticket is `active` again and accepts the next dispatch. Same sequence on a Ticket the lead paused: it stays paused after the refund and after `extend_ticket`. Both fail on main `6300b51`. Name every existing test changed in the commit body with the reason.

### Task 2 · S3-C04 — a resumed council runs each seat on its frozen profile

Commit: `fix(hub,daemon): freeze council seat profiles across resume`

Allowed paths: `crates/polyclave-hub/src/council.rs`, `crates/polyclave-hub/src/council/**`, `bins/polyclaved/src/hub_api.rs` (council participant resolution only) and its council test modules, `bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs`, `crates/polyclave-proto/src/**` (additive only, if a DTO needs a field), `apps/polyclave-app/ui/src/generated/proto.ts` (generated only), `HANDOFF.md`, `PLAN-ISSUES.md`.

1. When a council plan is first made, freeze for each seat the profile that was actually resolved (profile id or the one-shot vendor CLI), the concrete model the provider will use and the effort. Store them in the plan with its digest, so a changed seat changes the digest.
2. On resume, resolve each seat by its frozen profile, never by vendor alone. If that profile no longer exists or no longer offers that model, pause the council with a clear reason before any provider call. Do not silently pick another profile of the same vendor.
3. A plan saved before this change (without frozen profiles) resumes only if its vendor matches exactly one available profile; otherwise it pauses with the same reason.
4. New councils and single-profile setups behave as today.

**Acceptance through the real path.** Through the production council start and resume path in `hub_api.rs`, with two registered profiles of one vendor that answer differently (fake providers): start a council so a seat runs on profile B, stop it after a checkpoint, reorder or re-register the profiles so vendor lookup would now find A first, resume: the seat still runs on B and reuses its checkpoint. Removing B pauses the council without any provider call. Fails on main `6300b51`. Name every existing test changed in the commit body with the reason.

### Task 3 · S3-C10 — replay only a turn whose provider call never went out

Commit: `fix(hub,store): decide Hub turn replay from the turn's real phase`

Allowed paths: `crates/polyclave-hub/src/api_provider.rs`, `crates/polyclave-hub/src/cli_provider.rs` (end-reason classification only), `crates/polyclave-hub/src/lib.rs`, `crates/polyclave-store/src/hub.rs`, `crates/polyclave-store/tests/**`, `bins/polyclaved/src/hub_api.rs` (Hub turn end-reason mapping only) and its test modules, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. An API Hub turn records, durably and before it happens, that its first provider request is going out, and records each executed tool call.
2. The end reason comes from that record, not from the error type alone. Nothing sent and no tool run → `never_started` (inputs requeue, automatic retry stays). Any request sent or tool run → `host_lost` or `exit` (inputs are not requeued, so no tool runs twice). This includes a later round's `Profile` or `Credential` failure.
3. CLI Hub turns keep their release-marker logic. A refusal that happens before the CLI starts (including DSH refusals reclassified by `bce0ed0`) ends as `never_started`, so it keeps its retry.
4. Recovery after a host restart (`hub_recover_inputs`, `end_without_reply` with `recovered`) applies the same rule.

**Acceptance through the real path.** Through the production Hub turn path with an API provider fake: round 1 calls a tool that appends to a counter file, round 2 fails the credential check. The turn is not requeued and the counter is 1 after the session continues. A turn whose first request fails the profile check before sending is requeued and succeeds on retry. A DSH CLI refusal before start keeps its retry. The first case fails on main `6300b51`. Name every existing test changed in the commit body with the reason.

### Not in this job

`a-config-notify` (R36, S3-C05, R70); the loose gaps (squash settlement, Hub HostToolsOnly turn loss, `profile_models` unfiltered patch); the stall-watch follow-ups; any UI change beyond generated `proto.ts`.
