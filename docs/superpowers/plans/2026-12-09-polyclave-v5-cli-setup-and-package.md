# Polyclave v5 — 8.4c CLI edition: setup, packaging, and quick-start (`lead/cli-setup-and-package`)

**Goal:** deliver one-step `polyclaved setup` for Claude Code and Codex (diff + confirmation, preserving all other entries), a CLI release tarball packager and Homebrew formula template, `docs/CLI-QUICK-START.md`, and the spec-46 clean-`HOME` packaged-artifact acceptance test (spec decision 46, Gaps 1 & 5).

**Spec:** `PLAN-ISSUES.md` ("CLI edition: two editions on one daemon", spec decision 46). This is Job 3 of 3 for 8.4 (`8.4a cli-daemon-lifecycle` merged `277a961` → `8.4b cli-onboarding-tools` merged `b03f28c` → **8.4c `cli-setup-and-package`**). After 8.4c merges, **STOP** for the user's pre-Batch-9 full audit (`docs/superpowers/plans/2026-12-08-pre-batch9-audit-agenda.md`). Do not write a Batch 9 work list.

- **Base:** latest `main` (`b03f28c`), on `lead/cli-setup-and-package`. Tasks run in order (`S1 -> S2 -> S3`), each on top of the previous.
- **Dispatch:** each Task is one Worker Run (`codex` / `gpt-6.1-terra`; S1 `high`, S2 `medium`, S3 `high`); one `review_only` Run for the job (`claude` / `claude-sonnet-5-5`, `medium`). Paste the fixed block from `scripts/lead/README.md` ("A Run") into every Run. One Ticket for the whole job, **6 Runs** (3 Tasks, 1 review, 2 fixes).
- **Ticket paths:** `bins/polyclaved/src`, `bins/polyclaved/tests`, `scripts/package-cli.sh`, `packaging`, `docs/CLI-QUICK-START.md`, `README.md`, `README.en.md`, `PLAN-ISSUES.md`.
- **Gates:** `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`; `bash scripts/privacy-scan.sh` prints `clean`; native macOS and Windows CI.

## Global constraints

- No new dependencies (`polyclaved` already has `serde_json` for `~/.claude.json`; update Codex `~/.codex/config.toml` with a clean dependency-free section updater that preserves all other lines, comments, and `[mcp_servers.*]` tables verbatim and escapes TOML basic strings for both Unix and Windows paths).
- No schema or proto changes. Keep existing `polyclaved mcp-setup` working unchanged for backwards compatibility.
- No test goes into `bins/polyclaved/src/hub_api/tests.rs` (size limit); new setup, packaging, and clean-`HOME` acceptance tests go in `bins/polyclaved/tests/cli_setup_and_package.rs`.
- **Token safety:** mask token values as `<redacted>` in the printed diff preview; write real tokens only into the target config files atomically with private permissions (`0600` on Unix). Never put secret-shaped literals, local user paths, or personal emails in any added line or doc.
- **Clean-`HOME` safety:** resolve default config paths from the `HOME` (Unix) / `USERPROFILE` (Windows) environment variables directly so isolated clean-`HOME` tests never touch the host user's real `~/.claude.json` or `~/.codex/config.toml`.
- Every new test must fail on `main @ b03f28c` (explain how in the report).
- Loopback integration tests in `bins/polyclaved/tests/cli_setup_and_package.rs` are host-only when the Worker sandbox blocks loopback binding (per `AGENTS.md` rule 10); run all sandbox-runnable unit tests, `fmt`, and `clippy` in the sandbox and list host-only tests in the report.

### Up-front test authorizations (AGENTS.md rule 4)

- None expected (all new code, scripts, docs, and tests). If any existing test conflicts, stop and report.

---

### Task S1 (`high`): `polyclaved setup` for Claude Code and Codex

Commit `feat(daemon): add polyclaved setup to configure Claude Code and Codex MCP entries`.

- Add `polyclaved setup [--client claude|codex|all] [--label <label>] [--dry-run] [--yes] [--claude-config <path>] [--codex-config <path>]` (`--client` defaults to `all`).
- Default target paths: `<HOME>/.claude.json` (`mcpServers.polyclave`) for Claude Code and `<HOME>/.codex/config.toml` (`[mcp_servers.polyclave]` + `[mcp_servers.polyclave.env]`) for Codex (resolved via `HOME` on Unix / `USERPROFILE` on Windows; overridable via flags).
- Issues a local CLI device token via `store.issue_local_cli_device_token(&label)` once per setup run. On `--dry-run`, uses a placeholder token and writes nothing to SQLite or disk.
- Patching rules:
  - **Claude Code JSON:** parses existing JSON (refusing malformed JSON without overwriting), creates/updates only `mcpServers.polyclave`, preserving every other top-level key and sibling MCP server entry verbatim.
  - **Codex TOML:** preserves all other lines, comments, and `[mcp_servers.*]` tables verbatim; replaces or appends only `[mcp_servers.polyclave]` and `[mcp_servers.polyclave.env]` idempotently, escaping TOML basic strings for both Unix and Windows backslash paths.
