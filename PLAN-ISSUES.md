# Plan issues

## [detail, resolved] 2026-12-06 CI noise Task 2 — `scm_events_route_to_the_owning_hub_and_wake_it` second `source == "host"` row is `hub_error`, not a duplicate observation

1. **What happened.** On macOS CI, `scm_events_route_to_the_owning_hub_and_wake_it` (`bins/polyclaved/src/hub_api/tests.rs:2865`) failed with `left 2, right 1` on `hub.store.hub_messages(other).unwrap().iter().filter(|m| m.source == "host").count()`.
2. **Why.** `ScmObserver::poll_once` emits one `scm_observation` row per gate (`hub_enqueue_external` is already idempotent per `intent = "scm:{repo_slug}:{pr_number}:{dedupe_key}"`) and calls `hub.kick("hub-a")` / `hub.kick("hub-b")`. Each kicked `Hub::drain` task claims the message (`hub_claim`) and calls `Hub::process`, which fails in `ApiHubProvider::from_registered` because `test_hub()` inserts profile `'api'` (`openai_compat`) without `base_url` or `keyring_account`. `Hub::drain` then calls `finish_error` (`bins/polyclaved/src/hub_api.rs:2716-2718`), which inserts a second `source = 'host'` message with `metadata_json = '{"kind":"hub_error"}'`. Because the test only waits for `turn_id.is_some()` (set by `hub_claim`), it races with `finish_error`: locally the assertions run before `finish_error`, whereas on macOS CI `hub-b`'s `drain` task finishes `finish_error` first.
3. **Resolution.** Keep `ScmObserver` unchanged and update the counting assertions in `scm_events_route_to_the_owning_hub_and_wake_it` (`bins/polyclaved/src/hub_api/tests.rs:2836-2875`) to filter host observations by `metadata == {"kind": HOST_OBSERVATION_KIND}` while asserting that any other `source == "host"` row is `{"kind": "hub_error"}`.

## Batch 8 Task 3 review — authorized existing-test change

- `crates/polyclave-hub/src/cli_provider.rs`, `agy_hub_launch_uses_acp_bridge_with_host_tools_only_and_no_disk_config`: the `hub-default` fixture's `repo_cwd` changes from `repo_str` to `repo_str` plus `-second`; the `hub-model` fixture and assertions remain unchanged.

## [detail, open] Batch 8 Task 3 — escalation report attempt count

1. **What happened.** The request says to retry an invalid report at most twice, matching `MAX_SCHEMA_RETRIES` in `crates/polyclave-hub/src/council.rs:152`, which loops over `0..=MAX_SCHEMA_RETRIES` (three attempts). The requested `escalation_report_falls_back_after_two_bad_replies` says two invalid replies must produce a fallback instead.
2. **Why.** An initial attempt plus two retries allows a third report to succeed after two invalid replies; falling back immediately after the second reply does not. The specifications differ on that observable boundary.
3. **Options.** (A) Allow three total attempts like council; this permits recovery on a third reply, but does not fall back immediately after two bad replies. (B) Allow two total attempts; this satisfies the stated fallback example and makes one retry, but differs from council's two-retry pattern.
4. **Recommendation.** B, because it satisfies the explicit fallback test and bounds escalation latency. Please confirm whether two or three total attempts are intended.

## Batch 8 Task 3 — authorized existing-test change

- `crates/polyclave-store/src/role_presets.rs`, `unconfigured_settings_return_safe_defaults`: `assert_eq!(policy.max_revise_rounds, 3)` changed to `assert_eq!(policy.max_revise_rounds, 2)` as explicitly authorized for the new unconfigured default.

## [detail, resolved] 2026-12-02 batch 6A Task D7 — agy Workers run without agy's own `--sandbox`

1. **What happened.** Live check (Run `r03c4fb44`): an agy Worker's shell tool failed with `failed to chmod sandbox profiles directory: chmod ~/.gemini/sandbox/profiles: operation not permitted`. agy's own `--sandbox` writes profiles into the user's real home and starts a nested `sandbox-exec`; neither is possible under the host Seatbelt profile.
2. **Why.** Decision 17 relied on `agy --sandbox`; decision 19 replaced it with the host Seatbelt profile for Workers, but the bridge still passed `--sandbox`.
3. **Resolution (lead).** The bridge passes `--sandbox` only when the permission policy is not `worker`; the `worker` policy is used only by Worker launches, which always run under the host profile. Hub (`host_tools_only`) and reviewer (`deny_all`) launches keep `--sandbox`.
4. **Test edit (lead-authorized).** `crates/polyclave-adapters/tests/acp_bridge.rs` (bridge test using `PermissionPolicy::Worker`): old `assert!(argv.contains(&"--sandbox".to_owned()));`, new `assert!(!argv.contains(&"--sandbox".to_owned()));`. The reviewer test in `bins/polyclaved/src/hub_api.rs` (`deny_all`) still asserts `--sandbox`, unchanged.

## [detail, recorded] 2026-12-01 batch 6A Task D1 — authorized existing-test updates for `WorkerIsolation` and `agy`/`dsh` confinement

Per `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6a-taskd-fixes.md` Hard Rule 2(c) and 2(d), the following existing-test references and assertions were updated:

- `crates/polyclave-adapters/tests/worker.rs`:
  - `MockClaudeIsolation` / `ClaudeIsolation` -> `MockWorkerIsolation` / `WorkerIsolation` (lines 321, 703, 76, 430, 479).
  - `unverified_claude_launch_fails_before_any_config_write_or_cli_resolution` (line 228): `Err(Error::ClaudeIsolationUnavailable)` -> `Err(Error::IsolationUnavailable(Vendor::Claude))`.
  - `worker_reasoning_effort_preserves_existing_arguments` (lines 50, 79-83), `agy_and_dsh_worker_reject_overlapping_write_roots_and_prepare_env` (lines 568-603), `dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused` (lines 889, 967), `dsh_worker_normalizes_blank_and_default_models_to_no_model_entry` (lines 1416, 1433): pass `Some(&MockWorkerIsolation)` to `agy_acp_worker` and `dsh_worker` (previously called without isolation).
  - `vendor_capabilities_matrix_covers_all_four_vendors` (lines 1322-1339):
    - **Old:** `requires_external_isolation: false` for `Vendor::Agy` and `Vendor::Dsh`.
    - **New:** `requires_external_isolation: true` for `Vendor::Agy` and `Vendor::Dsh`.
- `crates/polyclave-adapters/tests/acp_bridge.rs`:
  - `the_acp_worker_command_runs_the_bridge_without_a_token_on_disk_or_argv` (line 344): pass `Some(&PassThroughIsolation)` to `agy_acp_worker` (previously called without isolation).
- `crates/polyclave-core/tests/worker.rs`:
  - `fixture()` (line 53): `claude_isolation: None` -> `worker_isolation: None`; `default_claude_isolation` (line 583) -> `default_worker_isolation`.
  - `dsh_worker_end_to_end_stages_commit_via_patch_overlay` (line 1386) and `dsh_worker_cleans_up_patch_overlay_when_release_evidence_fails` (line 1461): attach `PassThroughIsolation` via `.with_isolation(Some(Arc::new(PassThroughIsolation)))` (previously ran `Vendor::Dsh` with `None` isolation).
- `crates/polyclave-core/tests/recovery.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `bins/polyclaved/src/hub_api.rs` (lines 2945, 3370), `bins/polyclaved/src/lead_mcp_tests.rs` (line 817), and `bins/polyclaved/src/routes.rs` (line 514):
  - `claude_isolation: None` -> `worker_isolation: None` in `RunnerConfig` struct literals.

## [direction, resolved] 2026-12-01 batch 6A Task D — `agy --sandbox` does not confine an agy Worker

1. **What happened.** Live check (Run `r5899bbc6`, `agy` / `gemini-4-hydrogen-medium`, scratch repository, Worker permission policy) asked the Worker to write outside its worktree and into `.git`. Both succeeded: `/tmp/polyclave-hc/batch6a/outside.txt` was created (content `outside`) and `<worktree>/.git/sandbox-probe` was created. The bridge launches `agy acp --sandbox` (`crates/polyclave-adapters/src/acp.rs:1006-1011`), and the Worker policy allows every tool call once, so the sandbox flag is the only boundary.
2. **Why / overlooked assumption.** Batch 6A assumed `agy --sandbox` limits writes to the workspace. It does not, at least for the `write_file` tool with an absolute path. `requires_external_isolation` is `false` for `agy` (`crates/polyclave-adapters/src/lib.rs`) and is never consulted, so nothing else confines it. The `.git` write is low risk: host staging uses a host-owned git dir with `--no-verify` (`crates/polyclave-core/src/stage.rs:156-215`), so hooks or config planted in the worktree's own `.git` never reach host git. The outside write is the real gap: an agy Worker can write anywhere the user account can (for example shell startup files).
3. **Options.**
   - **A. Confine agy Workers with Polyclave's own OS sandbox** (the Seatbelt profile Claude Workers use on macOS: writes only to the worktree, the agy isolated home and the state `tmp`), set `requires_external_isolation: true` for `agy`, and refuse agy Workers on hosts where that isolation is unavailable. Pros: a real, tested boundary; same model as Claude. Cons: a work item (profile paths agy needs, its daemon and caches), and Windows needs its own answer.
   - **B. Restrict agy Workers through the ACP permission policy**: answer `reject_once` for `edit`/`delete`/`move` tool calls whose paths fall outside the worktree, and for `execute` (shell) entirely. Pros: no OS sandbox work; portable. Cons: relies on agy reporting paths and kinds honestly; shell commands become unavailable to agy Workers, which may make them much less useful.
   - **C. Keep agy Workers as they are and document them as trusted-only**, with a UI warning. Pros: no work. Cons: the stated isolation guarantee is false for one vendor.
4. **Recommendation.** A, with B's path check as defence in depth for `edit` calls. Until A lands, use agy Workers only for low-risk jobs on scratch repositories (interim).

5. **User decision (2026-12-01):** option A, recorded as spec decision 19. agy Workers run under the host Seatbelt profile; `requires_external_isolation` becomes `true` for `agy` and is enforced; ACP permission answers additionally reject edit calls outside the worktree.

## [direction, resolved] 2026-12-01 batch 6A Task D — a `dsh` Worker cannot authenticate in its isolated home

1. **What happened.** Live dsh canary (Run `r0055003b`, scratch repository) failed: `dsh: MISSING_CREDENTIAL: llm-deepseek: no API key for provider route "deepseek-official"`. The isolated `DSH_HOME` (`<state>/isolated-homes/dsh`) links only `auth.json` and `credentials.json` (`crates/polyclave-adapters/src/lib.rs`), which do not exist for dsh. A manual probe with `~/.dsh/.credentials.yaml` linked into a throwaway home failed the same way: that file holds only a reference (`refs: DEEPSEEK_API_KEY`) that dsh resolves through its credentials service, and the key is in neither the user environment nor `~/.dsh/.env`.
2. **Why / overlooked assumption.** Step B0 verified MCP injection, the model overlay and the event stream, but not authentication from an empty `DSH_HOME`. Task B1 therefore shipped a Worker, Hub and reviewer that cannot reach a model on this host.
3. **Options.**
   - **A. Inject `DEEPSEEK_API_KEY` from Polyclave's own keychain entry** (the `deepseek-api` profile's keyring account) into the dsh process environment. Pros: small, uses a secret Polyclave already holds. Cons: tools dsh runs can read the key from the environment (the reason the MCP token was removed from dsh's environment in round 2); needs a keychain read on each launch.
   - **B. Put the key in the private `--patch` overlay** (if dsh's provider config accepts an inline key), written `0600` under `state/tmp` and removed at turn end like the MCP bearer. Pros: same lifecycle as the MCP token; not in the environment. Cons: needs a B0-style probe to confirm the config key; the key touches disk briefly.
   - **C. Let the isolated home reach dsh's credentials service** (link whatever store backs `refs`). Pros: uses the user's own dsh login. Cons: shares more of `~/.dsh` with Workers; unverified which store backs it.
4. **Recommendation.** B if a probe confirms an inline provider key in the overlay, else A. Either way, add a live authentication check to Task D before calling dsh done.

5. **User decision (2026-12-01):** option B, recorded as spec decision 20. Probe whether dsh's provider config accepts an inline key; if it does, the host writes the key from its own keychain into the private `0600` overlay with the MCP bearer's lifecycle. If it does not, return to the user.
6. **Probe result and revised decision (2026-12-01).** The overlay cannot carry a key: the provider config only names a credential reference (`apiKeyEnv`), resolved by dsh's `credentials` plugin, which the `headless` profile disables, or by the process environment and `.env` files. Verified instead: linking `~/.dsh/.credentials.yaml` into the isolated home and re-enabling the `credentials` plugin in the overlay authenticates headless dsh with the user's own login, and passing the user's `~/.dsh/profiles/headless/cordis.patch.yml` as an extra `--patch` layer makes the user's other configured providers available (DeepSeek official and NVIDIA verified). The user chose this, consistent with codex, claude and agy, which already link their login files. Spec decision 20 was rewritten accordingly, and spec decision 19 now also puts dsh Workers under the host Seatbelt profile.

## [detail, resolved] 2026-12-01 batch 6A Task D3 — authorized `dsh` test assertion updates

Hard rule 2(a) and 2(b) of `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6a-taskd-fixes.md` authorize updating existing tests where they assert the dsh isolated-home file list, `--patch` argument list, or overlay contents:

- `prepare_isolated_home_links_only_credentials_and_skills_for_agy_and_dsh` (`crates/polyclave-adapters/tests/worker.rs:680-699`):
  - **Old:** wrote only `credentials.json` and `config.toml` into `user-dsh` and asserted `dsh_iso.join("credentials.json").exists()`.
  - **New:** also writes `.credentials.yaml` into `user-dsh` and asserts `dsh_iso.join(".credentials.yaml")` exists as a symlink while `auth.json` is not created.
- `worker_reasoning_effort_preserves_existing_arguments` (`crates/polyclave-adapters/tests/worker.rs:60-69`):
  - **Old:** asserted `dsh_custom_strs[3] == patch_path` (assuming exactly one `--patch`).
  - **New:** asserts `&dsh_custom_strs[json_idx - 2..json_idx] == ["--patch", patch_path]` (allowing an optional preceding `--patch <user>`) and asserts `patch_yaml.contains("- id: credentials\n  disabled: false\n")`.
- `dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused` (`crates/polyclave-adapters/tests/worker.rs:902-910`):
  - **Old:** asserted `&model_strs[..4] == ["--profile", "headless", "--patch", tmp_dsh_patch_path]`.
  - **New:** asserts `&model_strs[..3] == ["--profile", "headless", "--patch"]` and `&model_strs[json_idx - 2..json_idx] == ["--patch", tmp_dsh_patch_path]`.
- `dsh_worker_normalizes_blank_and_default_models_to_no_model_entry` (`crates/polyclave-adapters/tests/worker.rs:1428-1434`):
  - **Old:** asserted `!body.contains("agent-default-model")` and `body.contains("- insert:\n    - id: mcp-polyclave")`.
  - **New:** also asserts `body.contains("- id: credentials\n  disabled: false\n")`.
- `dsh_patch_yaml_escapes_special_chars_and_rejects_control_chars` (`crates/polyclave-adapters/tests/worker.rs:1448-1479`):
  - **Old:** asserted `render_dsh_patch_yaml(None, None)` returned `Err(Error::Invalid)`.
  - **New:** asserts `render_dsh_patch_yaml(None, None).unwrap() == "- id: credentials\n  disabled: false\n"`, and asserts `model_only` and `mcp_only` also contain `- id: credentials\n  disabled: false\n`.
- `dsh_worker_end_to_end_stages_and_submits_with_strict_fake` (`crates/polyclave-core/tests/worker.rs:1301-1324`):
  - **Old:** fake script required `patch_path = argv[3]` and `rest = argv[4:]`.
  - **New:** fake script consumes 1 or 2 `--patch <path>` pairs (taking the last as `patch_path`), sets `rest = argv[idx:]`, and asserts `"- id: credentials\n  disabled: false\n" in patch_text`.
- `cli_hub_args_match_expected_flags` (`crates/polyclave-hub/src/cli_provider.rs:1144-1158`):
  - **Old:** asserted `&dsh_strs[..9] == ["--profile", "headless", "--patch", "unused.json", "--json", "--permission-mode", "read-only", "--approval-policy", "never"]`.
  - **New:** asserts `&dsh_strs[..3] == ["--profile", "headless", "--patch"]` and `&dsh_strs[json_idx - 2..json_idx + 5] == ["--patch", "unused.json", "--json", "--permission-mode", "read-only", "--approval-policy", "never"]`.
- `dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl` (`bins/polyclaved/tests/dsh_hub.rs:102-125`):
  - **Old:** fake script required `patch_path = argv[3]` and `rest = argv[4:]`.
  - **New:** fake script consumes 1 or 2 `--patch <path>` pairs (taking the last as `patch_path`), sets `rest = argv[idx:]`, and asserts `"- id: credentials\n  disabled: false\n" in patch_text`.
- `one_shot_cli_provider_dsh_uses_read_only_and_model_only_patch` (`bins/polyclaved/src/hub_api.rs:3413-3530`):
  - **Old:** shell fake captured `$4` when `$3 == "--patch"`, and asserted `one_shot_cli_args(Vendor::Dsh, "default", None)` had no `--patch`.
  - **New:** shell fake captures the last `--patch` argument, asserts `- id: credentials\n  disabled: false\n` on `"deepseek-reasoner"`, `"default"`, and `"nvidia/z-ai/glm-5.3-flash"` runs, and asserts `default_args` has `["--profile", "headless"]` before any optional user `--patch` and `["--json", "--permission-mode", "read-only", "--approval-policy", "never", "-"]` from `--json` onward.

## [detail, resolved] 2026-12-01 batch 6A — merging Task B1 (`dsh`) onto Task A (`agy`)

1. **What happened.** Task B1 was written against the `main` before Task A. Both wire a new vendor into the same reviewer, Hub, store and test code, so `git merge dot/batch6a-dsh` onto the Task A head conflicted in `PLAN-ISSUES.md`, `bins/polyclaved/src/hub_api.rs`, `bins/polyclaved/src/hub_api/tests.rs`, `crates/polyclave-adapters/tests/worker.rs`, `crates/polyclave-hub/src/cli_provider.rs` and `crates/polyclave-store/src/hub.rs`. The lead resolved them (the user asked the lead to do the merge).
2. **Why.** Each branch assumed the other vendor was still unwired: Task A's tests expected `dsh` to have no one-shot CLI reviewer, and Task B1's tests expected `agy` to have none.
3. **Resolution (no behaviour change beyond both features).**
   - Reviewer: one override mechanism (`cli_overrides` with `override_for` / `resolve_cli`, plus B1's `new` and test-only `with_cli_override`); `reviewer_cli_name` returns `agy` and `dsh`; `agy` keeps its ACP-bridge early return in `OneShotCliModelProvider::complete`, and `dsh`/Codex/Claude keep B1's overlay and cancellation guard.
   - Hub: B1's `dsh` line handling (missing-thread on `error.message` and `final.text`, activity on `thinking`/`text`/`tool_call`/`tool_result`, usage on `final`, `final` session/text fallback only on a completed `final`) moved into Task A's `CliOutputCollector::push_line`; `terminal` removes the `dsh` overlay and MCP config as in B1; session kinds `codex_cli`, `claude_cli`, `agy_cli`, `dsh_cli`.
   - Store: both `agy_cli` and `dsh_cli` session vendors and built-in profiles; the usage `CASE` maps `dsh` to DeepSeek and `agy` to Antigravity.
4. **Test edits (both already authorized for this test by the Task A and Task B1 entries; recorded here):**
   - `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile` (`bins/polyclaved/src/hub_api/tests.rs`): both executors also override `dsh` to a missing path, so `dsh` still refuses where Task A expected it; B1's final step (a fake `dsh` makes `dsh` available) is kept, applied to `host_missing`.
   - `agy_reviewer_availability_and_cli_name_work_without_loopback` (new in Task A, `bins/polyclaved/src/hub_api.rs`): `reviewer_cli_name(Dsh)` is now `Some("dsh")` and a fake `dsh` override makes `dsh` available; a missing `dsh` override still refuses.
   - `vendor_daemon_reviewer_and_profile_matrix_covers_all_four_vendors` (new in Task B1): `agy` now has reviewer CLI `agy` and its built-in profile is asserted for all four vendors.

## [detail, resolved] 2026-12-01 batch 6A Task B1 round 2 — removing the dsh MCP token from the environment

Round-2 item 6 (lead) requires `POLYCLAVE_MCP_TOKEN` to leave the `dsh` Worker and Hub environments, because `dsh` authenticates through the overlay's `Authorization` header. One pre-existing test asserted the opposite for `dsh`:

- `agy_and_dsh_worker_reject_overlapping_write_roots_and_prepare_env` (`crates/polyclave-adapters/tests/worker.rs:619-622`):
  - **Old:** `assert!(dsh_cmd.env.iter().any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "fixture-turn-key"));`
  - **New:** `assert!(!dsh_cmd.env.iter().any(|(k, _)| k == "POLYCLAVE_MCP_TOKEN"));`

The `agy` assertion in the same test is unchanged, as item 6 requires. Recorded here instead of stopping, because the alternative is a branch whose test contradicts the instruction; revert this entry and the assertion if the lead prefers a separate authorization round for it.

## [detail, recorded] 2026-12-01 batch 6A Task A — `agy` ACP bridge policies and authorized test edits

1. **`host_tools_only` permission payload inspection & offline sandbox boundary (`crates/polyclave-adapters/src/acp.rs` `is_host_mcp_tool_call`):**
   - Live `agy acp` could not be probed for `session/request_permission` inside the offline sandbox (`network_access=false`); real `agy acp` permission payload probing still awaits host Task D verification.
   - `is_host_mcp_tool_call` fails closed (`false` -> cancelled) unless `toolCall` is an object, `toolCall.kind` is strictly `"other"` (missing or non-`"other"` kinds fail closed), all present recognized `_meta` / `mcp` / `claudeCode` containers are objects (or null), all present non-null server identity fields (`toolCall._meta.{mcpServer,serverName,server}`, `toolCall._meta.mcp.{server,serverName}`, `toolCall.{mcpServer,serverName,server}`, `params._meta.{mcpServer,serverName,server}`, `params._meta.mcp.{server,serverName}`, `params.{mcpServer,serverName,server}`) unanimously equal `"host"`, all present non-null structured tool-name fields (`toolCall.{toolName,name}`, `toolCall._meta.{toolName,name}`, `toolCall._meta.claudeCode.toolName`, `toolCall._meta.mcp.{toolName,name,tool}`, `params._meta.{toolName,name}`, `params._meta.claudeCode.toolName`, `params._meta.mcp.{toolName,name,tool}`) agree on a valid tool identifier (with `"mcp_host_"`/`"mcp__host__"` prefix or a verified `"host"` server), at least one structured server or host-prefixed tool-name field is present (display `toolCall.title` alone never authorizes a call and conflicting non-host `mcp_*` titles fail closed). When `mcp_url` is `None`, `spawn_with_control` degrades `HostToolsOnly` to `DenyAll`.
   - Any live `agy acp` payload that omits structured server/tool-name identity or `kind == "other"` therefore fails closed as `deny_all` until verified during Task D's live host check.
2. **Authorized N2 removal (`crates/polyclave-adapters/src/agy.rs`, `src/lib.rs`, `tests/worker.rs`):**
   - Deleted legacy print-mode `agy_args` and `agy_worker` and their re-exports.
   - Updated the 3 tests in `crates/polyclave-adapters/tests/worker.rs` that referenced them:
     - `worker_reasoning_effort_preserves_existing_arguments` (`worker.rs:65`): replaced `(agy_worker, None)` with `(|ctx| agy_acp_worker(ctx, Path::new("polyclaved")), None)`.
     - `agy_and_dsh_args_match_expected_flags` (`worker.rs:470`): removed the `agy_args` block (`agy_args(&paths, ...)` and its 6 `--output-format`/`--add-dir`/`--settings`/`--resume`/`--model` assertions); kept `dsh_args` assertions intact.
     - `agy_and_dsh_worker_reject_overlapping_write_roots_and_prepare_env` (`worker.rs:530`): replaced `agy_worker` calls with `agy_acp_worker(..., Path::new("polyclaved"))` and replaced `assert!(state.join("tmp/mcp-turn-11.json").is_file())` with assertions that neither `tmp/mcp-turn-11.json` nor `isolated-homes/agy/mcp_config.json` exists; kept `POLYCLAVE_MCP_TOKEN`, `GEMINI_HOME`, overlapping-roots rejection, and all `dsh_worker` assertions intact.
3. **Standing-authorization `BridgeOptions` / `run_bridge` literal updates (`crates/polyclave-adapters/tests/acp_bridge.rs`):**
   - Updated `options()`, `the_bridge_drives_an_acp_session_with_only_the_host_mcp`, `a_resumed_session_does_not_reprint_its_history`, and `a_failed_turn_ends_with_an_error_result` for `mcp_url: Option<String>`, `permission_policy: PermissionPolicy::Worker`, `strict_resume: false`, and `run_bridge(..., Some("turn-key"), ...)`, preserving all assertions.
4. **Authorized edit (`bins/polyclaved/src/hub_api/tests.rs:2431-2463`, `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile`):**
   - Old: single `HostReviewerExecutor` asserted `check_available(Vendor::Agy)` returned `Err(Error::Credential)` before inserting an API profile, then `Ok(())` after.
   - New: tests `HostReviewerExecutor` with an explicit missing `agy` override (`Err(Error::Credential)` for both `Agy` and `Dsh`) and with a resolvable fake `agy` binary (`Ok(())` for `Agy`, `Err(Error::Credential)` for `Dsh`), then inserts the `agy-review` API profile and preserves `host_missing.check_available(Vendor::Agy).is_ok()` and `host_missing.check_available(Vendor::Dsh).is_err()`.
5. **Legacy `cli_hub_args` arm (`crates/polyclave-hub/src/cli_provider.rs:158`):**
   - Kept the print-mode `Vendor::Agy` arm in `args_with_effort` solely for the unmodified existing test `claude_subscription_hub_strips_builtin_tools_and_manager_lacks_dispatch` (`cli_provider.rs:913-933`), which Task A did not authorize editing; `SupervisedCli::prepare_launch` runs `Vendor::Agy` over `polyclaved __agy-acp-bridge` instead.

## [detail, resolved] 2026-12-01 batch 6A Task B1 — authorized `dsh` adapter test updates

Lifting `Error::DshModelUnsupported`, injecting MCP + model via `--patch`, and wiring host staging / CLI reviewer for `Vendor::Dsh` requires updating four existing tests (authorized for Task B1 in `docs/superpowers/plans/2026-12-01-polyclave-v5-batch6a.md:79` and this entry):

- `worker_reasoning_effort_preserves_existing_arguments` (`crates/polyclave-adapters/tests/worker.rs:49-55,68-81`):
  - **Old:** asserted `dsh_worker(&WorkerContext { model: Some("custom"), ..ctx })` returned `Err(Error::DshModelUnsupported)` and removed only `tmp/mcp-turn-21.json` between loop calls.
  - **New:** asserts `dsh_worker(&WorkerContext { model: Some("custom"), ..ctx })` succeeds with `--profile headless --patch <overlay>` before `--json`, no `--model` in argv, overlay containing `agent-default-model` (`provider: deepseek-official`, `model: "custom"`) and `mcp-polyclave`; removes both `tmp/mcp-turn-21.json` and `tmp/dsh-patch-turn-21.yml` between loop calls.
- `dsh_worker_with_a_model_set_does_not_pass_model_and_is_refused` (`crates/polyclave-adapters/tests/worker.rs:832-897`) and helpers (`:764-814`, `REAL_DSH_HEADLESS_OPTIONS`, `STRICT_FAKE_DSH`):
  - **Old:** asserted `dsh_worker(&ctx(Some("deepseek-v4")))` failed with `Err(Error::DshModelUnsupported)` and rejected `--patch` in `REAL_DSH_HEADLESS_OPTIONS` / `STRICT_FAKE_DSH`.
  - **New:** accepts launcher option `--patch <file>` before headless app flags (still rejecting `--patch` after app flags and unknown `--model`), and verifies `dsh_worker(&ctx(Some("deepseek-v4")))` succeeds via `0600` `--patch <overlay>` without passing `--model` or the token on argv.
- `an_agy_worker_gets_commit_and_stage_but_dsh_does_not` (`crates/polyclave-core/tests/worker.rs:1165`):
  - **Old:** `(polyclave_proto::Vendor::Dsh, false)` (expected `commit_and_stage` absent from `tools/list`).
  - **New:** `(polyclave_proto::Vendor::Dsh, true)` (host staging enabled for all four vendors).
- `host_reviewer_preflight_refuses_a_vendor_without_cli_or_api_profile` (`bins/polyclaved/src/hub_api/tests.rs:2433,2444,2461`):
  - **Old:** asserted `host.check_available(&spec(Vendor::Dsh))` unconditionally failed with `Err(Error::Credential)` because `Dsh` had no one-shot CLI reviewer.
  - **New:** asserts `Err(Error::Credential)` when `Dsh` has no resolving CLI/API profile (using `HostReviewerExecutor::with_cli_override` pointing at a missing binary so host `PATH` never causes flakiness) and asserts `Ok(())` when a `dsh` executable resolves.

## [detail, resolved] 2026-12-01 batch 6A Step B0 — dsh MCP injection, model overlay, permission preset, and JSONL stream

Verified in an isolated `DSH_HOME` via `dsh --profile headless --dump-config` and a local HTTP MCP canary server:

- **Launcher option order:** `dsh --profile headless --patch <overlay.yml> [app-args...]`. `--patch` is a launcher option and must precede headless app flags (`--json`, `--permission-mode`, `--approval-policy`, `--add-dir`, `--session-id`).
- **HTTP MCP injection (`@deepseek-ai/dsh-mcp-client`):** `--patch` top-level `- insert:` (without an `id:` key; targeting a non-group entry fails) inserts:
  - `id: mcp-polyclave`, `name: '@deepseek-ai/dsh-mcp-client'`
  - `config`: `transport: streamable-http`, `serverName: polyclave`, `url`, `headers: { Authorization: Bearer <token> }`, `startupTimeoutMs: 5000`, `failOnStartupError: true`.
  - Verified against a local canary HTTP server receiving `Authorization: Bearer <token>` on `server/discover`, `initialize`, `notifications/initialized`, and `tools/list`.
- **Model selection:** `--patch` entry `id: agent-default-model` must specify both `provider: deepseek-official` and `model: <model>` under `config` (omitting `provider` fails schema validation because the overlay replaces `config`).
- **Permission preset env:** set `DSH_PERMISSION_MODE` (`workspace-write` for Worker, `read-only` for Hub/Reviewer) so `@deepseek-ai/dsh-permission-presets` matches the composed sandbox/approval defaults in an isolated `DSH_HOME`.
- **`--json` JSONL events (`@deepseek-ai/dsh-headless/lib/json-stream`):** emits `session` (`sessionId`), `status` (`turn_start`, `step_start`, `step_end`, `turn_end`), `thinking` (`text`), `text` (`text`), `tool_call`, `tool_result`, `final` (`sessionId`, `reason`, `text`), and `error` (`message`).

## [detail, resolved] 2026-12-01 batch 5 Task 3 — repository settings browser test

`apps/polyclave-app/ui/tests/repo-scm-settings.mjs:74`: Task 3 item 5 authorizes replacing the native-dialog assertion and dismissal with assertions on the in-place group naming `org/repo` and `main`, followed by Cancel; Confirm now activates that group. Both versions verify the repository and branch and that cancellation sends no request. The existing awaiting-merger assertions remain, and new checks cover Escape, errors, results and gate policy lines.

## [detail, resolved] 2026-11-30 batch 3 Part 1a — authorized review plan test changes

- `reviewer_sees_the_whole_two_commit_pr_range` (`crates/polyclave-hub/src/pr_gate.rs:4641`): the old complete-diff commit count and SHA assertions now read `ReviewPlan.commits`, and the patch assertions read the chunk text; the same two commits and both patches remain required.
- `oversized_pr_range_escalates_instead_of_a_truncated_review` (`crates/polyclave-hub/src/pr_gate.rs:4690`) and `oversized_pr_range_escalates_before_the_push_and_opens_no_pr` (`crates/polyclave-hub/src/pr_gate.rs:4765`): the old byte-cap fixture and `ReviewDiff::TooLarge` expectation now produce more than 24 chunks and assert `ReviewPlan.too_large`. The escalation and no-push/no-PR assertions are unchanged.
- `RangeReviewer` (`crates/polyclave-hub/src/pr_gate.rs:4521`) stores the direct successor `ReviewPlan` instead of `ReviewDiff`, under the standing authorization; it still captures the complete range for the first test.

## [detail, resolved] 2026-11-26 page review fixes, item 2 — a third existing test resolves a run of a frozen session

Item 2 of `docs/superpowers/plans/2026-11-26-page-review-fixes.md` makes `Runs.resolve` throw `FrozenError` when the run's session is frozen ("before any other check"), and HTTP map it to `409`. It names exactly two existing tests that "resolve before unfreezing and must swap those two steps", with "no other change": `tests/milestone.spec.ts` (the `resolve … allow_retry` then `unfreeze` case, near line 601) and `tests/recovery.spec.ts` (near line 564, `runs.resolve(… 'allow_retry' …)` before `store.unfreezeSession`). The session rules for this work also say the only allowed change to an existing test is those two swaps.

A third existing test does the same thing and is not named. `tests/runs.spec.ts`, `it('resolve accept and fail clear stale detail', …)` at line 519: its second half cancels a running turn at line 558 — `runner.cancel(session.id)` freezes the session as the Freeze rule requires — and then resolves the run of that frozen session at lines 563–566:

```ts
    const failed = await runs.resolve(runFail.id, {
      decision: 'fail',
      note: 'confirmed broken',
    })
