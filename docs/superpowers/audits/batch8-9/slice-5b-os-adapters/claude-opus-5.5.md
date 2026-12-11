# Batch 8→9 Audit — slice-5b-os-adapters

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty)
- **Vendor / Observed Model / Effort**: `claude / claude-opus-5-5 / unknown (host preflight)`
- **Network Access Observed**: `no`. No web or external access. The only network activity was loopback connect probes from inside this Worker's sandbox: dev-window ports connected; other loopback ports were refused with EPERM.

## Executive Summary
- **[P0] Secrets still travel in process environments that every Seatbelt Worker can read (F1).** From inside this audit's own Claude Worker sandbox, `KERN_PROCARGS2` returned the exec-time environment of every same-user process sampled. That includes the daemon (credential-like names present) and a Worker supervisor holding the Claude OAuth token. The mitigation recorded in PLAN-ISSUES.md:1287 (item 7) is not implemented: start the daemon with a clean environment and pass the token by file. Because one MCP listener serves all Runs (`bins/polyclaved/src/main.rs:92-94`), a Worker can also take a concurrent Codex/agy Run's `POLYCLAVE_MCP_TOKEN` and call host tools as that Run.
- **[P0, host check pending] agy Workers can probably read login-keychain secrets, and every Seatbelt Worker can read the clipboard (F2).** The agy profile un-denies `~/Library/Keychains` (`claude.rs:37`), and every profile keeps a bare `(allow mach-lookup)` (`claude.rs:636`). `read_macos_keychain` is built around a standing "Always Allow" for `/usr/bin/security`, so an agy Worker that runs `security ... -w` likely receives Polyclave's own Claude and GitHub items. `pbpaste` returned rc=0 from this sandbox.
- **[P1] Three reliability defects:**
  - MCP rejects request bodies over 64 KiB while `submit_result` promises 128 KiB (`mcp.rs:807` vs `mcp.rs:222`, F3).
  - The `released_worker...` 0% CPU hang has a concrete chain: Seatbelt EPERM, then a `fake_agent` panic, then a blocking `accept()` that cannot be cancelled, then a runtime drop that waits forever (F4).
  - Windows `write_private_file` opens with share mode 0, which explains the intermittent `os error 32` reached from `daemon.rs:114` (F5).
- **Supervision is sound in normal flows.** The four-step handshake, process-group kill, turn-marker scan and Windows Job Objects all hold. The gaps:
  - post-crash orphans, because the marker is never persisted (F7);
  - Windows `scope_subtree` samples an arbitrary Job (F9);
  - hashed dev-port windows collide (about 3% at 5 concurrent Runs, F10);
  - Windows credential copies are discarded every turn (F11).
- **Cuts (F14-F18), none touching a §1.3 invariant:** about 1,000 production lines plus about 600 test lines.
  - the one-shot Hub-home migration;
  - agy/dsh legacy print-mode parsing;
  - the `is_missing_session_rpc_error` heuristic;
  - the generic host-tool matcher (removing it also tightens policy);
  - test-only public API.

## Finding Index
| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P0 | test-evidenced | known | `crates/polyclave-adapters/src/lib.rs:923` | Process environments readable via KERN_PROCARGS2 expose OAuth, lead and publish tokens and live MCP tokens to every Seatbelt Worker |
| F2 | P0 | needs-host-verification | novel | `crates/polyclave-adapters/src/claude.rs:37` | agy profile un-denies `~/Library/Keychains`; bare `(allow mach-lookup)` also exposes the clipboard (observed) |
| F3 | P1 | static-inference | novel | `crates/polyclave-adapters/src/mcp.rs:807` | 64 KiB HTTP body cap returns 413 for reports the 128 KiB report cap accepts |
| F4 | P1 | static-inference | known | `tests/fixtures/fake_agent.rs:220` | released_worker hang: sandbox EPERM causes a fixture panic, and the blocking accept outlives the test runtime |
| F5 | P1 | needs-host-verification | known | `crates/polyclave-os/src/windows.rs:1249` | Windows `write_private_file` share mode 0 plus `lock_host` check-then-open yields `os error 32` |
| F6 | P2 | test-evidenced | novel | `crates/polyclave-adapters/src/claude.rs:383` | Claude Worker reach too wide: all of `~/.claude`, a shared writable vendor home, the user's `/private/tmp/claude-<uid>` |
| F7 | P2 | static-inference | novel | `crates/polyclave-core/src/runner.rs:621` | Turn scope marker never persisted; escaped descendants survive a daemon crash |
| F8 | P2 | static-inference | novel | `crates/polyclave-os/src/lib.rs:418` | Residual unbounded waits rely on one guard each; Windows `CommandTree` drop aborts the daemon |
| F9 | P2 | static-inference | novel | `crates/polyclave-os/src/windows.rs:951` | Windows `scope_subtree` samples an arbitrary live Job, not the one holding `root_pid` |
| F10 | P2 | static-inference | novel | `crates/polyclave-adapters/src/lib.rs:1025` | Hashed dev-port windows collide (about 3% at 5 Runs, about 33% at 16) |
| F11 | P2 | needs-host-verification | novel | `crates/polyclave-os/src/windows.rs:1261` | Windows login-file copies are deleted and re-copied from the original every turn |
| F12 | P2 | static-inference | novel | `crates/polyclave-adapters/src/claude.rs:48` | Credential denylist gaps: XDG git store, publish tokens, non-zsh/bash histories |
| F13 | P2 | static-inference | novel | `crates/polyclave-adapters/src/acp.rs:567` | Small items: ACP edit containment vs add_dirs, dsh PORT env, stderr redaction, misleading dsh comment |
| F14 | Cut | static-inference | novel | `crates/polyclave-adapters/src/lib.rs:404` | One-shot Hub-home migration (about 380 production + 600 test LOC) |
| F15 | Cut | static-inference | novel | `crates/polyclave-adapters/src/agy.rs:95` | agy (and possibly dsh) legacy print-mode event parsing (about 135 LOC) |
| F16 | Cut | static-inference | novel | `crates/polyclave-adapters/src/acp.rs:796` | `is_missing_session_rpc_error` heuristics replaced by an exact match (about 200 LOC) |
| F17 | Cut | static-inference | novel | `crates/polyclave-adapters/src/acp.rs:276` | Generic host-MCP matcher reduced to the `call_mcp_tool` shape (about 120 LOC, stricter) |
| F18 | Cut | static-inference | novel | `crates/polyclave-os/src/lib.rs:150` | Test-only or dead public API, duplicated env block, unbuilt Linux arms (about 150-300 LOC) |

