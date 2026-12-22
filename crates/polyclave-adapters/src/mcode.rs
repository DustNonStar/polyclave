use crate::acp::{acp_bridge_args, AcpAgent, AcpBridgeOptions, PermissionPolicy};
use crate::{
    apply_reviewer_build_env, apply_temp_dir_env, base_environment, effort_level,
    prepare_staging_tmp_dir, prepare_worker_scratch_dir, private_dir, roots, Error, WorkerCommand,
    WorkerContext, WorkerIsolation,
};
use polyclave_os::{canonical_real_path, resolve_cli_binary, write_private_file};
use polyclave_proto::Vendor;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const STANDALONE_SKILL_DISABLED_STATE_KEY: &str = "standalone-skill-disabled-state";

/// Isolated `config.yaml` written into [`mcode_reviewer_data_dir`] before
/// every `mcode` reviewer launch (`review_only` Runs and one-shot/council
/// reviews).
///
/// Verified against installed `mcode` 0.8.8 (`@minimax-ai/code`):
/// - **Governing agent config for ACP sessions:** `session/new`
///   (`chunks/run-acp-command-5K2CPUXN.js:67`) calls
///   `createSession({workspaceDir, sessionId})` with no `agentName`, and
///   `session/set_mode` (`chunks/run-acp-command-5K2CPUXN.js:81` `Ww`) switches
///   only `Default`/`Plan` `interactionMode`. `_Xt` (`chunks/chunk-4MUSMSAM.js:14874`)
///   defaults `defaultAgentName` to `"mavis"` (`i7e`) and `uXt.createSession`
///   (`:14874`) binds the session to `"mavis"`. In `config.yaml`, `_l`
///   (`chunks/chunk-4P2DW7MH.js:192`) parses only `agents.default` (no
///   `agents.<name>` key exists); built-in `mavis` (`assets/agents/mavis/`) has
///   no `agent.md` `capabilityOverride` (`chunks/chunk-4MUSMSAM.js:7219`), so
///   `agents.default` flows into both `axl` -> `Y0i` (`:8490`, `:9021`) and
///   `Ler`/`UBu` -> `YBs` -> `hFc` (`:9310`, `:7227`, `:6563`).
/// - `plugins.forbidden: [mcode-browser]` (`chunks/chunk-4P2DW7MH.js:191`,
///   `chunks/chunk-4MUSMSAM.js:8396`): rejects both official and local
///   `mcode-browser` plugin loading with `FORBIDDEN_BY_CONFIG`.
/// - `agents.default.tools` (`chunks/chunk-4P2DW7MH.js:192` `Sl`/`mw`,
///   `chunks/chunk-4MUSMSAM.js:9021` `Y0i`, `:6563` `hFc`): allowlists `read`,
///   `bash`, `task_query`, `task_output`, `task_stop`, `grep`, `glob`,
///   `todowrite`, `web_fetch`, and `skill` (kept so `Q0i` fires), omitting
///   `write`, `edit`, `website_deploy`, `workspace_semantic_search`,
///   `ppt_preview`, `advisor`, and `save_run_code_script`.
/// - `agents.default.builtinTools: []` (`chunks/chunk-4P2DW7MH.js:192`):
///   omits media/account built-in tools.
/// - `agents.default.skills: []` (`chunks/chunk-4P2DW7MH.js:192`,
///   `chunks/chunk-4MUSMSAM.js:9471` `ETe`/`X6u`): excludes `space` and
///   deploy skills from the default agent capability list.
/// - `agents.default.features: { mavis: false, delegation: false, webSearch: true }`
///   (`chunks/chunk-4P2DW7MH.js:192` `yl`, `chunks/chunk-4MUSMSAM.js:9021`
///   `Y0i`/`riu`/`siu`, `:9026` `aou`, `:6563` `gFc`): removes Mavis and
///   delegation (`task`/`task_append`) tool sets while keeping `web_search`.
/// - `askUser.enabled: false` (`chunks/chunk-4P2DW7MH.js:192` `wl`, `:195`
///   `Wl`; `chunks/chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563`
///   `oye`): suppresses `questionnaireContext` so neither `ask_user` (`Rit`,
///   `:3955`) nor `request_feature_enable` (`Cit`, `:3957`) is injected.
/// - `beta.ptc: false` (`chunks/chunk-4P2DW7MH.js:195`,
///   `chunks/chunk-4MUSMSAM.js:18210`): turns off `run_code` (PTC); paired
///   with `--no-ptc` on `mcode acp` (`chunks/chunk-I7A3F6GJ.js:2`,
///   `chunks/run-acp-command-5K2CPUXN.js:81`).
/// - `beta.browserUseTooling: false` (`README.md:514-521`,
///   `chunks/chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`;
///   `chunks/chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320`
///   `resolveTurnCapability`, `:14685` `f0o`): prevents creation of the native
///   headless Chrome provider so the deferred `browser` tool is absent.
/// - `beta.threadGoal: false` (`chunks/chunk-4P2DW7MH.js:193` `mr.threadGoal`,
///   `:195` `kC`; `chunks/chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771`
///   `runtimeToolsFor`, `:14776` `JPo`): disables thread goals so `get_goal`
///   (`Pxn`) and `update_goal` (`Oxn`) are not added.
/// - **Unremovable tools:** `tool_search` and `mcp_invoke` cannot be removed
///   by any config switch in `mcode` 0.8.8 because `KOc`
///   (`chunks/chunk-4MUSMSAM.js:6526`) hardcodes `alwaysExpose: !0` into `Mkn`
///   (`:6476`); Polyclave's `host` MCP tools are normally inline (`Rkn`, `:6475`)
///   and remain reachable through `tool_search`/`mcp_invoke` if ever deferred.
pub const MCODE_REVIEWER_CONFIG_YAML: &str = "\
# Managed by Polyclave for mcode reviewer sessions (mcode-reviewer-allowlist).
plugins:
  forbidden:
    - mcode-browser
