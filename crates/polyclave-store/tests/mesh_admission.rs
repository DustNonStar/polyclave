use polyclave_proto::MeshNodeStatus;
use polyclave_store::{stage3::NewMeshNode, Error, Store};

fn node(id: &str) -> NewMeshNode {
    NewMeshNode {
        id: id.into(),
        name: "Test receiver".into(),
        endpoint: "http://127.0.0.1:1".into(),
        os_family: "linux".into(),
        allowed_repos: vec!["project".into()],
        allowed_actions: vec!["worker_run".into()],
        status: MeshNodeStatus::Online,
    }
}

#[test]
fn mesh_revocation_survives_stale_save_and_reopen() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("state.sqlite");
    let store = Store::open(&path).unwrap();
    store.upsert_mesh_node(node("a")).unwrap();
    store.upsert_mesh_node(node("b")).unwrap();
    let stale = node("a");
    let revoked = store.revoke_mesh_node("a").unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(matches!(
        store.upsert_mesh_node(stale),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.get_mesh_node("a").unwrap(), revoked);
    let mut other = node("b");
    other.name = "Renamed".into();
    assert_eq!(store.upsert_mesh_node(other).unwrap().name, "Renamed");
}

#[test]
fn mesh_authorization_needs_unbroken_node_evidence_and_current_policy() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path().join("state.sqlite")).unwrap();
    store.upsert_mesh_node(node("a")).unwrap();
    let snapshot = store.mesh_admission_snapshot("a").unwrap();
    let check = |repo, action| store.read(|db| snapshot.check(db, repo, action));
    check("project", "worker_run").unwrap();
    assert!(check("other", "worker_run").is_err());
    assert!(check("project", "run_status").is_err());
    store.upsert_mesh_node(node("b")).unwrap();
    check("project", "worker_run").unwrap();
    store.set_pause(true, None).unwrap();
    assert!(check("project", "worker_run").is_err());
    store.set_pause(false, None).unwrap();
    check("project", "worker_run").unwrap();

    // Simulate an edit followed by a restore with an identical row including
    // the same clock tick. The retained event must invalidate the old proof.
    let mut edited = node("a");
    edited.endpoint = "http://127.0.0.1:3".into();
    store.upsert_mesh_node(edited).unwrap();
    assert!(check("project", "worker_run").is_err());
    store.upsert_mesh_node(node("a")).unwrap();
    let heartbeat = snapshot.node().last_heartbeat_at.clone();
    store
        .write(move |db| {
            db.execute(
                "UPDATE mesh_nodes SET last_heartbeat_at=?1 WHERE id='a'",
                [heartbeat],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(snapshot.node(), &store.get_mesh_node("a").unwrap());
    assert!(check("project", "worker_run").is_err());
    let fresh = store.mesh_admission_snapshot("a").unwrap();
    store
        .read(|db| fresh.check(db, "project", "worker_run"))
        .unwrap();

    // An event gap is not proof that the node was unchanged.
    store.upsert_mesh_node(node("b")).unwrap();
    store.upsert_mesh_node(node("b")).unwrap();
    store
        .write(|db| {
            db.execute(
                "DELETE FROM change_log WHERE seq < (SELECT MAX(seq) FROM change_log)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(store
        .read(|db| fresh.check(db, "project", "worker_run"))
        .is_err());
}

#[test]
fn mesh_reservations_bind_work_across_restart_and_reject_legacy_ambiguity() {
    use polyclave_store::remote_dispatch::{RemoteCharge, RemoteOutcome, RemoteWork};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("state.sqlite");
    let store = Store::open(&path).unwrap();
    store.upsert_mesh_node(node("a")).unwrap();
    let (hub, _) = store.project_hub("project", "Hub").unwrap();
    let msg = store.hub_enqueue(&hub, "legacy", "synthetic").unwrap();
    let ticket = store
        .hub_ticket(
            &hub,
            msg.id,
            "Scoped",
            serde_json::json!({"goal":"work","allowed_paths":["CHANGELOG.md"]}),
            4,
        )
        .unwrap();
    store
        .charge_remote_dispatch(&hub, "legacy", "a", &ticket.id, "project")
        .unwrap();
    drop(store);
    // Simulate the old table with an unbound reservation still present.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("ALTER TABLE remote_dispatches DROP COLUMN request_digest;")
        .unwrap();
    let reserve = |store: &Store, key: &str, instructions: &str| {
        let proof = store.mesh_admission_snapshot("a")?;
        store.charge_bound_remote_dispatch(
            &hub,
            key,
            &ticket.id,
            "project",
            RemoteWork {
                snapshot: &proof,
                vendor: "codex",
                model: None,
                base_branch: "main",
                instructions,
            },
        )
    };
    let store = Store::open(&path).unwrap();
    assert!(matches!(
        reserve(&store, "legacy", "same?"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        reserve(&store, "new", "exact"),
        Ok(RemoteCharge::Charged(_))
    ));
    store
        .record_remote_dispatch_outcome(&hub, "new", RemoteOutcome::AtLimit, None, None)
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(matches!(
        reserve(&store, "new", "different"),
        Err(Error::ConflictError)
    ));
    assert_eq!(
        store.remote_dispatch(&hub, "new").unwrap().unwrap().outcome,
        "at_limit"
    );
    assert!(matches!(
        reserve(&store, "new", "exact"),
        Ok(RemoteCharge::Existing(_))
    ));
    let old = store.mesh_admission_snapshot("a").unwrap();
    let mut changed = node("a");
    changed.endpoint = "http://127.0.0.1:2".into();
    store.upsert_mesh_node(changed).unwrap();
    assert!(matches!(
        reserve(&store, "new", "exact"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.charge_bound_remote_dispatch(
            &hub,
            "stale",
            &ticket.id,
            "project",
            RemoteWork {
                snapshot: &old,
                vendor: "codex",
                model: None,
                base_branch: "main",
                instructions: "new"
            }
        ),
        Err(Error::ConflictError)
    ));
    store.set_pause(true, None).unwrap();
    assert!(matches!(
        reserve(&store, "paused", "new"),
        Err(Error::ConflictError)
    ));
    store.set_pause(false, None).unwrap();
    store.revoke_mesh_node("a").unwrap();
    assert!(matches!(
        reserve(&store, "revoked", "new"),
        Err(Error::ConflictError)
    ));
    assert!(store.remote_dispatch(&hub, "stale").unwrap().is_none());
    let used: i64 = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT runs_used FROM tickets WHERE id=?1",
                [&ticket.id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(used, 2);
}
