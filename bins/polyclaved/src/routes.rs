use crate::auth::{self, LocalAuth};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    middleware,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Extension, Json, Router,
};
use polyclave_core::{
    runner::{TurnRunner, DEFAULT_MIN_FREE_BYTES},
    runs::{is_local_run_cap_error, Resolution, RunManager, RunRequest, DEFAULT_LOCAL_RUN_CAP},
};
use polyclave_proto::{ApiError, RunStatus, TurnMode};
use polyclave_store::{Changes, Error, Store};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{convert::Infallible, path::PathBuf, time::Duration};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct App {
    pub store: Store,
    pub runs: RunManager,
    pub runner: TurnRunner,
    pub stream: broadcast::Sender<(String, crate::hub_api::StreamEvent)>,
    pub hub: Option<crate::hub_api::Hub>,
}

pub fn router(app: App, auth: LocalAuth) -> Router {
    let store = app.store.clone();
    let mesh_hub = app.hub.clone();
    let extension = app.hub.clone().map(crate::hub_api::router);
    let public_api = Router::new()
        .route("/pairing/exchange", post(exchange_pairing))
        .with_state(app.clone())
        .layer(axum::Extension(auth.clone()));
    let api = Router::new()
        .route("/sessions", get(sessions).post(register))
        .route("/runs", get(runs).post(accept))
        .route("/runs/wait", get(runs_wait))
        .route("/runs/{id}", get(run))
        .route("/runs/{id}/worker-chat", post(chat))
        .route("/runs/{id}/cancel", post(cancel))
        .route("/runs/{id}/retry", post(retry))
        .route("/runs/{id}/resolve", post(resolve))
        .route(
            "/settings/local-runs",
            get(local_run_settings).put(save_local_run_settings),
        )
        .route("/events", get(events))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .with_state(app);
    let api = if let Some(extension) = extension {
        api.merge(extension)
    } else {
        api
    };
    let api = api
        .layer(middleware::map_response_with_state(store, storage_status))
        .layer(middleware::from_fn_with_state(
            mesh_hub.clone(),
            during_shutdown,
        ))
        .layer(middleware::from_fn_with_state(auth, auth::require))
        .merge(public_api);
    let directory = resolve_ui_dir();
    let root = Router::new().nest("/api", api);
    let root = if let Some(hub) = mesh_hub {
        root.nest("/mesh", crate::hub_api::mesh_router(hub))
    } else {
        root
    };
    with_static_ui(root, directory)
}

fn with_static_ui(root: Router, directory: Option<PathBuf>) -> Router {
    if let Some(directory) = directory {
        return root.fallback_service(static_ui_service(directory));
    }
    // Keep the CLI and the desktop shell's API available even without the web UI.
    let message = if cfg!(debug_assertions) {
        "Polyclave UI unavailable. Build apps/polyclave-app/ui and check POLYCLAVE_UI_DIR."
    } else {
        "Polyclave UI unavailable. Reinstall the application with its complete ui/dist assets."
    };
    eprintln!("{message}");
    root.fallback(move || async move {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            [(axum::http::header::CACHE_CONTROL, "no-store")],
            message,
        )
    })
}

// Auth runs first. Keep status reads and explicit cancellation available
// while the daemon drains; do not queue any more mutating client work.
async fn during_shutdown(
    State(hub): State<Option<crate::hub_api::Hub>>,
    request: axum::extract::Request,
    next: middleware::Next,
) -> Response {
    if hub.as_ref().is_some_and(crate::hub_api::Hub::is_closed)
        && !request.method().is_safe()
        && !request.uri().path().ends_with("/cancel")
    {
        return shutdown_error().into_response();
    }
    next.run(request).await
}

pub(crate) fn shutdown_error() -> HttpError {
    HttpError(
        StatusCode::SERVICE_UNAVAILABLE,
        "daemon_shutdown",
        polyclave_core::runs::DAEMON_SHUTDOWN,
    )
}

fn static_ui_service(
    directory: PathBuf,
) -> tower_http::set_header::SetResponseHeader<
    tower_http::set_header::SetResponseHeader<
        tower_http::services::ServeDir,
        axum::http::HeaderValue,
    >,
    axum::http::HeaderValue,
> {
    let with_csp = tower_http::set_header::SetResponseHeader::overriding(
        tower_http::services::ServeDir::new(directory),
        axum::http::header::CONTENT_SECURITY_POLICY,
        axum::http::HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'"),
    );
    tower_http::set_header::SetResponseHeader::overriding(
        with_csp,
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache"),
    )
}

fn resolve_ui_dir() -> Option<PathBuf> {
    // A lead can start the daemon from any checkout. Never infer its UI from cwd.
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("POLYCLAVE_UI_DIR") {
        return checked_ui_dir(PathBuf::from(dir).canonicalize().ok()?);
    }

    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bin = exe.parent()?;
    if let Some(installed) = installed_ui_dir(bin) {
        return Some(installed);
    }

    // Keep the documented cargo run / debug shell workflow in the build's own
    // checkout. A custom target outside that tree needs the explicit dev override.
    #[cfg(debug_assertions)]
    {
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = manifest.parent()?.parent()?.canonicalize().ok()?;
        if bin.starts_with(repo.join("target")) {
            return checked_ui_dir(repo.join("apps/polyclave-app/ui/dist"));
        }
    }
    None
}

fn installed_ui_dir(bin: &std::path::Path) -> Option<PathBuf> {
    if bin.ends_with("Contents/MacOS") {
        if let Some(dir) = checked_ui_dir(bin.parent()?.join("Resources/ui/dist")) {
            return Some(dir);
        }
    }
    checked_ui_dir(bin.join("ui/dist"))
}

// Require the built page and its entry modules, not an empty directory or a
// placeholder. The candidate comes from a canonical root; reject redirected entries.
fn checked_ui_dir(dir: PathBuf) -> Option<PathBuf> {
    for name in ["index.html", "app.js", "assets/app.js"] {
        let entry = dir.join(name);
        if entry.canonicalize().ok()? != entry {
            return None;
        }
        let metadata = entry.metadata().ok()?;
        if !metadata.is_file() || metadata.len() == 0 {
            return None;
        }
    }
    Some(dir)
}

pub(crate) type Reply = std::result::Result<Json<Value>, HttpError>;
pub(crate) struct HttpError {
    status: StatusCode,
    code: &'static str,
    message: std::borrow::Cow<'static, str>,
}
#[allow(non_snake_case)]
pub(crate) fn HttpError(
    status: StatusCode,
    code: &'static str,
    message: impl Into<std::borrow::Cow<'static, str>>,
) -> HttpError {
    HttpError {
        status,
        code,
        message: message.into(),
    }
}
impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ApiError {
                code: self.code.into(),
                message: self.message.into_owned(),
            }),
        )
            .into_response()
    }
}
// Mark authenticated reads without changing existing JSON or blocking Stop.
async fn storage_status(State(store): State<Store>, mut response: Response) -> Response {
    if store.ensure_writable().is_err() {
        response.headers_mut().insert(
            "x-polyclave-storage",
            axum::http::HeaderValue::from_static("read-only"),
        );
    }
    response
}

