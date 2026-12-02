# Code Review: `993c07d` (`dot/batch7d-dispatch-warnings`)

**Commit:** `993c07d` (`70c99d6..993c07d`) — `feat(core,daemon): warn at dispatch on out-of-scope instruction paths and active run overlaps`
**Reviewer:** Gemini 4 Hydrogen (Medium) under `agy` macOS Seatbelt profile
**Verdict:** **Changes Requested** (blocking test failure in `polyclaved`, plus edge-case bugs in `rules_overlap` and Windows path handling)

---

## 1. Test Results

Executed under the `agy` macOS Seatbelt profile on commit `993c07d`:

1. `cargo test -p polyclave-core --lib dispatch_warning`
   - **Result:** **PASS** (1 passed, 0 failed, 5 filtered out)
   - Passing test: `scope::dispatch_warning_tests::instruction_paths_and_rule_overlap`

2. `cargo test -p polyclaved dispatch_response_warns_for_open_overlapping_scope`
   - **Result:** **FAIL** (0 passed, 1 failed, 133 filtered out)
   - Failure: `routes::tests::dispatch_response_warns_for_open_overlapping_scope` panicked at `bins/polyclaved/src/routes.rs:787:12` with `called Result::unwrap() on an Err value: ConflictError`.

---

## 2. Findings

### [CRITICAL] `dispatch_response_warns_for_open_overlapping_scope` fails with `ConflictError`
- **Location:** `bins/polyclaved/src/routes.rs:783-787` (vs `crates/polyclave-store/src/schema.sql:74`)
- **Details:** The test inserts two rows into `runs` (`r00000001` and `r00000002`) that both reference `worker_session_id = 'worker'`. However, `crates/polyclave-store/src/schema.sql:74` enforces `worker_session_id TEXT NOT NULL UNIQUE REFERENCES sessions(id)`. SQLite rejects the second row with a `UNIQUE` constraint violation, which `polyclave-store` maps to `Error::ConflictError`, causing `store.write(...).unwrap()` to panic before any HTTP request is issued.
- **Fix:** Insert a second worker session (e.g., `'worker2'`) for `r00000002`.

### [MEDIUM] `rules_overlap` checks `["*", "**"]` before normalization and mishandles `./*` / `/*`
- **Location:** `crates/polyclave-core/src/scope.rs:178-201`
- **Details:**
  - `if ["*", "**"].contains(&rule_a) || ["*", "**"].contains(&rule_b)` runs on the raw inputs *before* `normalize_rel_path`.
  - If `rule_a` is `"./*"`, `prefix("./*")` normalizes it to `"*"` and then `strip_suffix('*')` reduces it to `""` (empty). Because `a.is_empty()` triggers `return false`, `rules_overlap("./*", "DESIGN.md")` returns `false` even though `matches_touched_rule("DESIGN.md", "./*")` is `true`.
  - Similarly, `rules_overlap("*/", "DESIGN.md")` or `rules_overlap("/**", "a")` bypasses the early `return true` check.
  - Additionally, for mid-path globs with a trailing `/**` (e.g., `rules_overlap("crates/*/src/**", "crates/polyclave-core/src/**")`), `prefix` strips `/**` from both (`a = "crates/*/src"`, `b = "crates/polyclave-core/src"`), and `matches_touched_rule("crates/polyclave-core/src", "crates/*/src/**")` returns `false` because `glob_match` expects a trailing `/` before `**`, producing a false negative.
- **Fix:** Normalize and trim `/` on `rule_a` / `rule_b` before checking `["*", "**"]`, and handle `a` / `b` wildcard prefixes consistently (or strip trailing `/**` / `/*` from both rules when testing `matches_touched_rule` on prefixes).

### [MEDIUM] Windows path handling in `extract_out_of_scope_instruction_paths`
- **Location:** `crates/polyclave-core/src/scope.rs:148-168`
- **Details:**
  - Backslashes are rejected (`path.contains(['\0', '\\'])`), so Windows-style relative paths in instructions (e.g., `crates\polyclave-hub\src\lib.rs`) are silently ignored rather than normalized.
  - Conversely, Windows drive-letter paths using forward slashes (e.g., `C:/Windows/System32/file.rs` or `C:foo/bar.rs`) do not start with `/` or `-` and do not contain `..`, `\0`, `\`, or `://`. On Windows, `repo_cwd.join("C:/...")` replaces `repo_cwd` with an absolute drive path and probes `.exists()` outside the repository.
