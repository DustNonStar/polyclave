//! Three-tier Ticket scope through the real router: `POST
//! /api/sessions/{id}/tickets` and `POST /api/tickets/{id}/expand-scope`.
use super::*;
use polyclave_core::scope::validate_touched_paths;

const ALLOWED: &str = "src/lib.rs";

fn mandate() -> Value {
    json!({
        "goal": "Change one module",
        "allowed_paths": [ALLOWED],
        "forbidden_actions": [],
        "acceptance_criteria": ["ok"],
        "expandable_paths": ["crates/foo", ".github", "docs"],
        "protected_paths": ["crates/foo/secret"],
        "forbidden_paths": ["crates/foo/vendor"]
    })
}

async fn send(hub: &Hub, uri: &str, body: Value) -> (StatusCode, Value) {
    let response = daemon_router(hub)
        .oneshot(authed_post(uri, body))
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes).into_owned()));
    (status, body)
}

/// Creates a Ticket over HTTP and returns the request, so a test can repeat it.
async fn create(hub: &Hub, key: &str, mandate: Value) -> (StatusCode, Value, Value) {
    let message = hub.store.hub_enqueue("hub", key, "work").unwrap();
    let request = json!({"message_id": message.id, "title": "Scoped", "mandate": mandate});
    let (status, body) = send(hub, "/api/sessions/hub/tickets", request.clone()).await;
    (status, body, request)
}

