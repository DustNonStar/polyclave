# Batch 8→9 Audit — slice-5b-os-adapters

- **Code Baseline SHA**: `b33f4cd`
- **Dispatch Baseline SHA**: `ac80b89` (`git diff --stat b33f4cd..HEAD -- ':!docs'` empty; slice files byte-identical to `b33f4cd`)
- **Vendor / Observed Model / Effort**: `MiniMax / MiniMax M4 / unknown (host preflight)`
- **Network Access Observed**: `no`

## Executive Summary

- **One P1, and it is the root cause the CI snapshot has been asking for.** `polyclave_os::write_private_file` opens with `dwShareMode = 0` on Windows (`windows.rs:1243-1259`), so while it holds the handle every other process's open of the same path — including `symlink_metadata` — fails with `os error 32`. The 8.4a fix (`HANDOFF.md:1429`) removed only the unconditional `daemon.log` write; the same race is still live at `host.lock` (`main.rs:302-322`) and in the `daemon.log` create branch (`daemon.rs:117-130`), and it is the best mechanical explanation for `concurrent_mcp_leads_share_one_daemon` failing at `b33f4cd`. The fix is three characters in one primitive, not a call-site patch.
- **The isolation model is sound and fail-closed, but three boundaries are wider than their own documentation claims.** The Seatbelt worker profile exempts the *whole* vendor home (not just the symlinked credential) from the credential deny list (`claude.rs:23-45, 549-562`); loopback confinement is outbound-only, so `POLYCLAVE_DEV_PORTS` does not limit what a Worker may bind or who may connect to it (`claude.rs:596-601`); and `dsh` Workers are told by the prompt to use `POLYCLAVE_DEV_PORTS`/`PORT` that their environment never receives (`dsh.rs:203-208` vs `claude.rs:863`, `acp.rs:1309-1314`).
- **Supervision is careful and mostly bounded; the two unbounded waits I found are both in the failure path.** The Unix cancel path is bounded by the wrapper guard's 2 s `SIGKILL` (`unix.rs:490-512`), and the stdout drain is bounded at 2 s — but the failing-turn stderr drain is joined with no deadline (`runner.rs:767-775` over the pipe created at `unix.rs:423-445`), and the turn-scope marker is never persisted, so a daemon crash cannot sweep `setsid`-escaped descendants (`recovery.rs:44-49`).
- **Two capability fields and two spawn helpers are pure test scaffolding in production crates** (`McpInjection`/`mcp_injection`/`hub_provider_kind`, `ManagedChild::spawn_scoped`/`spawn_in_parent_group_scoped`), plus `desktop_idle_secs`, which has been dead since the CUA removal and was already flagged in an earlier review.
- **No P0.** Nothing in this slice weakens R1/R3, the Git red lines, credential stripping, the five auth surfaces, the untrusted-data boundary, or `0600`/`0700` file modes. The Worker MCP server's auth, Origin rejection, per-tool scope gating and token-leak guards all hold.

## Finding Index

| ID | Severity | Evidence | Status | Location | One-line Summary |
|---|---|---|---|---|---|
| F1 | P1 | needs-host-verification | known (root cause unverified) | `polyclave-os/src/windows.rs:1243-1259` | `write_private_file` uses `dwShareMode = 0`; concurrent opens of the same path fail with `os error 32` at `host.lock` and `daemon.log` |
| F2 | P2 | needs-host-verification | novel | `polyclave-os/src/windows.rs:1261-1270`, `adapters/src/lib.rs:755-815` | Windows isolated-home sync is not idempotent (delete + recopy every call) and junctions/plain files are never re-synced or pruned |
| F3 | P2 | static-inference | novel | `adapters/src/mcp.rs:807` vs `:222` | 64 KiB request cap makes the documented 128 KiB `submit_result` report unreachable |
| F4 | P2 | static-inference | novel | `adapters/src/dsh.rs:203-208` | dsh Workers never get `POLYCLAVE_DEV_PORTS`/`PORT` although the prompt and the Seatbelt profile assume them |
| F5 | P2 | static-inference | novel | `adapters/src/claude.rs:596-601` | `network-bind`/`network-inbound` are allowed on every loopback port, so the dev-port window confines only outbound |
| F6 | P2 | static-inference | novel | `adapters/src/claude.rs:23-45, 549-562` | The vendor-credential exemption is the whole vendor home + `~/.claude.json`, far wider than the symlinked credential files |
| F7 | P2 | static-inference | novel | `polyclave-os/src/lib.rs:299-349`, `core/src/recovery.rs:44-49` | The turn-scope marker is not persisted, so crash recovery cannot sweep escaped descendants |
| F8 | P2 | static-inference | novel | `polyclave-os/src/unix.rs:423-445`, `core/src/runner.rs:767-775` | Failing-turn stderr drain is joined without a deadline while stdout is bounded at 2 s |
| F9 | P2 | static-inference | novel | `adapters/src/lib.rs:995-1035` | Dev-port slots are hashed with no collision detection (~3% at 5 runs, ~33% at 16) |
| F10 | Cut | static-inference | novel | `adapters/src/lib.rs:33-46, 51-90` | `McpInjection`, `mcp_injection` and `hub_provider_kind` have no production consumer |
| F11 | Cut | static-inference | novel | `polyclave-os/src/lib.rs:133-153` | `ManagedChild::spawn_scoped` / `spawn_in_parent_group_scoped` are used only by inline tests |
| F12 | Cut | static-inference | known | `polyclave-os/src/unix.rs:1261-1289`, `windows.rs:1272-1296` | `desktop_idle_secs` has had no production caller since the CUA removal |
| F13 | Cut | static-inference | novel | `adapters/src/{acp,dsh,codex,mcp}.rs`, `polyclave-os/src/lib.rs:18-21,109,351` | Test-only public wrappers and over-wide visibility |
| F14 | P2 | static-inference | novel | `adapters/src/lib.rs:707-712` | `copy_file_missing` uses `std::fs::copy`, so migrated session files inherit the source mode instead of `0600` |
| F15 | P2 | static-inference | novel | `adapters/src/lib.rs:231-235, 868-871` | `CLAUDE_SECURESTORAGE_CONFIG_DIR` is pushed as an empty value when unset and as the real user dir when set |
| F16 | P2 | static-inference | novel | `adapters/src/lib.rs:275-277, 554-640` | The one-shot reviewer still calls `prepare_hub_home` with no thread ids, giving three different migration behaviours |
| F17 | P2 | static-inference | novel | `adapters/src/mcp.rs:387-409, 578-584` | `safe_text` on host→Worker payloads turns a token-bearing answer into `Invalid arguments` instead of redacting |
| F18 | P2 | static-inference | novel | `polyclave-os/src/unix.rs:514-566, 568-653` | `group_members` fails open (empty list) on macOS enumeration failure and parks forever on a Linux `ps` failure |

