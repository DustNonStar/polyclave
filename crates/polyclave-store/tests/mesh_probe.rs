use polyclave_proto::MeshNodeStatus;
use polyclave_store::{stage3::NewMeshNode, Error, Store};

fn node(id: &str, port: u16) -> NewMeshNode {
    NewMeshNode {
        id: id.into(),
        name: "Fixture".into(),
        endpoint: format!("http://127.0.0.1:{port}"),
        os_family: "windows".into(),
        allowed_repos: vec!["repo".into()],
        allowed_actions: vec!["ping".into()],
        status: MeshNodeStatus::Offline,
    }
}

#[test]
fn mesh_probe_uses_an_observation_version_not_just_matching_fields() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let original = store.upsert_mesh_node(node("a", 1)).unwrap();
    let stale = store.mesh_probe_targets().unwrap().pop().unwrap();
    store.upsert_mesh_node(node("a", 2)).unwrap();
    store.upsert_mesh_node(node("a", 1)).unwrap();
    // Reproduce identical timestamps without depending on timer precision.
    let ts = original.last_heartbeat_at.clone();
    store
        .write(move |db| {
            db.execute(
                "UPDATE mesh_nodes SET last_heartbeat_at=?1 WHERE id='a'",
                [ts],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(store.get_mesh_node("a").unwrap(), original);
    assert!(matches!(
        store.update_mesh_node_status(stale, true),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.get_mesh_node("a").unwrap(), original);

    let fresh = store.mesh_probe_targets().unwrap().pop().unwrap();
    store.upsert_mesh_node(node("b", 2)).unwrap();
    let updated = store.update_mesh_node_status(fresh, true).unwrap();
    assert_eq!(updated.status, MeshNodeStatus::Online);
    assert_eq!(
        store.get_mesh_node("b").unwrap().status,
        MeshNodeStatus::Offline
    );
}

#[test]
fn mesh_probe_discards_late_replies_after_the_evidence_window_moves() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let original = store.upsert_mesh_node(node("a", 1)).unwrap();
    let stale = store.mesh_probe_targets().unwrap().pop().unwrap();
    // Simulate a gap in the retained change stream on just this fixture.
    store
        .write(|db| {
            let seq = Store::append_change(
                db,
                polyclave_proto::ChangeTopic::MeshNode,
                "a",
                &serde_json::json!({}),
            )?;
            db.execute("DELETE FROM change_log WHERE seq=?1", [seq])?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.update_mesh_node_status(stale, true),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.get_mesh_node("a").unwrap(), original);
    let new = store.mesh_probe_targets().unwrap().pop().unwrap();
    assert_eq!(
        store.update_mesh_node_status(new, true).unwrap().status,
        MeshNodeStatus::Online
    );
}

#[test]
fn a_late_heartbeat_cannot_override_a_newer_observation_of_the_same_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let original = store.upsert_mesh_node(node("a", 1)).unwrap();
    let early = store.mesh_probe_targets().unwrap().pop().unwrap();
    let later = store.mesh_probe_targets().unwrap().pop().unwrap();
    // The later failure commits without changing any field, even the timestamp.
    assert_eq!(
        store.update_mesh_node_status(later, false).unwrap(),
        original
    );
    assert!(matches!(
        store.update_mesh_node_status(early, true),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.get_mesh_node("a").unwrap(), original);
    store.revoke_mesh_node("a").unwrap();
    assert!(store.mesh_probe_targets().unwrap().is_empty());
}
