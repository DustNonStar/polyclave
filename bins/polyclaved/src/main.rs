mod auth;
mod daemon;
mod hub_api;
mod lead_http;
mod lead_mcp;
#[cfg(test)]
mod lead_mcp_tests;
mod lead_mcp_tools;
mod lead_wait_cli;
mod maintenance;
mod routes;
mod service;
mod setup;

use polyclave_adapters::mcp::Mcp;
use polyclave_core::{
    mirror::MirrorManager,
    runner::{RunnerConfig, TurnRunner},
    runs::RunManager,
};
use polyclave_os::{
    create_private_dir, is_supervisor_argument, resolve_cli_binary, supervisor_exec_entry,
    write_private_file,
};
use polyclave_store::{
    maintenance::{BUILD_CACHE_SWEEP, DISK_LIMIT, WORKTREE_RECLAIM},
    Store,
};
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};
use uuid::Uuid;

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|s| is_supervisor_argument(s)) {
        std::process::exit(supervisor_exec_entry(&args[1..]).unwrap_or(125));
    }
    if args
        .first()
        .is_some_and(|s| s == polyclave_adapters::acp::AGY_ACP_BRIDGE_ARG)
    {
        std::process::exit(polyclave_adapters::acp::agy_acp_bridge_main(&args[1..]));
    }
    if args.first().is_some_and(|s| s == lead_mcp::LEAD_MCP_ARG) {
        std::process::exit(lead_mcp::lead_mcp_main(&args[1..]));
    }
    if args.first().is_some_and(|s| s == "mcp-setup") {
        std::process::exit(lead_mcp::mcp_setup_main(&args[1..]));
    }
    if args.first().is_some_and(|s| s == "setup") {
        std::process::exit(setup::command(&args[1..]));
    }
    if args.first().is_some_and(|s| s == "service") {
        std::process::exit(service::command(&args[1..]));
    }
    if args.first().is_some_and(|s| s == "status" || s == "stop") {
        std::process::exit(daemon::command(&args));
    }
    if args.first().is_some_and(|s| s == "wait") {
        std::process::exit(lead_wait_cli::command(&args[1..]));
    }
    let outcome = (|| -> io::Result<()> {
        let state = state_dir()?;
        let _lock = lock_host(&state)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let res = runtime.block_on(serve(state));
        runtime.shutdown_timeout(std::time::Duration::from_secs(5));
        res
    })();
    if let Err(err) = outcome {
        eprintln!(
            "Polyclave could not start or serve the local daemon ({err}). Check the state directory, daemon lock, and loopback port."
        );
        std::process::exit(1);
    }
}

