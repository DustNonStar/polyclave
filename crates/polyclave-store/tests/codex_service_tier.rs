use polyclave_store::Store;

#[test]
fn codex_service_tier_is_optional_validated_and_persistent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.db");
    let store = Store::open(&path).unwrap();
    assert_eq!(store.codex_service_tier().unwrap(), None);
    assert!(store.set_codex_service_tier(Some("unknown")).is_err());
    assert_eq!(store.codex_service_tier().unwrap(), None);
    store.set_codex_service_tier(Some("priority")).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.codex_service_tier().unwrap().as_deref(),
        Some("priority")
    );
    store.set_codex_service_tier(None).unwrap();
    assert_eq!(store.codex_service_tier().unwrap(), None);
}
