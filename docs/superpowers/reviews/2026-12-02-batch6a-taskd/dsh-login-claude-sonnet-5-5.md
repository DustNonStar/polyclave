# Review: batch 6A Task D3, dsh login and models

Branch `dot/batch6a-dsh`-line commit `d09f67e`, diff `9df62db..d09f67e`. Review only; no source or test file was modified. I read the diff and the surrounding code. I did not run the test suite.

## Verdict

**Approve, with minor notes.** Important: 0. Minor: 3. Nits: 2.

All five checklist items hold. The minor notes are edge cases and test gaps. None blocks the merge.

## Checklist

### 1. Login file is never read, copied or logged: PASS

- `crates/polyclave-adapters/src/lib.rs:232` adds `.credentials.yaml` to the Dsh entry list. It goes through `sync_isolated_entry` (`lib.rs:252`, definition at `lib.rs:317`). That function only calls `canonical_real_path`, then creates a symlink via `prepare_isolated_link`. The file contents are never opened.
- Creation is conditional on `src.exists()`. When the source is absent, only a stale symlink in the isolated home is removed (`lib.rs:328-332`). A real file is never created.
- The overlay (`crates/polyclave-adapters/src/dsh.rs:70-106`) carries no login content. The test `dsh_worker_links_credentials_yaml_layers_user_headless_patch_and_hides_secrets` (`crates/polyclave-adapters/tests/worker.rs:1599`) writes a sentinel secret into the source login file. It asserts the secret is absent from the overlay, argv and env, and that the link is a symlink.

### 2. Overlay, user patch layering and user home: PASS

- The overlay always starts with `- id: credentials\n  disabled: false\n` (`dsh.rs:75`). It no longer errors when both `mcp` and `model` are `None`.
- Three call sites use the overlay:
  - Worker: `dsh_worker_from`, `dsh.rs:159-190`.
  - Hub: `crates/polyclave-hub/src/cli_provider.rs:481`.
  - PR Gate reviewer: `bins/polyclaved/src/hub_api.rs:403`. It now always writes an overlay for dsh, including the `default` model case.
- The user patch is only added when `is_file()` is true (`dsh.rs:54-57`).
  - It is placed before the overlay in all three argv builders: `dsh.rs:174-180`, `cli_provider.rs:179-185` and `hub_api.rs:619-626`.
  - Because the overlay is last, it wins over any user patch that disables `credentials`.
- The user home is `DSH_HOME` if set and non-empty, else `~/.dsh` (`lib.rs:184-187`, `lib.rs:192`). Treating an empty `DSH_HOME` as unset is a small addition beyond the spec and is reasonable.
- Nothing writes to the user's files. The user patch is passed by path only. The overlay is written under the state `tmp` directory with `write_private_file`.

### 3. Model parsing: PASS

- `dsh_split_provider_model` (`dsh.rs:37-51`) first runs `dsh_model_override`, which trims and drops empty and `default` values. It then uses `split_once('/')`, so only the first `/` splits.
  - `nvidia/z-ai/glm-5.3-flash` becomes `("nvidia", "z-ai/glm-5.3-flash")`.
  - No `/` gives `deepseek-official`.
  - Empty, whitespace and `default` give no model entry. The Worker, Hub and one-shot call sites all filter through `dsh_model_override` first.
- Injection safety:
  - The model ID goes through `yaml_quote`, which is `serde_json::to_string`. That is a valid YAML double-quoted scalar and escapes newlines and quotes.
  - The provider is emitted bare only if it is ASCII alphanumeric, `-`, `_` or `.`. Otherwise it is JSON-quoted. Control characters are rejected (`dsh.rs:20-32`).
  - A crafted string therefore cannot add overlay keys or lines.
- Tests: `dsh_split_provider_model_handles_provider_slash_and_default_cases` (`tests/worker.rs:1572`) and the escaping test at `tests/worker.rs:1453`.

### 4. No secrets in argv, env, logs or events; lifecycle unchanged: PASS

- The MCP bearer is still only in the `0600` overlay file (`Authorization` header, `dsh.rs:99`).
- The Worker env still has no token. `DSH_HOME` and `DSH_PERMISSION_MODE` are the only vendor entries (`dsh.rs:182-184`).
- The Hub path comment and env (`cli_provider.rs:517-523`) are unchanged.
- The one-shot reviewer test still checks `HAS_TOKEN=none`.
- Overlay creation, the `Cleanup` guard and `KillReviewOnDrop` are untouched. The one-shot reviewer test still asserts the `tmp` directory is empty after each run.

### 5. Test changes: PASS, recorded and within hard rule 2

- The `PLAN-ISSUES.md` entry lists all 9 changed pre-existing tests with old and new assertions. I checked the diff and it matches.
- Every change is one of the shapes rule 2 allows: file list, `--patch` argument list, or overlay contents.
- No test is skipped, ignored or deleted. No fixed sleeps were added. A search of the diff for `sleep` and `#[ignore]` found nothing.
- The old `render_dsh_patch_yaml(None, None)` returning `Err(Error::Invalid)` became `Ok(credentials-only)`. This is a deliberate behaviour change that follows from decision 20, and it is recorded.
- The one-shot test comment "Default model runs without `--patch`" was replaced by stronger checks: credentials present, no `agent-default-model`, no `mcp-polyclave`.
- Coverage was added for the user-patch layering and its absence, the symlink, the first-`/` split, and argv and env secret checks.

## Notes

1. **Minor (parsing edge case).** `dsh_split_provider_model` returns `None` for `a/` or `/b`. `render_dsh_patch_yaml` turns that into `Err(Error::Invalid)` (`dsh.rs:77-79`). The Worker is then refused (`dsh.rs:164`) and the Hub maps it to `Error::Profile` (`cli_provider.rs:481`). This is safe and arguably right, but the checklist wording "empty means no entry" does not cover malformed input. Worth stating the intended behaviour in the spec.
2. **Minor (test gap).** There is no test for the `DSH_HOME` env fallback path. The tests only use the explicit-home variants (`dsh_worker_from`, `dsh_user_headless_patch_from`). `default_vendor_source` and `dsh_user_home` (`lib.rs:184-192`), including the empty-value filter, are untested.
3. **Minor (test gap).** There is no test that a missing `.credentials.yaml` source leaves no link, or removes a stale one. Reading `sync_isolated_entry` (`lib.rs:328-332`), the behaviour is correct.
4. **Nit.** `yaml_provider` (`dsh.rs:20-32`) leaves provider names such as `true`, `null`, `yes` or `123` unquoted. YAML would read them as non-strings. Always quoting the provider, as is done for the model, would remove the risk. It is not an injection issue.
5. **Nit.** `dsh_args_with_patch` is kept as a wrapper around `dsh_args_with_patches`. That is fine for compatibility.
