//! Wakeups across real daemon restarts, delivered to a local HTTP receiver.

use axum::{extract::State, http::StatusCode, http::Uri, routing::post, Json, Router};
use polyclave_proto::{ChangeTopic, NotificationChannelKind};
use polyclave_store::{
    stage3::{NewNotificationChannel, NotificationDelivery},
    Store,
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

/// Guards against a hang only; no step waits for this long when it passes.
const LIMIT: Duration = Duration::from_secs(30);

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polyclaved"));
    cmd.env("POLYCLAVE_STATE_DIR", dir)
        .env("POLYCLAVE_CACHE_DIR", dir.join("cache"))
        .env("POLYCLAVE_PORT", "0")
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("POLYCLAVE_PRINT_TOKEN")
        .env_remove("POLYCLAVE_TOKEN");
    cmd
}

fn start(dir: &Path) -> Daemon {
    let mut daemon = Daemon(
        command(dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = daemon.0.stdout.take().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = sender.send(result);
    });
    let line = receiver
        .recv_timeout(LIMIT)
        .expect("daemon startup timed out")
        .unwrap();
    assert!(line.starts_with("http://127.0.0.1:"), "{line}");
    daemon
}

fn stop(dir: &Path, mut daemon: Daemon) {
    assert!(command(dir).arg("stop").status().unwrap().success());
    assert!(daemon.0.wait().unwrap().success());
}

/// One wakeup held by the receiver until the test answers it.
struct Request {
    path: String,
    body: Value,
    reply: oneshot::Sender<StatusCode>,
}

async fn receive(
    State(seen): State<mpsc::UnboundedSender<Request>>,
    uri: Uri,
    Json(body): Json<Value>,
) -> StatusCode {
    let (reply, answer) = oneshot::channel();
    let path = uri.path().to_owned();
    let _ = seen.send(Request { path, body, reply });
    answer.await.unwrap_or(StatusCode::SERVICE_UNAVAILABLE)
}

async fn next(requests: &mut mpsc::UnboundedReceiver<Request>, entity: &str, seq: i64) -> Request {
    let request = tokio::time::timeout(LIMIT, requests.recv())
        .await
        .unwrap_or_else(|_| panic!("no wakeup for {entity}"))
        .unwrap();
    // Only the live channel may ever be called.
    assert_eq!(request.path, "/live");
    assert_eq!(request.body["entity_id"], entity);
    assert_eq!(request.body["key"], seq);
    request
}

fn channel(store: &Store, id: &str, endpoint: &str, enabled: bool) {
    store
        .upsert_notification_channel(NewNotificationChannel {
            id: Some(id.into()),
            kind: NotificationChannelKind::Ntfy,
            label: "Local".into(),
            endpoint: endpoint.into(),
            topic: id.into(),
            enabled,
        })
        .unwrap();
}

fn attention(store: &Store, entity: &'static str) -> i64 {
    store
        .write(move |db| {
            Store::append_change(
                db,
                ChangeTopic::Run,
                entity,
                &json!({"status": "needs_review"}),
            )
        })
        .unwrap()
}

fn delivery(store: &Store) -> NotificationDelivery {
    store.notification_delivery("live").unwrap().unwrap()
}

fn wait_for(store: &Store, what: &str, done: impl Fn(&NotificationDelivery) -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !done(&delivery(store)) {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::yield_now();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pending_wakeups_survive_daemon_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let (seen, mut requests) = mpsc::unbounded_channel();
    let app = Router::new()
        .route("/{topic}", post(receive))
        .with_state(seen);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let store = Store::open(dir.join("polyclave.sqlite")).unwrap();
    // Channels are served newest first: the others get their turn before `live`.
    channel(&store, "live", &endpoint, true);
    channel(&store, "disabled", &endpoint, false);
    channel(&store, "removed", &endpoint, true);
    store.delete_notification_channel("removed").unwrap();

    // Stop while the send is in flight and the receiver never answers.
    let daemon = start(dir);
    let first = attention(&store, "in-flight");
    let held = next(&mut requests, "in-flight", first).await;
    stop(dir, daemon);
    let state = delivery(&store);
    assert!(state.position < first, "an unaccepted wakeup stays pending");
    assert_eq!(state.attempts, 0, "stop cut the send instead of waiting");
    drop(held);

    // Written while no daemon runs.
    let second = attention(&store, "while-stopped");
    let daemon = start(dir);
    let again = next(&mut requests, "in-flight", first).await;
    again.reply.send(StatusCode::OK).unwrap();
    let refused = next(&mut requests, "while-stopped", second).await;
    refused.reply.send(StatusCode::SERVICE_UNAVAILABLE).unwrap();
    wait_for(&store, "refusal not recorded", |s| s.attempts == 1);
    stop(dir, daemon);

    // End the backoff instead of waiting for it.
    store
        .write(|db| {
            db.execute_batch(
                "UPDATE notification_channels SET retry_at='2000-01-01T00:00:00.000Z'
                 WHERE id='live'",
            )?;
            Ok(())
        })
        .unwrap();
    let daemon = start(dir);
    let retried = next(&mut requests, "while-stopped", second).await;
    retried.reply.send(StatusCode::OK).unwrap();
    wait_for(&store, "acceptance not recorded", |s| s.position >= second);
    stop(dir, daemon);
    assert!(requests.try_recv().is_err());
    assert!(store.notification_failures("live").unwrap().is_empty());
}

/// Needs no connection, so it also runs where loopback is refused: the wakeup
/// written while no daemon runs is still attempted, and stays pending.
#[test]
fn wakeup_written_while_stopped_is_attempted_after_start() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let store = Store::open(dir.join("polyclave.sqlite")).unwrap();
    // Nothing listens on the discard port.
    channel(&store, "live", "http://127.0.0.1:9", true);
    let seq = attention(&store, "while-stopped");
    let _daemon = start(dir);
    wait_for(&store, "wakeup never handled", |s| {
        s.attempts > 0 || s.position >= seq
    });
    let state = delivery(&store);
    assert!(state.position < seq, "the pending wakeup was dropped");
    assert_eq!(state.attempts, 1);
}
