use crate::acp::{acp_bridge_args, AcpAgent, AcpBridgeOptions, PermissionPolicy};
use crate::{
    apply_temp_dir_env, base_environment, effort_level, prepare_staging_tmp_dir,
    prepare_worker_scratch_dir, private_dir, roots, Error, WorkerCommand, WorkerContext,
    WorkerIsolation,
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

/// Builds a confined read-only Reviewer command driving `mcode acp` behind the
/// host ACP bridge.
///
/// Reviewer read-only is enforced by the Seatbelt sandbox profile (the worktree
/// is readable but not writable, while only `mcode_data_dir`, staging tmp, and
/// scratch are writable), not by the `session/request_permission` answers alone.
pub fn mcode_acp_reviewer(
    ctx: &WorkerContext<'_>,
    bridge: &Path,
    isolation: Option<&dyn WorkerIsolation>,
) -> Result<WorkerCommand, Error> {
    let isolation = isolation.ok_or(Error::IsolationUnavailable(Vendor::Mcode))?;
    let paths = roots(ctx)?;
    if std::fs::symlink_metadata(paths[0].join(".mcp.json")).is_ok() {
        return Err(Error::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "refusing to start mcode reviewer: worktree root contains .mcp.json",
        )));
    }
    let _staging_tmp = prepare_staging_tmp_dir(&paths[1])?;
    let mcode = resolve_cli_binary(ctx.executable)?;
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
        add_dirs: Vec::new(),
        model: ctx.model.map(str::to_owned),
        reasoning_effort: ctx.reasoning_effort.map(|e| effort_level(e).to_owned()),
        resume: None,
        mcp_url: Some(ctx.mcp_url.to_owned()),
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };
    let bridge_args = acp_bridge_args(&opts);
    let scratch = prepare_worker_scratch_dir(ctx.state_dir, ctx.turn_id)?;
    let isolation_roots = [paths[0].clone(), paths[1].clone(), scratch.clone()];
    let (executable, args) = isolation.verified_worker_command_for(
        Vendor::Mcode,
        bridge,
        &bridge_args,
        &isolation_roots,
        None,
        ctx.mcp_url,
    )?;
    let mut env = base_environment();
    apply_temp_dir_env(&scratch, &mut env, &[])?;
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
