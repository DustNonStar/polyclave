//! The external lead's wait and acknowledgement. Waiting only reads: it starts
//! no Run and wakes no Hub.
use super::Hub;
use crate::routes::{shutdown_error, HttpError, Reply};
use axum::{
    extract::{
        rejection::{JsonRejection, QueryRejection},
        Query, State,
    },
    http::StatusCode,
    Json,
};
use polyclave_store::{LeadAck, LeadCheck};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;
use tokio::time::{sleep_until, Instant};

const CHECK_EVERY: Duration = Duration::from_millis(500);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct WaitQuery {
    repo_cwd: String,
    epoch: i64,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AckBody {
    repo_cwd: String,
    epoch: i64,
    cursor: i64,
}

fn invalid(message: &'static str) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_request", message)
}

fn lost_control() -> HttpError {
    HttpError(
        StatusCode::CONFLICT,
        "control_conflict",
        "The project is not under external control at this epoch",
    )
}

async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> polyclave_store::Result<T> + Send + 'static,
) -> Result<T, HttpError> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|_| {
            HttpError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Host operation failed",
            )
        })?
        .map_err(HttpError::from)
}

pub(super) async fn wait(
    State(hub): State<Hub>,
    query: Result<Query<WaitQuery>, QueryRejection>,
) -> Reply {
    let Query(query) = query.map_err(|_| invalid("invalid wait parameters"))?;
    let timeout = query.timeout.unwrap_or(15);
    if query.repo_cwd.trim().is_empty() || !(1..=300).contains(&timeout) {
        return Err(invalid("invalid wait parameters"));
    }
    tokio::select! {
        biased;
        _ = hub.shutdown_requested() => Err(shutdown_error()),
        reply = next(&hub, query.repo_cwd, query.epoch, Duration::from_secs(timeout)) => reply,
    }
}

async fn next(hub: &Hub, repo: String, epoch: i64, timeout: Duration) -> Reply {
    let deadline = Instant::now() + timeout;
    let mut seen = None;
    loop {
        let (store, requested) = (hub.store.clone(), repo.clone());
        match blocking(move || store.lead_check(&requested, epoch, seen)).await? {
            LeadCheck::LostControl => return Err(lost_control()),
            LeadCheck::Answer(answer) => {
                let mut reply = json!(answer);
                reply["timed_out"] = json!(false);
                return Ok(Json(reply));
            }
            LeadCheck::Waiting(state) => seen = Some(state),
        }
        // No cursor: nothing was delivered, so there is nothing to confirm.
        if Instant::now() >= deadline {
            return Ok(Json(json!({"timed_out": true, "items": []})));
        }
        #[cfg(test)]
        if let Some(waiting) = hub.lifecycle.lead_waiting.lock().unwrap().take() {
            let _ = waiting.send(());
        }
        sleep_until(deadline.min(Instant::now() + CHECK_EVERY)).await;
    }
}

pub(super) async fn ack(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    body: Result<Json<AckBody>, JsonRejection>,
) -> Reply {
    // An acknowledgement hides items, so it takes the same right as control.
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let Json(body) = body.map_err(|_| invalid("invalid acknowledgement"))?;
    if body.repo_cwd.trim().is_empty() || body.cursor < 0 {
        return Err(invalid("invalid acknowledgement"));
    }
    let done = blocking(move || {
        hub.store
            .ack_lead_position(&body.repo_cwd, body.epoch, body.cursor)
    })
    .await?;
    match done {
        LeadAck::LostControl => Err(lost_control()),
        LeadAck::PastHead => Err(invalid("cursor is past the journal head")),
        LeadAck::Stored(position) => Ok(Json(json!({"position": position}))),
    }
}