agents:
  default:
    tools:
      - read
      - bash
      - task_query
      - task_output
      - task_stop
      - grep
      - glob
      - todowrite
      - web_fetch
      - skill
    builtinTools: []
    skills: []
    features:
      mavis: false
      delegation: false
      webSearch: true
askUser:
  enabled: false
beta:
  ptc: false
  browserUseTooling: false
  threadGoal: false
";

/// Returns the Polyclave-owned isolated `MINIMAX_DATA_DIR` under `state_dir`
/// for `mcode` Worker and Hub sessions (`<state_dir>/isolated-homes/mcode`).
///
/// Nothing is copied or linked from `~/.minimax`; the user signs in once with
/// `MINIMAX_DATA_DIR=<that dir> mcode login`.
pub fn mcode_data_dir(state_dir: &Path) -> Result<PathBuf, Error> {
    let parent = state_dir.join("isolated-homes");
    let data_dir = parent.join("mcode");
    private_dir(&parent)?;
    private_dir(&data_dir)?;
    Ok(canonical_real_path(&data_dir)?)
}

/// Returns the Polyclave-owned isolated `MINIMAX_DATA_DIR` under `state_dir`
/// for `mcode` reviewer sessions (`<state_dir>/isolated-homes/mcode-reviewer`),
/// separate from the Worker directory [`mcode_data_dir`].
///
/// Nothing is copied or linked from `~/.minimax` or `isolated-homes/mcode`;
/// the user signs it in once with `MINIMAX_DATA_DIR=<that dir> mcode login`.
pub fn mcode_reviewer_data_dir(state_dir: &Path) -> Result<PathBuf, Error> {
    let parent = state_dir.join("isolated-homes");
    let data_dir = parent.join("mcode-reviewer");
    private_dir(&parent)?;
    private_dir(&data_dir)?;
    Ok(canonical_real_path(&data_dir)?)
}

/// Writes the reviewer-only `config.yaml` and disables the built-in `space`
/// skill in `<data_dir>/v2/sqlite/runtime-state.sqlite`
/// (`local_runtime_preferences` key `standalone-skill-disabled-state`,
/// verified at `chunks/chunk-4MUSMSAM.js:543`, `:7589`, `:8467`, `:9021` `Q0i`).
///
/// Must only be called on a reviewer-only data directory such as
/// [`mcode_reviewer_data_dir`], never on the shared Worker [`mcode_data_dir`].
pub fn ensure_mcode_reviewer_config(
    data_dir: &Path,
    mcode_executable: Option<&Path>,
) -> Result<(), Error> {
    private_dir(data_dir)?;
    let config_path = data_dir.join("config.yaml");
    let tmp_path = data_dir.join(format!(".config.yaml.tmp-{}", Uuid::new_v4()));
    write_private_file(&tmp_path, MCODE_REVIEWER_CONFIG_YAML.as_bytes())?;
    if let Err(err) = std::fs::rename(&tmp_path, &config_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(Error::Io(err));
    }
    disable_mcode_space_skill_in_runtime_state(data_dir, mcode_executable)
}

