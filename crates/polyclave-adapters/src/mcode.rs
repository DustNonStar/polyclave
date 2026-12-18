use crate::acp::{acp_bridge_args, AcpAgent, AcpBridgeOptions, PermissionPolicy};
use crate::{
    apply_reviewer_build_env, apply_temp_dir_env, base_environment, effort_level,
    prepare_staging_tmp_dir, prepare_worker_scratch_dir, private_dir, roots, Error, WorkerCommand,
    WorkerContext, WorkerIsolation,
};
use polyclave_os::{canonical_real_path, resolve_cli_binary};
use polyclave_proto::Vendor;
use std::path::{Path, PathBuf};

/// Returns the Polyclave-owned isolated `MINIMAX_DATA_DIR` under `state_dir`.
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

/// Builds a confined read-only Reviewer command driving `mcode acp` behind the
/// host ACP bridge.
///
/// Write permissions by role (enforced by the macOS Seatbelt sandbox profile
/// in `claude.rs` alongside ACP `PermissionPolicy`):
/// - **Reviewer** (`mcode_acp_reviewer`): the worktree is readable only (never
///   writable); only `mcode_data_dir`, staging tmp, scratch and the launcher's
///   `.mcode-active` marker directory are writable. ACP permission requests
///   use `PermissionPolicy::Reviewer`, which refuses non-host MCP / plugin
///   tool calls (including `mcode-browser`) with `reject_once_or_cancel` while
///   keeping the Polyclave `host` MCP server and non-plugin servers in
///   [`crate::REVIEWER_ALLOWED_USER_MCP_SERVERS`] allowed; mcode has no verified
///   per-session ACP flag to disable bundled plugin MCP servers without
///   mutating the shared `isolated-homes/mcode` data directory.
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
/// and shares `mcode_data_dir`, sign-in check, `.mcp.json` refusal, environment
/// cleanup and host-MCP injection with [`mcode_acp_reviewer`]. See
/// [`mcode_acp_reviewer`] for the per-role Seatbelt write rules.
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
    let data_dir = mcode_data_dir(ctx.state_dir)?;
    if !is_mcode_signed_in(&data_dir) {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "mcode data directory is not signed in; run: MINIMAX_DATA_DIR={} mcode login",
                data_dir.display()
            ),
        )));
    }
    let opts = AcpBridgeOptions {
        agent: AcpAgent::Mcode,
        executable: mcode,
        data_dir: data_dir.clone(),
        cwd: paths[0].clone(),
        add_dirs: if is_worker {
            vec![staging_tmp]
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
