# Blind Code Review: Batch 7A Worker Author (`7d3c5eb`)

- **Reviewed commit:** `7d3c5eb` (`c151706..7d3c5eb`, `fix(core): use repository author for worker commits`)
- **Branch:** `dot/batch7a-worker-author`
- **Reviewer:** `agy` / Gemini 4 Hydrogen (Medium)
- **Verdict:** **APPROVE WITH NITS** (one Windows CRLF edge case to fix)

---

## Summary

Commit `7d3c5eb` replaces the hardcoded worker commit identity in `MirrorManager::commit_and_stage` (`crates/polyclave-core/src/stage.rs:199-223`) with the `user.name` and `user.email` configured on the host-owned source repository (`attempt.run.repo`), validates both values before committing, preserves the `Run-Id` trailer, updates test fixtures (`crates/polyclave-core/src/mirror.rs:731-744`, `crates/polyclave-core/tests/common/mod.rs:29-37`), adds integration tests in `crates/polyclave-core/tests/stage_author.rs`, and marks the `PLAN-ISSUES.md:1074-1078` entry resolved.

---

## Findings

### 1. Security & Isolation (`crates/polyclave-core/src/stage.rs:199-227`)
- **Pass — Source-repo-only identity lookup:** `identity(key)` calls `broker.git(&attempt.run.repo, ["config", "--get", key])` against the host-owned source repository rather than the Worker worktree (`workspace.cwd`).
- **Pass — Worker `.git/config` cannot override author:** The commit command runs via `git(&args.map(OsStr::new))` with `--git-dir` pointing to the host-owned bare `admin` directory (`crates/polyclave-core/src/stage.rs:160-169`). Even if a Worker writes `user.name` or `user.email` into its worktree config, it is ignored (verified by `source_author_and_trailer_survive_forged_worker_config` in `crates/polyclave-core/tests/stage_author.rs:54-79`).
- **Pass — No flag or trailer injection:** `-c`, `user.name=<value>`, and `user.email=<value>` are passed as discrete `OsStr` arguments without shell interpolation, so a value beginning with `-` cannot be parsed as a `git` CLI option. Embedded `\r`, `\n`, and `\0` are rejected (`crates/polyclave-core/src/stage.rs:205`), and Worker-supplied `Run-Id:` lines in `message` continue to be rejected at `crates/polyclave-core/src/stage.rs:44-49`.

### 2. Edge Cases (`crates/polyclave-core/src/stage.rs:204-205`)
- **Medium / Nit — Windows CRLF line ending handling:**
  `crates/polyclave-core/src/stage.rs:204-205` strips only `\n`:
  ```rust
  let value = value.strip_suffix('\n').unwrap_or(&value);
  if value.trim().is_empty() || value.contains(['\r', '\n', '\0']) { return Err(invalid()); }
  ```
  If `git config --get` emits `\r\n` on Windows, `strip_suffix('\n')` leaves a trailing `\r`, causing `value.contains(['\r', '\n', '\0'])` to falsely reject valid `user.name` / `user.email` configurations. Stripping a trailing `\r\n` first (e.g., `value.strip_suffix("\r\n").or_else(|| value.strip_suffix('\n')).unwrap_or(&value)`) or using `trim_end_matches(['\r', '\n'])` avoids this while still rejecting embedded `\r` or `\n` (and `trim().is_empty()` still catches whitespace-only values).
- **Info — Repo-local config scope:** Because `MirrorManager::git` sets `GIT_CONFIG_NOSYSTEM=1` and `GIT_CONFIG_GLOBAL=""` (`crates/polyclave-core/src/mirror.rs:122-123`), `broker.git(&attempt.run.repo, ["config", "--get", key])` reads only repository-local config and does not fall back to a user's global git config. This is consistent with host isolation.
- **Pass — Empty-diff path (`Some(0)`):** When `git diff --cached --quiet` returns `0` (`crates/polyclave-core/src/stage.rs:195-197`), no new commit is created and `staged` is reused without re-checking `identity`.

### 3. Test Coverage (`crates/polyclave-core/tests/stage_author.rs`, `crates/polyclave-core/src/mirror.rs`, `crates/polyclave-core/tests/common/mod.rs`)
- **Pass — Author & trailer preservation:** `source_author_and_trailer_survive_forged_worker_config` confirms that source repo `user.name`/`user.email` and `Run-Id` trailer are used even when the Worker worktree has forged config.
- **Pass — Missing & invalid identity refusal:** `missing_identity_is_refused_without_staging` and `empty_and_control_characters_are_refused_without_staging` confirm `GitError::Invalid("Repository git user.name and user.email must be configured before committing")` is returned and no ref is published to `staging`.
- **Nit — Missing CRLF / NUL test cases:** `stage_author.rs` tests embedded `\n` and `\r`, but does not test trailing `\r\n` output (which would catch the Windows line-ending issue above).

### 4. Privacy Scan & Formatting
- `bash scripts/privacy-scan.sh c151706`: **clean** (`privacy-scan: clean (c151706..HEAD)`).
- `cargo fmt --all -- --check`: **passed** (exit code `0`).
- `cargo clippy --locked -p polyclave-core --all-targets -- -D warnings`: **passed** (exit code `0`).

---

## Verification & Test Counts (`polyclave-core`)

Executed in the review worktree under the `agy` Seatbelt sandbox:
- `cargo test --locked -p polyclave-core --test stage_author`: **3 passed, 0 failed, 0 ignored** (`source_author_and_trailer_survive_forged_worker_config`, `missing_identity_is_refused_without_staging`, `empty_and_control_characters_are_refused_without_staging`).
- `cargo test --locked -p polyclave-core --test recovery`: **22 passed, 0 failed, 0 ignored**.
- `cargo test --locked -p polyclave-core --lib`: **4 passed, 1 failed** (`mirror::tests::revoking_live_broker_git_releases_the_mirror_without_staging_a_commit` panicked at `crates/polyclave-core/src/mirror.rs:820:20` with `Err(Timeout)` after 15s under the `agy` Seatbelt sandbox).
- `cargo test --locked -p polyclave-core --test git`: **8 passed** before `parallel_attempts_have_isolated_metadata_and_go_through_one_mirror_lock` stalled (>60s) under the `agy` Seatbelt sandbox and was cancelled.
- `cargo test --locked -p polyclave-core --test worker`: **3 passed, 11 failed** (nested worker-spawn tests under the `agy` Seatbelt sandbox) before `revision_commit_and_stage_resolves_earlier_attempt_when_previous_attempt_has_no_commit` stalled (>60s) and was cancelled.

---

## Recommendations

1. Update `crates/polyclave-core/src/stage.rs:204` to strip `\r\n` as well as `\n` (e.g., `value.strip_suffix("\r\n").or_else(|| value.strip_suffix('\n')).unwrap_or(&value)` or `value.trim_end_matches(['\r', '\n'])`) so Windows `git config --get` CRLF output is not rejected.
2. Confirm full `polyclave-core` unit/integration tests pass outside the nested `agy` Seatbelt sandbox (including `mirror::tests::revoking_live_broker_git_releases_the_mirror_without_staging_a_commit`, `git`, and `worker` targets).