## Prioritized Action List

- **Must fix before Batch 9 (P0/P1)**: F1 — change `write_private_file`'s `dwShareMode` from `0` to `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`; keep `CREATE_NEW` and the current-user DACL. This removes the whole class at every call site instead of patching one of them.
- **Fold into Batch 9 design**: F7 (persist the turn-scope marker so recovery can sweep), F2 (Windows isolated-home idempotence), F9 (dev-port allocation), F16 (single hub-home migration policy).
- **Cut / Simplify**: F10, F11, F12, F13 (≈150 production LOC plus their tests), and the `codex_worker` temp-dir duplication noted in F13.
- **Defer**: F3, F4, F5, F6, F8, F14, F15, F17, F18 — each is a bounded correctness or hardening gap with no autonomy break; F5/F6 should be re-checked whenever the Seatbelt profile is next touched, because both are one-line widenings that are easy to reintroduce.

## Callers

- **Coverage Declaration**: Full read `crates/polyclave-os/src/{lib.rs,path.rs,unix.rs,windows.rs,bin/os-fixture.rs}` (production regions only), `crates/polyclave-adapters/src/{lib.rs,mcp.rs,acp.rs,claude.rs,dsh.rs,codex.rs,agy.rs}` (production regions only), `tests/fixtures/fake_agent.rs` | Grep-only `crates/polyclave-os/tests/{supervision.rs,command_tree_windows.rs}` (test names only), `crates/polyclave-adapters/tests/{mcp.rs,worker.rs,acp_bridge.rs}` (targeted patterns only), every inline `#[cfg(test)]` module in the read files | Not touched `crates/polyclave-os/src/{unix.rs:1291-2016,windows.rs:1298-1620}` bodies beyond their signatures, all other crates except the targeted cross-file lookups listed below.
- **Targeted cross-file lookups (only to verify a Slice 5b finding)**: `bins/polyclaved/src/main.rs:300-330` (`lock_host`), `bins/polyclaved/src/daemon.rs:90-130` (`start_on_demand`), `bins/polyclaved/src/service.rs:50-95`, `bins/polyclaved/src/setup.rs:165-195`, `bins/polyclaved/src/hub_api.rs:350-375, 3640-3680`, `crates/polyclave-core/src/{recovery.rs:1-80,runner.rs:460-500,600-800,1125-1175,stage.rs}`, `crates/polyclave-hub/src/{cli_provider.rs:820-900,pr_gate.rs:1700-1760}`.
- **Inspected Entry Points / Auth Surfaces / Module Boundaries**:
  - Process supervision boundary: `spawn_supervised` → `Supervised::{go,try_wait,wait,cancel,kill_and_wait}` → `supervisor_exec_entry` → `guard_parent`/`finish_parent_guard`; `ManagedChild` (ACP bridge, hub CLI); `CommandTree`/`cancellable_output` (staging broker).
  - Worker auth surface: the per-turn MCP server (`Mcp::router`/`handle`/`dispatch`/`call`) — bearer token, Origin rejection, body cap, `can_stage`/`review_only` tool gating, token-leak guards, and the `active()` predicate that binds a token to a running, authorized, non-revoked turn of the current attempt.
  - Sandbox/credential boundary: `MacosSeatbeltIsolation::{detect,build_profile,build_host_check_profile,profile_for_vendor,render_seatbelt_profile,wrap}`, `base_environment`, `prepare_isolated_home*`/`prepare_hub_home*`, `claude_auth_environment`, `apply_temp_dir_env`/`apply_dev_ports_env`.
  - Vendor adapter boundary: `codex_worker`/`claude_worker`/`agy_acp_worker`/`dsh_worker` and the `parse_*` line decoders consumed by `runner.rs` and `cli_provider.rs`.

## Safety constraints

