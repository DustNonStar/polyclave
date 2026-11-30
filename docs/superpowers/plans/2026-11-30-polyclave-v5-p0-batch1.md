# Polyclave v5 — P0 batch 1: honest completion, non-blocking startup, strict cross-vendor review, review-off semantics

- **Base:** latest `main`.
- **Source:** owner decisions in the 2026-11-29 handover (`HANDOFF.md`) and the 2026-11-30 dogfooding observations (`HANDOFF.md`, last section).
- **Dispatch:** one Polyclave Run per Task (`codex` / `gpt-6.1-terra` / `medium`); Tasks 1, 2 and 3 run in parallel from `main`; Task 4 starts from Task 3's verified branch (both touch `crates/polyclave-hub/src/pr_gate.rs`). Each Task is reviewed by a `claude` / `claude-sonnet-5-5` / `medium` Run.
- **Gates (host, every Task):** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; for UI changes `npx tsc --noEmit`, `npm run build`, `npm run test:browser` under `apps/polyclave-app/ui`; `git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts` (no proto change in this batch); `bash scripts/privacy-scan.sh`. Native macOS + Windows CI on the merged branch head.

## Hard rules

1. Do not rename, weaken, skip or delete a test. Do not change an existing test except where a Task below authorizes it by name; record every such change in `PLAN-ISSUES.md` as a `detail` item (test name, file:line, old vs new expectation, why it still proves its point).
2. No new dependencies. No SQLite `user_version` bump: new columns use the live-schema additive upgrade pattern (`crates/polyclave-store/src/mesh_limits.rs`, `attempts.rs`).
3. No change to `crates/polyclave-proto` or `proto.ts` in this batch.
4. One commit per Task with the exact message below, made through the host `commit_and_stage` tool.
5. If the code contradicts this list, stop and report the conflict in the receipt instead of working around it.

## Task 1 — A Worker that says its work is incomplete does not become `done`

- **Commit:** `fix(core): keep self-reported incomplete runs in needs review`
- **Problem:** `classify_run` (`crates/polyclave-core/src/classify.rs`) marks a Run `done` whenever R1 holds (receipt SHA == mirror tip). R1 proves delivery, not completion. On 2026-11-30 two Runs whose Workers reported "most strings remain untranslated" became `done`. `not_done` cannot be used as the signal: its description (`crates/polyclave-adapters/src/mcp.rs`) mixes "did not finish" with "could not verify", and every honest receipt fills it.
- **Do:**
  1. `submit_result` gets an optional boolean `complete` (schema in `mcp.rs`; description: "false if the requested work is not finished; omit or true when it is"). Validate it as a boolean; keep it in the stored receipt payload like the other notes. Absent means `true` (backward compatible).
  2. When the host settles a turn (`crates/polyclave-core/src/runner.rs` `settle`, or `RunManager::verdict` in `runs.rs`) and the R1 verdict is `Done` but the accepted receipt for that SHA has `complete == false`: status `needs_review`, `result_sha` NULL, `observed_sha` = the verified tip, `accepted_attempt_id` NULL, detail `worker reported the work incomplete`. Recovery (`recovery.rs`) must reach the same verdict.
  3. Manual `accept` (`runs.rs` resolve) keeps working for such a Run: accepting with the observed SHA makes it `done` and syncs the verified branch, exactly as today.
  4. Worker instructions (`runner.rs`, the text that says "Then call submit_result with the SHA it returned") add one sentence: pass `complete: false` if you stop before the requested work is finished, and list what remains in `not_done`.
- **Tests (new):** an R1-valid receipt with `complete: false` ends `needs_review` with the detail above and no `result_sha`; with `complete` omitted or `true` it ends `done` as before; a manual accept of the incomplete Run with its observed SHA ends `done`; recovery after restart gives the same verdict. `complete` that is not a boolean is rejected by `submit_result`.

## Task 2 — Daemon startup never waits on the Keychain

- **Commit:** `fix(daemon): start the scm observer in the background after serving`
- **Problem:** `bins/polyclaved/src/main.rs` awaits `hub.try_start_scm_observer_from_keychain()` before it writes `local-auth.token` and starts `axum::serve`. Those reads hit the macOS Keychain; an unanswered prompt leaves the port listening but every request hanging.
- **Do:** spawn the observer start as a background task (`tokio::spawn` on a clone of the hub) so token writing and serving never wait on it; keep the existing shutdown behaviour (the observer still stops on shutdown). Do not change what the observer does once started. Apply the same treatment to any other startup step in that block that reads the Keychain.
- **Tests (new):** a unit or integration test proving that serving does not depend on the observer start completing (for example: a hub whose credential read blocks on a barrier still answers `/api/runs` with the local token). Timing from barriers, not sleeps.

