# HANDOFF archive — A-class batch 1–6 integration and agy login fixes (2026-12-16)

Moved verbatim from `HANDOFF.md`.

## integration-batch1-6 — origin/main merged into the A-class batch 1–6 integration branch (merge reviewer, 2026-12-16)

Commits: the integration branch (48 cloud/b1–b6 branches, merged and reconciled by Gemini with Astra sub-agents, head 4ac0dc4) plus one merge commit bringing in origin/main 8b5ff9e (the m00-oneshot-sandbox job). Gemini started the merge and resolved hub_api.rs, gate_and_vendor_tests.rs and claude.rs; the merge reviewer took it over and finished it.
Conflicts: bins/polyclaved/src/hub_api.rs, bins/polyclaved/src/hub_api/gate_and_vendor_tests.rs, crates/polyclave-adapters/src/claude.rs. Both sides kept: agy/mcode one-shots still run through OneShotIsolation (read-only workdir, per-call scratch, fail closed without sandbox-exec, no agy `--sandbox`); council seats still run in a detached HEAD snapshot; escalated per_run gates still answer 409. OneShotCliModelProvider in one_shot_tests.rs gained main's `state` and `seat_repo` fields.
Tests changed:
- `one_shot_probe` (fixture of three main tests) now creates the private state dir before `prepare_hub_home`, because the integration branch (R25/R26) provisions a Hub home only under an existing state dir. Without it the three tests failed with NotFound.
- `one_shot_reviewer_profile_keeps_the_workdir_read_only_and_only_named_roots_writable` (acp_bridge.rs): the agy branch now asserts the R24 profile, which denies ~/.gemini except its login files and skills, instead of asserting no ~/.gemini rule at all. This is stricter, not looser.
- The other non-conflict edits are `cargo fmt` only.
Host checks at the merge commit: `cargo fmt --check` clean; `cargo clippy --locked --workspace --all-targets -- -D warnings` clean; `cargo test --locked --workspace` 0 failed, 2 ignored (real mmx, real mcode); proto.ts unchanged. Real mcode, `POLYCLAVE_REAL_MCODE_HOME` = hub-homes/mcode: confined test passed in 63 s; with `POLYCLAVE_REAL_MCODE_UNCONFINED=1` it fails with "writing into the workdir must fail under Seatbelt", as it must.
Not verified: GitHub CI on macOS and Windows (Windows has been red on main since 12-09 for older reasons); UI browser checks (no UI files in this merge); a line-by-line review of the 136 integration commits, which the user decides how to review.

### integration-batch1-6 — merge review fix: adopt login links left by the previous release (merge reviewer, 2026-12-16)

The merge review found one blocker. An install from main has plain symlinks such as `isolated-homes/codex/auth.json -> <home>/.codex/auth.json` and no `private-copies` record, and the new login ledger refused them with `LoginNeedsRelink` on every Worker and Hub launch. `managed_login::adopt_legacy_link` now takes back only a symlink we own, with one name, pointing at `<canonical source>/<entry>`. It moves the link into the host-only registry, checks it again, then removes it; the normal path relinks and records the login. Any other link or file is still refused and left in place.
Test: `legacy_login_links_from_the_previous_release_are_adopted_and_foreign_links_are_not` (managed_login.rs), for both isolated and Hub homes. It fails with `LoginNeedsRelink` without the fix.
Host checks: fmt clean, clippy -D warnings clean, workspace tests 0 failed.
Other review findings, not blocking, left for follow-up: the PR Gate test `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced` no longer exercises a moved branch; nothing in the daemon populates verified mesh peers or mesh write grants, so mesh dispatch is off; one bad vendor root fails every vendor's profile build; a symlink planted in the dsh Worker home stalls the dsh Hub migration; `run_ticket_releases` and `pending_result_sync` are created lazily in core and cascade on run delete.

### integration-batch1-6 — macOS CI: retry the group drain within its deadline (merge reviewer, 2026-12-16)

GitHub's macOS runner failed `broker_interruption_and_deadline_also_drain_the_group` twice (ae8cc10 and d0762b3), each time in 0.14 s with `Other` instead of the requested `Interrupted`/`TimedOut`. It passes 40/40 locally and under 24-way parallel load. `CommandTree::drain` wraps every drain error as `Other`, and a fast failure leaves two causes: `try_wait()` read once right after `waitid(WNOWAIT)` saw the exit, and `kill(-pgid, 0)` answering EPERM while only zombies remain (Darwin). Both now retry until the existing 5 s deadline; success still needs ESRCH, so EPERM is still never taken as absence. The test now prints the drain error, so a repeat names its cause. Not verified on CI before this push.
Note: on macOS CI this failure stopped `cargo test` before the proto, store and polyclaved suites ran.

### Merge review verdict — integration-batch1-6 (merge reviewer, 2026-12-16): MERGED