async fn serve(state: PathBuf) -> io::Result<()> {
    let port = std::env::var("POLYCLAVE_PORT")
        .ok()
        .map(|s| s.parse::<u16>())
        .transpose()
        .map_err(|_| io::Error::other("invalid loopback port"))?
        .unwrap_or(4310);
    let api = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    let store = Store::open(state.join("polyclave.sqlite")).map_err(io::Error::other)?;
    let cache = cache_dir(&state)?;
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(&state).map_err(io::Error::other)?),
    )
    .with_cache_dir(cache);
    let host = Uuid::new_v4().simple().to_string();
    let (endpoint, mcp) = Mcp::new(store.clone(), host.clone(), Arc::new(runs.clone()))
        .listen()
        .await?;
    let (stream, _) = tokio::sync::broadcast::channel(256);
    let stream_writer = stream.clone();
    let runner = TurnRunner::new(
        runs.clone(),
        &state,
        host.clone(),
        RunnerConfig {
            supervisor: std::env::current_exe()?,
            mcp_url: format!("http://{endpoint}/mcp"),
            codex: resolve_cli_binary(Path::new("codex"))
                .unwrap_or_else(|_| PathBuf::from("codex")),
            claude: resolve_cli_binary(Path::new("claude"))
                .unwrap_or_else(|_| PathBuf::from("claude")),
            worker_isolation: polyclave_adapters::default_worker_isolation(&state),
        },
        move |run, ev| {
            let _ = stream_writer.send((run.to_owned(), ev.into()));
        },
    )
    .map_err(io::Error::other)?
    .with_agy(resolve_cli_binary(Path::new("agy")).unwrap_or_else(|_| PathBuf::from("agy")))
    .with_dsh(resolve_cli_binary(Path::new("dsh")).unwrap_or_else(|_| PathBuf::from("dsh")))
    .with_mcode(resolve_cli_binary(Path::new("mcode")).unwrap_or_else(|_| {
        std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".minimax-code/bin/mcode"))
            .unwrap_or_else(|| PathBuf::from("mcode"))
    }));
    runner.recover().map_err(io::Error::other)?;
    let sweep_runner = runner.clone();
    let sweep_task = tokio::spawn(maintenance::schedule(
        store.clone(),
        BUILD_CACHE_SWEEP,
        move || sweep_runner.sweep_build_caches(),
    ));
    let reclaim_runner = runner.clone();
    let reclaim_task = tokio::spawn(maintenance::schedule(
        store.clone(),
        WORKTREE_RECLAIM,
        move || reclaim_runner.reclaim_worktrees(),
    ));
    let limit_runner = runner.clone();
    let limit_task = tokio::spawn(maintenance::schedule(
        store.clone(),
        DISK_LIMIT,
        move || limit_runner.enforce_disk_limit(),
    ));
    store.hub_recover_inputs().map_err(io::Error::other)?;
    let _ = polyclave_hub::pr_gate::recover_stalled_pr_gates(&store);
    tokio::task::spawn_blocking(polyclave_hub::pr_gate::host_check_sandbox_available);
    let cleanup_store = store.clone();
    tokio::task::spawn_blocking(move || {
        polyclave_hub::branch_cleanup::run_one_time_cleanup_all_projects(&cleanup_store);
    });
    tokio::spawn(async {
        if let Err(err) =
            tokio::task::spawn_blocking(polyclave_hub::pr_gate::sweep_stale_check_scratch_dirs)
                .await
        {
            eprintln!("stale check scratch dir sweep task failed: {err}");
        }
    });
    store.builtin_profiles().map_err(io::Error::other)?;
    let hub = hub_api::Hub::new(
        store.clone(),
        runs.clone(),
        runner.clone(),
        host,
        state.clone(),
        stream.clone(),
    )
    .await?;
    hub.wake_idle_sessions_on_startup()
        .map_err(io::Error::other)?;
    let observer_hub = hub.clone();
    hub.start_notification_dispatcher().await;
    hub.start_mesh_heartbeat().await;
    let stop_hub = hub.clone();
    let route_stop = hub.clone();
    let result = serve_startup_tail(
        api,
        &state,
        move |token, port| {
            let auth = auth::LocalAuth::with_store(token, port, Some(store.clone()));
            routes::router(
                routes::App {
                    store: store.clone(),
                    runs,
                    runner,
                    stream,
                    hub: Some(hub),
                },
                auth.clone(),
            )
            .merge(daemon::router(auth, move || route_stop.begin_shutdown()))
        },
        async move { observer_hub.try_start_scm_observer_from_keychain().await },
        async move {
            tokio::select! { _ = shutdown_signal() => {}, _ = stop_hub.shutdown_requested() => {} }
            stop_hub.close().await;
        },
    )
    .await;
    sweep_task.abort();
    reclaim_task.abort();
    limit_task.abort();
    mcp.abort();
    result
}

pub(crate) fn local_auth_path(state: &Path) -> PathBuf {
    state.join("local-auth.token")
}

fn startup_line(port: u16, token_path: &Path) -> String {
    format!("http://127.0.0.1:{port}/ (token: {})", token_path.display())
}

fn startup_lines(port: u16, token_path: &Path, print_requested: bool) -> Vec<String> {
    let mut lines = vec![startup_line(port, token_path)];
    if print_requested {
        lines.push(
            "POLYCLAVE_PRINT_TOKEN=1 ignored (formerly development only). Use the private file shown above; the auth token is not logged.".into(),
        );
    }
    lines
}