fn disable_mcode_space_skill_in_runtime_state(
    data_dir: &Path,
    mcode_executable: Option<&Path>,
) -> Result<(), Error> {
    let v2_dir = data_dir.join("v2");
    let sqlite_dir = v2_dir.join("sqlite");
    private_dir(&v2_dir)?;
    private_dir(&sqlite_dir)?;
    let db_path = sqlite_dir.join("runtime-state.sqlite");

    let conn = Connection::open(&db_path).map_err(|err| {
        Error::Io(std::io::Error::other(format!(
            "failed to open mcode reviewer runtime-state.sqlite: {err}"
        )))
    })?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS local_runtime_preferences (
            key TEXT PRIMARY KEY,
            value_json TEXT NOT NULL
        );",
    )
    .map_err(|err| {
        Error::Io(std::io::Error::other(format!(
            "failed to initialize local_runtime_preferences: {err}"
        )))
    })?;

    let existing: Option<String> = conn
        .query_row(
            "SELECT value_json FROM local_runtime_preferences WHERE key = ?1",
            params![STANDALONE_SKILL_DISABLED_STATE_KEY],
            |row| row.get(0),
        )
        .optional()
        .map_err(|err| {
            Error::Io(std::io::Error::other(format!(
                "failed to read standalone-skill-disabled-state: {err}"
            )))
        })?;

    let mut disabled_uris = BTreeSet::new();
    if let Some(raw) = existing {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(arr) = parsed
                .get("disabledLocationUris")
                .and_then(|v| v.as_array())
            {
                for uri in arr.iter().filter_map(|v| v.as_str()) {
                    if !uri.is_empty() {
                        disabled_uris.insert(uri.to_owned());
                    }
                }
            }
        }
    }

    for path in mcode_space_skill_candidate_paths(data_dir, mcode_executable) {
        disabled_uris.insert(path_to_mcode_files_uri(&path));
    }

    let payload = serde_json::json!({
        "version": 1,
        "disabledLocationUris": disabled_uris.into_iter().collect::<Vec<_>>(),
    });
    let payload_json = serde_json::to_string(&payload).map_err(|err| {
        Error::Io(std::io::Error::other(format!(
            "failed to serialize standalone-skill-disabled-state: {err}"
        )))
    })?;
    conn.execute(
        "INSERT INTO local_runtime_preferences (key, value_json) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
        params![STANDALONE_SKILL_DISABLED_STATE_KEY, payload_json],
    )
    .map_err(|err| {
        Error::Io(std::io::Error::other(format!(
            "failed to write standalone-skill-disabled-state: {err}"
        )))
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&db_path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn mcode_space_skill_candidate_paths(
    data_dir: &Path,
    mcode_executable: Option<&Path>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let base_data = canonical_real_path(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    paths.push(
        base_data
            .join(".builtin-skills")
            .join("space")
            .join("SKILL.md"),
    );

    if let Some(exe) = mcode_executable {
        let mut bases = vec![exe.to_path_buf()];
        if let Ok(canon) = canonical_real_path(exe) {
            if canon != exe {
                bases.push(canon);
            }
        }
        for exe_path in bases {
            if let Some(bin_dir) = exe_path.parent() {
                let mut candidates = vec![bin_dir
                    .join("assets")
                    .join("skills")
                    .join("space")
                    .join("SKILL.md")];
                if let Some(prefix_dir) = bin_dir.parent() {
                    candidates.push(
                        prefix_dir
                            .join("lib")
                            .join("node_modules")
                            .join("@minimax-ai")
                            .join("code")
                            .join("assets")
                            .join("skills")
                            .join("space")
                            .join("SKILL.md"),
                    );
                    candidates.push(
                        prefix_dir
                            .join("lib")
                            .join("node_modules")
                            .join("@minimax-ai")
                            .join("code")
                            .join("assets")
                            .join("agents")
                            .join("mavis")
                            .join("skills")
                            .join("space")
                            .join("SKILL.md"),
                    );
                    candidates.push(
                        prefix_dir
                            .join("assets")
                            .join("skills")
                            .join("space")
                            .join("SKILL.md"),
                    );
                }
                for candidate in candidates {
                    if candidate.is_file() {
                        paths.push(canonical_real_path(&candidate).unwrap_or(candidate));
                    }
                }
            }
        }
    }
    paths
}

/// Converts a filesystem path to the `files://` URI form produced by mcode's
/// `pathToFileURL(path).href.replace(/^file:/u, "files:")`
/// (`chunks/chunk-4MUSMSAM.js:592`, `:9467` `Ynr`).
pub(crate) fn path_to_mcode_files_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let normalized = stripped.replace('\\', "/");
    let with_leading_slash = if normalized.starts_with('/') {
        normalized
    } else {
        format!("/{normalized}")
    };
    let mut encoded = String::with_capacity(with_leading_slash.len() + 8);
    encoded.push_str("files://");
    for &b in with_leading_slash.as_bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_'
                    | b'.'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
                    | b':'
                    | b'@'
                    | b'/'
            );
        if keep {
            encoded.push(b as char);
        } else {
            let _ = write!(encoded, "%{b:02X}");
        }
    }
    encoded
}

