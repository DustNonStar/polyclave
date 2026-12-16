use super::*;
use polyclave_proto::MeshNodeStatus;

/// Stand in for an already attested transport, never a production switch.
/// Only fixtures can bind a peer, and only to a literal loopback endpoint.
pub(super) fn bind_loopback_peer(hub: &mut Hub) {
    let node = hub.store.get_mesh_node("node-win").unwrap();
    let url = polyclave_mesh::validate_private_mesh_endpoint(&node.endpoint).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    Arc::make_mut(&mut hub.verified_mesh_peers).insert(node.id, node.endpoint);
}

fn ping_node(endpoint: String) -> polyclave_store::stage3::NewMeshNode {
    let mut node = mesh_node("node-win", endpoint, &["repo"]);
    node.allowed_actions = vec!["ping".into()];
    node
}

#[tokio::test]
async fn an_online_record_shared_key_and_paired_device_are_not_a_peer_binding() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.set_mesh_key(b"0123456789abcdef0123456789abcdef".to_vec());
    let (_, invitation) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "node-win", 60)
        .unwrap();
    let _ = hub
        .store
        .exchange_pairing_ticket(&invitation, Some("node-win".into()))
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let requests = hits.clone();
    let app = Router::new().fallback(move || {
        requests.fetch_add(1, Ordering::SeqCst);
        async { Json(json!({"ok":true, "node_id":"node-win"})) }
    });
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let node = hub.store.upsert_mesh_node(ping_node(endpoint)).unwrap();
    let reached = hub.probe_mesh_nodes_once().await;
    let outbound = hub
        .call_tool(
            &ToolScope::new(1, "hub", "hub", "repo"),
            "dispatch_remote",
            json!({"node_id":"node-win", "action":"ping", "instructions":""}),
        )
        .await;
    let capability = hub
        .mesh_policy()
        .issue(polyclave_mesh::MeshScope {
            node_id: node.id.clone(),
            allowed_repos: node.allowed_repos.clone(),
            allowed_actions: node.allowed_actions.clone(),
            expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
        })
        .unwrap();
    let request = polyclave_mesh::RemoteDispatchRequest::new("repo", "ping", "", capability);
    let (inbound, _) = post_mesh_dispatch(&hub, json!(request)).await;
    server.abort();
    let _ = server.await;
    hub.close().await;
    assert_eq!(inbound, StatusCode::FORBIDDEN);
    assert!(outbound.is_err());
    assert_eq!(reached, 0);
    assert_eq!(hits.load(Ordering::SeqCst), 0);
    assert_eq!(hub.store.list_mesh_nodes().unwrap(), vec![node]);
    assert_eq!(hub.store.list_paired_devices().unwrap().len(), 1);
}

#[tokio::test]
async fn heartbeat_rejects_other_node_and_does_not_upgrade_liveness_to_identity() {
    let (_dir, mut hub, _rx) = test_hub().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let app = Router::new().route(
        "/mesh/health",
        axum::routing::get(|| async { Json(json!({"ok":true, "node_id":"different-node"})) }),
    );
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    hub.store.upsert_mesh_node(ping_node(endpoint)).unwrap();
    bind_loopback_peer(&mut hub);
    let count = hub.probe_mesh_nodes_once().await;
    let snapshot = hub.store.get_mesh_node("node-win").unwrap();
    server.abort();
    let _ = server.await;
    hub.close().await;
    assert_eq!(count, 1);
    assert_eq!(snapshot.status, MeshNodeStatus::Offline);
}

#[tokio::test]
async fn in_flight_heartbeat_cannot_restore_a_replaced_or_revoked_node() {
    for revoke in [false, true] {
        let (_dir, mut hub, _rx) = test_hub().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let (arrived, resume) = (entered.clone(), release.clone());
        let app = Router::new().route(
            "/mesh/health",
            axum::routing::get(move || {
                let (arrived, resume) = (arrived.clone(), resume.clone());
                async move {
                    arrived.notify_one();
                    resume.notified().await;
                    Json(json!({"ok":true, "node_id":"node-win"}))
                }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let mut original = ping_node(endpoint);
        original.status = MeshNodeStatus::Offline;
        hub.store.upsert_mesh_node(original).unwrap();
        bind_loopback_peer(&mut hub);
        let probing = hub.clone();
        let probe = tokio::spawn(async move { probing.probe_mesh_nodes_once().await });
        tokio::time::timeout(Duration::from_secs(5), entered.notified())
            .await
            .unwrap();
        let expected = if revoke {
            hub.store.revoke_mesh_node("node-win").unwrap()
        } else {
            let mut replacement = ping_node("http://127.0.0.1:1".into());
            replacement.status = MeshNodeStatus::Offline;
            hub.store.upsert_mesh_node(replacement).unwrap()
        };
        release.notify_one();
        let count = probe.await.unwrap();
        let after = hub.store.get_mesh_node("node-win").unwrap();
        server.abort();
        let _ = server.await;
        hub.close().await;
        assert_eq!(count, 1);
        assert_eq!(after, expected);
    }
}

#[tokio::test]
async fn moving_a_bound_endpoint_cannot_send_or_charge_before_reverification() {
    let (_dir, mut hub, _rx) = test_hub().await;
    let repo = "/repo/mesh-primary";
    let make_node = |endpoint| mesh_node("node-win", endpoint, &[repo]);
    hub.store
        .upsert_mesh_node(make_node("http://127.0.0.1:1".into()))
        .unwrap();
    bind_loopback_peer(&mut hub);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(AtomicUsize::new(0));
    let hits = requests.clone();
    let app = Router::new().fallback(move || {
        hits.fetch_add(1, Ordering::SeqCst);
        async { Json(json!({"ok":true,"node_id":"node-win","run_id":"r-mesh"})) }
    });
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    hub.store.upsert_mesh_node(make_node(endpoint)).unwrap();
    insert_ticket(&hub.store, "t-moving", "hub", repo, 2, "active");
    let scope = ToolScope::new(1, "hub", "hub", repo);
    let count = hub.probe_mesh_nodes_once().await;
    let sent = hub
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("t-moving", "req-moving"),
        )
        .await;
    let status = hub
        .call_tool(
            &scope,
            "dispatch_remote",
            json!({"node_id":"node-win", "action":"run_status", "run_id":"r-mesh"}),
        )
        .await;
    server.abort();
    let _ = server.await;
    hub.close().await;
    assert!(sent.is_err() && status.is_err());
    assert_eq!(count, 0);
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert_eq!(ticket_use(&hub.store, "t-moving"), (0, "active".into()));
    assert!(hub
        .store
        .remote_dispatch("hub", "req-moving")
        .unwrap()
        .is_none());
}
