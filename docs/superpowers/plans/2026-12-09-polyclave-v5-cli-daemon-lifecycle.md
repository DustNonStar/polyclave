# Polyclave v5 — 8.4a CLI edition: daemon lifecycle (`lead/cli-daemon-lifecycle`)

**Goal:** give `polyclaved` a clean CLI lifecycle — `daemon.json` metadata, `status`/`stop` subcommands, on-demand detached loopback startup from `mcp-lead` (single-instance via `host.lock`), and opt-in macOS `launchd` service management (spec decision 46, Gap 2).

**Spec:** `PLAN-ISSUES.md` ("CLI edition: two editions on one daemon", spec decision 46). This is Job 1 of 3 for 8.4 (`8.4a cli-daemon-lifecycle` → `8.4b cli-onboarding-tools` → `8.4c cli-setup-and-package`), followed by STOP for the pre-Batch-9 full audit.

- **Base:** latest `main` (`430c06d`), on `lead/cli-daemon-lifecycle`. Tasks run in order (`L1 -> L2 -> L3`), each on top of the previous.
- **Dispatch:** each Task is one Worker Run (`codex` / `gpt-6.1-terra`; L1 `high`, L2 `high`, L3 `medium`); one `review_only` Run for the job (`claude` / `claude-sonnet-5-5`, `medium`). Paste the fixed block from `scripts/lead/README.md` ("A Run") into every Run. One Ticket for the whole job, **6 Runs** (3 Tasks, 1 review, 2 fixes).
- **Ticket paths:** `bins/polyclaved/src`, `bins/polyclaved/tests`, `crates/polyclave-os/src` (only if a cross-platform detached-spawn / PID-liveness helper is needed), `PLAN-ISSUES.md`.
- **Gates:** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; `bash scripts/privacy-scan.sh` prints `clean`; native macOS and Windows CI.

## Global constraints

- No new dependencies. No schema or proto changes.
- No test goes into `bins/polyclaved/src/hub_api/tests.rs` (size limit); new daemon lifecycle tests go in `bins/polyclaved/tests/cli_daemon_lifecycle.rs` (or a new module beside `lead_mcp_tests.rs`).
- Never print or log auth tokens; `<state>/daemon.json` and `<state>/daemon.log` use private permissions (`write_private_file` / `0600` on Unix).
- Never put secret-shaped literals in any added line.
- Every new test must fail on `main @ 430c06d` (explain how in the report).
- Loopback integration tests in `bins/polyclaved/tests/cli_daemon_lifecycle.rs` are host-only when the Worker sandbox blocks loopback binding (per `AGENTS.md` rule 10); run all sandbox-runnable unit tests, `fmt`, and `clippy` in the sandbox and list host-only tests in the report.

### Up-front test authorizations (AGENTS.md rule 4)

- `bins/polyclaved/src/lead_mcp_tests.rs`: any existing test that specifically asserts `"The local daemon is not running"` when no daemon is listening may set `POLYCLAVE_NO_AUTOSTART=1` (or pass `--no-autostart`) so it continues to exercise the daemon-down error path without spawning a real daemon. Name each edited test and reason in the commit body; do not remove or loosen any assertion.

---

### Task L1 (`high`): daemon metadata, `status`, and `stop`

Commit `feat(daemon): record daemon metadata and add status and stop subcommands`.

- Under `host.lock` (`bins/polyclaved/src/main.rs`), once the loopback listener binds, write private `<state>/daemon.json` (`{ pid, port, started_at }`, atomic replace) and remove it on clean shutdown alongside `local-auth.token`.
- Add `polyclaved status [--json]`: inspects `host.lock`, `<state>/daemon.json`, and loopback health (`/api/health` or existing health/readiness endpoint); exits `0` when running (printing status, pid, port, state_dir) and non-zero (`1`) when stopped or stale.
- Add `polyclaved stop`: checks that `host.lock` is actually held and `daemon.json` PID is alive before acting (never signals an unrelated PID if the lock is free or stale); triggers graceful shutdown (local-token-authenticated loopback shutdown route — rejecting paired-device tokens with `403` — and/or `SIGTERM` on Unix so both macOS and Windows run the clean shutdown path that removes `local-auth.token` and `daemon.json`), waits boundedly for exit and lock release, and cleans stale `daemon.json` if the lock is already free.
- **Real-path acceptance (`bins/polyclaved/tests/cli_daemon_lifecycle.rs`):**
  - Spawn the real `polyclaved` binary with a scratch `POLYCLAVE_STATE_DIR` and ephemeral `POLYCLAVE_PORT`: `polyclaved status --json` reports `running` with matching `pid` and `port`; `polyclaved stop` exits `0`, stops the daemon cleanly (removing `local-auth.token` and `daemon.json`), and a subsequent `polyclaved status` reports stopped.
  - Stale `daemon.json` with free `host.lock` causes `polyclaved status` to report stopped and `polyclaved stop` to refuse signaling any PID.
  - Fails on `main @ 430c06d` because `status` and `stop` subcommands do not exist.

