# Polyclave CLI quick start

This guide covers the current 8.4c setup. The [MiniMax integration plan](superpowers/specs/v5/31-minimax.md) does not add a setup flag. Registering a project does not grant access to other clients’ private histories. See [project identity](superpowers/specs/v5/30-project-identity.md) for the planned import boundary.

Install Git and sign in to the Claude Code or Codex CLI you intend to use. Polyclave supports macOS and Windows. The release tarball installer and Homebrew formula below are for Unix shells; on Windows, put `polyclaved.exe` in a directory on your `PATH`.

## Install and configure

Download the release tarball for your OS and architecture and its `SHA256SUMS`, verify the archive checksum, then extract the archive and run its installer:

```sh
shasum -a 256 -c SHA256SUMS   # macOS
sha256sum -c SHA256SUMS       # Linux
tar -xzf polyclave-cli-VERSION-OS-ARCH.tar.gz
cd polyclave-cli-VERSION-OS-ARCH
./install.sh
```

The installer places `polyclaved` in `${PREFIX:-$HOME/.local}/bin`; add that directory to your `PATH`. Alternatively, on macOS, use the [Homebrew formula template](../packaging/homebrew/polyclave.rb) after filling in the release URL and checksum for your release, then install that formula with Homebrew. The template is not itself a published tap.

Run:

```sh
polyclaved setup
```

`polyclaved setup --help` prints:

```text
usage: polyclaved setup [--client claude|codex|all] [--label <label>] [--dry-run] [--yes] [--claude-config <path>] [--codex-config <path>]
```

Setup configures both Claude Code and Codex by default (`--client all`); use `--client claude` or `--client codex` for one client, `--label <label>` to label the issued credential (default `MCP lead`), `--claude-config <path>` or `--codex-config <path>` to use a different configuration file, `--dry-run` to preview, or `--yes` to confirm non-interactively. The default configuration files are `~/.claude.json` and `~/.codex/config.toml`. Setup prints the configuration diff with the credential masked and prompts for confirmation unless `--yes` is passed; `--dry-run` prints the diff and exits without writing. The client configuration contains a credential: keep it private. Restart the client so it reads the new MCP configuration.

## First dispatch

In Claude Code or Codex, ask the client to use the Polyclave MCP tools:

1. Call `register_project` with the absolute `repo_cwd` of a Git repository. Keep the returned Hub session ID (`id`).
2. Call `create_ticket` with that `session_id`, a title, goal, and the repository-relative `allowed_paths` for the work.
3. Call `dispatch_run` with `hub_session_id`, `ticket_id`, `repo_cwd`, a local `base_branch`, `vendor` (`codex`, `claude`, `agy`, or `dsh`), and `instructions`. The selected worker CLI must be installed and authenticated.
4. Call `wait_runs` with the returned Run ID in `run_ids` and inspect its status and attention. A timeout leaves the result unknown. Check the existing Run with `get_run` before retrying. Resolve failures or review requests with `resolve_run` before proceeding.
5. Once the Run is verified and ready, check for an existing gate before calling `open_pr_gate` with its `run_id`. Inspect the gate with `get_pr_gate` (`gate_id`; `include_diff` is optional), including its checks, review and exact head SHA. When the gate requests human approval, review the changes and call `approve_pr_gate` with `gate_id` and the exact 40-character hex `expected_sha`. Approval and merge behavior depend on the repository's gate policy.

The MCP bridge starts the daemon on demand; no browser or manual daemon start is needed. Check or stop it with:

```sh
polyclaved status
polyclaved status --json
polyclaved stop
```

`polyclaved status` prints the daemon PID, port and state directory when running, or the state directory when stopped; `--json` returns the same information as JSON. The default state directory is `~/Library/Application Support/polyclave` on macOS and `%LOCALAPPDATA%\polyclave` on Windows; set `POLYCLAVE_STATE_DIR` to use another directory. `polyclaved status` exits 0 while the daemon is running and 1 when it is stopped or stale.

For optional background service management on macOS, use `polyclaved service install`, `polyclaved service status`, or `polyclaved service uninstall`. Their usage is `service install|uninstall|status [--plist-dir <dir>] [--no-load]`. They manage `dev.polyclave.daemon.plist` under `~/Library/LaunchAgents` by default and call `launchctl` unless `--no-load` is passed. Service management is unsupported on other operating systems. Stopping the daemon ends active work; check Run status first.
