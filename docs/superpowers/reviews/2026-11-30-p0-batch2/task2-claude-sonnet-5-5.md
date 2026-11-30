# Task 2 review (report_blocked) — reviewer: claude-sonnet-5-5

**Verdict: APPROVE WITH FIXES.** The plan's behaviour is implemented and the new tests would fail on revert. There is no blocking defect. One should-fix concerns the blocked override masking safety verdicts (`Interrupted` and writer-possible). Line numbers refer to HEAD (cdda64a); they are approximate where I read them from the diff.

## Blocking
None.

## Should-fix

1. **The blocked override hides non-content verdicts.** `crates/polyclave-core/src/runs.rs:771-783` (inside `verdict`) runs whenever `current.is_none()` and a blocked row exists. It runs after `classify_run`, so it overwrites two cases:
   - `BranchCheck::Unreadable`, which `classify.rs` maps to `Interrupted` with "mirror check failed". It becomes `NeedsReview` with a worker-blocked detail.
   - `WriterCheck::Possible` (cancel or host-lost with a possible live writer). The detail "a writer may still have access to the old Attempt" is replaced. The status stays `NeedsReview`, but the warning is lost.
   Fix: apply the override only when the branch is not Unreadable and the writer is `Excluded` (equivalently, only when the verdict is `NeedsReview` with a non-safety detail, or the retryable detail). Add a test with Possible/Unreadable plus a blocked row.

2. **Stale blocked row across turns of the same attempt.** The queries at `runs.rs:634` and `runs.rs:773` are scoped to `attempt_id`, not to the turn. A blocked report from turn 1 stays in force after a later `worker_chat` or correction turn on the same attempt. If that later turn ends without a receipt, the Run settles as "worker blocked: <old reason>" instead of retryable or failed. The plan said "attempt", so this is defensible. Document it, or scope the settle check to the ending turn (`turn_id=?`) if the intent is "this turn". Evidence has the same shape: the newest row wins.

3. **Secret handling is only `reason.contains(token)`** (`mcp.rs` ~289). It matches the existing `safe_text` behaviour, so there is no regression. But the 4000-char free text is stored and later shown in evidence, and 500 chars of it go into the Run detail and the Hub change feed. Nothing redacts private paths or other secrets. This is the same exposure `report_progress` already has. Note it in HANDOFF, or reuse a shared redaction helper if one exists.

## Nit

- `mcp.rs` ~288: `reason.chars().count() > 4000` is correct, but `safe_text` uses `.len()` (bytes). The two limits differ in meaning. The test only covers ASCII, so a multibyte test would pin it.
- `mcp.rs` ~299: a `report_blocked` call after an accepted `submit_result` in the same attempt still stores a row. It is harmless because the result wins, but it also shows up as `blocked_reason` in evidence next to a `done` Run. Consider skipping the insert, or document it.
- `runs.rs:634` and `:773` duplicate the SQL. Extract one helper.
- Invalid args return JSON-RPC `-32602` through `CallError::Invalid`. The test accepts either `error` or `isError`, which is loose. Pin it to `error`.

## Checklist (with evidence)

- **Schema:** `mcp.rs` definitions, hunk near 645-653, has a single required string `reason`. The description matches the plan verbatim. It is registered in the `!read_only` branch, so `consult` turns can't call it. `Blocked` uses `deny_unknown_fields`. ✔
- **Validation:** trim, then reject empty or more than 4000 chars (`mcp.rs` ~288-291). Rejection returns `CallError::Invalid`. Once per turn is enforced by `EXISTS(... turn_id=?1 AND error='blocked')` inside the same write closure, after the `active()` re-check, so it is race-free. A second call returns `isError:true`. ✔
- **Storage, no `user_version` bump:** it reuses `results(accepted=0, error='blocked', payload_json={"reason"})`. The `error` column already exists (`schema.sql:151`), and `idx_results_one_accepted_per_attempt` only covers `accepted=1` (`schema.sql:154`). No store or schema files changed. Existing readers filter `accepted=1` (`mcp.rs:482`, `runs.rs:607,765,860`), so they are unaffected. ✔
- **Settle and recovery:** `settle` (`runner.rs` ~706) and `recovery.rs:121` both go through `RunManager::verdict`, so the same code gives both verdicts. The detail is `worker blocked: ` plus `chars().take(500)` (`runs.rs` ~778). Correction is decided by `verdict.detail == RETRYABLE_DETAIL` (`runner.rs:300-302`), and the override changes the detail, so no correction round occurs. The full reason goes to evidence via `blocked_reason` (`runs.rs:634`). ✔ (see should-fix 1)
- **A later valid `submit_result` wins:** the override requires `current.is_none()`, and the unique index lets the accepted row coexist with a blocked row. The `worker.rs` "submit after blocked" case gives `done`. ✔
- **Worker instruction:** the sentence is added to both the Codex/Claude and the push-vendor branches (`runner.rs:255, 259`). ✔
- **Fake agent opt-in:** it only triggers on `Fixture: report blocked` (`fake_agent.rs` ~91-103). The existing flow is reordered, so `commit`/`push` now happen after the blocked check and after `url` is built. The `Fixture: no receipt` path still returns before submitting. `rpc` gained a `name` parameter, and both call sites are updated (`:92`, `:112`). Behaviour for existing callers is unchanged. ✔ (read only; not run)
- **New tests exist and fail on revert:**
  - `adapters/tests/mcp.rs` `blocked_report_validates_reason_and_allows_only_one_per_turn`: empty, over-long, trimmed storage and the second call. ✔
  - `core/tests/worker.rs` `blocked_worker_stops_without_corrections_and_result_can_win`: needs_review, the detail, zero corrections, evidence, and blocked-then-submit giving `done`. ✔
  - `core/tests/recovery.rs` `recovery_preserves_blocked_report_and_full_evidence`: a 600-char reason is truncated to 500 in the detail while evidence keeps all 600. ✔
  Gaps: the worker test never exercises truncation (recovery does); no test for should-fix 1.
- **Existing-test changes within authorization:** only `blocked_reason: None` in `recovery.rs` (two literals), `blocked_reason: None` plus `"blocked_reason": null` in `proto/src/lib.rs`. The `runs.rs` literal at ~597 is production code. `fake_agent.rs` is a fixture, and its change is behaviour-preserving. `proto.ts` is regenerated with a single field added. ✔
- **Tokens and private paths:** the reason is rejected if it contains the turn token. The stored reason is never logged, and the Run detail carries at most 500 chars. No path handling was added. See should-fix 3.
- **Abuse:**
  - *Dodging corrections after partial work:* a Worker can call `report_blocked` after staging commits, which skips the 2 correction rounds. The outcome is `needs_review` with `result_sha=None`, so nothing is accepted and a human must resolve it. The Worker gains no `done` status, but it can avoid a `failed` Run. This is the intended trade-off, bounded by the human gate.
  - *Hub text injection:* the Worker's text reaches the Hub through the Run detail (500 chars) and evidence (4000 chars). That is the same trust level as `report_progress` and `not_done`. It is not sanitised, so it is prompt-injection surface if the Hub model reads it unquoted. Recommend the Hub prompt builders treat it as untrusted quoted data.

## Could not verify
- Nothing was compiled or run: cargo gates, the fake agent end to end, and the generated `proto.ts` against the generator's output.
- That `recover()` in the recovery test reaches `settle` rather than only the `recovery.rs:121` path. Both call `verdict`, so the result is the same either way.
- Whether other `RunEvidenceDto` constructors exist elsewhere (for example in `bins/`). I searched `crates` only; a compile error would show it.
- Windows behaviour of the fixture reorder.