main fast-forwarded from 8b5ff9e to 021db40 (`lead/integration-batch1-6`), keeping every commit. The user chose a spot-check of the high-risk areas by the merge reviewer instead of a line-by-line review of the 136 integration commits. Four read-only review passes covered sandbox and credentials, the PR Gate merge and push path, daemon auth/mesh/device access, and store migrations and settlement; each also checked that no test already on main was loosened (none was).
- Blocker found and fixed on the branch: legacy login links made every codex/dsh launch fail with `LoginNeedsRelink` (d0762b3).
- macOS CI failure in the new `broker_interruption_and_deadline_also_drain_the_group` fixed by retrying the group drain within its deadline (021db40).
- A main DB was opened by the new build twice and again by the old build: migrations add only, integrity and foreign-key checks clean.
CI at 021db40 (check run 49784798344): macOS success, privacy-scan success, Windows failure with only the 12 test-code compile errors above. Host: fmt, clippy -D warnings and workspace tests clean; real mcode one-shot under Seatbelt passed, and fails as it must when unconfined.
Follow-ups (not blocking): mesh dispatch is shipped off (no code fills verified mesh peers or mesh write grants; confirm intent); `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced` no longer exercises a moved branch; one bad vendor root fails every vendor's profile; a symlink in the dsh Worker home stalls the dsh Hub migration; `run_ticket_releases` and `pending_result_sync` are created lazily and cascade on run delete; fence triggers use `CREATE TRIGGER IF NOT EXISTS`; caches made by the old release are never swept; Legacy/LocalCli device routes are a deny-list; `/api/events` answers 401 to read-only devices.


## agy-legacy-login — adopt agy login links in an open nested folder (merge reviewer, 2026-12-16)

After the daemon restarted on 96f9c11, every agy Run failed before start with `worker configuration unavailable` (review Run r8a3b83a4 for windows-ci). The previous release left `isolated-homes/agy/antigravity-cli` at mode 0755; adopting the legacy link opened that folder with `Dir::private`, which requires 0700. (`hub-homes/agy/antigravity-cli` was already 0700, and the dsh links adopted fine.) `Dir::tighten` now sets 0700 through the already-opened, owner-checked handle and re-checks that the folder is the same one. It only does this for nested login entries, and only when the folder is owned by the user and nobody else can write to it. A group- or world-writable folder is still refused and left untouched.
Test: `a_legacy_agy_login_in_an_open_nested_folder_is_adopted_and_the_folder_closed` (isolated and Hub homes; 0755 adopted and closed, rotation followed; 0775 refused and unchanged). It failed before the fix with the same PermissionDenied. Host: fmt, clippy -D warnings, workspace tests clean.

### Merge review verdict — agy-legacy-login (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 15bf7a1. CI at 15bf7a1 (check run 49796633275): macOS success, privacy-scan success, Windows failure with only the same 12 test-code compile errors as 96f9c11 (fixed separately by windows-ci, Run rbabec205 @ 6afec91, review pending). Merged without waiting because every agy Run fails on the live daemon until this lands.

## agy-unified-login — the agy Worker sandbox lets agy read its unified login (merge reviewer, 2026-12-16)

After agy-legacy-login, the windows-ci review Run r0876f2c7 still failed in 2 s: three turns, each exit 1. Reproduced through `agy_acp_worker` with the real Seatbelt profile, agy 1.5.32 and the real state dir. The bridge printed `session/new: Authentication required`. With the same command, the pre-merge build (8b5ff9e) reached `init`. The integration added a `~/.gemini` read deny with exceptions only for the listed login files. agy's unified login also needs `~/.gemini/antigravity-unified-session` and `~/.gemini/antigravity-cli/antigravity-oauth-token-unified`. When both were allowed in the generated profile, agy reached `init`; allowing only the token did not. This was the open "agy unified-login" follow-up.
Fix: add both to agy's `credential_entries`, so they are linked into the agy homes, allowed by literal in agy's own profile, and denied to every other vendor. Test `agy_reads_its_unified_login_and_other_vendors_do_not` (real sandbox-exec: agy reads both but not its conversation history; codex reads none) fails without the fix. Host: fmt, clippy -D warnings, workspace tests clean; the same real launch reached `init`.

### Merge review verdict — agy-unified-login (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 14b204c. CI at 14b204c (check run 49802280434): macOS success, privacy-scan success, Windows failure with only the same 12 test-code compile errors (windows-ci, review pending).

## windows-ci — gate the Unix-only tests so Windows compiles (Worker dsh, review agy hydrogen; merge reviewer, 2026-12-16)

Commits: 9aafead fix(tests): gate Unix-only tests so Windows CI compiles (Worker DeepSeek, cherry-picked from the Run mirror ref, lead ready line message 2444); 52cabae fix(polyclaved): gate the council seat test constructor to Unix (merge reviewer: the constructor became dead code on Windows once its two callers were Unix-only, which failed clippy -D warnings).
Review: Run rb46efcef, agy `gemini-4-hydrogen-medium`, review_only: APPROVE. The Worker's reasoning_effort was dropped (dsh does not support it on main), so max was not exercised.
Tests: only `#[cfg(unix)]` / `#[cfg(all(test, unix))]` gates; no test deleted, no assertion changed; every gated test is named in the commit body. Host: fmt, clippy -D warnings, workspace tests clean.

