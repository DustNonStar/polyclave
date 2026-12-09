# Polyclave CLI quick start

Install Git and sign in to the Claude Code or Codex CLI you intend to use. Polyclave supports macOS and Windows; the release tarball installer below is for Unix shells.

## Install and configure

Download the release tarball for your OS and architecture and its `SHA256SUMS`, verify the checksum, then extract the archive and run its installer:

```sh
tar -xzf polyclave-cli-VERSION-OS-ARCH.tar.gz
cd polyclave-cli-VERSION-OS-ARCH
./install.sh
```

The installer places `polyclaved` in `${PREFIX:-$HOME/.local}/bin`; add that directory to your `PATH`. Alternatively, on macOS, use the [Homebrew formula template](../packaging/homebrew/polyclave.rb) after filling in the release URL and checksum for your release, then install that formula with Homebrew. The template is not itself a published tap.

Run:

```sh
polyclaved setup
```

Review the masked configuration diff and confirm. Setup configures both Claude Code and Codex by default; use `--client claude` or `--client codex` for one client, `--dry-run` to preview, or `--yes` to confirm non-interactively. The client configuration contains a credential: keep it private. Restart the client so it reads the new MCP configuration.

## First dispatch

In Claude Code or Codex, ask the client to use the Polyclave MCP tools:

1. Call `register_project` with the absolute `repo_cwd` of a Git repository. Keep the returned Hub session ID.
2. Call `create_ticket` with that `session_id`, a title, goal, and the repository-relative `allowed_paths` for the work.
3. Call `dispatch_run` with the Hub session ID, ticket ID, repository path, base branch, vendor and instructions. The selected worker CLI must be installed and authenticated.
4. Call `wait_runs` with the returned Run ID and inspect its status and attention. Resolve failures or review requests before proceeding.
5. Once the Run is verified and ready, call `open_pr_gate` for the work and inspect the resulting checks, review and exact head SHA. When the gate requests human approval, review the changes and call `approve_pr_gate` with that exact SHA. Approval and merge behavior depend on the repository's gate policy.

The MCP bridge starts the daemon on demand; no browser or manual daemon start is needed. Check or stop it with:

```sh
polyclaved status
polyclaved stop
```

For optional background service management, run `polyclaved service install` on a supported platform. Stopping the daemon ends active work; check Run status first.