### Task L2 (`high`): on-demand daemon startup from `mcp-lead`

Commit `feat(mcp-lead): start the local daemon on demand when not running`.

- In `bins/polyclaved/src/lead_http.rs` / `lead_mcp.rs`: when `mcp-lead` fails to connect to loopback (or `local-auth.token` is missing while `host.lock` is free) and autostart is enabled (default; opt out via `--no-autostart` or `POLYCLAVE_NO_AUTOSTART=1`), spawn `std::env::current_exe()` detached (new session/process group on Unix, `CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS` on Windows) with `POLYCLAVE_PORT` and `POLYCLAVE_STATE_DIR` set and stdout/stderr redirected to private `<state>/daemon.log` (never printing tokens).
- Wait boundedly (short poll with deadline, no giant fixed sleeps) for `local-auth.token` + loopback readiness, then retry the original request once.
- Concurrent `mcp-lead` calls when the daemon is down must converge on the single daemon enforced by `host.lock` (the loser sees the winner's daemon become ready and succeeds instead of failing).
- Never spawn a daemon when `--no-autostart` / `POLYCLAVE_NO_AUTOSTART=1` is set, or when the error is auth / HTTP 4xx/5xx rather than daemon-not-running.
- **Real-path acceptance (`bins/polyclaved/tests/cli_daemon_lifecycle.rs`):**
  - On a clean scratch `POLYCLAVE_STATE_DIR` with no daemon running, launch `polyclaved mcp-lead` over stdio, send `initialize` + `tools/call` (`list_sessions`), and assert it auto-starts the detached daemon, returns a valid session list, `polyclaved status` reports it running, and `polyclaved stop` cleans it up.
  - Launch two `mcp-lead` processes concurrently against a cold state dir and assert both succeed against the single daemon PID.
  - Fails on `main @ 430c06d` because `mcp-lead` returns `"The local daemon is not running"`.

### Task L3 (`medium`): opt-in macOS `launchd` service management

Commit `feat(daemon): add opt-in macOS launchd service management`.

- Add `polyclaved service install | uninstall | status [--plist-dir <dir>] [--no-load]`.
- On macOS, generates a valid XML `LaunchAgent` plist (`dev.polyclave.daemon.plist`, properly XML-escaping paths) pointing to `current_exe()`, with `RunAtLoad`, `KeepAlive` (`SuccessfulExit: false`), `POLYCLAVE_STATE_DIR`/`POLYCLAVE_PORT` if set, and private log paths under `<state>/daemon.log` (no tokens in plist). Installs to `~/Library/LaunchAgents` by default (overridable via `--plist-dir` for testing), and loads/unloads via `launchctl` unless `--no-load` is passed.
- On non-macOS, prints a clear unsupported-OS message and exits non-zero (no panics, compiles cleanly on Windows CI).
- **Real-path acceptance (`bins/polyclaved/tests/cli_daemon_lifecycle.rs`):**
  - Run `polyclaved service install --plist-dir <temp> --no-load` (macOS), assert the generated plist is valid XML containing the executable path, label `dev.polyclave.daemon`, and no token literals; `service status --plist-dir <temp>` reports installed; `service uninstall --plist-dir <temp> --no-load` removes the plist cleanly. On non-macOS, assert the clear unsupported-OS exit.
  - Fails on `main @ 430c06d` because the `service` subcommand does not exist.
