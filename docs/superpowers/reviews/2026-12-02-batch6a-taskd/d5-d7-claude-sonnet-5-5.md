# Review: batch 6A Tasks D5 to D7 (`34dbac1..3f61a96`)

Reviewer: claude-sonnet-5-5. Static review of the diff; no source or test files modified.

## Verdict

**Approve, with minor notes.** Blocking: 0. Major: 0. Minor: 3. Nits: 1.

Verification limit: running `cargo test -p polyclave-adapters --test worker macos_seatbelt_lets` in the review sandbox failed at `crates/polyclave-adapters/tests/worker.rs:1985` (tempdir creation, `Operation not permitted`), before any new assertion ran. That is an environment restriction, so the D6 pty run and the D5 test were checked by reading, not by execution.

## 1. D5 — model decides API profile vs CLI

- `api_profile_for(vendor, model)` (`bins/polyclaved/src/hub_api.rs:712`) selects `models_json` and requires `serde_json::from_str::<Vec<String>>(..)` to contain the model (`hub_api.rs:735-737`), plus the existing vendor-inference and `ApiHubProvider::from_registered` checks. OK.
- `check_available` (`hub_api.rs:786`) passes `spec.model`, then falls to `resolve_cli`, else `Error::Credential` (unchanged tail). OK.
- `resolve_provider(vendor, model, worktree)` (`hub_api.rs:745`) is called with `req.model` from `ReviewWorktreeRequest` (`hub_api.rs:801`). OK.
- The existing agy API-profile assertion (`bins/polyclaved/src/hub_api/tests.rs:2480-2486`, models `["m1"]`, spec `m1`) is untouched by the diff and still satisfied.
- New test `reviewer_routes_to_cli_unless_model_belongs_to_api_profile` (`hub_api.rs:3769`): `default` → CLI (missing `dsh` gives `Error::Credential`; with a fake `dsh`, `check_available` succeeds and `resolve_provider` yields a provider that completes via the fake CLI); `deepseek-flash` → `deepseek-api`, and `resolve_provider` is ok without a CLI. Covers the spec.
- Minor 1: `api_profile_for` short-circuits on an empty or literal `"default"` model (`hub_api.rs:714-717`), which the spec did not ask for. A profile that genuinely lists `default` would be ignored. Defensible given the failing case, but not in the plan.
- Minor 2: the model is trimmed, then compared exactly against `models_json` entries (no case folding). Acceptable; noted only.
- The test shows the CLI provider only indirectly (a completed fake-CLI review), not by type; adequate.

## 2. D6 — pty allowance

- `crates/polyclave-adapters/src/claude.rs:290-299`: `pty` is non-empty only for `matches!(vendor, Vendor::Agy | Vendor::Dsh)`, interpolated once as `{pty}` (`claude.rs:332`). Claude gets `""`; the test asserts `!claude_profile.contains("pseudo-tty")` (`crates/polyclave-adapters/tests/worker.rs:2109`).
- Rules: `(allow pseudo-tty)`, a `/dev/ptmx` literal, and `/dev/ttys[0-9]+` inside `(require-all (regex ..) (extension "com.apple.sandbox.pty"))`. No unscoped `/dev/ttys*` rule. The existing `/dev/tty` write allowance predates the change.
- SBPL: parentheses balanced, `#"..."` regex escaped correctly in the Rust string. The test feeds the profile to `sandbox-exec`, which would reject malformed SBPL.
- Test (`tests/worker.rs:2111-2137`) runs `script -q /dev/null /bin/echo pty-ok` under each of the agy and dsh profiles and asserts `pty-ok`. It sits in a `#[cfg(target_os = "macos")]` test (line 1979); no sleeps.
- Minor 3: the test does not assert that another session's terminal (`/dev/ttys000`) stays denied, although the plan says this was checked by hand. A negative assertion would pin the scoping; the extension string check is the only guard.

## 3. D7 — `--sandbox` only off for `worker`

- `crates/polyclave-adapters/src/acp.rs:1198-1205`: `--sandbox` is added unless `opts.permission_policy == PermissionPolicy::Worker`.
- `PermissionPolicy::Worker` is constructed only in `crates/polyclave-adapters/src/agy.rs:37` (`agy_acp_worker`), which returns `Error::IsolationUnavailable` without isolation (`agy.rs:24`) and launches through `verified_worker_command_for`. The runner enforces `requires_external_isolation` for agy (`crates/polyclave-core/src/runner.rs:659`). (`acp.rs:115` parses `worker` from bridge argv, which is the bridge reading what the Worker launch passed.)
- Hub uses `HostToolsOnly` (`crates/polyclave-hub/src/cli_provider.rs:545`) and the reviewer uses `DenyAll` (`hub_api.rs:253`); both keep `--sandbox`. The Hub demotion to `DenyAll` without an MCP URL (`acp.rs:1269`) also keeps it.
- Changed assertion: `crates/polyclave-adapters/tests/acp_bridge.rs:197-199`, `contains` → `!contains`, matches the `PLAN-ISSUES.md` D7 entry (old and new text identical). The reviewer assertion is untouched.

## 4. Test hygiene and portability

- The only pre-existing assertion changed is the `acp_bridge.rs` one above (recorded). The `tests/worker.rs` change appends assertions to an existing test; the D5 test is new.
- No fixed sleeps introduced.
- Windows: the pty profile code lives in the macOS Seatbelt isolation type, and the new worker test is `cfg(target_os = "macos")`. The `acp.rs` and `hub_api.rs` changes are platform-neutral; the D5 test uses no unix-only API.
- Nit 1: the D5 test registers `deepseek-account` as a keyring account without storing a secret; `from_registered` evidently accepts it (the assertions rely on it). A comment would help.

## Report hygiene

Paths in this report are repository-relative; no absolute paths, `file://` links, or Windows profile literals.