async fn ticket(hub: &Hub) -> String {
    let (status, body, _) = create(hub, "scoped", mandate()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

async fn expand(hub: &Hub, id: &str, body: Value) -> (StatusCode, Value) {
    send(hub, &format!("/api/tickets/{id}/expand-scope"), body).await
}

fn stored(hub: &Hub, id: &str) -> Value {
    let id = id.to_owned();
    let text: String = hub
        .store
        .read(move |db| {
            Ok(
                db.query_row("SELECT mandate_json FROM tickets WHERE id=?1", [id], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn allowed(hub: &Hub, id: &str) -> Vec<String> {
    let (_, mandate) = hub.store.hub_ticket_mandate(id).unwrap();
    serde_json::from_value(mandate["allowed_paths"].clone()).unwrap()
}

fn passes(hub: &Hub, id: &str, path: &str) -> bool {
    validate_touched_paths(&[path.to_owned()], &allowed(hub, id)).allowed
}

/// The request answers `status` and leaves the stored mandate as it was.
async fn refused(hub: &Hub, id: &str, body: Value, status: StatusCode, reason: &str) {
    let before = stored(hub, id);
    let (actual, reply) = expand(hub, id, body.clone()).await;
    assert_eq!(actual, status, "{body}: {reply}");
    assert!(
        reply["message"]
            .as_str()
            .is_some_and(|m| m.contains(reason)),
        "{body}: {reply}"
    );
    assert_eq!(stored(hub, id), before, "{body}");
}

#[tokio::test]
async fn three_tier_scope_valid_expansion_persists_with_an_audit_record() {
    let (_dir, hub, _rx) = test_hub().await;
    let id = ticket(&hub).await;
    let new = "crates/foo/src/a.rs";
    assert!(!passes(&hub, &id, new));

    let request = json!({"paths": [ALLOWED, new, new], "reason": "needs a helper",
        "source": "lead", "expected_epoch": 1});
    let (status, body) = expand(&hub, &id, request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], json!(id));
    assert_eq!(body["status"], "active");
    assert_eq!(body["before_paths"], json!([ALLOWED]));
    assert_eq!(body["added_paths"], json!([new]));
    assert_eq!(body["after_paths"], json!(allowed(&hub, &id)));

    assert!(passes(&hub, &id, new));
    assert!(passes(&hub, &id, ALLOWED));
    for other in ["crates/foo/src/b.rs", "crates/foo/src/a.rs/Cargo.toml"] {
        assert!(!passes(&hub, &id, other), "{other}");
    }

    let saved = stored(&hub, &id);
    let audit = saved["scope_expansions"].as_array().unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["before_paths"], body["before_paths"]);
    assert_eq!(audit[0]["after_paths"], body["after_paths"]);
    assert_eq!(audit[0]["added_paths"], body["added_paths"]);
    assert_eq!(audit[0]["reason"], "needs a helper");
    assert_eq!(audit[0]["source"], "lead");
    assert!(audit[0]["recorded_at"].is_string());

    // A repeat changes nothing and records nothing.
    let (status, again) = expand(&hub, &id, request).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["added_paths"], json!([]));
    assert_eq!(stored(&hub, &id), saved);
    hub.close().await;
}

/// A bare directory name must not become a prefix rule.
#[tokio::test]
async fn three_tier_scope_directory_request_unlocks_nothing_below_it() {
    let (_dir, hub, _rx) = test_hub().await;
    let id = ticket(&hub).await;
    let (status, body) = expand(
        &hub,
        &id,
        json!({"paths": ["crates/foo"], "reason": "whole module"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for path in [
        "crates/foo/Cargo.toml",
        "crates/foo/src/a.rs",
        "crates/foo/secret/k",
    ] {
        assert!(!passes(&hub, &id, path), "{path}");
    }
    hub.close().await;
}

#[tokio::test]
async fn three_tier_scope_refuses_protected_and_outside_paths_atomically() {
    let (_dir, hub, _rx) = test_hub().await;
    let id = ticket(&hub).await;
    for (path, reason) in [
        ("crates/foo/Cargo.toml", "(protected)"),
        ("crates/foo/CARGO.TOML", "(protected)"),
        (".github/workflows/ci.yml", "(protected)"),
        ("crates/foo/.env", "(protected)"),
        ("crates/foo/secret/key.rs", "(protected)"),
        ("crates/foo/vendor/a.rs", "(out of scope)"),
        ("crates/bar/src/a.rs", "(out of scope)"),
        ("crates/foobar/a.rs", "(out of scope)"),
        ("crates/foo/", "(out of scope)"),
        ("crates/foo/../bar/a.rs", "(out of scope)"),
        ("/crates/foo/a.rs", "(out of scope)"),
        ("crates\\foo\\a.rs", "(out of scope)"),
        ("crates/foo/*", "not patterns"),
    ] {
        // The valid file in the same request must not get through either.
        let body = json!({"paths": ["crates/foo/ok.rs", path], "reason": "try"});
        refused(&hub, &id, body, StatusCode::CONFLICT, reason).await;
    }
    assert_eq!(allowed(&hub, &id), [ALLOWED]);
    hub.close().await;
}

#[tokio::test]
async fn three_tier_scope_checks_request_epoch_pause_and_ticket_state() {
    let (_dir, hub, _rx) = test_hub().await;
    let id = ticket(&hub).await;
    let valid = json!({"paths": ["crates/foo/a.rs"], "reason": "try"});

    for (body, reason) in [
        (json!({"paths": [], "reason": "x"}), "paths"),
        (json!({"paths": [" "], "reason": "x"}), "paths"),
        (
            json!({"paths": ["crates/foo/a.rs"], "reason": " "}),
            "reason",
        ),
        (
            json!({"paths": ["crates/foo/a.rs"], "reason": "x", "source": ""}),
            "source",
        ),
        (json!({"paths": ["crates/foo/a.rs"]}), "invalid scope"),
        (
            json!({"paths": ["crates/foo/a.rs"], "reason": "x", "force": true}),
            "invalid scope",
        ),
    ] {
        refused(&hub, &id, body, StatusCode::BAD_REQUEST, reason).await;
    }

    let mut stale = valid.clone();
    stale["expected_epoch"] = json!(2);
    refused(&hub, &id, stale, StatusCode::CONFLICT, "epoch").await;

    hub.store.set_pause(true, None).unwrap();
    refused(&hub, &id, valid.clone(), StatusCode::CONFLICT, "paused").await;
    hub.store.set_pause(false, None).unwrap();

    let uri = format!("/api/tickets/{id}/expand-scope");
    let anonymous = Request::post(&uri)
        .header("host", "127.0.0.1:4310")
        .header("content-type", "application/json")
        .body(Body::from(valid.to_string()))
        .unwrap();
    let response = daemon_router(&hub).oneshot(anonymous).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(allowed(&hub, &id), [ALLOWED]);

    let (status, _) = expand(&hub, "t-none", valid.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Only the state of the Ticket was missing: the same request is fine before.
    let (status, body) = expand(&hub, &id, valid.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for state in ["cancelled", "done", "blocked_on_user"] {
        hub.store
            .write({
                let id = id.clone();
                move |db| {
                    db.execute(
                        "UPDATE tickets SET status=?2 WHERE id=?1",
                        [id, state.into()],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        refused(&hub, &id, valid.clone(), StatusCode::CONFLICT, state).await;
    }
    hub.close().await;
}

#[tokio::test]
async fn three_tier_scope_creation_is_optional_validated_and_repeatable() {
    let (_dir, hub, _rx) = test_hub().await;
    let mut plain = mandate();
    for key in ["expandable_paths", "protected_paths", "forbidden_paths"] {
        plain.as_object_mut().unwrap().remove(key);
    }
    let (status, body, _) = create(&hub, "plain", plain.clone()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let plain_id = body["id"].as_str().unwrap();
    assert_eq!(stored(&hub, plain_id), plain);
    // Without expandable rules there is nothing to expand into.
    let body = json!({"paths": ["crates/foo/a.rs"], "reason": "try"});
    refused(&hub, plain_id, body, StatusCode::CONFLICT, "out of scope").await;

    for (n, (key, rule)) in [
        ("expandable_paths", "../up"),
        ("protected_paths", ""),
        ("forbidden_paths", "/abs"),
        ("allowed_paths", "a\\b"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut bad = mandate();
        bad[key] = json!([rule]);
        let (status, body, _) = create(&hub, &format!("bad-{n}"), bad).await;
        assert_eq!(status, StatusCode::CONFLICT, "{key}: {body}");
    }

    // A lost answer: the same creation finds its Ticket, also when expanded.
    let (_, first, request) = create(&hub, "repeat", mandate()).await;
    let id = first["id"].as_str().unwrap();
    for file in ["crates/foo/a.rs", "crates/foo/b.rs"] {
        let (status, body) = expand(&hub, id, json!({"paths": [file], "reason": "r"})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (status, again) = send(&hub, "/api/sessions/hub/tickets", request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["id"], first["id"]);
    let mut other = request;
    other["mandate"]["protected_paths"] = json!(["docs"]);
    let (status, _) = send(&hub, "/api/sessions/hub/tickets", other).await;
    assert_eq!(status, StatusCode::CONFLICT);
    hub.close().await;
}

/// The two requests of the MCP tool `create_ticket`, with the mandate it builds.
#[tokio::test]
async fn three_tier_scope_lead_create_ticket_requests_are_accepted() {
    let (_dir, hub, _rx) = test_hub().await;
    let mandate = crate::lead_mcp_tools::ticket_mandate(&mandate()).unwrap();
    let (status, message) = send(
        &hub,
        "/api/sessions/hub/messages",
        json!({"request_id": "lead", "text": "Scoped", "basis_only": true,
            "ticket_scope": {"title": "Scoped", "mandate": mandate, "max_runs": 4}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{message}");
    let (status, body) = send(
        &hub,
        "/api/sessions/hub/tickets",
        json!({"message_id": message["id"], "title": "Scoped", "mandate": mandate}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(stored(&hub, body["id"].as_str().unwrap()), mandate);
    hub.close().await;
}

/// The scope rules live in the stored mandate, which dispatch parses strictly.
#[tokio::test]
async fn three_tier_scope_ticket_can_still_be_dispatched() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "initial"]);
    hub.store
        .write({
            let repo = repo.to_str().unwrap().to_owned();
            move |db| {
                db.execute("UPDATE sessions SET repo_cwd=?1 WHERE id='hub'", [repo])?;
                Ok(())
            }
        })
        .unwrap();
    let id = ticket(&hub).await;
    let request = |key: &str| RunRequest {
        hub_session_id: "hub".into(),
        request_id: key.into(),
        vendor: Vendor::Codex,
        model: None,
        reasoning_effort: None,
        repo_cwd: repo.clone(),
        instructions: "work".into(),
        base_branch: "main".into(),
        ticket_id: Some(id.clone()),
        review_only: false,
    };
    let (before, _) = hub.triage.dispatch(request("before")).unwrap();
    assert!(!before.instructions.contains("crates/foo"));

    let body = json!({"paths": ["crates/foo/a.rs"], "reason": "audit-only text"});
    let (status, reply) = expand(&hub, &id, body).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let (after, new) = hub.triage.dispatch(request("after")).unwrap();
    assert!(new);
    assert!(after.instructions.contains("crates/foo/"));
    assert!(!after.instructions.contains("audit-only text"));
    hub.close().await;
}
