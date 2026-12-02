# Batch 6A Task D merge review (5e2d56d)

Scope: conflict resolution in `crates/polyclave-adapters/src/dsh.rs` and `crates/polyclave-adapters/tests/worker.rs`, plus interaction with the Seatbelt profile in `crates/polyclave-adapters/src/claude.rs`. Parent 1 is the Seatbelt branch (46e91a6), parent 2 is D3 (5ae049a). Read-only review. Tests could not be run: the sandbox denied cargo build output writes, so the findings below come from reading the diff and the code.

## Verdict

Approve. Blocking: 0. Non-blocking: 0. Nits: 2. Both sides' properties survive the merge and I found no regression.

## 1. D1 and D3 properties in `dsh_worker` / `dsh_worker_from`

- D1 isolation required and fail-closed: `dsh_worker` takes `Option<&dyn WorkerIsolation>` (`crates/polyclave-adapters/src/dsh.rs:155-160`). `dsh_worker_from` returns `Error::IsolationUnavailable(Vendor::Dsh)` on `None` (`dsh.rs:168`), before any file is touched.
- D1 Seatbelt wrapping: `verified_worker_command_for(Vendor::Dsh, ..., &isolation_roots, Some(&patch), ctx.mcp_url)` (`dsh.rs:187-194`), with `isolation_roots = [worktree, staging, scratch]` (`dsh.rs:186`) and the per-turn overlay path as the literal config. Seatbelt destructures exactly three roots for non-Claude vendors (`claude.rs`, `verified_worker_command_for`).
- D1 `TMPDIR`: `apply_temp_dir_env(&scratch, &mut env, &[])` (`dsh.rs:198`). The scratch dir comes from `prepare_worker_scratch_dir` (`dsh.rs:172`).
- D3 user headless layer: `dsh_user_headless_patch_from(user_dsh_home)` is pushed before the overlay, and only when the file exists (`dsh.rs:175-182`). The overlay stays last, so it wins. `dsh_args_with_patches` is shared by `dsh_args`, `dsh_args_with_patch` and the new path (`dsh.rs:112,121,122,185`).
- D3 login link: `prepare_isolated_home_from(ctx.state_dir, Vendor::Dsh, user_dsh_home)` (`dsh.rs:195`). `lib.rs` links `.credentials.yaml`, `auth.json` and `credentials.json` for dsh.
- No secret in argv or env: the token appears only in the overlay YAML. The env holds `DSH_HOME`, `DSH_PERMISSION_MODE`, `TMPDIR` and the base environment (`dsh.rs:196-203`).

## 2. Ordering

`roots`, `render_dsh_patch_yaml`, `resolve_cli_binary`, scratch dir, wrapping, isolated home and then `write_private_file(&patch, ...)` (`dsh.rs:196`). The token-bearing write is last, after `verified_worker_command_for` (`dsh.rs:187`) and `prepare_isolated_home_from` (`dsh.rs:195`). A wrap failure, or an `IsolationUnavailable` error, writes no overlay. Only the empty private scratch dir is left behind, which is not secret.

## 3. Seatbelt profile interaction

- Reads: the profile uses `(allow file-read*)`, then denies the state dir except the allow-listed roots and the overlay literal, then the sensitive list. That list is Keychains, `.ssh`, `.codex`, `.config/gh`, `.aws`, `.gnupg`, `.kube`, `.netrc` and `.git-credentials` (`claude.rs`, `profile_for_vendor`). `~/.dsh` is not denied. The linked `.credentials.yaml` points outside the state dir, so dsh can read it through the symlink. The user's `profiles/headless/cordis.patch.yml` is readable for the same reason.
- Ports: `dsh_loopback_ports` reads `<dsh_home>/profiles/headless/cordis.patch.yml` (`claude.rs`, `dsh_loopback_ports`). `detect` sets `dsh_home` from `default_vendor_source(Vendor::Dsh)`, the same function as `dsh_user_home()`. D3's empty-`DSH_HOME` filter in that function applies to both, so production layering and port parsing use one source.

## 4. Tests

- The test fn set is the union of both parents. Nothing from either parent is missing (27 and 27 tests; 29 in the merge).
- D1 tests are intact: `agy_and_dsh_workers_refuse_without_isolation_and_seatbelt_profile_covers_roots_and_dsh_ports` and `macos_seatbelt_turn_scratch_blocks_other_turns_files` (`tests/worker.rs`, appended near line 1590).
- D3's two new tests, `dsh_split_provider_model_handles_provider_slash_and_default_cases` and `dsh_worker_links_credentials_yaml_layers_user_headless_patch_and_hides_secrets`, are re-appended. The second calls `dsh_worker_from(&ctx, Some(&MockWorkerIsolation), Some(&user_dsh))` twice (`tests/worker.rs:1905,1953`).
- The only removed assertions are positional `[..4]` / `[3]` checks and `dsh_worker(&overlap_ctx)`. The positional ones became "overlay is the last `--patch` before `--json`", which fits layering. The overlap one gained the isolation argument. No assertion is weakened.
- The merged file has more assert lines than either parent (254 vs 221 and 225).

## Nits

1. `dsh_worker_from` takes an explicit `user_dsh_home`, but the Seatbelt profile ports come from `dsh_home` captured at `detect()`. They agree in production unless `DSH_HOME` changes between detection and a run. If they ever differ, layered providers may get a port the profile blocks.
2. The D1 Seatbelt integration tests call `dsh_worker(&ctx, Some(&iso))`, which links the developer's real `~/.dsh` credentials into the temp state. They also layer the real user patch. This is not hermetic, but the assertions do not depend on it and it was the same before the merge.