/// Returns whether `data_dir` holds sign-in state from `mcode login`.
pub fn is_mcode_signed_in(data_dir: &Path) -> bool {
    let auth_dir = data_dir.join("auth");
    if let Ok(mut entries) = std::fs::read_dir(&auth_dir) {
        if entries.next().transpose().ok().flatten().is_some() {
            return true;
        }
    }
    let auth_file = data_dir.join("auth.json");
    std::fs::metadata(&auth_file).is_ok_and(|m| m.is_file() && m.len() > 0)
}

/// Returns the directory where the real mcode launcher records running
/// processes (`<install prefix>/.mcode-active/<pid>.json`), creating it when
/// missing.
///
/// mcode derives the prefix from the `install.json` above its launcher (its
/// `prefix` when `updateOwner` is `npm-prefix`, else that directory) and
/// writes the marker before it starts; there is no setting to move it. The
/// prefix is used only when it is an ancestor of the launcher. Returns `None`
/// when no `install.json` is found, as for a test fixture.
pub fn mcode_active_dir(launcher: &Path) -> Option<PathBuf> {
    let launcher = canonical_real_path(launcher).ok()?;
    let mut dir = launcher.parent()?;
    let prefix = loop {
        let install = dir.join("install.json");
        if install.is_file() {
            let parsed: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&install).ok()?).ok()?;
            let prefix = match (
                parsed.get("updateOwner").and_then(|v| v.as_str()),
                parsed.get("prefix").and_then(|v| v.as_str()),
            ) {
                (Some("npm-prefix"), Some(p)) => canonical_real_path(Path::new(p)).ok()?,
                _ => dir.to_path_buf(),
            };
            break prefix;
        }
        dir = dir.parent()?;
    };
    if !launcher.starts_with(&prefix) {
        return None;
    }
    let active = prefix.join(".mcode-active");
    private_dir(&active).ok()?;
    canonical_real_path(&active).ok()
}