async fn serve_startup_tail(
    api: tokio::net::TcpListener,
    state: &Path,
    make_app: impl FnOnce(String, u16) -> axum::Router,
    observer_start: impl std::future::Future<Output = ()> + Send + 'static,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    let port = api.local_addr()?.port();
    let token = Uuid::new_v4().simple().to_string();
    let token_file = local_auth_path(state);
    remove_if_present(&token_file)?;
    write_private_file(&token_file, token.as_bytes())?;
    if let Err(err) = daemon::write_metadata(state, port) {
        let _ = remove_if_present(&token_file);
        return Err(err);
    }
    let app = make_app(token, port);
    let print_requested = std::env::var("POLYCLAVE_PRINT_TOKEN").as_deref() == Ok("1");
    for line in startup_lines(port, &token_file, print_requested) {
        println!("{line}");
    }
    tokio::spawn(observer_start);
    let result = axum::serve(api, app).with_graceful_shutdown(shutdown).await;
    let token_result = remove_if_present(&token_file);
    let metadata_result = remove_if_present(&state.join("daemon.json"));
    result.and(token_result).and(metadata_result)
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let ctrl_c = tokio::signal::ctrl_c();
        let mut sigterm =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
        tokio::select! {
            _ = ctrl_c => {}
            _ = async {
                if let Some(ref mut term) = sigterm {
                    term.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

pub(crate) fn state_dir() -> io::Result<PathBuf> {
    let p = if let Some(p) = std::env::var_os("POLYCLAVE_STATE_DIR") {
        PathBuf::from(p)
    } else {
        dirs::data_local_dir()
            .ok_or_else(|| io::Error::other("no local data directory"))?
            .join("polyclave")
    };
    ensure_private_dir_canonical(&p)
}

pub(crate) fn cache_dir(state: &Path) -> io::Result<PathBuf> {
    let p = if let Some(p) = std::env::var_os("POLYCLAVE_CACHE_DIR").filter(|v| !v.is_empty()) {
        PathBuf::from(p)
    } else if std::env::var_os("POLYCLAVE_STATE_DIR").is_some() {
        state.join("cache")
    } else {
        dirs::cache_dir()
            .map(|d| d.join("polyclave"))
            .unwrap_or_else(|| state.join("cache"))
    };
    ensure_private_dir_canonical(&p)
}

fn ensure_private_dir_canonical(p: &Path) -> io::Result<PathBuf> {
    if let Some(parent) = p.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    match create_private_dir(p) {
        Ok(()) => (),
        Err(e)
            if e.kind() == io::ErrorKind::AlreadyExists
                && p.symlink_metadata()?.file_type().is_dir() => {}
        Err(e) => return Err(e),
    }
    polyclave_os::canonical_real_path(p)
}

fn lock_host(state: &Path) -> io::Result<std::fs::File> {
    let lock = state.join("host.lock");
    if lock.symlink_metadata().is_err() {
        match write_private_file(&lock, b"") {
            Ok(()) => (),
            Err(e)
                if (e.kind() == io::ErrorKind::AlreadyExists
                    || lock.symlink_metadata().is_ok())
                    && lock.symlink_metadata()?.file_type().is_file() => {}
            Err(e) => return Err(e),
        }
    } else if !lock.symlink_metadata()?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "host.lock is not a regular file",
        ));
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock)?;
    file.try_lock().map_err(|err| match err {
        std::fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
        std::fs::TryLockError::Error(err) => err,
    })?;
    Ok(file)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_32_hex_run(s: &str) -> bool {
        let mut run = 0usize;
        for b in s.bytes() {
            if b.is_ascii_hexdigit() {
                run += 1;
                if run >= 32 {
                    return true;
                }
            } else {
                run = 0;
            }
        }
        false
    }

    #[test]
    fn startup_line_has_no_token_by_default() {
        let token_path = Path::new("/tmp/polyclave-test/local-auth.token");
        let line = startup_line(4310, token_path);
        assert!(line.contains("4310"), "expected port in {line:?}");
        assert!(
            line.contains(&token_path.display().to_string()),
            "expected token path in {line:?}"
        );
        assert!(!has_32_hex_run(&line), "unexpected 32-hex run in {line:?}");
        assert_eq!(startup_lines(4310, token_path, false), vec![line]);
    }

    #[test]
    fn startup_line_never_prints_the_token_even_on_request() {
        let token_path = Path::new("/tmp/polyclave-test/local-auth.token");
        let lines = startup_lines(4310, token_path, true);
        assert_eq!(lines.len(), 2, "expected URL line + one warning");
        assert_eq!(lines[0], startup_line(4310, token_path));
        assert!(lines
            .iter()
            .all(|line| !line.contains("#token=") && !has_32_hex_run(line)));
        assert!(lines[1].contains("POLYCLAVE_PRINT_TOKEN=1 ignored"));
        assert!(
            lines[1].contains("log") && lines[1].contains("development only"),
            "expected development-only log warning in {:?}",
            lines[1]
        );
        assert!(!has_32_hex_run(&lines[1]));
    }
}