## Task 3 — Host-enforced cross-vendor review

- **Commit:** `fix(hub): require a reviewer from a different vendor than the author`
- **Owner decision (2026-11-29):** the reviewer's vendor must differ from the Worker's; same-vendor substitution by model or reasoning effort no longer counts as heterogeneous.
- **Do (`crates/polyclave-hub/src/pr_gate.rs`, `admit_pr_gate` and `is_distinct_reviewer`):**
  1. `daily_heterogeneous`: select only reviewers whose vendor differs from the author's; high-risk still needs 2 such reviewers. If none qualify, refuse (`Error::Policy`) as today.
  2. `token_saver_blind` and `milestone_cross_review`: same-vendor seats may stay as additional seats, but at least one seat must be from a different vendor (high-risk: at least two different-vendor seats); otherwise refuse.
  3. `is_distinct_reviewer` becomes a vendor comparison only; remove the model/effort branches.
  4. The HTTP/Hub error for this refusal names the reason ("reviewer vendor must differ from the author vendor").
- **Authorized test change:** `identical_vendor_model_effort_is_rejected_but_distinct_effort_is_admitted_for_non_high_risk` (`pr_gate.rs`, around line 4864): change only its expectation for the same-vendor distinct-effort request from admitted to refused (`Error::Policy`); keep every other assertion. Any other existing test that fails only because its fixture uses a same-vendor reviewer as the sole reviewer may change that fixture's reviewer vendor to a different vendor and nothing else; list each one in `PLAN-ISSUES.md`.
- **Tests (new):** same vendor + different model refused; same vendor + different effort refused; different vendor admitted; blind mode with all seats same-vendor refused; blind mode with one different-vendor seat admitted; high-risk with one different-vendor reviewer refused.

## Task 4 — `ReviewMode::Off` never arms auto-merge, and the approval card says what is true

- **Commit:** `fix(hub,ui): never arm auto-merge for review-off gates and fix the approval copy`
- **Problem:** with review off, `run_pr_gate` moves the gate to `awaiting_human_approval`, but `review_mode` is not stored on the gate, so `approve_pr_gate` later arms GitHub auto-merge whenever the PR is not immediately mergeable — while the dialog promises "auto-merge is never armed". The approval card always says "Reviewers approved this exact commit", also when nobody reviewed.
- **Do:**
  1. Store: additive nullable column `pr_gates.review_mode TEXT` (live-schema upgrade, no `user_version` bump), written at admission from the request's mode; `NULL` for old rows means the old behaviour.
  2. `approve_pr_gate`: when the gate's stored mode is `off`, merge immediately if `is_immediately_mergeable`; otherwise do not call `enablePullRequestAutoMerge`, leave the gate `awaiting_human_approval`, and return an error the HTTP layer maps to 409 with the message `GitHub reports this PR is not mergeable yet (<state>); approve again when it is`.
  3. UI (`apps/polyclave-app/ui/src/views/inspector.ts`, `src/i18n.ts`): when the gate has no reviews (review off), the approval card uses a new key `inspector.approvalExplanationReviewOff` = `AI review is off for this PR. Nothing is merged until you approve this exact SHA; approval merges only if GitHub reports the PR mergeable, and auto-merge is never armed.` with a zh-CN entry; keep `inspector.approvalExplanation` for reviewed gates. English for existing keys unchanged.
- **Tests (new):** Off-mode gate + approve on a CLEAN PR merges; Off-mode gate + approve on a BLOCKED/BEHIND PR does not arm auto-merge (fake SCM records no enable call), stays `awaiting_human_approval`, returns the 409 message; a reviewed gate keeps today's arming behaviour; old rows with NULL mode keep today's behaviour. A browser assertion (new test file or new case in a new file; do not edit existing test files) that a gate with no reviews shows the review-off explanation.

## Done means

All gates green on every Task and on the merged branch head (native macOS + Windows CI); each Task reviewed; `HANDOFF.md` gets the batch report with what was verified only with fakes (the real GitHub merge path is not exercised in this batch).