- **Non-Cuttable Invariants Audit**:
  1. *R1/R3 and Attempt isolation* — not touched by this slice; `mcp.rs` re-checks `active()` after every host call and again inside the write transaction (`mcp.rs:181, 257, 268, 296, 354, 377`), so a superseded or revoked turn cannot settle a result. No finding proposes weakening this.
  2. *Git red lines* — no force-push or history-rewrite path exists in this slice; `write_private_file`'s `CREATE_NEW` semantics are preserved in the F1 fix.
  3. *Sandbox fail-closed and credential isolation* — **holds**. `default_worker_isolation` returns `None` off macOS (`claude.rs:748-758`) and Claude/Agy/dsh workers then return `Error::IsolationUnavailable` (`claude.rs:838`, `agy.rs:23`, `dsh.rs:171`); the PR-gate host check fails closed with `NO_SANDBOX_REASON` (`pr_gate.rs:1723-1725`). F5 and F6 propose *tightening*, never loosening, and F6 explicitly keeps agy's directory exemption because its login lives in the user's login keychain.
  4. *Five auth surfaces* — the Worker MCP surface is the one in this slice and it is sound: token bound to `(turn, host_instance_id, status='running', phase='authorized', mcp_revoked=0, current attempt)` (`mcp.rs:520-546`); any `Origin` header is rejected with 403 (`mcp.rs:795-797`); the listener is `127.0.0.1:0` (`mcp.rs:79`); `tools/call` rejects any name not in this turn's own tool list (`mcp.rs:133-138`); `can_stage` is false for review-only Runs (`mcp.rs:531-538`).
  5. *Untrusted data and prompt injection* — the ACP permission policy fails closed on every ambiguous payload (`acp.rs:263-422`), never selects "allow always" (`acp.rs:433-437`), and contains `edit`/`delete`/`move` to the worktree (`acp.rs:567-617`); the bridge redacts the turn token from every emitted line and from stream boundaries (`acp.rs:724-794, 1251-1255`).
  6. *Private file modes and privacy scan* — `create_private_dir` is `0700` and `write_private_file` is `0600` on Unix and a current-user-only DACL on Windows (`unix.rs:447-464`, `windows.rs:1184-1259`). F14 is the only place where a file is created outside that primitive, and it is contained by a `0700` parent.
