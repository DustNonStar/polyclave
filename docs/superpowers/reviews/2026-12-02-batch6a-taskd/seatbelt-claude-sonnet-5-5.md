# Review: batch 6A Task D1 + D2 (agy/dsh Seatbelt, denied-tool reply)

Range `9df62db..4579eb2`. Static review only; no source or tests were modified. I read the diff and the surrounding code. I did not run the test suite or a live agy/dsh.

## Verdict

**APPROVE WITH NITS**

High: 0 | Medium: 2 | Low: 3 | Nits: 2

## 1. Seatbelt profile (agy, dsh)

- Write roots for non-Claude vendors are the worktree, the whole staging root and `<state>/tmp` (`crates/polyclave-adapters/src/claude.rs:355-359`), plus that vendor's isolated home from `isolated_home_for` (`claude.rs:70-74`, used at `claude.rs:225-226`). This matches D1 item 1 and decision 19. There is no `$HOME`-wide or `/tmp`-wide write. The worktree `.git` is still denied (`claude.rs:365-366`). Claude's roots are unchanged (`claude.rs:346-354`).
- The state-dir read restriction is unchanged (`claude.rs:289-297`): reads under `state` are denied except the write roots and the config literal.
- SBPL injection: every path goes through `escape_sbpl_path`, which rejects `"`, `\`, NUL and newlines (`claude.rs:203-207`). The dsh loopback ports reach the profile only as a parsed `u16` (`claude.rs:262-269`). The same strict `parse_host_port` (`claude.rs:65-120`) rejects quotes, whitespace and `*`, and requires a numeric port. `extract_yaml_scalar` (`claude.rs:158-166`) only trims and cuts at quotes and `#`. A crafted `baseURL` cannot inject SBPL; the worst case is a loopback TCP port opened, which D1 item 2 allows for ports named in the user's own config. Non-loopback hosts are dropped (`claude.rs:147-157`).
- Only `Vendor::Dsh` adds those ports (`claude.rs:262`). The 443 and DNS rules still exclude localhost.

**Medium M1 — `<state>/tmp` is readable as well as writable, so a worker can read other runs' bearer tokens.** `profile_for_vendor` copies the write roots into `state_read_exceptions` (`claude.rs:230`). With `<state>/tmp` as a write root, an agy or dsh Worker can read every file in it. That directory holds other concurrent turns' token-bearing files: Claude `mcp-turn-<id>.json` and dsh `dsh-patch-turn-<id>.yml` (`crates/polyclave-adapters/src/lib.rs:174-184`). Claude Workers can read only their own config literal. D1 and decision 19 prescribe `state/tmp` as a write root, so this is spec-conformant, but the read side is an unintended extension. Fix: keep `<state>/tmp` out of the read exceptions (write rule only), or use a per-turn subdirectory.

**Low L1 — The dsh overlay lives in a directory the Worker can write.** The Worker could replace or delete its own turn's overlay file. Covered by M1's fix.

## 2. `requires_external_isolation` enforcement

- `vendor_capabilities` sets `true` for agy and dsh (`crates/polyclave-adapters/src/lib.rs:75`, `lib.rs:84`). Codex and Claude values are unchanged.
- The runner checks the flag for every vendor before dispatch (`crates/polyclave-core/src/runner.rs:658-663`) and maps `IsolationUnavailable` to an error exit carrying the message (`runner.rs:420-425`). The reason names the vendor (`lib.rs:89-106`).
- `agy_acp_worker` and `dsh_worker` also fail closed on `None` (`crates/polyclave-adapters/src/agy.rs:25`, `crates/polyclave-adapters/src/dsh.rs:106`), which is defence in depth.
- Windows and Linux: `default_worker_isolation` returns `None` off macOS, so both vendors are refused with the reason.
- Claude: same refusal flow and same Seatbelt roots; the message text is identical via `isolation_vendor_label`. `apply_staging_temp_env` replaces inline code with the same env keys, plus `CLAUDE_CODE_TMPDIR` (`lib.rs:483-505`, `claude.rs:479-488`). Codex does not use isolation.

## 3. agy confinement through the bridge

