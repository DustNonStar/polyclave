use crate::{auth, lead_http};
use axum::{
    extract::State,
    http::StatusCode,
    middleware,
    routing::{get, post},
    Extension, Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize)]
struct Metadata {
    pid: u32,
    port: u16,
    started_at: u64,
}

pub(crate) fn write_metadata(state: &Path, port: u16) -> io::Result<()> {
    let metadata = Metadata {
        pid: std::process::id(),
        port,
        started_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs(),
    };
    let tmp = state.join(format!(".daemon-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        polyclave_os::write_private_file(
            &tmp,
            &serde_json::to_vec(&metadata).map_err(io::Error::other)?,
        )?;
        std::fs::rename(&tmp, state.join("daemon.json"))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

async fn health() -> Json<Value> {
    Json(json!({"pid": std::process::id()}))
}
async fn shutdown(
    State(stop): State<Arc<dyn Fn() + Send + Sync>>,
    device: Option<Extension<auth::AuthenticatedDeviceId>>,
) -> (StatusCode, Json<Value>) {
    if device.is_some() {
        return (StatusCode::FORBIDDEN, Json(json!({"error":"forbidden"})));
    }
    // Fence admission before acknowledging the owner, not on a later poll.
    stop();
    (StatusCode::OK, Json(json!({"ok":true})))
}
pub(crate) fn router(auth: auth::LocalAuth, stop: impl Fn() + Send + Sync + 'static) -> Router {
    let stop: Arc<dyn Fn() + Send + Sync> = Arc::new(stop);
    Router::new()
        .route("/api/health", get(health))
        .route("/api/shutdown", post(shutdown))
        .with_state(stop)
        .layer(middleware::from_fn_with_state(auth, auth::require))
}

fn request(state: &Path, meta: &Metadata, method: &str, path: &str) -> Result<Value, String> {
    let token =
        std::fs::read_to_string(crate::local_auth_path(state)).map_err(|e| e.to_string())?;
    let (status, body) = lead_http::http_json_call(
        meta.port,
        method,
        path,
        token.trim(),
        None,
        Instant::now() + Duration::from_secs(2),
        None,
    )
    .map_err(|_| "daemon request failed".to_string())?;
    if status != 200 {
        return Err(format!("daemon returned HTTP {status}"));
    }
    serde_json::from_str(&body).map_err(|_| "invalid daemon response".to_string())
}

fn metadata(state: &Path) -> io::Result<Metadata> {
    serde_json::from_slice(&std::fs::read(state.join("daemon.json"))?).map_err(io::Error::other)
}
fn lock_free(state: &Path) -> io::Result<Option<std::fs::File>> {
    match crate::lock_host(state) {
        Ok(lock) => Ok(Some(lock)),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn start_on_demand(
    state: &Path,
    port: u16,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Result<(), lead_http::DaemonError> {
    use lead_http::DaemonError;
    if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        return Err(DaemonError::Cancelled);
    }
    let error = |err: io::Error| DaemonError::Other(format!("daemon startup: {err}"));
    let state = crate::ensure_private_dir_canonical(state).map_err(error)?;
    if let Some(lock) = lock_free(&state).map_err(error)? {
        let log_path = state.join("daemon.log");
        if log_path.symlink_metadata().is_err() {
            match polyclave_os::write_private_file(&log_path, b"") {
                Ok(()) => {}
                Err(err)
                    if err.kind() == io::ErrorKind::AlreadyExists
                        || log_path.symlink_metadata().is_ok() => {}
                Err(err) => return Err(error(err)),
            }
        }
        if !log_path
            .symlink_metadata()
            .map_err(error)?
            .file_type()
            .is_file()
        {
            return Err(DaemonError::Other(
                "daemon log is not a regular file".into(),
            ));
        }
        let log = std::fs::OpenOptions::new()
            .append(true)
            .open(&log_path)
            .map_err(error)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            log.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(error)?;
        }
        let mut command = std::process::Command::new(std::env::current_exe().map_err(error)?);
        command
            .env("POLYCLAVE_PORT", port.to_string())
            .env("POLYCLAVE_STATE_DIR", &state)
            .env_remove("POLYCLAVE_TOKEN")
            .env_remove("POLYCLAVE_PRINT_TOKEN")
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone().map_err(error)?)
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0000_0200 | 0x0000_0008);
        }
        drop(lock);
        let mut child = command.spawn().map_err(error)?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    let startup_deadline = deadline.min(Instant::now() + Duration::from_secs(10));
    loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Err(DaemonError::Cancelled);
        }
        if let Ok(token) = std::fs::read_to_string(crate::local_auth_path(&state)) {
            if !token.trim().is_empty() {
                let probe_deadline =
                    startup_deadline.min(Instant::now() + Duration::from_millis(250));
                if let Ok((200, _)) = lead_http::http_json_call(
                    port,
                    "GET",
                    "/api/health",
                    token.trim(),
                    None,
                    probe_deadline,
                    cancel,
                ) {
                    return Ok(());
                }
            }
        }
        if Instant::now() >= startup_deadline {
            return Err(DaemonError::Other(
                "timed out waiting for local daemon startup".into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}
fn running(state: &Path) -> Result<Metadata, String> {
    let meta = metadata(state).map_err(|_| "missing or invalid metadata".to_string())?;
    if meta.pid == 0 || meta.port == 0 {
        return Err("invalid metadata".into());
    }
    let health = request(state, &meta, "GET", "/api/health")?;
    if health["pid"].as_u64() != Some(u64::from(meta.pid)) {
        return Err("daemon PID does not match metadata".into());
    }
    Ok(meta)
}
/// Port of the daemon that answers on this state directory. Unlike `status`
/// it never takes the host lock, which would make a starting daemon fail.
pub(crate) fn running_port(state: &Path) -> Result<u16, String> {
    running(state).map(|meta| meta.port)
}
pub(crate) fn command(args: &[OsString]) -> i32 {
    let status = args[0] == "status";
    let json_output = status && args.len() == 2 && args[1] == "--json";
    if (!status && args.len() != 1) || (status && args.len() != 1 && !json_output) {
        eprintln!("usage: polyclaved status [--json] | stop");
        return 1;
    }
    match execute(status, json_output) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("daemon lifecycle: {err}");
            1
        }
    }
}
fn execute(status: bool, json_output: bool) -> Result<i32, String> {
    let state = crate::state_dir().map_err(|e| e.to_string())?;
    if let Some(_lock) = lock_free(&state).map_err(|e| e.to_string())? {
        if !status {
            crate::remove_if_present(&state.join("daemon.json")).map_err(|e| e.to_string())?;
        }
        if json_output {
            println!("{}", json!({"status":"stopped", "state_dir":state}));
        } else {
            println!("stopped: {}", state.display());
        }
        return Ok(1);
    }
    let meta = match running(&state) {
        Ok(meta) => meta,
        Err(err) => {
            if json_output {
                println!("{}", json!({"status":"stale", "state_dir":state}));
            } else {
                eprintln!("stale daemon: {err}");
            }
            return Ok(1);
        }
    };
    if status {
        if json_output {
            println!(
                "{}",
                json!({"status":"running", "pid":meta.pid, "port":meta.port, "state_dir":state})
            );
        } else {
            println!(
                "running: pid {} port {} state_dir {}",
                meta.pid,
                meta.port,
                state.display()
            );
        }
        return Ok(0);
    }
    request(&state, &meta, "POST", "/api/shutdown")?;
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if lock_free(&state).map_err(|e| e.to_string())?.is_some() {
            return Ok(0);
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for daemon shutdown".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn paired_device_cannot_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        let store = polyclave_store::Store::open(dir.path().join("db.sqlite")).unwrap();
        let (_, token) = store.issue_local_cli_device_token("test").unwrap();
        let stop = Arc::new(tokio::sync::Notify::new());
        let signal = stop.clone();
        let app = Router::new()
            .nest(
                "/api",
                Router::new().route("/runs", get(|| async { StatusCode::OK })),
            )
            .merge(router(
                auth::LocalAuth::with_store("local-test".into(), 4310, Some(store)),
                move || signal.notify_one(),
            ));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/shutdown")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(
            tokio::time::timeout(Duration::from_millis(1), stop.notified())
                .await
                .is_err()
        );
    }
}