- **Fix:** Reject any token with a drive prefix (e.g., `bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'`) or `Path::new(path).components().any(|c| matches!(c, Component::Prefix(_) | Component::RootDir | Component::ParentDir))`.

### [LOW] Asymmetric empty-`allowed_paths` handling in `RunManager::dispatch_warnings`
- **Location:** `crates/polyclave-core/src/runs.rs:156-195`
- **Details:**
  - When checking `touched` files of an open run (`crates/polyclave-core/src/runs.rs:159`), `rules.is_empty()` is treated as matching all touched files (`rules.is_empty() || ...`), so an unrestricted run warns if it overlaps files already touched by another open run.
  - However, in the `else` branch (`crates/polyclave-core/src/runs.rs:177-186`) comparing `rules` against `other_rules` when no files have been touched yet, if either `rules.is_empty()` or `other_rules.is_empty()`, `rules.iter().filter(...)` yields nothing and no overlap warning is emitted.
- **Fix:** Decide whether an unrestricted ticket (`allowed_paths` empty) should warn against other open runs' scopes; if so, handle `rules.is_empty() || other_rules.is_empty()` explicitly in the `else` branch.

### [LOW] False-positive / noise risks in `extract_out_of_scope_instruction_paths`
- **Location:** `crates/polyclave-core/src/scope.rs:134-170`
- **Details:**
  - Markdown/GitHub line anchors such as `crates/polyclave-core/src/lib.rs#L10` are not stripped (only `:line[:col]` is stripped). If `crates` is a directory in `repo_cwd`, `crates/polyclave-core/src/lib.rs#L10` passes the `repo_cwd.join(first).is_dir()` check and triggers a false-positive violation against an exact-file `allowed_paths` rule like `crates/polyclave-core/src/lib.rs`.
  - Any slash-containing prose token whose first segment matches a top-level repo directory (e.g., `docs/TBD`, `scripts/CI`, `.github/workflows/ci.yml` when `.github` exists) is treated as a path candidate even if the file does not exist. This is an intentional trade-off to catch newly proposed files, and acceptable for advisory warnings, though stripping `#L...` fragments would reduce noise.

### [LOW] Performance & Test Coverage Gaps
- **Location:** `crates/polyclave-core/src/runs.rs:132`, `bins/polyclaved/src/hub_api/tools.rs:467-472`
- **Details:**
  - `RunManager::dispatch_warnings` calls `self.list()` (`SELECT ... FROM runs`), loading all historical `done` and `failed` runs on every dispatch before filtering in memory. A dedicated query for open statuses on `repo_cwd` would avoid scaling with run history.
  - **Untested paths:**
    - `bins/polyclaved/src/hub_api/tools.rs` (`dispatch_task` MCP tool) has no test verifying `"warnings"` attachment.
    - `crates/polyclave-core/src/runs.rs` has no unit tests for `dispatch_warnings` covering `result_sha` / `observed_sha` touched-file overlap, status filtering (`Pending` / `Running` / `NeedsReview` / `Interrupted` vs `Done` / `Failed`), or `repo_cwd` isolation.
    - `crates/polyclave-core/src/scope.rs` has no tests for `./*`, `/*`, mid-path globs with `/**`, or Windows drive-letter paths.

---

## 3. Security & Compatibility Assessment

- **Untrusted instruction strings:** `extract_out_of_scope_instruction_paths` only performs `Path::exists()` / `Path::is_dir()` metadata checks and returns strings in an advisory warning array; it does not read files or execute commands. Aside from the Windows `C:/...` `Path::join` issue noted above, `..`, leading `/`, `-`, `\0`, and `://` are blocked.
- **`RunDto` deserialization compatibility:** `crates/polyclave-proto/src/dto.rs:333` does not use `#[serde(deny_unknown_fields)]`, so attaching `"warnings"` to the JSON object in `bins/polyclaved/src/routes.rs:317` and `bins/polyclaved/src/hub_api/tools.rs:470` preserves `RunDto` deserialization compatibility (and `warnings` is omitted when empty).
