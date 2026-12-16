use super::{tests::test_hub, *};
use crate::{auth::LocalAuth, routes};
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use tokio::time::timeout;
use tower::ServiceExt;

fn app(hub: &Hub, runner: TurnRunner) -> Router {
    let auth = LocalAuth::with_store("fixture".into(), 4310, Some(hub.store.clone()));
    let stop = hub.clone();
    routes::router(
        routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner,
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        auth.clone(),
    )
    .merge(crate::daemon::router(auth, move || stop.begin_shutdown()))
}

fn request(method: &str, path: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:4310")
        .header("authorization", "Bearer fixture")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn assert_shutdown(response: Response) {
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["code"], "daemon_shutdown");
    assert!(value.get("runs").is_none() && value.get("timed_out").is_none());
}

#[tokio::test]
async fn shutdown_wakes_wait_and_sse_before_drain_and_refuses_late_work() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store.write(|db| {
        db.execute_batch("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('w','Worker','worker','repo','api','fixture','now');
            INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,runs_used,status,created_at,updated_at) VALUES('t','hub','repo','Test','{}','explicit_user',1,'active','now','now');
            INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('r12345678','t','hub','w','first','repo','codex','test','mirror','main','base','pending','now','now');")?;
        Ok(())
    }).unwrap();
    let app = app(&hub, hub.runner.clone());
    let sse = app
        .clone()
        .oneshot(request("GET", "/api/events", Value::Null))
        .await
        .unwrap();
    assert_eq!(sse.status(), StatusCode::OK);
    let wait = "/api/runs/wait?ids=r12345678&timeout=300";
    let before = hub.stream.receiver_count();
    let waiter = tokio::spawn(app.clone().oneshot(request("GET", wait, Value::Null)));
    timeout(Duration::from_secs(3), async {
        while hub.stream.receiver_count() == before {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("wait must be subscribed before stop");

    // A peer that never completes an in-flight request must not prevent wakeup.
    let (tx, _rx) = watch::channel(false);
    let blocked = tokio::spawn(std::future::pending::<()>());
    let peer = blocked.abort_handle();
    *hub.lifecycle.mesh_probe.lock().await = Some((tx, blocked));
    let stop = app
        .clone()
        .oneshot(request("POST", "/api/shutdown", Value::Null))
        .await
        .unwrap();
    assert_eq!(stop.status(), StatusCode::OK);
    assert!(
        hub.is_closed(),
        "fence must precede shutdown acknowledgement"
    );
    let closer = tokio::spawn({
        let hub = hub.clone();
        async move { hub.close().await }
    });
    timeout(Duration::from_secs(2), async {
        assert_shutdown(waiter.await.unwrap().unwrap()).await;
        sse.into_body().collect().await.unwrap();
        for path in [wait, "/api/events"] {
            assert_shutdown(
                app.clone()
                    .oneshot(request("GET", path, Value::Null))
                    .await
                    .unwrap(),
            )
            .await;
        }
        for path in [
            "/api/runs",
            "/api/runs/r12345678/retry",
            "/api/runs/r12345678/worker-chat",
            "/api/sessions/hub/messages",
            "/api/pr-gates/r12345678/run",
            "/api/councils",
        ] {
            assert_shutdown(
                app.clone()
                    .oneshot(request("POST", path, json!({})))
                    .await
                    .unwrap(),
            )
            .await;
        }
        for path in ["/api/health", "/api/runs"] {
            let read = app
                .clone()
                .oneshot(request("GET", path, Value::Null))
                .await
                .unwrap();
            assert_eq!(read.status(), StatusCode::OK);
        }
        let cancel = app
            .oneshot(request("POST", "/api/runs/r12345678/cancel", Value::Null))
            .await
            .unwrap();
        assert_eq!(
            cancel.status(),
            StatusCode::CONFLICT,
            "no live Worker; cancellation still reaches the handler"
        );
    })
    .await
    .expect("waiters must not rely on worker settlement or their own timeout");
    timeout(Duration::from_secs(5), closer)
        .await
        .unwrap()
        .unwrap();
    assert!(peer.is_finished());
    assert_eq!(
        hub.runs.get("r12345678").unwrap().status,
        polyclave_proto::RunStatus::Pending
    );
    hub.runner.recover().unwrap();
    assert_eq!(
        hub.runs.get("r12345678").unwrap().status,
        polyclave_proto::RunStatus::Interrupted
    );
}

#[tokio::test]
async fn shutdown_during_dispatch_preflight_cannot_charge_or_launch_after_drain() {
    let (dir, hub, _rx) = test_hub().await;
    let (done, _, sha) = super::tests::setup_git_run_fixture(dir.path(), &hub);
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (release, waiting) = std::sync::mpsc::channel();
    let barrier = Mutex::new(Some((entered, waiting)));
    let runner = hub.runner.clone().with_free_space_probe(move |_| {
        if let Some((tx, rx)) = barrier.lock().unwrap().take() {
            tx.send(()).unwrap();
            rx.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        Ok(u64::MAX)
    });
    let app = app(&hub, runner);
    let dispatch = tokio::spawn(app.oneshot(request(
        "POST",
        "/api/runs",
        json!({
            "hub_session_id":"hub", "request_id":"late", "ticket_id":"t-gate",
            "vendor":"codex", "repo_cwd":dir.path().join("repo"),
            "instructions":"late", "base_branch":"main"
        }),
    )));
    timeout(Duration::from_secs(5), ready)
        .await
        .unwrap()
        .unwrap();
    hub.close().await;
    release.send(()).unwrap();
    assert_shutdown(dispatch.await.unwrap().unwrap()).await;
    assert!(hub.runner.wait_idle(Duration::ZERO));
    for _ in 0..2 {
        hub.runner.recover().unwrap();
        assert_eq!(hub.runs.list().unwrap().len(), 1);
        assert_eq!(hub.store.hub_ticket_mandate("t-gate").unwrap().0.used, 1);
        let saved = hub.runs.get(&done).unwrap();
        assert_eq!(saved.status, polyclave_proto::RunStatus::Done);
        assert_eq!(saved.result_sha.as_ref(), Some(&sha));
        assert_eq!(super::tests::attempts_of(&hub, &done), [(71, 1)]);
    }
}