/// Builds a confined read-only Reviewer command driving `mcode acp --no-ptc`
/// behind the host ACP bridge (`mcode-reviewer-tools`).
///
/// Live probe `rd7cb0a5b` showed that `mcode` executes MCP/plugin and account
/// tools (`mcode-browser`, `website_deploy`, `space_*`) inside `run_code`
/// without sending ACP `session/request_permission`, so client-side
/// `PermissionPolicy::Reviewer` refusal alone cannot stop them.
///
/// Chosen mechanism (verified in installed `mcode` 0.8.8 `@minimax-ai/code`
/// sources; applied to reviewer sessions only, leaving [`mcode_acp_worker`]
/// byte-identical and `isolated-homes/mcode` untouched):
/// - Dedicated reviewer-only `MINIMAX_DATA_DIR` at
///   [`mcode_reviewer_data_dir`] (`<state_dir>/isolated-homes/mcode-reviewer`).
///   Auth bytes are never copied or moved; if unsigned, launches fail closed
///   asking the user to run `MINIMAX_DATA_DIR=<dir> mcode login`.
/// - Reviewer `config.yaml` written by [`ensure_mcode_reviewer_config`]
///   (see [`MCODE_REVIEWER_CONFIG_YAML`] for full `file:line` citations):
///   - ACP sessions run as built-in agent `mavis` (`run-acp-command-5K2CPUXN.js:67`,
///     `:81`; `chunk-4MUSMSAM.js:14874` `_Xt`/`uXt`) and are governed by
///     `agents.default` (`chunk-4P2DW7MH.js:192` `_l`/`mw`; `chunk-4MUSMSAM.js:8490`
///     `axl`, `:9310` `Ler`/`UBu`, `:7219` `readAgentConfig`, `:7227` `YBs`).
///   - `plugins.forbidden: [mcode-browser]` (`chunk-4P2DW7MH.js:191`,
///     `chunk-4MUSMSAM.js:8396` `FORBIDDEN_BY_CONFIG`) removes the
///     `mcode-browser` plugin.
///   - `agents.default.tools` (`chunk-4P2DW7MH.js:192` `Sl`,
///     `chunk-4MUSMSAM.js:9021` `Y0i`, `:6563` `hFc`) allowlists `read`,
///     `bash`, `task_query`, `task_output`, `task_stop`, `grep`, `glob`,
///     `todowrite`, `web_fetch`, and `skill`, omitting `write`, `edit`,
///     `website_deploy`, `workspace_semantic_search`, `ppt_preview`,
///     `advisor`, and `save_run_code_script`.
///   - `agents.default.builtinTools: []`, `agents.default.skills: []`
///     (`chunk-4MUSMSAM.js:9471` `ETe`/`X6u`), and `agents.default.features:
///     { mavis: false, delegation: false, webSearch: true }` (`chunk-4P2DW7MH.js:192`,
///     `chunk-4MUSMSAM.js:9021` `Y0i`/`riu`/`siu`, `:9026` `aou`, `:6563` `gFc`)
///     remove media/account built-ins, `space` skill loading, Mavis, and
///     delegation while keeping `web_search`.
///   - `askUser.enabled: false` (`chunk-4P2DW7MH.js:192` `wl`, `:195` `Wl`;
///     `chunk-4MUSMSAM.js:8528` `kzn`, `:9021` `tMi`, `:6563` `oye`) removes
///     both `ask_user` (`Rit`) and `request_feature_enable` (`Cit`).
///   - `beta.ptc: false` (`chunk-4P2DW7MH.js:195`,
///     `chunk-4MUSMSAM.js:18210`) plus `--no-ptc` passed by the ACP bridge
///     (`chunk-I7A3F6GJ.js:2`, `run-acp-command-5K2CPUXN.js:81`) disable
///     `run_code` (PTC).
///   - `beta.browserUseTooling: false` (`README.md:514-521`,
///     `chunk-4P2DW7MH.js:193` `mr.browserUseTooling`, `:196` `$k`;
///     `chunk-4MUSMSAM.js:18209` `I0f`, `:18210` `BMf`/`r6w`, `:8320`
///     `resolveTurnCapability`) disables the native headless Chrome provider
///     and deferred `browser` tool.
///   - `beta.threadGoal: false` (`chunk-4P2DW7MH.js:193` `mr.threadGoal`,
///     `:195` `kC`; `chunk-4MUSMSAM.js:14767` `bMo`/`CMo`, `:14771`
///     `runtimeToolsFor`, `:14776` `JPo`) removes `get_goal` and `update_goal`.
///   - Unremovable by config: `tool_search` and `mcp_invoke` remain exposed
///     because `KOc` (`chunk-4MUSMSAM.js:6526`) hardcodes `alwaysExpose: !0`
///     into `Mkn` (`:6476`); Polyclave's `host` MCP tools stay reachable
///     inline (`Rkn`, `:6475`) or through `tool_search`/`mcp_invoke` if
///     deferred.
/// - `<data_dir>/v2/sqlite/runtime-state.sqlite` `local_runtime_preferences`
///   key `standalone-skill-disabled-state` (`chunks/chunk-4MUSMSAM.js:543`,
///   `:7589`, `:8467`, `:9021` `Q0i`) disables the built-in `space` skill by
///   `files://` location URI so `Q0i` filters out `space_*` deferred tools.
/// - `PermissionPolicy::Reviewer` remains active in `acp.rs` as a second layer.
///
/// Unverified until a live host probe on the rebuilt daemon: runtime tool-list
/// of real `mcode` 0.8.8 against this updated `config.yaml` (confirming
/// `ask_user`, `request_feature_enable`, `get_goal`, `update_goal`, and
/// deferred `browser` are gone, `host` `submit_result` works, and re-checking
/// `write`/`edit`, which both `Y0i` and `hFc` filter identically to
/// `website_deploy` via `agents.default.tools`).
///
/// Write permissions by role (enforced by the macOS Seatbelt sandbox profile
/// in `claude.rs` alongside ACP `PermissionPolicy`):
/// - **Reviewer** (`mcode_acp_reviewer`): the worktree is readable only (never
///   writable); only `mcode_reviewer_data_dir`, staging tmp, scratch and the
///   launcher's `.mcode-active` marker directory are writable.
/// - **Worker** (`mcode_acp_worker`): the worktree is writable (with
///   `<worktree>/.git` denied), plus `mcode_data_dir`, staging tmp, scratch and
///   `.mcode-active`. ACP permission requests use `PermissionPolicy::Worker`.
/// - Both roles keep `~/.minimax` denied for reads and writes.
pub fn mcode_acp_reviewer(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    mcode_acp_command(ctx, bridge, isolation, PermissionPolicy::Reviewer)
}

