# Stage 3A Independent Review — Role Presets & 3-Tier Review Modes

- **Range:** `main..HEAD` = `636f6bd..1adf201`
- **Plan:** `docs/superpowers/plans/2026-11-28-polyclave-v5-stage3a-role-presets-review-modes.md`
- **Reviewer:** Claude Opus 5.5 (independent, adversarial)
- **Date:** 2026-11-29

## Method and limitations (read first)

The Bash tool was unusable in this review sandbox (every call failed with
`EPERM: operation not permitted, mkdir '/private/tmp/claude-501/...'`), and no
Grep/Glob tool was available. As a result:

- I could **not** run `git diff 636f6bd..1adf201`, `git log`, `cargo test`,
  `cargo clippy`, `npx tsc`, or the Playwright suite.
- The review was done by reading the **HEAD versions** of the files the plan
  names (plus their direct callers), with the `Read` tool:
  `polyclave-store/src/role_presets.rs`, `polyclave-adapters/src/{lib,claude,codex}.rs`,
  `polyclave-hub/src/{cli_provider,pr_gate,council,provider,api_provider}.rs`,
  `polyclave-core/src/{runs,runner}.rs`, `bins/polyclaved/src/hub_api.rs`,
  `hub_api/{http,tools}.rs`, `ui/src/views/{settings,flows}.ts`,
  `ui/src/state/store.ts`, `ui/tests/role-presets-review-modes.mjs`,
  `ui/package.json`.
- **Not verified:** whether pre-existing tests were edited, weakened, or
  skipped (that needs the diff). Adding the new required fields
  (`WorkerContext.reasoning_effort`, `ReviewerSpec.reasoning_effort`,
  `RunPrGateRequest.review_mode`, `CouncilParticipant.reasoning_effort`,
  `StartCouncilRequest.review_mode`) to struct literals *forces* edits to
  existing test fixtures. Check those edits by hand against plan rule 2: they
  should be mechanical `: None` additions only, with no assertion changes.

Every finding below is anchored to code I read at HEAD.

---

## Critical

None found. I did not find a change that breaks I1, R1, the
same-vendor-reviewer refusal, or the Seatbelt confinement of the Claude
Worker. The Worker argv changes only add `--effort <level>` /
`-c model_reasoning_effort="<level>"` before the `--` separator, and the
Seatbelt profile is unchanged.

---

## High

### H1. PR Gate and Council CLI reviewers drop `reasoning_effort` entirely
- **Where:** `bins/polyclaved/src/hub_api.rs:158-277` (`OneShotCliModelProvider::complete`). Argv is built at `:196-232`; `request.reasoning_effort` is never read (only `request.model` at `:184`).
- **Impact:** The whole reviewer/council side of Stage 3A has no effect in
  production. `ReviewerSpec.reasoning_effort` → `ReviewWorktreeRequest.reasoning_effort`
  (`pr_gate.rs:1184`) → `HubRequest.reasoning_effort` (`hub_api.rs:411`) reaches
  the provider and is then discarded. The same happens for council seats
  (`council.rs:156`). A user who sets the Reviewer to `xhigh`, or blind seats to
  `max`, gets the CLI default. The UI and the HTTP round-trip test both report
  success (`role-presets-review-modes.mjs:89`), which hides the gap. This fails
  plan Task 3.1 ("CLI Reviewer path passes it through to the Task 2 CLI arguments").
- **Fix:** In the `Vendor::Codex` arm, add
  `cmd.args(request.reasoning_effort.map(codex_effort_args).into_iter().flatten())`
  before `"-"`. In the `Vendor::Claude` arm, add `claude_effort_args(e)`.
  Both helpers are already exported from `polyclave_adapters`. Add a unit test
  that records the argv (inject the executable or factor out an
  `one_shot_args(vendor, model, effort)` function) and asserts
  `model_reasoning_effort="xhigh"` for `Max`/Codex and `--effort max` for Claude.

### H2. The Hub role preset is never applied: the CLI Hub and API Hub paths always send `None`
- **Where:**
  - `bins/polyclaved/src/hub_api.rs:1552` calls `CliHubProvider::reply(...)`, which hard-codes `None` (`crates/polyclave-hub/src/cli_provider.rs:274-282`). `reply_with_effort` is only reachable through `ClaimedCliProvider` (`cli_provider.rs:395-401`), and the daemon's drain loop never uses that type.
  - `bins/polyclaved/src/hub_api.rs:1601-1606` (`api_turn`) builds `HubRequest { reasoning_effort: None, .. }`.
  - Nothing in `process()` reads `get_role_presets()` for `AgentRole::Hub`.
