# Re-review: batch 6A Task D seatbelt fix round

Range `d74edd4..8c800e4`. Static review; no source or tests modified. I could not run the suite (cargo failed in the sandbox with "Operation not permitted" on `target/` dep-info files), so none of the tests below were executed by me.

## Verdict

**APPROVE**

High: 0 | Medium: 0 | Low: 1 | Nits: 1

M1, M2 and N1 from the first review are resolved.

## 1. M1 per-turn scratch dir: resolved

- Creation: `prepare_worker_scratch_dir` (`crates/polyclave-adapters/src/lib.rs:190-195`) creates `<state>/tmp` and `<state>/tmp/worker-<turn>` through `private_dir` (0700) and returns the canonical path. `apply_temp_dir_env` (`lib.rs:505-520`) sets TMPDIR, TMP and TEMP to it. agy (`agy.rs:41-52`) and dsh (`dsh.rs:113-129`) both use them.
- Write roots: for non-Claude vendors the only tmp root is the scratch dir (`claude.rs:368-371`, roots `[worktree, staging, scratch]`). `<state>/tmp` is no longer a write root, so it is not in `state_read_exceptions` (`claude.rs:230`, a copy of the write roots). The state read denial (`claude.rs:289-297`) therefore covers all of `<state>/tmp` except this turn's scratch and the config literal.
- Own config only: the dsh overlay is the single `(literal ...)` exception (`claude.rs:231-240`, now canonicalised so it matches what the kernel sees). agy passes `None`, so it gets no config exception. A turn's profile names no other turn's `mcp-turn-*`, `dsh-patch-turn-*` or `worker-*` path, so it can neither read nor write them.
- Cleanup: `remove_turn_files` also removes the scratch dir (`crates/polyclave-core/src/runner.rs:793-798`, via the new `remove_dir`, `runner.rs:912-919`). It is called on the start-failure, error and normal-end paths (`runner.rs:335`, `361`, `702`). Recovery sweeps stale `worker-<id>` dirs (`crates/polyclave-core/src/recovery.rs:200-215`); symlinks are unlinked, not followed, because it checks `symlink_metadata`.
- Claude: unchanged. It still uses `apply_staging_temp_env` with `staging/polyclave-tmp`, the same write roots and the config literal (now canonicalised), so behaviour is equivalent. The `[worktree, staging]` destructuring moved inside the Claude branch only (`claude.rs:351-354`).
- Tests:
  - Profile text, 0700 mode and TMPDIR equal to the scratch dir, for agy and dsh (`crates/polyclave-adapters/tests/worker.rs:1635-1708`). It asserts `<state>/tmp` is not a subpath and that no `mcp-turn-` or other turn's `dsh-patch-turn-` appears.
  - A real `sandbox-exec` test (`macos_seatbelt_turn_scratch_blocks_other_turns_files` in the same file) checks that another turn's mcp, dsh and scratch files can't be read or written, `<state>/tmp/injected` can't be created, and the own scratch is writable.
  - A normal-end cleanup test (`dsh_worker_cleans_up_scratch_dir_on_normal_end` in `crates/polyclave-core/tests/worker.rs`) and a recovery test (`recover_removes_stale_worker_scratch_dir` in `crates/polyclave-core/tests/recovery.rs`).

**Low L1 (new) — dsh creates the scratch dir before the isolation command is verified** (`dsh.rs:113` precedes `dsh.rs:118`). If `verified_worker_command_for` fails, an empty 0700 dir stays until `remove_turn_files` or recovery runs. Harmless.

## 2. M2 agy path check: resolved

`resolve_path_for_containment` (`crates/polyclave-adapters/src/acp.rs:386-416`) now walks components and canonicalises after every `Normal` component, so a later `..` pops the symlink target, not the link's parent. A broken or cyclic symlink returns `None`, which the caller treats as outside (`acp.rs:482-494`), as it does an unresolvable worktree. The test (`crates/polyclave-adapters/tests/acp_bridge.rs:1862-1893`) covers `link/../x` with `link` pointing outside, plus a broken link. Non-existent components fall back to lexical popping, which is correct because there is nothing to follow.

## 3. N1: resolved

`PLAN-ISSUES.md:19` now lists `bins/polyclaved/src/hub_api.rs`, `lead_mcp_tests.rs` and `routes.rs`.

## 4. Regressions and hygiene

- No test was deleted, ignored or weakened. The only removed assertions are the `<state>/tmp` subpath expectations, replaced by stricter scratch ones. No sleeps were added.
- No other callers of the removed `normalize_lexical` appear in the diff.

**Nit N2 — `PassThroughIsolation` is still duplicated** across core tests; a shared helper would be tidier.