- **Verification of Plan's "To-Verify" Claims**:
  - *Windows `write_private_file` → `os error 32` at `cli_daemon_lifecycle.rs:151` / `daemon.rs:114`* — **partial, mechanism confirmed**: the primitive denies all sharing (`windows.rs:1249`), and both `host.lock` and `daemon.log` still race on it (F1). `daemon.rs:114` is only the error-formatting closure; the failing call is the `symlink_metadata()?` inside the `lock_host` guard or `write_private_file` itself. Which one fires first is `needs-host-verification`.
  - *`POLYCLAVE_TURN_SCOPE` and `released_worker_cancels_without_correction_and_removes_only_turn_files` 0% CPU hang* — **partial**: the cancel path I traced is bounded (control-pipe EOF → guard thread `SIGTERM` → 2 s → `SIGKILL` to the wrapper's own group, `unix.rs:490-512`; on Windows `Process::cancel` terminates the job, `windows.rs:629-636`). The residual unbounded waits are the failing-turn stderr join (F8) and the Linux `ps`-failure park (F18), neither of which is on the cancel path of that test.
  - *`crates/polyclave-core/tests/worker.rs:838` (Windows 10060)* — **partial**: the anchor is a `connect_loopback` retry helper that already covers `TimedOut` (10060), `ConnectionRefused`, `ConnectionReset` and `Interrupted` with a 10 s budget. It is a verbatim duplicate of `tests/fixtures/fake_agent.rs:194-223`, so the mitigation lives in two places and can drift (folded into F13).
  - *`command_tree_windows`* — **not verified**: `crates/polyclave-os/tests/command_tree_windows.rs` exists with 6 tests covering broker cancellation, drain-before-return, pipe-holding descendants and batch-launch quoting; I read only the test names.
  - *macOS `sandbox-exec` deprecation SPOF* — **confirmed as a deliberate fail-closed SPOF**: `detect` requires `/usr/bin/sandbox-exec` (`claude.rs:129-133`); if Apple removes it, Claude/Agy/dsh Workers and the PR-gate host check all refuse to start rather than run unsandboxed. Codex is unaffected (its own sandbox). This is the correct trade-off, but it is a single point that turns a platform change into a total Worker outage.

## Frequency claims

- **Complexity Budget (LOC = total / production, at `b33f4cd`)**:

| Module | LOC | pub fn | Error variants | Switches | Tests | Real-device verified |
|---|---|---|---|---|---|---|
| `polyclave-os/src/lib.rs` | 800 / 574 | 30 | 0 (`io::Error` only) | `POLYCLAVE_TURN_SCOPE`, 60 s credential TTL, 16 MiB prompt cap | 9 inline | macOS yes; Windows not in this audit |
| `polyclave-os/src/path.rs` | 76 / 52 | 4 | 0 | `POLYCLAVE_EXTRA_PATH` | 1 inline | macOS yes |
| `polyclave-os/src/unix.rs` | 2016 / 1290 | 30 | 0 | `POLYCLAVE_TURN_SCOPE`, `POLYCLAVE_TEST_*` (tests) | 18 inline + 6 standalone | macOS yes; Linux is not a target |
| `polyclave-os/src/windows.rs` | 1620 / 1297 | 30 | 0 | none | 10 inline + 6 standalone | **no** (static read only) |
| `polyclave-os/src/bin/os-fixture.rs` | 97 / 97 | 0 | 0 | none | fixture | n/a |
| `adapters/src/lib.rs` | 1048 / 1048 | 23 | 3 (`Invalid`, `IsolationUnavailable`, `Io`) | `POLYCLAVE_NO_KEYCHAIN`, keychain-disable global (test-only), 4 vendor home vars, 8 proxy vars, dev-port constants | 0 inline (48 in `tests/worker.rs`) | macOS yes |
| `adapters/src/mcp.rs` | 1176 / 827 | 5 | 4 (`CallError`) | 64 KiB body cap, 128 KiB report cap, per-tool text caps | 5 inline + 11 standalone | yes (every Run) |
| `adapters/src/acp.rs` | 1582 / 1582 | 17 | 3 (`BridgeError`) + 3 (`RpcCode`) | `POLYCLAVE_MCP_TOKEN`, `POLYCLAVE_DEV_PORTS`, 3 permission policies, `--strict-resume`, 25 ms poll | 0 inline + 24 standalone | agy 1.5.26 shapes captured in code comments |
| `adapters/src/claude.rs` | 927 / 927 | 13 | 0 (uses `crate::Error`) | `allow_network` (hardcoded true), `allow_home_by_default`, `pty`, proxy URLs, dsh loopback ports | 0 inline (in `tests/worker.rs`) | macOS yes |
| `adapters/src/dsh.rs` | 322 / 322 | 13 | 0 | `DSH_HOME` | 0 inline | dsh headless profile |
| `adapters/src/codex.rs` | 168 / 147 | 4 | 0 | `CODEX_SERVICE_TIERS` (1 value) | 1 inline | codex exec |
| `adapters/src/agy.rs` | 182 / 182 | 2 | 0 | none | 0 inline | agy acp |
| `tests/fixtures/fake_agent.rs` | 241 / 241 | 0 | 0 | none | fixture | n/a |

- **Trigger & Intervention Evidence**:
  - The Windows `os error 32` class has fired at least twice in recorded history: once at 8.4a (`HANDOFF.md:1429`, fixed at the `daemon.log` call site only) and again at `b33f4cd` on the identical code tree (fact pack §1). The primitive itself was never changed, which is why the second occurrence was possible.
  - `desktop_idle_secs` has been dead across at least two recorded cleanups (`docs/handoff/phase1-batch7-2026-11-25_12-02.md:1917`, `docs/superpowers/reviews/2026-11-30-p0-batch2/task5-claude-sonnet-5-5.md:17`) and is still exported.
  - The 25 ms `recv_timeout` poll in `Session::call_with` (`acp.rs:1123-1153`) wakes ~40×/s for the whole duration of an agy turn; it is cheap but it is the only busy-poll in the supervision path.

## Findings

### F1 [P1] [needs-host-verification] [known] `write_private_file` denies all file sharing on Windows, so every concurrent open of the same path fails with `os error 32`

- **Location**: `crates/polyclave-os/src/windows.rs:1243-1259` (`write_private_file`); live call sites `bins/polyclaved/src/main.rs:302-322` (`lock_host`), `bins/polyclaved/src/daemon.rs:117-130` (`start_on_demand`), `bins/polyclaved/src/service.rs:62,83`, `bins/polyclaved/src/setup.rs:179`, `crates/polyclave-adapters/src/{dsh.rs:202,claude.rs:875,lib.rs:448}`, `crates/polyclave-os/src/windows.rs:1269`.
- **Problem / Drift / Redundancy**: `CreateFileW` is called with `dwShareMode = 0` (`windows.rs:1249`), so for the whole `write_all` + `sync_all` window the path is exclusively locked. Any other process that opens the same path in that window fails with `ERROR_SHARING_VIOLATION` (32) — and on Windows a sharing violation is reported for `symlink_metadata` too, not just for writers. Both racing call sites therefore still fail closed:
  - `lock_host`: process A creates `host.lock`; process B's `write_private_file` returns 32, B's guard `(e.kind() == AlreadyExists || lock.symlink_metadata().is_ok()) && lock.symlink_metadata()?` evaluates `symlink_metadata()` while A still holds the exclusive handle, so the guard is false and the `?` inside it propagates 32 out of `lock_host`; even if it did not, the following `OpenOptions::open(lock)?` would fail the same way.
  - `start_on_demand`: the `daemon.log` branch added in 8.4a still has the create race — `Err(err) if err.kind() == AlreadyExists || log_path.symlink_metadata().is_ok() => {}` is false exactly when the other process holds the exclusive handle, so `Err(err) => return Err(error(err))` surfaces `daemon startup: … (os error 32)` — the exact string the fact pack reports at `daemon.rs:114`.
  - `HANDOFF.md:1429` records the same class being fixed at one call site in 8.4a; the primitive was left unchanged, so the class survived.
- **Action & Blast Radius**: pass `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` instead of `0` in `windows.rs:1249` and keep `CREATE_NEW` plus the `only_current_user()` DACL. Confidentiality is unaffected — the DACL decides *who* may open the file, the share mode only decides *concurrent* opens — and a second `write_private_file` on the same path still fails with `ERROR_FILE_EXISTS`, which every caller already handles. ≈3 LOC, no signature change, no test change. This also removes the hard-failure half of F2.
- **Host Verification Command**: on Windows, `cargo test --locked -p polyclaved --test cli_daemon_lifecycle concurrent_mcp_leads_share_one_daemon -- --test-threads=1` repeated 200× in a loop, plus a 200-iteration `cargo test --locked -p polyclave-os` on a scratch state dir.

### F2 [P2] [needs-host-verification] [novel] Windows isolated-home sync is not idempotent and never refreshes or prunes junctions and copied files

- **Location**: `crates/polyclave-os/src/windows.rs:1261-1270` (`prepare_isolated_link`), `crates/polyclave-adapters/src/lib.rs:755-796` (`sync_isolated_skills_dir`), `:798-815` (`sync_isolated_entry`).
- **Problem / Drift / Redundancy**: on Unix `prepare_isolated_link` is a symlink and `sync_isolated_entry` short-circuits when the existing link already points at the target (`lib.rs:803-805`), so repeated calls are free and race-free. On Windows the same function *copies* files into `write_private_file` and creates *junctions* for directories. Neither a junction nor a copied file satisfies `meta.file_type().is_symlink()`, so:
  - `sync_isolated_entry` deletes and re-copies every credential on every `prepare_isolated_home` call, with no "unchanged" fast path;
  - `sync_isolated_skills_dir`'s prune loop (`lib.rs:767-778`) never sees a junction, so a deleted source skill leaves a dangling junction in the isolated home forever;
  - its refresh loop (`lib.rs:787-792`) treats an existing junction or copied file as a "real host-managed skill" and `continue`s, so a changed source skill *file* is never re-copied on Windows.
  - Two concurrent same-vendor Runs make the first bullet a hard failure: A's `write_private_file` holds the destination exclusively while B's `remove_file`/`CreateFileW` runs (F1), so B's `prepare_isolated_home` returns `Error::Io` and the Run fails with "worker configuration unavailable".
- **Action & Blast Radius**: give the Windows branch an explicit "already synced" test (compare size + mtime, or a sidecar stamp) before deleting, and treat reparse points as links (`FILE_ATTRIBUTE_REPARSE_POINT` / `read_link` success) rather than `is_symlink()`. ≈25–40 LOC in `windows.rs` + `lib.rs`, no caller change; it also makes Windows behave like the Unix fast path.
- **Host Verification Command**: on Windows, two concurrent `prepare_isolated_home_from` calls on one vendor in a loop of 200, asserting both succeed and that the destination file is never absent.

### F3 [P2] [static-inference] [novel] The 64 KiB request cap makes the documented 128 KiB `submit_result` report unreachable

- **Location**: `crates/polyclave-adapters/src/mcp.rs:807` (`to_bytes(req.into_body(), 65536)`) vs `mcp.rs:222` (`safe_text(raw.to_owned(), token, 128 * 1024)`).
- **Problem / Drift / Redundancy**: the report validator accepts up to 131,072 bytes, but the transport rejects any body over 65,536 bytes with a bare `413 PAYLOAD_TOO_LARGE` — no JSON-RPC error, so the Worker sees a transport failure rather than "your report is too long". The effective report ceiling is therefore ~64 KiB minus the JSON-RPC envelope, and the 128 KiB branch is dead. The audit plan itself budgets 128 KiB per report (`docs/superpowers/plans/2026-12-09-batch8-9-full-audit.md:60`), so this is a capability the host believes it has and does not.
- **Action & Blast Radius**: raise the body cap to `160 * 1024` (envelope + report) or lower the report cap to `60 * 1024` and document it in the tool description; add one test that submits a 100 KiB report. ≈6 LOC. No security impact: the cap exists to bound memory, and `spawn_blocking` already isolates the parse.

### F4 [P2] [static-inference] [novel] dsh Workers are told to use dev-port variables their environment never receives

- **Location**: `crates/polyclave-adapters/src/dsh.rs:203-208` (no `apply_dev_ports_env`), contrast `claude.rs:863` and `acp.rs:1309-1314`; prompt text at `crates/polyclave-core/src/runner.rs:1148-1152`.
- **Problem / Drift / Redundancy**: `worker_instructions` appends "Dev server ports: `POLYCLAVE_DEV_PORTS=<start>-<end>`, `PORT=<start>`" for *every* vendor, and `verified_worker_command_for` opens exactly that 20-port loopback window in the dsh Seatbelt profile (`claude.rs:739-741`). `dsh_worker_from` never calls `crate::apply_dev_ports_env`, so a dsh Worker reads a variable that does not exist, picks its own port, binds it (bind is unrestricted, F5) and then cannot connect to its own dev server, because outbound loopback is limited to the MCP port, the reserved window and the user's dsh patch ports.
- **Action & Blast Radius**: one line — `crate::apply_dev_ports_env(&paths[0], &mut env);` after `apply_temp_dir_env` in `dsh_worker_from`. ≈1 LOC plus a test assertion mirroring `tests/worker.rs:2652`.

### F5 [P2] [static-inference] [novel] Loopback confinement is outbound-only; a Worker may bind and serve on any loopback port

- **Location**: `crates/polyclave-adapters/src/claude.rs:596-601` (`network_bind_and_inbound`), contrast the per-port outbound rules at `claude.rs:393-412, 602-619`.
- **Problem / Drift / Redundancy**: the profile emits `(allow network-bind (local ip "localhost:*"))` and `(allow network-inbound (local ip "localhost:*"))` unconditionally whenever `allow_network` is true, while outbound loopback is enumerated port by port. The reserved window therefore constrains only what the Worker may *dial*; it can listen on any loopback port and accept connections from any local process, including the user's browser and the host daemon. Combined with F9 (two Runs can share a window), one Worker can also reach another Worker's listener. For a sandbox whose stated purpose is to contain a prompt-injectable agent, "any local client may connect to a service the agent started" is a wider surface than the design intends.
- **Action & Blast Radius**: emit per-port `(allow network-bind (local ip "localhost:<port>"))` / `(allow network-inbound (local ip "localhost:<port>"))` for the dev window (and keep the MCP port outbound-only). ≈15 LOC in `render_seatbelt_profile`, plus one profile assertion in `tests/worker.rs`. Risk: a Worker that deliberately binds a port outside the window will start failing — which is the point, but it is a behaviour change for any live Run that relies on it.
- **Host Verification Command**: run a sandboxed Worker that binds `127.0.0.1:41999` and confirm it is denied after the change.

### F6 [P2] [static-inference] [novel] The vendor-credential exemption covers the whole vendor home, not the symlinked credential files

- **Location**: `crates/polyclave-adapters/src/claude.rs:23-45` (`VENDOR_CREDENTIAL_PATHS`), `:549-562` (`exempt_vendor_credentials`), `:427` (every worker profile passes `Some(vendor)`).
- **Problem / Drift / Redundancy**: the isolated home links credentials *into* the user's real vendor home (`lib.rs:384-395`), so the Seatbelt profile must let the sandboxed CLI read the link target — that part is correct and necessary. But the exemption is expressed as `(subpath "~/.claude")` plus `(literal "~/.claude.json")`, i.e. the whole directory. A Claude Worker can therefore read the user's real `~/.claude/projects/**` session transcripts (other projects' code and conversations), `~/.claude/settings.json`, and `~/.claude.json`, which holds the user's global MCP server configuration and frequently its tokens. The same applies to `~/.dsh` for dsh Workers. agy is the one vendor that genuinely needs a directory grant (its login lives in the user's login keychain, `claude.rs:36-38`).
- **Action & Blast Radius**: for Claude and dsh, replace the directory exemption with `literal` rules for exactly the entries `prepare_home_under_with_migration` links (`lib.rs:357-366`), keeping agy's directory grant and documenting why. ≈20 LOC plus a profile assertion. Blast radius: a Claude/dsh Worker that currently reads a non-credential file from the real vendor home would break — the isolated home is supposed to be the only config it sees, so this is a tightening toward the documented design, not a new restriction.
- **Host Verification Command**: run a Claude Worker that reads `~/.claude/projects` and `~/.claude.json` and confirm both are denied while `<isolated>/.credentials.json` still resolves.

### F7 [P2] [static-inference] [novel] The turn-scope marker is never persisted, so a daemon crash cannot sweep escaped descendants

- **Location**: `crates/polyclave-os/src/lib.rs:299-349` (`spawn_supervised`), `unix.rs:254-281` (`cleanup_scope`/`reap_on_drop`), `crates/polyclave-core/src/recovery.rs:44-49`.
- **Problem / Drift / Redundancy**: `POLYCLAVE_TURN_SCOPE` is generated per turn (`runner.rs:621-622`) and lives only in `Process::scope` in memory. The sweep that catches `setsid`-escaped descendants (`unix.rs:1124-1159`) therefore runs only while the owning handle exists. After a daemon crash, `recover()` calls `exclude_old_supervisor`, which signals the old supervisor's *process group* (`unix.rs:1254-1259`) and returns as soon as the supervisor's identity no longer matches — a set that includes "zombie" and "pid reused". A descendant that left the group and kept the marker survives until reboot. Its MCP token is already revoked in the database, so it cannot reach the host, but it can keep writing into the worktree and staging and keep holding a dev port.
- **Action & Blast Radius**: persist the marker on the turn row (next to `os_proc_id`/`proc_started_at`) and have `recover()` call `polyclave_os::unix::kill_scope(marker)` for same-boot stale turns before settling them. ≈15 LOC across `runs.rs`/`recovery.rs` plus a schema column; no change to the live path.
- **Host Verification Command**: start a Run whose worker `setsid`s a sleep, kill the daemon, restart, and assert the sleep is gone.

### F8 [P2] [static-inference] [novel] The failing-turn stderr drain is joined with no deadline while stdout is bounded

- **Location**: pipe topology `crates/polyclave-os/src/unix.rs:423-445` (`spawn` pipes stdout *and* stderr), consumer `crates/polyclave-core/src/runner.rs:721-739` (drain thread) and `:767-775` (unbounded `join`).
- **Problem / Drift / Redundancy**: the stdout path is deliberately bounded — a 2 s deadline, then stop receiving, and the reader thread is joined only on a clean disconnect (`runner.rs:755-766`). The stderr path has no such bound: on a non-zero exit the host calls `stderr_thread.and_then(|handle| handle.join().ok())` and blocks until every writer of the wrapper's stderr pipe has closed. Normally `Process::cleanup_scope()`'s `kill_scope` sweep closes it, but a descendant that both escaped the process group *and* scrubbed its environment (so it does not carry the marker) is invisible to both the group kill and the sweep, keeps the pipe open, and parks the Run at 0% CPU. This is the only unbounded wait I found in the supervision contract.
- **Action & Blast Radius**: return the stderr tail through a channel and `recv_timeout` it with the same 2 s budget as stdout, or drop the handle. ≈15 LOC in `runner.rs`; no polyclave-os change.
- **Host Verification Command**: a fixture worker that spawns `setsid env -i sleep 600` with stderr inherited, exits non-zero, and assert the Run settles within 5 s.

### F9 [P2] [static-inference] [novel] Dev-port slots are hashed with no collision detection

- **Location**: `crates/polyclave-adapters/src/lib.rs:995-1035` (`dev_port_range_for_worktree`).
- **Problem / Drift / Redundancy**: `slot = FNV1a(run_id) % 300`, `start = 42000 + slot * 20`. Two Runs collide with probability ≈ `1 - exp(-n(n-1)/600)`: ≈3.3% at the audit's `max_concurrent_runs = 5` and ≈33% at the documented maximum of 16. On a collision both Workers receive the same `PORT`, so one dev server fails to bind and a browser test can attach to the *other* Run's server. Nothing detects or reports the collision.
- **Action & Blast Radius**: keep the hash as the *preference* but allocate from a free list keyed by run id for the lifetime of the Run (or probe-bind the first port before handing the window out) and log a warning on collision. ≈40 LOC in `lib.rs` plus a runner-side release. Low blast radius: the window is advisory for the Worker and only widens or shifts the profile's loopback rules.

### F10 [Cut] [static-inference] [novel] `McpInjection`, `mcp_injection` and `hub_provider_kind` have no production consumer

- **Location**: `crates/polyclave-adapters/src/lib.rs:33-38` (`McpInjection`), `:44` (`hub_provider_kind`), `:46` (`mcp_injection`), initializers `:53-88`.
- **Problem / Drift / Redundancy**: a repo-wide search finds `mcp_injection` only in the enum/struct/initializers and in `tests/worker.rs:1521-1534`, and `hub_provider_kind` only in the struct and in two tests (`tests/worker.rs:1532`, `bins/polyclaved/src/hub_api.rs:5099`). The real `*_cli` profile kinds are hardcoded at `hub_api.rs:1677-1692` and `:3650-3659`, so the field duplicates literals that are already the source of truth. `uses_host_staging` is likewise `true` for all four vendors (`lib.rs:57,66,76,85`), so `mcp.rs:531-538` and `runs.rs:1564-1566` reduce to the mode check.
- **Action & Blast Radius**: delete `McpInjection`, `mcp_injection` and `hub_provider_kind` (≈30 production LOC + ≈20 test LOC), and either drop `uses_host_staging` or keep it as the single source for the `*_cli` kind mapping by using it in `hub_api.rs`. Reachability: none — nothing in `src/` reads them. Blast radius: two test files and the `hub_api.rs` kind match arms if the field is reused.

### F11 [Cut] [static-inference] [novel] `ManagedChild::spawn_scoped` and `spawn_in_parent_group_scoped` exist only for inline tests

- **Location**: `crates/polyclave-os/src/lib.rs:133-153`.
- **Problem / Drift / Redundancy**: both are `pub` on the crate's public `ManagedChild` type, but their only callers are `unix.rs:1520` and `:1527` inside `#[cfg(test)]`. Production sets the marker directly in `runner.rs:621-622` and `cli_provider.rs:534-535`, and the ACP bridge inherits it (`acp.rs:1315-1318`). The helpers also duplicate the `spawn`/`spawn_in_parent_group` pair, which is how a fourth and fifth variant would appear.
- **Action & Blast Radius**: delete both (≈20 LOC) and have the two tests call `spawn`/`spawn_in_parent_group` with `.env(TURN_SCOPE_ENV, marker)`. Reachability: test-only. Blast radius: two inline tests, no production caller.

### F12 [Cut] [static-inference] [known] `desktop_idle_secs` has had no production caller since the CUA removal

- **Location**: `crates/polyclave-os/src/unix.rs:1261-1289`, `windows.rs:1272-1296`, re-export `lib.rs:31`, inline test `unix.rs:1291-1301`.
- **Problem / Drift / Redundancy**: a repo-wide search finds the symbol only at its definitions, its re-export and its own test. Two earlier records already noted it (`docs/handoff/phase1-batch7-2026-11-25_12-02.md:1917`, `docs/superpowers/reviews/2026-11-30-p0-batch2/task5-claude-sonnet-5-5.md:17`); it survives because `pub` suppresses the dead-code warning. The macOS implementation also spawns `/usr/sbin/ioreg` on every call, which is exactly the kind of side-effecting helper that should not linger unreferenced.
- **Action & Blast Radius**: delete ≈60 LOC across three files plus the inline test. Reachability: none. Blast radius: none (no caller in any crate, app or bin).

### F13 [Cut] [static-inference] [novel] Test-only public wrappers and over-wide visibility

- **Location**: `crates/polyclave-adapters/src/acp.rs:620-628` (`permission_answer`, `permission_answer_with_policy`), `dsh.rs:114-127` (`dsh_args`, `dsh_args_with_patch`), `codex.rs:12-19` (`codex_args`), `mcp.rs:703-705` (`worker_tool_definitions`), `crates/polyclave-os/src/lib.rs:18-21` (`pub mod unix { pub use kill_scope }`), `:109` (`normalized_exe_name`), `:351` (`kill_process_tree`); duplicated helper `tests/fixtures/fake_agent.rs:194-223` vs `crates/polyclave-core/tests/worker.rs:837-866`; duplicated temp-dir logic `codex.rs:93-105` vs `lib.rs:963-993`.
- **Problem / Drift / Redundancy**: every one of these is reachable only from a test file. The two `permission_answer*` wrappers are one-line delegations to `permission_answer_for_worktree` with `None`; `dsh_args`/`dsh_args_with_patch` delegate to `dsh_args_with_patches`; `codex_args` delegates to `codex_args_with_effort`; `worker_tool_definitions` delegates to `definitions`. `normalized_exe_name` and `kill_process_tree` are used only inside `polyclave-os` and could be `pub(crate)`. The `connect_loopback` retry helper is a verbatim copy in two fixtures, so a future fix to the Windows 10060 handling has to be made twice. `codex_worker` re-implements `prepare_staging_tmp_dir` + `apply_temp_dir_env` inline.
- **Action & Blast Radius**: ≈45 production LOC of wrappers plus ≈30 test LOC; `codex_worker` can call the shared helpers (≈12 LOC). Reachability: test-only. Blast radius: the corresponding test files must switch to the underlying function, which is a mechanical rename.

### F14 [P2] [static-inference] [novel] Migrated hub session files inherit the source mode instead of `0600`

- **Location**: `crates/polyclave-adapters/src/lib.rs:707-712` (`copy_file_missing`).
- **Problem / Drift / Redundancy**: every other file this crate creates goes through `write_private_file` (`0600` on Unix, current-user DACL on Windows), but the one-shot hub migration uses `std::fs::copy`, which reproduces the source's permission bits. Vendor CLIs write session files with the default umask, so migrated `hub-homes/<vendor>/**` files are typically `0644`. Today that is contained: every parent is created by `private_dir`/`ensure_private_dir_tree` at `0700`, so no other user can traverse to them, and the project's threat model explicitly excludes same-machine users. It is still the one place where invariant 6 is satisfied by a directory mode rather than by the file primitive.
- **Action & Blast Radius**: replace `std::fs::copy` with a read + `write_private_file` (≈8 LOC, slower for large session files but they are small), or chmod the destination after the copy. No behaviour change for readers.

### F15 [P2] [static-inference] [novel] `CLAUDE_SECURESTORAGE_CONFIG_DIR` is pushed empty when unset and real when set

- **Location**: `crates/polyclave-adapters/src/lib.rs:231-235` (`claude_secure_storage_dir`), `:868-871` (`claude_worker`).
- **Problem / Drift / Redundancy**: the helper returns `std::env::var_os("CLAUDE_CONFIG_DIR").unwrap_or_default()`, and `claude_worker` pushes the result unconditionally. In the normal case (the daemon was not started from a Claude Code shell) the Worker receives `CLAUDE_SECURESTORAGE_CONFIG_DIR=` — a variable that is *set but empty*, whose meaning is entirely vendor-defined. In the other case it receives the user's real Claude config directory, which is consistent with the F6 exemption but widens it further.
- **Action & Blast Radius**: push the variable only when the value is non-empty (≈3 LOC). Reachability: every Claude Worker and Hub launch.

### F16 [P2] [static-inference] [novel] The one-shot reviewer path migrates hub state with no thread ids, giving three different behaviours

- **Location**: `crates/polyclave-adapters/src/lib.rs:275-277` (`prepare_hub_home` → `&[]`), `:554-595` (`migrate_dsh_hub_state`), `:622-640` (`migrate_thread_subdirs`), `:468-552` (`migrate_claude_hub_projects`); production caller `bins/polyclaved/src/hub_api.rs:366`.
- **Problem / Drift / Redundancy**: `prepare_hub_home` is still used by the one-shot reviewer/provider constructor, while the Hub session path uses `prepare_hub_home_for_threads` (`hub_api.rs:3668`). With empty ids: Codex and agy migrate nothing (`migrate_thread_subdirs` returns 0), dsh copies *every* session file but no session directory (`dsh_session_belongs_to_hub` falls through to `thread_ids.is_empty()`), and Claude migrates by cwd and ignores ids entirely. Because `.migrated-from-isolated` makes the migration one-shot, whichever path runs first decides the outcome for the other.
- **Action & Blast Radius**: pass the Hub's own thread ids on the reviewer path too (the store already exposes `hub_thread_ids_for_kind`), or make the empty-id case a no-op for every vendor. ≈10 LOC. Blast radius: one-shot reviewer sessions may lose or gain migrated history.

### F17 [P2] [static-inference] [novel] `safe_text` on host→Worker payloads fails the call instead of redacting

- **Location**: `crates/polyclave-adapters/src/mcp.rs:387-395` (`consult`), `:396-409` (`memory_brief`/`memory_search`), `:578-584` (`safe_text`).
- **Problem / Drift / Redundancy**: `safe_text` is a *rejection* guard ("this text must not carry the token"). Using it on data flowing **to** the Worker means a stored memory or an advisor answer that happens to contain the turn token turns into `Invalid arguments` — the Worker cannot tell a bad request from a redacted answer, and may retry forever. The direction matters: rejecting Worker→host text is right; host→Worker text should be redacted the way the ACP bridge already does (`acp.rs:724-794`).
- **Action & Blast Radius**: reuse the bridge's `redact_text` for `consult` and the memory tools (≈10 LOC, export one helper from `acp.rs` or move it to `lib.rs`). No security change — the token is still removed; only the failure mode changes.

### F18 [P2] [static-inference] [novel] `group_members` fails open on macOS and parks forever on a Linux `ps` failure

- **Location**: `crates/polyclave-os/src/unix.rs:514-566` (`finish_parent_guard`), `:568-606` (`group_members`), `:610-653` (`list_macos_processes`).
- **Problem / Drift / Redundancy**: the macOS branch of `group_members` returns `Ok(...)` unconditionally, and `list_macos_processes` returns an empty vector when `proc_listpids` fails. `finish_parent_guard` then reads "no members" as "the group is drained" and exits without killing anything, so a transient enumeration failure leaves live group members behind. The Linux branch has the opposite failure: when `ps` fails, the loop's `else if … >= deadline` arm sends `SIGKILL` to the group and then `park()`s forever, so the wrapper never exits and the host's `wait()` hangs. Linux is not a CI target, which is why this has not surfaced.
- **Action & Blast Radius**: distinguish "enumeration failed" from "empty" on macOS (treat failure as non-empty and fall through to the TERM/KILL path, ≈10 LOC) and bound the Linux park with a final `SIGKILL` + exit code instead of `park()` (≈5 LOC).

## Not Checked

- **Not executed**: this audit ran no build, no test and no sandbox launch. Every `static-inference` finding is read-only code reading; the two `needs-host-verification` findings (F1, F2) carry the commands that would confirm or refute them. No Windows host was available, so `windows.rs` (1,297 production lines) is the least-verified module in this slice.
- **Not read**: the bodies of the inline `#[cfg(test)]` modules (`unix.rs:1291-2016`, `windows.rs:1298-1620`, `lib.rs:575-800`, `mcp.rs:827-1176`, `codex.rs:147-168`, `path.rs:53-76`) and the standalone test files beyond targeted greps, per the slice's grep-only rule. The 24 `acp_bridge.rs` tests in particular are the only coverage of the ACP permission matcher, and I did not audit their fixtures.
- **Assumptions I could not verify**: that `FileType::is_symlink()` is false for Windows junctions (F2), that Claude Code ignores `~/.claude.json` when `CLAUDE_CONFIG_DIR` is set (F6), and that `security find-generic-password` never prompts when the item was created by the same user (the `read_macos_keychain` design, `lib.rs:515-530`).
- **Out of scope by §1.2**: no multi-tenant, RBAC, compliance-log, i18n or billing review; no model-capability evaluation.
- **Deliberately not reported**: the `docs/`-only SHA difference between `b33f4cd` and `ac80b89`, and the 24 KiB soft cap (removed for this run).

VERDICT: REQUEST CHANGES
