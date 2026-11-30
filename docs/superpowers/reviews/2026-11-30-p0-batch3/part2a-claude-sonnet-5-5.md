Verdict: approve with nits

Reviewed `git diff HEAD^ HEAD` (Part 2a, Task 2 Do items 1-3). Static review only; cargo was not run.

## Do items

1. Policy type and storage: implemented.
   - `ScmPolicy` is at `crates/polyclave-proto/src/dto.rs:50` (snake_case, TS, default SingleAccount).
   - `ReviewPolicyDto.scm_policy` is at `dto.rs:77` with `#[serde(default)]`.
   - The nullable `review_policy.scm_policy` column is added by `ensure_column` at `role_presets.rs:29`.
   - A NULL value reads as the default at `role_presets.rs:114`.
   - `set_review_policy` takes the policy at `role_presets.rs:135`.
   - The HTTP body accepts it at `bins/polyclaved/src/hub_api/http.rs:197`.
2. Gate snapshot: implemented.
   - `RunPrGateRequest.scm_policy` is at `crates/polyclave-hub/src/pr_gate.rs:539`.
   - `prepare_pr_gate_run` fills it at `bins/polyclaved/src/hub_api.rs:1380`.
   - The nullable `pr_gates.scm_policy` column is added at `crates/polyclave-store/src/stage2.rs:44`, using the pragma-guarded ALTER pattern.
   - It is written at `stage2.rs:722` and read at `stage2.rs:346`.
   - `PrGateDto.scm_policy: Option<ScmPolicy>` is at `dto.rs:617`.
   - `proto.ts` carries the matching generated types.
   - The LocalOnly escalation `local_only_unavailable` is at `pr_gate.rs:982`.
3. Optional reviewer token: implemented.
   - `reviewer_token` is now `Option<SecretToken>` at `crates/polyclave-hub/src/scm.rs:65`.
   - Redaction handles `None` at `scm.rs:429`.
   - Strict preflight without a token returns the exact required issue at `scm.rs:452`.
   - `submit_review` returns an error instead of panicking when the token is absent, at `scm.rs:630`.
   - The observer is started from the bot token alone through `github_client_from_credentials` at `hub_api.rs:676` and `hub_api.rs:796`.

## Scope

- Nothing from Part 2b was built. `preflight_repo` has no policy parameter, there is no single-account preflight, and there are no merge or review changes.
- No `user_version` bump and no new dependency.
- Schema changes are additive nullable columns only.
- The `create_pr_gate_with_review_mode` wrapper is kept, so existing callers are untouched.

## Test authorization

- All edits to existing tests that I saw are literal-only: `Some(..)` around reviewer tokens, `scm_policy: ScmPolicy::Strict`, `ScmPolicy::SingleAccount` arguments, and `scm_policy: None` in a DTO literal. No assertion, input or expected value changed.
- `PLAN-ISSUES.md:568-577` lists them in one entry, grouped per file with pre-change line numbers.

## Findings

- **nit** `bins/polyclaved/src/hub_api/tests.rs:2508`: `observer_starts_with_only_bot_credential` tests the extracted helper, not the keychain read path. That is acceptable. The test would be stronger if it also checked that a whitespace-only reviewer value yields `None`.
- **nit (test gap)** `hub_api.rs:1380`: no test proves that `prepare_pr_gate_run` reads the stored policy, or that an existing gate's snapshot takes precedence over the stored policy. The store, gate and escalation tests do not cover this wiring.
- **nit (test gap)** `hub_api/http.rs:197`: the HTTP route that accepts `scm_policy` has no test. A missing field defaults and an unknown value is rejected, but neither is exercised.
- **nit** `pr_gate.rs:4457`: `local_only_gate_is_snapshotted_and_escalates_before_scm` checks the status and snapshot but not the `local_only_unavailable` reason, so it would pass for any escalation.
- **info** `scm.rs:452`: with the default `SingleAccount` policy and no reviewer token, every gate fails preflight with the "strict policy" message until Part 2b. This matches the plan's "behaves as Strict" interim, but the message is misleading for a SingleAccount gate.
- **info** `role_presets.rs:114`: an unknown stored `scm_policy` string makes `get_review_policy` return an error instead of falling back to the default. This is acceptable strictness.

## Security

- No token or raw response is logged or returned. Redaction covers an absent reviewer token.
- The new test uses a fake token literal only.

No blocking defects found.
