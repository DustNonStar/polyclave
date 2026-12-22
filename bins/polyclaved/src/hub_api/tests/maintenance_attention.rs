use super::*;

#[tokio::test]
async fn attention_lists_one_item_while_the_sweep_has_no_effect() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let mut listed = Vec::new();
    for (window, effect) in [0, 0, 0, 1].into_iter().enumerate() {
        crate::maintenance::run_if_due(
            &hub.store,
            || window as i64 * crate::maintenance::INTERVAL,
            || {
                Some(polyclave_store::maintenance::MaintenanceResult {
                    eligible: 72,
                    effect,
                    ..Default::default()
                })
            },
        );
        let response = app
            .clone()
            .oneshot(authed_get("/api/attention"))
            .await
            .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        listed.push(serde_json::from_slice::<Value>(&body).unwrap());
    }
    let item = json!([{
        "topic": "maintenance",
        "id": "build_cache_sweep",
        "title": "Build cache cleanup is freeing no space",
    }]);
    assert_eq!(listed, [json!([]), item.clone(), item, json!([])]);
    hub.close().await;
}