### Merge review verdict — windows-ci (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 52cabae. CI at 52cabae (check run 49899080500): macOS success, privacy-scan success, Windows: fmt and clippy pass for the first time since 12-09; `cargo test` fails in polyclave-adapters lib on `copied_login_requires_identity_and_content_and_only_revokes_the_copy` (pre-existing in main from 1afdb2e, not introduced here). Merged because the branch removes every compile error and adds no failure; the Windows test failures are the follow-up Task.

## dsh-reasoning-effort — pass an explicit reasoning effort to DSH DeepSeek models (Codex-dispatched Worker DeepSeek; ported by the merge reviewer, 2026-12-16)

Commits: bce0ed0 fix(adapters): pass reasoning effort to DSH DeepSeek models (DeepSeek, from the unpushed local branch lead/dsh-reasoning-effort @ 0bc42a9, ported onto main bde7834; conflicts in hub_api.rs, adapters lib.rs and runner.rs resolved by keeping main's one-shot Scratch path and login errors and adding the three DSH errors); 5a1c2b2 fix(polyclaved): use the dsh effort expectation on Windows too (merge reviewer; Windows clippy unused variable in the new test).
Behavior: dsh `supports_reasoning_effort` true; explicit low/high/max is written into the `agent-default-model` overlay for Worker, review_only, Hub, Manager and one-shot paths; no effort leaves the user's profile and native default (no runner default of medium for dsh); DeepSeek native routes refuse explicit medium/xhigh before launch; an unreadable profile or a non-literal `agent-default-model` config fails closed.
Tests: new tests only (dsh_hub_effort.rs, adapters and core worker tests, hub_api one-shot test). Host: fmt, clippy -D warnings, workspace tests clean (61 suites ok).

### Merge review verdict — dsh-reasoning-effort (merge reviewer, 2026-12-16): MERGED

main fast-forwarded to 5a1c2b2. CI at 5a1c2b2 (check run 49911799751): macOS success, privacy-scan success, Windows fmt and clippy pass; `cargo test` stops at the known `copied_login_requires_identity_and_content_and_only_revokes_the_copy` failure (from 1afdb2e; windows-tests follow-up). Risk to watch: if the user's dsh headless `agent-default-model` config is not literal, dsh launches now fail closed with DshModelConfigUnresolved; the first windows-tests dispatch will show it. The old local branch lead/dsh-reasoning-effort and its worktree stay until Codex or the user removes them.

## windows-tests — make the workspace test suite pass on Windows (Worker dsh deepseek-flash max, review mcode MiniMax-M4 max; merge reviewer, 2026-12-17)

Commits: f82a4c9 fix(windows): make the workspace test suite pass on Windows; 6dedebf ci: run all workspace test binaries with --no-fail-fast (diagnosis only); 13a16a8 style(os): rustfmt the Windows token helpers (merge reviewer); febb9ea fix(adapters): record published copy identity across NTFS tunneling; 1a78277 fix(tests): make two Windows test fixtures path-portable; dfaa411 fix(polyclaved): encode Claude project dirs safely in project cleanup; fad5618 revert: drop --no-fail-fast from the workspace test command; a899cec style(os): rustfmt the Windows file key helper (merge reviewer). Runs rf5bf4f2c and rdeb7e67e (dsh, effort max applied: the overlay carried `reasoningEffort: max`), ticket t7ef7fb8a 4/4.
Changes: the Windows private-entry check accepts the token's default owner (TokenOwner, Administrators when elevated) as well as the user, with the private DACL check unchanged; write_private_file shares read/write/delete (fixes concurrent daemon start ERROR_SHARING_VIOLATION); the login ledger records the published copy's identity, and on Windows compares copies by volume serial + file index because NTFS tunneling rewrites creation time (relink check unchanged); project cleanup uses Claude's current dir encoding and skips any name that is not one ordinary component (containment kept); mmx_text gated `#![cfg(unix)]` (POSIX shell fakes); two test fixtures made path-portable; a Python fake uses `python` on Windows.
Review: re5659017 (mcode M4 max, review_only) on 6dedebf: REQUEST CHANGES with the single blocker fmt (fixed in 13a16a8); it accepted the TokenOwner and share-mode changes as not weakening security. Marked valid_review false (missing report sections). The fix Run rdeb7e67e had no review Run (budget used); the merge reviewer read it.
Tests: no assertion in main weakened; gated and changed tests named in their commit bodies. The diagnosis run with --no-fail-fast (check run 49933840074) listed 9 Windows failures, all addressed. Host: fmt, clippy -D warnings, workspace tests clean (61 suites).

### Merge review verdict — windows-tests (merge reviewer, 2026-12-17): MERGED

main fast-forwarded to a899cec. CI at a899cec (check run 49940178327): Windows success, privacy-scan success; macOS first attempt timed out in the offline browser test (offline-browser.mjs:167, no UI change on the branch), rerun success. Known flakes seen: that browser test and `dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl` (macOS, passed 3/3 on the host). Not verified on a real Windows machine; CI only.