- Diff & confirmation: computes and prints a clear diff preview with token values masked as `<redacted>`, then asks for interactive confirmation before writing unless `--yes` is passed (`--dry-run` exits `0` without writing; declined prompt or EOF without `--yes` exits non-zero without writing).
- Writes atomically (temp file + rename, private permissions `0600` on Unix, creating missing parent dirs privately).
- **Tests (`bins/polyclaved/src/setup.rs` unit tests + `bins/polyclaved/tests/cli_setup_and_package.rs`):**
  - Preserves unrelated entries in both `.claude.json` and `config.toml`; re-running `setup --yes` updates `polyclave` idempotently without duplicating sections; malformed `.claude.json` is refused without overwriting; `--dry-run` and declined confirmation write nothing and never print the raw token; Windows backslash paths escape cleanly in TOML.
  - Fails on `main @ b03f28c` because the `setup` subcommand does not exist.

### Task S2 (`medium`): release tarball packager and Homebrew formula template

Commit `build(cli): add CLI release tarball packager and Homebrew formula template`.

- Add executable `scripts/package-cli.sh` (`set -euo pipefail`, `0755`):
  - Accepts `--binary <path>` (optional, defaults to `target/release/polyclaved`, or `--build` to run `cargo build --release --locked -p polyclaved --bin polyclaved`), `--out-dir <dir>` (default `dist`), and `--version <ver>` (defaults to workspace version from `Cargo.toml`).
  - Stages `polyclave-cli-<version>-<os>-<arch>/` containing `bin/polyclaved`, `install.sh` (installs `polyclaved` into `${PREFIX:-$HOME/.local}/bin` with `chmod 0755`, no `sudo`, no network), and `README.txt` (pointing to `polyclaved setup`).
  - Produces `polyclave-cli-<version>-<os>-<arch>.tar.gz` and `SHA256SUMS` (`shasum -a 256` on macOS, `sha256sum` on Linux).
- Add `packaging/homebrew/polyclave.rb`: Homebrew formula template with placeholder release URL/SHA256 comments, `bin.install "bin/polyclaved"`, `caveats` showing `polyclaved setup` and optional `polyclaved service install`, and a `test do` block.
- **Tests (`bins/polyclaved/tests/cli_setup_and_package.rs`):**
  - On Unix: runs `bash scripts/package-cli.sh --binary <compiled polyclaved> --out-dir <temp> --version 0.0.0-test`, verifies `.tar.gz` and `SHA256SUMS` match, extracts the archive, runs `install.sh` with `PREFIX=<temp>/prefix`, and verifies `<temp>/prefix/bin/polyclaved status` runs cleanly.
  - On all OSes: verifies `packaging/homebrew/polyclave.rb` exists and contains `class Polyclave < Formula`, `bin.install`, and `polyclaved setup`.
  - Fails on `main @ b03f28c` because `scripts/package-cli.sh` and `packaging/homebrew/polyclave.rb` do not exist.

### Task S3 (`high`): `docs/CLI-QUICK-START.md` and spec-46 clean-`HOME` acceptance test

Commit `docs(cli): add CLI quick start and end-to-end clean-HOME acceptance test`.

- Add `docs/CLI-QUICK-START.md`: concise guide covering install (tarball / Homebrew formula), `polyclaved setup`, daemon management (`status`, `stop`, optional `service install`), and first end-to-end dispatch from Claude Code or Codex (`register_project` → `create_ticket` → `dispatch_run` → `wait_runs` → `open_pr_gate` → `approve_pr_gate`), and link it from `README.md` and `README.en.md`.
- Add the spec-46 real-path acceptance test in `bins/polyclaved/tests/cli_setup_and_package.rs` (cross-platform safe on macOS and Windows CI):
  1. Create a clean isolated `HOME` (and `USERPROFILE` on Windows), scratch `POLYCLAVE_STATE_DIR`, ephemeral `POLYCLAVE_PORT`, and a scratch `PATH` with the installed `polyclaved` plus fake `claude` and fake `codex` (`.cmd` on Windows, `sh` on Unix) and system `git`.
  2. Install `polyclaved` from the packaged tarball via `scripts/package-cli.sh` + `install.sh` on Unix (and into the clean prefix on Windows where bash/tarball isn't native).
  3. Run `<installed-polyclaved> setup --yes` against the clean `HOME` (no `--claude-config`/`--codex-config` overrides, proving default `HOME` resolution).
  4. Parse the generated `<HOME>/.claude.json` `mcpServers.polyclave` entry (and verify `<HOME>/.codex/config.toml` has `[mcp_servers.polyclave]`), then launch that exact `command`, `args`, and `env` over stdio as an MCP client — **no browser, no manual daemon start**.
  5. Over stdio: `initialize` → `register_project` on a scratch git repo (`core.autocrlf=false`, `core.eol=lf`) → `create_ticket` → `dispatch_run` (`vendor: "codex"`) → `wait_runs` → read the Run result (`get_run` / `runs` + `attention`).
  6. Assert `polyclaved status` reports running and `polyclaved stop` cleans up (with a `Drop` guard so no orphan daemon survives on failure).
- Fails on `main @ b03f28c` because `setup`, `scripts/package-cli.sh`, and `docs/CLI-QUICK-START.md` do not exist.