/// Builds a confined coding Worker command driving `mcode acp` behind the host
/// ACP bridge.
///
/// Shaped like `agy_acp_worker`: uses `PermissionPolicy::Worker`, passes the
/// staging tmp directory as an added dir and `ctx.thread` as the resume id,
/// and uses `mcode_data_dir`, sign-in check, `.mcp.json` refusal, environment
/// cleanup and host-MCP injection. See [`mcode_acp_reviewer`] for the per-role
/// Seatbelt write rules.
pub fn mcode_acp_worker(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    mcode_acp_command(ctx, bridge, isolation, PermissionPolicy::Worker)
}

fn mcode_acp_command(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
    permission_policy: PermissionPolicy,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Mcode))?;
    let paths = roots(ctx)?;
    let is_worker = permission_policy == PermissionPolicy::Worker;
    let role = if is_worker { "worker" } else { "reviewer" };
    if std::fs::symlink_metadata(paths[0].join(".mcp.json")).is_ok() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing to start mcode {role}: worktree root contains .mcp.json"),
        )));
    }
    let staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let mcode = resolve_cli_binary(ctx.executable)?;
    let active_dir = mcode_active_dir(&mcode);
    let data_dir = if is_worker {
        mcode_data_dir(ctx.state_dir)?
    } else {
        mcode_reviewer_data_dir(ctx.state_dir)?
    };
    if !is_mcode_signed_in(&data_dir) {
        let label = if is_worker {
            "mcode data directory"
        } else {
            "mcode reviewer data directory"
        };
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "{label} is not signed in; run: MINIMAX_DATA_DIR={} mcode login",
                data_dir.display()
            ),
        )));
    }
    if !is_worker {
        ensure_mcode_reviewer_config(&data_dir, Some(&mcode))?;
    }
    let build = is_worker
        .then(|| crate::prepared_build_target(ctx.state_dir, &paths[0]))
        .flatten();
    let opts = AcpBridgeOptions {
        agent: AcpAgent::Mcode,
        executable: mcode,
        data_dir: data_dir.clone(),
        cwd: paths[0].clone(),
        add_dirs: if is_worker {
            std::iter::once(staging_tmp).chain(build.clone()).collect()
        } else {
            Vec::new()
        },
        model: ctx.model.map(str::to_owned),
        reasoning_effort: ctx.reasoning_effort.map(|e| effort_level(e).to_owned()),
        resume: if is_worker {
            ctx.thread.map(str::to_owned)
        } else {
            None
        },
        mcp_url: Some(ctx.mcp_url.to_owned()),
        permission_policy,
        strict_resume: false,
    };
    let bridge_args = acp_bridge_args(&opts);
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let mut isolation_roots = vec![paths[0].clone(), paths[1].clone(), scratch.clone()];
    // The real launcher writes its process marker before anything else; only
    // that marker directory of the install is writable.
    isolation_roots.extend(active_dir);
    isolation_roots.extend(build.clone());
    let (executable, args) = if is_worker {
        isolation.verified_worker_command_for(
            Vendor::Mcode,
            bridge,
            &bridge_args,
            &isolation_roots,
            None,
            ctx.mcp_url,
        )?
    } else {
        isolation.verified_reviewer_command_for(
            Vendor::Mcode,
            bridge,
            &bridge_args,
            &isolation_roots,
            None,
            ctx.mcp_url,
        )?
    };
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
    if !is_worker {
        apply_reviewer_build_env(&scratch, &mut env)?;
    }
    crate::apply_worker_build_env(build.as_deref(), &mut env);
    env.retain(|(k, _)| k != "MAVIS_DATA_DIR" && k != "MINIMAX_PROFILE" && k != "MAVIS_PROFILE");
    env.push(("MINIMAX_DATA_DIR".into(), data_dir.into_os_string()));
    env.push(("POLYCLAVE_MCP_TOKEN".into(), ctx.token.into()));
    Ok(WorkerCommand {
        executable,
        args,
        env,
        cwd: paths[0].clone(),
    })
}