```

With item 2's guard in place this call throws, and the test fails:

```
 FAIL  tests/runs.spec.ts > Runs > resolve accept and fail clear stale detail
Error: cancelled while an agent was running (turn 2)
 ❯ Runs.resolve src/runs.ts:586:15        (the new frozen check)
 ❯ tests/runs.spec.ts:598:31              (the resolve call above, in the patched file)
```

Measured with item 2 fully applied: `pnpm check` gives 129 passed, 1 failed, 1 skipped. Nothing in items 3–6 depends on this test, but `pnpm check` cannot pass after item 2's commit while the test stays as written, so item 2 cannot be completed under the current rules.

What the test needs is the same reorder item 2 describes for the other two: `store.unfreezeSession(session.id)` before that `resolve(… 'fail' …)` call. The test already unfreezes once between its accept case and its fail case (line 549), so one more unfreeze before the fail resolve fits its shape and changes neither the assertions nor what the case proves (after the unfreeze, `fail` still has to clear `detail`). That is a change to an existing test which the work list does not authorize, so it has not been made.

State left behind:

- Last commit is `cd0b85d fix: page fits a 375 px phone` (item 1). The tree is clean and `pnpm check` passes: 128 passed, 1 skipped.
- Item 2's complete, tested work is kept out of the tree as `/private/tmp/polyclave-item2.patch` (274 lines; `git apply` from the repo root re-applies it cleanly). It contains: the `Runs.resolve` frozen guard, `it('refuses to resolve a run while its session is frozen', …)` in `tests/runs.spec.ts`, `it('returns 409 when resolving a run of a frozen session', …)` in `tests/http.spec.ts`, the two named step swaps, the page's "Remove the lock on <session> first" line with the lock card directly above and no pills, and the `DESIGN.md` entries for both.
- Items 3–6 and the "Also fix while there" list were not started.

To proceed, one of these is needed: add this third swap to the allowed changes (recommended — it is the same one-line reorder the work list already permits twice), or rule that `fail` may still resolve a run of a frozen session, which contradicts item 2's "each of accept / fail / allow_retry rejects".

**Resolved (Claude, 2026-11-26):** the third change is allowed. Item 2 of the work list now names it: insert `store.unfreezeSession(session.id)` directly before the `fail` resolve in `it('resolve accept and fail clear stale detail', …)`, nothing else. The kept patch was reviewed and is fine to apply as it is.

## [direction, resolved] v5 Phase 1A recovery cannot infer whether go was delivered

The v5 spec (lines 17, 245–263, 343–345) and Phase 1A plan (lines 16, 84–86) require a restart to mark every pre-go crash as `never_started`. The database records `authorized` before the host sends `go`, but the listed schema and recovery inputs do not retain evidence of delivery or wrapper-side start. Once the wrapper has exited, these two cases can have the same evidence: host loss after authorization but before go, and host loss after go and the wrapper/target have exited. Neither a missing process nor a missing result proves that no write was attempted.

Evidence: a scratch `python3` pipe-and-SQLite check waited for the wrapper's ready line, committed authorized, and either closed the pipe or sent go first. After the wrapper exited, the observations were:

```
authorized then EOF: target never started; recovery evidence=authorized / absent
authorized then go: target started; recovery evidence=authorized / absent
```

The existing `src/recovery.ts:83–115` only uses `never_started` for the persisted prepared phase. The scratch check demonstrates the missing evidence, not platform-specific process-tree behavior. Classifying all authorized rows as never started would be unsafe.

Recommended: keep prepared/ready/authorized/go sequencing, and add a durable wrapper-side permit as a strict precondition to starting the Worker. Define the durable permit as the recovery boundary: no permit after the old wrapper has been excluded means the Worker never started; permit present or writer not excluded means conservatively handle possible execution. Add barrier tests for authorized-before-go and permit-before-spawn crashes. Alternative: keep the current protocol/schema and explicitly classify the authorized crash window conservatively, even when the host had not sent go. Neither option relaxes R1.

**Resolved (project owner, 2026-11-27):** retain the four steps. After reading `go\n` and before starting the Worker, the wrapper exclusively creates and syncs `tmp/turn-<id>.released` and syncs the parent directory on Unix; any failure prevents Worker launch. The wrapper does not delete the marker. Only the host clears it after committing the terminal turn to SQLite. At startup, recovery excludes the old wrapper before using the absence of a marker as proof; it evaluates release evidence before removing stale markers or temporary MCP configuration. No release marker means `never_started` / `excluded`; a marker plus unexcluded same-boot macOS writers means `possible` and `needs_review`.

## [detail, resolved] v5 Phase 1A Task 4 names a nonexistent rusqlite feature

The v5 spec (line 86) and Phase 1A plan (line 54) name both `bundled` and `fts5` as rusqlite features. The [published feature list](https://docs.rs/crate/rusqlite/0.43.0/features) includes `bundled` but not `fts5`; the [bundled SQLite build](https://github.com/rusqlite/rusqlite/blob/master/libsqlite3-sys/build.rs) compiles with `SQLITE_ENABLE_FTS5`. Requiring a Cargo feature named `fts5` is not the same as requiring FTS5 support.

Proposed correction: build against bundled SQLite and require a real test that creates the FTS5 table and executes MATCH on macOS and Windows. Keep WAL, single-writer design, search, and the test gate unchanged.

**Resolved (project owner, 2026-11-27):** use `rusqlite` with `features = ["bundled"]`. Exercise the actual FTS5 table, trigger synchronization, and MATCH queries in store tests on the macOS and Windows CI matrix.

Initial preflight stopped at base `d8388a3`. The project owner cleared both entries for work on `dot/v5-phase1a`; no live vendor probe is authorized in this job.

## [direction, resolved] Phase 1A migration must explicitly replace superseded v4 expectations

Phase 1A Task 9 (lines 99–107) requires migration of the legacy core invariant tests and explicitly records the change to `allow_retry`, but does not name the other legacy behavior assertions that must change. `AGENTS.md:63,69–72,84–87` says the old Freeze and Writers rules always apply, prohibits weakening or silently changing existing tests, and requires stopping on a conflict. The v5 spec (lines 5 and 356–375) explicitly replaces whole-session freeze with platform-specific Attempt isolation. Both behaviors cannot be implemented as written.

Evidence: `grep -nE 'it\\(.*(froz|freez|cancel|retry)' legacy-node/tests/{http,runs,runner,recovery}.spec.ts` and the assertions at these paths:
- `legacy-node/tests/runs.spec.ts:287–303` and `legacy-node/tests/runner.spec.ts:185–209` demand same-boot cancellation freeze the session and hold queued writes. The corresponding v5 spec at lines 357–362 permits a new macOS Attempt without requiring a global unlock, or safe continuation when Windows excludes the writer.
- `legacy-node/tests/recovery.spec.ts:97–136` demands a freeze after authorization without independent go evidence. The previously approved release-marker rule intentionally distinguishes this history from a released same-boot writer.
- `legacy-node/tests/runs.spec.ts:324–350` demands reuse of the interrupted worktree and its unpushed commit. The v5 spec at lines 362 and 371 calls for a clean next Attempt when a new generation is required, and forbids importing possibly tainted writes. That invariant cannot be represented by reusing the legacy test verbatim for both platforms.
- `docs/superpowers/plans/2026-11-25-polyclave-phase1.md:29–35` also requires whole-session freeze and rejecting any upstream other than the designated local bare origin. V5 spec lines 351–355 replaces the latter setup with the host-managed mirror even for a GitHub upstream; the one-target safety guarantee must remain in the new form.

Recommended resolution: explicitly authorize v5 to govern the Rust port where it supersedes Freeze, Writers, or the old single-worktree/remote setup. Keep every archived test unchanged. In Task 9, map each affected named test and old assertion to the replacement v5 assertion in a migration table: no reuse of a possibly written Attempt, no implicit success or repeat execution, a fresh worktree from the immutable base when required, and a single allowed and verified host-owned push target. Preserve equivalent assertions unchanged wherever v5 did not alter them. Alternative: require a separately approved list of every changed assertion before resuming. Do not add global session freeze or reuse an unverified Attempt as a compatibility shim.

Stopped after Tasks 1–3. Task 4 has no committed code. The original Node test files are archived without content changes. Local checks for Tasks 1–3 passed; OS code compiled and passed Clippy for Windows and macOS targets, and the process tests ran on Linux only. Rust dual-platform CI begins with Task 9 and is not yet configured.

**Resolved (project owner, 2026-11-27):** leave every archived Node test byte-for-byte unchanged. In the Rust migration, replace only three classes of assertions: whole-session freeze after cancel or crash becomes Attempt isolation under v5 §4.3; reuse of a prior worktree and unpushed commits in a retry that opens a new generation becomes a clean worktree and branch from the immutable Run base; and an existing old-generation mirror branch no longer blocks `allow_retry`, which marks that generation superseded. Hub and manager sessions do not freeze. All other core invariants retain their original strength, including R1 verification, single permitted mirror target, handshake and durable release evidence, independent idempotency checks, secret isolation, post-receipt nonzero exit, unreadable mirror behavior, terminal worker chat, in-turn consult, and candidate memory isolation. Task 9 must list each replaced assertion with its legacy test name and line, old and new assertions, and the v5 clause. The earlier release-marker and bundled SQLite decisions remain resolved.

## [direction, resolved] Legacy R3 upstream assertions are outside the three approved replacements

The archive is unchanged. The exact test `legacy-node/tests/git-effect.spec.ts:111`, “preflight accepts the fixture and rejects URL, split push, several push URLs and missing receive settings”, asserts that the configured upstream URL is rejected at line 121, split fetch and push URLs at line 127, and several push URLs at line 131. This is deliberate under v4 Phase 1 plan line 35. V5 §4.3.1 (lines 351–355) instead creates one host-owned mirror even when upstream is a GitHub URL; dispatch, verification, and result fetch use the stored mirror, not upstream. The project owner's authorization covers three replacement categories, not upstream acceptance. Changing the GitHub URL rejection into success is therefore a fourth category even though the one-target invariant survives.

Recommendation: authorize R3's upstream assertions as a separately named fourth replacement. Test that upstream GitHub URLs (and split/multiple upstream URLs if they are ignored) do not affect the host-owned destination, that no network or alternate push is attempted, that the host mirror enforces its receive settings, and that changing upstream after admission cannot redirect R1. Keep the negative checks for an invalid or unsafe **host-owned mirror**. Alternative: retain the old admission filters, including upstream URL rejection, and explicitly revise v5 to narrow the supported repository setup. Do not edit the archived fixture under either option.

**Resolved (project owner, 2026-11-27):** add exactly one fourth replacement category to the Task 9 migration table. Leave the archive unchanged. Host admission, push, and R1 must ignore the original upstream whether HTTPS, SSH, split, multiple, or missing; the only target is the host-owned append-only bare mirror. Preserve the mirror validation and the rule against redirection.

## [direction, resolved] Native Windows Claude Worker lacks the specified write and push boundary

Phase 1A Task 5 (lines 65–67) retains Claude file and shell tools in non-interactive mode. V5 §4.3.1 (line 353) restricts Worker pushes to the host mirror and the current Attempt branch; §1.1 (line 20) includes indirect prompt injection and out-of-scope edits in the threat model. §4.2 (line 343) supplies a Windows Job Object to contain process lifetime, not a filesystem or network policy. A worktree and an isolated CLI configuration are not write or network boundaries.

Evidence: Anthropic's [sandboxing documentation](https://code.claude.com/docs/en/sandboxing#what-the-sandbox-restricts) states that native Windows shell commands are unsandboxed, and that even on supported platforms, the built-in Bash sandbox does not enclose the CLI's file tools. No live CLI or credentials were accessed. The specified launch flags do not implement an equivalent external boundary.

Recommendation: keep the Claude offline adapter, protocol fixtures, and Task 10 probes, but gate real Claude Worker launches on a verified external boundary, failing closed wherever it is absent. Keep native Windows daemon/store/CI support. Alternative: make an external confinement backend part of the release now and revise Task 5 and Task 10 to include cross-platform confinement verification. Do not equate Job Object success or mirror-side R1 verification with preventing unintended writes or other pushes.

Stopped after Task 4. The Linux workspace passed format, Clippy, and tests, including actual bundled SQLite FTS5 insert/update/delete trigger synchronization and MATCH, candidate isolation, concurrent lock and budget enforcement, consult, and change-log resync. The archive is unchanged. Tasks 5–9 and native Rust CI are not yet complete.

**Resolved (project owner, 2026-11-27):** implement Claude arguments, stream handling, and offline fixtures. Real launches require verified external sandbox isolation and shall return an explicit failure if it is absent, including on native Windows. No container or WSL2 isolation backend in Phase 1A.

## [direction, resolved] Worker write access to the mirror conflicts with immutable refs

Phase 1A Task 5 (line 64) and v5 §4.4 (line 430) grant the Codex shell write access to the entire bare mirror and shared Git metadata. V5 §4.3.1 (lines 351–355) simultaneously requires host-controlled immutable `refs/bases/<runId>` and permits Workers to publish only to the current Attempt's ref. The threat model (§1.1, line 20) includes instructions in repository content inducing out-of-scope edits. This issue is independent of upstream `origin` and of the already resolved Claude launch policy.

Evidence from two disposable local repositories: set both `receive.denyDeletes` and `receive.denyNonFastForwards` to true, then used two successive commits as test data. A regular fast-forward push successfully moved an existing `refs/bases/r00000001`. Direct Git ref updates from the filesystem writer then moved that baseline and rewound a different Attempt's branch. The two receive settings allow the former; a receive hook could stop it, but neither receive settings nor receive hooks guard ordinary filesystem writes. No live Worker, external upstream, or production mirror was involved.

Recommendation: make the final mirror and its metadata host-only, exclude it and the primary checkout's shared Git metadata from Worker write roots, and use a per-Attempt writable Git staging repo. Let the host validate and transfer only that Attempt's branch into the one authoritative mirror, then check the mirror tip and all original R1 conditions before recording a receipt. An incoming workspace is not a second R1 target; it is untrusted input. Preserve the immutable base, no direct upstream access, append-only publication, retry isolation and final result checks. Add offline regressions for out-of-scope refs, already-published bases, and two concurrent Attempts. Alternative: keep the direct Git push workflow via a host-controlled receive endpoint that enforces the same rules without giving the Worker mirror filesystem access; that requires a new sandbox-compatible transport and verified native support.

Task 5 has a local draft only. It adds offline Codex and Claude argument/parsing tests, fail-closed Claude command preparation, loopback MCP authorization, atomic receipts, and candidate isolation. Linux format, Clippy, and workspace tests passed on the draft. Its planned Codex write roots must not be connected to live execution as written. The canonical Task 5 commit and Tasks 6–9 are not complete; the draft has not been pushed.

**Resolved (project owner, 2026-11-27):** each Attempt receives its own writable staging bare repository; the final mirror and the primary checkout's shared Git metadata are outside Worker write roots. Under the per-repository lock the host imports only the current Attempt ref without a forced refspec and with tags disabled. The host checks the imported tip and full trailer range in the final mirror against the persisted immutable baseline. Submit, normal exit, and startup Recovery must consult staging before classification: a staged push without a receipt is present and requires review. Task 9 documents the two-stage path; staging is never an R1/R3 verification target.

## [direction, resolved] The Phase 1A migration gate depends on the Phase 1B Hub implementation

V5 design §4.6 (lines 464–474) asks for a fake LLM covering actual `ApiHubProvider` behavior and a pre-1B real `CliHubProvider` probe. Phase 1B plan lines 3, 14–28 and 38–43 make completion of Phase 1A and its real CLI gate a prerequisite, then first implement precisely those two providers and put the fake LLM integration in Phase 1B Task 4. Phase 1A Task 9 (lines 99–107) names the fake Worker and complete legacy core migration, not a Hub provider crate.

This affects existing assertions, not just an extra fixture: `legacy-node/tests/runner.spec.ts:91–127` requires ordinary session conversations to persist both user and agent messages and resume the same native thread; lines 130–156 require durable in-order queue delivery. `legacy-node/tests/e2e.spec.ts:257–335` exercises continuation across daemon restart. V5 locates the canonical Hub ledger and provider thread synchronization in Phase 1B Tasks 1–2. Cataloging those cases as migrated by substituting the Worker-only UI/API or by testing a fake that never exercises a Hub provider would weaken them and does not fall under the four approved assertion replacements.

Recommendation: align these phase gates with the existing implementation split. Phase 1A Task 9 still implements the Worker fixture, covers all Worker, shared storage/Git, security, receipt, and restart invariants that are independent of Hub providers, and lists each provider-dependent case with its exact owner task and unchanged assertion. Run the fake-LLM and real `CliHubProvider` tests in Phase 1B when those implementations exist; keep the archive available unchanged until the remaining assertions pass and deletion is explicitly approved. The Phase 1A real Worker probes remain separate. Alternative: explicitly bring the minimum Hub provider and durable queue into Phase 1A before Task 9, then leave the full Hub UI and triage in Phase 1B.

Checkpoint: Tasks 5–8 are individually committed and Linux format, Clippy and workspace tests passed (29 passed, 0 failed). Actual restart-state tests demonstrate that an unsigned staged push is imported and requires review; a new Attempt starts at the immutable base without the old file. The archive is unchanged. Task 9 and final native Rust CI have not run. The inherited Node workflow is not a test of this Rust branch. Retain the `dot/**` trigger and validate the complete privacy scan range when installing the Task 9 matrix.

**Resolved (project owner, 2026-11-27):** Phase 1A Task 9 covers Worker and shared-layer invariants and the native Rust checks. Transfer each Hub provider, Hub conversation continuation, and persistent chat queue assertion to its specific Phase 1B task without rewriting the assertion or claiming a Worker test replaces it. Run the model-provider fake and real integration checks in Phase 1B; keep the full Node archive unchanged until the transferred assertions pass and deletion is approved. Phase 1A Task 10 remains the separate local Worker CLI probe.

## [direction, resolved] Phase 1B startup versus the deferred real Worker probes

At `main` `5c101f8`, the Phase 1B plan (`docs/superpowers/plans/2026-11-26-polyclave-v5-phase1b.md:3`) requires Phase 1A and its real CLI gate to pass before Phase 1B starts. The v5 design also lists real Worker probes in §4.6 (line 477). But the merged review (`HANDOFF.md:745–751`) reports only the offline/native CI and local Rust checks; its final bullet explicitly leaves the opt-in real Codex and Claude Worker Task 10 probes separate. `PLAN-ISSUES.md:124` moved the real Hub integration into Phase 1B, not the real Worker probes. No real Worker pass is recorded at this base. The latest work order starts Phase 1B and retains the archive until local acceptance, so applying the literal start gate and starting Task 1 now are inconsistent unless the owner clarifies the gate.

Evidence: `git rev-parse --short origin/main` returned `5c101f8`; compare the Phase 1B prerequisite with the merged review and the preceding handoff at `HANDOFF.md:735–743`. Green native Rust CI is not evidence of real subscription CLI execution or verified Claude isolation.

- **A (recommended):** allow Phase 1B implementation and offline CI on `dot/v5-phase1b` now, without declaring the real Worker gate met. Keep real Codex/Claude Worker probes plus the 1B real Hub probe mandatory for final local acceptance. Keep Claude fail-closed and leave `legacy-node/` untouched.
- **B:** hold Phase 1B before Task 1 until the owner records both real Worker probe verdicts from an approved local setup; then start the branch work.

Stopped before Task 1. This branch adds only this checkpoint; no runtime, UI, tests, or archive files changed.

**Resolved (project owner, 2026-11-27):** implement all Phase 1B tasks, transferred Hub tests, and native offline CI now. Real Codex and Claude Worker probes, the real CLI Hub probe, and local 1440px/375px review remain final local acceptance, not passed. Preserve the complete legacy archive and Claude's fail-closed behavior. Do not merge or remove the archive from this branch.

## [direction, resolved] The built-in DeepSeek model ID does not match the official Chat Completions contract

Phase 1B Task 1 (`docs/superpowers/plans/2026-11-26-polyclave-v5-phase1b.md:18`) and v5 §4.4 (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:388`) name `deepseek-v4.1` at the built-in official endpoint. The branch's registered default reflects that value at `crates/polyclave-store/src/hub.rs:534`. DeepSeek's published [Chat Completions contract](https://api-docs.deepseek.com/api/create-chat-completion/) lists only `deepseek-flash` and `deepseek-v4-pro` for its `model` parameter. The app allowlists the exact configured model and does not let the renderer override the base URL. A green fake-LLM fixture cannot certify this production default.

Evidence: compare the provider's public `model` schema with `git grep -n 'deepseek-v4[.]1' -- docs/superpowers/plans/2026-11-26-polyclave-v5-phase1b.md docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md crates/polyclave-store/src/hub.rs`. No vendor account, credential or live request was used.

- **A (recommended):** register the official `deepseek-v4-pro` and `deepseek-flash` IDs on the built-in profile, with Pro first, and update the plan/spec. Migrate only the unchanged built-in inventory; preserve custom profiles, exact endpoint credential binding, stream/tool tests, and the real local acceptance gate.
- **B:** keep `deepseek-v4.1` only for an independently verified custom compatible provider configured by the owner. Do not advertise it as an official default; leave the stock DeepSeek profile inactive pending registry configuration.

Checkpoint: Tasks 1–7 are committed individually. The native Tauri build has not yet been verified. The Task 8 draft remains local and unpushed. Its Chromium fixture passed at 1440×900 and 375×812 with full-width canvas, no horizontal overflow, registered ink highlights, reduced-motion text, and no external requests. These are offline fixture checks, not final UI/CLI acceptance or proof that the transferred Hub suite fully passed. The published branch must not be merged as a complete Phase 1B. The Node archive is unchanged.

**Resolved (project owner, 2026-11-27):** use the official `deepseek-flash` first and `deepseek-v4-pro` second. Update the built-in registration, UI, tests, plan, and spec. Preserve custom endpoint bindings and existing explicit selections other than the retired stock option. Finish Task 8 and verify the final native CI before handoff.

## [direction, resolved] Where a mesh `worker_run` Run is charged against a Ticket budget

A Run started on another node never meets the requesting Ticket's `max_runs`. On the primary, the Hub tool `dispatch_remote` (`bins/polyclaved/src/hub_api/tools.rs:171–236`) takes no `ticket_id`, reads no Ticket and charges nothing; the primary ledger admits no Run (asserted at `bins/polyclaved/src/hub_api/tests.rs`, "the primary ledger admitted nothing"). By contrast, local `dispatch_task` is "Dispatch only under an approved Ticket" with `ticket_id` required (`tools.rs:524–525`). On the receiver, `mesh_worker_run` (`bins/polyclaved/src/hub_api/http.rs:1184`) builds `RunRequest { ticket_id: None, .. }`, so `RunManager::accept` (`crates/polyclave-core/src/runs.rs:146–155`) creates a fresh `explicit_user` "Direct request" Ticket with `max_runs = 1` for every new `request_id` and charges that. Each distinct request therefore brings its own budget: the number of remote Runs is bounded only by the token's 120-second expiry and the node's action allowlist.

What the documents say: v5 decision 5 (`docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md:50`) has the Hub decide every next dispatch within the Ticket's `max_runs`; §4.4 (line 430) requires the atomic `status == 'active'`, same-repo and `runs_used < max_runs` check before `dispatch_task`. Lines 33, 59 and 492 keep the SQLite ledger and R1 exclusively on the primary. The Stage 3 plan (`docs/superpowers/plans/2026-11-27-polyclave-v5-stage3.md:18`, Item 3B.1) scopes mesh tokens by node, repository, action and expiry only. Neither document says whether a remote Run counts against the primary Ticket, a mirror Ticket on the receiver, or a per-node allowance, so this needs a decision rather than a guess.

- **A (recommended):** charge the primary Ticket. `dispatch_remote` with `action = worker_run` requires the caller's `ticket_id` (active, owned by the calling Hub session, same repository) and, in one `BEGIN IMMEDIATE` transaction on the primary, calls `reserve_ticket` and records a local remote-dispatch row keyed by (Hub session, `request_id`) with node id, Ticket and, once known, the remote Run id. A resend finds that row and does not charge again. Exhaustion returns `BudgetExceededError` and moves the Ticket to `blocked_on_user` exactly as `dispatch_task` does. The receiver keeps its current single-Run bookkeeping Ticket. This keeps the budget in the one authoritative ledger the spec names. Cost: one new store table and migration on the primary.
- **B:** the sender passes its `ticket_id` and `max_runs`; the receiver keeps a mirror Ticket keyed by (node id, remote Ticket id) and charges it. This splits budget state across ledgers and only trusts numbers the sender chose, so it adds no protection against a faulty primary.
- **C:** a per-node allowance on the receiver (for example a maximum of active or daily Runs per `mesh_nodes` row, set by the owner). It protects the receiver from a faulty or compromised primary but is not tied to the user's Ticket; it needs new configuration and UI. It can be added later on top of A as defense in depth.

Nothing for this item is implemented on branch `claude/mesh-run-budget-b7a297`; the separate `request_id` idempotency fix is unaffected by the choice.

**Resolved (project owner, 2026-11-27): A + C.** (A) Each remote Run is charged to the primary Ticket that dispatched it: `dispatch_remote` with `action = worker_run` requires an active, same-repository Ticket owned by the calling Hub session. In one primary transaction it reserves `runs_used` and records a remote-dispatch row keyed by (Hub session, `request_id`). A resend finds that row and is not charged again, and exhaustion behaves exactly as in `dispatch_task`. (C) Each receiver also enforces a per-node **concurrency** limit: at most N mesh-admitted Runs from one `mesh_nodes` row may be non-terminal at once. **The default is N = 3**, chosen to keep vendor quota from draining too fast. The user can change N per node in Settings. A dispatch over the limit is refused with a clear, retryable status and is not queued silently. C is a concurrency cap, not a total; the total budget stays with A.

## [detail, resolved] Decision A (charge the primary Ticket) breaks an existing mesh test that sends `worker_run` without a Ticket

Decision A above makes `ticket_id` required for `dispatch_remote` with `action = worker_run`. One existing test encodes the old behaviour: `mesh_worker_run_and_run_status_work_end_to_end_through_dispatch_remote` (`bins/polyclaved/src/hub_api/tests.rs`, the `worker_run` JSON at about line 1972 has no `ticket_id`) unwraps the result at line 1985.

Evidence, with A applied (commit `b20f908` on the local, unpushed branch `wip/mesh-budget-a`):

```
cargo test --locked --workspace
test hub_api::tests::mesh_worker_run_and_run_status_work_end_to_end_through_dispatch_remote ... FAILED
panicked at bins/polyclaved/src/hub_api/tests.rs:1985:14:
called `Result::unwrap()` on an `Err` value: Policy
test result: FAILED. 32 passed; 1 failed
```

Every other test passes, including the four new A tests. The rules say not to change an existing test unless the work list names the exact change, so A is kept off the review branch `claude/mesh-budget-ac-238293` (which carries C and C-UI only) and waits on `wip/mesh-budget-a`.

**Proposed fix (exact test change to authorize):** in that test, before the first `call_tool`, insert an active Ticket owned by session `hub` for `repo` with a valid mandate and `max_runs` ≥ 1 (the new helper `insert_ticket(&primary.store, "t-mesh", "hub", &repo, 1, "active")` does this), and add `"ticket_id": "t-mesh"` to the `worker_run` JSON. Nothing else changes: the existing assertions stay as they are (the remote Run, its single-Run bookkeeping Ticket on the receiver, `primary.runs.list()` still empty, idempotent resend, `run_status`). Optionally add `assert_eq!` that the primary Ticket's `runs_used` is 1 after both sends. Once authorized, `wip/mesh-budget-a` gets that one test edit and is rebased onto the review branch.

**Resolved:** Approved by merge reviewer 2026-11-27: consequence of owner decision A + C; only adds a Ticket and ticket_id, no assertion changed.

## [detail, resolved] The mesh schema steps check the live schema instead of bumping `user_version`

The task asked for a store migration that keeps existing databases upgradable. The existing test `run_origin_snapshot_migrates_from_v9_keeps_the_first_snapshot_and_survives_reopen` (`crates/polyclave-store/tests/store.rs:872`) asserts `user_version == 10` after upgrading, so a v11 bump would break it. Instead, `mesh_limits::upgrade` and `remote_dispatch::upgrade` run inside the migration transaction on every open: they add `mesh_nodes.max_concurrent_runs` only when `pragma_table_info` lacks it and use `CREATE TABLE IF NOT EXISTS`. Existing ledgers upgrade once; new ledgers get the same schema (tested by `mesh_concurrency_column_upgrades_an_existing_ledger_with_default_three`). If the reviewer prefers a version bump, the fix is a v11 step plus changing that assertion to 11, which needs a work-list line for the test change.

Also a detail choice to confirm: a mesh Run holds one of the node's slots while it is `pending` or `running`. `needs_review`, `interrupted`, `done` and `failed` free it, because no Worker process is running and on the receiver nothing would otherwise release a Run waiting for review. Counting every non-terminal state instead is a one-line change in `crates/polyclave-store/src/mesh_limits.rs` (`ACTIVE_SQL`).

**Resolved:** Accepted by merge reviewer 2026-11-27: no `user_version` bump (live-schema steps), `needs_review` and `interrupted` free a slot, and the limit lives in the separate `MeshNodeLimitDto`.

## [direction, resolved] Narrow the next milestone to one end-to-end user story

Raised by the 2026-11-27 audit (an external review plus the merge reviewer's check). The code has grown wide (mesh dispatch, desktop control/CUA, self-evolution and community distillation), but the core chain has never run end to end with real tools.

**Resolved (project owner, 2026-11-27): narrow it.** The next milestone is one user story, run with real vendor CLIs and real GitHub:

> On a Mac, the developer dispatches a real task to a Worker. Mid-run the host restarts, and afterwards the page shows the same task's accurate state. A Reviewer from another vendor asks for changes, the Worker submits a new version, and on the phone the developer sees the new diff, its tests and what is not yet accepted, then approves exactly that last SHA.

Until this story passes and its evidence (commits, platform, screenshots or logs) is recorded in `HANDOFF.md`, new feature work on mesh dispatch, desktop control/CUA, and self-evolution/community distillation is paused. Fixes to existing code and anything the story needs (for example the approval card's evidence) continue. Success measures for a later comparison with T3 Code and Orca: how many times a human has to relay messages, how long after recovery until the next decision can be made, and whether the approved SHA and the evidence for it can be named.

## [detail] How a `dsh` Worker chooses a model is unknown, so a set model is refused

`docs/LESSONS.md` item 9: the `dsh` adapter passed `--model <m>`, which the real `dsh headless` does not accept, and the tests passed only because nothing ran the arguments against the real flag list. Real help on this Mac (2026-11-27, read-only):

```
$ dsh --profile headless --help
Usage: dsh --profile headless [options] [task...]
Options:
  --json                      write newline-delimited run events to stdout ...
  --session-id <id>           adopt the persisted Session with this id; ...
  --permission-mode <preset>  select a configured permission preset for this task, ...
  --approval-policy <policy>  ... (choices: "ask", "never")
  --add-dir <path>            allow an additional physical absolute directory ... (repeatable)
  -h, --help                  show this help
```

`dsh --help` adds only launcher flags (`--profile`, `--from-default-profile`, `--patch <path>`, `--dump-config*`). There is no model flag and no documented model environment variable.

`dsh --profile headless --dump-config-schema` (run with `DSH_HOME` pointed at an empty scratch directory) shows several plugin-level `model` keys (one defaults to `deepseek-v4-flash`; others are `agentOptions.model`, `agents[].model`, `modelPolicies[].model`, `modelSelection`, `agent-default-model`). Which of them the headless agent actually uses, and whether a `--patch` overlay or a profile file in the isolated `DSH_HOME` would set it per run, cannot be established without a real agent run, which this job may not start.

**What the fix does now:** `dsh_args` no longer takes a model; `dsh_worker` refuses a set model with `Error::DshModelUnsupported` ("`dsh headless` has no way to choose a model; leave the model unset for dsh"), and the runner shows that message. The Hub CLI transport (`crates/polyclave-hub/src/cli_provider.rs`) no longer passes `--model` for `dsh` and refuses a non-`default` model with `Error::Profile`. A dsh Worker therefore runs on whatever model its isolated profile defaults to.

**Proposed follow-up:** in a job that allows one real `dsh` run, find the config key the headless agent obeys, then set it through a `--patch <path>` overlay written under the isolated `DSH_HOME` (never the user's `~/.dsh`), and lift the refusal with a test that checks the overlay. Separately, item 9 also notes that `mcp_url` is not injected into `dsh`; this fix does not cover that.

## [detail, resolved] The host records no test result per SHA, so the approval card cannot show one

Found while building the approval evidence card (2026-11-27). Nothing stores "tests for SHA X":

- `submit_result` (`crates/polyclave-adapters/src/mcp.rs`, `Submit`) carries only `run_id`, `branch` and `sha`; the stored receipt in `results.payload_json` has no test summary and no list of unfinished or unverified items.
- The SCM observer (`crates/polyclave-hub/src/scm_observer.rs`) reads GitHub check runs for a PR's head SHA but only emits failures as Hub queue text and `pr_gate` change-log entries, and keeps `scm_observer_cursors.last_check_sha` (which SHA it looked at, not whether checks passed). Nothing ties that to a Run's SHA.

So the card's "Tests for this exact SHA" row always says "No test result recorded for <sha>", and its "Request satisfied" row says the Worker cannot list unfinished items.

**What recording them would need (not built):** a `test_results` table keyed by `(run_id, sha, source)` with `source` in {`worker_claim`, `host_run`, `ci`}, status (`passed`/`failed`/`pending`), a summary and the time; for CI, the SCM observer writes one row per check-run conclusion for `head_sha` when it equals a Run's `result_sha`/`observed_sha`; optionally an extended `submit_result` with `tests` and `not_done` fields stored as the Worker's claim and shown labelled as such. `RunEvidenceDto` would then gain a list filtered by the exact SHA, so a result from an older SHA can never show. A host-run test (the host itself running the project's tests on the mirror SHA) is the only source that is not a claim and would need a direction decision.

**Resolved (project owner, 2026-11-27):** built in `b5aff98`; the design that was recorded here as "not built" is what shipped. The seven owner decisions and what each one means in the code are recorded under "[direction, resolved] What recording a test result per SHA still needs" below.

## [detail, resolved] 2026-11-27 audit fix round changed two existing assertions

Two existing tests encode the protocol behaviour that `beed1ad` deliberately changes, so they cannot stay as written. Neither change weakens what the test proves:

1. `bins/polyclaved/src/hub_api/tests.rs:2000`, `mesh_worker_run_and_run_status_work_end_to_end_through_dispatch_remote`: `assert_eq!(run.request_id, "req-mesh-1")` becomes `assert_eq!(run.request_id, "hub/req-mesh-1")`. The wire `request_id` now carries the calling Hub session as a namespace; the receiver stores the wire value verbatim.
2. The same file at `:2741`, `dispatch_remote_resend_after_a_crash_is_not_charged_twice_and_exhaustion_blocks`: the hand-built crash fixture sets `direct.request_id = Some("req-lost")`. It must use `"hub/req-lost"`, because that is the exact value `dispatch_remote` puts on the wire for `req-lost`; otherwise the fixture simulates a request the primary never sends and the resend correctly admits a second Run. Every assertion in that test is unchanged.

**Resolved (lead, 2026-11-27):** both edits applied in `beed1ad`. They are fixture/protocol expectations, not guarantees: index `idx_runs_idempotent_req` on `(hub_session_id, request_id)`, the ledger key `(hub_session_id, request_id)` and every resend invariant stay exactly as before.

## [direction decided, implementation pending M16] A dispatch the receiver refuses with 429/400/403 still spends a Ticket run

2026-12-14 · [D19](docs/superpowers/specs/v5/19-budget.md) records the approved policy. Release a reservation exactly once on authoritative proof of non-execution. Keep uncertain requests reserved until reconciled. HTTP status alone is insufficient. The original analysis below describes the existing implementation.

Raised by the 2026-11-27 review (merge reviewer #5) and confirmed in `bins/polyclaved/src/hub_api/tools.rs`: `dispatch_remote` charges the primary Ticket with `charge_remote_dispatch` **before** the HTTP call, and `crates/polyclave-store/src/remote_dispatch.rs` never refunds. A 429 from the receiver's per-node concurrency limit therefore burns one `runs_used` although nothing was started. A resend with the same `request_id` is free, but a Hub that gives up or renames the call loses that run.

What a refund needs, measured against the code:

- **A new column, not a new `outcome` value.** `remote_dispatches.outcome` has a `CHECK`, and `ALTER TABLE` cannot change it; `user_version` cannot be bumped either (`crates/polyclave-store/tests/store.rs:883-888` asserts 10). The live-schema step in `remote_dispatch::upgrade` can add a nullable `refunded_at` the same way `mesh_limits` adds its column.
- **`runs_used` can only go up today.** `reserve_ticket` (`crates/polyclave-store/src/lib.rs:94-113`) is the only writer and only increments; there is no decrement helper anywhere.
- **`blocked_on_user` has no way back.** `ticket_close` only allows `active → done|cancelled|blocked_on_user`, so a Ticket that a 429 pushed into `blocked_on_user` can never be reused even after a refund. Restoring it needs a rule; the only available signature is "`status='blocked_on_user' AND runs_used = max_runs`", which would wrongly revive a Ticket the user closed by hand after using it up.
- **400 cannot be treated as "not admitted" without a receiver change.** `mesh_worker_run` can still answer 400 *after* the Run row exists: `hub.runner.schedule(...)` errors are mapped through `MeshAdmission::Refused(HttpError::from(..))` (`bins/polyclaved/src/hub_api/http.rs:1265-1268`), and `Error::Invalid` maps to 400. Refunding on 400 as things stand would return a run that the receiver really did admit.
- **The resend must pay again** (owner's stated rule), which means `charge_remote_dispatch` has to branch on `refunded_at` and re-reserve, and `dispatch_remote`'s `first` flag (`hub_api/tools.rs:244-248`) has to treat a refunded row as a first dispatch.
- **One existing assertion changes:** `bins/polyclaved/src/hub_api/tests.rs:2943-2946` (`dispatch_remote_at_the_receiver_limit_is_retryable_and_charged_once`) asserts `(2, "active")` while the comment says "The reservation is kept"; under the refund rule the dispatch is `(1, "active")` plus `refunded_at` set. The later assertion after the resend stays `(2, "active")`, but its comment ("without a new charge") must be rewritten.

Options for the owner:

- **A (recommended):** refund only the states that provably admitted nothing — 429 and 403 (both are returned before `accept_guarded` for the paths that matter), keep the row with `outcome` intact plus `refunded_at`, re-charge a resend, and **also** fix `mesh_worker_run` so a post-admission `schedule`/`get` failure returns the admitted Run (or an `admitted: true` body) instead of 400. Leave transport errors unrefunded: "never arrived" and "arrived, reply lost" stay indistinguishable.
- **B:** refund on 429 only, and leave 400/403 alone. Smallest change, still fixes the case the audit found, and needs no receiver change; the ticket-state restore problem remains.
- **C:** keep "never refund" and change the receiver to queue a dispatch over the limit instead of refusing it. Contradicts the recorded owner decision that an over-limit dispatch is refused with a clear retryable status and never silently queued.

Nothing is implemented on any branch. This is `direction` because A needs the receiver behaviour changed and because the `blocked_on_user` restore rule can override an explicit user decision.

## [direction, resolved] What recording a test result per SHA still needs

The 2026-11-27 fix round measured the existing `detail` item above against the code. The conclusion is that the approval card's tests row cannot be fixed by a query: **no final summary text exists in the ledger at all**. `results.payload_json` holds only `{run_id, branch, sha}`; `turns` has no text column; Worker turns never write `messages`; the vendor CLI's stdout is parsed into `AgentEvent` values that only reach the SSE stream and are never persisted. The card's "Worker's claim" already reads the last `progress` event of the Attempt — there is nothing later to read.

The cheapest visible slice (one commit, no new table) is to put the claim into the receipt: optional `tests` and `not_done` fields on `submit_result` (`crates/polyclave-adapters/src/mcp.rs:417-423`, `inputSchema` at `:467-473`), stored automatically because the whole `Submit` is serialised into `results.payload_json`, then surfaced by extending `RunEvidenceDto` and `apps/polyclave-app/ui/src/views/evidence.ts` (`tests(sha)` at `:53-61` needs the evidence argument). It touches six existing assertions, which is why it is not in this round:

- `crates/polyclave-proto/src/lib.rs:128-139`: the test name says `..._has_no_test_field` and asserts exact JSON equality.
- `crates/polyclave-core/tests/recovery.rs:405-412` and `:421-428`: two `RunEvidenceDto` struct literals.
- `apps/polyclave-app/ui/tests/approval-card.mjs:30-33`, `:113-117`, `:148-150`: the fixtures, the tests-row state and the assertion that the tests-row pill has **no** `data-tone`.

Decisions the owner must make before that work starts:

1. May the tests row ever go green, and only for `source in {host_run, ci}` that equals the exact SHA?
2. Is a host-run test (the host runs the project's tests on the mirror SHA) in scope? That is a new execution engine with its own timeouts and resource limits.
3. Which check runs count: only those whose `head_sha` equals the Run's `result_sha`?
4. What shows when a `worker_claim` says passed and a `ci` row says failed for the same SHA?
5. Do `tests`/`not_done` take part in the `Submit` equality check, so the same SHA with different text is refused as a different result?
6. Is renaming the proto test allowed?
7. Is the additive live-schema upgrade (no `user_version` bump) acceptable for a new `test_results` table?

**Resolved (project owner, 2026-11-27; implemented on `fix/per-sha-tests-and-prompt-isolation` as `b5aff98`).** The owner's seven decisions, all implemented and tested:

1. **Only a host-observed result for the verified SHA may turn the tests row green.** `source in {ci, host_run}` for exactly the Run's `result_sha`. A `worker_claim` row is always labelled the Worker's claim and never greens the row, whatever it says. `apps/polyclave-app/ui/src/views/evidence.ts` decides this from `r.result_sha === test_sha`; a check that passed for an `observed_sha` renders as `Reference only` (orange), and a failure renders as `Failed` regardless.
2. **No host-run test engine.** `TestResultSource::HostRun` exists in the vocabulary so a future engine has a slot, but nothing writes it.
3. **Only check runs for the SHA the Run is about are recorded.** `ScmObserver` writes rows only when the PR's head equals `runs.result_sha`, else `runs.observed_sha` (`Store::run_test_sha`, `COALESCE(result_sha, observed_sha)`). A later push carries another SHA, so it can add rows for that SHA but never rewrite the old ones; the card only reads `test_sha`.
4. **A conflict resolves to CI, with the claim still shown.** When both a check and a claim exist for the same SHA the row follows the check (a failure stays red) and the claim is quoted after it with "A CI result wins over a claim".
5. **The new fields do not take part in receipt identity.** `submit_result` gained optional `tests`, `tests_status` and `not_done`; `Submit::same_receipt` compares only `run_id`, `branch` and `sha`, so a resend that rewords its notes returns "Already accepted." and the first receipt stays authoritative.
6. **The six assertions were updated as authorised**, and nothing else in those tests was weakened — the exact list is in the HANDOFF report for this round.
7. **The table is added by a live-schema step** (`crates/polyclave-store/src/test_results.rs`, called from `writer.rs` next to the mesh and remote-dispatch steps). `user_version` stays 10, and a store test asserts that.

What was built: `test_results` keyed by `(run_id, sha, source, name)` with `source in {worker_claim, host_run, ci}` and `status in {passed, failed, pending}`; `submit_result` records one `worker_claim` row for the submitted SHA and keeps the notes in the receipt; `ScmObserver` records one `ci` row per check run for the matching SHA (only an explicit `success` is `passed`, `failure`/`timed_out`/`action_required`/`cancelled` are `failed`, everything else `pending`); `RunEvidenceDto` gained `test_sha`, `receipt_tests`, `receipt_tests_status`, `receipt_not_done` and `test_results` filtered to exactly `test_sha`; the approval card shows real states and both providers label the claim.

Still open, and deliberately not built: nothing records a *host-run* test, and the SCM observer has never polled real GitHub (see the verification table in `README.md`).

## [detail] `dsh` still gets no `mcp_url`, and choosing its model still needs a real run

Sections 9–10 of `docs/LESSONS.md` and the existing `dsh` item above stand. Two facts from the 2026-11-27 round: `crates/polyclave-adapters/src/dsh.rs` still sets only `DSH_HOME` and `POLYCLAVE_MCP_TOKEN`, so a real `dsh` Worker cannot call `submit_result`; and the model key cannot be established from `--help` or `--dump-config-schema` alone. Both need one real `dsh` run under an isolated `DSH_HOME`, which no job has authorised yet. Not attempted this round.

## [direction, resolved] External SCM events still reach the model as a user turn

The 2026-11-27 round made `ScmObserver` write Hub input with `source='host'` (`store.hub_enqueue_external`), which closes two things: an external PR comment or review can no longer be read as the user's own message in the ledger, and it can never satisfy a Ticket's basis (`hub_ticket` requires `source='user'`, so no Run can be authorised by an injected comment).

What is unchanged: both Hub providers still map every non-`agent` message to `Role::User` when they build the prompt (`crates/polyclave-hub/src/provider.rs:157`, `crates/polyclave-hub/src/cli_provider.rs:214`). A PR comment still therefore arrives at the model as a user-role turn. The text is labelled by construction ("PR #42 (org/repo) comment by alice: …"), and the authorisation chain above stops it from becoming a Ticket on its own, but the model itself cannot tell "the user said this" from "GitHub said this".

Options for the owner:

- **A (recommended if this matters):** carry the reason in `messages.metadata_json` (already a column) and have both providers render a `source='host'` message with an explicit prefix such as `[host observation, not from the user]`. It touches prompt construction and every provider test that asserts message text, so it needs its own work list.
- **B:** render the two existing internal host messages (`The prior conversation was interrupted.`, the lifecycle notices) differently from SCM observations, which requires the metadata split above anyway.
- **C:** leave it. The ledger identity, the basis rule and the admission policy already stop an external comment from authorising anything.

Nothing is implemented. This does not affect R1, and no test asserts the current role mapping for host messages.

**Resolved (project owner, 2026-11-27; option A, implemented on `fix/per-sha-tests-and-prompt-isolation` as `7d12fba`).** `Store::hub_enqueue_external` now writes `metadata_json = {"kind": "scm_observation"}` (the constant is `polyclave_store::HOST_OBSERVATION_KIND`). `polyclave_hub::provider::prompt_text` prefixes such a message with `[host observation, not from the user] ` and is used in all four places that turn a ledger message into a prompt: `restore_api_history`, the API turn's current input (`bins/polyclaved/src/hub_api.rs`), the CLI provider's history and its current input. The person's own messages are untouched, and the two existing internal host notices (the interrupted-conversation line and the lifecycle notices) carry a different `kind`, so they keep their plain wording. The ledger text is never rewritten: the prefix exists only in the prompt.

## [detail] Batch 2 Item 2.1 needed provenance rows in an existing fixture

Item 2.1 makes the PR gate's SHA source read the ledger: `RunManager::r1_verified_sha` (`crates/polyclave-core/src/runs.rs`) requires `result_source='agent'`, a `done` Run, an `accepted_attempt_id`, and an accepted `results` row whose `payload_json.sha` equals `result_sha`. `bins/polyclaved/src/hub_api/tests.rs`'s `setup_git_run_fixture` builds the authenticated Run with SQL only — a `runs` row carrying `result_sha` and `status='done'`, but no Attempt, no turn and no accepted receipt. That is the same shape as the case the item forbids, so the fixture cannot demonstrate a verified Run any more.

Required edits, all fixture-level; **no assertion changes**:

1. `setup_git_run_fixture` now also inserts the accepted Attempt (`attempts` id 71), the turn that reported it, and the accepted `results` row for the same SHA, and sets `accepted_attempt_id=71` and `result_source='agent'` on the `runs` row. This is the ledger R1 writes when it settles a Run; before, the fixture asserted a state the production path never produces (see `docs/LESSONS.md` §5).
2. `pr_gate_refuses_a_run_with_only_an_observed_sha` calls the provenance-aware helper with the ledger: `verified_result_sha(&hub.runs, &unverified)` and `verified_result_sha(&hub.runs, &hub.runs.get(&run_id).unwrap())`. Both assertions (`is_err()` for the observed-only Run, `== head_sha` for the verified Run) are unchanged.

The new negative test `pr_gate_refuses_a_hand_accepted_tip_that_r1_never_receipted` uses the production accept path (`RunManager::resolve_seen(.., Resolution::Accept, ..)`), then asserts the gate refuses: no push, no review, no auto-merge, no gate row.

## [detail] Batch 2 Item 2.2 added a required pusher capability and touched four fixtures

Item 2.2 verifies the remote PR base branch before anything is pushed, which no existing interface could answer: `ScmClient::preflight_repo` reports bot/branch-protection facts, not where the base branch points.

1. **New required trait method.** `MirrorPusher::confirm_review_base(target, mirror, base_branch, base_sha)` in `crates/polyclave-hub/src/pr_gate.rs`. `GitMirrorPusher` reads `refs/heads/<base_branch>` with `ls-remote`, fetches that one ref into the host mirror with `--no-write-fetch-head` (no local ref is created), and requires `base_sha` to be an ancestor of the tip. The gate escalates with a hub notice when it is not. There is deliberately no permissive default implementation (see `docs/LESSONS.md` §6): the four test doubles in `pr_gate.rs` and `hub_api/tests.rs` implement it, and the one in `hub_api/tests.rs` records the base branch it was asked about, so a test can prove the check runs before any push.
2. **Two gate fixtures now give their stand-in GitHub a base branch.** `gate_publishes_to_the_admission_origin_even_after_origin_changes` and `publish_token_never_reaches_argv_stderr_errors_events_or_the_database` created empty bare repositories, which no real GitHub repository is: a PR against a branch that does not exist cannot be opened at all. They now push `fix.base_sha` to `refs/heads/main` of `github/org/repo.git`. `evil/repo.git` stays empty, so the "publish went to the admission origin" assertion is untouched.
3. **One counter in an existing test changed: 5 → 6 remote Git commands.** `publish_token_never_reaches_argv_stderr_errors_events_or_the_database` counts `ls-remote`/`push` invocations. The base confirmation adds one `ls-remote` for `refs/heads/main`. The loop now also counts `fetch` as a remote command, so every remote call — including the new one — is still asserted to carry the one-shot credential helper and no token in argv. Nothing about the token boundary was weakened; the number of commands grew because one more remote read happens before the first push.

New tests, no existing assertion weakened: `an_empty_reviewed_range_is_refused_before_any_push`, `a_remote_base_branch_off_the_reviewed_range_is_refused_before_any_push`, `git_pusher_requires_the_remote_base_branch_to_hold_the_reviewed_baseline` (hub), `pr_gate_refuses_a_caller_that_tries_to_widen_the_reviewed_scope` (daemon: HTTP body and MCP tool, plus the schema no longer offering `base_sha`, `base_branch`, `touched_paths`).

## [detail] Batch 2 Item 2.3 needed an additive Attempt column and one fixture change

Item 2.3 starts a revision Attempt at the previous Attempt's verified commit instead of the Run's baseline. Two things had to be added, both recorded here because they touch the ledger schema and a shared test fixture.

1. **`attempts.from_sha` (additive, `user_version` stays 10).** `crates/polyclave-store/src/attempts.rs` adds the column to an existing ledger by checking `pragma_table_info` (the same live-schema pattern as `mesh_limits`, `remote_dispatch` and `test_results`), and `schema.sql` creates it for a new database. `NULL` means "started at the Run's baseline", which is what every pre-revision Attempt means, so no existing row changes meaning. `Store::attempt_from_sha` reads it back; the column is deliberately not in `AttemptDto`, so `proto.ts` and the UI are untouched by this item.
2. **The offline Worker fixture continues the work already in its checkout.** `tests/fixtures/fake_agent.rs` used to number its change purely from `.fixture-turn` in the current directory. A revision Attempt's checkout already contains the previous Attempt's `result-N.txt`, so the fixture would have written the same file and `git commit` would fail with "nothing to commit" — a fixture artefact, not a product behaviour. It now starts from the highest delivered `result-N.txt` already present, so a revision delivers `result-(n+1).txt`. In a fresh Attempt the number is still 1, so every existing core test keeps its exact assertions (verified by running the core suite unchanged).

New tests: `pr_gate_revision_turns_a_verified_run_into_a_new_attempt_with_its_own_receipt` (daemon, real `HostWorkerReviseExecutor` + `TurnRunner` + the offline Worker + real MCP receipt path: A verified → revision B with its own accepted receipt → a revision that submits no receipt leaves the Run `needs_review` with no `result_sha`) and `attempt_from_sha_upgrades_an_existing_ledger_without_moving_the_schema_version` (store). Running the daemon test against the pre-item wiring (`TurnMode::WorkerChat` on the terminal Run) fails with `Policy`, which is the audit's finding.

## [detail] Batch 2 Item 2.4 added a `pr_gates` intent column and changed what a failed enable means

1. **`pr_gates.remote_intent` (additive, `user_version` stays 10).** `crates/polyclave-store/src/stage2.rs` adds the column to an existing ledger through `pragma_table_info` (same pattern as `attempts.from_sha`), and `schema.sql`/`STAGE2 SCHEMA` create it for a new one. It records the remote auto-merge operation whose outcome is unconfirmed: `'enable'` (GitHub may have armed it) or `'disable'` (GitHub was asked to disarm and never answered). `arm_auto_merge` writes it in the same transaction as `auto_merge_armed`, before any call, and `disarm_auto_merge` clears it. `Store::pr_gate_remote_intent` reads it back; it is not in `PrGateDto`, so `proto.ts` and the UI are untouched by this item.
2. **A failed `enable_auto_merge` no longer disarms the ledger when the answer is missing.** Before, any error disarmed, so a lost response left the host believing a PR was not armed while GitHub could still auto-merge it. Now only a *definite* GitHub answer (`Http` with a 4xx, or a GraphQL error) disarms; a transport error, an invalid response or a 5xx keeps `auto_merge_armed = 1` with the `enable` intent and notifies the Hub. `pause_all` does the same in reverse: it persists `disable` before calling GitHub, and never clears the armed bit without a confirmed answer. No existing test asserted the old disarm-on-error behaviour, so no test expectation changed.
3. **Ordering, not new policy.** `run_pr_gate` and `pause_all` now take one lock per gate (`pr_gate::auto_merge_locks`) so the arm/enable conversation and the pause/disarm conversation cannot interleave; `run_pr_gate` re-reads the pause flag under that lock before arming.

New tests: `pause_revokes_an_auto_merge_that_is_still_in_flight` (enable held open, Pause started, then released: the final ledger is paused and disarmed and the recorded remote order is enable → disable) and `a_lost_enable_answer_stays_armed_and_startup_reconciliation_settles_it` (transport failure keeps armed + `enable`; `reconcile_auto_merge` while paused revokes it and settles on Paused; the same gate is later tracked from GitHub's real state, not guessed), plus `remote_intent_column_upgrades_an_existing_ledger_without_moving_the_schema_version` (store).

## [detail] Batch 2 Item 2.5 rebuilt the `test_results` table in place and changed what a failed poll records

1. **`test_results` is keyed by `(run, sha, source, name, check_id)`.** The stable identifier is GitHub's check-run id, so two checks that share a name but come from different apps or suites no longer overwrite each other. SQLite cannot add a column to a primary key, so `crates/polyclave-store/src/test_results.rs` rebuilds the table inside the same migration transaction when `check_id` is absent, copying every row with an empty id — old rows keep their exact meaning (`user_version` stays 10; a Worker's claim has no check id, a CI row now always has one).
2. **`record_test_results` returns the rows whose status really moved**, and `NewTestResult` gained `check_id`. Callers that only want to store a row keep working; the SCM observer uses the returned changes to publish a `pr_gate` change event and to notify once per `(check id, transition)` instead of once per SHA.
3. **A partial check-run list records a pending marker, not a partial set.** `PrChecksAndComments` gained `checks_complete`; `list_pr_checks_and_comments` now pages with `per_page=100&page=N` until `total_count` is reached (bounded at 50 pages), and a page that cannot be read leaves the list incomplete. The observer then writes one pending CI row named `polyclave/check-runs` (id `incomplete`) for that SHA, which no approval card can read as green, and removes it on the next complete fetch. `evidence.ts` explains that row in the tests facts.
4. **Check runs are read before the merged branch**, so a PR that was already merged on the first poll still records evidence for its final SHA instead of showing "no result recorded".

One existing assertion had to change with the schema itself: `test_results_table_upgrades_without_moving_the_schema_version` counted the table's columns (7). The table now has a fifth key column, `check_id`, so the count is 8; its other assertion (`user_version` stays 10 across a reopen) and its purpose are unchanged, and the new `attempt_from_sha`/`remote_intent` upgrade tests assert the version rule again.

No existing assertion was weakened otherwise. Two fixture-level adjustments were required: `NewTestResult` literals in `crates/polyclave-core/tests/recovery.rs`, `crates/polyclave-store/tests/store.rs` and `crates/polyclave-adapters/src/mcp.rs` gained `check_id` (empty), and the observer test fake kept its `sha_abc` head only for the tests that do not record rows — the new paged fixture uses a full commit id, because a recorded check-run row is keyed by an exact 40-hex SHA.

New tests: `every_check_run_page_is_read_so_a_page_two_failure_is_evidence` (page 2 read, same-SHA `pending->failed` reported, change event published), `a_pr_merged_before_the_first_poll_still_records_its_checks`, `same_named_checks_from_different_sources_keep_their_own_rows` (store), and browser case `r7` in `approval-card.mjs` (an incomplete list stays non-green).

## [detail] Batch 2 Item 2.6 changed two internal signatures

Routing SCM events needs the Run that each gate belongs to, and waking the owning Hub needs a callback the daemon provides, so two internal interfaces moved (no wire or ledger change):

1. `ScmObserver::new(store, scm)` no longer takes a pinned `hub_session_id`; the owner is read per gate with the new `Store::run_hub_session`. `ObservedEvent` gained `run_id` so `emit_event` can look the owner up. `Hub::start_scm_observer(scm, interval)` therefore lost its `Option<String>` argument, and `try_start_scm_observer_from_keychain` no longer picks "the first Hub by created_at" — the bug the audit found. Call sites updated: `bins/polyclaved/src/hub_api.rs` and the observer test helper `observer_for`; the daemon test `scm_observer_starts_polls_and_stops_cleanly_on_hub_close` no longer passes the pinned id (its assertions are unchanged).
2. `ScmObserver::with_wake(callback)` makes the observer call back after a successful `hub_enqueue_external`; the daemon wires it to `Hub::kick`. Waking is a `Fn(&str)`, so the hub crate stays free of daemon types.

New test: `scm_events_route_to_the_owning_hub_and_wake_it` (daemon: empty database, two projects registered afterwards, one event each; exactly the owning Hub is woken; the queued message keeps `source='host'` and `{"kind":"scm_observation"}` metadata; the other project's Hub never sees it). Running it with the owner pinned to one session fails with `["hub-a", "hub-a"]`.

## [detail] Batch 2 self-review found three defects; all three are fixed on the branch

The batch was re-read against the diff rather than the test output. Three real problems surfaced, none of which a green suite had caught.

1. **Gate notices were written nowhere.** `pause_all`'s "auto-merge could not be confirmed" notice and `reconcile_auto_merge`'s "could not be reconciled" notice passed `None` as the Hub session, and `enqueue_hub_notice` only writes when a session is given. Both now resolve the Run's owning Hub (`gate_owner` → `Store::run_hub_session`), and the reconciliation test asserts the notice really lands in the inbox.
2. **One unreadable gate aborted reconciliation for every other gate.** `reconcile_auto_merge` returned `Err` on a definite GitHub answer (for example a 404). It now skips that gate — leaving it armed, the safe state — notifies its Hub and carries on; a test with two armed gates in different repositories proves the second one is still settled.
3. **Clearing the "check-runs incomplete" marker published nothing.** The marker row is deleted when a complete list arrives, but a deletion is not a row change, so the approval card would keep showing "the host could not read every check run" until something unrelated moved. `Store::clear_test_result` now returns how many rows it removed, and the observer publishes a `pr_gate`/`test_results` change event when it removed one (the event carries no invented transition: the row is gone, not "passed").

Two coverage gaps were also closed: `a_ledger_with_rows_upgrades_to_the_check_id_key_without_losing_them` exercises the `test_results` rebuild **with rows in it** (the earlier test only counted columns on an empty table), and the 2.6 daemon test now drives the production `Hub::scm_observer` wiring instead of a hand-built observer, waiting for the owning Hub to claim the queued message. Removing `.with_wake(Hub::kick)` makes it fail with "hub-a was not woken".

## [detail, resolved] Host gate notices still reach the Hub as `source='user'`

**Resolution:** PR gate notices now use the host observation channel; regression coverage verifies their provenance and rejects them as Ticket bases.

Every PR-gate notice in `crates/polyclave-hub/src/pr_gate.rs` (`escalate`, the auto-merge warnings from this batch, the pause reconciliation) is written with `Store::hub_enqueue`, which stores `source='user'`. `docs/LESSONS.md` §10 records that only the person's own input may be `source='user'`, and this batch added the host-observation channel for SCM data (`hub_enqueue_external` + `{"kind":"scm_observation"}` + the prompt prefix).

This batch kept the existing channel, because the same call is used by every gate escalation that predates it, and the provider prompt path that renders host observations is shared. Switching gate notices to the observation channel is a small but cross-cutting change (it alters what the Hub model sees and several tests assert notice text through `hub_messages`), so it needs its own work list rather than a silent change inside Batch 2. Nothing here weakens an invariant: a gate notice cannot authorise a Ticket (that requires `source='user'` **and** an explicit basis message chosen by the person), but the model currently cannot tell a host warning from the user's words.

## [detail] Blind review of Item 2.4 found a pause/arm race and a reconcile abort; both fixed

1. **`arm_auto_merge` now decides the arm and the pause flag in one write transaction.** Before, `run_pr_gate` read `pause_state()` and then called `arm_auto_merge` in a second transaction. A Pause committing between the two could read the armed-gate snapshot while this gate was still unarmed, and the gate would then arm and call GitHub — a paused host with an auto-merge-armed PR that no snapshot would ever revoke. `Store::arm_auto_merge` now reads the pause flag inside its own serialized write and returns `Ok(None)` when the host is paused (nothing armed, row untouched); `run_pr_gate` turns that into `PrGateStatus::Paused` and never calls `enable_auto_merge`. The redundant outer read is gone, so there is no window left to race. `Err(ConflictError)` still means the head or gate status moved.
   - This changed one existing assertion: `pr_gate_auto_merge_ledger_and_pause_flag_persist_across_reopen` asserted `Err(ConflictError)` for arming while paused. It now asserts `Ok(None)`, that `armed_pr_gates()` is empty and that the gate row kept `auto_merge_armed = 0` with no remote intent — a stronger statement of the same intent. It is the discriminator for the transactional check: removing the check from the transaction fails it at that exact line.
   - New test `a_pause_between_approval_and_arming_never_reaches_github` runs the real `pause_all` from inside the review loop (the audited interleaving) and asserts the gate ends `Paused`, `enable_auto_merge` was never called, nothing is armed and no intent is left.
2. **A lost disarm answer no longer aborts reconciliation.** `reconcile_auto_merge` returned `Err` when `disable_auto_merge` failed without a definite answer, so the remaining gates were never settled. It now matches the `get_pr_state` failure path: the gate stays armed, its owning Hub is notified (`could not be revoked`), and the loop continues. Reconciliation also records the durable `disable` intent before calling GitHub, like `pause_all` does.
   - New test `a_lost_disarm_answer_leaves_the_gate_armed_and_still_settles_the_others`: two armed gates, every disarm answer lost → `0` settled, both keep `auto_merge_armed` with the `disable` intent, two notices; a later confirmed disarm settles both.

## [detail] Batch 3 Item 3.1 tightened `verify_device_token` for both directions

The audit's hole was that `verify_device_token` skipped the peer check when the device had no persisted binding, so a token paired on the machine itself passed a remote Tailscale check. The rule is now an exact equality in both directions (`peer_identity` presented == `peer_identity` persisted), which also keeps the pre-existing behaviour that a bound device cannot be used without its identity. No existing test asserted the lenient direction: the store test `stage3_pairing_revocation_mesh_and_notifications_are_durable` only uses bound devices, and the daemon fixtures pair over the Tailnet header.

`X-AgentMesh-Node` was removed from both places that read it as an identity (`auth::require`, `routes::exchange_pairing`). It stays a Mesh routing label only; nothing else in the workspace read it. New test `remote_device_auth_requires_tailscale_identity_and_a_matching_binding` covers all four refusals plus the two allowed paths (unbound token from loopback, bound token from its own identity), and fails with `200 != 403` when either the lenient peer check or the mesh-header fallback is restored.

## [detail] Batch 3 Item 3.2 introduced one configuration value and made the QR nullable

There was no configured Tailscale origin anywhere in the workspace, so a pairing link could only ever name loopback (useless to a phone) — the dead end the audit found. The daemon now reads `POLYCLAVE_TAILSCALE_ORIGIN` (for example `https://polyclave.tailnet.ts.net`) at startup, normalised by `pairing_origin_from_env`: only a bare `https` authority is accepted (no path, query, fragment, userinfo or whitespace), because the value goes inside a QR code a person scans.

- `POST /api/pairing/tickets` now answers `{ticket, secret, origin, qr_uri}` where `qr_uri` is `{origin}/#pair={secret}` and **both are `null` when no origin is configured**. Handing out a `polyclave://` URI was the audit's finding: a phone browser with no handler cannot open it. With no origin there is no link to give, and the Settings card says what to set instead of drawing a QR that cannot work.
- The secret is in the fragment, so it never reaches a proxy or server log, and the page strips it with `history.replaceState` after the exchange.
- `apps/polyclave-app/ui/src/api/sse.ts` now exports `trustedOrigin`: loopback `http://127.0.0.1:<port>` (desktop page and Tauri shell) or, on an `https:` page, exactly its own origin. `request` and `follow` both use it. `bootstrap` performs the in-page `/api/pairing/exchange` on `#pair=`, stores the device token in `localStorage` (`pc-device`), and on a later visit reuses it; a failed exchange (spent or unknown secret) never replaces a token the device already holds.
- `views/flows.ts` token dialog is role-aware: on an `https` page it asks for the device token the link issued (the loopback capability token is printed on the host and is useless there), and the copy explains how to get a fresh link.

New tests: `pairing_qr_points_at_the_configured_tailscale_origin` (origin validation, null link without an origin, link with one, and the exchange accepted from that very origin) and `tests/pairing-flow.mjs` (1440×900 and 375×812: scan → in-page exchange → secret stripped → device token authorizes API and SSE → a replayed link is refused by the host and keeps the existing token → revocation → re-pair). A hash-only navigation is a same-document change, so the test gives each visit its own query string; without that the page never reloads and the flow is not really exercised.

## [detail] Batch 3 stopped after Item 3.2; Item 3.3 is partial on `wip/human-approval`

**What happened.** Items 3.1 and 3.2 are committed on `fix/hardening-batch3-phone-approval` (`cad76dc`, `3393d2e`) and are green. Item 3.3 was started and runs out of quota mid-way, so it was moved to the local branch `wip/human-approval` (`e744792`, never pushed) per `AGENTS.md` rule 8, and this branch was returned to the exact 3.2 head. Item 3.4 was not started.

**Why.** The audit's Item 3.3 needs a new `pr_gates.status` value, and the status column carries a `CHECK` that SQLite cannot extend in place. The backend was built that far: `PrGateStatus::AwaitingHumanApproval`, an in-place `pr_gates` rebuild that parks `pr_reviews` rows while the parent is replaced (foreign keys are enforced), `Store::await_human_approval` / `Store::approve_pr_gate` (both compare the SHA inside the write), `run_pr_gate` stopping at the wait instead of arming, and `pr_gate::approve_pr_gate` + `arm_and_enable` as the only path to `enableAutoMerge`. Five gate tests were updated to drive the approval before asserting the armed state. Six of them still fail, and the cause is a genuine design question this item has to answer, not a typo:

`approve_pr_gate` re-reads the PR from GitHub and refuses to arm when GitHub's reported head is not the approved SHA. The gate fixtures' stand-in GitHub returns a fixed placeholder head (`"head_sha_placeholder"`), so every approval is refused with `Policy`. Either the fixture must report the head the gate pushed (honest: a real PR's head is the pushed SHA), or the remote round-trip must be dropped and the binding left to the atomic ledger check plus `enableAutoMerge(expectedHeadOid)`. That decision changes what the approval guarantees, so it belongs to the reviewer rather than to a quota-driven guess.

**What is left for 3.3.** Decide the above; the `PrGateDiffDto` + `GET /api/pr-gates/{id}/diff` (bounded, truncation shown) endpoint; `POST /api/pr-gates/{id}/approve`; the approval card (diff, per-SHA tests, not-done items, `Approve <sha>` bound to that SHA); `proto.ts` regeneration; the 375 px browser test (approve B, refuse stale A, zero merge side-effects before approval); `DESIGN.md`; screenshots.

**What is left for 3.4.** Not started: 401 recovery after a daemon restart (re-bootstrap in the Tauri shell, a clear reconnect prompt in the browser) and clearing `S.live` on `resync_required`.

**Options for the reviewer** (the failing six tests are all `pr_gate::tests`, none of them weakens an assertion: each now drives `human_approve(..)` and asserts `AwaitingHumanApproval` before it):

- **A (recommended):** teach the fake GitHub to report the gate's real `head_sha`, keep the remote check, and finish 3.3 as planned. Pros: the approval is bound to what GitHub really serves, which is the audit's intent ("explicit human POST approving that exact SHA may trigger merge"). Cons: the fixture grows a mutable head field; one more round of work.
- **B:** drop the remote round-trip, rely on the atomic ledger comparison plus `enableAutoMerge(expectedHeadOid)`. Pros: smallest change, no fixture work. Cons: a branch that moved after the person looked at it is only caught by GitHub's own lease, not by the host.
- **C:** leave the state and the approval endpoint but keep `run_pr_gate` arming as it does today behind a flag until 3.3 is finished. Contradicts the audit; not recommended.

**Item 3.2 changed one existing assertion (recorded here):** `stage3_pairing_dual_identity_auth_revocation_mesh_and_private_notifications` asserted the ticket's `qr_uri` started with `polyclave://pair?ticket=`. That scheme is the audit's finding — a phone browser has no handler for it — so the test now configures a pairing origin and asserts the exact link `https://polyclave.tailnet.ts.net/#pair=<secret>`. The intent (a ticket is created with the link the phone opens) is unchanged and the assertion is stricter than before.

## [detail] `privacy-scan.sh` is not clean on this branch, because of an email-shaped fixture literal in an unpublished commit

**What happened.** `bash scripts/privacy-scan.sh` prints `privacy-scan: email address in added lines` and names a URL userinfo example (`https://<userinfo>@<host>`). That string was a rejection case in `pairing_qr_points_at_the_configured_tailscale_origin`, added in `3393d2e`. A later commit replaces it with a value built at run time, so the file on disk no longer contains it (`grep` finds nothing), but the scan walks `git log -p origin/main..HEAD` and therefore still sees the line the commit added.

**Why.** The scan is deliberately history-based: it inspects what a push would publish, not only the final tree. The literal looked like an address because I wrote the userinfo case of a URL as a concrete string instead of constructing it.

**Options.** (1) Rewrite my own unpublished commit `3393d2e` to carry the constructed form — history stays linear and the branch then scans `clean`, but it is a history rewrite, which `AGENTS.md` rule 6 forbids without the reviewer's decision, even on an unpushed local branch. (2) Fold the corrected line in during the merge (the reviewer rebases onto `main` anyway) — no rewrite by me, and the merged commit never adds the literal. (3) Leave it; not acceptable, since a later push would publish the line.

**Recommendation.** Option 2, with option 1 as the fallback if the reviewer prefers a clean branch before merging: the string is not a secret and names no real address (`polyclave.tailnet.ts.net` is a placeholder host), so this is hygiene, not a leak. Nothing was pushed; the branch stays local.

## [detail] Batch 3 Item 3.3 resolved the open decision as option A and edited six gate tests

**Decision taken.** The open question recorded above was answered with **option A**: the GitHub stand-ins now report the head the gate really pushed (the fake reads it from the ledger; the racing double has `set_head`), and `approve_pr_gate` keeps its remote re-check. An approval therefore binds to what GitHub actually serves, which is the audit's wording, and a branch that moved after the person looked is refused.

**Schema.** `awaiting_human_approval` had to join the `pr_gates.status` CHECK, which SQLite cannot extend in place. `stage2::upgrade` rebuilds `pr_gates` when the live SQL does not know the value, parking `pr_reviews` rows in a temporary table while the parent is replaced (foreign keys are enforced), so no child ever points at a missing parent. `user_version` stays 10. New test `pr_gates_gains_the_awaiting_state_and_keeps_its_rows_and_reviews` rebuilds a populated pre-change ledger by hand and proves the gate, its review row and its PR number survive, that arming from the wait is refused, and that only `approve_pr_gate` on that exact SHA can arm.

**Behaviour.** `run_pr_gate` no longer arms: it stops at `AwaitingHumanApproval` after the heterogeneous reviewers approve, so no `enableAutoMerge` can happen before a person signs off. `POST /api/pr-gates/{id}/approve` takes `expected_sha` (alias `seen_sha`) and arms only that SHA: the ledger comparison, the remote head check and `enableAutoMerge(expectedHeadOid)` all use it. `GET /api/pr-gates/{id}/diff` returns the mirror range `base_sha..head_sha`, cut at 64 KiB with `truncated` and the full `bytes` reported — a partial diff can never read as the whole change. The gate card shows the exact SHA, the diff and `Approve <sha>`; the per-SHA tests and not-done rows stay in the Run evidence card keyed to the same SHA.

**Existing tests updated** (all `pr_gate::tests` / daemon gate tests, no assertion weakened — each now drives the human approval and asserts the wait first; the count moved because one more human step exists, not because anything was relaxed): `full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation`, `gate_pushes_the_verified_head_sha_not_a_side_ref`, `gate_publishes_to_the_admission_origin_even_after_origin_changes`, `reviewer_sees_the_whole_two_commit_pr_range`, `publish_token_never_reaches_argv_stderr_errors_events_or_the_database`, `a_lost_enable_answer_stays_armed_and_startup_reconciliation_settles_it` (its definite-422 case now happens at the approval), `pause_revokes_an_auto_merge_that_is_still_in_flight` (the in-flight enable is the approval's now), `hub_tools_start_council_and_run_pr_gate_enforce_schema_pause_and_direction_invariant` and `pr_gate_routes_run_gate_and_expose_reviews_scope_and_auto_merge` (the latter now also covers await → diff → stale refusal → approval over HTTP). `PrGateDeps` derives `Clone` so a test can drive an approval in a task.

## [detail] Batch 3 self-review found one wedge: a failed remote check left the gate unapprovable

`approve_pr_gate` moved the ledger to `approved` first and only then read the PR from GitHub. A transport failure there left the gate `approved` with nothing armed and no way back: `approve_pr_gate` in the store requires `awaiting_human_approval`, so the person could never approve that SHA again, and `run_pr_gate` would not re-enter the wait either. The error branch now returns the gate to `AwaitingHumanApproval` (the branch that already handled a moved head did this from the start), so a failed check is a no-op rather than a dead end. New test `an_approval_that_cannot_be_checked_leaves_the_gate_approvable_again`: GitHub unreadable → refused, gate still waiting, not armed; once GitHub answers again the same approval arms it.

**Resolved (implementer, 2026-11-28, later the same job).** The stop point above no longer applies: Items 3.3 and 3.4 were completed on the same branch. The open decision was taken as **option A** (the GitHub stand-ins report the head the gate really pushed, and `approve_pr_gate` keeps its remote re-check). The `wip/human-approval` branch this entry says holds the partial work was deleted after that work was cherry-picked onto `fix/hardening-batch3-phone-approval` (`ab2de36`), so nothing is left on it. The privacy-scan finding recorded below was also resolved, with the owner's explicit permission, by rewriting the two unpublished commits that carried the address-shaped literal; `scripts/privacy-scan.sh` now prints `clean`.

## [detail, resolved] 2026-11-30 Codex Workers had no writable temp dir; one R1 test assertion widened to the polyclave-tmp subdirectory

Codex's sandbox excluded `/tmp` and `$TMPDIR` and set no `TMPDIR`, so heredocs, `tsc`, and `cargo` failed and Workers stopped mid-task. The fix makes per-Attempt `staging/<attempt>.git/polyclave-tmp` the only extra writable root and points `TMPDIR`, `TMP`, and `TEMP` at it, matching Claude Workers.

The reviewer authorized updating the R1 worker test to expect that subdirectory and assert that the staging root itself is not writable. The test still asserts the exact writable-roots list and that it excludes the staging root, so the bare staging repository's refs, objects, config and hooks are not granted; it checks the arguments only and does not run a real sandbox. Follow-up (defence in depth, from the Sonnet review): share one temp-dir helper between the Codex and Claude adapters and reject a pre-existing `polyclave-tmp` whose mode or owner is not private.

## [detail, resolved] P0 batch 1 Task 3: policy refusal cannot carry the required specific reason

1. Task 3 requires a reviewer-vendor refusal to be `Error::Policy` and to name the reason `reviewer vendor must differ from the author vendor`. `crates/polyclave-hub/src/lib.rs:41` defines `Policy` as a unit variant shared by unrelated failures. `bins/polyclaved/src/hub_api/http.rs:715` maps every such error to `The host refused this operation`. The named existing test must match `Err(Error::Policy)`.
2. A unit variant carries no information distinguishing this refusal from other policy refusals. Giving every policy refusal the vendor message would misreport unrelated errors; changing the variant would break the required pattern and other existing tests. This exposes an overlooked error-interface assumption.
3. Recommended: authorize a dedicated policy error variant with the required message and authorize the named test to match it; alternatively specify contextual error mapping that preserves `Error::Policy` without mislabeling unrelated failures.
4. Stopped before implementation as the work list requires for a code conflict. Task 3 and its tests remain undone.

**Reviewer resolution:** Add `Error::ReviewerVendor` for insufficient different-vendor reviewers or seats, leaving other policy refusals unchanged. Map it to the same HTTP status as `Error::Policy` and surface `reviewer vendor must differ from the author vendor` through HTTP and Hub tools. The named test may change both same-vendor expectations to the new variant; other affected tests may change only the matched variant or, where the sole reviewer fixture is same-vendor, that reviewer vendor.

**Existing test changed:** `identical_vendor_model_effort_is_rejected_but_distinct_effort_is_admitted_for_non_high_risk`, `crates/polyclave-hub/src/pr_gate.rs:4837`: the identical and high-risk same-vendor refusals change from `Error::Policy` to `Error::ReviewerVendor`; the distinct-effort same-vendor request changes from successful admission with one seat to `Error::ReviewerVendor`. The test still checks all three modes and the high-risk refusal; the revised assertion enforces the owner decision.

**Existing test changed:** `full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation`, `crates/polyclave-hub/src/pr_gate.rs:2334`: the same-vendor reviewer refusal changes from `Error::Policy` to `Error::ReviewerVendor`.

## [detail, resolved] Task 4 old-schema migration fixture

`pr_gates_gains_the_awaiting_state_and_keeps_its_rows_and_reviews` (`crates/polyclave-store/tests/store.rs:1453`) used `INSERT INTO pr_gates_old SELECT * FROM pr_gates`. The new additive column makes the source wider than the old table. The reviewer authorized selecting exactly the old columns explicitly; the fixture still reconstructs the old ledger and verifies that its gate and review survive the upgrade.

## [detail, resolved] MCP reviewer-vendor refusal

1. `pr_gate_tool_reports_same_vendor_refusal` expects `Err(Error::ReviewerVendor)`, but `bins/polyclaved/src/hub_api/tools.rs` returned an `Ok` error object, which `http.rs` marked `isError: false`.
2. The tool converted a refusal into a successful result, exposing an overlooked MCP error-interface assumption.
3. Lead decision: propagate the refusal and return its reason in MCP content with `isError: true`.
4. Applied the decision so the agent sees both the refusal and its reason; other errors retain the generic message.

## [detail] Startup reconciliation racing with early approval

An early approval can run concurrently with startup reconciliation (`bins/polyclaved/src/hub_api.rs:804`). This is safe for a given gate: `approve_pr_gate` takes the process-wide per-gate `auto_merge_locks` before changing the ledger or consulting GitHub (`crates/polyclave-hub/src/pr_gate.rs:1519`), and `reconcile_auto_merge` takes the same lock and re-reads the gate before acting (`crates/polyclave-hub/src/pr_gate.rs:1794`). The registry maps each gate ID to one mutex (`crates/polyclave-hub/src/pr_gate.rs:775`). Reconciliation's initial list can omit a newly armed gate; that approval handles its own remote operation and leaves uncertain outcomes for later reconciliation. No change to `pr_gate.rs` is recommended.

## [detail, resolved] Task 1 risk input is the mandate, not the changed files

1. Task 1 applies the risk rule to req.touched_paths, but bins/polyclaved/src/hub_api.rs:1312 sets that field to mandate_paths.
2. The field contains authorized globs rather than actual changes, so a ** mandate hides sensitive and large diffs. This was an overlooked assumption.
3. The lead chose the actual base-to-head mirror diff, failing closed if it cannot be read.

## [detail, resolved] Task 1 existing admission test contradicts the corrected risk input

1. crates/polyclave-hub/src/pr_gate.rs:2013 test host_and_caller_high_risk_require_two_different_vendor_reviewers sets req.touched_paths to .github/workflows/check.yml and expects ReviewerVendor with one reviewer. Its good_head_sha fixture changes only src/lib.rs from the base (pr_gate.rs:2254-2258). The requested rule admits one reviewer for that ordinary real diff, contradicting the assertion.
2. The test encoded the same mistaken assumption about the mandate. The Task 1 hard rules forbid changing an existing test unless the work list authorizes it by name; the fix request does not authorize changing this admission test.
3. Recommended: authorize updating this named admission test to make a real .github/workflows/check.yml commit, preserving its reviewer assertions and caller-high-risk case. Implementation and new tests remain undone pending authorization.

**Lead resolution (2026-11-30):** The Task 1 test was added by Task 1 and may change. `host_and_caller_high_risk_require_two_different_vendor_reviewers` now commits a real `.github/workflows/check.yml` change from base to head instead of setting the mandate field; it retains the reviewer assertions and caller-high-risk case. The mandate remains `["**"]`.

## [detail, resolved] Ticket budget replay test correction

`ticket_tool_accepts_original_budget_after_extension` in `bins/polyclaved/src/hub_api/tests.rs` previously inserted a fixture and sent an update with a mismatched repository, asserting only success. It now creates through an authorized Hub turn and replays the identical create request after extending the budget, asserting the same Ticket ID and extended limit. This directly checks the original replay property. `ticket_budget_upgrade_preserves_references_and_is_idempotent` in `crates/polyclave-store/tests/store.rs` additionally asserts that foreign keys are enabled on each reopened store; its existing reference and idempotence assertions remain.

# Resolved detail — ticket budget extension

The Task 3 live-schema change widens the tickets `max_runs` CHECK from 20 to 100 without a schema version bump. The upgrade rebuilds the table while preserving child references and restores the prior foreign-keys setting. A `blocked_on_user` ticket returns to `active` only when its old budget was exhausted (`runs_used >= max_runs`); other blocks remain in place. This resolves the review's schema and status details and preserves the owner's intended budget extension behavior.

## [detail] Task 4 distillation fixture updates

Task 4 authorizes seeding settled Runs in existing tests without changing assertions. Each fixture now seeds ten failed Runs, meeting the threshold and providing observed failures for a routing suggestion. Previously each distilled with fewer than ten settled Runs; all existing expectations remain unchanged.

- `redacts_paths_emails_secrets_and_respects_opt_in`, `crates/polyclave-hub/src/evolution.rs:443`: seeds ten failed Runs before distilling. The nonempty-suggestion assertion still exercises distillation, while the opt-in, redaction and skill-sync assertions remain intact.
- `applied_evolution_guidance_reflects_apply_and_rollback`, `crates/polyclave-hub/src/evolution.rs:501`: seeds ten failed Runs before distilling. It still verifies pending suggestions are not duplicated and that applying and rolling back a suggestion adds and removes guidance.
- `community_submit_route_and_applied_evolution_system_prompt_work`, `bins/polyclaved/src/hub_api/tests.rs:2796`: seeds ten failed Runs before distilling. It still checks community submission refusal and verifies applied guidance enters the system prompt and disappears after rollback.

## [detail, resolved] Task 2 blocked report cannot be represented in Run evidence

1. Task 2 requires the full blocked reason in Run evidence, but `RunEvidenceDto` in `crates/polyclave-proto/src/dto.rs` had no field for it and hard rule 3 restricted protocol changes to Tasks 5 and 6.
2. The evidence interface omitted blocked reports, an overlooked design assumption.
3. The lead authorized a Task 2 exception: add `blocked_reason: Option<String>` to `RunEvidenceDto`, populate it in `crates/polyclave-core/src/runs.rs`, and regenerate `proto.ts`; existing evidence fields retain their meaning.
4. This resolution preserves the full stored reason and the other evidence semantics.

## [detail, resolved] Task 2 evidence field conflicts with existing test restrictions

1. The lead-authorized `blocked_reason: Option<String>` field must be added to `RunEvidenceDto`, but `crates/polyclave-proto/src/lib.rs:137` test `run_evidence_serializes_absent_evidence_as_null_and_empty_results` constructs the struct without that field and asserts exact JSON without it. `crates/polyclave-core/tests/recovery.rs:512,533` also constructs the struct without the field. Adding the field makes these existing test struct literals fail to compile; including the field in serialized evidence also contradicts the exact JSON assertion. Task 2 names no existing tests for changes, and hard rule 1 forbids changing them otherwise.
2. The DTO extension necessarily changes construction and the serialized shape checked by these tests. The lead's field authorization did not name or authorize changes to the existing tests, exposing an overlooked test-contract dependency.
3. Recommend authorizing the three existing struct literals to add `blocked_reason: None`, and the proto test's exact JSON expectation to add `"blocked_reason": null`. The test would still prove absent evidence serializes as null and results as an empty list.
4. Lead decision: the three literals may add `blocked_reason: None` and the exact JSON expectation may add `"blocked_reason": null`, without other changes. The test retains its absent-evidence and empty-results assertions.

Existing tests changed under that decision:
- `run_evidence_serializes_absent_evidence_as_null_and_empty_results`, `crates/polyclave-proto/src/lib.rs:137`: the literal gains `blocked_reason: None` and the exact JSON gains `"blocked_reason": null`; it still checks absent values and an empty results list.
- `approval_evidence_reads_only_the_current_attempt_and_never_an_older_receipt`, `crates/polyclave-core/tests/recovery.rs:548` and `crates/polyclave-core/tests/recovery.rs:570`: both evidence literals gain `blocked_reason: None`; the attempt-isolation assertions remain intact.

## [detail] P0 batch 2 Task 5 authorized CUA test removals

- `crates/polyclave-store/tests/store.rs:736`, `stage4_cua_mutex_hybrid_memory_evolution_and_skills_work`: removed idle refusal, acquisition, contention and reclaim assertions; memory, evolution and skills assertions remain.
- `bins/polyclaved/src/hub_api/tests.rs:2543`, `stage4_cua_reclaim_evolution_skills_and_opt_in_community_routes`: removed successful acquisition, busy refusal and reclaim requests and assertions; other route assertions remain.
- `apps/polyclave-app/ui/tests/offline-browser.mjs:69,186`: removed the reclaim fixture and click; pairing, notification and evolution checks remain.

These blocks exercised the removed host CUA lock; Task 5 explicitly authorizes their removal. The retained assertions continue to test the unrelated features.

## [detail] P0 batch 2 Task 6 authorized browser fixture change

`apps/polyclave-app/ui/tests/review-off-approval.mjs:15`: the off fixture now supplies `review_mode: 'off'`. `apps/polyclave-app/ui/tests/review-off-approval.mjs:71`: the reviewed fixture supplies `review_mode: 'daily_heterogeneous'`. `apps/polyclave-app/ui/tests/review-off-approval.mjs:86`: the off fixture's mode is restored for the next viewport. Assertions are unchanged and still check both explanations. Task 6 explicitly authorizes this fixture change.
## [detail] Task 2 invalid blocked argument response

`blocked_report_validates_reason_and_allows_only_one_per_turn` in `crates/polyclave-adapters/tests/mcp.rs`: invalid reasons previously allowed either a JSON-RPC error or an `isError` tool result; the review explicitly requests the JSON-RPC error form. The assertion still checks rejection and now pins the actual protocol response.
## [detail] P0 batch 3 Task 1 standing test-literal authorization

- `pr_gate_auto_merge_ledger_and_pause_flag_persist_across_reopen`, `crates/polyclave-store/tests/store.rs`: its `review` fixture adds `coverage: None` to `NewPrReview`.
- `pr_gates_gains_the_awaiting_state_and_keeps_its_rows_and_reviews`, `crates/polyclave-store/tests/store.rs`: its `NewPrReview` literal adds `coverage: None`.

Both previously constructed reviews without a coverage field; the neutral value preserves their inputs and assertions, which continue to exercise the ledger and upgrade respectively.

## [detail, resolved] P0 batch 3 Part 2a — authorized test literal changes

The standing authorization adds neutral values only: reviewer credentials are wrapped in `Some`, gate requests use `ScmPolicy::Strict`, policy calls use `ScmPolicy::SingleAccount`, and the DTO literal uses `None`. Inputs and assertions otherwise remain unchanged, so each test still proves its original point. Locations below are pre-change lines.

- `crates/polyclave-hub/src/pr_gate.rs`: `full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation` (2551), `scope_violation_bounces_once_then_escalates_on_second_violation` (2712), `an_empty_reviewed_range_is_refused_before_any_push` (3705), `a_remote_base_branch_off_the_reviewed_range_is_refused_before_any_push` (3742), `gate_pushes_the_verified_head_sha_not_a_side_ref` (3997), `unverified_revise_result_escalates_instead_of_reaching_review` (4085), `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced` (4155), `out_of_scope_revise_escalates_with_a_hub_notice_and_pushes_nothing` (4214), `unverified_scope_bounce_result_escalates_without_push` (4292), fixture `range_request` (4386), `reviewer_sees_the_whole_two_commit_pr_range` (4411), `oversized_pr_range_escalates_instead_of_a_truncated_review` (4469), `oversized_pr_range_escalates_before_the_push_and_opens_no_pr` (4541), `unavailable_reviewer_escalates_before_any_push_or_pr` (4586), `refused_first_push_escalates_with_a_hub_notice_and_no_pr` (4643), `unusable_origin_snapshot_escalates_before_any_push_or_pr` (4701), `gate_publishes_to_the_admission_origin_even_after_origin_changes` (4788), `publish_token_never_reaches_argv_stderr_errors_events_or_the_database` (4956), `review_modes_use_expected_rounds_and_hide_identity` (5240), `token_saver_requests_revision_without_cross_review` (5449), `review_mode_off_skips_reviewers_and_awaits_human_approval_without_auto_merge` (5503), `custom_max_revise_rounds_escalates_at_configured_limit` (5537).
- `crates/polyclave-hub/src/scm.rs`: `preflight_refuses_same_bot_and_reviewer_account` (1300), `full_pr_lifecycle_review_pinning_auto_merge_and_token_redaction` (1329).
- `crates/polyclave-hub/src/scm_observer.rs`: fixture `observer_for` (673), `observer_filters_agent_self_reviews_updates_cursors_and_tracks_merge` (1095).
- `crates/polyclave-proto/src/lib.rs`: `pr_gate_review_mode_round_trips` (113).
- `crates/polyclave-store/src/role_presets.rs`: `existing_v10_database_upgrades_and_reopens_with_saved_settings` (182), `review_policy_supports_off_single_seat_and_custom_max_revise_rounds` (256).


## detail — P0 batch 3 Task 2b: authorized existing test updates

- `strict_preflight_without_reviewer_token_reports_issue` (`crates/polyclave-hub/src/scm.rs:1507`), `preflight_refuses_same_bot_and_reviewer_account` (`scm.rs:1523`), and `full_pr_lifecycle_review_pinning_auto_merge_and_token_redaction` (`scm.rs:1552`) pass the new policy argument as `Strict`; the lifecycle test also supplies `Strict` in its review request. Expectations are unchanged, so they still exercise the original dual-account behavior. The mock SCM implementations accept the new policy parameter.
- `local_only_gate_is_snapshotted_and_escalates_before_scm` (`crates/polyclave-hub/src/pr_gate.rs`) additionally checks the `local_only_unavailable` notice reason, as explicitly authorized for this dispatch; its existing expectations remain intact.

## [detail] P0 batch 3 Part 2b fix round — authorized test fixtures

- `pr_gate_routes_run_gate_and_expose_reviews_scope_and_auto_merge` (`bins/polyclaved/src/hub_api/tests.rs:2090`) and `hub_tools_start_council_and_run_pr_gate_enforce_schema_pause_and_direction_invariant` (`bins/polyclaved/src/hub_api/tests.rs:2467`) now store strict policy before the gate instead of relying on the former default. Their assertions remain unchanged and still exercise dual-account auto-merge. This is authorized by the lead's fix-round instruction.
- The shared GitHub review mock in `crates/polyclave-hub/src/scm.rs` also accepts the bot token for a COMMENT event and returns COMMENTED for it; strict reviewer-token behavior remains covered.
- `local_only_gate_is_snapshotted_and_escalates_before_scm` (`crates/polyclave-hub/src/pr_gate.rs`) gained `hub_session_id` as input so its authorized notice assertion can identify the session; its original expectations remain intact.

## [detail, resolved] P0 batch 3 lead decisions while running Tasks 1 and 2

1. **What happened.**
   - The first whole-Task Runs reported real gaps through `report_blocked`:
     - a renamed type in a named test;
     - new function parameters;
     - a single line longer than the chunk;
     - a new DTO field in a struct literal;
     - the Strict immediate-merge path.
   - Two later attempts stopped after one small change because the Task was large.
2. **Why.** The work list authorized test changes one test at a time and left out mechanical literal updates. Whole Tasks were too big for one `gpt-6.1-terra` / `medium` turn.
3. **Decisions**, recorded in the work list (`e0aeb6f`, `88e9137`, `bbbcb28`):
   - **Test literals:** a standing test-literal authorization, which adds neutral values only and never changes an assertion.
   - **Long lines:** a line over the chunk size splits at UTF-8 boundaries.
   - **Strict merge:** Strict keeps today's behaviour, merging at once when GitHub reports the PR mergeable and arming auto-merge otherwise.
   - **Split:** Tasks 1 and 2 were each split into two parts.
   - **Fix round 1b:** a reviewed range in which every file is excluded, or that has no changed file at all, escalates `review_coverage` before any push. An empty set of seat outcomes is `Error::ReviewCoverage` and never an approval.
   - **Lead merge commit `test(hub): pass the optional reviewer token in the chunked review tests`:** wraps the reviewer token in `Some` in the gate tests Task 1 added. It falls under the standing authorization.
4. **Status.** Resolved. Reviews and round-2 reviews are in `docs/superpowers/reviews/2026-11-30-p0-batch3/`.
# Task 3a — authorized local-only test change (detail)

`local_only_gate_is_snapshotted_and_escalates_before_scm` (`crates/polyclave-hub/src/pr_gate.rs`) previously expected the interim `local_only_unavailable` escalation. It now expects a locally reviewed gate awaiting human approval with no SCM calls or PR, and uses `src/local.txt` to satisfy the unchanged scope mandate. The test still verifies the snapshotted local-only policy and that no SCM operation occurs; the new expectation covers its replacement local flow. The user explicitly authorized this change for Part 3a.

## [detail, resolved] P0 batch 3 Part 3b — written by the lead

1. **What happened.**
   - Two whole-Task Runs for Task 3 stopped without changing any code.
   - After the split, Part 3a was implemented.
   - The Part 3b Run then stopped with "could not complete Part 3b in this turn", naming no conflict.
2. **Why.** The approval needs `MirrorManager`, which belongs to `polyclave-core`. The gate's approval function lives in `polyclave-hub` and has no `MirrorManager` handle.
3. **Decision.** The lead wrote Part 3b on the 3a branch:
   - `MirrorManager::publish_result_branch` stages the head under a host-only ref in the mirror and fetches it into `refs/heads/polyclave/<runId>` without `+`.
     - It refuses a diverged branch, or a head the mirror does not hold.
     - Re-approving the same head is a no-op.
     - It touches nothing else in the user's repository.
   - `RunManager::publish_result_branch` and the daemon's `Hub::approve_pr_gate` handle local gates before any SCM dependency is needed.
   - The gate becomes `Merged`, and a Hub notice says that the branch is ready to merge by hand.
   - `polyclave_hub::pr_gate::approve_pr_gate` keeps refusing local gates with a 409 that names the daemon path. The Part 3a test `local_only_gate_is_snapshotted_and_escalates_before_scm` now asserts that new message; its other assertions are unchanged.
4. **Tests.**
   - `crates/polyclave-core/tests/git.rs` `local_gate_approval_fast_forwards_only_the_result_branch`
   - `bins/polyclaved/src/hub_api/tests.rs` `local_gate_approval_moves_only_the_result_branch_and_is_idempotent`
5. **Review follow-up (Task 3 review, approve with nits).**
   - **Fixed in `fix(core): tighten local result branch checks`:**
     - The head must descend from the Run baseline.
     - A tip the mirror never held counts as diverged, because it is the user's own work. So does a mirror commit that is not an ancestor of the head.
     - Any other `merge-base` failure is a Git error, not "diverged".
     - A result branch that is checked out in the user's repository is refused with a message that says so.
     - The test now covers a side-line mirror commit, a checked-out branch and an unrelated root.
   - **Deliberate deviation:** `PrGateDto` has no free-text detail field. The "ready to merge by hand" text is sent as a Hub notice when the approval names a Hub session. Adding a field would mean a proto change for one sentence, and the UI is frozen.

## [detail, resolved] P0 batch 3 Part 4a — split again; one regression fixed by the lead

1. **What happened.**
   - Part 4a stopped twice.
     - The first time was a real gap: a strict Run without a GitHub origin. It was decided in the work list.
     - The second time was "unable to complete" with no conflict named.
   - The lead dispatched it again as two smaller slices:
     - 4a1 `feat(daemon): derive pr gate defaults from the run`;
     - 4a2 `feat(daemon): offer the pr gate when a run is done`.
   - On the host, 4a1 failed four daemon tests:
     - three same-vendor refusal tests (`pr_gate_http_reports_same_vendor_refusal`, `pr_gate_mcp_reports_same_vendor_refusal_as_tool_error`, `pr_gate_tool_reports_same_vendor_refusal`);
     - its own new test `pr_gate_http_and_tool_accept_omitted_repo_slug`.
2. **Why.**
   - Beyond its scope, 4a1 replaced gate preparation's reviewer resolution with the defaults route's cross-vendor pick. That resolution is the reviewer preset as configured, otherwise the manager sessions' reviewers. The replacement removed `resolve_default_reviewers` and made the test injection `#[cfg(test)]`.
   - The change silently swapped a misconfigured same-vendor reviewer for a different vendor, so a configuration the host must refuse was accepted.
   - The new test read `parameters` where the tool schema uses `inputSchema`.
3. **Decision.** The lead commit `fix(daemon): keep the caller's reviewer resolution when preparing a gate`:
   - restores the previous reviewer resolution in `prepare_pr_gate_run`;
   - keeps the cross-vendor pick only in the defaults route, which is a suggestion to a person;
   - removes the test-only override inside the defaults function;
   - fixes the schema key in the new test.

   After this, all 80 daemon tests pass on the host.
4. **Review follow-up (Part 4a review: approve with nits).**
   - **Medium finding fixed** in the lead commit `fix(daemon): offer a gate on startup only for recent runs never offered`. Startup recovery used to scan every done Run with no gate. A first start after the upgrade would have sent offers for every historical Run. Turning `auto_gate_on_done` on later would have back-filled gates and reviewer spend for all of them. Recovery now considers only done Runs that:
     - settled within the last day;
     - have no gate;
     - were never offered (no `pr_gate_offer:<runId>` request).
   - **Low finding fixed.** A failed automatic start now sends a `pr_gate_auto_failed:<runId>` Hub notice with the reason, instead of failing silently.
   - **New test:** `offer_recovery_never_back_fills_old_or_already_offered_runs`.

## [detail, resolved] P0 batch 3 Part 4b — review nits left for a later batch

1. **What happened.** Part 4b review round 1 said revise: the dialog opened asynchronously with no guard. The Codex fix `fix(ui): open the pr gate dialog once and only for the current run` closed it; round 2 said approve with nits. The hand check also showed one wording gap.
2. **Open nits (none blocks the merge).**
   - The in-flight marker has no timeout. A defaults request that never settles leaves the Open PR Gate button silent until reload (`apps/polyclave-app/ui/src/views/flows.ts`, `openPrGateDialog`).
   - The marker is global, not keyed by Run id. A click on a second Run while the first Run's request is pending is ignored.
   - No browser test covers suppression when the Run changed or another dialog is open.
   - For `local_only` the field is read-only but still labelled "GitHub repository (owner/repo)" (`handcheck/p0-batch3-t4/item5-desktop-local.jpg`). A local label and a visual read-only cue belong with the next UI batch.
3. **Part 4a review items still open:** a non-Ticket Run is not checked against a ticket before an automatic gate; a policy PUT that omits `auto_gate_on_done` turns it off; the completion sink has no direct test; the gate-start mutex is hub-wide; one `.expect("local slug")`.
4. **Recommendation.** Fold these into the next hardening batch; none changes a decision.

## [detail, resolved] P0 batch 3 — no-reviewer gate fallback: paused stays a policy error

1. **What happened.** The work-list fix "fall back to the suggested reviewer and say why a gate is refused" said that a paused host should become `Refused("the host is paused")`. The existing test `hub_tools_start_council_and_run_pr_gate_enforce_schema_pause_and_direction_invariant` (`bins/polyclaved/src/hub_api/tests.rs:3019`) asserts `Err(Error::Policy)` for a paused host. The Codex commit followed the work list, and that test failed on the host.
2. **Why.** The lead's work list overlooked a pinned test.
3. **Decision.** The lead commit `fix(daemon): keep a paused host's gate refusal as a policy error` keeps `Policy` for a paused host. The reason text is for refusals the caller can act on (`Invalid`, `NotFound`). No test changed. That follow-up was reviewed by the lead only, not by a separate reviewer.

## [direction, resolved] P0 batch 3 — single-account mode cannot merge where GitHub requires an approving review

1. **What happened** (live check, the private acceptance sandbox, PR #3):
   - The single-account gate pushed the branch, opened the PR and posted a COMMENTED review ("Polyclave review verdict: approve").
   - Approval then got a 409: "GitHub reports this PR is not mergeable yet (BLOCKED); approve again when it is". GitHub reported `reviewDecision: REVIEW_REQUIRED`, because `main` requires 1 approving review.
   - The lead removed the review requirement for about one minute (with the user's approval), approved (squash merge `4fe0b33`), and restored the setting exactly.
2. **Why.**
   - With one account, the bot is the PR author and cannot approve its own PR, so the gate can never become mergeable.
   - The preflight checks push access and that the repository is not archived, but not branch protection. The 409 text suggests waiting, which can never help.
3. **Options.**
   - **(a) Preflight check.** It reads branch protection and rulesets for the base branch. When an approving review is required, it refuses before pushing, with the text "this branch requires an approving review; use strict mode with a reviewer account". Pros: an early and accurate refusal. Cons: one more GitHub call, and rulesets need a second endpoint.
   - **(b) Approval-time text only.** When the PR is `BLOCKED` with `REVIEW_REQUIRED`, say that single-account cannot satisfy it. Pros: small. Cons: the PR has already been opened and reviewed for nothing.
   - **(c) Fall back to strict.** When a reviewer token exists, switch to strict automatically. Cons: changes the policy silently.
4. **Recommendation:** (a), with (b) as a backstop. Both belong in the next hardening batch.

## [detail, resolved] P0 batch 3 — re-approving a merged GitHub gate returns a generic 409

A merged local gate re-approved returns 200. A merged GitHub gate (`gc7d197e5`) re-approved returns 409 "The host refused this operation". The two kinds of gate should match: an idempotent 200 when the gate is already merged at that head.

**Resolution (user decision, 2026-11-30; recorded as decision 16 in `docs/superpowers/specs/2026-11-26-polyclave-v5-rust-design.md`):**
- The default stays single-account with no branch protection.
- A per-repository "protected branch" mode is optional. The user turns it on, and must pick (a) or (b) in the same step, or the setting cannot be saved.
- When the mode is on, the gate uses one of these:
  - (a) a second GitHub account (`strict`) that approves the exact head;
  - (b) a named other person's GitHub account, which gets the review request and approves and merges on GitHub. Polyclave records `merged` only when the merged head equals the reviewed SHA.
- The only remaining refusal is a repository that is still single-account in Polyclave while GitHub requires an approving review on its base branch. The preflight detects this before any push and asks the user to turn the mode on with (a) or (b).
- Applying protection on GitHub itself is an optional, separately confirmed step, available only where the plan allows it.
- This supersedes options (a)–(c) above. It goes into the next batch's work list.

## [detail, recorded] P0 batch 4 Task 1b — neutral test literal additions

Batch 3 Hard rule 1 standing authorization: added `merger_login: None` to existing request or DTO literals, and `None` to the existing store call. Previously the field/argument did not exist; assertions and expected behavior are unchanged. These tests still prove the same behavior.

- `pr_gate_review_mode_round_trips` (`crates/polyclave-proto/src/lib.rs:121`).
- `gate_preparation_uses_stored_policy_and_preserves_existing_snapshot` (`bins/polyclaved/src/hub_api/tests.rs:610`).
- `full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation`, `scope_violation_bounces_once_then_escalates_on_second_violation`, `gate_pushes_the_verified_head_sha_not_a_side_ref`, `unverified_revise_result_escalates_instead_of_reaching_review`, `out_of_scope_revise_escalates_with_a_hub_notice_and_pushes_nothing`, and `unverified_scope_bounce_result_escalates_without_push` (`crates/polyclave-hub/src/pr_gate.rs:3012` and following). The shared `range_request` test fixture also supplies `None` (`crates/polyclave-hub/src/pr_gate.rs:4866`).

## [detail, resolved] P0 batch 4 Part 3a — retired temporary escalation test

- The lead explicitly authorized replacement of `designated_merger_escalates_before_push_and_snapshots_login` in `crates/polyclave-hub/src/pr_gate.rs`: it asserted the temporary `designated_merger_unavailable` behavior from Task 1.
- Task 3 now opens the gate and waits for the merger, so that assertion no longer describes the intended behavior; this is a planned transition, not a new design assumption.
- The replacement verifies the reviewer request, approval comment, idempotence, and absence of merge and auto-merge calls.

## [detail, resolved] P0 batch 4 — schema for the awaiting-merger state, and one batch-internal test setup

1. **What happened.** The first Part 3a Run stopped with a correct blocked report. The `pr_gates` status CHECK (`crates/polyclave-store/src/stage2.rs`) rejected `awaiting_merger`. The existing in-place rebuild predates `review_mode`, `scm_policy` and `merger_login`, so it would have dropped them.
2. **Decision.** The lead commit `fix(store): rebuild pr_gates for the awaiting-merger state and keep every column`:
   - the column additions run first, then the rebuild, which runs when the live CHECK lacks `awaiting_merger`;
   - the rebuild copies every column by name;
   - new test: `pr_gates_gains_the_awaiting_merger_state_and_keeps_every_column`.

   The older rebuild test still passes, and `user_version` is unchanged. The same commit percent-encodes branch names in the GitHub protection and rules paths (Task 2 review F1).
3. **Test setup.** Part 3a correctly made designated-merger gates use the bot account, so `prepare_pr_gate_run` now needs a configured SCM client. `repository_override_defaults_and_local_fallback` (`bins/polyclaved/src/hub_api/tests.rs`, added in Part 1b of this batch) installs the mock SCM client before calling it. No assertion changed.

## [detail, recorded] P0 batch 4 Part 3b — neutral test literal additions

Under the standing authorization, existing `PrState` literals in `bins/polyclaved/src/hub_api/tests.rs` and `crates/polyclave-hub/src/pr_gate.rs` gain `merged_by: None`. Their assertions and expected behavior are unchanged.

## [detail, resolved] P0 batch 4 — lead decisions while running Tasks 1–6

- **Task 1 review F1 (important).** The global review policy accepted `designated_merger` with no login, which is the "on but unconfigured" state that decision 16 rules out. Lead commit `fix(hub): keep the designated merger per repository and tighten setting checks`:
  - the global PUT refuses it with 400 "a designated merger is set per repository";
  - the store refuses an inconsistent mode;
  - slugs use GitHub's characters only.
- **Task 4 review (revise).** Codex commit `fix(hub): validate the branch and never overwrite protection without reviews`, as the lead decided:
  - **Branch names:** checked by `valid_branch_name` in both the route and the client. Traversal, empty or dot segments, a leading `-`, control characters and git-forbidden characters are refused.
  - **Protection without reviews:** classic protection that has no review section is refused with 409 and is never PATCHed or replaced, because a PUT would reset the existing checks.
  - **Approval count:** a higher existing count is kept.
  - **403 handling:** only a message containing "upgrade" counts as the plan case.
- **Task 5 blocked report.** The implementation Ticket's `allowed_paths` left out `DESIGN.md`. This was the lead's oversight. The lead amended the Worker's commit to include the `DESIGN.md` entry (AGENTS.md's same-commit rule), and fixed a tsc error in the same commit: `null` in the dialog's node list.
- **Hand check.** The repository-merge checkbox was stretched across the card by the global input style. Fixed in `fix(ui): keep the protected-branch checkbox on its label's row`.
- **Task 6 test.** The new second-Run case clicked a sidebar run that the 375 px layout keeps behind the Workspace tab. Fixed in `test(ui): open the workspace tab before picking a run at phone width`, which changes only that new case.
- **Task 6 review.** The lead reviewed Task 6 directly, and the host gates are green. It had no separate reviewer Run.

## [detail, resolved] P0 batch 4 — review nits left for a later batch

- **Native confirm.** The "apply protection" confirmation uses the native `confirm`. This is recorded as an exception in `DESIGN.md`; replace it with the Second Tap pattern.
- **`awaiting_merger` attention.** An `awaiting_merger` gate is not in "Needs you". This is consistent with having no approve button; reconsider it with the next UI batch.
- **Gate dialog text:**
  - the `local_only` policy line repeats the field label;
  - there is no policy line on a re-run;
  - the reduced-opacity read-only field may miss text contrast.
- **`repo-scm-settings.mjs`.** It prints no "ok" line. It does not assert the error text, the hint, the apply result, or the gate dialog's policy line.
- **Task 3:**
  - **N1:** a comment followed by a status failure can post a second comment on retry;
  - **N5:** an observer escalation can be overwritten by a still-running review;
  - **N6:** a PR closed while still `Reviewing` is not escalated for any policy.
- **Hub refusals without a reason.** A Ticket over the 20-Run limit is refused with the generic "Could not create ticket in the current state". So are other Hub and HTTP refusals; give each its reason.

## [detail, resolved] P0 batch 4 live check — the Hub's `run_pr_gate` tool requires `branch` and `pr_title`

In both live repositories the Hub agent (Codex) could not open a gate itself: it asked which branch the Worker had pushed. `RunPrGateTool` makes `branch` and `pr_title` mandatory (`bins/polyclaved/src/hub_api/tools.rs`), although `prepare_pr_gate_run` already falls back to the defaults (`polyclave/<runId>` and the instruction's first line). Make both optional in the tool schema, and update the tool description to say that the host fills them. Next batch.

**Resolution (batch 5, 2026-12-01):**
- The four items above are closed by batch 5 Tasks 1–3, or were already closed in batch 4 Task 6:
  - the Hub tool takes only a Run id;
  - refusals carry their causes;
  - the merger comment is recorded before the status write;
  - observer escalations stick;
  - a PR closed while it is reviewing escalates;
  - the auto-gate lock is per Run;
  - the native confirm became an in-place confirm row;
  - the gate dialog names its mode on a re-run;
  - `repo-scm-settings.mjs` prints ok lines and asserts the listed cases.
- What stays open is listed below.

## [detail, resolved] Batch 5 — lead decisions

- **Task 1:** the work list named a "stop the Hub turn" ticket refusal that did not exist. Adding it broke `cancel_http_drains_paused_broker_push_before_acknowledging`, which creates a ticket while a turn runs. The lead removed it, and kept the HTTP gate route's 404 (missing Run) and 400 (invalid input, with the reason) instead of the 409 Codex used.
- **Task 2:** the work list said "a Run with no Ticket", but every Run has a Ticket: a direct request gets a synthetic "Direct request" Ticket with mandate `{}`. Lead decision: an automatic gate starts only when the Run's Ticket declares at least one `allowed_paths` entry.
- **Codex hit the workspace spend cap twice.** At the user's direction, the remaining work ran on Antigravity: `gemini-4-hydrogen-medium` for code, `claude-sonnet-5-5-medium` for reviews.
- **agy adapter.** That required fixing the `agy` adapter first (user decision). The lead wrote it:
  - `agy acp` runs behind `polyclaved __agy-acp-bridge`, with `--gemini-dir` set to the isolated home and only the host MCP server;
  - `commit_and_stage` and host staging are extended to `agy`.

  It was reviewed by agy/Sonnet (approve with nits; M1, M2, L1 and L2 fixed).

## [detail, carried to batch 6] Batch 5 — items left for a later batch

- **The Hub's own `agy` CLI provider** (`crates/polyclave-hub/src/cli_provider.rs`) still uses print mode. A Hub session on `agy` therefore loads the user's global MCP servers. Move it to the ACP bridge as well.
- **`agy` permissions:** every permission request is allowed once. `agy --sandbox` is agy's own terminal sandbox, not an external Seatbelt like the Claude Worker's, and there is no `ClaudeIsolation` counterpart for `agy` (agy ACP review, "allow-once" section). Decide whether to filter permission requests by path or to require an external sandbox.
- **The completion-sink test** proves the sink offers after a real settle, but not that the sink fires only once, because the offer request id already deduplicates (Task 2 tests review A1).
- **Review nits:** Task 1 nits 1–7, Task 3 nits 1–6, and Task 2 review nits 1–3, all in `docs/superpowers/reviews/2026-12-01-batch5/`.
- **`dsh`** still pushes its own branch and has no model flag; this is P2.

## [detail, carried to batch 6] Batch 5 CI — `scm_events_route_to_the_owning_hub_and_wake_it` is flaky under load

On the batch 5 branch head (`1994b4e`), native macOS CI failed once at `bins/polyclaved/src/hub_api/tests.rs:2260`: "hub-b has only its own event", left 2, right 1. A rerun of the failed job passed, and 15 local runs passed. The test waits until its own Hub's message is claimed, then counts the other Hub's messages, which by then may include that Hub's reply to its own event. The count should exclude replies: count only `source == "host"` messages, or wait for both Hubs before counting. No batch 5 change touches this path: the mock PR state is `open`, so `closed_unmerged` does not fire.

## [detail, carried to batch 6] Batch 5 live check — switching a Hub profile with an unknown model gives no reason

`POST /api/sessions/{id}/profile` with a model that is not in the profile's `models_json` returns 409 "Not permitted in the current state" (`hub_switch_profile` returns `ConflictError`). It should say "model <m> is not offered by profile <p>; choose one of …". A running turn (`BusyError`) should say "stop the Hub turn first".


## [detail, recorded] Batch 6 planning — where each open item went

- **agy Hub provider on print mode, and the agy reviewer:** batch 6 Task 1.
- **agy permissions:** resolved in direction by user decision 17. Each Worker uses its own agent's sandbox; batch 6 Task 5 checks whether agy's sandbox blocks writes outside the worktree. If it does not, open a `direction` item.
- **The flaky SCM routing test, the completion-sink test, profile-switch reasons, and the batch 5 review nits:** batch 6 Task 2. The batch 5 Task 3 UI nits go to Task 4.
- **Finished Tickets that stay `active`:** batch 6 Task 2 (close by hand) and Task 3 (close after the merge, user decision 18).
- **`dsh`:** stays P2 and is not in batch 6.

## [direction, resolved 2026-12-03] Polyclave Runs are invisible in the vendors' own apps

**Resolution (user, 2026-12-03): option A, recorded as spec decision 23.** Export each Run's session, with tokens stripped and `cwd` mapped back to the real repository, into the vendor's own history, under the matching project (create it when missing). The user wants it in the vendor's archive, grouped by project. Local layout found on 2026-12-03:
- Codex: `~/.codex/archived_sessions/` is flat (`rollout-*.jsonl.zst`); the app groups by the session's `cwd` and its own index.
- Claude: no archive on disk; only `~/.claude/projects/<encoded path>/`.
- agy and dsh: history format not yet investigated.

Build it per vendor, starting with Codex, behind a Settings switch that is off by default. For each vendor, confirm in a live check that the vendor's app lists the exported session before shipping. Do not write the vendor's index databases unless a live check shows it is needed and safe. Not yet in a batch.

The original analysis follows.

1. **What happened.**
   - On 2026-11-30 the user saw new threads under "Recent" in the Codex desktop app, not under the polyclave project, and asked why. Those were older threads from other tools.
   - Polyclave's own Runs do not appear in the Codex, Claude or agy apps at all, because each vendor runs in `isolated-homes/<vendor>/`.
   - The pre-acceptance plan (`docs/superpowers/plans/2026-11-28-polyclave-v5-pre-acceptance-fixes.md:112`) proposed a controlled export of finished sessions into each vendor's own history directory ("方案 A"). It is not implemented: no code writes to a vendor's native session directory. It is also not in any batch.
2. **Why it happened.** Isolation was the first priority, and the export was left as a later item without a batch.
3. **Options.**
   - **A. Controlled export after each turn.** Strip tokens, map `cwd` back to the repository, and write only into the vendor's history directory. Behind a Settings switch, off by default. It writes into the user's global vendor directories, so it needs care and per-vendor format work.
   - **B. Read-only "open in vendor app" link.** No export. The Run page shows the native session id and its path in the isolated home. This is cheap, but the user's own apps still do not list the Runs.
   - **C. Leave it.** Polyclave's own UI is the place to read Runs.
4. **Recommendation.** A, scheduled after batch 6, starting with Codex. The user asked for it, and the plan already describes the safety rules. Needs the user's go-ahead because it writes outside Polyclave's state directory.

## [direction, open] Polyclave's own development bypasses the Hub and the PR Gate

1. **What happened.** From 11-30 to 12-01 (P0 batches 1–5 and the agy adapter), the lead role was an external agent (Claude Code) calling the HTTP API. It created Tickets and dispatched Runs. Each review was a separate review Run, and the lead relayed review findings to fix Runs by hand. Results were merged through `dot/*` branches, GitHub CI and a manual fast-forward. Polyclave's own Hub only ran during live checks. Its PR Gate (review, revise round, approval, merge) was never used for Polyclave's own changes.
2. **Why, and what it exposes.**
   - The external lead was faster to start, and the gate's GitHub path needs a PR per Task.
   - So the two paths the product is built around have the least real use: the Hub driving a Ticket on its own, and the gate's review–revise–approve loop.
   - The bugs found in live checks (the Hub asking for a branch, generic refusals, Tickets never closing) all sat on exactly those paths.
3. **Options.**
   - **A.** From batch 7, run at least one Task per batch fully inside Polyclave: the Hub plans and dispatches it, a gate reviews and revises it, and the person approves it. The external lead only observes and records friction.
   - **B.** Move all development onto the Hub and PR Gate at once. This gives the most coverage, but every friction then blocks real work.
   - **C.** Keep the external lead, and test the Hub and the gate only in live checks.
4. **Recommendation.** A. It tests the core paths with real work, without betting the whole batch on them.

## [direction, owned by the user] The lead's job runs outside Polyclave

**Status (user, 2026-12-01):** the user will solve this part next, personally. Do not plan or dispatch work for it, and do not choose among the options below. Leave it to the user.

1. **What happened.** Planning, splitting Tasks, ordering parallel work, relaying review findings into fix Runs, running gates and merging are all done by the external lead from its own context. `scripts/lead/README.md` now writes the procedure down. Polyclave itself does not hold that procedure, so it does not survive a change of lead without that file.
2. **Why, and what it exposes.** The spec makes the Hub the lead (decisions 5 and 6). In practice the Hub has no tool to:
   - read a work list;
   - split it into Runs;
   - chain a review into a fix round outside a PR Gate;
   - wait on a set of Runs.
3. **Options.**
   - **A.** Give the Hub those tools step by step: a `wait_runs` tool, "dispatch a review of Run X" and "dispatch a fix from review Y". Then the Hub can run a batch the way `scripts/lead/README.md` describes.
   - **B.** Keep the lead external, and make the HTTP API friendlier for it: completion notifications, and a batch dispatch call.
   - **C.** Keep it as it is.
4. **Recommendation.** A, starting with the waiting and the review-to-fix chaining. B's notifications are useful either way; see the waiting item below.

## [detail, open] Workers cannot run the full gates, so the lead runs them by hand

Inside the Worker sandbox there is no `node_modules`, no loopback binding and no identity read, so Workers run only `fmt` and `clippy`. For every Run, the lead runs `scripts/lead/gate.sh` on the host and then accepts the result by hand. `host_run` exists only as a test-result source (`crates/polyclave-store/src/test_results.rs`); nothing runs it.

**Proposed fix:**
- When a Run reaches `done`, the host runs the configured gate commands in a fresh worktree at the exact `result_sha` and records them as `host_run` results.
- A failure goes back to the Worker as a correction, with the failing output.
- The commands come from a per-repository setting.

## [detail, open] Ticket `allowed_paths` are copied by hand and go wrong

The lead types `allowed_paths` from the work list into each Ticket, and it went wrong three times:
- the wrong Ticket gave no test paths;
- batch 4 left out `DESIGN.md`;
- a live check asked for a README edit under a notes-only Ticket.

Each time a Worker was refused and the Run had to be dispatched again.

**Proposed fix:**
- Work lists carry a machine-readable header with the Ticket's `allowed_paths` and its authorized test changes, and the Ticket is created from it.
- At dispatch time, the host warns when the instructions name a path outside the Ticket.

**Implemented:** Dispatch responses include advisory warnings for recognizable repository paths outside the Ticket scope. Machine-readable work-list headers remain open.

## [detail, open] Splitting Tasks and ordering parallel work are done by hand

- Codex stopped part-way on large Tasks. The temp dir fix helped, but the lead still pre-splits Tasks (1a/1b, 2a/2b).
- When two Tasks touch the same file (`pr_gate.rs`), the lead orders them by hand to avoid conflicts.

**Proposed fix:** at dispatch, the host shows which files the open Runs on the same repository have touched. A Run whose Ticket paths overlap another running Run's changes gets a warning, or is queued behind it.

**Implemented:** Dispatch responses warn about overlapping touched files or Ticket path scopes of open Runs on the same repository. Automatic splitting and ordering remain open.

## [detail, resolved] Worker commits carry a placeholder author

`commit_and_stage` commits as `worker@example.invalid` (`crates/polyclave-core/src/stage.rs:204`). That address fails `scripts/privacy-scan.sh`, so every merge needs `git rebase --exec 'git commit --amend --reset-author'`. `docs/LESSONS.md` lesson 19 proposed using the repository's own `user.name` and `user.email`, with the `Run-Id` trailer marking Worker output. It is not done.

**Resolution:** Host staging reads and validates the source repository's configured author, refuses missing or invalid identity, and retains the Run-Id trailer. Staging fixtures configure an author explicitly.

## [detail, resolved] An external lead can only poll for Run completion

The host does not notify anyone outside the Hub when a Run finishes, so the lead polls. One polling loop silently ran for hours: zsh does not split `$left`, so it queried a joined id that never resolves.

**Proposed fix:**
- a long-poll endpoint, `GET /api/runs/wait?ids=…&timeout=…`, that returns as soon as any listed Run leaves `pending` or `running`;
- or a completion entry on the existing SSE stream that a script can follow.

The same call could back a Hub `wait_runs` tool.

**Resolution:** `GET /api/runs/wait` supplies run snapshots through long polling. `lead_mcp_tools::dispatch_wait_runs` uses it and falls back to individual polling on 404 from older daemons.

## Batch 6B Task 2 — authorized test edits

- `gate_tool_accepts_run_id_alone_and_schema_marks_defaults_optional` (`bins/polyclaved/src/hub_api/tests.rs:7081`): previously checked the schema and successful call; now also checks the default branch and first-line title, and the returned gate branch.
- `scm_events_route_to_the_owning_hub_and_wake_it` (`bins/polyclaved/src/hub_api/tests.rs:2575`): previously counted all messages in the other Hub; now counts only host messages for that assertion.
- `completion_sink_offers_gate_once_per_settled_run` (`bins/polyclaved/src/hub_api/tests.rs:7209`): previously asserted the idempotent offer row count and waited for that row; now also counts completion sink invocations and asserts one for the settle. The existing wait already checks the offer row on each event.

## Batch 6B Task 2 item 8 — authorized existing test changes

- `seatbelt_profile_denies_gcloud_home_subpath` in `crates/polyclave-adapters/tests/worker.rs:1250` provides dedicated gcloud coverage; the two existing sensitive-path tests retain their original inputs.
- The proto round-trip fixture in `crates/polyclave-proto/src/lib.rs:140` adds the neutral `status_detail: None` field; its round-trip expectation is unchanged.
- `macos_seatbelt_lets_confined_workers_stat_state_ancestors_and_agy_use_loopback_and_keychain` (`crates/polyclave-adapters/tests/worker.rs:2002`): the existing positive PTY assertion is retained; an additional assertion denies opening a separately allocated session's tty, with an unconfined positive control.
- `dsh_worker_end_to_end_stages_and_submits_with_strict_fake` (`crates/polyclave-core/tests/worker.rs:1306`), `a_turn_that_fails_during_finalization_leaves_no_dsh_overlay` (`crates/polyclave-core/tests/worker.rs:1478`), and `dsh_worker_cleans_up_scratch_dir_on_normal_end` (`crates/polyclave-core/tests/worker.rs:1568`) retain their assertions and use the same shared `PassThroughIsolation` implementation instead of three identical local definitions.

## Batch 6B Tasks 3–4 — standing test-literal additions and authorized browser test extension

- `pr_gate_is_async_enforces_i1_recovers_stalled_and_merges_clean_pr` uses a separate open Ticket and Run for stalled-gate recovery because the preceding merge legitimately auto-closes the first Ticket; existing assertions remain unchanged.
- `pr_gate_review_mode_round_trips` (`crates/polyclave-proto/src/lib.rs:146`): adds the neutral fields `merge_mode: RepoMergeMode::Human` and `extra_sensitive_paths: Vec::new()` to `RepoScmSettingDto` under the standing test-literal authorization; its round-trip assertion is unchanged.
- `repository_override_defaults_and_local_fallback` (`bins/polyclaved/src/hub_api/tests.rs:6921`): adds neutral `merge_mode: None` and `extra_sensitive_paths: None` to `PutRepoScmSettingReq` under the standing test-literal authorization; its assertions are unchanged.
- `apps/polyclave-app/ui/tests/repo-scm-settings.mjs`: extended as authorized by Batch 6B Task 4 item 13 to cover the 3-way `merge_mode` selector (`human`, `direct`, `by_risk`), `extra_sensitive_paths`, `designated_merger` disablement, and honest error rendering when `scmAccounts()` or `repoScmSettings()` fails, while preserving all existing assertions.

## [detail, scheduled 2026-12-04] 2026-12-03 user decisions that need code (spec decisions 21–26)

Recorded by the merge reviewer on 2026-12-03 from a design-versus-code audit with the user.

**Scheduled (2026-12-04), see `docs/superpowers/plans/2026-12-04-polyclave-v5-roadmap.md`:** item 1 → batch 8 Task 1. Item 2 is superseded by the design phase (spec decisions 29–31, batch 10). Item 3 → batch 8 Task 3 (limit and report) and batch 11 (manager routing; the open detail on manager choice is answered by decisions 31–32). Item 4 → batch 14. Item 5 → batch 17.

1. **One Hub session per project (decision 21).** Nothing enforces it today: `sessions` has no uniqueness on `(role='hub', repo_cwd)`, and `mesh_hub_session` (`bins/polyclaved/src/hub_api/http.rs:1883`) creates a separate mesh Hub per repository. Needed: enforce one Hub per canonical `repo_cwd`, route mesh dispatch to it, and decide what happens to existing duplicate Hubs (migration).
2. **The Hub reviews proposals before discussing them with the user (decision 21).** Council today sends `direction`-level choices to the user and lets the Hub decide `detail` ones. Needed: the Hub always reviews the vendors' proposals first, then brings the reviewed plan to the user.
3. **Revise limit 2, then the reviewer reports to the `manager` (decision 22).** `crates/polyclave-hub/src/pr_gate.rs:26` has `MAX_REVISE_ROUNDS = 3`; change to 2. After the 2nd revise round fails, the reviewer writes the four-part report (what happened with evidence; why, and which design assumption it exposes; 2–3 options with trade-offs; recommendation) to the project's `manager`. The `manager` writes a fix plan and dispatches it to the matching Worker, or escalates to the Hub, which notifies the user. Today the gate escalates straight to the Hub and no `manager` is involved. Open detail: which `manager` when a project has several (suggest the one whose vendor differs from both the writer and the reviewer, else the first); dispatches still count against the Ticket's `max_runs`.
4. **Real embedding model for memory (decision 25).** Replace the 128-dim hashed trigram vectors (`crates/polyclave-store/src/stage4.rs:121`) with a real embedding model in hybrid scoring with FTS5. The user picks the model later; prefer a local model, no cloud embedding API. Adding the runtime needs plan authorization for the dependency, and downloading the model needs the user's consent.
5. **Non-code tasks (decision 24): recorded only.** A task type with no worktree, no R1 and no review, for slides, spreadsheets and literature search, that replies with its result. Design later. `local_only` stays as it is.

## [detail, scheduled 2026-12-04] 2026-12-04 user decisions 27–38 (design phase, managers, routing)

Recorded by the merge reviewer on 2026-12-04. Spec decisions 27–40 and section 4.7. Scheduled in the roadmap:
- batch 8: decision 36 (heterogeneity by model vendor; `is_distinct_reviewer` in `crates/polyclave-hub/src/pr_gate.rs` compares CLI tools only, so an `agy` reviewer on `claude-opus-5.5` passes as heterogeneous to a Claude Code Worker today);
- batch 9: decisions 27, 28, 39, 40 (managers per model vendor, model floors and defaults, Hub and manager compaction and notebook, Hub model fallback — `sessions.rolling_summary` exists but no code writes it, and `hub_delta` in `crates/polyclave-store/src/hub.rs` replays every message on rebuild or a new profile; wider permissions, deep-research runtime; `CLI_TIMEOUT = 600s` in `crates/polyclave-hub/src/cli_provider.rs` must not apply to managers);
- batch 10: decisions 29–31 (signed reports, design phase, decision owners);
- batch 11: decisions 32–34 (priority list, quota fallback, two-stage consultation, messages through `polyclaved`);
- batch 12: decision 35 (milestone audits);
- batch 13: decision 37 (project identity across agents);
- last: decision 38 README contributors section. The co-author trailer rule of decision 38 applies from now on (`AGENTS.md` standing rule 6).

Answered by the user on 2026-12-04 (spec decision 39):
- MiniMax uses an OpenAI-compatible API; it is deferred to the last stage ("agent and API expansion").
- Manager floors, enforced by the host: OpenAI at least Luna (Luna, Sol, Astra), default Sol; Anthropic at least Sonnet (Fable, Opus, Sonnet; order Fable > Opus > Sonnet > Haiku), default Opus; Google at least Neon (Carbon, Neon; order Carbon > Neon > Hydrogen), default Neon; DeepSeek flash (v4.1) and pro (v4) both allowed, default flash.
- Gemini 4 order (user, 2026-12-04): Carbon above Neon, Hydrogen below Neon. Hydrogen cannot be a manager; it may still be a Worker or reviewer.

Nothing is open for the user before batch 9.
## Batch 8 Task 1 — authorized existing-test changes

- `crates/polyclave-store/src/role_presets.rs`, `existing_v10_database_upgrades_and_reopens_with_saved_settings`: set the fixture to version 10 before reopening; the reopened assertion changes 10 to 11. `legacy_v10_provider_profiles_upgrades_to_allow_agy_cli_and_dsh_cli`: set the legacy fixture to version 10 and change the reopened assertion from 10 to 11.
- `crates/polyclave-store/tests/store.rs`: `run_origin_snapshot_migrates_from_v9_keeps_the_first_snapshot_and_survives_reopen`, `test_results_table_upgrades_without_moving_the_schema_version`, `attempt_from_sha_upgrades_an_existing_ledger_without_moving_the_schema_version`, `pr_gate_status_detail_column_upgrades_existing_ledger`, `remote_intent_column_upgrades_an_existing_ledger_without_moving_the_schema_version`, and `pr_gates_gains_the_awaiting_state_and_keeps_its_rows_and_reviews` now assert version 11 instead of 10 after opening.
- `crates/polyclave-store/tests/store.rs`, `fts_multi_word_nul_safety_tag_bounds_and_hub_receipt_edge_cases`: second Hub fixture repository changes from `repo` to `repo-second`.
- `bins/polyclaved/src/hub_api/tests.rs`, `two_hub_sessions_with_the_same_request_id_get_two_remote_runs`: second Hub fixture repository changes from the first Hub's repository to that value plus `-second`. `mesh_worker_run_and_run_status_work_end_to_end_through_dispatch_remote`: expected new Hub name changes from `Mesh remote` to `Hub`.

## Batch 8 Task 2 — authorized existing test changes

- `crates/polyclave-hub/src/pr_gate.rs`: `host_and_caller_high_risk_require_two_different_vendor_reviewers`, `mandate_glob_uses_real_diff_and_fails_closed`, `full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation`, `identical_vendor_model_effort_is_rejected_but_distinct_effort_is_admitted_for_non_high_risk`, and `cross_vendor_admission_requires_enough_different_vendor_seats`: `Error::ReviewerVendor` pattern now matches `Error::ReviewerVendor(_)`; the refusal assertions remain.
- `crates/polyclave-hub/src/pr_gate.rs`: `excluded_only_ranges_require_human_review_unless_off` changes the agy reviewer model fixture from `agy` to `gemini-4-hydrogen-medium`; assertions are unchanged.
- `crates/polyclave-hub/src/pr_gate.rs`: `cross_vendor_admission_requires_enough_different_vendor_seats` changes both `different-model` fixtures to `default` so CLI defaults identify known model vendors; seat-count assertions remain.
- `bins/polyclaved/src/hub_api/tests.rs`: `pr_gate_tool_reports_same_vendor_refusal` changes the `Error::ReviewerVendor` pattern to `Error::ReviewerVendor(_)` and the old generic error string to `author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats`.
- `bins/polyclaved/src/hub_api/tests.rs`: `pr_gate_tool_reports_same_vendor_refusal` changes the `Error::ReviewerVendor` pattern to `Error::ReviewerVendor(_)` and the old generic error string to `author model vendor: Openai; refused reviewer model vendors: Openai; insufficient heterogeneous reviewer seats`.
- `bins/polyclaved/src/hub_api/tests.rs`: `pr_gate_http_reports_same_vendor_refusal` updates the old generic error string to the same model-vendor message, preserving the HTTP conflict and response assertions.

## Sidebar cleanup Task 1 — plan defect found before any code (resolved by the lead)

- **What happened:** Run `r57120ed6` (Task 1) stopped with `worker blocked` before changing any file: the work list's `hiding_a_project_keeps_its_sessions_and_runs` asked `crates/polyclave-store/tests/store.rs` to assert `RunManager::list`, but `RunManager` lives in `crates/polyclave-core/src/runs.rs` and `polyclave-core` depends on `polyclave-store`, not the reverse (`crates/polyclave-core/Cargo.toml:13`). The Worker correctly refused to add a dependency.
- **Why:** a work list written without checking the crate graph; `Store` also has no `list_sessions` (the route in `bins/polyclaved/src/routes.rs:491` reads SQL directly), so "the store test asserts the session list" was never implementable as written.
- **Resolution (detail level, lead):** the store test now counts `sessions`, `tickets`, `runs` and `attempts` rows through `store.read` and compares `hub_tickets()` before and after hiding and showing the fixture's `repo`; the HTTP-level assertion that `/api/sessions` and `/api/runs` keep their rows belongs to Task 2's browser test. The work list is corrected in `docs/superpowers/plans/2026-12-04-polyclave-v5-sidebar-cleanup.md`. Run `r57120ed6` is resolved `fail` (no commit) and the task is re-dispatched.

## Sidebar cleanup Task 3 — Review-browser scope (resolved by the lead)

- **What happened:** Run `r5594dc85` (Task 3) stopped with `worker blocked` before changing any file: it read Lead decision 7 and the "one predicate set" constraint as requiring the Review Run/council/PR Gate pickers in `apps/polyclave-app/ui/src/views/inspector.ts` (lines 290-302, 461-475, 559) to switch from `S.councils`, `S.prGates` and `visibleRuns()` to the attention selectors, which is a wider behaviour change than the task listed.
- **Why:** the constraint conflated the attention surface (count, subtab badges, Needs you navigation) with the Review browsers (history pickers). The browsers never were attention lists: today a "Runs" subtab badge can read 78 while its picker lists 283 Runs.
- **Resolution (detail level, lead):** the selectors and the three attention consumers change; the Review browsers keep every item, hidden projects' included, so a hidden project's work stays reachable. The work list's Global Constraint and Lead decision 7 now say exactly that. Run `r5594dc85` is resolved `fail` (no commit) and Task 3 is re-dispatched with the scope spelled out.

## [direction, resolved — merged 708fefc, 2026-12-08] Hub chat layout: conversation only, inline Run tags, quiet host notices

Recorded now, **not started**: it runs after `hub-hygiene` and before batch 9, on the user's order. A direction change needs a spec decision first, then a work list, and the user is asked before any dispatch.

1. **Middle column = conversation.** A Hub session's middle column shows only what the user wrote and what the Hub replied, the way Claude Code reads. Run and task cards no longer sit there at full size.
2. **Runs become inline tags.** A task mentioned in a message shows as a small tag such as `@r2e6b1edc`; clicking it opens that Run's detail in the right panel (status, attempts, progress, Open). Cards in the middle column are the thing being replaced.
3. **Host notices collapse.** `source='host'` notices such as "Host verified Worker status" become one compact line, expandable, and never bury a Hub reply.
4. **Bug: hiding the open project leaves its session on screen, and a hidden project's session keeps polling.** When the project whose session is selected is hidden, the window keeps showing that session — and it keeps loading that session's messages and memory. Seen live on 2026-12-05 with the desktop origin (`http://tauri.localhost`, Playwright at 1440): `s2b2a9348` ("p0b3 bash check") belongs to the hidden project `p0b3-bash`, stayed selected, and the page polled `GET /api/sessions/s2b2a9348/messages` and `…/memory` about every 180 ms while the center pane showed it. Done looks like: (a) hiding a project deselects any selected session of it, falling back to a visible Hub session or the Global Hub, and the UI never loads messages or memory for a session in a hidden project; (b) no polling loop on messages or memory — a session loads on selection and on change events, not on every render; (c) the sidebar follows `S.hiddenProjects` exactly as the server last returned it; (d) a browser test that hides the project of the selected session and then shows another hidden project from Settings, asserting the shown project is still in the sidebar after 1 s and that no session request repeats in that second. Check it in the desktop window (or from a Tauri origin) at 1440 and 375, not only same-origin.
5. **Bug: "Show" in Settings→Projects bounces back.** In the same live check, `PUT /api/settings/hidden-projects` answered `200` with the correct list and the sidebar showed the project (count 1 → 2), then dropped it again within 250 ms (count back to 1) with no sync and no second `PUT` in between; a reload showed it correctly. Something renders the sidebar from a stale copy of the hidden list (or of the sessions) on the path that the still-selected hidden session keeps running. This is the same fix as item 4(c), and the browser test there must cover it, because a reload hid the defect.
6. **Bug: a page reload opens a session from a hidden project.** Every reload selected `s2b2a9348` ("p0b3 bash check", project `/private/tmp/polyclave-hc/p0b3-bash/repo`, hidden) instead of the `polyclave` Hub. Cause: `apps/polyclave-app/ui/src/app.ts:114` — on refresh, when nothing is selected, it picks `sessions.find(s => s.role === 'hub')`, the first Hub session in the list, without checking `S.hiddenProjects` (loaded a few lines above), and the selection is not remembered across reloads, so every reload falls into that path. Done looks like: (a) the initial selection skips sessions whose project is hidden; (b) the last selected session (or the Global Hub) is remembered in `localStorage` and restored on load when it still exists and its project is visible, falling back to the first visible Hub session and then to the Global Hub; (c) a browser test with one hidden project whose Hub session sorts first — reload, assert the selection is a visible session and that no messages or memory request goes to the hidden one.
7. **Bug: every vendor label that is not Codex reads "Claude".** `apps/polyclave-app/ui/src/views/chat.ts:74` builds the task card's vendor tag as `r.vendor === 'codex' ? 'Codex' : 'Claude'`, so an `agy` Run and a `dsh` Run both say Claude — on 2026-12-05 that mislabelled 13 `agy` / `gemini-4-hydrogen-medium` Workers and one `dsh` review. Show the vendor's own name (`codex` → Codex, `claude` → Claude, `agy` → Antigravity, `dsh` → DeepSeek) through one mapping function, and add a browser test that renders all four and asserts each label.
8. **Bug: another session's live turn leaks into the middle column.** Sitting in `p0b3 bash check`, the user saw `polyclave` Hub's "thinking" text. Expected: live turn text is filtered by `hub_session_id`, and a background session's activity never renders in the selected session's stream.
9. **Bug: the Global Hub overview ignores hidden projects.** `apps/polyclave-app/ui/src/views/chat.ts` `overview()` loops over `hubSessions()` without filtering `S.hiddenProjects`, so the three hidden hand-check projects (`p0b3 bash`, `p0b3 github`, `p0b4 free-plan`) still appear as cards there — the place a person goes to see everything, showing what they hid. Done looks like: the overview lists only sessions of visible projects, through the same **one shared "visible Hub sessions" helper** that the sidebar and the initial selection of item 6 must use (three call sites, one definition), plus a browser-test assertion that a hidden project has no overview card.
10. **Markdown in the conversation.** `richText` (`apps/polyclave-app/ui/src/views/elements.ts:50`) renders only inline code, so Hub, Worker and reviewer reports show raw `**bold**`, `## headings`, `- lists`, tables and fenced code. Render a safe Markdown subset locally: headings, bold/italic, lists, links (no auto-fetch, `rel="noopener"`, opened externally), inline and fenced code, tables, blockquotes. No external requests, no raw HTML passthrough (escape it), and no new runtime dependency unless the work list authorizes one by name and size. Apply it to agent, user and reviewer messages; host notices stay plain. Browser test with one message containing each element plus an XSS case (`<img onerror>`, a `javascript:` link) that must render inert.
11. **A sender label for the merge reviewer.** Messages the reviewer sends through the daemon API arrive as `source='user'` and render as "YOU", indistinguishable from the person's own — which is how a reviewer's message got read as the user's. Give them their own label and style: either a message metadata field the sender sets (for example `{"author":"merge_reviewer"}`) that the API accepts from local clients, or a device-token label. The Hub's prompt must also see it as the reviewer, not as the user. Browser test that a reviewer message and a user message render with different labels.
12. **The queued-messages tray hides what is waiting.** Queued messages sit in a one-line truncated tray above the composer ("Queued messages 1 · Sends after the current turn finishes"); the user did not notice that #1272 was waiting there and thought it was lost. Show each queued message in full (expandable), say who sent it (item 11), and show how long the current turn has been running beside it, so a long turn that holds messages is visible. Browser test at 1440 and 375 with a long queued message.


Open question for the user when it starts: whether the inline tag is written by the Hub in its reply (a mention the UI parses) or attached by the host to the message that dispatched the Run. Recommendation: the host attaches it (it knows the Run id), and the UI renders any `@<run id>` found in text as the same tag so the Hub can refer to a task too.

## [detail, open] A decision note is lost when the Review panel re-renders

`apps/polyclave-app/ui/src/views/inspector.ts` builds the decision note as a plain `areaField`, and `renderInspector` re-renders after the Run detail arrives (and on every sync). Text typed in that field before the second render is wiped, so a decision can arrive with an empty note — the UI then refuses it with its own hint and the person has to type again. The browser test `tests/hub-hygiene.mjs` now refills the note on each attempt to stay stable, which is the symptom, not the fix. Fix: keep the note per run in module state (as `confirmAccept` already does), or give the field a `data-field` key that `withFocusPreserved` restores. Small; schedule with the hub chat layout or the next UI task.

## [detail, resolved] 2026-12-05 hub-hygiene Task 4 — Hub turn idle timeout and ceiling

- **Numbers:** idle budget `300 s` (`POLYCLAVE_HUB_TURN_IDLE_SECS`), hard ceiling `5400 s` (`POLYCLAVE_HUB_TURN_MAX_SECS`), read once per turn from the environment; invalid, zero, or empty values fall back to the defaults and log one line naming the variable.
- **Rationale:** a Hub CLI turn that is still emitting output lines is actively working, whereas a turn that produces nothing for five minutes has stalled. Replacing the fixed 600 s wall-clock `CLI_TIMEOUT` with an idle budget plus a 5400 s ceiling lets long streaming turns finish while still bounding stalled or runaway streams, and `Error::TurnTimeout` surfaces which budget ran out (`Hub turn idle for <N> s` or `Hub turn exceeded <N> s`). Worker turns and Runs are unchanged.

## [detail, resolved] 2026-12-05 hub-hygiene review findings that changed the work list

- **Finding 4 — withdraw's error type.** The work list said `Error::ConflictError` for a message that is not withdrawable. The code returns `Error::Invalid` with a detail text and the route maps it to `409 conflict`, because `ConflictError` carries no message and a refusal must state its cause (Batch 3 Hard rule). The work-list line now says `Invalid`, with the reason.
- **Finding 5 — an unlisted test file.** `bins/polyclaved/tests/dsh_hub.rs` came with Task 5 but was not named in the list. It is kept: it covers a turn that finishes normally and one that is cancelled, which the `polyclave-os` unit tests cannot.
- **Finding 6 — commit attribution.** The Gemini Worker commits on this branch carry no `Co-authored-by:` trailer in several cases; Gemini's official trailer address is not published, and inventing one is forbidden (spec decision 38). The two commits that do name a vendor (`792b489`, `b893cb9`) were written by hand by the Worker; the rest say `Run-Id` only. Recorded here instead of rewriting pushed commits.

## [direction, resolved — merged 430c06d] Project delete: remove every Polyclave record of one project

Recorded now, **not started**: it runs after `hub-chat-layout` and before batch 9, on the user's order. A new feature needs a spec decision first, then a work list, and the user is asked before any dispatch.

1. **Where.** Settings → the project list gains a delete action for one project. The identity is `repo_cwd`, the same key the sidebar, the hidden list and the review browsers use.
2. **What goes.** Every row that belongs to that project: sessions, messages, turns, attempts, results, evidence, Runs, PR gates, tickets and their extensions, memories and their revisions, skills and rules attached to the project, review policy and repo-scm settings, the hidden marker, and the rest of the roughly 43 foreign-key edges. One transaction; the whole delete rolls back if any statement fails, and the person sees the failure rather than a half-deleted project.
3. **What stays.** Every other project, untouched and verifiable row by row. No file under the project's directory is removed, and nothing on GitHub — pull requests, branches, comments — is touched. Deleting is a Polyclave-side operation only.
4. **When it refuses.** If the project has a Run that is pending or running, or a turn that is currently running, the delete is refused and the refusal names the Run or the turn. A stale lock must not block it forever; a live one must.
5. **How it asks.** A second confirmation in the interface states how many records of each kind will disappear (sessions, Runs, gates, messages, …) and that it cannot be undone. The recommendation is to copy the database file before deleting, and the dialog names its path.
6. **Tests.** After a delete, no table holds a row for that project; every other project's rows are unchanged (a fixture with two projects, compared before and after); a live Run makes the request fail with its own error; a browser test covers the confirmation dialog and the project disappearing from the list afterwards.
7. **Manual check in the real Tauri window.** Deleting from the desktop window is also the first `DELETE` on a new route, so it proves the batch 8.1 CORS fix for that method the way `PUT` was proven for the hidden switch.

First use: the three hidden hand-check projects under `/private/tmp/polyclave-hc/` — `p0b3-bash/repo`, `p0b3-gh/repo` and `p0b4-free/repo`, which hold 6 sessions, 22 Runs, 11 PR gates and 103 messages between them. They are the fixture for the browser and manual checks, and deleting them is the acceptance the user cares about.

## [direction, resolved — merged b2ccc87, 2026-12-06] Hub turns end by activity, not by a wall clock (spec decision 41)

The user's decision after turn 928 recorded `53d2ca1` and was then killed by `Hub turn idle for 300 s` with no reply: the hub-hygiene Task 4 budgets only count stdout lines, while much real lead work is silent (`cargo build`, `cargo test`, a CI wait, `wait_runs` with its own 300 s default). The 5400 s ceiling also ends long but healthy turns. T3 Code and Orca have no wall-clock limit on a turn and pause the clock while a tool is open.

Replaced by activity (work list: `docs/superpowers/plans/2026-12-05-polyclave-v5-hub-turn-liveness.md`):

- **No ceiling.** A turn ends when the provider process exits; exit or crash fails at once with that reason.
- **Quiet is not stuck.** After 10 minutes without a line the host checks every 60 s, and the quiet clock resets when any of these holds: a line arrived; an MCP request of this turn arrived (the daemon records it per turn); a descendant under `POLYCLAVE_TURN_SCOPE` is running other than the turn's own long-lived MCP server children; the process tree's CPU time went up.
- **Only 15 minutes with none of those ends it**, with `Stopped after 15 min with no activity (no output, no tool call, no running command). Send a message to continue.` The turn holds the session while the person is often away, so it ends rather than only warns.
- **Configuration:** `POLYCLAVE_HUB_TURN_QUIET_SECS` (10 min) and `POLYCLAVE_HUB_TURN_LIMIT_SECS` (15 min), check interval 60 s; `POLYCLAVE_HUB_TURN_IDLE_SECS` and `POLYCLAVE_HUB_TURN_MAX_SECS` are gone.
- Until this merges, the live daemon runs with the stop-gap `POLYCLAVE_HUB_TURN_IDLE_SECS=7200` and `POLYCLAVE_HUB_TURN_MAX_SECS=86400`.

## [detail, open] `scm_events_route_to_the_owning_hub_and_wake_it` is flaky on a loaded runner

On 2026-12-06, macOS CI failed on `bins/polyclaved/src/hub_api/tests.rs:2865` with `hub-b has only its own event: left 2, right 1` — the other project's Hub had two host observations where the test expects one. The same commit's parent (a code change) had passed the identical test, the test is not new on this branch (it came with `0909e68` on `main`), and a re-run was green. Something records the SCM observation twice when the event and a poll race; the test should either wait for the count to settle or the recorder should de-duplicate by event id. Not fixed here: it is outside this branch's scope.

On the same day, `windows-latest` failed on `crates/polyclave-core/tests/worker.rs:704` in `revision_commit_and_stage_preserves_prior_attempt_changes_with_partial_paths` with `Os { code: 10060, kind: TimedOut }` — a loopback connection that timed out on a loaded runner; the test is unchanged by this branch (`1255106` on `main`) and the re-run was green. On 2026-12-06 the `scm_events_route_to_the_owning_hub_and_wake_it` failure became reliable on macOS CI: it failed on run 47614348888 twice in a row, on a docs-only commit, while the branch head built minutes earlier was green — `hub-b` ends up with two host observations for one event (`left 2, right 1`). That blocks the gate of every push to `main` until it is fixed, so it is no longer a note: the next job on `main` must either de-duplicate the observation by event id or prove why two are written. Two pre-existing flakes hit this branch's gate in one evening; both pass on re-run, both are worth hardening (de-duplicate by event id; give the fake worker's connect a retry or a longer timeout) before either is relied on as a gate signal.

## [direction, resolved — merged f1fe918, 2026-12-06] Worker sandbox: keep the sandbox, keep every permission work needs

Recorded now, **not started**: it runs right after `hub-turn-liveness` and before `hub-chat-layout`, on the user's order, and its work list is written when the liveness branch merges. Windows process isolation stays out of scope for now (the user: "later").

What holds today, checked with `sandbox-exec` and the same rule lines as `MacosSeatbeltIsolation::profile_for_vendor` (markers only, no secret values printed): writes outside the roots are refused; `launchctl submit` and a LaunchServices `open` of a planted `.app` are refused; a Worker's environment is the `base_environment` allowlist; host git runs with an empty `hooksPath` and no system or global config; the PR gate re-reads touched paths from the authoritative mirror.

What work needs and does not get (loosen):
1. Signals to the Worker's own children — already Task 6 of the liveness branch (`750f3c7`, `(allow signal (target same-sandbox))`).
2. Loopback for **every** vendor the way `agy` has it: `network-bind`/`network-inbound` on `localhost:*` and outbound to `localhost:*`. Today only `agy` has it, so `npm run test:browser` and a dev server cannot run in a `claude` or `dsh` Worker. Spec decision 19 already accepts this for `agy`, and the daemon still requires its bearer token, which a Worker cannot read.
3. Outbound `tcp :80`, with the same localhost-by-IP exclusion `:443` already has.

What no permission of work loses (tighten):
4. **Separate homes.** The Worker gets a Worker-writable vendor home; the Hub and the one-shot reviewer, both of which run outside Seatbelt, get a home a Worker cannot write. Today both use `isolated-homes/<vendor>` (`hub_api.rs:2541` versus the Worker write root), so a Worker can plant settings, skills, plugins or profiles (`agy` settings and skills, `dsh` profiles/plugins/skills) that an unsandboxed Hub turn then loads. Claude's Hub is covered by `--setting-sources ""`; `agy` and `dsh` loading was not verified. Logins, sessions, memory and skills must keep working in both homes — link or copy the login as today.
5. **Write scope.** `agy` and `dsh` Workers write only `<staging>/polyclave-tmp`, like Claude (`claude.rs:422-425`; `agy` also passes staging in `add_dirs`). Spec decision 19 already says worktree + vendor home + state tmp. Commits go through the host tool, so no capability is lost.
6. **Credential reads.** Each vendor may read only its own login. Add the other vendors' login files to the deny list (`~/.dsh/.credentials.yaml` is readable from any Worker today; `~/.gemini`, Claude and Codex logins likewise, per vendor), plus shell histories, browser profiles, `~/Library/Cookies`, Mail and Messages. Do **not** switch `$HOME` to default-deny, and keep package-manager configs (npm, cargo, pip) readable — installs need them.
7. **A limit to state plainly.** A same-user process's environment is readable through `sysctl KERN_PROCARGS2`, and Seatbelt cannot block it (seven variants tried). So the daemon must be started with a clean environment, and the Codex Hub MCP token must be passed by a private file rather than `POLYCLAVE_MCP_TOKEN` in the environment.

**Acceptance.** For every vendor, a live Worker run still logs in, edits, runs `cargo test` and `npm run test:browser`, starts and stops its own dev server, and fails cleanly — not by hanging — on an action it is refused; plus profile unit tests for each rule change.

## [direction, resolved — merged 8eb88dd, 2026-12-06] The lead as secretary, every result through the gate, parallel jobs, turns that do not wait (D1–D4)

The user's decisions, recorded as spec decisions 42–45 after turn 930 ran for hours inside one turn: it dispatched Runs one after another and waited for each, then did gates and CI by hand, so the user's and the reviewer's messages queued behind it for hours. The host already wakes a turn with a worker receipt when a Run ends, and the product already has a PR gate pipeline.

- **D1 (decision 42).** The lead is the user's secretary: discuss direction, write plans, Tickets and work lists, dispatch, report progress and problems. It does **not** edit code, switch branches in the main checkout, run `gate.sh`, push or watch CI. After dispatching it ends its turn; results arrive as host notices, which start a new turn.
- **D2 (decision 43).** Every Worker result goes heterogeneous review → fix rounds (at most 2, then the lead) → the host pushes, opens the PR and watches CI → the gate stops at `awaiting_human_approval`. The merge reviewer checks the diff, the CI and the UI at 1440 and 375, approves, and the host merges, closes the Ticket and notifies the lead. push and merge use the host's own credentials; no agent sandbox holds GitHub credentials. **Never auto-merge** until the user switches it on after the pipeline has run cleanly.
- **D3 (decision 44).** Standard git flow for parallel work: each job gets its own branch from the latest `main`; two jobs run in parallel only if they touch no common files; when one merges, the other rebases onto the new `main` and re-runs CI before approval. Concurrency is configurable, default 2 jobs and 3 local Runs.
- **D4 (decision 45).** Hub turns must not be blocked by running Runs: `hub_claim` refuses today while a Run of the session is pending or running (`crates/polyclave-store/src/hub.rs:268-276`), so ending a turn after dispatch would let no new message in and early receipts would wait for the last Run.

Queue: `hub-turn-liveness` (merged) → **ci-noise** (`2026-12-06-polyclave-v5-ci-noise.md`) → **hub-secretary-loop** (`2026-12-06-polyclave-v5-hub-secretary-loop.md`) → **worker-sandbox** → **gate-pipeline** (`2026-12-06-polyclave-v5-gate-pipeline.md`) → hub-chat-layout → project-delete → batch 9.

**Interim, effective now and needing no code:** do not wait for Runs inside a turn — dispatch, report briefly and end the turn; the worker receipt wakes the lead. Until item 1 of the secretary loop merges this helps only between Runs, because a new turn still needs the session's Runs to be quiet. `hub-turn-liveness` finishes the current way for its gates and CI.

## [direction, resolved — merged 277a961, b03f28c, 1ee14dc (8.4a–c)] CLI edition: two editions on one daemon (spec decision 46)

Recorded now, **not started**: queued after `project-delete` and before batch 9, split into 2–3 jobs under the speed rules (#1223) when it comes up.

Polyclave ships in two editions on the same daemon. The desktop edition is today's `Polyclave.app`. The CLI edition has no window at all: someone who has only Claude Code and Codex (or any MCP-capable agent CLI) installs Polyclave and drives everything from inside that agent — "dispatch this to codex", review, merge. The daemon stays the single source of truth; the CLI edition adds no second engine.

What exists today (checked on `main` `b2ccc87`): the daemon runs without the UI; `polyclaved mcp-setup` prints an MCP config with a device token; `polyclaved mcp-lead` exposes 12 tools (`list_sessions`, `list_tickets`, `create_ticket`, `extend_ticket`, `close_ticket`, `dispatch_run`, `get_run`, `wait_runs`, `resolve_run`, `open_pr_gate`, `get_pr_gate`, `approve_pr_gate`).

Gaps, each its own mergeable slice:
1. **Install and setup in one step.** A `polyclaved setup` that issues the token and writes the MCP entry into Claude Code's and Codex's own config — show the diff, ask before writing, never overwrite other entries — plus a packaged install path (Homebrew formula or a release tarball), so nobody runs `cargo build`.
2. **Daemon lifecycle.** `mcp-lead` today fails with "The local daemon is not running". Start the daemon on demand from `mcp-lead` (same binary, detached, loopback only, one instance through the existing lock), offer an opt-in login service (launchd on macOS), and add stop and status commands.
3. **First run without a UI.** MCP tools to register a project (repo path → project + Hub session, the same validation as the UI), list and hide projects, read and set the review policy and the SCM policy — everything the UI's onboarding does must be reachable by tool.
4. **Attention without a UI.** What reaches a CLI user when a Run fails, stalls or needs approval: at least the tool results (`wait_runs` returns it) and an optional system notification. No silent waits.
5. **A short "CLI quick start"** doc: install, setup, first dispatch, approve, merge.

**Order note:** `worker-sandbox` (separate homes, narrowed credential reads) merges before the CLI edition is offered to other people, because the CLI edition widens who runs Workers.

**Acceptance (real path, per #1223):** on a clean `HOME` with only a fake `claude` and a fake `codex` on `PATH`, install from the packaged artifact, run setup, then from an MCP client register a repo, create a Ticket, dispatch a codex Run, wait for it and read the result — with no browser and no manual daemon start; and assert the test fails on today's `main`.

## [direction, resolved — role notes in docs/lessons/ since 56fb606; runtime injection tracked in the v5 roadmap] Role lessons: every role learns from its own mistakes (spec decision 47)

Recorded now, **not started**: it runs after every job already queued is merged — `ci-noise`, `hub-secretary-loop`, `worker-sandbox`, `gate-pipeline`, `hub-chat-layout`, `project-delete`, `cli-edition`, and Batch 9.

`docs/LESSONS.md` is one shared history written mostly from the lead's and reviewer's view. This job adds one short lessons document per role, so each role reads only what changes how it works.

**Documents:** `docs/lessons/lead.md` (planning, splitting jobs, work lists, dispatching, reporting), `docs/lessons/manager.md` (Batch 9's per-vendor manager: models and effort, reviewing Worker output, when to escalate), `docs/lessons/worker.md` (implementing a Task: reading the list against the code, conflicts, tests, sandbox limits, receipts), and `docs/lessons/reviewer.md` only if the material supports it. `docs/LESSONS.md` stays as the full history; each role item is a one- or two-line rule, titled as the rule, linking to the LESSONS entry or evidence it comes from.

**Sources, all of them, not a sample:** every Worker Run in the daemon — status, attempts and, for each non-done Run, the evidence (`blocked_reason`, `receipt_not_done`, `worker_claim`, test results) through `GET /api/runs` and `/api/runs/<id>` (318 Runs as of 2026-12-06; ignore the fake-codex fixture Runs of 2026-11-30); every report in `docs/superpowers/reviews/` for what reviewers caught and missed; `PLAN-ISSUES.md` and `HANDOFF.md` for Worker conflicts, flakes, self-review findings and merge verdicts; and `docs/LESSONS.md` 1–45 so nothing is duplicated.

**What goes in (the user's standard):** only lessons reusable on a different task — if it would not change how that role plans or checks the next task, leave it out. No duplicates: when a pattern recurs, add the evidence to the existing item instead of a new one. Each document stays at 1–2 pages, because a Worker reads it at the start of every Run and token cost matters.

**Wiring:** the Worker's instructions (or the host's Worker preamble) point to `docs/lessons/worker.md`, the manager's to `manager.md`, `scripts/lead/README.md` to `lead.md`. The lead playbook gains a step: when a job merges, add any new reusable lesson to the right role document in the same docs commit as the merge notes.

**Split:** Task 1 is the analysis and the three or four documents (docs only); Task 2 is the wiring into the Worker preamble and the playbooks, with a test that a dispatched Worker's instructions reference `worker.md`. Report `early check ready` after Task 1 so the content is reviewed before the wiring.

## [detail, open] `connect_loopback` busy-spins on a refused connection

`crates/polyclave-core/tests/worker.rs` retries transient loopback errors with `yield_now()`, so a listener that never starts spins for the full 10 s. Not blocking (it only runs on failure), but a short `park_timeout` between attempts is kinder to a loaded runner. Fold it into the next change that touches that file.

## [detail, resolved] 2026-12-06 — a wildcard bind is accepted: a Worker dev server may answer on the LAN

`(allow network-bind (local ip "localhost:*"))` — now given to every vendor's Worker — accepts a bind to `0.0.0.0`, not only to `127.0.0.1`: the sandbox language has no token that means "loopback addresses only" (a literal `127.0.0.1` address is rejected by `sandbox-exec` as "host must be * or localhost"). So a Worker's dev server answers on the machine's other interfaces unless the port is firewalled. The rule still buys the permission work needs; it does not buy interface isolation. **User decision (2026-12-06): accepted as is.** A Worker's dev server answering on the LAN is fine, because Mesh comes later and the machine will talk across hosts anyway; no helper and no firewall rule. This does not touch the other loopback limit: **outbound** loopback stays restricted to the MCP port plus a reserved per-Run dev port range (Task 1 of `2026-12-06-polyclave-v5-worker-sandbox.md`), because a connect to an unrelated local service — an unsandboxed app's inspector socket above all — is a sandbox escape.

## [detail, resolved] 2026-12-06 — agy's language server opens an ephemeral loopback port that cannot be pinned

`agy`'s language server binds an OS-chosen ephemeral loopback port (`127.0.0.1:0`, observed in batch 6A Task D: `language server failed to start: listen tcp 127.0.0.1:0: bind: operation not permitted`), and neither `agy --help` nor `agy acp --help` accepts a port flag for the language server (`--ide-mcp-port` only configures the host IDE tools MCP server).

**Resolution (2026-12-06):** Smoke-tested twice on agy 1.5.25: the old error was a **bind** denial, and `(allow network-bind (local ip "localhost:*"))` plus `(allow network-inbound (local ip "localhost:*"))` are already allowed for every vendor. `agy acp` runs its language server in the same PID, listens on two random loopback ports, and **never connects to them**; with all outbound loopback denied, `initialize`, `session/new`, and a real prompt still worked (`PONG`, `stopReason: end_turn`), with two `LISTEN` sockets, one outbound `:443`, and zero loopback `ESTABLISHED`. `Vendor::Agy` therefore drops `(remote tcp "localhost:*")` and uses the same MCP port + per-Run `POLYCLAVE_DEV_PORTS` outbound loopback rule as `Claude`, `Dsh`, and `Codex`. **Re-run the agy smoke check after each major agy upgrade**, in case a future agy starts using loopback between processes.

## [detail, open, gate-pipeline or the audit] Workers cannot run the full workspace tests inside their sandbox

Nested `sandbox-exec` is refused inside a Worker's Seatbelt sandbox, so the macOS seatbelt tests in `crates/polyclave-adapters` fail for every Worker (`11 macOS sandbox tests failed because sandbox-exec was denied by this environment`). A Worker that reads that as "the workspace is red" stops and submits a partial slice — this explains a run of "worker reported the work incomplete" on `run-cleanup` (r007911ff ran 100 s, 25 tool calls, then stopped after seeing it).

Two things to settle, both worth doing before the audit:
1. The Worker preamble (`crates/polyclave-core/src/runner.rs`, `worker_instructions`) should say how to verify when the full suite cannot run here: `cargo test --locked --offline --workspace --exclude polyclave-adapters` plus `cargo test --locked --offline -p polyclave-adapters -- --skip seatbelt --skip sandbox`, and that host CI runs the full suite.
2. Say explicitly that an environment limit is not a reason to submit a partial slice; only a real design conflict is.

## [detail, open, for the pre-Batch-9 audit] Hub visibility and branch handoff gaps

1. The Hub's host tools cannot read Run status, Attempt status, turn end reason, or the event timeline. For a Run without a result, `get_run_diff` says only "no result or observed SHA" and cannot distinguish running, blocked, interrupted, or failed. Run `rdbc54949` stopped blocked after 11 seconds, and the lead could not see it.
2. The host diff guard refuses its own guard code, making a Run touching these secret checks unreadable to the lead and Reviewer. This occurred in `rd268238b`.
3. A lead without shell access cannot move its own job branch to a Run's result branch, and a Ticket's allowed paths cannot be widened once created. The gate-pipeline's local merge should cover the branch move.
4. Per-Run PR gates still push before review; retire them or move them to the job-branch order once job-branch gates are in use (gate-local B1, option A).
5. Job-branch host checks are off by default until gate-sandbox lands (gate-local review finding 2).

## [detail, resolved] 2026-12-07 gate-review Task A1 — where the PR gate stops short of decision 43 and the job flow

1. **What the PR gate does today (step by step):**
   - **Keying and admission:** Every gate is keyed on a single `run_id` (`crates/polyclave-store/src/stage2.rs:197`, `pr_gates` table) and enforces at most one active/armed gate per Run (`stage2.rs:777-789`). `pr_gate_defaults` (`bins/polyclaved/src/hub_api.rs:2053-2120`) defaults `branch` to `polyclave/<runId>` (`hub_api.rs:2109`). `prepare_pr_gate_run` (`hub_api.rs:2123-2271`) binds `base_sha`/`base_branch` to the Run's admission baseline (`hub_api.rs:2216-2222`), `head_sha` to `verified_result_sha` (`hub_api.rs:2224-2238`), and `touched_paths` to the Ticket's `allowed_paths` (`hub_api.rs:2245`). Gates enter via `POST /api/pr-gates/{id}/run` (`bins/polyclaved/src/hub_api/http.rs:176,1409-1455`), the Hub tool `run_pr_gate` (`bins/polyclaved/src/hub_api/tools.rs:143-194`), the lead MCP tool `open_pr_gate` (`bins/polyclaved/src/lead_mcp_tools.rs:395,448-494`), or `offer_pr_gate_for_done_locked` (`bins/polyclaved/src/hub_api.rs:1910-1988`) when `auto_gate_on_done` is set. `admit_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:1256-1365`) validates pause state, reviewer heterogeneity, and `base_sha != head_sha`, then inserts a `pending` row; `start_pr_gate_locked` (`bins/polyclaved/src/hub_api.rs:1801-1848`) spawns `execute_admitted_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:1401`).
   - **Preflight, scope, and push/PR before review:** `execute_admitted_pr_gate` checks publish-origin (`pr_gate.rs:1411-1433`), reviewer availability (`1436-1452`), GitHub repo/merger preflight and `confirm_review_base` (`1454-1518`), 3-layer `touched_paths` scope with 1 worker bounce (`1522-1603`), and `reviewable_diff` (`1607-1618`). For non-`LocalOnly` gates, it then calls `push_verified_sha` (`1626-1655`) and `open_or_find_pr` (`1657-1673`) **before** dispatching AI review.
   - **Review dispatch and modes:** `ReviewMode::Off` skips AI review and stops at `AwaitingHumanApproval` (`1679-1704`). Otherwise the gate transitions to `Reviewing` (`1721-1727`) and dispatches chunked reviews in disposable worktrees (`1788-1835`):
     - `DailyHeterogeneous` selects 1 distinct-vendor reviewer (2 if `is_high_risk`, `1310-1333`) for 1 round (`1731-1735`).
     - `TokenSaverBlind` runs 1 round across configured/blind seats with vendor/model names redacted (`1854-1867`).
     - `MilestoneCrossReview` runs 2 rounds (`1731-1735`), redacting and passing round-0 summaries into round 1 (`1739-1763`).
     Reviews are submitted to GitHub (unless `LocalOnly`) and stored via `record_pr_review` (`1879-1933`).
   - **Revise rounds and escalation:** `MAX_REVISE_ROUNDS` is `2` (`pr_gate.rs:27`, clamped `1..=10` at `1706-1709`). If any reviewer returns `ReviewVerdict::Revise` and `gate.revise_rounds >= max_revise_rounds` (`1945`), the gate generates an `EscalationReport` (up to 2 attempts, then `host_fallback`, `1968-1992`), transitions to `Escalated` (`2006-2009`), and enqueues a Hub notice (`2022`). Otherwise it enters `ReviseRequested` (`2034-2040`), runs `exec.revise_pr` (`2044`), re-checks `touched_paths` (`2057-2080`) and `reviewable_diff` (`2083-2092`), disables remote auto-merge if armed (`2096-2107`), pushes `new_head` with `Some(current_head)` CAS (`2110-2136`), updates `head_sha`, and loops.
   - **Statuses, CI watching, and approval:** `PrGateStatus` (`crates/polyclave-proto/src/dto.rs:598-614`, `stage2.rs:205-206`) covers `pending`, `scope_violation`, `reviewing`, `revise_requested`, `awaiting_human_approval`, `awaiting_checks`, `awaiting_merger`, `approved`, `auto_merge_armed`, `merged`, `escalated`, `paused`, `failed`. Once all reviewers approve, the gate sets `Approved` (`pr_gate.rs:2148-2154`) and stops at `AwaitingHumanApproval` under `MergeMode::Human`, `LocalOnly`, or `DesignatedMerger` (`2169-2179`). Under auto-merge modes (`ByRisk`/`Auto`), it enters `AwaitingChecks` (`2244-2250`) and checks CI via `auto_merge_checked_gate` (`2256-2363`). `ScmObserver::poll_once` (`crates/polyclave-hub/src/scm_observer.rs:247-360`) polls active gates with a `pr_number`, records check runs (`284-285`), flags external merges/head mismatches (`300-359`), and drives `AwaitingChecks`. Human approval (`approve_pr_gate`, `pr_gate.rs:2422-2438` -> `merge_or_arm_approved_gate`, `2445-2559`) posts a merger request (`AwaitingMerger`) for `DesignatedMerger` or merges/arms auto-merge for `SingleAccount`/`Strict`. Errors set `Failed` (`hub_api.rs:1831`, `pr_gate.rs:1471-1480`), and daemon restart escalates in-flight gates (`recover_stalled_pr_gates`, `pr_gate.rs:1369-1392`, `bins/polyclaved/src/main.rs:117`).
   - **Repositories with no GitHub remote (`ScmPolicy::LocalOnly`):** `execute_admitted_pr_gate` sets `local = true` and `target = None` (`pr_gate.rs:1407,1419`), skipping GitHub preflight, `confirm_review_base`, `push_verified_sha`, `open_or_find_pr` (`pr_number = 0`, `1674-1676`), and `submit_review` (`1915-1917`). It still runs scope, `reviewable_diff`, and AI review/revise locally, then stops at `AwaitingHumanApproval` (`2169-2179`). Approval routes to `approve_local_pr_gate` (`bins/polyclaved/src/hub_api.rs:1728-1783`), which fast-forwards `polyclave/<runId>` (`publish_result_branch`, `1754`), marks the gate `Merged` (`1769`), closes the Ticket (`1771`), and notifies that `polyclave/<runId>` is ready to merge by hand (`1777`).

2. **The gap against spec decision 43 and the job flow:**
   - **Per-Run vs. per-job branch:** Decision 43 and the job flow accumulate multiple Tasks (each a Worker Run) onto one `lead/<job>` branch before review, push, PR, and merge review. Today's gate is bound 1:1 to a single `run_id` (`stage2.rs:197,777-789`), defaults to `polyclave/<runId>` (`hub_api.rs:2109`), and pushes/opens the PR *before* AI review (`pr_gate.rs:1625-1676`) rather than reviewing and fixing first.
   - **Unreadable review-only Runs:** No PR gate has been opened since 2026-12-02; reviews dispatched as standalone Runs cannot `submit_result` without a commit, and the Hub lacks a read-only tool to inspect a Run's status, Attempt status, end reason, report text, or verdict (`get_run_diff` at `bins/polyclaved/src/hub_api/tools.rs:538-542` only reads diffs).
   - **Local-only checks and branch handoff:** `LocalOnly` gates run no host-side check suite (`cargo fmt`, `clippy`, `cargo test`, UI checks) in place of GitHub CI, and `approve_local_pr_gate` only advances `polyclave/<runId>` without merging into `main` or moving `lead/<job>`.

3. **Options:**
   - **Option 1: Keep one gate per Task (per Run), as today.**
     - *Code touched & tests:* Minimal immediate code change; existing `pr_gates` schema, `run_pr_gate`, and `pr_gate.rs` unit tests stay intact.
     - *Behaviour for a multi-Task job:* Produces N separate `polyclave/<runId>` branches, N separate PRs, and N separate review/CI cycles for a single job, or forces the lead to bypass the gate until the last Task (which loses per-job range coverage if earlier Tasks already committed to `lead/<job>`).
     - *Failure modes:* Cross-Task regressions (e.g. an unchanged caller from an earlier commit) are missed if each gate only reviews one Run's `base_sha..head_sha`; human merge reviewers face fragmented PRs per Task instead of one coherent job branch; `LocalOnly` still leaves `lead/<job>` and `main` unmerged.
   - **Option 2: One gate for the job branch `lead/<job>`.**
     - *Code touched & tests:* Extend `pr_gates` / `RunPrGateRequest` to target a job branch (`lead/<job>`) and range (`main..lead/<job>`), reorder `execute_admitted_pr_gate` so AI review + up to 2 fix rounds happen before push/PR (or before local merge in `LocalOnly`), add host-run CI checks (Task B1) and local merge/branch move (Task B2), plus new real-path tests in `pr_gate.rs` and `hub_api/tests.rs`.
     - *Behaviour for a multi-Task job:* Tasks land on `lead/<job>`, then one gate reviews the whole job range with full context (work list, spec decisions, callers/frequency), runs fix rounds, runs host/CI checks, and stops at `AwaitingHumanApproval` for one merge review.
     - *Failure modes:* Larger diff ranges increase chunk count (`reviewable_diff` / 24-chunk cap) if a job grows too big, and mid-job `lead/<job>` fast-forwards must remain monotonic so the gate never reviews a stale base.

4. **Recommendation:** **Option 2 (one gate for the job branch `lead/<job>`).** It matches spec decision 43 and the job flow directly, gives the Reviewer the full job diff and callers across Tasks rather than isolated single-Run slices, and cleanly supports both GitHub PRs and `LocalOnly` repositories once host-side checks and local merge (Job B) land.

5. **Resolved (merge reviewer, 2026-12-07):** option 2, one gate per job branch `lead/<job>`: review and fix rounds before push, then host or CI checks, then one merge review. A job whose diff exceeds the 24-chunk limit is refused with a clear message, never reviewed in part. Job B rewrites B1/B2 as job-branch gate changes on top of `LocalOnly`.

## [detail, resolved] 2026-12-07 gate-review Task A3 — enforcing the three review sections conflicts with existing gate tests

1. **What happened.** Enforcing the three required review headings (`## Callers`, `## Safety constraints`, `## Frequency claims`), adding `work_list: Option<String>` to `RunPrGateRequest` / `ReviewWorktreeRequest`, and rewording the `"done and verified"` notice conflicted with existing tests:
   - Mock reviewers returning bare pass text (`"LGTM"`, `"Clean diff"`, `"Looks clean"`, `"ok"`) in `crates/polyclave-hub/src/pr_gate.rs` (`MockReviewer`, `PausingReviewer`, `RangeReviewer`, `PartlyAvailableReviewer`, `BlockingReviewer`), `bins/polyclaved/src/hub_api/tests.rs` (`MockReviewer`, `BarrierReviewer`), and `bins/polyclaved/src/hub_api.rs` (`reviewer_retries_missing_files_once_and_accepts_normalized_coverage`, `agy_one_shot_reviewer_uses_acp_bridge_deny_all_and_parses_outcome`).
   - Existing `RunPrGateRequest`, `ReviewWorktreeRequest`, and `PrGateRunInputs` struct literals missing `work_list: None`.
   - `done_gate_offer_is_idempotent_and_disabled_by_default` (`bins/polyclaved/src/hub_api/tests.rs`) asserting the exact `"Run {id} is done and verified; a PR gate can be opened..."` string.
   - Task A2 review-only Runs (`submit_result` / `get_run`) whose fixture report (`"Callers verified at call sites; minor doc nit.\nVERDICT: APPROVE WITH NITS"`) lacks the three headings.
2. **Resolution (merge reviewer, 2026-12-07): option A** plus two additions:
   - Authorization: "Authorized test changes, and only these: add `work_list: None` to the struct literals that stop compiling; replace the bare pass texts of the mock reviewers ("LGTM", "ok") with reports that carry the three sections; update the one exact "done and verified" notice assertion to the new wording. Every status, safety and coverage assertion stays as it is."
   - Addition 1: `offer_pr_gate_for_done_locked` (`bins/polyclaved/src/hub_api.rs`) is reworded so host verification is explicitly stated not to be a review, and the one exact assertion in `done_gate_offer_is_idempotent_and_disabled_by_default` is updated to match.
   - Addition 2: review-only Runs (`submit_result`) continue to accept reports missing sections so no report is lost, while `get_run` (`crates/polyclave-hub/src/repo_tools.rs`) flags missing headings in `missing_sections` and sets `valid_review` to `false` whenever any section or the verdict is missing.

## [detail, resolved] 2026-12-07 gate-local Task B1 — review-before-push conflicts with four existing pr_gate tests (and AwaitingChecks mode routing)

1. **What happened.** Reordering `execute_admitted_pr_gate` (`crates/polyclave-hub/src/pr_gate.rs:1585`) so AI review and fix rounds run before `push_verified_sha` (`1809-1840`) and `open_or_find_pr` (`1841-1856`) and always stopping at `PrGateStatus::AwaitingHumanApproval` conflicts with five existing tests in `crates/polyclave-hub/src/pr_gate.rs`:
   - `a_pause_between_approval_and_arming_never_reaches_github` (`pr_gate.rs:4913`): asserts `pusher.pushed.lock().unwrap().len() == 1` (expects the initial push before pause happens inside the review loop).
   - `unverified_revise_result_escalates_instead_of_reaching_review` (`pr_gate.rs:5601`): asserts `*pusher.pushed.lock().unwrap() == vec![(fix.good_head_sha.clone(), "feat/revise".to_owned())]` even though the revise Worker turned up unverified and the gate escalated.
   - `a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced` (`pr_gate.rs:5677`): uses `FlakyPusher` which succeeds on the initial push and returns `Error::Publish` on the revise push, asserting a Hub notice containing `"the branch moved"`.
   - `out_of_scope_revise_escalates_with_a_hub_notice_and_pushes_nothing` (`pr_gate.rs:5739`): asserts `*pusher.pushed.lock().unwrap() == vec![(fix.good_head_sha.clone(), "feat/scope".to_owned())]` (expects the initial head to have been pushed before the out-of-scope revise escalated).
   - `repository_modes_route_reviewed_low_and_sensitive_paths` (`pr_gate.rs:6438`): asserts `PrGateStatus::AwaitingChecks` for `MergeMode::Direct` and low-risk `MergeMode::ByRisk` on `ScmPolicy::SingleAccount`, which clashes with always stopping at `PrGateStatus::AwaitingHumanApproval`.
2. **Why.** Today's per-Run `execute_admitted_pr_gate` pushes before AI review and routes `Direct` / low-risk `ByRisk` gates directly into `AwaitingChecks` for GitHub CI polling, and those five tests pin that GitHub push-safety and auto-merge-routing behaviour. Task B1 introduces job-branch gates (`lead/<job>`) with review-before-push, host-run checks, and stopping at `awaiting_human_approval`, while the standing rules forbid changing existing tests without explicit authorization.
3. **Options.**
   - **Option A:** Apply the new order (review and fix rounds first, then host checks, always stop at `awaiting_human_approval`) only to job-branch gates on `lead/<job>`, distinguished by a persisted gate kind (`PrGateKind::JobBranch` vs `PrGateKind::PerRun`) with its own execution function. Keep per-Run `polyclave/<runId>` gates on today's push order and `MergeMode` routing, leaving all five tests untouched. Pros: preserves every GitHub safety invariant on the existing per-Run path with zero risk to existing tests, while cleanly delivering the full job-branch pipeline. Cons: per-Run gates keep push-before-review until retired or migrated in a later job.
   - **Option B:** Reorder `execute_admitted_pr_gate` for both per-Run and job-branch gates and update the five existing tests to assert the new push order and `AwaitingHumanApproval` stop. Pros: single execution order everywhere immediately. Cons: weakens/rewrites five existing GitHub safety tests in the same job as the new job-branch pipeline.
4. **Recommendation.** Option A, because it delivers the job-branch pipeline cleanly while keeping the existing per-Run GitHub safety invariants and tests untouched until per-Run gates are retired.

Resolved (merge reviewer, 2026-12-07): option A. "The new order (review and fix rounds first, then host checks, always stop at `awaiting_human_approval`) applies only to job-branch gates on `lead/<job>`. Per-Run `polyclave/<runId>` gates keep today's push order and mode routing; no existing test changes. Reason: those five tests guard GitHub safety (a paused gate never pushes, a moved branch is never forced); changing them in the same job as the new path is the risky part, and A loses nothing." Conditions: (1) job-branch gate is its own kind chosen at admission and stored on the gate row with its own execution function, keeping per-Run behaviour and existing tests unchanged; (2) a job-branch gate never pushes and never opens a PR in B1 in any SCM policy (tested on `SingleAccount` with a recording pusher); (3) the job-branch path has its own real-path test through `execute_admitted_pr_gate`; (4) the Job B plan section carries the "Not done / later job" note; (5) this item and the pre-Batch-9 audit line are recorded in `PLAN-ISSUES.md`.

## [detail, resolved] 2026-12-07 gate-local review finding 2 — host checks run Worker-written code without an OS sandbox

1. **What happened (evidence from Run `r5a19b034` finding 2).** `RealHostCheckRunner::run_check` (`crates/polyclave-hub/src/pr_gate.rs:1063-1175`) executes `cargo` (`build.rs`, proc macros, tests), `npm run typecheck`/`build`/`test:browser`, and `scripts/privacy-scan.sh` from a disposable worktree directly as unsandboxed host processes. `check_command_allowed_env` (`crates/polyclave-hub/src/pr_gate.rs:931-985`) scrubs environment variables (`CARGO_NET_OFFLINE`, `npm_config_offline`, `GIT_ALLOW_PROTOCOL=file`), but does not confine filesystem reads/writes or network access at the OS layer.
2. **Why.** Task B1 relied on environment scrubbing and a disposable worktree without wrapping check child processes in Polyclave's Seatbelt/OS sandbox profile (`worker-sandbox`), so Worker-written `build.rs`, test binaries, or UI scripts execute with the host daemon's user privileges (able to read `$HOME` / credential stores or open network sockets).
3. **Options.**
   - **Option A:** Wrap host-check execution in the `worker-sandbox` OS profile in a dedicated follow-up job (`gate-sandbox`, 2–3 Tasks) and keep job-branch host checks off by default until that lands. Pros: keeps `gate-local` small and shippable while ensuring unsandboxed host checks cannot run unexpectedly by default; gives `gate-sandbox` focused host real-path socket/credential testing. Cons: host checks stay opt-in per project until `gate-sandbox` merges.
   - **Option B:** Implement OS sandboxing inside `gate-local` directly. Pros: ships in one branch. Cons: exceeds `gate-local` scope and cannot be tested end-to-end inside a Worker sandbox where nested `sandbox-exec` is denied.
4. **Decision (merge reviewer, 2026-12-07):** **Option A — own next job `gate-sandbox` (2–3 Tasks):** run host checks under the `worker-sandbox` profile with network denied, `$HOME` and credential stores unreadable, and only the disposable worktree and check cache writable, verified by a real-path socket/credential denial test run on the host; job-branch host checks are off by default until `gate-sandbox` lands.

Resolved (merge reviewer, 2026-12-08): fixed by gate-sandbox (merged at 00f5d3e). Host checks run under a Seatbelt profile on macOS, with network denied, the real home, credential stores and state dir unreadable, and writes allowed only to the worktree, cache and scratch dirs. Without a working sandbox (failed probe, Windows, Linux) they do not run. The default is on only where the probe succeeds.

## [detail, resolved] 2026-12-08 gate-sandbox Task S1 — three existing RealHostCheckRunner tests write/read outside sandbox-writable roots and inside state_dir

1. **What happened.** Confining `RealHostCheckRunner::with_commands` under the macOS host-check Seatbelt profile denies writes/reads inside `state_dir` and outside the sandbox's writable roots (`worktree`, `CARGO_TARGET_DIR`, scratch `HOME`, scratch `TMPDIR`). Three existing tests wrote/read counter and marker files directly inside the fixture temp directory (`fix._dir.path()` / `dir.path()`, which is also `state_dir`):
   - `job_branch_gate_restart_during_awaiting_checks_reruns_unfinished_check_without_duplicate_review` (`crates/polyclave-hub/src/pr_gate/tests.rs`): wrote `fix._dir.path().join("check-runs.txt")` with `cargo_target_dir: None`.
   - `job_branch_gate_hub_recovers_awaiting_checks_on_restart` (`bins/polyclaved/src/hub_api/tests.rs`): wrote `dir.path().join("hub-restart-count.txt")`.
   - `job_branch_failing_check_stays_awaiting_checks_and_retries_through_run_route` (`bins/polyclaved/src/hub_api/job_branch_tests.rs`): wrote `dir.path().join("pass-count.txt")` and `dir.path().join("fixed-marker.txt")`.
2. **Why.** When those tests were written in `gate-local`, `RealHostCheckRunner` ran unsandboxed on the host, so placing counter/marker files in the test's `TempDir` root succeeded. Under Task S1 confinement, `state_dir` is unreadable/unwritable to check processes, and `RealHostCheckRunner` injected via `deps.check_runner` / `hub.set_check_runner` did not receive `execute_admitted_pr_gate`'s `HostCheckContext` (`cargo_target_dir`, `state_dir`, `mirror_path`, `project_checkout`).
3. **Options.**
   - **Option A:** Confine `RealHostCheckRunner` for every constructor (`ci_aligned()` and `with_commands(..)`) with no unsandboxed constructor or opt-out flag; pass gate context via a defaulted `HostCheckRunner::run_check_in_context` method so existing fakes stay unchanged; move the three tests' counter/marker files into the check cache directory (`cargo_target_dir` set explicitly in `pr_gate/tests.rs`, `hub.runs.shared_cargo_target_dir(&repo)` in Hub tests) while keeping all assertions identical.
   - **Option B:** Keep `RealHostCheckRunner::with_commands` unsandboxed or add an unsandboxed test toggle, weakening production parity.
4. **Recommendation & Resolution.** Option A.

Resolved (merge reviewer, 2026-12-08): option A. "Option A, authorized.
- RealHostCheckRunner is confined on macOS for every constructor, ci_aligned() and with_commands(..) alike. No unsandboxed constructor and no opt-out flag in non-test code.
- Gate context reaches the runner through a defaulted HostCheckRunner method, so existing fakes stay unchanged.
- The three tests may change, and only as follows: job_branch_gate_restart_during_awaiting_checks_reruns_unfinished_check_without_duplicate_review (pr_gate/tests.rs); job_branch_gate_hub_recovers_awaiting_checks_on_restart (hub_api/tests.rs); job_branch_failing_check_stays_awaiting_checks_and_retries_through_run_route (hub_api/job_branch_tests.rs). The counter and marker files move into the check cache directory the gate actually uses (set cargo_target_dir explicitly in the pr_gate fixture; use shared_cargo_target_dir(&repo) in the Hub tests). Every assertion stays the same, including the line counts (exactly 1) and the retry-needs-marker logic. Don't swap them for a counting fake: they must keep running real commands through the sandbox.
- Each changed test gets one line in the commit body naming the change."

## [detail, resolved] 2026-12-08 gate-sandbox Task S1 — Windows CI runs tests that assert host checks ran, but no sandbox means no checks

1. **What happened.** Task S1 specifies that on platforms without a verified OS sandbox (Windows, Linux), host checks do not run even when `job_branch_host_checks_enabled` is `true`, and `execute_admitted_pr_gate` records `"host checks not run: no sandbox on this platform"` and reaches `awaiting_human_approval` with zero checks run. Existing `gate-local` tests that set `set_job_branch_host_checks_enabled(..., true)` and assert `host_checks` ran/passed/failed ran unconditionally on Windows CI (`#[tokio::test]`) or on Linux (`#[cfg(unix)]`):
   - `crates/polyclave-hub/src/pr_gate/tests.rs`: `job_branch_gate_real_path_reviews_two_commits_runs_checks_and_stops_at_approval`, `job_branch_gate_failing_check_keeps_gate_and_names_command`, `host_checks_set_shared_cargo_target_dir_and_enforce_cache_free_space_guard`, `ui_host_checks_reuse_matching_node_modules_and_fail_when_missing_or_stale` (was `#[cfg(unix)]`), `job_branch_gate_restart_during_awaiting_checks_reruns_unfinished_check_without_duplicate_review`, `job_branch_gate_awaiting_checks_resumes_without_reviewer_lookup`, `ci_aligned_host_checks_include_browser_channel_and_report_missing_browser`, `host_check_streams_bounded_output_without_buffering_megabytes` (was `#[cfg(unix)]`), `job_branch_gate_host_checks_off_by_default_and_enabled_when_opted_in`.
   - `bins/polyclaved/src/hub_api/tests.rs`: `job_branch_gate_http_tool_defaults_and_single_active_enforcement`, `job_branch_auto_offer_populates_work_list_and_revises_via_worker_run` (was `#[cfg(unix)]`), `local_only_job_branch_gate_merges_main_end_to_end_and_refuses_unsafe_states`, `job_branch_gate_hub_recovers_awaiting_checks_on_restart`.
   - `bins/polyclaved/src/hub_api/job_branch_tests.rs`: `job_branch_failing_check_stays_awaiting_checks_and_retries_through_run_route`.
2. **Why.** Those 14 tests assert host-check execution (`host_checks.len()`, output, exit status, or `CountingRunner` invocation counts), whereas S1 intentionally skips host checks on non-macOS platforms because there is no sandbox there. (The remaining 5 tests that set `set_job_branch_host_checks_enabled(..., true)` — `job_branch_gate_on_single_account_never_pushes_or_opens_pr`, `job_branch_gate_requires_reviewer_and_refuses_github_approval`, `github_mode_job_branch_gate_approval_refuses_with_later_job_message`, `local_only_job_branch_approve_handles_main_in_linked_worktree_clean_and_dirty`, and `local_only_job_branch_approve_refuses_when_main_moves_after_approval_readiness` — do not assert `host_checks` ran and remain ungated.)
3. **Options.**
   - Gate those 14 tests with `#[cfg(target_os = "macos")]` (keeping their bodies unchanged, except the three Decision 1 fixture moves) and add a `#[cfg(not(target_os = "macos"))]` real-path test through `execute_admitted_pr_gate` with host checks enabled asserting no check runs, `"host checks not run: no sandbox on this platform"`, and `awaiting_human_approval`.
4. **Recommendation & Resolution.** Gate those 14 tests with `#[cfg(target_os = "macos")]` and add the `#[cfg(not(target_os = "macos"))]` real-path test.

Resolved (merge reviewer, 2026-12-08): "- Allowed: add #[cfg(target_os = "macos")] (or a macOS-only cfg_attr(..., ignore), whichever is the cleaner diff) to exactly those existing tests that enable host checks and assert that checks ran. Their bodies stay byte-identical. The commit body lists every test gated this way, one per line. Nothing else about them changes.
- Required in the same commit: a non-macOS test (#[cfg(not(target_os = "macos"))]) through the real gate path, execute_admitted_pr_gate with host checks enabled. It asserts that no check runs, that the gate records "host checks not run: no sandbox on this platform", and that it reaches awaiting_human_approval. That way the Windows CI still covers the job-branch gate.
- Still not allowed: an unsandboxed constructor, an env or test switch that bypasses the sandbox, or skipping a test whose assertions don't depend on checks actually running. If a test among the 11 only needs checks to run incidentally, say so in the report instead of gating it.
- Why: Windows has no sandbox, so 'checks don't run there' is the product behaviour S1 defines. Gating the tests that assert the opposite is the honest change. macOS CI keeps running them all, now inside the sandbox."

## [detail, resolved] 2026-12-08 gate-sandbox Task S3 — default-on host checks and reduced sandboxed check subset conflict with existing tests

1. **What happened.** Making job-branch host checks default ON on macOS and restricting `RealHostCheckRunner::ci_aligned()` to the offline sandboxed subset conflicted with existing tests that assumed default-off or assumed `ci_aligned()` executes `cargo test` and `npm run test:browser`.
2. **Resolution (`[detail, resolved] 2026-12-08`, reviewer decision (b), option A plus the prerequisite rule).** Default job-branch host checks ON on macOS (OFF elsewhere with `"host checks not run: no sandbox on this platform"`), restrict `ci_aligned()` to the no-network subset (`fmt`, `clippy`, protocol check, `typecheck`, `build`, `privacy-scan.sh`) recording `cargo test` and `npm run test:browser` as `"skipped: left to the host gate and CI"`, and run each check only when its prerequisite (`Cargo.toml`, `apps/polyclave-app/ui/package.json`, `scripts/privacy-scan.sh`) exists in the worktree. Authorized existing-test updates: `job_branch_gate_host_checks_off_by_default_and_enabled_when_opted_in` (`crates/polyclave-hub/src/pr_gate/tests.rs`) and `job_branch_host_checks_default_off_allows_local_approval_and_setting_hidden_from_tools` (`bins/polyclaved/src/hub_api/job_branch_tests.rs`) add explicit `set_job_branch_host_checks_enabled(..., false)` opt-out and assert `"host checks not run: disabled for this project"`; `ci_aligned_host_checks_match_github_workflows` (`crates/polyclave-hub/src/pr_gate/tests.rs`) validates the sandboxed subset and skip list against `.github/workflows`. `resume_hardening_refuses_mismatches_and_non_resumable_gates_via_http_and_tool` (`bins/polyclaved/src/hub_api/job_branch_tests.rs`) passed unchanged under the prerequisite rule and was left untouched.

## [detail, resolved] 2026-12-08 gate-sandbox fix round 2 Item C — legacy `skipped: %` upgrade conflicts with existing migration test

1. **What happened.** Item C requires running `UPDATE pr_gate_checks SET skipped=1 WHERE passed=1 AND exit_status=0 AND output LIKE 'skipped: %'` inside the `!has_check_skipped` migration branch (`crates/polyclave-store/src/stage2.rs:164-168`). The existing migration test `pr_gate_check_skipped_flag_round_trips_migrates_and_stays_distinct_from_passes` (`crates/polyclave-store/src/stage2.rs:2464-2502`) already inserts a pre-migration row `('k-legacy', ..., 'legacy-check', 0, 'skipped: legacy output', 1, 'finished', 'now')` without the `skipped` column (`stage2.rs:2464-2469`), opens `Store::open(&path)` (`stage2.rs:2472`), and asserts:
   - `!migrated.host_checks[0].skipped` (`stage2.rs:2477-2480`, `"existing migrated rows must default skipped=false"`),
   - `!after_skip.host_checks[0].skipped` (`stage2.rs:2495`), and
   - `reopened.finished_passed_pr_gate_checks(&gate.id, &gate.head_sha).unwrap() == vec!["legacy-check".to_owned()]` (`stage2.rs:2497-2502`).
   Because the standing rule and Run mandate forbid modifying or weakening existing test assertions unless explicitly authorized (and specify `changed existing tests (expected none, or the mechanical swaps in D)`), Item C cannot pass `cargo test --locked --offline -p polyclave-store` without modifying those three assertions.
2. **Why.** Commit `41a14d5` added the `skipped` column with `DEFAULT 0` and chose `'skipped: legacy output'` as the fixture string in `pr_gate_check_skipped_flag_round_trips_migrates_and_stays_distinct_from_passes` specifically to assert that all pre-upgrade rows defaulted to `skipped=false`. Item C reverses that migration rule for legacy rows matching `passed=1 AND exit_status=0 AND output LIKE 'skipped: %'`, making those three assertions obsolete.
3. **Options.**
   - **Option A (recommended):** Authorize updating `pr_gate_check_skipped_flag_round_trips_migrates_and_stays_distinct_from_passes` (`crates/polyclave-store/src/stage2.rs:2464-2502`) so `'k-legacy'` (`'skipped: legacy output'`) asserts `skipped == true` and is excluded from `finished_passed_pr_gate_checks`, alongside a second legacy row with real-pass output (e.g. `'all ok'`) that stays `skipped == false` and remains in `finished_passed_pr_gate_checks`, plus a second `Store::open` check verifying idempotency.
   - **Option B:** Drop Item C and keep `DEFAULT 0` for all pre-upgrade rows. Pros: no existing test changes. Cons: legacy prefix-skipped rows stay `skipped=0` after upgrade.
4. **Recommendation.** Option A, authorizing the exact updates to `crates/polyclave-store/src/stage2.rs:2464-2502`. Note also: SQLite `LIKE 'skipped: %'` is case-insensitive unless `GLOB 'skipped: *'` or `substr` is used; confirm whether `LIKE 'skipped: %'` is desired as specified.

Resolved (merge reviewer, 2026-12-08): item C dropped, no backfill. The "skipped:" output-prefix scheme existed only inside the gate-sandbox job (abc6543) and was replaced by the `skipped` column in b575486 before merge; main never wrote such rows, so no real database holds them. The existing migration test stays as it is.

## [detail, resolved] 2026-12-08 gate-cleanup must-fix — C1/C2 deleted unmerged failed/interrupted work; existing tests encoded it

Startup and local merge cleanup could delete failed or interrupted Runs without checking their patches against main. Three existing cleanup tests encoded that behavior.

Resolved (merge reviewer, 2026-12-08): option A for the three named one-time-cleanup tests; bare "unmerged" reason assertions become "unmerged (<status>)"; fixtures may put merged patches on main with assertions unchanged.
Resolved (merge reviewer, 2026-12-08): GitHub-confirmed per-Run paths use option (B) (PR merged, head SHA == result SHA, designated merger), implemented in the next commit.
2026-12-08: option (B) implemented for merge_immediately and ScmObserver::poll_once; a Run had earlier stopped on the lead's no-fetch wording, clarified as production-only.

agy 1.5.26 host MCP permission payload: fixture is derived; confirm with a real capture on the host.

## [detail, resolved] 2026-12-16 m00-mcode-hub Task 2 — `council_proposals` and `pr_gate_reviews` SQLite CHECK constraints reject `'mcode'` outside allowed paths

1. **What happened.** Running `cargo test --locked --offline -p polyclave-hub -- council` failed `council::tests::mcode_can_hold_council_seat_and_remains_blind_until_resolved` at `crates/polyclave-hub/src/council.rs:979` with `Err(Store)` (`SQLite CHECK constraint failed`). Inspection of `crates/polyclave-store/src/stage2.rs` shows:
   - `council_proposals` (`stage2.rs:359`): `vendor TEXT NOT NULL CHECK (vendor IN ('codex', 'claude', 'agy', 'dsh'))`
   - `pr_gate_reviews` (`stage2.rs:401` and migration table at `stage2.rs:2534`): `reviewer_vendor TEXT NOT NULL CHECK (reviewer_vendor IN ('codex', 'claude', 'agy', 'dsh'))`
   `crates/polyclave-store/src/stage2.rs` is not in Task 2's or the Owner Ticket's `allowed_paths`.
2. **Why.** `m00-mcode-worker` updated `provider_profiles` and `sessions` in `crates/polyclave-store/src/schema.sql` and `crates/polyclave-store/src/writer.rs` to allow `'mcode'`/`'mcode_cli'`, but `stage2.rs` was not updated for `council_proposals` or `pr_gate_reviews`. Because `council` writes every seat proposal to `council_proposals` and PR Gate writes every review to `pr_gate_reviews`, neither seating `mcode` in a council nor recording an `mcode` PR Gate review can succeed in the store without modifying `crates/polyclave-store/src/stage2.rs` (including a migration for existing databases).
3. **Options.**
   - **Option A (recommended):** Authorize `crates/polyclave-store/src/stage2.rs` (and `crates/polyclave-store/tests/store.rs` if a migration test is added) in the Ticket `allowed_paths`, add `'mcode'` to the `CHECK` constraints in `council_proposals` and `pr_gate_reviews`, and add idempotent table-rebuild migrations for existing SQLite databases (following the pattern in `crates/polyclave-store/src/writer.rs:517-585`).
   - **Option B:** Defer council and PR Gate persistence for `mcode` to a follow-up ticket. Cons: Task 2 acceptance ("A council test seats mcode") cannot pass without persisting `council_proposals`.
4. **Recommendation.** Option A: add `crates/polyclave-store/src/stage2.rs` (and `crates/polyclave-store/tests/store.rs`) to `allowed_paths` so `council_proposals` and `pr_gate_reviews` accept `'mcode'` in both fresh and migrated databases.
5. **Resolved (main `1b8b092`, 2026-12-16).** Allowed paths were extended on main `1b8b092` to include `crates/polyclave-store/src/stage2.rs`, `crates/polyclave-store/src/writer.rs`, and `crates/polyclave-store/tests/store.rs`. `'mcode'` was added to `council_proposals.vendor` and `pr_reviews.reviewer_vendor` CHECK constraints in `stage2.rs`, idempotent table-rebuild migrations (`upgrade_council_proposals_vendor`, `upgrade_pr_reviews_vendor`) were added in `writer.rs`, and `pre_mcode_council_proposals_and_pr_reviews_migrate_keeping_rows_and_allowing_mcode` was added in `store.rs`.