- **Impact:** Settings → Role presets → Hub (`settings.ts:317`) saves a value
  that nothing reads. Task 2.5's CLI Hub effort plumbing is dead code in
  production, and the plan's goal 1 ("hub … bound and applied
  automatically") is not met.
- **Fix:** In `process()`, read the `AgentRole::Hub` preset inside the existing
  `blocking` closure. Call `reply_with_effort(..., preset.reasoning_effort)`
  (make it `pub`) instead of `reply`. Decide whether the Hub preset's
  `vendor`/`model` should also drive the session's profile, or remove those
  fields from the Hub card to avoid misleading the user. Add a daemon test
  with a fake `CliTransport` that asserts `Conversation.reasoning_effort` is the
  saved preset value.

### H3. Worker `reasoning_effort` lives only in memory; idempotent `dispatch_task` replays break after a restart
- **Where:** `crates/polyclave-core/src/runs.rs:49` (`gate: Arc<Mutex<HashMap<String, ReasoningEffort>>>`), insert at `:241-243`, idempotency compare at `:159`, reads at `:278`, `:452`, `:767-772`. Combined with `bins/polyclaved/src/hub_api/tools.rs:436-443`, which always injects `Medium` for codex/claude.
- **Impact:**
  1. **Idempotency regression:** after a daemon restart the map is empty. Any
     Hub replay of a codex/claude `dispatch_task` with the same `request_id`
     now carries `Some(Medium)` (or the preset value), compares unequal to
     `None`, and returns `ConflictError`. Before this change, the replay
     returned the original Run. The Hub turn sees "tool request refused" for
     work that was in fact admitted.
  2. **Silent downgrade:** retries, worker chat, corrections (`runner.rs:332`
     via `old_work`), and PR-gate revisions (`begin_revision`) of a Run admitted
     before a restart lose the explicit effort. `worker_effort` then falls back
     to `Medium`, so an `xhigh`/`max` Run quietly continues at `medium`.
  3. The map is never pruned, so it grows by one entry per Run for the life of
     the process.
- **Fix:** Persist the effort on the Run. Add a nullable `runs.reasoning_effort`
  column through the runtime idempotent upgrade pattern (`pragma_table_info`
  check; **do not** bump `user_version`), write it in the admission
  transaction, and read it in `begin`/`begin_revision`/`old_work`. Compare the
  persisted value in the replay check. Then delete the in-memory map, which
  also removes the lock-scope change in M6. Add a test: admit with `Xhigh`,
  drop and reopen the `RunManager`, replay → `Ok((run, false))`, and `begin()`
  yields `Some(Xhigh)`.

### H4. `dispatch_task` merges Worker preset fields across vendors
- **Where:** `bins/polyclaved/src/hub_api/tools.rs:419-435`.
- **Impact:** Each key is filled independently. If the Hub passes
  `vendor: "claude"` and leaves out `model`, and the Worker preset is
  `{vendor: codex, model: "gpt-…-codex", reasoning_effort: xhigh}`, the Run is
  admitted as **claude + a Codex model name + xhigh**. The Claude CLI then
  fails on an unknown model. With `vendor: "dsh"`, any preset model makes
  every Run fail with `DshModelUnsupported` (`adapters/src/lib.rs:28`).
  Explicit overrides are therefore not safe, which goes against the plan's
  "explicit parameters take precedence" rule.
- **Fix:** Apply the preset's `model`/`reasoning_effort` only when the
  effective vendor equals `preset.vendor` (vendor unset, or explicitly the
  same). Otherwise leave them unset and let the `Medium` fallback apply. Add a
  test for "explicit vendor ≠ preset vendor ⇒ preset model not applied".