impl From<Error> for HttpError {
    fn from(error: Error) -> Self {
        match error {
            Error::WriterUnavailable => HttpError(
                StatusCode::SERVICE_UNAVAILABLE,
                "storage_read_only",
                error.to_string(),
            ),
            Error::NotFound => HttpError(StatusCode::NOT_FOUND, "not_found", "Not found"),
            Error::Missing(detail) => HttpError(StatusCode::NOT_FOUND, "not_found", detail),
            err @ Error::Refused(_) if is_local_run_cap_error(&err) => HttpError(
                StatusCode::TOO_MANY_REQUESTS,
                "local_concurrency_limit",
                err.to_string(),
            ),
            Error::Refused(detail) if detail == polyclave_core::runs::DAEMON_SHUTDOWN => {
                shutdown_error()
            }
            Error::Refused(detail) => HttpError(StatusCode::CONFLICT, "conflict", detail),
            Error::BusyError => HttpError(StatusCode::CONFLICT, "busy", "The run is busy"),
            Error::BudgetExceededError => HttpError(
                StatusCode::CONFLICT,
                "budget_exceeded",
                "Run or Attempt budget exhausted",
            ),
            Error::ConflictError => HttpError(
                StatusCode::CONFLICT,
                "conflict",
                "Not permitted in the current state",
            ),
            Error::Invalid(detail) => HttpError(StatusCode::BAD_REQUEST, "invalid_request", detail),
            Error::InvalidDetail(detail) => {
                HttpError(StatusCode::BAD_REQUEST, "invalid_request", detail)
            }
            _ => HttpError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Host operation failed",
            ),
        }
    }
}
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, HttpError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| {
            HttpError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Host operation failed",
            )
        })?
        .map_err(Into::into)
}
async fn runs(State(app): State<App>) -> Reply {
    Ok(Json(json!(blocking(move || app.runs.list()).await?)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalRunSettingsBody {
    max_concurrent_runs: u32,
    min_free_bytes: Option<u64>,
    /// Absent leaves the limit, `null` clears it.
    #[serde(default, deserialize_with = "given")]
    disk_limit_bytes: Option<Value>,
}
fn given<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}
/// The change to the disk limit that a request asks for, if any.
fn disk_limit_change(given: Option<Value>) -> Result<Option<Option<u64>>, Error> {
    given
        .map(|value| match value {
            Value::Null => Ok(None),
            value => value
                .as_u64()
                .filter(|bytes| *bytes > 0 && *bytes <= i64::MAX as u64)
                .map(Some)
                .ok_or(Error::Invalid(
                    "disk_limit_bytes must be a whole number of bytes above 0, or null to clear it",
                )),
        })
        .transpose()
}
fn local_run_settings_json(runs: &RunManager) -> Result<Value, Error> {
    let disk = runs.disk_limit()?;
    Ok(json!({
        "max_concurrent_runs": runs.local_run_cap()?,
        "active_runs": runs.active_local_runs()?,
        "default": DEFAULT_LOCAL_RUN_CAP,
        "min_free_bytes": runs.min_free_bytes()?,
        "default_min_free_bytes": DEFAULT_MIN_FREE_BYTES,
        "disk_limit_bytes": disk.max_bytes,
        "disk_usage": disk.usage,
        "disk_usage_error": disk.failure,
    }))
}
async fn local_run_settings(State(app): State<App>) -> Reply {
    Ok(Json(
        blocking(move || local_run_settings_json(&app.runs)).await?,
    ))
}
async fn save_local_run_settings(
    State(app): State<App>,
    Json(body): Json<LocalRunSettingsBody>,
) -> Reply {
    Ok(Json(
        blocking(move || {
            if body.min_free_bytes.is_some_and(|v| v > i64::MAX as u64) {
                return Err(Error::Invalid("free-space threshold is too large"));
            }
            let disk_limit = disk_limit_change(body.disk_limit_bytes)?;
            app.runs.set_local_run_cap(body.max_concurrent_runs)?;
            if let Some(bytes) = body.min_free_bytes {
                app.runs.set_min_free_bytes(bytes)?;
            }
            if let Some(limit) = disk_limit {
                app.runs.set_disk_limit(limit)?;
            }
            local_run_settings_json(&app.runs)
        })
        .await?,
    ))
}
#[derive(Deserialize)]
struct RunsWaitQuery {
    ids: Option<String>,
    timeout: Option<String>,
}

async fn runs_wait(State(app): State<App>, Query(query): Query<RunsWaitQuery>) -> Reply {
    let invalid = || {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid wait parameters",
        )
    };
    let ids = query
        .ids
        .ok_or_else(invalid)?
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut unique = std::collections::HashSet::new();
    if ids.is_empty()
        || ids.len() > 64
        || ids.iter().any(|id| {
            id.len() != 9
                || !id.starts_with('r')
                || !id[1..]
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                || !unique.insert(id.clone())
        })
    {
        return Err(invalid());
    }
    let timeout = match query.timeout {
        Some(t) => t
            .parse::<u64>()
            .ok()
            .filter(|t| (1..=300).contains(t))
            .ok_or_else(invalid)?,
        None => 15,
    };
    let Some(hub) = app.hub.clone() else {
        return wait_for_runs(app, ids, timeout).await;
    };
    tokio::select! {
        biased;
        _ = hub.shutdown_requested() => Err(shutdown_error()),
        result = wait_for_runs(app, ids, timeout) => result,
    }
}

async fn wait_for_runs(app: App, ids: Vec<String>, timeout: u64) -> Reply {
    let mut changes = app.stream.subscribe();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
    let mut ticks = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(500),
        Duration::from_millis(500),
    );
    let mut stream_open = true;
    loop {
        let manager = app.runs.clone();
        let requested = ids.clone();
        let (found, missing) = blocking(move || {
            let mut found = Vec::new();
            let mut missing = Vec::new();
            for id in requested {
                match manager.get(&id) {
                    Ok(run) => found.push(run),
                    Err(Error::NotFound) => missing.push(id),
                    Err(err) => return Err(err),
                }
            }
            Ok((found, missing))
        })
        .await?;
        let settled = found
            .iter()
            .any(|run| !matches!(run.status, RunStatus::Pending | RunStatus::Running));
        let expired = tokio::time::Instant::now() >= deadline;
        if settled || found.is_empty() || expired {
            return Ok(Json(
                json!({"timed_out": expired && !settled && !found.is_empty(), "runs": found, "missing_ids": missing}),
            ));
        }
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {},
            _ = ticks.tick() => {},
            res = changes.recv(), if stream_open => {
                match res {
                    Ok((_, crate::hub_api::StreamEvent::Shutdown)) => return Err(shutdown_error()),
                    Err(broadcast::error::RecvError::Closed) => stream_open = false,
                    _ => {}
                }
            },
        }
    }
}
async fn run(State(app): State<App>, Path(id): Path<String>) -> Reply {
    Ok(Json(
        blocking(move || {
            let run = app.runs.get(&id)?;
            let commit = app.runs.commit_for_run(&run)?;
            let evidence = app.runs.evidence_for_run(&run)?;
            Ok(json!({"run":run,"commit":commit,"evidence":evidence}))
        })
        .await?,
    ))
}
async fn accept(State(app): State<App>, Json(req): Json<RunRequest>) -> Reply {
    if blocking({
        let store = app.store.clone();
        move || store.pause_state()
    })
    .await?
    .paused
    {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "paused",
            "Host is globally paused",
        ));
    }
    Ok(Json(
        blocking(move || {
            app.runner.check_new_dispatch(&req)?;
            let (run, new) = app.runs.accept_local_worker(req)?;
            if new {
                let attempt =
                    app.runner
                        .schedule(&run.id, TurnMode::Start, run.instructions.clone())?;
                if let Some(hub) = &app.hub {
                    hub.track(run.id.clone(), attempt);
                }
            }
            let mut out = serde_json::to_value(&run).expect("run json");
            let warnings = app.runs.dispatch_warnings(&run);
            if !warnings.is_empty() {
                out["warnings"] = json!(warnings);
            }
            Ok(out)
        })
        .await?,
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chat {
    text: String,
}
async fn chat(State(app): State<App>, Path(id): Path<String>, Json(c): Json<Chat>) -> Reply {
    if c.text.trim().is_empty() || c.text.len() > 1024 * 1024 {
        return Err(Error::Invalid("missing or oversized message").into());
    }
    blocking(move || {
        let run = app.runs.get(&id)?;
        if matches!(run.status, RunStatus::Done | RunStatus::Failed) {
            return Err(Error::ConflictError);
        }
        app.runs
            .check_local_worker_scope(run.vendor, &run.hub_session_id, Some(&run.ticket_id))?;
        let attempt = app.runner.schedule(&id, TurnMode::WorkerChat, c.text)?;
        if let Some(hub) = &app.hub {
            hub.track(id, attempt);
        }
        Ok(())
    })
    .await?;
    Ok(Json(json!({"accepted":true})))
}
async fn cancel(State(app): State<App>, Path(id): Path<String>) -> Reply {
    // The person's Stop is never refused: a Worker looping in a correction turn is exactly
    // when it is needed. `ensure_cancel_allowed` guards the lead's own tools, which would
    // otherwise race a live turn, not this route.
    blocking(move || {
        app.runner.cancel(&id)?;
        app.runner.wait_for_cancelled_staging(&id)
    })
    .await?;
    Ok(Json(json!({"accepted":true,"broker_stopped":true})))
}
async fn retry(State(app): State<App>, Path(id): Path<String>) -> Reply {
    if blocking({
        let store = app.store.clone();
        move || store.pause_state()
    })
    .await?
    .paused
    {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "paused",
            "Host is globally paused",
        ));
    }
    blocking(move || {
        let run = app.runs.get(&id)?;
        app.runs
            .check_local_worker_scope(run.vendor, &run.hub_session_id, Some(&run.ticket_id))?;
        let attempt = app
            .runner
            .schedule(&id, TurnMode::Retry, run.instructions)?;
        if let Some(hub) = &app.hub {
            hub.track(id, attempt);
        }
        Ok(())
    })
    .await?;
    Ok(Json(json!({"accepted":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resolve {
    decision: Resolution,
    note: String,
    seen_sha: Option<String>,
}
async fn resolve(
    State(app): State<App>,
    Path(id): Path<String>,
    device: Option<Extension<auth::AuthenticatedDeviceId>>,
    Json(r): Json<Resolve>,
) -> Reply {
    use polyclave_core::runs::ResolutionActor;
    // auth::require supplies the device, or authenticated the local client.
    // Neither credential tells us which person or agent is behind it.
    let actor = match device {
        Some(Extension(device)) => ResolutionActor::Device(device.0.device.id),
        None => ResolutionActor::LocalClient,
    };
    Ok(Json(json!(
        blocking(move || app.runs.resolve_seen_by(
            &id,
            r.decision,
            &r.note,
            r.seen_sha.as_deref(),
            actor
        ))
        .await?
    )))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Register {
    name: String,
    repo_cwd: PathBuf,
}
async fn register(State(app): State<App>, Json(input): Json<Register>) -> Reply {
    if input.name.trim().is_empty() || input.name.len() > 256 {
        return Err(Error::Invalid("invalid session name").into());
    }
    Ok(Json(blocking(move||{
        let repo=polyclave_os::canonical_real_path(&input.repo_cwd).map_err(|_|Error::Invalid("invalid repository path"))?;
        let repo=repo.to_str().ok_or(Error::Invalid("repository path is not valid Unicode"))?.to_owned();
        let (id, _) = app.store.project_hub(&repo, &input.name)?;
        app.store.read(move |db| {
            Ok(db.query_row("SELECT id,name,role,repo_cwd,profile_id,provider_model,vendor,rolling_summary,agent_thread_id,created_at FROM sessions WHERE id=?1", [&id], |r| Ok(json!({
                "id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"role":r.get::<_,String>(2)?,"repo_cwd":r.get::<_,String>(3)?,"profile_id":r.get::<_,String>(4)?,"provider_model":r.get::<_,String>(5)?,"vendor":r.get::<_,Option<String>>(6)?,"rolling_summary":r.get::<_,String>(7)?,"agent_thread_id":r.get::<_,Option<String>>(8)?,"created_at":r.get::<_,String>(9)?
            })))?)
        })
    }).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExchangePairingBody {
    secret: String,
}

/// Exchanges a one-time pairing ticket for a device token.
///
/// This route has no token yet — the phone has not got one — so it validates the
/// request instead: exactly one `Host`, no self-declared identity, and an
/// `Origin` that is either absent or this very host over https. The peer
/// identity comes only from the proxy header, never from the body: a body field
/// would let any client claim `dust@tailnet` and satisfy the dual-identity check
/// for a device it never proved.
async fn exchange_pairing(
    State(app): State<App>,
    Extension(auth): Extension<LocalAuth>,
    headers: HeaderMap,
    Json(body): Json<ExchangePairingBody>,
) -> Reply {
    // Only the identity the trusted proxy sets. `X-AgentMesh-Node` is a routing
    // label any client can send, so it can never stand as a pairing identity.
    let peer = auth::peer_identity(&headers)
        .map_err(|status| HttpError(status, "forbidden", "Pairing request refused"))?
        .map(str::to_owned);
    let host = if headers.get_all(axum::http::header::HOST).iter().count() == 1 {
        headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok())
    } else {
        None
    };
    // Either the loopback page (the daemon's own machine) or a request the
    // trusted proxy tagged with an identity may pair.
    let refused = || {
        HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Pairing request refused",
        )
    };
    let Some(host) = host else {
        return Err(refused());
    };
    if host != auth.loopback_host() && peer.is_none() {
        return Err(refused());
    }
    match headers.get(axum::http::header::ORIGIN) {
        Some(_) if headers.get_all(axum::http::header::ORIGIN).iter().count() != 1 => {
            return Err(refused());
        }
        // The rule the rest of the API uses: the desktop page, the Tauri shell
        // and the phone's own https page may pair; nothing else may.
        Some(origin)
            if !origin
                .to_str()
                .is_ok_and(|o| auth.origin_allowed(o, Some(host), peer.as_deref())) =>
        {
            return Err(refused());
        }
        _ => {}
    }
    let (device, token) =
        blocking(move || app.store.exchange_pairing_ticket(&body.secret, peer)).await?;
    Ok(Json(json!({ "device": device, "token": token })))
}

async fn sessions(
    State(app): State<App>,
    device: Option<Extension<auth::AuthenticatedDeviceId>>,
) -> Reply {
    let projects = match device.map(|Extension(d)| d.0.access) {
        Some(polyclave_store::stage3::DeviceAccess::ReadOnly { project_ids }) => {
            Some(json!(project_ids).to_string())
        }
        _ => None,
    };
    let store = app.store.clone();
    Ok(Json(json!(blocking(move || app.store.read(|db| {
        let mut q = db.prepare(
            "SELECT s.id,s.name,s.role,s.repo_cwd,s.profile_id,s.provider_model,s.vendor,
                    s.rolling_summary,s.agent_thread_id,s.created_at,
                    t.id,t.started_at,
                    COALESCE(CAST(MAX(0, (julianday('now') - julianday(t.started_at)) * 86400) AS INTEGER), 0)
             FROM sessions s
             LEFT JOIN turns t
               ON t.session_id = s.id AND t.status = 'running' AND t.run_id IS NULL AND t.mode != 'consult'
             WHERE ?1 IS NULL OR (s.role='hub' AND s.id IN (SELECT value FROM json_each(?1)))
             ORDER BY s.id",
        )?;
        let list = q.query_map([projects], |r| {
            let live_turn = match r.get::<_, Option<i64>>(10)? {
                Some(turn_id) => {
                    let started_at: String = r.get(11)?;
                    let work_secs: i64 = r.get(12)?;
                    let quiet_secs = store
                        .last_hub_turn_activity(turn_id)
                        .map(|ts| i64::try_from(ts.elapsed().as_secs()).unwrap_or(i64::MAX))
                        .unwrap_or(work_secs)
                        .min(work_secs);
                    Some(json!({
                        "id": turn_id,
                        "started_at": started_at,
                        "work_secs": work_secs,
                        "quiet_secs": quiet_secs,
                    }))
                }
                None => None,
            };
            Ok(json!({
                "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?,
                "repo_cwd": r.get::<_, String>(3)?, "profile_id": r.get::<_, String>(4)?, "provider_model": r.get::<_, String>(5)?,
                "vendor": r.get::<_, Option<String>>(6)?, "rolling_summary": r.get::<_, String>(7)?,
                "agent_thread_id": r.get::<_, Option<String>>(8)?, "created_at": r.get::<_, String>(9)?,
                "live_turn": live_turn,
            }))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(list)
    })).await?)))
}

async fn events(
    State(app): State<App>,
    headers: HeaderMap,
    device: Option<Extension<auth::AuthenticatedDeviceId>>,
    #[cfg(test)] before_subscribe: Option<Extension<std::sync::Arc<tokio::sync::Barrier>>>,
) -> Result<Response, HttpError> {
    #[cfg(test)]
    if let Some(Extension(gate)) = before_subscribe {
        gate.wait().await;
        gate.wait().await;
    }
    let device_id = device.as_ref().map(|Extension(d)| d.0.device.id.clone());
    let mut cursor =
        match headers.get("last-event-id") {
            None => None,
            Some(v) => Some(v.to_str().ok().and_then(|v| v.parse::<i64>().ok()).ok_or(
                HttpError(
                    StatusCode::BAD_REQUEST,
                    "invalid_cursor",
                    "Last-Event-ID must be an integer",
                ),
            )?),
        };
    let mut streaming = app.stream.subscribe();
    // Subscribe first so a concurrent stop either fails this check or
    // reaches this receiver. A late connection cannot miss both.
    if app.hub.as_ref().is_some_and(crate::hub_api::Hub::is_closed) {
        return Err(shutdown_error());
    }
    let changes = app.store.clone();
    let guard = if let Some(Extension(device)) = device {
        let store = app.store.clone();
        let lease = blocking(move || store.subscribe_device_stream(device.0)).await?;
        Some(lease.ok_or_else(|| {
            HttpError(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "Device access changed",
            )
        })?)
    } else {
        None
    };
    let stream = async_stream::stream! {
        // Consult the per-device guard before every yield, including resumed
        // replay batches. No per-frame SQL, no reliance on notification order.
        let current = || guard.as_ref().is_none_or(|lease| lease.current());
        let mut ticks=tokio::time::interval(Duration::from_millis(200));
        let mut transient_open=true;
        'feed: while current() {
            tokio::select! {
                _=ticks.tick()=>{
                    let changes=changes.clone();
                    match tokio::task::spawn_blocking(move||changes.changes(cursor)).await{
                        Ok(Ok(Changes::Events(events)))=>for item in events {
                            cursor=Some(item.seq);
                            let ev=Event::default().event("change").id(item.seq.to_string()).json_data(item);
                            if !current() { break 'feed; }
                            if let Ok(ev)=ev {yield Ok::<Event,Infallible>(ev);}
                        },
                        _=>{
                            if !current() { break; }
                            yield Ok(Event::default().event("resync_required").data("{}"));
                            break;
                        }
                    }
                },
                event=streaming.recv(), if transient_open=>match event{
                    _ if !current() => break,
                    Ok((run, crate::hub_api::StreamEvent::Resync)) => {
                        let _ = run;
                        yield Ok(Event::default().event("resync_required").data("{}"));
                        break;
                    }
                    Ok((_, crate::hub_api::StreamEvent::Shutdown)) => break,
                    Ok((revoked_id, crate::hub_api::StreamEvent::DeviceRevoked)) => {
                        if device_id.as_deref() == Some(revoked_id.as_str()) {
                            break;
                        }
                    }
                    Ok((run, message)) => {
                        if let Ok(ev)=Event::default().event("agent").json_data(json!({"run_id":run,"message":message})) {
                            if !current() { break; }
                            yield Ok(ev);
                        }
                    },
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        yield Ok(Event::default().event("resync_required").data("{}"));
                        break;
                    }
                    Err(broadcast::error::RecvError::Closed) if guard.is_some() => break,
                    Err(broadcast::error::RecvError::Closed)=>transient_open=false,
                }
            }
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use polyclave_core::{mirror::MirrorManager, runner::RunnerConfig};
    use polyclave_proto::ChangeTopic;
    use std::sync::Arc;
    use tower::ServiceExt;

    fn fixture() -> (tempfile::TempDir, Store, Router) {
        fixture_with_auth("test-only".into(), 4310)
    }

    fn fixture_with_auth(token: String, port: u16) -> (tempfile::TempDir, Store, Router) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("db")).unwrap();
        let runs = RunManager::new(
            store.clone(),
            Arc::new(MirrorManager::new(dir.path()).unwrap()),
        );
        let runner = TurnRunner::new(
            runs.clone(),
            dir.path(),
            "fixture".into(),
            RunnerConfig {
                supervisor: "offline".into(),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: "offline".into(),
                claude: "offline".into(),
                worker_isolation: None,
            },
            |_, _| {},
        )
        .unwrap();
        let (stream, _) = broadcast::channel(8);
        let app = router(
            App {
                store: store.clone(),
                runs,
                runner,
                stream,
                hub: None,
            },
            LocalAuth::new(token, port),
        );
        (dir, store, app)
    }

    #[tokio::test]
    async fn stopped_writer_marks_reads_and_refuses_new_dispatch_before_git() {
        let (dir, store, app) = fixture();
        // Not a Git repository: reaching mirror admission would fail differently.
        let repo = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let (hub, _) = store.project_hub(repo.to_str().unwrap(), "Hub").unwrap();
        let source = store.hub_enqueue(&hub, "input", "work").unwrap();
        let ticket = store
            .hub_ticket(
                &hub,
                source.id,
                "work",
                json!({"allowed_paths":["README.md"]}),
                1,
            )
            .unwrap();
        assert!(matches!(
            store.write::<(), _>(|_| panic!("synthetic writer failure")),
            Err(Error::WriterUnavailable)
        ));
        let read = Request::get("/api/runs")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(read).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["x-polyclave-storage"], "read-only");

        let req = Request::post("/api/runs")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "hub_session_id":hub, "ticket_id":ticket.id, "request_id":"new",
                    "vendor":"codex", "repo_cwd":repo, "instructions":"work", "base_branch":"main"
                })
                .to_string(),
            ))
            .unwrap();
        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["code"],
            "storage_read_only"
        );
        assert_eq!(store.hub_ticket_mandate(&ticket.id).unwrap().0.used, 0);
    }

    #[tokio::test]
    async fn the_disk_limit_is_set_kept_cleared_and_checked() {
        let (_dir, _store, app) = fixture();
        let put = |extra: Value| {
            let mut body = json!({"max_concurrent_runs": 3});
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let request = Request::put("/api/settings/local-runs")
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let app = app.clone();
            async move {
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let body = response.into_body().collect().await.unwrap().to_bytes();
                (status, serde_json::from_slice::<Value>(&body).unwrap())
            }
        };
        let (status, saved) = put(json!({})).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved["disk_limit_bytes"], Value::Null);
        for (body, expected) in [
            (json!({"disk_limit_bytes": 5000}), json!(5000)),
            (json!({}), json!(5000)),
            (json!({"disk_limit_bytes": null}), Value::Null),
        ] {
            assert_eq!(put(body).await.1["disk_limit_bytes"], expected);
        }
        for nonsense in [
            json!(0),
            json!(-1),
            json!(1.5),
            json!("10GB"),
            json!(u64::MAX),
        ] {
            let (status, error) = put(json!({"disk_limit_bytes": nonsense})).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{nonsense}");
            assert!(
                error.to_string().contains("disk_limit_bytes must be"),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn runs_wait_validates_and_reports_missing() {
        let (_dir, _store, app) = fixture();
        let many = (0..65)
            .map(|i| format!("r{i:08x}"))
            .collect::<Vec<_>>()
            .join(",");
        for query in [
            "".to_owned(),
            "?ids=".to_owned(),
            "?ids=r00000001,r00000001".to_owned(),
            "?ids=bad".to_owned(),
            "?ids=R00000001".to_owned(),
            format!("?ids={many}"),
            "?ids=r00000001&timeout=0".to_owned(),
            "?ids=r00000001&timeout=301".to_owned(),
            "?ids=r00000001&timeout=no".to_owned(),
        ] {
            let req = Request::get(format!("/api/runs/wait{query}"))
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                app.clone().oneshot(req).await.unwrap().status(),
                StatusCode::BAD_REQUEST,
                "{query}"
            );
        }
        let req = Request::get("/api/runs/wait?ids=r00000001")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["missing_ids"], json!(["r00000001"]));
        assert_eq!(value["timed_out"], false);
    }

    #[tokio::test]
    async fn runs_wait_settled_transition_and_timeout() {
        let (_dir, store, app) = fixture();
        store.write(|db| {
            db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','repo','p','fixture','now'),('worker','Worker','worker','repo','p','fixture','now');
                INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('ticket','hub','repo','Test','{}','explicit_user','active','now','now');
                INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('r00000001','ticket','hub','worker','request','repo','codex','test','mirror','main','base','pending','now','now');")?;
            Ok(())
        }).unwrap();
        let request = || {
            Request::get("/api/runs/wait?ids=r00000001&timeout=1")
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .body(Body::empty())
                .unwrap()
        };
        let response = app.clone().oneshot(request()).await.unwrap();
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["timed_out"], true);
        assert_eq!(body["runs"][0]["status"], "pending");
        let waiter = tokio::spawn(app.clone().oneshot(request()));
        tokio::task::yield_now().await;
        store
            .write(|db| {
                db.execute("UPDATE runs SET status='done' WHERE id='r00000001'", [])?;
                Ok(())
            })
            .unwrap();
        let response = tokio::time::timeout(Duration::from_millis(900), waiter)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["timed_out"], false);
        assert_eq!(body["runs"][0]["status"], "done");
        let response = app.oneshot(request()).await.unwrap();
        let body: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(body["timed_out"], false);
    }

    #[tokio::test]
    async fn runs_are_served_while_observer_start_is_blocked() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::time::{timeout, Duration};

        let dir = tempfile::tempdir().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
        let (fixture_tx, fixture_rx) = tokio::sync::oneshot::channel();
        let state = dir.path().to_owned();
        let server = tokio::spawn(async move {
            crate::serve_startup_tail(
                listener,
                &state,
                |token, port| {
                    let (fixture_dir, _store, app) = fixture_with_auth(token, port);
                    fixture_tx.send(fixture_dir).unwrap();
                    app
                },
                async move {
                    started_tx.send(()).unwrap();
                    release_rx.await.unwrap();
                },
                async move {
                    let _ = shutdown_rx.await;
                },
            )
            .await
        });
        timeout(Duration::from_secs(5), started_rx)
            .await
            .unwrap()
            .unwrap();
        let _fixture_dir = timeout(Duration::from_secs(5), fixture_rx)
            .await
            .unwrap()
            .unwrap();
        let token = std::fs::read_to_string(dir.path().join("local-auth.token")).unwrap();
        let response = timeout(Duration::from_secs(5), async {
            let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            socket.write_all(format!("GET /api/runs HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).await.unwrap();
            response
        }).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        release_tx.send(()).unwrap();
        shutdown_tx.send(()).unwrap();
        timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn dispatch_response_warns_for_open_overlapping_scope() {
        let (_dir, store, app) = fixture();
        store.write(|db| {
            db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','repo','p','fixture','now'),('worker1','Worker','worker','repo','p','fixture','now'),('worker2','Worker','worker','repo','p','fixture','now');
                INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t1','hub','repo','Test','{\"allowed_paths\":[\"crates/core/**\"]}','explicit_user','active','now','now'),('t2','hub','repo','Test','{\"allowed_paths\":[\"crates/core/src/**\"]}','explicit_user','active','now','now');
                INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('r00000001','t1','hub','worker1','first','repo','codex','edit','mirror','main','base','pending','now','now'),('r00000002','t2','hub','worker2','second','repo','codex','edit','mirror','main','base','running','now','now');")?;
            Ok(())
        }).unwrap();
        for (overlap, expected) in [(true, true), (false, false)] {
            if !overlap {
                store.write(|db| { db.execute("UPDATE tickets SET mandate_json='{\"allowed_paths\":[\"other/**\"]}' WHERE id='t1'", [])?; Ok(()) }).unwrap();
            }
            let response = app.clone().oneshot(Request::post("/api/runs").header("host", "127.0.0.1:4310").header("authorization", "Bearer test-only").header("content-type", "application/json").body(Body::from(json!({"hub_session_id":"hub","request_id":"second","vendor":"codex","repo_cwd":"repo","instructions":"edit","base_branch":"main","ticket_id":"t2"}).to_string())).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let value: Value =
                serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                    .unwrap();
            assert_eq!(value.get("warnings").is_some(), expected);
            let _: polyclave_proto::RunDto = serde_json::from_value(value).unwrap();
        }
    }

    #[tokio::test]
    async fn direct_sandboxed_dispatch_requires_an_explicit_ticket_scope() {
        let (dir, store, app) = fixture();
        for vendor in ["codex", "claude"] {
            let response = app
                .clone()
                .oneshot(
                    Request::post("/api/runs")
                        .header("host", "127.0.0.1:4310")
                        .header("authorization", "Bearer test-only")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "hub_session_id": "hub",
                                "request_id": vendor,
                                "vendor": vendor,
                                "repo_cwd": dir.path(),
                                "instructions": "edit the repository",
                                "base_branch": "main"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert!(String::from_utf8_lossy(&body).contains("Ticket with allowed paths"));
        }
        let count = store
            .read(|db| Ok(db.query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, u32>(0))?))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn origin_host_and_bearer_are_independent_requirements() {
        let (_dir, _store, app) = fixture();
        for (host, origin, bearer, expected) in [
            ("127.0.0.1:4310", None, None, StatusCode::UNAUTHORIZED),
            (
                "127.0.0.1:4310",
                Some("https://wrong.example.invalid"),
                Some("Bearer test-only"),
                StatusCode::FORBIDDEN,
            ),
            (
                "wrong.example.invalid",
                None,
                Some("Bearer test-only"),
                StatusCode::FORBIDDEN,
            ),
            (
                "127.0.0.1:4310",
                None,
                Some("Bearer wrong"),
                StatusCode::UNAUTHORIZED,
            ),
            (
                "127.0.0.1:4310",
                Some("tauri://localhost"),
                Some("Bearer test-only"),
                StatusCode::OK,
            ),
        ] {
            let mut request = Request::get("/api/sessions").header("host", host);
            if let Some(o) = origin {
                request = request.header("origin", o);
            }
            if let Some(b) = bearer {
                request = request.header("authorization", b);
            }
            assert_eq!(
                app.clone()
                    .oneshot(request.body(Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status(),
                expected
            );
        }
        let query = Request::get("/api/events?token=test-only")
            .header("host", "127.0.0.1:4310")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            app.oneshot(query).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }

    async fn event(app: Router, cursor: &str) -> String {
        let response = app
            .oneshot(
                Request::get("/api/events")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("last-event-id", cursor)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut body = response.into_body();
        let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap()
    }
    #[tokio::test]
    async fn sse_resumes_after_cursor_and_requests_resync_for_ahead_cursor() {
        let (_dir, store, app) = fixture();
        store
            .write(|db| {
                Store::append_change(db, ChangeTopic::Run, "first", &json!({"status":"running"}))?;
                Store::append_change(db, ChangeTopic::Run, "second", &json!({"status":"done"}))?;
                Ok(())
            })
            .unwrap();
        let replay = event(app.clone(), "1").await;
        assert!(replay.contains("event: change"));
        assert!(replay.contains("id: 2"));
        assert!(replay.contains("second"));
        assert!(!replay.contains("first"));
        assert!(event(app, "3").await.contains("event: resync_required"));
    }
    #[tokio::test]
    async fn both_terminal_run_states_reject_worker_chat_with_http_409() {
        let (_dir, store, app) = fixture();
        store.write(|db|{
            db.execute_batch("
                INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                    VALUES('hub','Hub','hub','repo','p','fixture','now'),('wd','Worker','worker','repo','p','fixture','now'),('wf','Worker','worker','repo','p','fixture','now');
                INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                    VALUES('ticket','hub','repo','Test','{}','explicit_user','active','now','now');
                INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                    mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                    VALUES('done','ticket','hub','wd','d','repo','codex','test','mirror','main','base','done','now','now'),
                          ('failed','ticket','hub','wf','f','repo','codex','test','mirror','main','base','failed','now','now');
            ")?;
            Ok(())
        }).unwrap();
        for id in ["done", "failed"] {
            let response = app
                .clone()
                .oneshot(
                    Request::post(format!("/api/runs/{id}/worker-chat"))
                        .header("host", "127.0.0.1:4310")
                        .header("authorization", "Bearer test-only")
                        .header("content-type", "application/json")
                        .body(Body::from(r#"{"text":"must not run"}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::CONFLICT);
        }
        store
            .read(|db| {
                assert_eq!(
                    db.query_row("SELECT count(*) FROM turns", [], |r| r.get::<_, i64>(0))?,
                    0
                );
                Ok(())
            })
            .unwrap();
    }

    #[tokio::test]
    async fn register_session_appends_change_log() {
        let (dir, store, app) = fixture();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let res = app
            .oneshot(
                Request::post("/api/sessions")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"name": "Main", "repo_cwd": repo}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let Changes::Events(events) = store.changes(None).unwrap() else {
            panic!("expected change events");
        };
        assert!(events.iter().any(|e| e.topic == ChangeTopic::Inbox));
    }

    #[tokio::test]
    async fn concurrent_register_creates_one_hub() {
        let (dir, store, app) = fixture();
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let request = |name: &'static str| {
            let app = app.clone();
            let barrier = barrier.clone();
            let repo = repo.clone();
            tokio::spawn(async move {
                barrier.wait().await;
                let response = app
                    .oneshot(
                        Request::post("/api/sessions")
                            .header("host", "127.0.0.1:4310")
                            .header("authorization", "Bearer test-only")
                            .header("content-type", "application/json")
                            .body(Body::from(json!({"name":name,"repo_cwd":repo}).to_string()))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let body = response.into_body().collect().await.unwrap().to_bytes();
                serde_json::from_slice::<serde_json::Value>(&body).unwrap()
            })
        };
        let a = request("First");
        let b = request("Second");
        let (a, b) = (a.await.unwrap(), b.await.unwrap());
        assert_eq!(a, b);
        let count = store
            .read(|db| {
                Ok(
                    db.query_row("SELECT count(*) FROM sessions WHERE role='hub'", [], |r| {
                        r.get::<_, i64>(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(count, 1);
    }

    fn write_ui(dir: &std::path::Path, contents: &str) {
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        for entry in ["index.html", "app.js", "assets/app.js"] {
            std::fs::write(dir.join(entry), contents).unwrap();
        }
    }

    #[tokio::test]
    async fn static_ui_follows_the_install_not_the_launch_directory() {
        // Use subprocesses so neither cwd nor environment changes leak to other tests.
        if let Ok(expected) = std::env::var("POLYCLAVE_UI_FIXTURE_EXPECTED") {
            let (_dir, _store, app) = fixture();
            for path in ["/", "/app.js", "/assets/app.js"] {
                let response = app
                    .clone()
                    .oneshot(Request::get(path).body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let body = response.into_body().collect().await.unwrap().to_bytes();
                assert_eq!(body, expected.as_bytes());
            }
            return;
        }

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let installed = root.join("bin");
        let checkout = root.join("checkout");
        let dev = checkout.join("apps/polyclave-app/ui/dist");
        write_ui(&installed.join("ui/dist"), "installed");
        write_ui(&dev, "development");
        let exe = installed.join(format!("polyclaved{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        for (cwd, explicit) in [(checkout.as_path(), false), (root, false), (root, true)] {
            let mut child = std::process::Command::new(&exe);
            child.current_dir(cwd).env_remove("POLYCLAVE_UI_DIR");
            if explicit {
                child.env("POLYCLAVE_UI_DIR", &dev);
            }
            let expected = if explicit && cfg!(debug_assertions) {
                "development"
            } else {
                "installed"
            };
            let output = child
                .args([
                    "--exact",
                    "routes::tests::static_ui_follows_the_install_not_the_launch_directory",
                    "--nocapture",
                ])
                .env("POLYCLAVE_UI_FIXTURE_EXPECTED", expected)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        }
    }

    #[tokio::test]
    async fn static_ui_requires_a_complete_install_but_does_not_block_the_api() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let bin = root.join("target/release");
        let adjacent = bin.join("ui/dist");
        std::fs::create_dir_all(&adjacent).unwrap();
        std::fs::write(adjacent.join("index.html"), "placeholder").unwrap();
        write_ui(&root.join("apps/polyclave-app/ui/dist"), "development");
        write_ui(&root.join("target/Resources/ui/dist"), "unrelated");
        let app = with_static_ui(
            Router::new().route("/api/health", get(|| async { StatusCode::OK })),
            installed_ui_dir(&bin),
        );
        let response = app
            .clone()
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(std::str::from_utf8(&body)
            .unwrap()
            .contains("Polyclave UI unavailable"));
        let api = app
            .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(api.status(), StatusCode::OK);
    }

    #[test]
    fn static_ui_recognizes_the_macos_bundle_layout() {
        let temp = tempfile::tempdir().unwrap();
        let contents = temp
            .path()
            .canonicalize()
            .unwrap()
            .join("Polyclave.app/Contents");
        let resources = contents.join("Resources/ui/dist");
        write_ui(&resources, "bundle");
        let bin = contents.join("MacOS");
        write_ui(&bin.join("ui/dist"), "adjacent");
        assert_eq!(installed_ui_dir(&bin), Some(resources));
    }

    #[cfg(unix)]
    #[test]
    fn static_ui_does_not_follow_an_install_redirect() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        write_ui(&root.join("other/dist"), "other");
        std::os::unix::fs::symlink(root.join("other"), root.join("ui")).unwrap();
        assert_eq!(installed_ui_dir(&root), None);
    }

    #[tokio::test]
    async fn static_ui_responses_include_csp_and_no_cache_header() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<!doctype html>").unwrap();
        let app = Router::new().fallback_service(static_ui_service(dir.path().to_path_buf()));
        let resp = app
            .oneshot(Request::get("/index.html").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers().get(axum::http::header::CACHE_CONTROL),
            Some(&axum::http::HeaderValue::from_static("no-cache"))
        );
        assert!(resp
            .headers()
            .get(axum::http::header::CONTENT_SECURITY_POLICY)
            .is_some());
    }

    #[tokio::test]
    async fn resolve_confirm_failed_accepts_failed_run_and_refuses_needs_review() {
        let (_dir, store, app) = fixture();
        store
            .write(|db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
                     INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','/repo','p','default','now'),('w1','W1','worker','/repo','p','default','now'),('w2','W2','worker','/repo','p','default','now');
                     INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t1','hub','/repo','Test','{}','explicit_user','active','now','now');
                     INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r00000001','t1','hub','w1','req1','/repo','codex','do','/mirror','main','base','failed','now','now'),
                           ('r00000002','t1','hub','w2','req2','/repo','codex','do','/mirror','main','base','needs_review','now','now');",
                )?;
                Ok(())
            })
            .unwrap();

        let ok_resp = app
            .clone()
            .oneshot(
                Request::post("/api/runs/r00000001/resolve")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"decision":"confirm_failed","note":"confirmed failed"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        let ok_body = ok_resp.into_body().collect().await.unwrap().to_bytes();
        let ok_json: serde_json::Value = serde_json::from_slice(&ok_body).unwrap();
        assert_eq!(ok_json["status"], "failed");
        assert_eq!(ok_json["resolution"], "confirm_failed");
        assert_eq!(ok_json["result_source"], "user");

        let conflict_resp = app
            .oneshot(
                Request::post("/api/runs/r00000002/resolve")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"decision":"confirm_failed","note":"wrong state"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn sessions_exposes_live_hub_turn_work_and_quiet_times() {
        let (_dir, store, app) = fixture();
        store.builtin_profiles().unwrap();
        let (hub_id, _) = store.project_hub("/repo/live-turn", "LiveHub").unwrap();
        store
            .hub_enqueue(&hub_id, "req-live-turn", "work on it")
            .unwrap();
        let claim = store
            .hub_claim(&hub_id, "host-1", "boot-1")
            .unwrap()
            .unwrap();
        let before_authorize = std::time::Instant::now();
        store.hub_authorize(claim.id, None).unwrap();
        store
            .write({
                let hub_id = hub_id.clone();
                move |db| {
                    db.execute(
                        "UPDATE turns SET started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-180 seconds') WHERE id = ?1 AND session_id = ?2",
                        rusqlite::params![claim.id, hub_id],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        let resp = app
            .clone()
            .oneshot(
                Request::get("/api/sessions")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let list: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        let hub = list.iter().find(|s| s["id"] == hub_id).unwrap();
        let live = &hub["live_turn"];
        assert_eq!(live["id"], claim.id);
        let work_secs = live["work_secs"].as_i64().unwrap();
        let quiet_secs = live["quiet_secs"].as_i64().unwrap();
        let elapsed_secs = before_authorize.elapsed().as_secs() as i64;
        assert!(work_secs >= 179);
        assert!(
            quiet_secs >= 0 && quiet_secs < work_secs && quiet_secs <= elapsed_secs + 2,
            "quiet_secs={quiet_secs}, work_secs={work_secs}, elapsed_secs={elapsed_secs}"
        );

        store.hub_end_without_reply(claim.id, "exit").unwrap();
        let after_resp = app
            .oneshot(
                Request::get("/api/sessions")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(after_resp.status(), StatusCode::OK);
        let after_body = after_resp.into_body().collect().await.unwrap().to_bytes();
        let after_list: Vec<serde_json::Value> = serde_json::from_slice(&after_body).unwrap();
        let after_hub = after_list.iter().find(|s| s["id"] == hub_id).unwrap();
        assert!(after_hub["live_turn"].is_null());
    }

    #[tokio::test]
    async fn cancel_route_is_never_refused_while_a_turn_runs() {
        let (_dir, store, app) = fixture();
        store
            .write(|db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','Test','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub','/repo','p','default','now'),
                           ('w1','Worker','worker','/repo','p','default','now'),
                           ('mgr','Manager','manager','/repo','p','default','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                     VALUES('t1','hub','/repo','Test','{}','explicit_user','active','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r00000001','t1','hub','w1','req-1','/repo','codex','do','/mirror','main','base','running','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(1,'r00000001',1,'agent/r1/a1','/tmp/wt','running','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(1,'w1','r00000001',1,'correction','running','authorized','h','b','tok-corr','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        let post_cancel = |app: Router| async move {
            app.oneshot(
                Request::post("/api/runs/r00000001/cancel")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
        };

        // A live correction turn does not stop the person from pressing Stop: the route
        // must reach the runner, not answer "busy". Here no local job is active, so the
        // runner answers "conflict" — never "busy".
        let resp = post_cancel(app.clone()).await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        let body: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(
            body["code"], "conflict",
            "Stop must not be refused as busy while a correction turn runs: {body:?}"
        );

        // The same while a manager turn runs in the same repo.
        store
            .write(|db| {
                db.execute("UPDATE turns SET status='completed' WHERE id=1", [])?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(2,'mgr',NULL,NULL,'manager','running','authorized','h','b','tok-mgr','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let resp = post_cancel(app.clone()).await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        let body: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(
            body["code"], "conflict",
            "Stop must not be refused as busy while a manager turn runs: {body:?}"
        );

        // The lead's own tools keep the guard: `resolve_run` is refused while a manager
        // turn runs, because it would race the turn that is deciding the Run.
        let resolve = |app: Router| async move {
            app.oneshot(
                Request::post("/api/runs/r00000001/resolve")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"decision":"accept","note":"x","seen_sha":"a".repeat(40)})
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap()
        };
        let resp = resolve(app.clone()).await;
        assert!(
            resp.status().is_client_error(),
            "resolve_run must still refuse while a manager turn runs"
        );
        let body: serde_json::Value =
            serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert!(
            matches!(body["code"].as_str(), Some("busy" | "conflict")),
            "resolve_run must name its refusal, got {body:?}"
        );
    }

    #[tokio::test]
    async fn stale_turn_lock_does_not_deadlock_wait_runs_and_clears_on_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("db")).unwrap();
        let runs = RunManager::new(
            store.clone(),
            Arc::new(MirrorManager::new(dir.path()).unwrap()),
        );
        let runner = TurnRunner::new(
            runs.clone(),
            dir.path(),
            "current-host".into(),
            RunnerConfig {
                supervisor: "offline".into(),
                mcp_url: "http://127.0.0.1:1/mcp".into(),
                codex: "offline".into(),
                claude: "offline".into(),
                worker_isolation: None,
            },
            |_, _| {},
        )
        .unwrap();
        let (stream, _) = broadcast::channel(8);
        let app = router(
            App {
                store: store.clone(),
                runs,
                runner: runner.clone(),
                stream,
                hub: None,
            },
            LocalAuth::new("test-only".into(), 4310),
        );

        store
            .write(|db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','Test','codex_cli','[]','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub','/repo','p','default','now'),
                           ('w1','Worker','worker','/repo','p','default','now'),
                           ('mgr','Manager','manager','/repo','p','default','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                     VALUES('t1','hub','/repo','Test','{}','explicit_user','active','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r00000001','t1','hub','w1','req-1','/repo','codex','do','/mirror','main','base','running','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(1,'r00000001',1,'agent/r1/a1','/tmp/wt','running','now')",
                    [],
                )?;
                // Stale manager turn from a previous host instance.
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(10,'mgr',NULL,NULL,'manager','running','authorized','old-host','old-boot','tok-stale-mgr','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        // A turn waiting for the Run via /api/runs/wait must not deadlock on the stale manager turn.
        let store_bg = store.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            store_bg
                .write(|db| {
                    db.execute(
                        "UPDATE runs SET status='needs_review' WHERE id='r00000001'",
                        [],
                    )?;
                    Ok(())
                })
                .unwrap();
        });
        let wait_resp = app
            .clone()
            .oneshot(
                Request::get("/api/runs/wait?ids=r00000001&timeout=2")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(wait_resp.status(), StatusCode::OK);
        let wait_body: serde_json::Value =
            serde_json::from_slice(&wait_resp.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(wait_body["runs"][0]["status"], "needs_review");

        // Recovery clears the stale turn lock so resolve_run works again.
        runner.recover().unwrap();
        store.hub_recover_inputs().unwrap();
        let resolve_resp = app
            .oneshot(
                Request::post("/api/runs/r00000001/resolve")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({"decision":"fail","note":"cleared stale lock"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resolve_resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn local_run_cap_default_and_setting_override_over_http() {
        let (dir, store, app) = fixture();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            vec!["init", "-b", "main"],
            vec!["config", "user.name", "Test"],
            vec!["config", "user.email", "test@example.invalid"],
        ] {
            assert!(std::process::Command::new("git")
                .args(&args)
                .current_dir(&repo)
                .output()
                .unwrap()
                .status
                .success());
        }
        std::fs::write(repo.join("README.md"), "hi\n").unwrap();
        assert!(std::process::Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&repo)
            .output()
            .unwrap()
            .status
            .success());
        assert!(std::process::Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(&repo)
            .output()
            .unwrap()
            .status
            .success());
        let repo_canonical = polyclave_os::canonical_real_path(&repo).unwrap();
        let repo_str = repo_canonical.to_string_lossy().into_owned();

        store
            .write({
                let repo_str = repo_str.clone();
                move |db| {
                    db.execute_batch(
                        "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                         VALUES('p','Test','codex_cli','[]','now');",
                    )?;
                    db.execute(
                        "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('hub','Hub','hub',?1,'p','fixture','now'),
                               ('w1','W1','worker',?1,'p','fixture','now'),
                               ('w2','W2','worker',?1,'p','fixture','now'),
                               ('w3','W3','worker',?1,'p','fixture','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                         VALUES('t1','hub',?1,'Test','{\"goal\":\"g\",\"allowed_paths\":[\"README.md\"]}','explicit_user',10,'active','now','now')",
                        [&repo_str],
                    )?;
                    db.execute(
                        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                         VALUES('r_1','t1','hub','w1','req-1',?1,'codex','edit','mirror','main','base','running','now','now'),
                               ('r_2','t1','hub','w2','req-2',?1,'codex','edit','mirror','main','base','pending','now','now'),
                               ('r_3','t1','hub','w3','req-3',?1,'codex','edit','mirror','main','base','running','now','now')",
                        [&repo_str],
                    )?;
                    Ok(())
                }
            })
            .unwrap();

        // With nothing configured, GET /api/settings/local-runs reports the default cap of 3.
        let get_default = app
            .clone()
            .oneshot(
                Request::get("/api/settings/local-runs")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get_default.status(), StatusCode::OK);
        let default_json: Value =
            serde_json::from_slice(&get_default.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(default_json["max_concurrent_runs"], 3);
        assert_eq!(default_json["default"], 3);
        assert_eq!(default_json["active_runs"], 3);

        // A 4th dispatch with nothing configured hits the default cap of 3.
        let post_run = |req_id: &str| {
            Request::post("/api/runs")
                .header("host", "127.0.0.1:4310")
                .header("authorization", "Bearer test-only")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "hub_session_id": "hub",
                        "request_id": req_id,
                        "vendor": "codex",
                        "repo_cwd": repo_canonical,
                        "instructions": "edit",
                        "base_branch": "main",
                        "ticket_id": "t1"
                    })
                    .to_string(),
                ))
                .unwrap()
        };
        let refused_default = app.clone().oneshot(post_run("req-4")).await.unwrap();
        assert_eq!(refused_default.status(), StatusCode::TOO_MANY_REQUESTS);
        let refused_json: Value = serde_json::from_slice(
            &refused_default
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        assert_eq!(refused_json["code"], "local_concurrency_limit");
        assert!(
            refused_json["message"].as_str().unwrap().contains('3'),
            "expected cap 3 in message: {refused_json}"
        );

        // Invalid cap values are rejected.
        for bad in [0_u32, 17_u32] {
            let bad_resp = app
                .clone()
                .oneshot(
                    Request::put("/api/settings/local-runs")
                        .header("host", "127.0.0.1:4310")
                        .header("authorization", "Bearer test-only")
                        .header("content-type", "application/json")
                        .body(Body::from(json!({"max_concurrent_runs": bad}).to_string()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(bad_resp.status(), StatusCode::BAD_REQUEST);
        }

        // Override the setting to 2.
        let put_resp = app
            .clone()
            .oneshot(
                Request::put("/api/settings/local-runs")
                    .header("host", "127.0.0.1:4310")
                    .header("authorization", "Bearer test-only")
                    .header("content-type", "application/json")
                    .body(Body::from(json!({"max_concurrent_runs": 2}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(put_resp.status(), StatusCode::OK);
        let put_json: Value =
            serde_json::from_slice(&put_resp.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(put_json["max_concurrent_runs"], 2);
        assert_eq!(put_json["default"], 3);

        // Finish one run so 2 remain active; a 3rd is still refused naming 2.
        store
            .write(|db| {
                db.execute("UPDATE runs SET status='done' WHERE id='r_1'", [])?;
                Ok(())
            })
            .unwrap();
        let refused_two = app.clone().oneshot(post_run("req-5")).await.unwrap();
        assert_eq!(refused_two.status(), StatusCode::TOO_MANY_REQUESTS);
        let refused_two_json: Value =
            serde_json::from_slice(&refused_two.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(refused_two_json["code"], "local_concurrency_limit");
        assert!(
            refused_two_json["message"].as_str().unwrap().contains('2'),
            "expected cap 2 in message: {refused_two_json}"
        );

        // Finish another run so 1 remains active; now the dispatch is accepted.
        store
            .write(|db| {
                db.execute("UPDATE runs SET status='failed' WHERE id='r_2'", [])?;
                Ok(())
            })
            .unwrap();
        let accepted = app.clone().oneshot(post_run("req-5")).await.unwrap();
        assert_eq!(accepted.status(), StatusCode::OK);
    }
}
