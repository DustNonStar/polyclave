use polyclave_store::Store;
use serde_json::json;

#[test]
fn metadata_round_trip_and_idempotent_replay() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    store.write(|db| {
        db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','P','codex_cli','[]','now'); INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','repo','p','test','now');")?;
        Ok(())
    }).unwrap();
    let metadata = json!({"sender":"reviewer"});
    let first = store
        .hub_enqueue_with_metadata("hub", "one", "review", Some(metadata.clone()))
        .unwrap();
    let replay = store
        .hub_enqueue_with_metadata("hub", "one", "review", Some(metadata.clone()))
        .unwrap();
    assert_eq!(first.id, replay.id);
    let normal = store.hub_enqueue("hub", "two", "normal").unwrap();
    assert_eq!(normal.metadata, None);
    let messages = store.hub_messages("hub").unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].metadata, Some(metadata));
    assert_eq!(messages[1].metadata, None);
}
