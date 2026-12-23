//! Project check lists over the daemon's real router and authentication.
use super::test_hub;
use crate::{auth::LocalAuth, hub_api::Hub, routes};
use axum::{
    body::{to_bytes, Body},
    http::{Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::path::Path;
use tower::ServiceExt;

const CHECKS: &str = "/api/projects/checks";
const OWNER: &str = "owner";

fn app(hub: &Hub) -> Router {
    routes::router(
        routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        LocalAuth::with_store(OWNER.into(), 4310, Some(hub.store.clone())),
    )
}

async fn call(
    app: &Router,
    token: Option<&str>,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:4310")
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    call(app, Some(OWNER), Method::GET, path, None).await
}

async fn put(app: &Router, body: &Value) -> (StatusCode, Value) {
    call(app, Some(OWNER), Method::PUT, CHECKS, Some(body)).await
}

fn query(path: &str, repo: &Path) -> String {
    let encoded: String = repo
        .to_str()
        .unwrap()
        .bytes()
        .map(|byte| format!("%{byte:02X}"))
        .collect();
    format!("{path}?repo_cwd={encoded}")
}

fn entry(id: &str, cwd: &str) -> Value {
    json!({
        "id": id,
        "name": "Unit tests",
        "program": "npm",
        "args": ["run", "test"],
        "cwd": cwd,
        "is_test": true,
        "required_platforms": ["macos"],
        "trigger_paths": ["ui/"],
        "executor": "host",
        "confirmed": true,
    })
}

#[tokio::test]
async fn project_checks_round_trip_and_invalid_lists_change_nothing() {
    let (dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let repo = dir.path().join("repo");
    let checks = query(CHECKS, &repo);

    let (status, before) = get(&app, &checks).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        before,
        json!({"configured": false, "repo_cwd": repo, "checks": [], "updated_at": null})
    );

    let (status, saved) = put(
        &app,
        &json!({"repo_cwd": repo, "checks": [entry("ui-test", "ui")]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["configured"], true);
    let updated_at = saved["updated_at"].as_str().unwrap();
    assert!(!updated_at.is_empty());
    let mut expected = entry("ui-test", "ui");
    expected["updated_at"] = json!(updated_at);
    assert_eq!(saved["checks"], json!([expected]));
    assert_eq!(get(&app, &checks).await, (StatusCode::OK, saved.clone()));

    let mut unknown_field = entry("ui-test", "ui");
    unknown_field["shell"] = json!(true);
    let mut shell_line = entry("ui-test", "ui");
    shell_line["program"] = json!("npm test && true");
    for body in [
        json!({"repo_cwd": repo, "checks": [entry("ui-test", "../outside")]}),
        json!({"repo_cwd": repo, "checks": [entry("ui-test", "/tmp")]}),
        json!({"repo_cwd": repo, "checks": [entry("same", "ui"), entry("same", "ui")]}),
        json!({"repo_cwd": repo, "checks": [shell_line]}),
        json!({"repo_cwd": repo, "checks": [unknown_field]}),
        json!({"repo_cwd": repo, "checks": [], "force": true}),
        json!({"repo_cwd": repo}),
        json!({"repo_cwd": "", "checks": []}),
        json!({"repo_cwd": "repo", "checks": []}),
    ] {
        let (status, refused) = put(&app, &body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body} -> {refused}");
    }
    assert_eq!(get(&app, &checks).await, (StatusCode::OK, saved));

    // An empty list is a choice, not the absence of one.
    let (status, emptied) = put(&app, &json!({"repo_cwd": repo, "checks": []})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(emptied["configured"], true);
    assert_eq!(emptied["checks"], json!([]));
    assert_eq!(get(&app, &checks).await, (StatusCode::OK, emptied));
}

#[tokio::test]
async fn project_checks_suggestions_are_unconfirmed_and_not_stored() {
    let (dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let repo = dir.path().join("repo");
    // Running any suggested script would leave this file behind.
    std::fs::write(
        repo.join("package.json"),
        r#"{"scripts":{"build":"touch executed","test":"touch executed"}}"#,
    )
    .unwrap();

    let (status, body) = get(&app, &query("/api/projects/checks/suggest", &repo)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["repo_cwd"], json!(repo));
    let suggestions = body["suggestions"].as_array().unwrap();
    let ids: Vec<_> = suggestions.iter().map(|s| &s["id"]).collect();
    assert_eq!(ids, ["node-build", "node-test"]);
    assert!(suggestions.iter().all(|s| s["confirmed"] == false));
    assert!(!repo.join("executed").exists());
    let (_, stored) = get(&app, &query(CHECKS, &repo)).await;
    assert_eq!(stored["configured"], false);

    // A suggestion can be sent back as it is.
    let (status, saved) = put(&app, &json!({"repo_cwd": repo, "checks": suggestions})).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
}

#[tokio::test]
async fn project_checks_refuse_bad_queries_and_callers_without_authority() {
    let (dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let repo = dir.path().join("repo");
    let suggest = "/api/projects/checks/suggest";

    for path in [
        CHECKS.to_owned(),
        suggest.to_owned(),
        format!("{CHECKS}?repo_cwd=repo"),
        format!("{suggest}?repo_cwd=repo"),
        format!("{}&extra=1", query(CHECKS, &repo)),
        query(suggest, &repo.join("missing")),
    ] {
        let (status, _) = get(&app, &path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }

    let list = json!({"repo_cwd": repo, "checks": []});
    let requests = [
        (Method::GET, query(CHECKS, &repo), None),
        (Method::GET, query(suggest, &repo), None),
        (Method::PUT, CHECKS.to_owned(), Some(&list)),
    ];
    for (method, path, body) in &requests {
        let (status, _) = call(&app, None, method.clone(), path, *body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }

    let (_, secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "phone", 60)
        .unwrap();
    let (_, token) = hub.store.exchange_pairing_ticket(&secret, None).unwrap();
    // A paired device without a management grant may look, not confirm.
    for ((method, path, body), expected) in
        requests
            .iter()
            .zip([StatusCode::OK, StatusCode::FORBIDDEN, StatusCode::FORBIDDEN])
    {
        let (status, _) = call(&app, Some(&token), method.clone(), path, *body).await;
        assert_eq!(status, expected, "{method} {path}");
    }
    let (_, stored) = get(&app, &query(CHECKS, &repo)).await;
    assert_eq!(stored["configured"], false);
}
