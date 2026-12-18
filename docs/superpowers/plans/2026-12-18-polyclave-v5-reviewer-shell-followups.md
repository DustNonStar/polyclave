# Follow-up · `reviewer-shell-followups`: let every reviewer run the full checks

**Why (user, 2026-12-18).** reviewer-shell (main 007f971) lets a read-only review run existing checks. The real checks on claude, agy and dsh passed (ad2307a). The review of that job (r88396ee9) left five follow-ups, and the user chose to fix them now:

- F1: `apps/polyclave-app/src-tauri/build.rs` (`make_icon`) writes `icons/icon.png` and `icons/icon.ico` into the crate directory. In a reviewer the worktree is read-only, so any workspace-wide `cargo clippy` or `cargo test` fails in this build script.
- F2: `scripts/privacy-scan.sh` feeds its Python through a here-document (`exec python3 -I -S - "$@" <<'PY'`). The shell needs a temporary file for that, which a reviewer could not create.
- F3: the dsh reviewer overlay adds `- id: tool-fs` with `write`, `edit` and `applyPatch` set to `false`. Nobody has checked that dsh knows these keys, or that this entry does not replace the rest of the `tool-fs` config.
- F4: the codex reviewer still runs with native `sandbox_mode="read-only"`, so it cannot build.
- F5: two main tests still have names or comments saying a reviewer's shell or network is denied.

**Starting point.** main `ad2307a` or later.

## Dispatch

New Ticket, budget 5 Runs: three Workers (one per Task), one review, one fix. Worker `agy` / `gemini-4-neon-medium` (`reasoning_effort: medium`). Review `mcode` / `MiniMax-M4` / `reasoning_effort: max` / `review_only`. Branch `lead/reviewer-shell-followups` from the latest main. The Worker sandbox cannot run cargo yet, so the host gate runs fmt, clippy and the workspace tests, and CI runs on both OS. Gemini commits end with exactly `Co-authored-by: gemini-code-assist[bot] <176961590+gemini-code-assist[bot]@users.noreply.github.com>`. Tests never call a real vendor. Never run the real `codex` CLI.

### Task 1 · Builds and the privacy scan write nothing into the checkout

Commit: `fix(app): build without writing into the crate directory`

Allowed paths: `apps/polyclave-app/src-tauri/build.rs`, `apps/polyclave-app/src-tauri/tauri.conf.json`, `apps/polyclave-app/src-tauri/Cargo.toml`, `scripts/privacy-scan.sh`, `scripts/privacy_scan.py`, `crates/*/tests/**`, `.gitignore`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. The build script writes its generated icons only under `OUT_DIR`, which lives in the cargo target directory. Point Tauri at them there, for example with a `TAURI_CONFIG` merge like the one the dev shell path already sets. The bundle and window icons must still work. A desktop build, a `cargo check` and `cargo test` must not create or change any file in the crate directory. Keep the existing `icons/` ignore rule harmless.
2. Move the privacy scan's Python into `scripts/privacy_scan.py`. `scripts/privacy-scan.sh` keeps its name, arguments, output and exit codes, and runs `exec python3 -I -S scripts/privacy_scan.py "$@"` with the script path resolved from the shell script's own directory. No here-document, and no temporary file.
3. **Acceptance.**
   - Add a host-run test (or extend an existing build test) that builds `polyclave-app` with a read-only copy of `src-tauri` and a writable target dir, or one that checks the build script never touches the crate dir.
   - Add a privacy-scan test that runs the script with `TMPDIR` pointing at an unwritable directory and expects the same `clean` output and exit 0 as before.
   - Run `scripts/privacy-scan.sh` against a known-dirty fixture and check it still reports the leak and exits non-zero.
   - Each test must fail on main.

### Task 2 · dsh reviewer overlay and codex reviewer

Commit: `fix(adapters): verify the dsh reviewer overlay and let codex reviewers build`

Allowed paths: `crates/polyclave-adapters/src/dsh.rs`, `crates/polyclave-adapters/src/codex.rs`, `crates/polyclave-adapters/src/lib.rs`, `crates/polyclave-core/src/runner.rs`, `crates/polyclave-adapters/tests/**`, `crates/polyclave-core/tests/**`, `HANDOFF.md`, `PLAN-ISSUES.md`.

1. **dsh.** Find dsh's overlay and config format from the installed dsh's own documentation, schema or bundled default config. Do not call a model. Confirm the `tool-fs` keys and the merge behaviour (whether an overlay entry merges with the base config or replaces it).
   - If an entry replaces the base config, restate the full `tool-fs` config with only the three mutations disabled, so reads keep working.
   - If the keys are wrong, use the correct ones.
   - Write the evidence (file and line, or doc text) in the report.
   - The outer Seatbelt stays the real write barrier.
2. **codex.** Find out from codex's documentation or source whether a codex sandbox can keep the working directory read-only while allowing writes only to listed roots. Do not run the real CLI.
   - If it can: the codex reviewer uses that mode, with writable roots limited to the private build and temp directories that the other reviewers already get (`CARGO_TARGET_DIR`, `TMPDIR`). It also gets network access as the user decided (spec 22). The worktree and `.git` stay unwritable.
   - If it cannot: keep `sandbox_mode="read-only"`, do not widen the worktree, and write the gap and its reason in the report.
3. **Acceptance.** Add an adapter test for each change: the dsh reviewer overlay text, and the codex reviewer arguments with their writable roots (or unchanged `read-only` with the gap noted). A fake-codex runner test must show that the codex reviewer's environment carries the private `CARGO_TARGET_DIR` and `TMPDIR`. Each new assertion must fail on main.

### Task 3 · Rename stale reviewer test names

Commit: `test: rename reviewer tests that still say shell is denied`

Allowed paths: `crates/polyclave-adapters/tests/**`, `crates/polyclave-core/tests/**`, `HANDOFF.md`.

Rename the main tests whose names or comments still say a reviewer's shell or network is denied (for example `reviewer_permission_policy_allows_read_and_host_and_denies_write_shell_network`). Use names that match the current contract. Change no assertion. List each old and new name in the commit body (AGENTS.md rule 4: a rename of a main test is a change to it).

**Review.** One `review_only` Run by `mcode` / `MiniMax-M4` / `max`, scoped from the base to `<head>`. With the new reviewer-shell build, the reviewer should itself run `cargo fmt --all -- --check`, workspace `cargo clippy` and `scripts/privacy-scan.sh`, and report the results. Check four things:
- No build step writes into the checkout.
- The privacy scan still finds a planted leak.
- The codex reviewer cannot write the worktree.
- No main test was weakened.

**Checks.** Host gate: `cargo fmt --all -- --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, `cargo test --locked --workspace`, `scripts/privacy-scan.sh`. CI must be green on macOS and Windows. After the merge, and with the user's OK, the merge reviewer runs one real dsh review_only Run that tries dsh's own file-write tool (it must be refused) and runs workspace `cargo clippy`.