- The bridge launch itself is wrapped: the returned executable is `sandbox-exec` with args `-p <profile> <bridge> <bridge args>` (`agy.rs:40-50`, `claude.rs:307-314`). The `agy acp` child the bridge spawns inherits the profile, because Seatbelt profiles are inherited by children and cannot be loosened. Nothing agy spawns can leave the profile on macOS.
- The profile keeps `(allow process*)` and `(allow mach-lookup)` as for Claude, so this is not a regression.
- The MCP port is parsed from `mcp_url` (`claude.rs:337-342`).

**Low L2 — No evidence that agy actually runs under this profile.** I saw no live or fake-agy check that agy needs no further writable path (D1 item 4 asks for one). The new tests in `crates/polyclave-adapters/tests/acp_bridge.rs` and `crates/polyclave-adapters/tests/worker.rs` check the generated command and profile text. The lead's live re-run is the real gate; a missing runtime path would fail the Worker closed, not open.

## 4. agy permission path check

- `is_outside_worktree_edit` (`crates/polyclave-adapters/src/acp.rs:455-478`) applies only under `PermissionPolicy::Worker` (`acp.rs:525-529`). It covers `edit`, `delete` and `move` (case-insensitive), reads `locations[].path` and path-like `rawInput` keys, joins relative paths to the worktree, and answers `reject_once` (or cancel if none is offered). Other kinds, `DenyAll` and `HostToolsOnly` are unchanged.
- `resolve_path_for_containment` (`acp.rs:393-415`) canonicalizes the deepest existing prefix and re-appends the rest, so a symlink pointing outside is caught (a test covers `escape-link`).

**Medium M2 — `..` after a symlink bypasses the check.** `normalize_lexical` (`acp.rs:372-391`) collapses `..` before symlink resolution (`acp.rs:394`). The path `<wt>/link/../x`, where `link` is a symlink to `/outside/sub`, normalizes to `<wt>/x` and is judged inside, but the OS resolves it to `/outside/x`. A Worker can create `link` itself. The Seatbelt profile still blocks the real write, so this is a defence-in-depth gap, not a sandbox escape. Fix: resolve symlinks component by component, treating a `..` that follows a symlink as resolved on the target. No test covers this case.

**Low L3 — Fail-open on missing or unknown path fields.** An `edit` call with no `locations` and no recognised `rawInput` key (for example `filename` or `uri`) is allowed, as is a call with no `kind`. The key list is a heuristic; the OS profile is the real boundary.

## 5. D2 denied-tool text

- The text is emitted only in the `end_turn` branch when `!emitted_agent_text && !denied_tools.is_empty()` (`acp.rs:1388-1402`). The result status is untouched (`Ok(())`); other stop reasons still error.
- `emitted_agent_text` is set for non-empty redacted text chunks and for the final flush (`acp.rs:1093`, `acp.rs:1139`). Denials are recorded for both `cancelled` and `reject*` answers (`acp.rs:1117-1123`) and de-duplicated.
- No secret: the text contains only the agent-supplied title/name and kind, and passes through `emit`'s `redact_text` (`acp.rs:1167-1170`) for the bridge token. The title is agent-controlled, so its content is arbitrary apart from that redaction.

## 6. Tests and hard rule 2

- No test was deleted, ignored or given a fixed sleep (the test diff has no `sleep`, `#[ignore]` or removed `fn`). Changed pre-existing tests are renames (`ClaudeIsolation` to `WorkerIsolation`, `claude_isolation` to `worker_isolation`), the new `Error::IsolationUnavailable(Vendor)`, the capability flips `false` to `true`, extra isolation arguments for `agy_acp_worker` and `dsh_worker`, and two core dsh tests that now attach `PassThroughIsolation`. These are recorded in `PLAN-ISSUES.md` (first entry) and fit rule 2(c) and 2(d). Nothing was weakened.

**Nit N1 — Unrecorded one-line renames.** `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/lead_mcp_tests.rs` and `bins/polyclaved/src/routes.rs` changed `claude_isolation: None` to `worker_isolation: None` in test literals. The `PLAN-ISSUES.md` entry lists `crates/polyclave-core/tests/recovery.rs` and `bins/polyclaved/src/hub_api/tests.rs` but not these files.

**Nit N2 — Coverage gaps.** No test covers the `..`-after-symlink case (M2), the `<state>/tmp` read exposure (M1), or `extract_yaml_scalar` with quotes or comments in a dsh `baseURL`. `PassThroughIsolation` is duplicated in two core tests and could be a shared helper.
