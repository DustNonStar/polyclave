use super::*;
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use polyclave_core::{mirror::MirrorManager, runner::RunnerConfig};
use tower::ServiceExt;

struct RecordingProvider(tokio::sync::mpsc::UnboundedSender<HubRequest>);
impl HubModelProvider for RecordingProvider {
    fn complete(
        &self,
        request: HubRequest,
        events: broadcast::Sender<ProviderEvent>,
    ) -> polyclave_hub::provider::ProviderFuture<'_> {
        let _ = self.0.send(request);
        Box::pin(async move {
            let _ = events.send(ProviderEvent::Finished);
            Ok(HubReply {
                text: "ok".into(),
                ..Default::default()
            })
        })
    }
}

#[tokio::test]
async fn sender_requires_local_token_and_is_stored_for_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let store = Store::open(dir.path().join("state.db")).unwrap();
    let repo = repo.to_string_lossy().into_owned();
    store.write(move |db| {
        db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','P','openai_compat','[]','now');")?;
        db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub',?1,'p','test','now')", [&repo])?;
        Ok(())
    }).unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "fixture-host".into(),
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
    let (stream, _) = broadcast::channel(64);
    let hub = Hub::new(
        store.clone(),
        runs,
        runner,
        "fixture-host".into(),
        dir.path().to_path_buf(),
        stream,
    )
    .await
    .unwrap();
    let (seen, mut requests) = tokio::sync::mpsc::unbounded_channel();
    hub.set_test_provider(Arc::new(RecordingProvider(seen)));
    let (_, secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "phone", 600)
        .unwrap();
    let (_, device) = store.exchange_pairing_ticket(&secret, None).unwrap();
    let app = router(hub.clone()).layer(axum::middleware::from_fn_with_state(
        crate::auth::LocalAuth::with_store("owner".into(), 4310, Some(store.clone())),
        crate::auth::require,
    ));
    let send = |token: &str, id: &str, sender: &str| {
        Request::builder()
            .method("POST")
            .uri("/sessions/hub/messages")
            .header("host", "127.0.0.1:4310")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"request_id":id,"text":"review text","metadata":{"sender":sender}})
                    .to_string(),
            ))
            .unwrap()
    };
    let response = app
        .clone()
        .oneshot(send(&device, "device", "reviewer"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&body).contains("local token"));
    assert!(store.hub_messages("hub").unwrap().is_empty());
    let response = app
        .clone()
        .oneshot(send("owner", "invalid", "other"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(store.hub_messages("hub").unwrap().is_empty());
    let response = app
        .oneshot(send("owner", "local", "reviewer"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let messages = store.hub_messages("hub").unwrap();
    assert_eq!(messages[0].metadata, Some(json!({"sender":"reviewer"})));
    assert_eq!(
        polyclave_hub::provider::prompt_text(&messages[0]),
        "[Message from the merge reviewer, relayed by the user]\nreview text"
    );
    let request = tokio::time::timeout(Duration::from_secs(10), requests.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(request.messages.iter().any(
        |m| m.content == "[Message from the merge reviewer, relayed by the user]\nreview text"
    ));
    hub.close().await;
}