### H5. PR Gate cannot be started from the UI in either blind mode
- **Where:** `apps/polyclave-app/ui/src/views/flows.ts:202-207` always sends exactly one explicit reviewer and no `review_mode`. `bins/polyclaved/src/hub_api.rs:1279-1284` takes `mode` from the policy and the explicit single reviewer. `crates/polyclave-hub/src/pr_gate.rs:799-808` requires `minimum = 2` for non-daily modes → `Error::Policy`.
- **Impact:** When the policy is `token_saver_blind` or
  `milestone_cross_review`, every "Open/Run PR Gate" from the UI is rejected,
  even though the dialog says "Review mode: Token-saver blind"
  (`flows.ts:219`). The browser test does not catch this: its fake daemon
  answers the POST with 200 whatever the body is
  (`tests/role-presets-review-modes.mjs:36-39`), and it asserts the
  single-reviewer body as correct (`:132`).
- **Fix:** Pick one rule and enforce it consistently. Either:
  - in blind modes, have the dialog omit `reviewers` (so the server assembles
    the policy's `blind_seats`) and show the seats read-only; or
  - send `review_mode: 'daily_heterogeneous'` when the user names a single
    reviewer.

  Add a daemon integration test that posts the dialog's exact body under each
  mode, so the contract is checked against the real handler instead of a mock.

---

## Medium

### M1. Blind policy with zero seats is accepted but cannot work
- **Where:** `crates/polyclave-store/src/role_presets.rs:100-112` only rejects `len() == 1`, and the store test locks this in (`:247-252`). `bins/polyclaved/src/hub_api.rs:1285-1312` then falls back to the single Reviewer preset, which `admit_pr_gate` rejects (`pr_gate.rs:799-808`). The UI hint promises "Leave seats empty to use the default fallback" (`settings.ts:349`).
- **Impact:** Saving `token_saver_blind`/`milestone_cross_review` with no seats
  makes every PR gate without explicit reviewers fail with a policy error. No
  ≥2-seat heterogeneous fallback exists.
- **Fix:** Either reject empty seats for blind modes in `set_review_policy`,
  or build a real fallback: at least 2 seats from
  `resolve_default_reviewers` plus the Reviewer preset, with at least one
  heterogeneous seat. Make the UI text match.

### M2. Milestone council cross-review results are thrown away, and the second round never sees the original task
- **Where:** `crates/polyclave-hub/src/council.rs:422-504`.
  - The revised proposals (`critiques`) only feed escalation reasons
    (`:499-503`). They are not persisted as proposals, and the final choice
    (`:505`, `:523`) uses only round 1.
  - The round-2 call passes `prompt = "Cross-critique these anonymized proposals…" + summary`
    as the **task** (`:442`, `:470`), so the original `req.prompt` is missing
    from the second round.
- **Impact:** This does not deliver the plan's "cross-review and correction →
  final decision". Milestone councils cost N extra model calls and still
  decide on first-round output. Second-round reviewers critique without the
  requirements.
- **Fix:** Include the original task in the round-2 prompt. Persist the
  round-2 payloads (for example as revised proposals per label, or a
  `cross_review` field), and use them in the final selection/escalation. Add a
  test that the selected proposal reflects the round-2 revision.

### M3. Blind redaction only removes the vendor slug and model id
- **Where:** `crates/polyclave-hub/src/pr_gate.rs:1156-1162`, `:1206-1213`; `council.rs:435-441`.
- **Impact:** A reviewer that writes "As GPT-5…", "Anthropic's…", "Gemini",
  "DeepSeek", "Sonnet/Opus", or "OpenAI" passes through unredacted into the
  anonymised round-2 summary and into the `Reviewer X:` comments. This
  undercuts the Scheme A/B/C isolation the plan requires to hold until
  `Decided`. Short slugs (`agy`, `dsh`) also redact substrings of ordinary
  words.
- **Fix:** Keep a per-vendor alias list (brand, company, model-family names)
  and redact on word boundaries. Extend the existing blind tests with a
  reviewer that self-identifies by brand name.

### M4. An empty reviewer model is sent to API providers, after the PR is already pushed
- **Where:** `bins/polyclaved/src/hub_api.rs:1291`, `:1307` and `crates/polyclave-hub/src/pr_gate.rs:785` use `p.model.unwrap_or_default()` (→ `""`). Council uses `"default"` instead (`hub_api.rs:1009`). `ApiHubProvider::run` rejects any model not in its list (`api_provider.rs:142`). `check_available` passes for API profiles (`hub_api.rs:365`).
- **Impact:** For a vendor served by an `openai_compat` profile, a preset with
  no model passes preflight, the gate **pushes and opens the PR**, and then
  every review fails with `Profile` → the gate fails after publishing.
- **Fix:** Normalise to `"default"` everywhere. When an API profile is
  resolved, map `"default"`/`""` to that profile's first model. Better still,
  validate the model in `check_available` so the failure happens before the
  push.

### M5. Settings endpoints do not validate presets/seats against what can actually run
- **Where:** `bins/polyclaved/src/hub_api/http.rs:167-186`, `:201-220`; `role_presets.rs:103-112`.
- **Impact and fix:**
  - A Worker preset of `dsh` with a model is accepted, and every Run then
    fails (`DshModelUnsupported`). Reject it at save time.
  - Reviewer preset or blind seat with `agy`/`dsh` and no API profile → the
    gate escalates `reviewer_unavailable`, and the council returns
    `Error::Profile` (`hub_api.rs:1004-1005`). Warn or reject at save time.
  - Model strings are unbounded and may start with `-`. The value goes to
    `--model`/`-m` as a separate argv element, so this is not shell
    injection, but a hyphen-leading value is argument confusion for the
    vendor CLIs. Enforce a length cap and
    `^[A-Za-z0-9][A-Za-z0-9._:/@-]*$`.
  - The seat count is unbounded (labels at `pr_gate.rs:1149`, `:1216` use
    `b'A' + i as u8`, which leaves the alphabet after 26 and overflows past
    191), and seat roles are not checked. Cap seats (for example ≤ 5, which
    also matches `BLIND_LABELS` in `council.rs:16`), dedupe them, and require
    `role == council_seat`.
  - Presets cannot be deleted. `delete_role_preset` exists but has no route
    (`http.rs:79-86`) and no UI control, so a user cannot go back to
    "no preset" behaviour.

### M6. The admission lock now also guards effort lookups on hot MCP paths
- **Where:** `crates/polyclave-core/src/runs.rs:134` (held across `git.admit`, which creates the mirror), `:267` (held across `create_attempt` + `prepare_attempt`), `:437`, and `:767-772` (`old_work`, called by the `commit_and_stage` and `verified_tip` MCP handlers, `:801`, `:849`).
- **Impact:** A Worker's `commit_and_stage`/`submit_result` verification now
  waits behind any concurrent admission or Attempt preparation (git worktree
  and mirror work, which can take seconds). I found no deadlock: `old_work`
  takes and releases the lock, and no lock holder calls `old_work`. It is
  still a latency regression on the receipt path.
- **Fix:** This goes away with the H3 fix (persisted effort). Otherwise use a
  separate small mutex for the effort map.

### M7. More traffic now goes through the unconfined one-shot CLI (pre-existing weakness, wider exposure)
- **Where:** `bins/polyclaved/src/hub_api.rs:191-195` (child inherits the full daemon environment; Claude has no Seatbelt wrapper and no `claude_auth_environment` allowlist), and `:996-1003`, where any policy seat whose vendor has no matching manager session now spawns a CLI with **cwd = the user's primary repo**.
- **Impact:** Before this change, the council used this path only for
  registered `codex_cli`/`claude_cli` manager sessions. Blind seats now route
  more prompts here, and those prompts contain untrusted diff and model text.
  Codex runs with `--sandbox read-only`, and Claude runs with `--tools ""`.
  Still, the inherited environment (GitHub or provider tokens in the daemon
  environment) and the missing filesystem confinement are a weaker posture
  than the Worker/Hub paths.
- **Fix:** Build the env from `polyclave_adapters::base_environment()` plus
  the vendor's auth allowlist, and use a dedicated empty scratch directory
  (as `SupervisedCli` does) instead of the primary repo for council seats.
  On macOS, consider wrapping Claude with `MacosSeatbeltIsolation::verified_command`.

---

## Low

- **L1. Milestone PR Gate first-round verdicts are not in the ledger.**
  `pr_gate.rs:1202-1205` keeps round-1 outcomes in memory only. An audit cannot
  show what changed between rounds. Record them (for example `NewPrReview`
  with a `round` marker, or a gate event).
- **L2. Cross-review checkpoint key does not identify the participant.**
  `council.rs:450` uses `cross_review:{idx}`. If a resumed council lists its
  seats in a different order, the result is a hard `checkpoint mismatch`
  failure instead of a recompute. Include vendor/model in the step key, as
  `proposal:` already does (`:339-343`).
- **L3. API Hub/reviewer providers ignore `reasoning_effort`.**
  `api_provider.rs:153-161` never sends it. This is acceptable under plan
  rule 3 (CLI only), but the UI should say that effort applies to Codex and
  Claude CLIs only.
- **L4. UI direct dispatch ignores the Worker preset.** `flows.ts:75-87`
  defaults to `codex` and sends no model or effort. Only the `dispatch_task`
  tool reads the preset. Pre-select the Worker preset in the dialog.
- **L5. UI seat role.** New blind seats are created with `role: 'reviewer'`
  (`settings.ts:343`) rather than `council_seat`. The Hub card offers
  `agy`/`dsh` (`settings.ts:305`), which the CLI Hub cannot run.
- **L6. Browser test gaps** (`ui/tests/role-presets-review-modes.mjs`):
  - Only `pageerror` is captured (`:75-76`). The plan requires "no console
    errors"; add `page.on('console', m => m.type() === 'error' && errors.push(...))`.
  - The PR-gate POST is mocked as always successful (see H5).
  - There is no case where the Reviewer preset vendor equals `run.vendor`
    (the heterogeneous fallback in `flows.ts:179`).
  - The header comment (`:1-4`) was copied from `pr-gate-rerun.mjs` and
    describes a different test.
- **L7. Rust test gaps against the plan.** I found no test asserting that
  `reasoning_effort` reaches the reviewer or council CLI argv (H1), that the
  Hub preset reaches `Conversation.reasoning_effort` (H2), that effort
  survives a restart (H3), or that cross-vendor preset merging is refused
  (H4). Each fix above names the test to add.
- **L8. Corrupt `blind_seats_json` turns every PR gate into a 500.**
  `role_presets.rs:86` propagates the parse error through `get_review_policy`
  into `prepare_pr_gate_run` (`hub_api.rs:1275-1278`). Falling back to the
  safe default with a warning would degrade more gracefully.

---

## Things checked and found correct

- `codex_effort_args` maps `Max → "xhigh"` and emits
  `-c model_reasoning_effort="<level>"` before `--`, for both Worker
  (`codex.rs:19-28`, `:73`) and Hub (`cli_provider.rs:98`).
- `claude_effort_args` emits `--effort <low|medium|high|xhigh|max>`
  (`claude.rs:301-303`). The Worker appends it before the Seatbelt wrap
  (`claude.rs:319-331`), so confinement, `--strict-mcp-config`, and
  `--setting-sources ""` are unchanged.
- `dsh`/`agy` Hub argv gets no effort flag, and the dsh model refusal is
  unchanged (`cli_provider.rs:156-195`, `:434-437`). The arg-preservation
  unit test (`cli_provider.rs:826-862`) strips exactly the effort pair and
  compares against the baseline argv, which is a good regression test.
- Store upgrade uses `CREATE TABLE IF NOT EXISTS` from `Store::open`
  (`writer.rs:135`). The test asserts `user_version == 10` before and after
  reopen (`role_presets.rs:151-181`).
- `admit_pr_gate` still checks pause first and requires at least one
  reviewer with `vendor != author_vendor` in every mode (`pr_gate.rs:804-808`).
  I1 (`create_pr_gate`) and the exact-SHA human approval path are unchanged.
- The settings routes sit in the same `router()` as the other authenticated
  `/api` routes (`http.rs:77-86`). The UI test confirms a 401 without the bearer.
- The settings UI uses `min-width:0` grid containers, and the test asserts
  `scrollWidth <= innerWidth` at both 1440×900 and 375×812.

---

## Verdict: **Request Changes**

H1 to H5 mean that the stated Stage 3A behaviour (presets and effort taking
effect for Hub, Reviewer, and Council; blind modes usable from the UI;
explicit overrides being safe and idempotent) does not hold end-to-end, even
though the unit and browser tests pass. None of the findings are
security-critical. Fix H1–H5 together with the tests named in L7, and resolve
M1, M2, and M4 before approving. Re-run the plan's full gate
(`cargo fmt/clippy/test`, `tsc`, build, `test:browser`, privacy scan). This
review could not run it in this environment.