## Prioritized Action List
- **Must fix before Batch 9 (P0/P1)**: F1, F2, F3, F4, F5
- **Fold into Batch 9 design**:
  - F6: the Worker home model (per-Run writable overlay, read-only shared home);
  - F7: persist the turn scope with the manager's turn model;
  - F10: host-allocated port windows, needed for parallel jobs;
  - F9, F11.
- **Cut / Simplify**: F14, F15, F16, F17, F18
- **Defer**:
  - F8;
  - F12 (bundle with the F2 profile change);
  - F13.

## Callers
- **Coverage Declaration**:
  - **Full read:**
    - `crates/polyclave-os/src/{lib.rs,unix.rs,windows.rs,path.rs,bin/os-fixture.rs}` (production regions);
    - `crates/polyclave-adapters/src/{lib.rs,acp.rs,claude.rs,codex.rs,agy.rs,dsh.rs,mcp.rs}` (production regions);
    - `tests/fixtures/fake_agent.rs`.
  - **Grep-only:**
    - inline `#[cfg(test)]` modules of the files above;
    - `crates/polyclave-os/tests/{supervision.rs,command_tree_windows.rs}`;
    - `crates/polyclave-adapters/tests/{worker.rs,acp_bridge.rs,mcp.rs}`.
  - **Cross-slice lookups, only to verify findings:**
    - `crates/polyclave-core/src/runner.rs`, `crates/polyclave-core/tests/worker.rs`;
    - `crates/polyclave-hub/src/{cli_provider.rs,pr_gate.rs}`;
    - `bins/polyclaved/src/{main.rs,daemon.rs,lead_mcp.rs,hub_api/tests.rs}`;
    - `crates/polyclave-store/src/schema.sql`, `README.en.md`, `PLAN-ISSUES.md`.
  - **Not touched:** everything else.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - **Supervision.**
    - `spawn_supervised` -> `supervisor_exec_entry`: ready/go/released handshake, `MAX_PROMPT` 16 MiB, 10 s ready timeout with identity check, `exclude_old_supervisor` 5 s.
    - `guard_parent` and `finish_parent_guard`.
    - `kill_scope`, `scope_children`, `scope_subtree`, `kill_process_tree`.
    - `cancellable_output` (`CommandTree`).
    - Windows Job Objects: `spawn`, `drain_job`, `SCOPE_JOBS`, `kill_on_close_job`.
  - **Private files and credentials.**
    - `create_private_dir`; `write_private_file` on both platforms; `is_owned_by_current_user`.
    - `read_provider_credential(_cached)` (60 s cache), `read_macos_keychain`, `write_provider_credential`.
    - `claude_auth_environment`; `base_environment` (26-key allowlist plus PATH and `GIT_TERMINAL_PROMPT=0`).
    - Isolated homes and hub homes with credential links.
  - **Seatbelt.** `MacosSeatbeltIsolation::{detect, profile_for_vendor, render_seatbelt_profile, verified_worker_command_for, build_host_check_profile}`, `default_worker_isolation`.
  - **Agent MCP surface (the adapter side of D4 #2).**
    - `Mcp::listen` binds `127.0.0.1:0`, one listener per daemon.
    - `handle`: Origin -> 403, bearer up to 256 bytes, body cap, auth checked before JSON parse errors.
    - `active()` SQL binding, `can_stage`, `safe_text` rejection of token echoes.
  - **ACP.**
    - `PermissionPolicy` Worker / HostToolsOnly / DenyAll, never allow-always.
    - Worktree edit containment, `StreamRedactor`, resume and missing-session handling.
    - `--sandbox` passed only for non-Worker policies; `POLYCLAVE_MCP_TOKEN` removed from the agy child env.

## Safety constraints
- **Non-Cuttable Invariants Audit**:
  1. **R1/R3 and Attempt isolation: at risk (F1).** On its own, `active()` correctly binds a token to the running, authorized, unrevoked turn of the current attempt of a non-terminal Run (`mcp.rs:520-546`). F1(b) breaks this by letting one Worker present another Run's token.
  2. **Git red lines: at risk only through F2.** Worker profiles deny writes under `.git`. Workers get `GIT_TERMINAL_PROMPT=0` and no git credentials in env (the fake_agent env check asserts this). If F2 is confirmed, the GitHub credential is reachable from agy.
  3. **Sandbox fail-closed and credential isolation: fail-closed confirmed; credential isolation weakened by F1, F2, F6 and F12.** Fail-closed evidence: `claude.rs:129-133`, `claude.rs:748-758`, `Error::IsolationUnavailable`.
  4. **Five auth surfaces: Agent MCP adapter layer confirmed.** Origin, bearer, auth-before-parse, revocation and `can_stage` all check out. F3 is an availability defect, not an auth bypass.
  5. **Untrusted data and prompt injection: one gap (F6).** ACP never answers allow-always, and HostToolsOnly allows only host MCP tools (F17 makes this stricter). The gap: skills planted by a Worker persist across Runs and projects, outside memory curation.
  6. **Private files: confirmed.**
     - Unix uses `0600`/`0700` with `create_new` and fsync.
     - Windows uses an owner-only DACL (`windows.rs:1184-1223`).
     - Windows `is_owned_by_current_user` always returns true (`windows.rs:1239`), so it relies on the DACL.
     - The F5 fix keeps the DACL.
  - None of the cuts F14-F18 weakens these invariants.
- **Verification of Plan's "To-Verify" Claims**:
  - **`allow_network: true` hardcoded for claude/agy/dsh (D8b): confirmed.**
    - The flag is set at `claude.rs:429`.
    - The outbound rule block is `claude.rs:602-622`: `*:80`, `*:443` and udp 53, excluding localhost.
    - The host-check profile sets it false (`claude.rs:353`).
    - Codex shell sets `network_access=false` (`codex.rs:48`).
  - **`can_stage = !review_only` (§2.2): confirmed.** See `mcp.rs:531-538`. It additionally requires `uses_host_staging` and a start, retry, correction or worker_chat mode.
  - **`submit_result` accepts up to 128 KiB (§2.2): partial.** The tool cap is 128 KiB (`mcp.rs:222`), but the HTTP body cap is 64 KiB (`mcp.rs:807`). See F3.
  - **Codex `max` clamped to `xhigh` (§2.1): confirmed** (`codex.rs:21-30`).
  - **agy/dsh `supports_reasoning_effort: false` (§2.1): confirmed** (`crates/polyclave-adapters/src/lib.rs:77,85`).
  - **`released_worker_cancels_without_correction_and_removes_only_turn_files` 0% CPU hang (D5.3): mechanism confirmed** by static reading, with the trigger observed; see F4. `POLYCLAVE_TURN_SCOPE` works in-process but is not persisted; see F7.
  - **`crates/polyclave-core/tests/worker.rs:838` Windows 10060 (D6): partial.**
    - `connect_loopback` (`:840-863`) already retries `TimedOut` (10060 is WSAETIMEDOUT) until a 10 s deadline.
    - The retry loop busy-spins on `yield_now()` (`:859`, PLAN-ISSUES.md:1339).
    - Whether a loaded `windows-latest` runner exhausts the 10 s needs Windows logs.
  - **`write_private_file` causing `os error 32` (D6; `cli_daemon_lifecycle.rs:151`, `daemon.rs:114`): confirmed as the candidate root cause; Windows run pending.** The chain: `daemon.rs:114` is `lock_free(&state)?`, which calls `lock_host` (`main.rs:301-321`), which hits share mode 0 at `windows.rs:1249`. See F5.
  - **`std::fs::canonicalize` `\\?\` prefix (D6): refuted for this slice.** `canonical_real_path` is `dunce::canonicalize` (`crates/polyclave-os/src/path.rs:5-7`), and slice production code contains no raw `std::fs::canonicalize`.
  - **`sandbox-exec` as a single point of failure (D6): confirmed, and it fails closed.** `detect` requires `/usr/bin/sandbox-exec` (`claude.rs:129-133`). Without it, claude/agy/dsh Workers return `IsolationUnavailable`, leaving Codex as the only Worker vendor, as it already is off macOS.
  - **Fail-closed off macOS (§1.3 #3): confirmed** (`claude.rs:748-758`). Codex's own sandbox on Windows was not verified.
  - **PLAN-ISSUES.md:1287 item 7 (clean daemon environment; token by file): not implemented** at the baseline (test-evidenced). See F1.
  - **PLAN-ISSUES.md:1353 (the Worker test command): partial.** The proposed `--exclude polyclave-adapters` run still includes the fake-agent barrier tests, which hang inside a Worker. See F4.

## Frequency claims
- **Complexity Budget / Trigger & Intervention Evidence**:

| Module | LOC | pub fn | Error variants | Switches | Tests | Real-device verified |
|---|---|---|---|---|---|---|
| `polyclave-os/src/lib.rs` | 574 | 28 (+2 crate) | io::Error only | `POLYCLAVE_TURN_SCOPE` marker; `hard_stop_excludes_writers` = cfg!(windows) | 9 inline; `tests/supervision.rs` 6 | macOS yes (this audit runs under it) |
| `polyclave-os/src/unix.rs` | 1,302 | 9 (+21 crate) | io::Error only | Linux `/proc` and `ps` arms (non-macOS cfg) | 17 inline (+1 macOS-only) | macOS CI and live; Linux arms never built in CI |
| `polyclave-os/src/windows.rs` | 1,297 | 8 (+22 crate) | io::Error only | `COMSPEC` | 10 inline; `tests/command_tree_windows.rs` 6 | Windows CI only (intermittent) |
| `polyclave-os/src/path.rs` | 52 | 4 | none | `POLYCLAVE_EXTRA_PATH` | 1 inline | macOS live |
| `polyclave-os/src/bin/os-fixture.rs` | 97 | n/a | n/a | 7 fixture modes | n/a | n/a |
| `polyclave-adapters/src/lib.rs` | 1,048 | 17 (+6 crate) | `Error` 3 | `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `AGY_HOME`, `GEMINI_HOME`, `DSH_HOME`, `POLYCLAVE_NO_KEYCHAIN`; 26-key env allowlist | `tests/worker.rs` 48 (shared) | macOS live (Claude Worker) |
| `polyclave-adapters/src/acp.rs` | 1,582 | 17 | `BridgeError` 3 + RPC codes 3 | `PermissionPolicy` x3, `strict_resume`, `ProcessTreeMode` x2 | `tests/acp_bridge.rs` 24 | agy 1.5.25/1.5.26 smoke (PLAN-ISSUES) |
| `polyclave-adapters/src/claude.rs` | 927 | 13 | crate `Error` | profile flags (`allow_network` always true for Workers) | via `tests/worker.rs` | macOS live (this audit's profile) |
| `polyclave-adapters/src/codex.rs` | 146 | 4 | crate `Error` | `service_tier`, effort clamp | 1 inline; `tests/worker.rs` | not checked |
| `polyclave-adapters/src/agy.rs` | 182 | 2 | crate `Error` | none | `tests/worker.rs` | not checked |
| `polyclave-adapters/src/dsh.rs` | 322 | 13 | crate `Error` | overlay patches | `tests/worker.rs` | not checked |
| `polyclave-adapters/src/mcp.rs` | 826 | 4 | `CallError` 4 | none | 5 inline; `tests/mcp.rs` 11 | live (this submission) |
| `tests/fixtures/fake_agent.rs` | 241 | n/a | n/a | about 12 `Fixture:` prompt switches | n/a | n/a |

- **Slice production LOC** (fact pack): `polyclave-os` 3,322 plus `polyclave-adapters` 5,033 = 8,355, plus the 241-line fixture. CI builds only macOS and Windows, so about 150 Linux-only lines in `unix.rs` are never compiled.
- **Live evidence** gathered by this audit from inside its own Claude Worker sandbox (counts and booleans only, no values printed):
  - `KERN_PROCARGS2` was readable for 718 of 718 same-uid PIDs. The daemon had 72 env entries, 6 with credential-like names. A Worker supervisor carried the Claude OAuth variable. See F1.
  - A loopback connect outside the Run's dev window failed with EPERM, while a dev-window port connected. See F4.
  - `pbpaste` returned rc=0 (output discarded). See F2.
  - `/private/tmp/claude-<uid>` contained entries created by Claude Code sessions outside Polyclave. See F6.
  - 44 per-project transcript directories under `~/.claude/projects` were listable. See F6.
- **Fallback triggers:** no Run logs were in scope, so there is no evidence on how often the F16/F17 heuristic branches actually fire.

## Findings

### F1 [P0] [test-evidenced] [known] Process environments readable via KERN_PROCARGS2 still carry secrets and live MCP tokens
- **Location**:
  - `crates/polyclave-adapters/src/lib.rs:923-954` (`claude_auth_environment`).
  - Callers: `crates/polyclave-adapters/src/claude.rs:872` (`claude_worker`) and `crates/polyclave-hub/src/cli_provider.rs:553` (Hub).
  - MCP token in env: `crates/polyclave-adapters/src/codex.rs:110` (`codex_worker`), `crates/polyclave-adapters/src/agy.rs:62` (`agy_acp_worker`); the bridge reads it at `crates/polyclave-adapters/src/acp.rs:1513`.
  - Profile rules: `crates/polyclave-adapters/src/claude.rs:634-635` (`(allow process*)`, `(allow sysctl-read)`).
  - Cross-slice carriers, cited only to size the impact:
    - `crates/polyclave-hub/src/pr_gate.rs:2329`: the publish token in the push env.
    - `bins/polyclaved/src/lead_mcp.rs:52`: `POLYCLAVE_TOKEN` in every `mcp-lead` config.
    - `bins/polyclaved/src/main.rs:92-94`: one MCP listener for all Runs.
- **Problem / Drift / Redundancy**:
  - PLAN-ISSUES.md:1287 already records that Seatbelt cannot block `sysctl KERN_PROCARGS2`. It prescribes two mitigations: start the daemon with a clean environment, and pass the token by private file. Neither exists at `b33f4cd`.
  - From inside this sandbox, every same-uid process sampled exposed its exec-time environment. That included the daemon (credential-like names present) and a Worker supervisor carrying the Claude OAuth variable.
  - Any claude/agy/dsh Worker, including one steered by hostile repo content, can therefore read:
    - **(a) The user's Claude OAuth token** while any Claude Worker or Claude Hub turn runs. It is fetched from the keychain and then placed in a child env, which undoes the keychain storage.
    - **(b) `POLYCLAVE_MCP_TOKEN` of every concurrent Codex or agy turn.** The bridge keeps the token in its own exec-time env even though it strips it from the agy child. Every Worker profile allows the one shared MCP port (`claude.rs:394-396`), and the token is the only credential, so a thief can call `submit_result`, `block` or `commit_and_stage` as the victim Run. That is a cross-Attempt forgery path; review and the PR gate still stand before `done`.
    - **(c) The lead device token** of any running `mcp-lead`, and the GitHub publish token during a gate push.
    - **(d) Whatever the login shell exported** into the daemon.
  - Whether (c) is usable depends on reaching the daemon API. Loopback 4310 is not allowed to Workers. However, `tailscale serve --bg 4310` (README.en.md:149) publishes it on `:443` of the tailnet address, which the non-localhost `*:443` rule (`claude.rs:617`) permits. How the daemon authenticates that path is Slice 4's to confirm.
- **Action & Blast Radius**:
  1. **Never put a secret in the exec-time env of a process a Worker can see.** `unsetenv` after start does not help, because `KERN_PROCARGS2` returns the exec-time copy.
     - Use a per-turn 0600 file allowed only as a read-only literal. Claude's `mcp-turn-N.json` and the dsh overlay already work this way.
     - Or use a pipe/fd, as `spawn_supervised` already does for the prompt.
     - The agy bridge can read its token from such a file.
     - Codex needs a per-turn config file instead of `bearer_token_env_var`, if its CLI supports one.
  2. **Deliver the Claude OAuth token via a per-turn file or helper.** If the CLI accepts only env, record the residual risk in the README sandbox section, and by default avoid running Claude turns alongside other-vendor Workers.
  3. **Re-exec the daemon at startup** with `env_clear()` plus an allowlist (`base_environment()` already exists). About 30 LOC in `bins/polyclaved`; this removes (d).
  4. **Document `tailscale serve --https=8443`** (any port other than 80/443).
  - Estimated size: +80..150 LOC across adapters, the core runner and daemon startup, plus env-allowlist tests. All tightening.
  - Caveat: Codex Workers run under Codex's own sandbox, so a file-based token is only as private as that sandbox's read scope (see Not Checked).

### F2 [P0] [needs-host-verification] [novel] agy profile un-denies the login keychain; bare `(allow mach-lookup)` also exposes the clipboard
- **Location**:
  - `crates/polyclave-adapters/src/claude.rs:37`: agy entry `[".gemini", "Library/Keychains"]`, exempted for agy via `claude.rs:427` and `:551`.
  - `claude.rs:546-548`: only the system keychains stay denied.
  - `claude.rs:636`: `(allow mach-lookup)`.
  - `crates/polyclave-os/src/lib.rs:515-530`: `read_macos_keychain`.
- **Problem / Drift / Redundancy**:
  - An agy Worker can read `~/Library/Keychains`, exec any binary (`(allow process*)`), and reach every Mach service, including the security daemon.
  - `read_macos_keychain` deliberately reads Polyclave's items through `/usr/bin/security`, so that one "Always Allow" grant to `security` "lasts across rebuilds" (`lib.rs:515-520`).
  - Once granted, any process that runs `/usr/bin/security find-generic-password ... -w` receives the item with no prompt. That covers:
    - the Claude OAuth item;
    - the GitHub credential read through `read_provider_credential`;
    - any other item whose ACL already trusts `security`, for example items stored by CLIs that shell out to it.
  - This quietly bypasses the explicit `~/.config/gh`, `.git-credentials` and `.netrc` denies (`claude.rs:48-74`) for keychain-stored tokens.
  - Separately, `/usr/bin/pbpaste` returned rc=0 inside this Claude Worker sandbox (output discarded). Every Seatbelt Worker can read whatever the user last copied, often a password or token. Nothing in docs mentions this.
- **Action & Blast Radius**:
  1. Establish what agy actually needs. If its login works with `~/Library/Keychains` denied, drop the exemption. Otherwise add `(deny process-exec (literal "/usr/bin/security"))` to the agy profile.
  2. Read Polyclave's own items in-process, with an ACL bound to a stable signing identity, instead of training users to trust `security`.
  3. Deny the pasteboard service (`(deny mach-lookup (global-name "com.apple.pasteboard.1"))` on current macOS; confirm with a profile test). No Worker needs the clipboard.
  4. Add a per-vendor profile unit test asserting these lines.
  - About +15 LOC plus tests. Tightening only.
- **Host Verification Command**: run each inside a live Worker turn; only exit codes are printed.
  - agy keychain: `/usr/bin/security find-generic-password -s Polyclave.Claude -a oauth_token -w >/dev/null 2>&1; echo rc=$?`. rc=0 means the secret is readable. Repeat with the GitHub credential's service and account.
  - Clipboard, from a claude or dsh Worker: `/usr/bin/pbpaste >/dev/null 2>&1; echo rc=$?`

### F3 [P1] [static-inference] [novel] MCP HTTP body cap (64 KiB) is below the `submit_result` report cap (128 KiB)
- **Location**:
  - `crates/polyclave-adapters/src/mcp.rs:807-810` (`handle`): `to_bytes(req.into_body(), 65536)`, then `PAYLOAD_TOO_LARGE`.
  - `mcp.rs:222`: `safe_text(raw, token, 128 * 1024)`.
- **Problem / Drift / Redundancy**:
  - The handler buffers at most 65,536 bytes of the JSON-RPC envelope, while `submit_result` validates `report` up to 131,072 bytes.
  - Any report of roughly 60 KiB or more is turned into a bare HTTP 413 before auth and JSON parsing. JSON escaping inflates newlines and quotes, and clients may `\u`-escape non-ASCII.
  - The Worker sees a transport error instead of the tool-level size error, so it cannot tell that shortening would help.
  - Plan §2.2 and this dispatch both state "up to 128 KiB", and full-audit reports are exactly the payload that crosses the line. This report was deliberately kept under the lower cap.
  - No test posts a 64-128 KiB report (grep of `crates/polyclave-adapters/tests/mcp.rs`).
- **Action & Blast Radius**:
  - Derive both limits from one constant, with the body cap set to the report cap x 1.5 plus the envelope (for example `200 * 1024`).
  - Add tests for a roughly 100 KiB report (accepted) and a 129 KiB report (tool-level error).
  - About +15 LOC. No auth change; the 413 path stays pre-auth.

### F4 [P1] [static-inference] [known] `released_worker_cancels_without_correction_and_removes_only_turn_files` hangs at 0% CPU inside a Worker sandbox
- **Location**:
  - `tests/fixtures/fake_agent.rs:76` (barrier connect) and `:210-220`: `connect_loopback` retries only TimedOut, Refused, Reset and Interrupted, then panics.
  - `crates/polyclave-core/tests/worker.rs:458-462`: `timeout(10 s, spawn_blocking(move || barrier.accept().unwrap()))`.
  - Same pattern at `bins/polyclaved/src/hub_api/tests.rs:7122-7125`.
  - Busy-spin at `crates/polyclave-core/tests/worker.rs:855-861` and `fake_agent.rs:218`.
- **Problem / Drift / Redundancy**: the trigger was observed here; the rest of the chain is read from code.
  1. Inside a claude/agy/dsh Worker, outbound loopback is allowed only to:
     - the MCP port;
     - the Run's dev window;
     - dsh ports;
     - proxies.

     See `claude.rs:393-412`. The barrier binds `127.0.0.1:0`, outside the window, so the fixture's connect fails with EPERM (observed from this sandbox), which Rust reports as `ErrorKind::PermissionDenied`.
  2. `fake_agent` does not treat `PermissionDenied` as retryable. It panics at `:220` and exits.
  3. The test's std `accept()` runs on the blocking pool; it never returns, and blocking tasks cannot be cancelled.
  4. After 10 s, `timeout` yields `Elapsed` and the test panics. Dropping the `#[tokio::test]` runtime then waits for every blocking task (tokio's documented shutdown), so the binary sits in `accept()` at 0% CPU forever.
  - Every fake-agent test whose listener is on an ephemeral port (`Mcp::listen`, barriers) fails in a Worker sandbox, and the barrier tests hang.
  - The Worker command proposed in PLAN-ISSUES.md:1353 (`--exclude polyclave-adapters`) still runs these binaries.
- **Action & Blast Radius**:
  - (a) Make barriers async: `tokio::net::TcpListener` with `timeout(listener.accept())`, so no blocking task outlives the test.
  - (b) In `connect_loopback`, map `PermissionDenied` to a distinct "sandbox denied loopback" exit, which the test reports as a clear failure.
  - (c) Replace `yield_now()` with `park_timeout(10 ms)` in both copies. This closes PLAN-ISSUES.md:1339.
  - (d) Until (a) lands, name the binaries to skip in the PLAN-ISSUES.md:1353 Worker guidance.
  - Test code only, about +40/-10 LOC. Needs the standing test-change authorization.

### F5 [P1] [needs-host-verification] [known] Windows `write_private_file` opens with share mode 0, the likely cause of the intermittent `os error 32`
- **Location**:
  - `crates/polyclave-os/src/windows.rs:1243-1259`: `CreateFileW(GENERIC_WRITE, 0, ..., CREATE_NEW)` with share mode 0 at `:1249`, then `write_all` and `sync_all`.
  - Call chain: `bins/polyclaved/src/daemon.rs:114` (`lock_free(&state)?`) -> `bins/polyclaved/src/main.rs:301-321` (`lock_host`).
  - The same pattern creates `daemon.log` at `daemon.rs:119`.
- **Problem / Drift / Redundancy**:
  - Share mode 0 makes every other open fail with `ERROR_SHARING_VIOLATION` (32) until the creating handle closes, which spans the write plus `FlushFileBuffers`.
  - `lock_host` is check-then-create-then-open. When two `mcp-lead` processes autostart the daemon together, this interleaving is possible:
    1. A creates `host.lock` with share mode 0.
    2. B sees the file exists (`symlink_metadata` ok), skips creation, and calls `OpenOptions::open`.
    3. B's open fails with os error 32. `lock_free` maps only `WouldBlock`, so `start_on_demand` fails at `daemon.rs:114`.
  - That matches the recorded `concurrent_mcp_leads_share_one_daemon` failure: Windows-only, intermittent, on an identical tree (fact pack §1).
  - The Unix version has no such exclusivity.
- **Action & Blast Radius**:
  - Open with `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`. The owner-only DACL (`windows.rs:1184-1223`) still limits who can open the file.
  - Make `lock_host` retry `ERROR_SHARING_VIOLATION` for up to about 1 s.
  - About +10 LOC. Invariant 6 is unaffected.
- **Host Verification Command**: on Windows, run `for ($i=0; $i -lt 50; $i++) { cargo test -p polyclaved --test cli_daemon_lifecycle concurrent_mcp_leads_share_one_daemon -- --exact }` before and after the change, and count `os error 32` failures.

### F6 [P2] [test-evidenced] [novel] Claude Worker reach is wider than its job
- **Location**:
  - `crates/polyclave-adapters/src/claude.rs:30-33` with `:551`: the whole `.claude` entry is exempted for Claude Workers.
  - `claude.rs:383`: the shared vendor home is a write root for every Run.
  - `crates/polyclave-adapters/src/lib.rs:787-791`: real skill directories are kept as "host-managed".
  - `claude.rs:721-727`: write root `/private/tmp/claude-<uid>`.
- **Problem / Drift / Redundancy**:
  - **(a) The whole `~/.claude` tree is readable.** With `CLAUDE_CONFIG_DIR` pointing at the isolated home, a Claude Worker needs only the link targets under `~/.claude`. Instead it can read the whole tree, including transcripts of every other project (listable here), prompt history and todos.
  - **(b) Planted instructions can persist across projects.** All Runs and projects of a vendor share one writable home. A Worker can create `skills/<name>/` or `CLAUDE.md` there. `sync_isolated_skills_dir` then preserves real directories forever, so later Workers in other projects may load the planted instructions. That bypasses memory curation and the invariant-5 boundary. Loading under `--setting-sources ""` is unverified.
  - **(c) The tmp root is shared with the user's own sessions.** `/private/tmp/claude-<uid>` is shared with the user's unsandboxed Claude Code sessions (entries from non-Polyclave sessions were present), so a Worker can read and alter their scratch files. `CLAUDE_CODE_TMPDIR` is already pointed at staging (`claude.rs:862`), so this root may no longer be needed.
- **Action & Blast Radius**:
  - (a) Exempt only the linked literals plus `skills/`.
  - (b) Make the shared home read-only for Workers, with a per-Run writable overlay or a per-Run `CLAUDE_CONFIG_DIR` seeded from it. Delete non-symlink skill directories the host did not create, tracked by an explicit host-managed manifest.
  - (c) Re-test Bash without the `/private/tmp/claude-<uid>` root, or with a per-turn subdirectory.
  - About +40..80 LOC. This is Batch 9 design input for per-vendor manager homes.
- **Host Verification Command**:
  1. In one Claude Worker turn, create `<isolated-home>/skills/probe/SKILL.md` containing a marker phrase.
  2. In a Worker turn of another project, ask the Worker to list its available skills and check for the marker.

### F7 [P2] [static-inference] [novel] Turn scope marker is never persisted, so escaped descendants survive a daemon crash
- **Location**:
  - `crates/polyclave-core/src/runner.rs:617-624`: the marker is generated into the child env only.
  - `crates/polyclave-os/src/unix.rs:254-258`: `cleanup_scope` -> `kill_scope` needs the in-memory marker.
  - `unix.rs:1254-1259`: `kill_process_tree` sends an identity-gated SIGKILL to the recorded group only.
  - `crates/polyclave-store/src/schema.sql`: no column for the marker.
- **Problem / Drift / Redundancy**:
  - The marker exists to find processes that left the process group (`setsid`, double-forked dev servers).
  - When the daemon dies, the supervisor's control-pipe guard signals only `getpgrp()` (`unix.rs:503-509`).
  - After restart, recovery can only use `kill_process_tree`, so the escapees keep running. They hold dev ports (the next Run in that window gets `EADDRINUSE`), worktree files and CPU.
  - Windows is covered by `KILL_ON_JOB_CLOSE`.
- **Action & Blast Radius**:
  - Store the marker on the turn row before `go`.
  - Have recovery call `kill_scope(marker)` alongside `kill_process_tree`.
  - About +25 LOC across store, core and os. Unix only.

### F8 [P2] [static-inference] [novel] Residual unbounded waits; Windows `CommandTree` drop aborts the daemon
- **Location**:
  - `crates/polyclave-os/src/lib.rs:414-418`: prompt pump `join()` after the Worker exits.
  - `crates/polyclave-os/src/unix.rs:526-530`: `finish_parent_guard` parks forever on POLLHUP, relying on the guard thread's group SIGKILL at `:503-509`.
  - `unix.rs:243-252`: `Process::wait` is unbounded.
  - `crates/polyclave-os/src/windows.rs:484-505`: `drain_job` waits INFINITE after `TerminateJobObject`, then loops unbounded on ActiveProcesses.
  - `windows.rs:511-519`: `Drop` calls `std::process::abort()` on any drain error.
- **Problem / Drift / Redundancy**:
  - No hang was observed, and normal flows are bounded: Workers drain stdin at start, and the group SIGKILL includes the supervisor itself.
  - Edge case: a Worker exits before reading a prompt larger than 64 KiB while an escaped descendant holds its stdin. The pump then blocks, and with it the supervisor and the host-side `wait`.
  - On Windows, one failing `QueryInformationJobObject` aborts the daemon and every other Run. That is fail-closed by design, but very coarse.
- **Action & Blast Radius**:
  - Drop the pump `join()`, since process exit ends the thread anyway (-1 LOC).
  - Give `Process::wait` a generous deadline with a diagnostic.
  - Optionally replace `abort()` with "mark the mirror untrusted and refuse new staging until restart", if the author agrees that still preserves invariant 2.
  - About +15 LOC.

### F9 [P2] [static-inference] [novel] Windows `scope_subtree` samples an arbitrary live Job
- **Location**:
  - `crates/polyclave-os/src/windows.rs:947-952`: `map.values().find_map(Weak::upgrade)`.
  - The `scope_children` doc comment is misplaced onto `scope_subtree` at `:927-946`.
  - Caller: `crates/polyclave-hub/src/cli_provider.rs:886-897`.
- **Problem / Drift / Redundancy**:
  - `SCOPE_JOBS` is keyed by marker, but `scope_subtree(root_pid)` takes whichever Job the map yields first. It returns all members except itself and `root_pid`.
  - With two concurrent Hub turns, turn A's activity sample can include turn B's processes and CPU time. A may then look busy (spec decision 41 ends turns by activity), and B's processes may be counted as A's new work.
  - The caller unions this with `scope_children(marker)`, so A is over-counted but never misses its own processes.
- **Action & Blast Radius**:
  - Pick the Job that contains `root_pid` (`IsProcessInJob`), or pass the marker, which the caller already has.
  - Move the doc comment to `scope_children`.
  - Add a two-Job inline test.
  - About +10/-5 LOC.

### F10 [P2] [static-inference] [novel] Dev-port windows are hashed, not allocated
- **Location**: `crates/polyclave-adapters/src/lib.rs:995-1035` (`dev_port_range_for_worktree`): FNV-1a of the Run id modulo 300 slots of 20 ports.
- **Problem / Drift / Redundancy**:
  - Two concurrent Runs share a window with probability 1 - prod(1 - i/300). That is about 1% at the default 3 Runs, about 3.3% at the audit's 5, and about 33% at the 16-Run maximum. The doc comment says "rarely".
  - When it happens, both Runs get the same `PORT`, so the second dev server fails with `EADDRINUSE`.
  - Each Run's profile also admits loopback to the other's window (`claude.rs:405-412`), so browser tests can hit the wrong Run.
- **Action & Blast Radius**:
  - Have the host allocate the lowest free slot among active Runs, persisted with the Run, using the hash only as the first probe.
  - About +30 LOC. Pairs with Batch 9 parallel jobs.

### F11 [P2] [needs-host-verification] [novel] Windows login-file copies are deleted and re-copied every turn
- **Location**:
  - `crates/polyclave-os/src/windows.rs:1261-1270`: `prepare_isolated_link` copies files via `write_private_file`.
  - `crates/polyclave-adapters/src/lib.rs:798-815`: `sync_isolated_entry` removes any non-symlink destination and re-links it.
- **Problem / Drift / Redundancy**:
  - Codex is the only Worker vendor on Windows. When its CLI refreshes OAuth tokens it rewrites the isolated `auth.json`.
  - The next turn deletes that copy and re-copies the user's original. If the provider rotates refresh tokens, the original now holds a consumed one: the Worker's next refresh fails, and under reuse detection the user's own CLI can be logged out.
  - Deleting a copy that another Codex process holds open without `FILE_SHARE_DELETE` fails with os error 32 and aborts the launch.
- **Action & Blast Radius**:
  - On Windows, compare mtimes: copy back to the original when the isolated copy is newer, and copy forward only when the original is newer.
  - Retry the delete on a sharing violation.
  - About +25 LOC. A hardlink works only if the CLI writes the file in place.
- **Host Verification Command**: on Windows, after a Codex Worker turn that refreshed an expired token, compare `Get-FileHash` of `%USERPROFILE%\.codex\auth.json` and the isolated copy, then run `codex login status` in the user's own shell.

### F12 [P2] [static-inference] [novel] Credential denylist gaps
- **Location**: `crates/polyclave-adapters/src/claude.rs:48-74` (`ALWAYS_DENIED_HOME_SUBPATHS` and `_LITERALS`).
- **Problem / Drift / Redundancy**:
  - **Git:** `.git-credentials` is denied, but git's XDG store `~/.config/git/credentials` is not.
  - **Histories:** zsh and bash history are denied, but these are not:
    - fish (`~/.local/share/fish/fish_history`);
    - `~/.python_history`;
    - `~/.node_repl_history`;
    - `~/.psql_history`;
    - `~/.mysql_history`.
  - **Publish and registry tokens** that installs never need are also open:
    - `~/.cargo/credentials.toml` (installs read `config.toml`);
    - `~/.pypirc`;
    - `~/.docker/config.json`;
    - `~/.vault-token`;
    - `~/.terraform.d/credentials.tfrc.json`.
  - This is consistent with PLAN-ISSUES.md:1286 (item 6): npm, cargo and pip configs stay readable, and `~/.npmrc` remains a documented trade-off.
- **Action & Blast Radius**:
  - Add these entries plus a profile test.
  - About +12 LOC. Bundle with F2.

### F13 [P2] [static-inference] [novel] Small correctness and hygiene items
- **Location**: see each item.
- **Problem / Drift / Redundancy**:
  1. **ACP edit containment ignores the extra roots.**
     - `crates/polyclave-adapters/src/acp.rs:567-590` and `:595-617` reject agy edit, delete and move calls outside the worktree.
     - That includes `<staging>/polyclave-tmp`, which the profile and `add_dirs` grant for scratch work (PLAN-ISSUES.md:1285, item 5).
     - As a result, agy must fall back to shell writes for scratch files.
  2. **dsh Workers do not get `PORT` / `POLYCLAVE_DEV_PORTS` in env.**
     - Only `claude.rs:863` and `acp.rs:1312` set them.
     - The profile allows the window and the prompt names it (`crates/polyclave-core/src/runner.rs:1150`).
     - Tools that read `PORT` automatically will start on a denied port.
  3. **stderr bypasses the redactor.**
     - The agy child's stderr is inherited (`crates/polyclave-os/src/unix.rs:32`; spawned at `acp.rs:1320`).
     - `StreamRedactor` (`acp.rs:724-794`) covers only the translated stdout.
     - A vendor CLI that logs its MCP header on error would therefore bypass redaction.
     - Whether the runner redacts captured stderr is Slice 5a's to confirm.
  4. **The dsh comment overstates isolation.**
     - `dsh.rs:206-207` says the token "never reaches the environment of the tools it runs".
     - That is true for env, but the overlay is a read-only literal that the Worker's own tools can read.
     - The file-based design itself is the model F1 should copy.
- **Action & Blast Radius**:
  1. Pass the allowed extra roots into `permission_answer_for_worktree` (about +8 LOC).
  2. Call `apply_dev_ports_env` in `dsh_worker_from` (+1 LOC).
  3. Pipe the child's stderr through the redactor, or confirm runner-side redaction.
  4. Reword the comment.

### F14 [Cut] [static-inference] [novel] One-shot Hub-home migration
- **Location**:
  - `crates/polyclave-adapters/src/lib.rs:404-738`, plus thread-id plumbing at `:279-330`.
  - Tests in `crates/polyclave-adapters/tests/worker.rs`, about lines 3265-3900.
- **Problem / Drift / Redundancy**:
  - The migration runs only while `hub-homes/<vendor>/.migrated-from-isolated` is absent. That means once per vendor, on hosts that predate the Worker/Hub home split.
  - Fresh installs, including CLI-edition users, have nothing to migrate.
- **Action & Blast Radius**:
  - After confirming the marker exists on the author's host, delete the migration: about -380 production and -600 test LOC.
  - Worst case on a host that never migrated: Hub sessions start fresh, with no resume of threads from before the split.
- **Host Verification Command**: `ls <state>/hub-homes/*/.migrated-from-isolated`

### F15 [Cut] [static-inference] [novel] agy (and possibly dsh) legacy print-mode parsing
- **Location**:
  - `crates/polyclave-adapters/src/agy.rs:95-110` (legacy `step_update` branch) and `:121-181` (`type`-keyed legacy branch).
  - `crates/polyclave-adapters/src/dsh.rs:269-319` (compatibility events).
- **Problem / Drift / Redundancy**:
  - Production agy runs only through the ACP bridge, which emits just init, text, thought and result events (`acp.rs:1172-1273`).
  - `crates/polyclave-hub/src/cli_provider.rs:166-167` states that the print-mode flags are kept only for tests.
- **Action & Blast Radius**:
  - Delete the agy legacy branches and their tests: about -85 LOC. Keep `agy.rs:28-29`, which removes a legacy token-bearing file.
  - Delete the dsh compatibility branches (about -50 LOC) once one captured live dsh stream confirms current dsh never emits them.

### F16 [Cut] [static-inference] [novel] `is_missing_session_rpc_error` heuristics
- **Location**: `crates/polyclave-adapters/src/acp.rs:796-1037`.
- **Problem / Drift / Redundancy**:
  - About 240 lines of error-code and message heuristics decide when a failed `session/load` means "start a fresh session".
  - A broad match can silently drop context after a transient error.
- **Action & Blast Radius**:
  - Match agy's observed not-found error exactly (code plus message). On anything else, fail the turn so it retries.
  - About -200 LOC. Needs one captured agy 1.5.x error.

### F17 [Cut] [static-inference] [novel] Generic host-MCP tool-call matcher
- **Location**: `crates/polyclave-adapters/src/acp.rs:276-422` (the generic shapes in `is_host_mcp_tool_call`), next to `:231-261` (`is_agy_call_mcp_tool_for_host`).
- **Problem / Drift / Redundancy**:
  - Under `HostToolsOnly` (Hub and reviewer turns), any permission request that looks like a host MCP call is allowed.
  - The generic branch accepts many title, kind and rawInput shapes, and each extra shape is a chance for a non-host tool to pass.
- **Action & Blast Radius**:
  - Keep only the `call_mcp_tool` shape that agy actually sends.
  - About -120 LOC, and the policy becomes stricter, which helps invariant 5.
  - Confirm against a captured agy 1.5.26 permission request first.

### F18 [Cut] [static-inference] [novel] Test-only or dead public API, duplicated helpers, unbuilt Linux arms
- **Location**:
  - **Zero callers:**
    - `crates/polyclave-os/src/lib.rs:150` (`spawn_in_parent_group_scoped`);
    - `desktop_idle_secs` (`unix.rs:1261-1289`, `windows.rs:1272-1296`), none outside the crate.
  - **Used only by tests:**
    - `lib.rs:137` (`spawn_scoped`), only from `unix.rs` inline tests;
    - `acp::{translate_update, permission_answer_with_policy, permission_answer, run_bridge}` (`acp.rs:169,620,626,1543`), including the `cli_provider.rs` test module;
    - `dsh_args` and `dsh_args_with_patch` (`dsh.rs:114-127`);
    - `codex_args` (`codex.rs:12-18`);
    - `worker_tool_definitions` and `prepare_hub_home_without_migration_for_test`;
    - the `WorkerIsolation::{verified_command, verified_worker_command}` defaults (`crates/polyclave-adapters/src/lib.rs:113-143`); production uses `verified_worker_command_for`.
  - **Unreachable branch:** the `hub-homes` branch in `prepare_home_under` (`lib.rs:332-402`).
  - **Duplicated code:** the Windows env block (`windows.rs:203-216` vs `:425-438`).
  - **Never compiled in CI:** the Linux-only `/proc` and `ps` arms in `unix.rs`, about 150 LOC.
- **Problem / Drift / Redundancy**: public surface that production never calls, plus platform code that no CI job builds.
- **Action & Blast Radius**:
  - Delete the dead and test-only items, or point the tests at the production entry points: about -150 production LOC.
  - For the Linux arms, either delete them (about -150 more) or add a Linux `cargo check` CI job so they are at least built.

## Not Checked
- **Windows real-device behaviour:** F5, F9 and F11, `drain_job`, and Job-escape semantics. `command_tree_windows.rs` was read by grep only.
- **Codex's own sandbox.** Not checked whether `workspace-write` lets Worker tools read:
  - `<state>/polyclave.sqlite` (live MCP tokens are matched as stored plaintext, `mcp.rs:520-546`);
  - other turns' token files;
  - other vendors' logins.

  Also not checked: its enforcement on Windows, where it is the entire Worker boundary.
- **The agy keychain probe (F2).** This audit runs as a Claude Worker, whose profile denies `~/Library/Keychains`.
- **Skill and `CLAUDE.md` loading (F6b):** whether Claude Code loads them from `CLAUDE_CONFIG_DIR` under `--setting-sources ""`.
- **Tailscale path (Slice 4):** whether a Worker can reach the daemon via `tailscale serve` on `:443`, and how that path is authenticated.
- **Platform builds:**
  - the Linux build of `unix.rs`;
  - Windows junction `read_link` vs the `dunce` target comparison in `sync_isolated_entry` (possible per-turn junction churn, toolchain-dependent).
- **Captures needed before cutting:**
  - a live dsh event stream (F15);
  - agy's missing-session error shape (F16);
  - agy's permission-request shapes (F17);
  - the Hub migration marker on the host (F14).
- **Runner-side redaction of captured Worker stderr (F13.3)**, which belongs to Slice 5a.
- **No `cargo test` run.** Nested `sandbox-exec` is denied, and the fake-agent tests would hang (F4). Inline tests and the crates' `tests/` directories were grep-only, per plan §5.

VERDICT: REQUEST CHANGES