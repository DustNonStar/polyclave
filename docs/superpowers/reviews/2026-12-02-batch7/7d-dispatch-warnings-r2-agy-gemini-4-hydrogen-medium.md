# Code Review (Round 2): `7afcc9c` (`dot/batch7d-dispatch-warnings`)

**Commit:** `7afcc9c` (`2da3054..7afcc9c`) — `fix(core,daemon): fix dispatch warning test fixture and harden path/rule overlap edge cases`
**Reviewer:** Gemini 4 Hydrogen (Medium) under `agy` macOS Seatbelt profile
**Verdict:** **Approved** — all round-1 critical and medium findings are resolved, and both targeted test suites pass.

---

## 1. Test Results

Executed under the `agy` macOS Seatbelt profile on commit `7afcc9c`:

1. `cargo test -p polyclave-core --lib dispatch_warning`
   - **Result:** **PASS** (3 passed, 0 failed, 0 ignored, 5 filtered out)
   - Passing tests:
     - `scope::dispatch_warning_tests::normalized_and_globbed_rules_overlap`
     - `scope::dispatch_warning_tests::instruction_paths_strip_anchors_and_reject_colons`
     - `scope::dispatch_warning_tests::instruction_paths_and_rule_overlap`

2. `cargo test -p polyclaved dispatch_response_warns_for_open_overlapping_scope`
   - **Result:** **PASS** (1 passed, 0 failed, 0 ignored, 133 filtered out in `polyclaved` unit tests; 0 passed / 1 filtered out in `tests/cancel_staging.rs`; 0 passed / 2 filtered out in `tests/dsh_hub.rs`)
   - Passing test:
     - `routes::tests::dispatch_response_warns_for_open_overlapping_scope`

---

## 2. Verification of Round-1 Findings

### [CRITICAL] `dispatch_response_warns_for_open_overlapping_scope` `ConflictError` — **Resolved**
- **Location:** `bins/polyclaved/src/routes.rs:783-785`
- **Verification:** The test fixture now inserts distinct `worker1` and `worker2` sessions and assigns `r00000001` to `worker1` and `r00000002` to `worker2`, satisfying the `UNIQUE` constraint on `runs.worker_session_id` in `crates/polyclave-store/src/schema.sql:74`. The test now executes both the overlapping (`warnings` present) and non-overlapping (`warnings` absent) HTTP dispatch assertions and passes.

### [MEDIUM] `rules_overlap` normalization for `./*`, `/**`, and mid-path globs — **Resolved**
- **Location:** `crates/polyclave-core/src/scope.rs:193-211`
- **Verification:**
  - `rule_a` and `rule_b` are now normalized with `normalize_rel_path` and trimmed of trailing `/` before checking `["*", "**"].contains(&norm_a) || ["*", "**"].contains(&norm_b)`, so `./*`, `*/`, and `/**` return `true` immediately.
  - `matches_touched_rule(&a, &b)` and `matches_touched_rule(&b, &a)` are now evaluated alongside `matches_touched_rule(&a, norm_b)` and `matches_touched_rule(&b, norm_a)`, resolving false negatives for mid-path globs with trailing `/**` such as `crates/*/src/**` vs `crates/polyclave-core/src/**`.
  - Covered by `scope::dispatch_warning_tests::normalized_and_globbed_rules_overlap` (`crates/polyclave-core/src/scope.rs:328-337`).

### [MEDIUM / LOW] Windows drive-letter `:` rejection and `#L...` anchor stripping — **Resolved**
- **Location:** `crates/polyclave-core/src/scope.rs:136-140`, `crates/polyclave-core/src/scope.rs:157`
- **Verification:**
  - `#L...` fragments (when non-empty) are stripped via `path.split_once("#L")` before `:line[:col]` stripping, preventing false-positive violations on links like `DESIGN.md#L10` when `DESIGN.md` is in scope (or preserving clean candidate names like `DESIGN.md` when out of scope).
  - After `:line[:col]` stripping, `path.contains(':')` rejects any remaining colon-bearing tokens, blocking Windows drive-letter paths (`C:/Windows/System32/file.rs`, `C:foo.rs`) and `crates/foo:bar.rs` while preserving valid `:line[:col]` suffixes.
  - Covered by `scope::dispatch_warning_tests::instruction_paths_strip_anchors_and_reject_colons` (`crates/polyclave-core/src/scope.rs:340-355`).

---

## 3. Remaining Non-Blocking Notes

- **Unchanged round-1 `[LOW]` items (non-blocking):**
  - Asymmetric empty-`allowed_paths` handling in `RunManager::dispatch_warnings` (`crates/polyclave-core/src/runs.rs:156-195`).
  - `RunManager::dispatch_warnings` loading all historical runs via `self.list()` (`crates/polyclave-core/src/runs.rs:132`), and lack of direct unit tests for `dispatch_task` MCP tool warnings (`bins/polyclaved/src/hub_api/tools.rs:467-472`) or `RunManager::dispatch_warnings` status/`repo_cwd` filtering.
  - **Minor observation on `rules_overlap`:** Comparing two wildcard rules at different depths (e.g., `crates/*/src/**` vs `crates/polyclave-core/**`) still returns `false` because neither stripped prefix matches the other; acceptable for advisory warnings.
