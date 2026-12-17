use super::{insert_ticket, test_hub};
use crate::{auth::LocalAuth, hub_api::Hub, routes};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use tower::ServiceExt;

fn app(hub: &Hub) -> Router {
    routes::router(
        routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        LocalAuth::with_store("owner".into(), 4310, Some(hub.store.clone())),
    )
}

struct Caller {
    bearer: String,
    via_peer: bool,
}

impl Caller {
    fn request(&self, path: &str, body: Option<Value>) -> Request<Body> {
        let request = match body {
            None => Request::get(path),
            Some(_) => Request::post(path),
        };
        let request = if self.via_peer {
            request
                .header("host", "phone.example.org")
                .header("tailscale-user-login", "fixture")
        } else {
            request.header("host", "127.0.0.1:4310")
        };
        request
            .header("authorization", format!("Bearer {}", self.bearer))
            .header("content-type", "application/json")
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap()
    }

    async fn json(&self, app: &Router, path: &str, body: Option<Value>) -> Value {
        let response = app.clone().oneshot(self.request(path, body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        serde_json::from_slice(&to_bytes(response.into_body(), 1024 * 1024).await.unwrap()).unwrap()
    }

    async fn denied(&self, app: &Router, path: &str, body: Option<Value>) {
        let response = app.clone().oneshot(self.request(path, body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
}

async fn pair(app: &Router, via_peer: bool, access: Option<Value>) -> Caller {
    let owner = Caller {
        bearer: "owner".into(),
        via_peer: false,
    };
    let mut invite = json!({"device_label":"test","client_kind":"ios"});
    if let Some(access) = access {
        invite["access"] = access;
    }
    let ticket = owner.json(app, "/api/pairing/tickets", Some(invite)).await;
    let mut request = Caller {
        bearer: String::new(),
        via_peer,
    }
    .request(
        "/api/pairing/exchange",
        Some(json!({"secret":ticket["secret"]})),
    );
    request.headers_mut().remove("authorization");
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    Caller {
        bearer: body["token"].as_str().unwrap().to_owned(),
        via_peer,
    }
}

#[tokio::test]
async fn grants_not_transport_control_ticket_management_and_project_registration() {
    let (dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let (_, secret) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "legacy", 60)
        .unwrap();
    let (_, legacy) = hub.store.exchange_pairing_ticket(&secret, None).unwrap();
    let legacy = Caller {
        bearer: legacy,
        via_peer: false,
    };
    insert_ticket(&hub.store, "budget", "hub", "repo", 1, "active");
    let extra = dir.path().join("extra");
    std::fs::create_dir(&extra).unwrap();
    let register = json!({"name":"extra", "repo_cwd":extra});
    legacy
        .denied(&app, "/api/sessions", Some(register.clone()))
        .await;
    legacy
        .denied(
            &app,
            "/api/tickets/budget/extend",
            Some(json!({"add_runs":1})),
        )
        .await;
    legacy
        .denied(
            &app,
            "/api/tickets/budget/close",
            Some(json!({"status":"done"})),
        )
        .await;
    legacy
        .denied(
            &app,
            "/api/tickets/budget/settle-lead-merge",
            Some(json!({
                "merged_sha": "0123456789abcdef0123456789abcdef01234567",
                "merger": "merge-reviewer"
            })),
        )
        .await;
    assert_eq!(
        legacy
            .json(&app, "/api/sessions", None)
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let phone = pair(&app, true, None).await;
    phone.json(&app, "/api/sessions", Some(register)).await;
    phone
        .json(
            &app,
            "/api/tickets/budget/extend",
            Some(json!({"add_runs":1})),
        )
        .await;
    phone
        .json(
            &app,
            "/api/tickets/budget/close",
            Some(json!({"status":"done"})),
        )
        .await;
    let desktop = pair(&app, false, None).await;
    let projects = phone.json(&app, "/api/sessions", None).await;
    assert_eq!(projects.as_array().unwrap().len(), 2);
    assert_eq!(projects, desktop.json(&app, "/api/sessions", None).await);
    hub.close().await;
}

#[tokio::test]
async fn read_only_invitation_limits_both_connections_to_selected_existing_hubs() {
    let (dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("hello.txt"), "other").unwrap();
    let (other, _) = hub
        .store
        .project_hub(other.to_str().unwrap(), "Other")
        .unwrap();
    for via_peer in [false, true] {
        let reader = pair(
            &app,
            via_peer,
            Some(json!({"role":"read_only","project_ids":["hub"]})),
        )
        .await;
        let list = reader.json(&app, "/api/sessions", None).await;
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["id"], "hub");
        let query = json!({"path":"hello.txt"});
        let file = reader
            .json(&app, "/api/sessions/hub/repo-file", Some(query.clone()))
            .await;
        assert!(file["text"].as_str().unwrap().contains("line1"));
        reader.json(&app, "/api/sessions/hub/messages", None).await;
        reader
            .denied(
                &app,
                &format!("/api/sessions/{other}/repo-file"),
                Some(query),
            )
            .await;
        reader
            .denied(&app, &format!("/api/sessions/{other}/messages"), None)
            .await;
        reader.denied(&app, "/api/events", None).await;
        reader.denied(&app, "/api/runs", None).await;
        reader
            .denied(
                &app,
                "/api/sessions/hub/messages",
                Some(json!({"text":"note","request_id":"a"})),
            )
            .await;
        reader
            .denied(
                &app,
                "/api/pairing/tickets",
                Some(json!({"device_label":"another","client_kind":"web"})),
            )
            .await;
        reader
            .denied(
                &app,
                "/api/sessions",
                Some(json!({"name":"another","repo_cwd":dir.path()})),
            )
            .await;
    }
    let owner = Caller {
        bearer: "owner".into(),
        via_peer: false,
    };
    assert_eq!(
        owner
            .json(&app, "/api/sessions", None)
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let invalid = json!({"device_label":"test","client_kind":"ios","access":{"role":"read_only","project_ids":["missing"]}});
    let response = app
        .oneshot(owner.request("/api/pairing/tickets", Some(invalid)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(hub.store.list_pairing_tickets().unwrap().len(), 2);
    hub.close().await;
}

async fn stream_body(app: &Router, caller: &Caller) -> Body {
    let response = app
        .clone()
        .oneshot(caller.request("/api/events", None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.into_body()
}

async fn has_frame(body: &mut Body) -> bool {
    use http_body_util::BodyExt;
    tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
        .await
        .expect("bounded stream progress")
        .transpose()
        .unwrap()
        .is_some()
}

#[tokio::test]
async fn revocation_between_authentication_and_subscription_rejects_the_stream() {
    use std::sync::Arc;
    let (_dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let device = pair(&app, true, None).await;
    let id = &hub.store.list_paired_devices().unwrap()[0].id;
    let gate = Arc::new(tokio::sync::Barrier::new(2));
    let pending = tokio::spawn(
        app.clone()
            .layer(axum::Extension(gate.clone()))
            .oneshot(device.request("/api/events", None)),
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), gate.wait())
        .await
        .expect("request reached the subscription boundary");
    let owner = Caller {
        bearer: "owner".into(),
        via_peer: false,
    };
    owner
        .json(&app, &format!("/api/devices/{id}/revoke"), Some(json!({})))
        .await;
    gate.wait().await;
    assert_eq!(
        pending.await.unwrap().unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    let fresh = app
        .oneshot(device.request("/api/events", None))
        .await
        .unwrap();
    assert_eq!(fresh.status(), StatusCode::UNAUTHORIZED);
    hub.close().await;
}

#[tokio::test]
async fn revoked_stream_discards_queued_frames_even_without_a_broadcast() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let device = pair(&app, false, None).await;
    let id = &hub.store.list_paired_devices().unwrap()[0].id;
    let mut body = stream_body(&app, &device).await;
    hub.stream
        .send((
            "hub".into(),
            polyclave_proto::AgentEvent::TextDelta {
                text: "fixture".into(),
            }
            .into(),
        ))
        .unwrap();
    hub.store.revoke_paired_device(id).unwrap();
    assert!(!has_frame(&mut body).await);
    hub.close().await;
}

#[tokio::test]
async fn reducing_access_stops_buffered_replay_only_for_that_device() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let device = pair(&app, true, None).await;
    let id = &hub.store.list_paired_devices().unwrap()[0].id;
    let other = pair(&app, true, None).await;
    let mut active = stream_body(&app, &device).await;
    let mut pending = stream_body(&app, &device).await;
    let mut unaffected = stream_body(&app, &other).await;
    assert!(has_frame(&mut active).await);
    hub.store
        .restrict_paired_device(id, vec!["hub".into()])
        .unwrap();
    assert!(!has_frame(&mut active).await);
    assert!(!has_frame(&mut pending).await);
    assert!(has_frame(&mut unaffected).await);
    device.denied(&app, "/api/events", None).await;
    assert_eq!(
        device.json(&app, "/api/sessions", None).await[0]["id"],
        "hub"
    );
    hub.close().await;
}

#[tokio::test]
async fn pairing_origins_require_a_valid_https_authority_and_keep_desktop_access() {
    use crate::hub_api::pairing_origin_from_env;

    let auth = LocalAuth::new("fixture".into(), 4310);
    assert!(auth.origin_allowed("http://127.0.0.1:4310", Some("127.0.0.1:4310"), None));
    assert!(auth.origin_allowed("tauri://localhost", None, None));
    for authority in [
        "host.tailnet.ts.net",
        "phone.example.org:8443",
        "localhost",
        "127.0.0.1:4310",
        "[::1]:8443",
    ] {
        let origin = format!("https://{authority}");
        assert_eq!(
            pairing_origin_from_env(Some(format!("{origin}/"))).as_deref(),
            Some(origin.as_str())
        );
        assert!(auth.origin_allowed(&origin, Some(authority), Some("fixture")));
    }
    for bad in [
        "https://:443",
        "https://host:",
        "https://host:0",
        "https://host:65536",
        "https://host:bad",
        "https://host:443:443",
        "https://not..a.name",
        "https://[invalid]",
        "https://host//",
        "https://host/#fragment",
        "https:///missing",
        "https://invalid name",
        "ftp://host",
        "http://host",
    ] {
        assert_eq!(pairing_origin_from_env(Some(bad.into())), None, "{bad}");
    }

    let (_dir, hub, _rx) = test_hub().await;
    let app = app(&hub);
    let owner = Caller {
        bearer: "owner".into(),
        via_peer: false,
    };
    for (input, expected) in [
        ("https://host:bad", None),
        (
            "https://host.tailnet.ts.net:8443/",
            Some("https://host.tailnet.ts.net:8443"),
        ),
    ] {
        hub.set_pairing_origin(pairing_origin_from_env(Some(input.into())));
        let body = owner
            .json(
                &app,
                "/api/pairing/tickets",
                Some(json!({"device_label":"fixture","client_kind":"web"})),
            )
            .await;
        assert_eq!(body["origin"].as_str(), expected);
        assert_eq!(body["qr_uri"].is_string(), expected.is_some());
    }
    hub.close().await;
}
