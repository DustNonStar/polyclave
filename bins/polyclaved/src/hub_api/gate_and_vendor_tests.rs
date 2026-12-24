use super::tests::*;
use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use polyclave_core::mirror::MirrorManager;
use std::sync::atomic::AtomicUsize;
use tower::ServiceExt;

#[tokio::test]
async fn local_gate_merge_closes_settled_ticket() {
    let (dir, hub, _rx) = test_hub().await;
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            2,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    let (run_id, _, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let snapshot_run_id = run_id.clone();
    hub.store.write(move |db| {
        db.execute("UPDATE run_publish_origins SET urls_json = '[]', push_urls_json = '[]' WHERE run_id = ?1", [&snapshot_run_id])?;
        Ok(())
    }).unwrap();
    let (req, deps, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            kind: None,
            target_id: run_id,
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: None,
            job_branch: None,
            head_sha: None,
            pr_title: None,
            pr_body: None,
            is_high_risk: None,
            reviewers: None,
            review_mode: Some(ReviewMode::Off),
            work_list: None,
        })
        .ok()
        .unwrap();
    let gate = hub.start_pr_gate_async(deps, req).await.unwrap();
    hub.wait_pr_gate(&gate.id).await;
    hub.approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap();
    let status: String = hub
        .store
        .read(|db| {
            Ok(
                db.query_row("SELECT status FROM tickets WHERE id='t-gate'", [], |row| {
                    row.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(status, "done");
    hub.close().await;
}

#[tokio::test]
async fn local_gate_approval_moves_only_the_result_branch_and_is_idempotent() {
    let (dir, hub, _rx) = test_hub().await;
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            2,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    let (run_id, base_sha, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let snapshot_run_id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json = '[]', push_urls_json = '[]' WHERE run_id = ?1",
                [&snapshot_run_id],
            )?;
            Ok(())
        })
        .unwrap();
    let (req, deps, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            kind: None,
            target_id: run_id.clone(),
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: None,
            job_branch: None,
            head_sha: None,
            pr_title: None,
            pr_body: None,
            is_high_risk: None,
            reviewers: None,
            review_mode: Some(ReviewMode::Off),
            work_list: None,
        })
        .ok()
        .unwrap();
    assert_eq!(req.scm_policy, polyclave_proto::ScmPolicy::LocalOnly);
    let gate = hub.start_pr_gate_async(deps, req).await.unwrap();
    hub.wait_pr_gate(&gate.id).await;
    let gate = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        gate.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(gate.head_sha, head_sha);

    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let branch = format!("refs/heads/polyclave/{run_id}");
    std::fs::write(repo.join("scratch.txt"), "uncommitted").unwrap();
    let main_before = git_cmd(&repo, &["rev-parse", "main"]);
    let head_before = git_cmd(&repo, &["symbolic-ref", "HEAD"]);
    let status_before = git_cmd(&repo, &["status", "--porcelain"]);

    // A stale SHA is never approved.
    assert!(hub
        .approve_pr_gate(&gate.id, &base_sha, None)
        .await
        .is_err());

    // The user moved the branch to their own work: refused, nothing changes.
    git_cmd(&repo, &["commit", "--allow-empty", "-m", "user work"]);
    let user_work = git_cmd(&repo, &["rev-parse", "HEAD"]);
    git_cmd(&repo, &["reset", "--soft", &main_before]);
    git_cmd(&repo, &["update-ref", &branch, &user_work]);
    let err = hub
        .approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, Error::Http { status: 409, detail } if detail.contains("diverged")),
        "{err:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", &branch]), user_work);
    assert_eq!(
        hub.store.pr_gate(&gate.id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Back at the base: approval fast-forwards the branch to the head.
    git_cmd(&repo, &["update-ref", &branch, &base_sha]);
    let merged = hub
        .approve_pr_gate(&gate.id, &head_sha, Some("hub".into()))
        .await
        .unwrap();
    assert_eq!(merged.status, polyclave_proto::PrGateStatus::Merged);
    assert_eq!(git_cmd(&repo, &["rev-parse", &branch]), head_sha);
    let again = hub
        .approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap();
    assert_eq!(again.status, polyclave_proto::PrGateStatus::Merged);
    assert!(again.approved_at.is_some());
    assert_eq!(again.merged_sha, None);
    let detail = again.status_detail.as_deref().unwrap();
    assert!(detail.contains(&format!("polyclave/{run_id}")) && detail.contains(&head_sha));
    assert!(detail.contains("not integrated"));
    let notices = hub.store.hub_messages("hub").unwrap();
    assert!(notices
        .iter()
        .any(|m| m.text.contains("closed: local result branch published")));
    assert!(!notices
        .iter()
        .any(|m| m.text.contains("closed: gate merged")));

    assert_eq!(git_cmd(&repo, &["rev-parse", "main"]), main_before);
    assert_eq!(git_cmd(&repo, &["symbolic-ref", "HEAD"]), head_before);
    assert_eq!(git_cmd(&repo, &["status", "--porcelain"]), status_before);
    hub.close().await;
}

#[tokio::test]
async fn offer_recovery_never_back_fills_old_or_already_offered_runs() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    // A Run that settled long before this start: recovery leaves it alone,
    // even with auto_gate_on_done on.
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET updated_at='2020-01-01T00:00:00.000Z' WHERE id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            true,
        )
        .unwrap();
    hub.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (0, 0));

    // A recent Run that was already offered while auto-gate was off: turning
    // auto-gate on later does not start a gate for it on the next recovery.
    let id = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            false,
        )
        .unwrap();
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
            true,
        )
        .unwrap();
    hub.recover_pr_gate_offers().await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    hub.close().await;
}

#[tokio::test]
async fn apply_protection_reports_existing_protection_without_reviews() {
    let (_dir, hub, _rx) = test_hub().await;
    let state = Arc::new(MockScmState::default());
    *state.protection_without_reviews.lock().unwrap() = true;
    hub.set_scm(Arc::new(MockScmClient {
        state,
        polled: None,
    }));
    hub.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
            merger_login: Some("merger".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    let request = Request::builder()
        .method("POST")
        .uri("/api/settings/repo-scm/apply-protection")
        .header("host", "127.0.0.1:4310")
        .header("authorization", "Bearer test-only")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}).to_string(),
        ))
        .unwrap();
    let response = daemon_router(&hub).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["message"], "this branch already has protection without required reviews; add the review requirement in GitHub's branch settings");
    hub.close().await;
}

#[tokio::test]
async fn apply_protection_rejects_invalid_inputs_and_missing_client() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
            merger_login: Some("merger".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    let app = daemon_router(&hub);
    for (branch, confirm, status, message) in [
        (
            "main",
            json!("true"),
            StatusCode::BAD_REQUEST,
            "confirm must be true",
        ),
        (
            "main",
            json!(1),
            StatusCode::BAD_REQUEST,
            "confirm must be true",
        ),
        (
            "x/../../other/repo/branches/main",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "a//b",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "./x",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "-x",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "a b",
            json!(true),
            StatusCode::BAD_REQUEST,
            "base_branch must be a branch name",
        ),
        (
            "release/1.2",
            json!(true),
            StatusCode::CONFLICT,
            "GitHub account is not configured",
        ),
        (
            "feat/x_y-z",
            json!(true),
            StatusCode::CONFLICT,
            "GitHub account is not configured",
        ),
    ] {
        let request = Request::builder()
            .method("POST")
            .uri("/api/settings/repo-scm/apply-protection")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"repo_slug":"org/repo","base_branch":branch,"confirm":confirm}).to_string(),
            ))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status, "{branch}");
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], message);
    }
    hub.close().await;
}

#[tokio::test]
async fn apply_protection_route_requires_confirmation_and_mode() {
    let (_dir, hub, _rx) = test_hub().await;
    let state = Arc::new(MockScmState::default());
    hub.set_scm(Arc::new(MockScmClient {
        state: state.clone(),
        polled: None,
    }));
    let app = daemon_router(&hub);
    let send = |body: Value| {
        Request::builder()
            .method("POST")
            .uri("/api/settings/repo-scm/apply-protection")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    for (body, status, message) in [
        (
            json!({"repo_slug":"org/repo","base_branch":"main"}),
            StatusCode::BAD_REQUEST,
            "confirm must be true",
        ),
        (
            json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}),
            StatusCode::CONFLICT,
            "turn on protected-branch mode first",
        ),
        (
            json!({"repo_slug":"org/%repo","base_branch":"main","confirm":true}),
            StatusCode::BAD_REQUEST,
            "repo_slug must be owner/repo",
        ),
    ] {
        let response = app.clone().oneshot(send(body)).await.unwrap();
        assert_eq!(response.status(), status);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], message);
    }
    hub.store
        .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
            repo_slug: "Org/Repo".into(),
            protected_mode: Some(polyclave_proto::ProtectedMode::DesignatedMerger),
            merger_login: Some("merger".into()),
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        })
        .unwrap();
    for (plan, message) in [(true, "GitHub does not offer branch protection for this repository's plan; protected-branch mode still applies in Polyclave"), (false, "the GitHub account cannot change branch protection here")] {
        *state.protection_error.lock().unwrap() = Some(plan);
        let response = app.clone().oneshot(send(json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}))).await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let value: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(value["message"], message);
    }
    *state.protection_error.lock().unwrap() = None;
    let response = app
        .oneshot(send(
            json!({"repo_slug":"org/repo","base_branch":"main","confirm":true}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value, json!({"required_approving_review_count":1}));
    hub.close().await;
}

#[tokio::test]
async fn scm_accounts_reports_only_reviewer_presence() {
    let (_dir, hub, _rx) = test_hub().await;
    let response = daemon_router(&hub)
        .oneshot(authed_get("/api/settings/scm-accounts"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value, json!({"reviewer_account": false}));
    hub.close().await;
}

#[tokio::test]
async fn repo_scm_ci_policy_is_authenticated_and_does_not_reset_protection() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let request = |method: &str, body: Value, auth: bool| {
        let mut req = Request::builder()
            .method(method)
            .uri("/api/settings/repo-scm")
            .header("host", "127.0.0.1:4310")
            .header("content-type", "application/json");
        if auth {
            req = req.header("authorization", "Bearer test-only");
        }
        req.body(Body::from(body.to_string())).unwrap()
    };
    let policy =
        json!({"mode":"all","required":["linux"],"optional":["docs"],"no_remote_ci":false});
    let patch = json!({"repo_slug":"org/repo","ci_policy":policy});
    let res = app
        .clone()
        .oneshot(request("PUT", patch.clone(), false))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    for body in [
        json!({"repo_slug":"org/repo","protected_mode":"designated_merger","merger_login":"human","merge_mode":"by_risk"}),
        patch,
    ] {
        let res = app
            .clone()
            .oneshot(request("PUT", body, true))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    let res = app
        .oneshot(request("GET", Value::Null, true))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rows: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let row = &rows[0];
    assert_eq!(row["ci_policy"], policy);
    assert_eq!(row["protected_mode"], "designated_merger");
    assert_eq!(row["merger_login"], "human");
    assert_eq!(row["merge_mode"], "by_risk");
    hub.close().await;
}

#[tokio::test]
async fn repo_scm_merge_fields_preserve_and_validate() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let put = |body: Value| {
        Request::builder()
            .method("PUT")
            .uri("/api/settings/repo-scm")
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let response = app.clone().oneshot(put(json!({"repo_slug":"org/repo", "merge_mode":"by_risk", "extra_sensitive_paths":["private/"]}))).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(put(json!({"repo_slug":"org/repo"})))
        .await
        .unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["merge_mode"], "by_risk");
    assert_eq!(value["extra_sensitive_paths"], json!(["private/"]));
    for bad in [
        json!({"merge_mode":"unknown"}),
        json!({"extra_sensitive_paths":[""]}),
        json!({"extra_sensitive_paths":["/absolute"]}),
        json!({"extra_sensitive_paths":["C:/absolute"]}),
        json!({"extra_sensitive_paths":["../escape"]}),
        json!({"extra_sensitive_paths":["a\\b"]}),
        json!({"extra_sensitive_paths":["a\nb"]}),
    ] {
        let mut body = bad;
        body["repo_slug"] = json!("org/repo");
        let response = app.clone().oneshot(put(body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(value["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty()));
    }
    let response = app
        .oneshot(put(
            json!({"repo_slug":"org/repo", "merge_mode":null, "extra_sensitive_paths":[]}),
        ))
        .await
        .unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(value["merge_mode"].is_null());
    assert_eq!(value["extra_sensitive_paths"], json!([]));
    hub.close().await;
}

#[tokio::test]
async fn repo_scm_settings_validate_and_round_trip() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let path = "/api/settings/repo-scm";
    let request = |method: &str, path: &str, body: Value, _auth: bool| {
        Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let cases = [
        (
            json!({"repo_slug":"bad", "protected_mode":"designated_merger"}),
            StatusCode::BAD_REQUEST,
            "repo_slug must be owner/repo",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":"designated_merger", "merger_login":"a--b"}),
            StatusCode::BAD_REQUEST,
            "a designated merger needs a GitHub login",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":"designated_merger"}),
            StatusCode::BAD_REQUEST,
            "a designated merger needs a GitHub login",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":"second_account", "merger_login":"a"}),
            StatusCode::CONFLICT,
            "add a reviewer account before choosing a second account",
        ),
        (
            json!({"repo_slug":"org/repo", "protected_mode":null, "merger_login":"a"}),
            StatusCode::BAD_REQUEST,
            "merger_login is only for a designated merger",
        ),
    ];
    for (body, status, message) in cases {
        let response = app
            .clone()
            .oneshot(request("PUT", path, body, true))
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], message);
    }
    let response = app.clone().oneshot(request("PUT", path, json!({"repo_slug":"org/repo", "protected_mode":"designated_merger", "merger_login":"test-user"}), true)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app.clone().oneshot(authed_get(path)).await.unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value[0]["merger_login"], "test-user");
    let client = GitHubScmClient::new(GitHubConfig::new(
        SecretToken::new("bot"),
        Some(SecretToken::new("reviewer")),
    ))
    .unwrap();
    hub.set_scm(Arc::new(client));
    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            path,
            json!({"repo_slug":"org/repo", "protected_mode":"second_account", "merger_login":"a"}),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            path,
            json!({"repo_slug":"org/repo", "protected_mode":"second_account"}),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(request(
            "PUT",
            path,
            json!({"repo_slug":"org/repo", "protected_mode":null}),
            true,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app.oneshot(authed_get(path)).await.unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value, json!([]));
    hub.close().await;
}

#[tokio::test]
async fn designated_merger_is_never_a_global_policy_and_slugs_use_github_characters() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let put = |path: &str, body: Value| {
        Request::builder()
            .method("PUT")
            .uri(path)
            .header("host", "127.0.0.1:4310")
            .header("authorization", "Bearer test-only")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let cases = [
        (
            "/api/settings/review-policy",
            json!({"mode":"daily_heterogeneous","blind_seats":[],"scm_policy":"designated_merger"}),
            "a designated merger is set per repository",
        ),
        (
            "/api/settings/repo-scm",
            json!({"repo_slug":"org/re@po","protected_mode":"designated_merger","merger_login":"someone"}),
            "repo_slug must be owner/repo",
        ),
    ];
    for (path, body, message) in cases {
        let response = app.clone().oneshot(put(path, body)).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(text.contains(message), "{text}");
    }
    assert_ne!(
        hub.store.get_review_policy().unwrap().scm_policy,
        polyclave_proto::ScmPolicy::DesignatedMerger
    );
}

#[test]
fn local_slug_fallback_uses_repository_directory() {
    assert_eq!(local_repo_slug("/work/my repo"), "local/my_repo");
    assert_eq!(local_repo_slug("/"), "local/repository");
}

#[tokio::test]
async fn gate_tool_accepts_run_id_alone_and_schema_marks_defaults_optional() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy(
            ReviewMode::Off,
            vec![],
            3,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    hub.set_scm(Arc::new(MockScmClient {
        state: Arc::new(MockScmState::default()),
        polled: None,
    }));
    let tools = tool_list(true);
    let gate = tools.iter().find(|t| t["name"] == "run_pr_gate").unwrap();
    let required = gate["inputSchema"]["required"].as_array().unwrap();
    assert_eq!(required, &vec![json!("run_id")]);
    hub.store
        .hub_enqueue("hub", "gate-default-only", "gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    let run = hub.runs.get(&run_id).unwrap();
    let defaults = hub
        .pr_gate_defaults(&run, polyclave_proto::ScmPolicy::SingleAccount)
        .ok()
        .unwrap();
    assert_eq!(defaults.branch, format!("polyclave/{run_id}"));
    assert_eq!(defaults.pr_title, run.instructions.lines().next().unwrap());
    let (prepared, _, _) = hub
        .prepare_pr_gate_run(PrGateRunInputs {
            kind: None,
            target_id: run_id.clone(),
            resume_gate_id: None,
            ticket_id: None,
            repo_cwd: None,
            hub_session_id: Some("hub".into()),
            repo_slug: None,
            branch: None,
            job_branch: None,
            head_sha: None,
            pr_title: None,
            pr_body: None,
            is_high_risk: None,
            reviewers: None,
            review_mode: None,
            work_list: None,
        })
        .ok()
        .unwrap();
    assert_eq!(prepared.pr_title, run.instructions.lines().next().unwrap());
    let gate = hub
        .call_tool(&scope, "run_pr_gate", json!({"run_id":run_id}))
        .await
        .unwrap();
    assert_eq!(gate["branch"], defaults.branch);
    hub.close().await;
}

#[tokio::test]
async fn ticket_and_gate_http_refusals_explain_the_cause() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    let message = hub
        .store
        .hub_enqueue("hub", "ticket-reasons", "make a ticket")
        .unwrap()
        .id;
    let app = daemon_router(&hub);
    let mandate = json!({"goal":"fix", "allowed_paths":["hello.txt"], "forbidden_actions":[], "acceptance_criteria":[]});
    let request = |message_id, max_runs, title| json!({"message_id":message_id,"title":title,"mandate":mandate,"max_runs":max_runs});
    for (body, expected) in [
        (
            request(message, 21, "one"),
            "max_runs must be between 1 and 20",
        ),
        (request(-1, 1, "one"), "message not found in this session"),
    ] {
        let response = app
            .clone()
            .oneshot(authed_post("/api/sessions/hub/tickets", body))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let value: Value =
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert_eq!(value["message"], expected);
    }
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/sessions/hub/tickets",
            request(message, 1, "one"),
        ))
        .await
        .unwrap();
    assert!(response.status().is_success());
    let response = app
        .clone()
        .oneshot(authed_post(
            "/api/sessions/hub/tickets",
            request(message, 1, "different"),
        ))
        .await
        .unwrap();
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(value["message"], "this message already has a ticket");
    let response = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({"head_sha":"wrong"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let value: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        value["message"],
        "head_sha must equal the run's R1-verified result_sha"
    );
    hub.close().await;
}

#[tokio::test]
async fn completion_sink_offers_gate_once_per_settled_run() {
    let (_dir, hub, repo, server) = worker_hub().await;
    let calls = Arc::new(AtomicUsize::new(0));
    let completion_hub = hub.clone();
    let count = calls.clone();
    let runtime = tokio::runtime::Handle::current();
    hub.runner.set_completion_sink(Some(Arc::new(move |id| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let hub = completion_hub.clone();
        runtime.spawn(async move { hub.offer_pr_gate_for_done(&id).await });
    })));
    let message = hub
        .store
        .hub_enqueue("hub", "req-completion-sink", "deliver once")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Completion sink",
            json!({
                "goal": "deliver once",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            4,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-completion-sink".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: first delivery".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let run_id = run.id.clone();

    let mut stream = hub.stream.subscribe();
    let done = run_turn(&hub, &run_id, TurnMode::Start, "Fixture: first delivery").await;
    assert_eq!(done.status, polyclave_proto::RunStatus::Done, "{done:?}");

    // Wait for the offer itself: each hub event is a chance to re-check the
    // store, so an earlier, unrelated hub event cannot end the wait.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while gate_offer_counts(&hub, &run_id).0 == 0 {
            match stream.recv().await {
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(err) => panic!("hub stream closed before gate offer drained: {err}"),
            }
        }
    })
    .await
    .expect("completion sink offered gate");

    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    // A second settle/offer for the same Run sends no second offer.
    hub.offer_pr_gate_for_done(&run_id).await;
    assert_eq!(gate_offer_counts(&hub, &run_id), (1, 0));

    hub.close().await;
    server.abort();
}

#[tokio::test]
async fn messages_route_returns_created_at() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    hub.store.hub_enqueue("hub", "route-msg", "hello").unwrap();

    let response = app
        .oneshot(authed_get("/api/sessions/hub/messages"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let list = body.as_array().expect("messages array");
    assert_eq!(list.len(), 1);
    let created_at = list[0]["created_at"]
        .as_str()
        .expect("created_at string on message");
    assert!(!created_at.is_empty());
    assert!(
        created_at.ends_with('Z') && created_at.contains('T'),
        "{created_at}"
    );
    hub.close().await;
}

#[tokio::test]
async fn withdraw_route_refuses_a_started_message_and_accepts_a_queued_one() {
    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);

    // 1. Enqueue a queued message and withdraw it -> 200 with {"text": ...}.
    let queued = hub
        .store
        .hub_enqueue("hub", "wd-1", "take me back")
        .unwrap();
    let ok = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/sessions/hub/messages/{}/withdraw", queued.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let ok_body: Value =
        serde_json::from_slice(&ok.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(ok_body["text"], "take me back");

    // 2. Enqueue a message and claim it into a turn -> withdraw returns 409 conflict.
    let started = hub.store.hub_enqueue("hub", "wd-2", "in flight").unwrap();
    let _claim = hub.store.hub_claim("hub", "host", "boot").unwrap().unwrap();
    let conflict = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/sessions/hub/messages/{}/withdraw", started.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(conflict.status(), StatusCode::CONFLICT);
    let conflict_body: Value =
        serde_json::from_slice(&conflict.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(conflict_body["code"], "conflict");

    // 3. Queued host observation -> 409 conflict and stays in GET /api/sessions/{id}/messages.
    let host_msg = hub
        .store
        .hub_enqueue_external("hub", "wd-host", "Run r1 is done and verified")
        .unwrap();
    let host_conflict = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/sessions/hub/messages/{}/withdraw", host_msg.id),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(host_conflict.status(), StatusCode::CONFLICT);
    let host_conflict_body: Value = serde_json::from_slice(
        &host_conflict
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes(),
    )
    .unwrap();
    assert_eq!(host_conflict_body["code"], "conflict");
    assert_eq!(
        host_conflict_body["message"],
        "only your own queued messages can be withdrawn"
    );

    let list_res = app
        .clone()
        .oneshot(authed_get("/api/sessions/hub/messages"))
        .await
        .unwrap();
    assert_eq!(list_res.status(), StatusCode::OK);
    let list_body: Vec<Value> =
        serde_json::from_slice(&list_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        list_body.iter().any(|m| m["id"] == host_msg.id),
        "queued host message must remain in GET /api/sessions/hub/messages"
    );

    // 4. Unknown id -> 404.
    let missing = app
        .oneshot(authed_post(
            "/api/sessions/hub/messages/999999/withdraw",
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    hub.close().await;
}

#[tokio::test]
async fn lead_mcp_request_updates_turn_last_mcp_activity() {
    let (_dir, hub, _rx) = test_hub().await;
    hub.store
        .hub_enqueue("hub", "lead-mcp-activity", "check liveness")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    assert!(hub.store.last_hub_mcp_activity(claim.id).is_none());

    let app = Router::new()
        .route("/mcp", axum::routing::post(super::http::mcp))
        .with_state(hub.clone());

    let unknown = Request::post("/mcp")
        .header("authorization", "Bearer unknown-turn-token")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":1,"method":"ping"}).to_string(),
        ))
        .unwrap();
    let unknown_res = app.clone().oneshot(unknown).await.unwrap();
    assert_eq!(unknown_res.status(), StatusCode::UNAUTHORIZED);
    assert!(hub.store.last_hub_mcp_activity(claim.id).is_none());

    let first_req = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":1,"method":"ping"}).to_string(),
        ))
        .unwrap();
    let first_res = app.clone().oneshot(first_req).await.unwrap();
    assert_eq!(first_res.status(), StatusCode::OK);
    let first_ts = hub.store.last_hub_mcp_activity(claim.id).unwrap();

    let second_req = Request::post("/mcp")
        .header(
            "authorization",
            format!("Bearer {}", claim.turn_credential()),
        )
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}).to_string(),
        ))
        .unwrap();
    let second_res = app.oneshot(second_req).await.unwrap();
    assert_eq!(second_res.status(), StatusCode::OK);
    let second_ts = hub.store.last_hub_mcp_activity(claim.id).unwrap();
    assert!(
        second_ts > first_ts,
        "second MCP request must move last_hub_mcp_activity forward"
    );

    hub.close().await;
}

/// Real-path acceptance (Job A Task A2):
/// 1. A non-dsh fake Hub CLI dispatches a review-only Run via `dispatch_task`.
/// 2. The supervised Worker (`polyclave-fake-agent`) makes no commit and calls
///    `submit_result` without a SHA, submitting a report ending in
///    `VERDICT: APPROVE WITH NITS`.
/// 3. The Hub reads that Run via the new read-only `get_run` tool through `/mcp`
///    and observes `status == "done"`, the report text, and verdict
///    `APPROVE WITH NITS`.
#[cfg(unix)]
#[tokio::test]
async fn review_only_run_dispatches_submits_report_and_hub_reads_via_get_run() {
    use polyclave_hub::cli_provider::{CliHubProvider, SupervisedCli};
    use std::future::IntoFuture;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::AtomicBool;

    let (dir, hub, repo_str, worker_server) = worker_hub().await;
    hub.set_test_provider(Arc::new(StaticHubProvider));
    for name in ["scratch", "home", "tmp"] {
        std::fs::create_dir_all(dir.path().join(name)).unwrap();
    }
    hub.store
        .write(|db| {
            db.execute(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('api','API','openai_compat','[]','now')",
                [],
            )?;
            db.execute(
                "UPDATE sessions SET profile_id='api', provider_model='default' WHERE id='hub'",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    let msg = hub
        .store
        .hub_enqueue("hub", "review-dispatch-1", "dispatch review only")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "Review-only run",
            json!({
                "goal": "review README.md without editing files",
                "allowed_paths": ["README.md"],
                "forbidden_actions": ["no edits"],
                "acceptance_criteria": ["report submitted"]
            }),
            4,
        )
        .unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp_url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let mcp_server = tokio::spawn(
        axum::serve(
            listener,
            Router::new()
                .route("/mcp", axum::routing::post(super::http::mcp))
                .with_state(hub.clone()),
        )
        .into_future(),
    );

    let cli = dir.path().join("fake-claude-review-hub");
    std::fs::write(
        &cli,
        format!(
            r##"#!/usr/bin/env python3
import json, sys, urllib.request
args = sys.argv[1:]
config = json.load(open(args[args.index('--mcp-config') + 1]))['mcpServers']['host']
allowed = args[args.index('--allowedTools') + 1].split(',')
assert 'mcp__host__dispatch_task' in allowed, allowed
assert 'mcp__host__get_run' in allowed, allowed
prompt = sys.stdin.read()

def call_tool(name, arguments):
    data = json.dumps({{'jsonrpc':'2.0','id':1,'method':'tools/call','params':{{'name':name,'arguments':arguments}}}}).encode()
    req = urllib.request.Request(config['url'], data=data, headers={{**config['headers'], 'Content-Type':'application/json'}})
    res = json.load(urllib.request.urlopen(req))['result']
    assert res['isError'] is False, res
    return json.loads(res['content'][0]['text'])

if 'PHASE:GET_RUN:' in prompt:
    run_id = prompt.split('PHASE:GET_RUN:', 1)[1].strip().splitlines()[0].strip()
    out = call_tool('get_run', {{'run_id': run_id}})
elif 'PHASE:DISPATCH_JSON:' in prompt:
    spec = json.loads(prompt.split('PHASE:DISPATCH_JSON:', 1)[1].strip().splitlines()[0])
    out = call_tool('dispatch_task', {{
        'ticket_id': {ticket_id},
        'hub_session_id': 'hub',
        'request_id': spec['request_id'],
        'vendor': 'codex',
        'repo_cwd': {repo_cwd},
        'base_branch': 'main',
        'review_only': True,
        'instructions': f"Review only, do not change files\nFixture: review only report\nFixture report: {{spec['report']}}"
    }})
else:
    out = call_tool('dispatch_task', {{
        'ticket_id': {ticket_id},
        'hub_session_id': 'hub',
        'request_id': 'rev-only-accept-1',
        'vendor': 'codex',
        'repo_cwd': {repo_cwd},
        'base_branch': 'main',
        'review_only': True,
        'instructions': 'Review only, do not change files\nFixture: review only report\nFixture report: Callers verified at call sites; minor doc nit.\\nVERDICT: APPROVE WITH NITS'
    }})

print(json.dumps({{'type':'system','subtype':'init','session_id':'fixture-hub'}}), flush=True)
print(json.dumps({{'type':'assistant','message':{{'content':[{{'type':'text','text':json.dumps(out)}}]}}}}), flush=True)
print(json.dumps({{'type':'result','is_error':False}}), flush=True)
"##,
            ticket_id = serde_json::to_string(&ticket.id).unwrap(),
            repo_cwd = serde_json::to_string(&repo_str).unwrap(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();

    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "polyclaved",
            "--bin",
            "polyclaved",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let supervisor = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|v| {
            (v["reason"] == "compiler-artifact" && v["target"]["name"] == "polyclaved")
                .then(|| v["executable"].as_str().map(PathBuf::from))
                .flatten()
        })
        .unwrap();

    let make_provider = || {
        CliHubProvider::new(
            hub.store.clone(),
            Arc::new(SupervisedCli {
                store: hub.store.clone(),
                vendor: Vendor::Claude,
                supervisor: supervisor.clone(),
                executable: cli.clone(),
                home: dir.path().join("home"),
                scratch: dir.path().join("scratch"),
                tmp: dir.path().join("tmp"),
                mcp_url: mcp_url.clone(),
                manager: false,
                stop: Arc::new(AtomicBool::new(false)),
            }),
        )
    };

    // Turn 1: Hub dispatches the review-only Run via `dispatch_task`.
    let claim1 = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let provider1 = make_provider();
    let (tx1, _) = broadcast::channel(16);
    let reply1 = tokio::task::spawn_blocking(move || provider1.reply(claim1, "system", &[], tx1))
        .await
        .unwrap()
        .unwrap();
    let dispatched: Value = serde_json::from_str(&reply1.text).unwrap();
    let run_id = dispatched["id"].as_str().unwrap().to_owned();

    // Wait for the Worker Run to settle off the single-threaded Tokio executor
    // so `worker_server` can accept and handle `submit_result`, claim the
    // worker_receipt idempotently so `track()` cannot kick later, and drain
    // any already-started Hub drain.
    let runner = hub.runner.clone();
    assert!(tokio::task::spawn_blocking(move || {
        runner.wait_idle(std::time::Duration::from_secs(60))
    })
    .await
    .unwrap());
    let claimed_here = hub.triage.worker_receipt(&run_id).unwrap().is_some();
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            let drained = hub.lifecycle.drained.notified();
            tokio::pin!(drained);
            drained.as_mut().enable();
            let active = hub.lifecycle.sessions.lock().unwrap().contains_key("hub");
            let track_pending = !claimed_here && !hub.store.hub_idle_sessions().unwrap().is_empty();
            if !active && !track_pending {
                break;
            }
            if active {
                drained.await;
            } else {
                tokio::task::yield_now().await;
            }
        }
    })
    .await
    .unwrap();

    // Turn 2: Hub inspects the Run through the new `get_run` tool over `/mcp`.
    hub.store
        .hub_enqueue("hub", "review-get-1", &format!("PHASE:GET_RUN:{run_id}"))
        .unwrap();
    let claim2 = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let provider2 = make_provider();
    let (tx2, _) = broadcast::channel(16);
    let reply2 = tokio::task::spawn_blocking(move || provider2.reply(claim2, "system", &[], tx2))
        .await
        .unwrap()
        .unwrap();

    let run_view: Value = serde_json::from_str(&reply2.text).unwrap();
    assert_eq!(run_view["run_id"], run_id);
    assert_eq!(run_view["ticket_id"], ticket.id);
    assert_eq!(run_view["status"], "done", "{run_view}");
    assert_eq!(run_view["review_only"], true);
    assert_eq!(run_view["current_attempt"], 1);
    assert_eq!(run_view["attempt_status"], "completed");
    assert_eq!(run_view["end_reason"], "exit");
    assert!(run_view["result_sha"].is_null());
    assert!(run_view["observed_sha"].is_null());
    assert_eq!(run_view["report_truncated"], false);
    assert_eq!(
        run_view["report"],
        "Callers verified at call sites; minor doc nit.\nVERDICT: APPROVE WITH NITS"
    );
    assert_eq!(run_view["verdict"], "APPROVE WITH NITS");
    assert_eq!(
        run_view["missing_sections"],
        json!(["## Callers", "## Safety constraints", "## Frequency claims"])
    );
    assert_eq!(run_view["valid_review"], false);

    // Confirm no commit or result branch was created in the repo.
    let has_branch = std::process::Command::new("git")
        .current_dir(&repo_str)
        .args(["rev-parse", "--verify", &format!("polyclave/{run_id}")])
        .output()
        .unwrap()
        .status
        .success();
    assert!(
        !has_branch,
        "review-only run must not create a commit branch"
    );

    // Task A3 real-path acceptance:
    // - A review-only Run missing `## Callers` is accepted (`status == "done"`),
    //   and `get_run` flags `missing_sections: ["## Callers"]` and `valid_review: false`.
    // - A complete review-only Run with all three headings and `VERDICT:` returns
    //   `missing_sections: []` and `valid_review: true`.
    let dispatch_and_read = |req_id: &str, report_escaped: &str| {
        let hub = hub.clone();
        let req_id = req_id.to_owned();
        let report_escaped = report_escaped.to_owned();
        async move {
            let dispatch_prompt = format!(
                "PHASE:DISPATCH_JSON:{}",
                json!({"request_id": req_id, "report": report_escaped})
            );
            hub.store
                .hub_enqueue("hub", &format!("{req_id}-dispatch"), &dispatch_prompt)
                .unwrap();
            let claim_d = hub
                .store
                .hub_claim("hub", "fixture-host", &hub.boot)
                .unwrap()
                .unwrap();
            let prov_d = make_provider();
            let (tx_d, _) = broadcast::channel(16);
            let reply_d =
                tokio::task::spawn_blocking(move || prov_d.reply(claim_d, "system", &[], tx_d))
                    .await
                    .unwrap()
                    .unwrap();
            let dispatched: Value = serde_json::from_str(&reply_d.text).unwrap();
            let rid = dispatched["id"].as_str().unwrap().to_owned();

            let runner = hub.runner.clone();
            assert!(tokio::task::spawn_blocking(move || {
                runner.wait_idle(std::time::Duration::from_secs(60))
            })
            .await
            .unwrap());
            let claimed_here = hub.triage.worker_receipt(&rid).unwrap().is_some();
            tokio::time::timeout(std::time::Duration::from_secs(20), async {
                loop {
                    let drained = hub.lifecycle.drained.notified();
                    tokio::pin!(drained);
                    drained.as_mut().enable();
                    let active = hub.lifecycle.sessions.lock().unwrap().contains_key("hub");
                    let track_pending =
                        !claimed_here && !hub.store.hub_idle_sessions().unwrap().is_empty();
                    if !active && !track_pending {
                        break;
                    }
                    if active {
                        drained.await;
                    } else {
                        tokio::task::yield_now().await;
                    }
                }
            })
            .await
            .unwrap();

            hub.store
                .hub_enqueue(
                    "hub",
                    &format!("{req_id}-get"),
                    &format!("PHASE:GET_RUN:{rid}"),
                )
                .unwrap();
            let claim_g = hub
                .store
                .hub_claim("hub", "fixture-host", &hub.boot)
                .unwrap()
                .unwrap();
            let prov_g = make_provider();
            let (tx_g, _) = broadcast::channel(16);
            let reply_g =
                tokio::task::spawn_blocking(move || prov_g.reply(claim_g, "system", &[], tx_g))
                    .await
                    .unwrap()
                    .unwrap();
            serde_json::from_str::<Value>(&reply_g.text).unwrap()
        }
    };

    let missing_callers_view = dispatch_and_read(
        "rev-only-accept-2",
        "## Safety constraints\\nMatches mandate.\\n\\n## Frequency claims\\n2nd, 10th, 100th ok.\\n\\nVERDICT: APPROVE",
    )
    .await;
    assert_eq!(
        missing_callers_view["status"], "done",
        "{missing_callers_view}"
    );
    assert_eq!(missing_callers_view["verdict"], "APPROVE");
    assert_eq!(
        missing_callers_view["missing_sections"],
        json!(["## Callers"])
    );
    assert_eq!(missing_callers_view["valid_review"], false);

    let complete_view = dispatch_and_read(
        "rev-only-accept-3",
        "## Callers\\nmain -> run (src/lib.rs:10, once).\\n\\n## Safety constraints\\nMatches mandate.\\n\\n## Frequency claims\\n2nd, 10th, 100th ok.\\n\\nVERDICT: APPROVE WITH NITS",
    )
    .await;
    assert_eq!(complete_view["status"], "done", "{complete_view}");
    assert_eq!(complete_view["verdict"], "APPROVE WITH NITS");
    assert_eq!(complete_view["missing_sections"], json!([]));
    assert_eq!(complete_view["valid_review"], true);

    mcp_server.abort();
    worker_server.abort();
    hub.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn gate_with_host_reviewer_enforces_sections_and_passes_work_list() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, hub, repo, server) = worker_hub().await;
    let message = hub
        .store
        .hub_enqueue("hub", "req-gate-sections", "deliver change")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Gate sections",
            json!({
                "goal": "deliver change",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": [],
                "acceptance_criteria": []
            }),
            4,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-gate-sections".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: first delivery".into(),
            base_branch: "main".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let run_id = run.id.clone();
    let first_delivery = run_turn(&hub, &run_id, TurnMode::Start, "Fixture: first delivery").await;
    assert_eq!(
        first_delivery.status,
        polyclave_proto::RunStatus::Done,
        "{first_delivery:?}"
    );
    let first_head_sha = first_delivery
        .result_sha
        .clone()
        .expect("initial delivery is R1-verified");

    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
            false,
        )
        .unwrap();

    let captured_prompt_1 = dir.path().join("gate-prompt-1.txt");
    let captured_prompt_2 = dir.path().join("gate-prompt-2.txt");
    let mode_file = dir.path().join("gate-review-mode.txt");
    std::fs::write(&mode_file, "incomplete").unwrap();
    let incomplete_comments =
        "Mentioned ## Callers inline only.\n\n## Safety constraints\nok\n\n## Frequency claims\n2nd, 10th, 100th ok\n\nVERDICT: APPROVE";
    let complete_comments =
        "## Callers\nfoo (src/lib.rs:1, once)\n\n## Safety constraints\nok\n\n## Frequency claims\n2nd, 10th, 100th ok\n\nVERDICT: APPROVE";
    let fake_dsh = dir.path().join("fake-dsh-gate");
    let script = format!(
        r###"#!/usr/bin/env python3
import json, pathlib, sys
prompt = sys.stdin.read()
files = []
for line in prompt.splitlines():
    if line.startswith("Files: "):
        files = [f.strip() for f in line[len("Files: "):].split(",") if f.strip()]
        break
mode_path = pathlib.Path({mode_file:?})
mode = mode_path.read_text().strip()
if mode == "incomplete":
    pathlib.Path({captured_1:?}).write_text(prompt)
    mode_path.write_text("complete")
    comments = {incomplete:?}
else:
    pathlib.Path({captured_2:?}).write_text(prompt)
    comments = {complete:?}
reply = json.dumps({{"verdict": "approve", "comments": comments, "files": files}})
print(json.dumps({{"type": "final", "sessionId": "dsh-gate", "reason": {{"kind": "completed"}}, "text": reply}}))
"###,
        captured_1 = captured_prompt_1,
        captured_2 = captured_prompt_2,
        mode_file = mode_file,
        incomplete = incomplete_comments,
        complete = complete_comments,
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();

    let executor = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Dsh, fake_dsh)],
    };
    hub.set_reviewer(Arc::new(executor));
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Dsh,
        model: "default".into(),
    }]);

    let work_list_text = "Task A3 work list: check callers and worker-sandbox constraints";
    let app = daemon_router(&hub);
    let res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({
                "work_list": work_list_text
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let g: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = g["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.revise_rounds, 1);
    assert_ne!(settled.head_sha, first_head_sha);
    assert_eq!(attempts_of(&hub, &run_id).len(), 2);
    assert_eq!(settled.reviews.len(), 2);
    assert_eq!(settled.reviews[0].verdict, ReviewVerdict::Revise);
    assert_eq!(
        settled.reviews[0].comments,
        format!(
            "Review approval rejected by host: missing required section(s): ## Callers.\n\n{incomplete_comments}"
        )
    );
    assert_eq!(settled.reviews[1].verdict, ReviewVerdict::Approve);
    assert_eq!(settled.reviews[1].comments, complete_comments);

    let seen_prompt_1 = std::fs::read_to_string(&captured_prompt_1).unwrap();
    for needle in [
        "## Callers",
        "## Safety constraints",
        "## Frequency claims",
        work_list_text,
        "\"allowed_paths\":[\"result-*.txt\"]",
        "result-1.txt",
    ] {
        assert!(
            seen_prompt_1.contains(needle),
            "round 1 prompt missing {needle}"
        );
    }
    let seen_prompt_2 = std::fs::read_to_string(&captured_prompt_2).unwrap();
    assert!(
        seen_prompt_2.contains(work_list_text),
        "round 2 prompt missing work_list"
    );
    assert!(
        seen_prompt_2.contains("result-2.txt"),
        "round 2 prompt missing revised file result-2.txt"
    );

    server.abort();
    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_http_tool_defaults_and_single_active_enforcement() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "core.autocrlf", "false"]);
    git_cmd(&repo, &["config", "core.eol", "lf"]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "main base"]);
    let base_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let mirrors = MirrorManager::new(dir.path()).unwrap();
    let run1_id = "ra0000001".to_owned();
    let run_git_1 = mirrors.admit(&repo, &run1_id, "main").unwrap();
    let work = dir.path().join("work-jb");
    git_cmd(
        dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work.to_str().unwrap(),
        ],
    );
    git_cmd(&work, &["config", "core.autocrlf", "false"]);
    git_cmd(&work, &["config", "core.eol", "lf"]);
    git_cmd(&work, &["config", "user.name", "Worker"]);
    git_cmd(&work, &["config", "user.email", "worker@example.invalid"]);
    std::fs::write(work.join("src/one.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "task 1",
            "--trailer",
            &format!("Run-Id: {run1_id}"),
        ],
    );
    let c1_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git_1.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run1_id}/a1"),
        ],
    );
    git_cmd(&repo, &["branch", "lead/gate-local", &base_sha]);
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git_1.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run1_id}/a1:refs/heads/lead/gate-local"),
        ],
    );

    let run2_id = "ra0000002".to_owned();
    let run_git_2 = mirrors.admit(&repo, &run2_id, "lead/gate-local").unwrap();
    git_cmd(&work, &["checkout", "-B", "task2", &c1_sha]);
    std::fs::write(work.join("src/two.rs"), "pub fn two() -> i32 { 2 }\n").unwrap();
    git_cmd(&work, &["add", "."]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "task 2",
            "--trailer",
            &format!("Run-Id: {run2_id}"),
        ],
    );
    let c2_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git_2.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run2_id}/a1"),
        ],
    );
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git_2.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run2_id}/a1:refs/heads/lead/gate-local"),
        ],
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git_2.mirror.to_str().unwrap().to_owned();
    let r1 = run1_id.clone();
    let r2 = run2_id.clone();
    let b_sha = base_sha.clone();
    let c1 = c1_sha.clone();
    let c2 = c2_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-jb','Worker','worker','codex',?1,'api','gpt-5','now'),
                       ('w-jb2','Worker2','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-jb','hub',?1,'Job B1','{\"goal\":\"deliver job b1\",\"allowed_paths\":[\"src/**\"],\"acceptance_criteria\":[\"both tasks\"]}', 'explicit_user',6,2,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-jb','hub','w-jb','req-jb1',?3,'codex','gpt-5','task 1',?4,'main',?5,?6,?6,'done',71,'agent','now','now'),
                       (?2,'t-jb','hub','w-jb2','req-jb2',?3,'codex','gpt-5','task 2',?4,'lead/gate-local',?6,?7,?7,'done',72,'agent','now','now')",
                params![r1, r2, repo_str, mirror_str, b_sha, c1, c2],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(71,?1,1,?3,?5,'completed','now','now'),
                       (72,?2,1,?4,?5,'completed','now','now')",
                params![r1, r2, format!("agent/{r1}/a1"), format!("agent/{r2}/a1"), repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(71,'w-jb',?1,71,'start','completed','authorized','host','boot','tok-71','now','now'),
                       (72,'w-jb2',?2,72,'start','completed','authorized','host','boot','tok-72','now','now')",
                params![r1, r2],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,71,71,1,?3,'now'),
                       (?2,72,72,1,?4,'now')",
                params![
                    r1,
                    r2,
                    format!("{{\"sha\":\"{c1}\",\"tests\":null}}"),
                    format!("{{\"sha\":\"{c2}\",\"tests\":null}}"),
                ],
            )?;
            Ok(())
        })
        .unwrap();

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    struct CaptureReviewer(Mutex<Vec<polyclave_hub::pr_gate::ReviewWorktreeRequest>>);
    impl polyclave_hub::pr_gate::ReviewerExecutor for CaptureReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), polyclave_hub::Error> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            req: polyclave_hub::pr_gate::ReviewWorktreeRequest,
        ) -> polyclave_hub::scm::BoxFuture<
            'a,
            Result<polyclave_hub::pr_gate::ReviewOutcome, polyclave_hub::Error>,
        > {
            self.0.lock().unwrap().push(req);
            Box::pin(async {
                Ok(polyclave_hub::pr_gate::ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: "## Callers\nNo callers.\n\n## Safety constraints\nSafe.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                })
            })
        }
    }
    let reviewer = Arc::new(CaptureReviewer(Mutex::new(Vec::new())));
    hub.set_reviewer(reviewer.clone());
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let defaults_res = app
        .clone()
        .oneshot(authed_get(&format!("/api/runs/{run2_id}/pr-gate-defaults")))
        .await
        .unwrap();
    assert_eq!(defaults_res.status(), StatusCode::OK);
    let defaults_body: Value =
        serde_json::from_slice(&defaults_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(defaults_body["branch"], "lead/gate-local");

    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    assert_eq!(gate_json["kind"], "job_branch");
    assert_eq!(gate_json["job_branch"], "lead/gate-local");
    hub.wait_pr_gate(&gate_id).await;

    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(settled.base_sha, base_sha);
    assert_eq!(settled.head_sha, c2_sha);
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    {
        let seen = reviewer.0.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert!(seen[0].chunk_text.contains("pub fn one()"));
        assert!(seen[0].chunk_text.contains("pub fn two()"));
        assert!(seen[0]
            .work_list
            .as_deref()
            .is_some_and(|w| w.contains("deliver job b1")
                && w.contains("task 1")
                && w.contains("task 2")));
    }

    // Second active gate for the same job branch via HTTP (from run1) or Hub tool is rejected.
    let dup_http = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run1_id}/run"),
            json!({ "job_branch": "lead/gate-local" }),
        ))
        .await
        .unwrap();
    assert_eq!(dup_http.status(), StatusCode::CONFLICT);

    // The settled gate woke the Hub; let that turn end before claiming one here.
    hub_driver_idle(&hub).await;
    hub.store
        .hub_enqueue("hub", "req-dup-jb-tool", "gate")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);
    assert!(hub
        .call_tool(
            &scope,
            "run_pr_gate",
            json!({"run_id": run1_id, "branch": "lead/gate-local"})
        )
        .await
        .is_err());

    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_auto_offer_populates_work_list_and_revises_via_worker_run() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, hub, repo, server) = worker_hub().await;
    let repo_path = polyclave_os::canonical_real_path(FsPath::new(&repo)).unwrap();
    std::fs::write(repo_path.join("result-0.txt"), "prior\n").unwrap();
    git_cmd(&repo_path, &["add", "result-0.txt"]);
    git_cmd(&repo_path, &["commit", "-m", "seed result-0"]);
    let base_sha = git_cmd(&repo_path, &["rev-parse", "main"]);
    git_cmd(&repo_path, &["branch", "lead/auto-job", &base_sha]);
    hub.store
        .set_job_branch_host_checks_enabled(repo_path.to_str().unwrap(), true)
        .unwrap();

    let message = hub
        .store
        .hub_enqueue("hub", "req-jb-auto", "deliver auto job")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            message.id,
            "Auto job branch",
            json!({
                "goal": "deliver auto job branch",
                "allowed_paths": ["result-*.txt"],
                "forbidden_actions": ["no push"],
                "acceptance_criteria": ["passes check"]
            }),
            6,
        )
        .unwrap();
    let (run, _) = hub
        .runs
        .accept_local_worker(polyclave_core::runs::RunRequest {
            hub_session_id: "hub".into(),
            request_id: "req-jb-auto".into(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            repo_cwd: std::path::PathBuf::from(&repo),
            instructions: "Fixture: job delivery".into(),
            base_branch: "lead/auto-job".into(),
            ticket_id: Some(ticket.id.clone()),
            review_only: false,
        })
        .unwrap();
    let delivered = run_turn(&hub, &run.id, TurnMode::Start, "Fixture: job delivery").await;
    assert_eq!(delivered.status, polyclave_proto::RunStatus::Done);
    let r1_sha = delivered.result_sha.clone().unwrap();
    let mirror = hub
        .store
        .read({
            let rid = run.id.clone();
            move |db| {
                db.query_row("SELECT mirror_remote FROM runs WHERE id=?1", [&rid], |r| {
                    r.get::<_, String>(0)
                })
                .map_err(Into::into)
            }
        })
        .unwrap();
    polyclave_core::mirror::MirrorManager::fast_forward_job_branch_in_repo(
        &repo_path,
        FsPath::new(&mirror),
        "lead/auto-job",
        &git_cmd(&repo_path, &["rev-parse", "refs/heads/lead/auto-job"]),
        &r1_sha,
    )
    .unwrap();

    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
            true,
        )
        .unwrap();

    let captured_prompt = dir.path().join("auto-job-prompt.txt");
    let count_file = dir.path().join("auto-job-count.txt");
    std::fs::write(&count_file, "0").unwrap();
    let fake_dsh = dir.path().join("fake-dsh-auto-job");
    let approve_comments =
        "## Callers\nNone.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE";
    let revise_comments =
        "## Callers\nNone.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nOnce.\n\nVERDICT: REQUEST CHANGES";
    let script = format!(
        r###"#!/usr/bin/env python3
import json, pathlib, sys
prompt = sys.stdin.read()
files = []
for line in prompt.splitlines():
    if line.startswith("Files: "):
        files = [f.strip() for f in line[len("Files: "):].split(",") if f.strip()]
pathlib.Path(r"{captured}").write_text(prompt)
cnt_p = pathlib.Path(r"{cnt}")
n = int(cnt_p.read_text().strip()) + 1
cnt_p.write_text(str(n))
verdict = "revise" if n == 1 else "approve"
comments = {revise} if n == 1 else {approve}
reply = json.dumps({{"verdict": verdict, "comments": comments, "files": files}})
print(json.dumps({{"type": "final", "sessionId": "s-auto", "reason": {{"kind": "completed"}}, "text": reply}}))
"###,
        captured = captured_prompt.display(),
        cnt = count_file.display(),
        revise = serde_json::to_string(revise_comments).unwrap(),
        approve = serde_json::to_string(approve_comments).unwrap(),
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();

    hub.set_reviewer(Arc::new(HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Dsh, fake_dsh)],
    }));
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Dsh,
        model: "default".into(),
    }]);
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec!["-c".into(), "test -f result-0.txt && test -f result-1.txt && test -f result-2.txt && echo ok".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    hub.offer_pr_gate_for_done_locked(&run.id).await;
    let gate = hub
        .store
        .active_job_branch_gate(&ticket.id, "lead/auto-job")
        .unwrap()
        .expect("auto-offered job branch gate");
    hub.wait_pr_gate(&gate.id).await;

    let settled = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.revise_rounds, 1);
    assert_eq!(settled.base_sha, base_sha);
    assert_ne!(settled.head_sha, r1_sha);
    assert_eq!(
        git_cmd(&repo_path, &["rev-parse", "refs/heads/lead/auto-job"]),
        settled.head_sha
    );
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    let prompt_seen = std::fs::read_to_string(&captured_prompt).unwrap();
    assert!(prompt_seen.contains("deliver auto job branch"));
    assert!(prompt_seen.contains("Fixture: job delivery"));

    server.abort();
    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn local_only_job_branch_gate_merges_main_end_to_end_and_refuses_unsafe_states() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-local-b2");
    // Confirm the scratch project has no remote at all.
    assert!(git_cmd(&repo, &["remote"]).is_empty());

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "test -f src/one.rs && test -f src/two.rs && echo b2-checks-ok".into(),
                ],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    // Reviewer stays required for job-branch gates: ReviewMode::Off must be refused.
    let off_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-b2", "review_mode": "off" }),
        ))
        .await
        .unwrap();
    assert_eq!(off_res.status(), StatusCode::BAD_REQUEST);
    let off_body: Value =
        serde_json::from_slice(&off_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        off_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("reviewer")),
        "{off_body:?}"
    );

    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-b2" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let awaiting = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        awaiting.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // 1. Dirty checked-out `main` is refused, leaves gate at awaiting_human_approval, and preserves file contents.
    assert_eq!(git_cmd(&repo, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    std::fs::write(repo.join("src/base.rs"), "pub fn dirty_user_edit() {}\n").unwrap();
    std::fs::write(repo.join("scratch.txt"), "keep-me\n").unwrap();
    let dirty_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(dirty_res.status(), StatusCode::CONFLICT);
    let dirty_body: Value =
        serde_json::from_slice(&dirty_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        dirty_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("dirty")),
        "{dirty_body:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(
        std::fs::read_to_string(repo.join("src/base.rs")).unwrap(),
        "pub fn dirty_user_edit() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("scratch.txt")).unwrap(),
        "keep-me\n"
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Restore clean working tree on main.
    git_cmd(&repo, &["checkout", "--", "src/base.rs"]);
    std::fs::remove_file(repo.join("scratch.txt")).unwrap();

    // 2. Non-fast-forward `main` (diverged commit) is refused and leaves main and gate untouched.
    std::fs::write(repo.join("diverged.txt"), "side\n").unwrap();
    git_cmd(&repo, &["add", "diverged.txt"]);
    git_cmd(&repo, &["commit", "-m", "diverged on main"]);
    let diverged_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let non_ff_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(non_ff_res.status(), StatusCode::CONFLICT);
    let non_ff_body: Value =
        serde_json::from_slice(&non_ff_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert!(
        non_ff_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("fast-forward")),
        "{non_ff_body:?}"
    );
    assert_eq!(
        git_cmd(&repo, &["rev-parse", "refs/heads/main"]),
        diverged_sha
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Reset main back to base_sha, then test CAS refusal when main moved forward to c1_sha != base_sha.
    git_cmd(&repo, &["reset", "--hard", &c1_sha]);
    let cas_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(cas_res.status(), StatusCode::CONFLICT);
    let cas_body: Value =
        serde_json::from_slice(&cas_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        cas_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("moved")),
        "{cas_body:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c1_sha);

    // Reset main back to base_sha cleanly.
    git_cmd(&repo, &["reset", "--hard", &base_sha]);

    // 3. Clean checked-out `main` fast-forwards to c2_sha and updates the working tree.
    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);
    let merged_body: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(merged_body["status"], "merged");
    assert_eq!(merged_body["base_branch"], "main");
    assert_eq!(merged_body["merged_sha"], c2_sha);
    assert!(merged_body["approved_at"].as_str().is_some());
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);
    // Settlement deletes the merged local job branch.
    assert_eq!(
        git_cmd(
            &repo,
            &["for-each-ref", "--format=%(refname)", "refs/heads/lead"]
        ),
        ""
    );
    assert!(repo.join("src/one.rs").is_file());
    assert!(repo.join("src/two.rs").is_file());
    assert!(git_cmd(&repo, &["remote"]).is_empty());

    // 4. Second approval is idempotent and returns the same merged gate.
    let second_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(second_res.status(), StatusCode::OK);
    let second_body: Value =
        serde_json::from_slice(&second_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(second_body["status"], "merged");
    assert_eq!(second_body["merged_sha"], c2_sha);
    assert_eq!(second_body["approved_at"], merged_body["approved_at"]);

    // 5. Gate history is readable from GET /api/pr-gates/{id}.
    let get_res = app
        .clone()
        .oneshot(authed_get(&format!("/api/pr-gates/{gate_id}")))
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let history: Value =
        serde_json::from_slice(&get_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(history["status"], "merged");
    assert_eq!(history["base_branch"], "main");
    assert_eq!(history["merged_sha"], c2_sha);
    assert!(history["approved_at"].as_str().is_some());
    assert!(history["status_detail"]
        .as_str()
        .is_some_and(|d| d.contains("lead/gate-local-b2") && d.contains(&c2_sha)));
    assert_eq!(history["reviews"].as_array().unwrap().len(), 1);
    assert_eq!(history["host_checks"].as_array().unwrap().len(), 1);
    assert!(history["host_checks"][0]["passed"].as_bool().unwrap());

    hub.close().await;
}

#[tokio::test]
async fn github_mode_job_branch_gate_approval_merges_through_the_host() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-gh-merge");
    let r2 = run2_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO run_publish_origins(run_id,urls_json,push_urls_json,captured_at)
                 VALUES(?1,'[\"https://github.com/org/repo.git\"]','[]','now')",
                [&r2],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::SingleAccount,
        )
        .unwrap();
    let scm = Arc::new(MockScmState::default());
    *scm.base_sha.lock().unwrap() = base_sha.clone();
    *scm.head_sha.lock().unwrap() = Some(c2_sha.clone());
    *scm.merge_state_status.lock().unwrap() = Some("CLEAN".into());
    hub.set_scm(Arc::new(MockScmClient {
        state: scm.clone(),
        polled: None,
    }));
    let pusher = Arc::new(MockPusher::new());
    hub.set_pusher(pusher.clone());
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-gh-merge", "repo_slug": "org/repo" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    // Published and waiting: nothing is merged without a person.
    let waiting = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        waiting.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(waiting.pr_number, Some(42));
    assert_eq!(
        *pusher.pushed.lock().unwrap(),
        [(c2_sha.clone(), "lead/gate-gh-merge".to_owned())]
    );
    assert!(scm.merged_nodes.lock().unwrap().is_empty());

    let approve_res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha }),
        ))
        .await
        .unwrap();
    assert_eq!(approve_res.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&approve_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(body["status"], "merged");
    assert_eq!(body["merged_sha"], "f".repeat(40));
    assert_eq!(
        *scm.merged_nodes.lock().unwrap(),
        [("PR_node_42".to_owned(), c2_sha.clone())]
    );
    assert!(scm.enabled_nodes.lock().unwrap().is_empty());
    // GitHub merged; the host does not move the local target.
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::Merged
    );

    hub.close().await;
}

#[tokio::test]
async fn job_branch_gate_refuses_caller_base_branch_per_run_job_branch_and_foreign_job_branch() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, run1_id, run2_id, base_sha, _c1_sha, _c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/owned-job");

    // Create another branch `lead/foreign` whose commit does NOT belong to ticket `t-b2`,
    // and another per-Run ticket/run `r-per-run` on `main`.
    let foreign_work = dir.path().join("foreign-work");
    git_cmd(
        dir.path(),
        &[
            "clone",
            repo.to_str().unwrap(),
            foreign_work.to_str().unwrap(),
        ],
    );
    git_cmd(&foreign_work, &["config", "user.name", "Other"]);
    git_cmd(
        &foreign_work,
        &["config", "user.email", "other@example.invalid"],
    );
    git_cmd(
        &foreign_work,
        &["checkout", "-b", "lead/foreign", &base_sha],
    );
    std::fs::write(foreign_work.join("src/foreign.rs"), "pub fn foreign() {}\n").unwrap();
    git_cmd(&foreign_work, &["add", "."]);
    git_cmd(&foreign_work, &["commit", "-m", "foreign commit"]);
    git_cmd(
        &foreign_work,
        &[
            "push",
            repo.to_str().unwrap(),
            "HEAD:refs/heads/lead/foreign",
        ],
    );

    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    let app = daemon_router(&hub);
    hub.store
        .hub_enqueue("hub", "req-jb-scope-tool", "check scope")
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let scope = ToolScope::new(claim.id, "hub", "hub", &claim.repo);

    // 1. A job-branch request carrying caller `base_branch` is refused (HTTP + Hub tool).
    let http_base_override = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/owned-job", "job_branch": "lead/owned-job", "base_branch": "release" }),
        ))
        .await
        .unwrap();
    assert!(
        http_base_override.status().is_client_error(),
        "{}",
        http_base_override.status()
    );
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run2_id,
                "job_branch": "lead/owned-job",
                "base_branch": "release"
            }),
        )
        .await,
        Err(Error::Policy)
    ));

    // 2. A per-Run request carrying `job_branch` is refused (HTTP + Hub tool).
    let http_per_run_jb = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run1_id}/run"),
            json!({ "branch": "feat/per-run", "job_branch": "lead/owned-job" }),
        ))
        .await
        .unwrap();
    assert_eq!(http_per_run_jb.status(), StatusCode::BAD_REQUEST);
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({
                "run_id": run1_id,
                "branch": "feat/per-run",
                "job_branch": "lead/owned-job"
            }),
        )
        .await,
        Err(Error::Refused(_))
    ));

    // 3. A `job_branch` not belonging to the Ticket (or with non-lead/<job> form) is refused.
    for bad_body in [
        json!({ "job_branch": "lead/foreign" }),
        json!({ "branch": "lead/foreign" }),
        json!({ "job_branch": "main" }),
        json!({ "job_branch": "lead/" }),
    ] {
        let res = app
            .clone()
            .oneshot(authed_post(
                &format!("/api/pr-gates/{run1_id}/run"),
                bad_body.clone(),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{bad_body}");
    }
    assert!(matches!(
        hub.call_tool(
            &scope,
            "run_pr_gate",
            json!({ "run_id": run1_id, "job_branch": "lead/foreign" }),
        )
        .await,
        Err(Error::Refused(_))
    ));

    assert!(hub.store.list_pr_gates().unwrap().is_empty());
    hub.close().await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_hub_recovers_awaiting_checks_on_restart() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/hub-restart");
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();

    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run2_id,
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/hub-restart".into(),
                base_branch: "main".into(),
                base_sha,
                head_sha: c2_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::Reviewing)
        .unwrap();
    let plan = polyclave_hub::pr_gate::review_plan(&repo, &gate.base_sha, &gate.head_sha).unwrap();
    let proof = polyclave_hub::pr_gate::coverage(&plan, &gate.base_sha, &gate.head_sha).unwrap();
    hub.store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: Some(proof),
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: c2_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: "## Callers\nNone.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nOnce.\n\nVERDICT: APPROVE".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, polyclave_proto::PrGateStatus::AwaitingChecks)
        .unwrap();

    let check_cache = hub.runs.shared_cargo_target_dir(&repo);
    std::fs::create_dir_all(&check_cache).unwrap();
    let check_cache = polyclave_os::canonical_real_path(&check_cache).unwrap();
    let counter_file = check_cache.join("hub-restart-count.txt");
    let cmd = polyclave_hub::pr_gate::HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            format!(
                "echo run >> '{}' && echo hub-recovered-ok",
                counter_file.display()
            ),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    hub.store
        .begin_pr_gate_check(&gate.id, &c2_sha, &cmd.display_command())
        .unwrap();

    struct NeverCalledReviewer;
    impl polyclave_hub::pr_gate::ReviewerExecutor for NeverCalledReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), polyclave_hub::Error> {
            panic!("reviewer availability must not be required when resuming AwaitingChecks")
        }
        fn run_review<'a>(
            &'a self,
            _req: polyclave_hub::pr_gate::ReviewWorktreeRequest,
        ) -> polyclave_hub::scm::BoxFuture<
            'a,
            Result<polyclave_hub::pr_gate::ReviewOutcome, polyclave_hub::Error>,
        > {
            panic!("reviewer must not run again on AwaitingChecks restart")
        }
    }
    hub.set_reviewer(Arc::new(NeverCalledReviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![cmd]),
    ));

    hub.recover_job_branch_gates().await;
    hub.wait_pr_gate(&gate.id).await;

    let settled = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(settled.reviews.len(), 1);
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    assert_eq!(
        std::fs::read_to_string(&counter_file)
            .unwrap()
            .lines()
            .count(),
        1
    );
    hub.close().await;
}

#[tokio::test]
async fn get_run_blocking_offload_lets_concurrent_runtime_task_progress() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-block','W Block','worker',?1,'api','m1','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t-block','hub',?1,'T','{}','explicit_user',1,1,'active','now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                     VALUES('r-block','t-block','hub','w-block','req-block',?1,'codex','do work','/m','main','base','done','now','now')",
                    [&repo_str],
                )?;
                Ok(())
            }
        })
        .unwrap();

    let caller = ToolScope::new(1, "hub", "hub", &repo_str);
    let runtime_thread = std::thread::current().id();

    for via_execute_tool in [false, true] {
        let entered = Arc::new(AtomicBool::new(false));
        let unblocked = Arc::new(AtomicBool::new(false));
        let off_runtime = Arc::new(AtomicBool::new(false));
        let progressed = Arc::new(AtomicBool::new(false));
        let (release_tx, release_rx) = std::sync::mpsc::sync_channel::<()>(1);

        let entered_hook = entered.clone();
        let unblocked_hook = unblocked.clone();
        let off_runtime_hook = off_runtime.clone();
        hub.gate_next_get_run(move || {
            off_runtime_hook.store(
                std::thread::current().id() != runtime_thread,
                Ordering::Release,
            );
            entered_hook.store(true, Ordering::Release);
            if release_rx.recv_timeout(Duration::from_secs(2)).is_ok() {
                unblocked_hook.store(true, Ordering::Release);
            }
        });

        let entered_task = entered.clone();
        let progressed_task = progressed.clone();
        let releaser = tokio::spawn(async move {
            while !entered_task.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
            progressed_task.store(true, Ordering::Release);
            let _ = release_tx.send(());
        });

        let res = if via_execute_tool {
            hub.execute_tool(
                caller.clone(),
                "get_run".into(),
                json!({"run_id": "r-block"}),
                Stop::default(),
            )
            .await
        } else {
            hub.call_tool(&caller, "get_run", json!({"run_id": "r-block"}))
                .await
        };
        releaser.await.unwrap();
        assert!(
            off_runtime.load(Ordering::Acquire),
            "get_run executed on the async runtime thread (via_execute_tool={via_execute_tool})"
        );
        assert!(
            progressed.load(Ordering::Acquire),
            "concurrent task failed to run (via_execute_tool={via_execute_tool})"
        );
        assert!(
            unblocked.load(Ordering::Acquire),
            "get_run blocked the current_thread runtime while waiting on SQLite (via_execute_tool={via_execute_tool})"
        );
        assert_eq!(res.unwrap()["run_id"], "r-block");
    }

    hub.close().await;
}

#[tokio::test]
async fn get_run_returns_null_end_reason_for_still_running_attempt_and_documents_it() {
    let (dir, hub, _rx) = test_hub().await;
    let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-live','W Live','worker',?1,'api','m1','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t-live','hub',?1,'T','{}','explicit_user',1,1,'active','now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                     VALUES('r-live','t-live','hub','w-live','req-live',?1,'codex','do work','/m','main','base','running',1,'now','now')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(1,'r-live',1,'agent/r-live/a1','/tmp/wt-live','running','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,started_at,ended_at)
                     VALUES(1,'w-live','r-live',1,'start','completed','authorized','h','b','tok-live-1','exit','now','now'),
                           (2,'w-live','r-live',1,'worker_chat','running','authorized','h','b','tok-live-2',NULL,'now',NULL)",
                    [],
                )?;
                Ok(())
            }
        })
        .unwrap();

    for is_hub in [true, false] {
        let tools = tool_list(is_hub);
        let get_run_tool = tools.iter().find(|t| t["name"] == "get_run").unwrap();
        let desc = get_run_tool["description"].as_str().unwrap();
        assert!(desc.contains("end_reason"), "{desc}");
        assert!(desc.contains("null"), "{desc}");
    }

    let caller = ToolScope::new(1, "hub", "hub", &repo_str);
    let while_running = hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-live"}))
        .await
        .unwrap();
    assert_eq!(while_running["attempt_status"], "running");
    assert!(
        while_running["end_reason"].is_null(),
        "stale end_reason leaked for running attempt: {while_running}"
    );

    hub.store
        .write(|db| {
            db.execute_batch(
                "UPDATE turns SET status='cancelled', end_reason='cancel', ended_at='now' WHERE id=2;
                 UPDATE attempts SET status='cancelled', ended_at='now' WHERE id=1;",
            )?;
            Ok(())
        })
        .unwrap();

    let after_cancel = hub
        .call_tool(&caller, "get_run", json!({"run_id": "r-live"}))
        .await
        .unwrap();
    assert_eq!(after_cancel["attempt_status"], "cancelled");
    assert_eq!(after_cancel["end_reason"], "cancel");

    hub.close().await;
}

#[tokio::test]
async fn local_only_job_branch_approve_handles_main_in_linked_worktree_clean_and_dirty() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, base_sha, _c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-local-wt");

    // Check out the job branch in the primary repo and check out `main` in a linked worktree.
    git_cmd(&repo, &["checkout", "lead/gate-local-wt"]);
    let wt_main = dir.path().join("wt-main");
    git_cmd(
        &repo,
        &["worktree", "add", wt_main.to_str().unwrap(), "main"],
    );
    let wt_main = polyclave_os::canonical_real_path(&wt_main).unwrap();
    assert_eq!(
        git_cmd(&wt_main, &["symbolic-ref", "HEAD"]),
        "refs/heads/main"
    );
    assert!(!wt_main.join("src/one.rs").exists());

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "test -f src/one.rs && test -f src/two.rs && echo wt-checks-ok".into(),
                ],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-wt" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Dirty linked `main` worktree -> refused, linked worktree files and `main` untouched,
    // gate stays at awaiting_human_approval.
    std::fs::write(wt_main.join("src/base.rs"), "pub fn linked_dirty() {}\n").unwrap();
    std::fs::write(wt_main.join("wt-keep.txt"), "keep-linked\n").unwrap();
    let dirty_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    let dirty_status = dirty_res.status();
    let dirty_bytes = dirty_res.into_body().collect().await.unwrap().to_bytes();
    let dirty_text = String::from_utf8_lossy(&dirty_bytes);
    assert_eq!(dirty_status, StatusCode::CONFLICT, "{dirty_text}");
    let dirty_body: Value = serde_json::from_slice(&dirty_bytes).unwrap();
    assert!(
        dirty_body["message"]
            .as_str()
            .is_some_and(|m| m.contains("dirty")),
        "{dirty_body:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(git_cmd(&wt_main, &["rev-parse", "HEAD"]), base_sha);
    assert_eq!(
        std::fs::read_to_string(wt_main.join("src/base.rs")).unwrap(),
        "pub fn linked_dirty() {}\n"
    );
    assert_eq!(
        std::fs::read_to_string(wt_main.join("wt-keep.txt")).unwrap(),
        "keep-linked\n"
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Restore clean linked `main` worktree -> approval merges by `git merge --ff-only` in that
    // worktree and updates its files.
    git_cmd(&wt_main, &["checkout", "--", "src/base.rs"]);
    std::fs::remove_file(wt_main.join("wt-keep.txt")).unwrap();

    let approve_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    let approve_status = approve_res.status();
    let approve_bytes = approve_res.into_body().collect().await.unwrap().to_bytes();
    let approve_text = String::from_utf8_lossy(&approve_bytes);
    assert_eq!(approve_status, StatusCode::OK, "{approve_text}");
    let merged_body: Value = serde_json::from_slice(&approve_bytes).unwrap();
    assert_eq!(merged_body["status"], "merged");
    assert_eq!(merged_body["merged_sha"], c2_sha);
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c2_sha);
    assert_eq!(git_cmd(&wt_main, &["rev-parse", "HEAD"]), c2_sha);
    assert!(wt_main.join("src/one.rs").is_file());
    assert!(wt_main.join("src/two.rs").is_file());

    hub.close().await;
}

#[tokio::test]
async fn local_only_job_branch_approve_refuses_when_main_moves_after_approval_readiness() {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, _run1_id, run2_id, _base_sha, c1_sha, c2_sha) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, "lead/gate-local-race");

    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), true)
        .unwrap();
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.set_check_runner(Arc::new(
        polyclave_hub::pr_gate::RealHostCheckRunner::with_commands(vec![
            polyclave_hub::pr_gate::HostCheckCommand {
                program: "sh".into(),
                args: vec![
                    "-c".into(),
                    "test -f src/one.rs && test -f src/two.rs && echo race-checks-ok".into(),
                ],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]),
    ));

    let app = daemon_router(&hub);
    let run_res = app
        .clone()
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2_id}/run"),
            json!({ "branch": "lead/gate-local-race" }),
        ))
        .await
        .unwrap();
    assert_eq!(run_res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&run_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Move `main` forward to c1_sha (an ancestor of c2_sha) after gate reached awaiting_human_approval:
    // the base check (`expected_base_sha`) must refuse, `main` keeps c1_sha, gate stays awaiting_human_approval.
    git_cmd(&repo, &["merge", "--ff-only", &c1_sha]);
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c1_sha);

    let err = hub
        .approve_pr_gate(&gate_id, &c2_sha, Some("hub".into()))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, Error::Http { status: 409, detail } if detail.contains("moved")),
        "{err:?}"
    );
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), c1_sha);
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    // Also land an independent commit on `main` after awaiting_human_approval:
    // HTTP approve route refuses, `main` keeps the moved commit, gate stays awaiting_human_approval.
    std::fs::write(repo.join("moved-on-main.txt"), "concurrent\n").unwrap();
    git_cmd(&repo, &["add", "moved-on-main.txt"]);
    git_cmd(&repo, &["commit", "-m", "concurrent commit on main"]);
    let moved_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let race_res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{gate_id}/approve"),
            json!({ "expected_sha": c2_sha, "hub_session_id": "hub" }),
        ))
        .await
        .unwrap();
    assert_eq!(race_res.status(), StatusCode::CONFLICT);
    assert_eq!(git_cmd(&repo, &["rev-parse", "refs/heads/main"]), moved_sha);
    assert_eq!(
        std::fs::read_to_string(repo.join("moved-on-main.txt")).unwrap(),
        "concurrent\n"
    );
    assert_eq!(
        hub.store.pr_gate(&gate_id).unwrap().status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval
    );

    hub.close().await;
}

#[cfg(unix)]
async fn mcode_dispatch_call(
    hub: &Hub,
    credential: &str,
    ticket_id: &str,
    request_id: &str,
    repo_str: &str,
    instructions: &str,
    review_only: bool,
) -> Value {
    let req = Request::post("/mcp")
        .header("authorization", format!("Bearer {credential}"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {
                    "name": "dispatch_task",
                    "arguments": {
                        "ticket_id": ticket_id, "hub_session_id": "hub",
                        "request_id": request_id, "vendor": "mcode",
                        "model": "MiniMax-M4", "repo_cwd": repo_str,
                        "base_branch": "main", "instructions": instructions,
                        "review_only": review_only
                    }
                }
            })
            .to_string(),
        ))
        .unwrap();
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        Router::new()
            .route("/mcp", axum::routing::post(super::http::mcp))
            .with_state(hub.clone())
            .oneshot(req),
    )
    .await
    .expect("dispatch_task timed out")
    .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap()
}

#[cfg(unix)]
struct PassThroughMcodeIsolation;

#[cfg(unix)]
impl polyclave_adapters::WorkerIsolation for PassThroughMcodeIsolation {
    fn verified_command(
        &self,
        worker: &std::path::Path,
        args: &[std::ffi::OsString],
        _roots: &[PathBuf],
    ) -> Result<(PathBuf, Vec<std::ffi::OsString>), polyclave_adapters::Error> {
        Ok((worker.to_path_buf(), args.to_vec()))
    }
}

#[cfg(unix)]
fn build_polyclaved_bin() -> PathBuf {
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "polyclaved",
            "--bin",
            "polyclaved",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find_map(|v| {
            (v["reason"] == "compiler-artifact" && v["target"]["name"] == "polyclaved")
                .then(|| v["executable"].as_str().map(PathBuf::from))
                .flatten()
        })
        .unwrap()
}

#[cfg(unix)]
fn sh_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_non_review_dispatch_runs_worker_and_lands_result_commit() {
    use polyclave_adapters::mcode_data_dir;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let data_dir = mcode_data_dir(dir.path()).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    let supervisor = build_polyclaved_bin();
    let runtime_script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/polyclave-adapters/tests/fixtures/mcode/mcode-acp-runtime.py")
        .canonicalize()
        .unwrap();
    let helper_pid_file = dir.path().join("mcode-worker-helper.pid");
    let mcode_wrapper = dir.path().join("mcode");
    std::fs::write(
        &mcode_wrapper,
        format!(
            "#!/bin/sh\nexport FAKE_MCODE_MODE=worker\nexport FAKE_MCODE_HELPER_PID={pid}\nexec {rt} \"$@\"\n",
            pid = sh_single_quote(helper_pid_file.to_str().unwrap()),
            rt = sh_single_quote(runtime_script.to_str().unwrap()),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&mcode_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let (_dir, hub, repo_str, worker_server) = worker_hub_in(
        dir,
        supervisor,
        Some(mcode_wrapper),
        Some(Arc::new(PassThroughMcodeIsolation)),
    )
    .await;
    hub.set_test_provider(Arc::new(StaticHubProvider));

    let msg = hub
        .store
        .hub_enqueue(
            "hub",
            "mcode-worker-1",
            "dispatch mcode worker without review_only",
        )
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "mcode worker run",
            json!({
                "goal": "edit README.md", "allowed_paths": ["README.md"],
                "forbidden_actions": ["no edits outside README.md"], "acceptance_criteria": ["result commit holds edit"]
            }),
            4,
        )
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();

    let dispatch_json = mcode_dispatch_call(
        &hub,
        claim.turn_credential(),
        &ticket.id,
        "req-mcode-non-review",
        &repo_str,
        "Edit README.md.",
        false,
    )
    .await;
    assert_eq!(dispatch_json["result"]["isError"], false, "{dispatch_json}");
    let dispatched: Value = serde_json::from_str(
        dispatch_json["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let run_id = dispatched["id"].as_str().unwrap().to_owned();

    let runner = hub.runner.clone();
    let idle = tokio::time::timeout(
        std::time::Duration::from_secs(35),
        tokio::task::spawn_blocking(move || runner.wait_idle(std::time::Duration::from_secs(30))),
    )
    .await
    .map(|res| res.unwrap())
    .unwrap_or(false);
    if !idle {
        worker_server.abort();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), hub.close()).await;
        panic!("mcode worker run {run_id} did not become idle within 30s");
    }

    let get_req = Request::post("/mcp")
        .header("authorization", format!("Bearer {}", claim.turn_credential()))
        .header("content-type", "application/json")
        .body(Body::from(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "get_run", "arguments": { "run_id": run_id }}}).to_string()))
        .unwrap();
    let get_res = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        Router::new()
            .route("/mcp", axum::routing::post(super::http::mcp))
            .with_state(hub.clone())
            .oneshot(get_req),
    )
    .await
    .expect("get_run timed out")
    .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_bytes = get_res.into_body().collect().await.unwrap().to_bytes();
    let get_json: Value = serde_json::from_slice(&get_bytes).unwrap();
    let run_view: Value =
        serde_json::from_str(get_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(run_view["status"], "done", "{run_view}");
    assert_eq!(run_view["review_only"], false, "{run_view}");
    let result_sha = run_view["result_sha"]
        .as_str()
        .expect("result_sha should be set for mcode worker run");

    let mirror_remote: String = hub
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT mirror_remote FROM runs WHERE id=?1",
                [&run_id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let mirror = PathBuf::from(&mirror_remote);
    let diff_out = std::process::Command::new("git")
        .args([
            "-C",
            mirror.to_str().unwrap(),
            "diff-tree",
            "--no-commit-id",
            "--name-only",
            "-r",
            result_sha,
        ])
        .output()
        .unwrap();
    assert!(
        diff_out.status.success(),
        "{}",
        String::from_utf8_lossy(&diff_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&diff_out.stdout).trim(),
        "README.md"
    );

    let show_out = std::process::Command::new("git")
        .args([
            "-C",
            mirror.to_str().unwrap(),
            "show",
            &format!("{result_sha}:README.md"),
        ])
        .output()
        .unwrap();
    assert!(
        show_out.status.success(),
        "{}",
        String::from_utf8_lossy(&show_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&show_out.stdout),
        "mcode worker edit\n"
    );

    let helper_pid = std::fs::read_to_string(&helper_pid_file)
        .expect("helper pid file should exist")
        .trim()
        .to_owned();
    let reap_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let alive = std::process::Command::new("kill")
            .args(["-0", &helper_pid])
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            break;
        }
        assert!(
            std::time::Instant::now() < reap_deadline,
            "mcode worker helper child {helper_pid} was not reaped within 5s"
        );
        std::thread::yield_now();
    }

    worker_server.abort();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), hub.close()).await;
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_review_only_run_dispatches_to_fake_mcode_and_returns_valid_verdict() {
    use polyclave_adapters::mcode_reviewer_data_dir;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    // Sign in isolated mcode_reviewer_data_dir.
    let data_dir = mcode_reviewer_data_dir(dir.path()).unwrap();
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();

    // Build polyclaved so the real ACP bridge drives the fake mcode.
    let supervisor = build_polyclaved_bin();

    // Wrap Task 1's fake mcode so it submits a valid review verdict over the injected host MCP server.
    let task1_fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/polyclave-adapters/tests/fixtures/mcode/mcode")
        .canonicalize()
        .unwrap();
    let mcode_wrapper = dir.path().join("mcode");
    std::fs::write(
        &mcode_wrapper,
        format!(
            r###"#!/usr/bin/env python3
import json, subprocess, sys, threading, urllib.request
p = subprocess.Popen([{m}] + sys.argv[1:], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
lk, cfg, pid, rid, br = threading.Lock(), None, None, None, None
wd = threading.Timer(25.0, lambda: p.poll() is None and p.kill())
wd.daemon = True
wd.start()
def pump():
    global cfg, pid, rid, br
    try:
        for ln in sys.stdin:
            s = ln.strip()
            if s:
                m = json.loads(s)
                mt = m.get("method")
                if mt == "session/new":
                    sv = m.get("params", {{}}).get("mcpServers", [])
                    if sv:
                        with lk: cfg = sv[0]
                elif mt == "session/prompt":
                    r, b = None, None
                    for blk in m.get("params", {{}}).get("prompt", []):
                        for row in blk.get("text", "").splitlines():
                            if row.startswith("Run: "): r = row[5:].strip()
                            elif row.startswith("Attempt branch: "): b = row[16:].strip()
                    with lk: pid, rid, br = m.get("id"), r, b
            p.stdin.write(ln); p.stdin.flush()
    except (BrokenPipeError, OSError): pass
    finally:
        try: p.stdin.close()
        except OSError: pass
threading.Thread(target=pump, daemon=True).start()
try:
    for out in p.stdout:
        s = out.strip()
        if s:
            rsp = json.loads(s)
            with lk: cp, cc, cr, cb = pid, cfg, rid, br
            if cp is not None and rsp.get("id") == cp:
                if not cc or not cr or not cb:
                    sys.stderr.write(f"missing mcp/run_id/branch: {{cc is not None}} {{cr}} {{cb}}\n"); sys.exit(1)
                hdr = {{h["name"]: h["value"] for h in cc.get("headers", [])}}
                hdr["Content-Type"] = "application/json"
                rep = "## Callers\nmain -> run (README.md:1, once).\n\n## Safety constraints\nRead-only review; no edits.\n\n## Frequency claims\n2nd, 10th, 100th call idempotent.\n\n## Findings\nNo blocking issues.\n\nVERDICT: APPROVE WITH NITS"
                body = json.dumps({{"jsonrpc": "2.0", "id": 77, "method": "tools/call", "params": {{"name": "submit_result", "arguments": {{"run_id": cr, "branch": cb, "complete": True, "report": rep}}}}}}).encode()
                with urllib.request.urlopen(urllib.request.Request(cc["url"], data=body, headers=hdr), timeout=10) as r:
                    res = json.loads(r.read().decode())
                if res.get("error") is not None or res.get("result", {{}}).get("isError"):
                    sys.stderr.write(f"submit_result rejected: {{res}}\n"); sys.exit(1)
        sys.stdout.write(out); sys.stdout.flush()
finally:
    wd.cancel()
    if p.poll() is None:
        p.terminate()
        try: p.wait(timeout=2)
        except subprocess.TimeoutExpired: p.kill(); p.wait(timeout=2)
    else: p.wait()
"###,
            m = serde_json::to_string(task1_fake_mcode.to_str().unwrap()).unwrap(),
        ),
    ).unwrap();
    std::fs::set_permissions(&mcode_wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let (_dir, hub, repo_str, worker_server) = worker_hub_in(
        dir,
        supervisor,
        Some(mcode_wrapper),
        Some(Arc::new(PassThroughMcodeIsolation)),
    )
    .await;
    hub.set_test_provider(Arc::new(StaticHubProvider));

    let msg = hub
        .store
        .hub_enqueue("hub", "mcode-review-1", "dispatch mcode review")
        .unwrap();
    let ticket = hub
        .store
        .hub_ticket(
            "hub",
            msg.id,
            "mcode review-only run",
            json!({
                "goal": "review README.md", "allowed_paths": ["README.md"],
                "forbidden_actions": ["no edits"], "acceptance_criteria": ["valid verdict"]
            }),
            4,
        )
        .unwrap();
    let claim = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();

    let dispatch_json = mcode_dispatch_call(
        &hub,
        claim.turn_credential(),
        &ticket.id,
        "req-mcode-review-1",
        &repo_str,
        "Review README.md only.",
        true,
    )
    .await;
    assert_eq!(dispatch_json["result"]["isError"], false, "{dispatch_json}");
    let dispatched: Value = serde_json::from_str(
        dispatch_json["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let run_id = dispatched["id"].as_str().unwrap().to_owned();

    let runner = hub.runner.clone();
    let idle = tokio::time::timeout(
        std::time::Duration::from_secs(35),
        tokio::task::spawn_blocking(move || runner.wait_idle(std::time::Duration::from_secs(30))),
    )
    .await
    .map(|res| res.unwrap())
    .unwrap_or(false);
    if !idle {
        worker_server.abort();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), hub.close()).await;
        panic!("mcode review_only run {run_id} did not become idle within 30s");
    }

    let get_req = Request::post("/mcp")
        .header("authorization", format!("Bearer {}", claim.turn_credential()))
        .header("content-type", "application/json")
        .body(Body::from(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "get_run", "arguments": { "run_id": run_id }}}).to_string()))
        .unwrap();
    let get_res = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        Router::new()
            .route("/mcp", axum::routing::post(super::http::mcp))
            .with_state(hub.clone())
            .oneshot(get_req),
    )
    .await
    .expect("get_run timed out")
    .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let get_bytes = get_res.into_body().collect().await.unwrap().to_bytes();
    let get_json: Value = serde_json::from_slice(&get_bytes).unwrap();
    let run_view: Value =
        serde_json::from_str(get_json["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(run_view["status"], "done", "{run_view}");
    assert_eq!(run_view["review_only"], true);
    assert_eq!(run_view["verdict"], "APPROVE WITH NITS", "{run_view}");
    assert_eq!(run_view["valid_review"], true, "{run_view}");

    worker_server.abort();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(10), hub.close()).await;
}

#[cfg(unix)]
#[test]
fn mcode_hub_turn_through_supervisor_enforces_mcp_permissions_resume_and_cancel_reaps_group() {
    use polyclave_hub::cli_provider::{CliHubProvider, SupervisedCli};
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let repo = root.join("repo");
    let scratch = root.join("hub-read-only");
    let home = root.join("hub-homes/mcode");
    let tmp = root.join("tmp");
    for d in [&repo, &scratch, &home, &tmp] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::create_dir_all(home.join("auth")).unwrap();
    std::fs::write(home.join("auth/token.json"), b"{}").unwrap();

    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "build",
            "--offline",
            "--message-format=json",
            "-p",
            "polyclaved",
            "--bin",
            "polyclaved",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let supervisor = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|v| {
            (v["reason"] == "compiler-artifact" && v["target"]["name"] == "polyclaved")
                .then(|| v["executable"].as_str().map(PathBuf::from))
                .flatten()
        })
        .unwrap();

    let fixture_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/polyclave-adapters/tests/fixtures/mcode/mcode")
        .canonicalize()
        .unwrap();
    let log = root.join("mcode-hub.jsonl");
    let mode_file = root.join("mcode-mode");
    let parent_pid_file = root.join("parent.pid");
    let helper_pid_file = root.join("helper.pid");
    std::fs::write(&mode_file, "hub").unwrap();

    let fake_mcode = root.join("fake-mcode");
    std::fs::write(
        &fake_mcode,
        format!(
            "#!/bin/sh\nexport FAKE_MCODE_MODE=\"$(cat {mode_file:?})\"\nexport FAKE_MCODE_LOG={log:?}\nexport FAKE_MCODE_PARENT_PID={parent_pid_file:?}\nexport FAKE_MCODE_HELPER_PID={helper_pid_file:?}\nexec {fixture_mcode:?} \"$@\"\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_mcode, std::fs::Permissions::from_mode(0o700)).unwrap();

    let store = Store::open(root.join("hub.db")).unwrap();
    store.builtin_profiles().unwrap();
    let repo_str = repo.to_string_lossy().into_owned();
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('s-mcode','Mcode Hub','hub',?1,'builtin-mcode','MiniMax-M4','now')",
                [&repo_str],
            )?;
            Ok(())
        })
        .unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let make_provider = |manager: bool, stop: Arc<AtomicBool>| {
        CliHubProvider::new(
            store.clone(),
            Arc::new(SupervisedCli {
                store: store.clone(),
                vendor: Vendor::Mcode,
                supervisor: supervisor.clone(),
                executable: fake_mcode.clone(),
                home: home.clone(),
                scratch: scratch.clone(),
                tmp: tmp.clone(),
                mcp_url: "http://127.0.0.1:4310/mcp".into(),
                manager,
                stop,
            }),
        )
    };

    // Turn 1: fresh Hub turn through supervisor.
    store
        .hub_enqueue("s-mcode", "turn-1", "hello mcode")
        .unwrap();
    let claim1 = store
        .hub_claim("s-mcode", "host-1", "boot-1")
        .unwrap()
        .unwrap();
    let (tx1, _) = broadcast::channel(16);
    let reply1 = make_provider(false, stop.clone())
        .reply(claim1, "system", &[], tx1)
        .unwrap();
    assert_eq!(reply1.native_thread.as_deref(), Some("mcode-sess-1"));
    assert_eq!(reply1.text, "mcode hub reply");

    let msgs1 = store.hub_messages("s-mcode").unwrap();
    assert!(
        msgs1
            .iter()
            .any(|m| m.source == "agent" && m.text == "mcode hub reply"),
        "reply text must reach session messages: {msgs1:?}"
    );

    let records1: Vec<Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let startup1 = records1
        .iter()
        .find(|r| r["event"] == "startup")
        .expect("startup record");
    assert_eq!(
        startup1["minimax_data_dir"],
        home.to_string_lossy().as_ref()
    );
    assert_eq!(startup1["cwd"], scratch.to_string_lossy().as_ref());
    assert!(startup1["mavis_data_dir"].is_null());
    assert!(startup1["minimax_profile"].is_null());
    assert!(startup1["mavis_profile"].is_null());
    assert_eq!(startup1["token_in_env"], false);

    let new_req = records1
        .iter()
        .find(|r| r["method"] == "session/new")
        .expect("session/new");
    let servers = new_req["params"]["mcpServers"].as_array().unwrap();
    assert_eq!(
        servers.len(),
        1,
        "expected exactly 1 MCP server: {servers:?}"
    );
    assert_eq!(servers[0]["name"], "host");

    let perm_host_resp = records1
        .iter()
        .find(|r| r["id"] == 910 && r.get("result").is_some())
        .expect("host tool permission response");
    assert_eq!(
        perm_host_resp["result"]["outcome"]["optionId"],
        "allow-host"
    );
    let perm_other_resp = records1
        .iter()
        .find(|r| r["id"] == 911 && r.get("result").is_some())
        .expect("other tool permission response");
    assert_eq!(
        perm_other_resp["result"]["outcome"],
        json!({"outcome": "selected", "optionId": "deny-other"})
    );

    // Turn 2: resumes native thread via session/load.
    std::fs::write(&log, "").unwrap();
    store.hub_enqueue("s-mcode", "turn-2", "follow up").unwrap();
    let claim2 = store
        .hub_claim("s-mcode", "host-1", "boot-1")
        .unwrap()
        .unwrap();
    let (tx2, _) = broadcast::channel(16);
    let reply2 = make_provider(false, stop.clone())
        .reply(claim2, "system", &[], tx2)
        .unwrap();
    assert_eq!(reply2.native_thread.as_deref(), Some("mcode-sess-1"));
    assert_eq!(reply2.text, "mcode hub resumed");

    let records2: Vec<Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let load_req = records2
        .iter()
        .find(|r| r["method"] == "session/load")
        .expect("second turn must resume via session/load");
    assert_eq!(load_req["params"]["sessionId"], "mcode-sess-1");
    assert!(
        !records2.iter().any(|r| r["method"] == "session/new"),
        "resumed turn must not call session/new"
    );

    // Manager turn uses the same launch.
    let manager_id = store
        .register_manager("s-mcode", "builtin-mcode", "default", "Mcode Advisor")
        .unwrap();
    let manager_vendor: Option<String> = store
        .read({
            let id = manager_id.clone();
            move |db| {
                Ok(
                    db.query_row("SELECT vendor FROM sessions WHERE id=?1", [&id], |r| {
                        r.get(0)
                    })?,
                )
            }
        })
        .unwrap();
    assert_eq!(manager_vendor.as_deref(), Some("mcode"));
    store.hub_enqueue(&manager_id, "mgr-1", "advise").unwrap();
    let mgr_claim = store
        .hub_claim(&manager_id, "host-1", "boot-1")
        .unwrap()
        .unwrap();
    let (tx_mgr, _) = broadcast::channel(16);
    let mgr_reply = make_provider(true, stop.clone())
        .reply(mgr_claim, "system", &[], tx_mgr)
        .unwrap();
    assert_eq!(mgr_reply.text, "mcode hub reply");

    // Cancel turn reaps whole process group (runtime + long-lived helper child).
    std::fs::write(&mode_file, "stall").unwrap();
    let _ = std::fs::remove_file(&parent_pid_file);
    let _ = std::fs::remove_file(&helper_pid_file);
    store.hub_enqueue("s-mcode", "turn-cancel", "hang").unwrap();
    let claim_cancel = store
        .hub_claim("s-mcode", "host-1", "boot-1")
        .unwrap()
        .unwrap();
    let cancel_stop = Arc::new(AtomicBool::new(false));
    let cancel_provider = make_provider(false, cancel_stop.clone());
    let handle = std::thread::spawn(move || {
        let (tx, _) = broadcast::channel(16);
        cancel_provider.reply(claim_cancel, "system", &[], tx)
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while (!parent_pid_file.exists() || !helper_pid_file.exists())
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let parent_pid: u32 = std::fs::read_to_string(&parent_pid_file)
        .expect("parent pid written")
        .trim()
        .parse()
        .unwrap();
    let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
        .expect("helper pid written")
        .trim()
        .parse()
        .unwrap();

    cancel_stop.store(true, Ordering::Release);
    let cancel_err = handle.join().unwrap().unwrap_err();
    assert!(
        matches!(cancel_err, polyclave_hub::Error::Cancelled),
        "expected Error::Cancelled, got {cancel_err:?}"
    );
    for pid in [parent_pid, helper_pid] {
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success());
        assert!(!alive, "process {pid} must be reaped on cancel");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_one_shot_reviewer_uses_acp_bridge_deny_all_and_parses_outcome() {
    use std::os::unix::fs::PermissionsExt;

    const COMPLETE_REVIEW_COMMENTS: &str = "## Callers\nNo unchanged callers affected.\n\n## Safety constraints\nChecked against ticket mandate and prior safety rules.\n\n## Frequency claims\nExecuted once per gate round.\n\nVERDICT: APPROVE";

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("worktree");
    polyclave_os::create_private_dir(&state).unwrap();
    let isolated_home = polyclave_adapters::mcode_reviewer_data_dir(&state).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(isolated_home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();
    // The Worker sandbox cannot nest sandbox-exec, so this protocol test runs
    // its fake through a pass-through confinement.
    set_one_shot_isolation_for_tests(&state, Some(Arc::new(PassThroughOneShotIsolation)));

    let log = dir.path().join("mcode-review.jsonl");
    let fake_mcode = dir.path().join("fake-mcode");
    let review_payload = json!({
        "verdict": "approve",
        "comments": COMPLETE_REVIEW_COMMENTS,
        "files": ["src/a", "src/b"]
    })
    .to_string();
    let msg_json = json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": "mcode-rev-1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": review_payload}
            }
        }
    })
    .to_string();
    let script = format!(
        "#!/usr/bin/env python3\nimport json, os, sys\nLOG_PATH = {log:?}\nMSG_LINE = {msg_json:?}\n"
    ) + r#"def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def record(entry):
    with open(LOG_PATH, "a") as f:
        f.write(json.dumps(entry) + "\n")
record({
    "argv": sys.argv[1:],
    "cwd": os.getcwd(),
    "minimax_data_dir": os.environ.get("MINIMAX_DATA_DIR"),
    "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ,
})
prompt_id = None
for line in sys.stdin:
    m = json.loads(line)
    record(m)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "sessionId": "mcode-rev-1",
            "configOptions": [{"id": "permissionMode", "currentValue": "auto", "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_config_option":
        val = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "configOptions": [{"id": "permissionMode", "currentValue": val, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({"jsonrpc": "2.0", "id": 11, "method": "session/request_permission", "params": {
            "options": [{"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "h1", "kind": "other", "title": "read_repo_file", "_meta": {"mcpServer": "host"}}
        }})
    elif m.get("id") == 11:
        send({"jsonrpc": "2.0", "id": 12, "method": "session/request_permission", "params": {
            "options": [{"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "e1", "kind": "edit", "title": "edit_file"}
        }})
    elif m.get("id") == 12:
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "mcode-rev-1", "update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "mcode checking"}}}})
        sys.stdout.write(MSG_LINE + "\n"); sys.stdout.flush()
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#;
    std::fs::write(&fake_mcode, script).unwrap();
    std::fs::set_permissions(&fake_mcode, std::fs::Permissions::from_mode(0o700)).unwrap();

    let store = Store::open(dir.path().join("mcode-rev.sqlite")).unwrap();
    super::stage2_host_executors_tests::seed_review_gate(&store, &work);
    let host = HostReviewerExecutor {
        store,
        state: state.clone(),
        cli_overrides: vec![(Vendor::Mcode, fake_mcode.clone())],
    };
    let req = ReviewWorktreeRequest {
        chunk_index: 1,
        chunk_count: 1,
        chunk_files: vec!["src/a".into(), "src/b".into()],
        chunk_text: "patch".into(),
        range_overview: "overview".into(),
        reasoning_effort: None,
        cross_review_summary: None,
        gate_id: "gate".into(),
        repo_slug: "owner/repo".into(),
        pr_number: 1,
        base_sha: "base".into(),
        head_sha: "head".into(),
        worktree_path: work.clone(),
        vendor: Vendor::Mcode,
        model: "MiniMax-M4".into(),
        work_list: None,
    };
    let outcome = host.run_review(req).await.unwrap();
    assert_eq!(outcome.verdict, ReviewVerdict::Approve);
    assert_eq!(outcome.comments, COMPLETE_REVIEW_COMMENTS);

    let provider = OneShotCliModelProvider::from_vendor_with_executable(
        Vendor::Mcode,
        Some(&fake_mcode),
        &state,
        &work,
    )
    .unwrap();
    let (tx, _) = broadcast::channel(16);
    let reply = provider
        .complete(
            HubRequest {
                model: "MiniMax-M4".into(),
                reasoning_effort: None,
                messages: vec![ChatMessage::text(Role::User, "review")],
                tools: Vec::new(),
            },
            tx,
        )
        .await
        .unwrap();
    assert_eq!(reply.reasoning, "mcode checking");
    assert_eq!(
        parse_review_outcome(&reply.text).unwrap().verdict,
        ReviewVerdict::Approve
    );

    let records: Vec<serde_json::Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let argv: Vec<String> = serde_json::from_value(records[0]["argv"].clone()).unwrap();
    assert_eq!(argv, vec!["acp", "--no-ptc"]);
    assert!(
        isolated_home.join("config.yaml").is_file(),
        "one-shot mcode reviewer must write isolated reviewer config.yaml"
    );
    assert_eq!(records[0]["token_in_env"], false);
    let canonical_work = polyclave_os::canonical_real_path(&work).unwrap();
    let recorded_cwd = polyclave_os::canonical_real_path(std::path::Path::new(
        records[0]["cwd"].as_str().unwrap(),
    ))
    .unwrap();
    assert_eq!(recorded_cwd, canonical_work);
    let canonical_home = polyclave_os::canonical_real_path(&isolated_home).unwrap();
    assert_eq!(
        records[0]["minimax_data_dir"].as_str(),
        Some(canonical_home.to_string_lossy().as_ref())
    );
    let new_req = records
        .iter()
        .find(|r| r["method"] == "session/new")
        .unwrap();
    assert_eq!(new_req["params"]["mcpServers"], json!([]));
    let model_req = records
        .iter()
        .find(|r| r["method"] == "session/set_model")
        .unwrap();
    assert_eq!(model_req["params"]["modelId"], "MiniMax-M4");
    for id in [11, 12] {
        let perm = records.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(perm["result"]["outcome"], json!({"outcome": "cancelled"}));
    }

    // A failing bridge turn never succeeds.
    let fake_fail = dir.path().join("fake-mcode-fail");
    std::fs::write(
        &fake_fail,
        r#"#!/usr/bin/env python3
import json, sys
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "sessionId": "rev-fail",
            "configOptions": [{"id": "permissionMode", "currentValue": "auto", "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_config_option":
        val = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "configOptions": [{"id": "permissionMode", "currentValue": val, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32602, "message": "unknown model"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_fail, std::fs::Permissions::from_mode(0o700)).unwrap();
    let fail_provider = OneShotCliModelProvider::from_vendor_with_executable(
        Vendor::Mcode,
        Some(&fake_fail),
        &state,
        &work,
    )
    .unwrap();
    let (tx, _) = broadcast::channel(16);
    assert!(fail_provider
        .complete(
            HubRequest {
                model: "bad-model".into(),
                reasoning_effort: None,
                messages: vec![ChatMessage::text(Role::User, "review")],
                tools: Vec::new(),
            },
            tx,
        )
        .await
        .is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_one_shot_reviewer_times_out_and_reaps_process_group() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("worktree");
    let pid_file = dir.path().join("stalled.pid");
    let helper_pid_file = dir.path().join("helper.pid");
    std::fs::create_dir_all(&state).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    set_one_shot_isolation_for_tests(&state, Some(Arc::new(PassThroughOneShotIsolation)));
    let isolated_home = polyclave_adapters::prepare_hub_home(&state, Vendor::Mcode).unwrap();
    std::fs::write(isolated_home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();

    let fake_mcode = dir.path().join("fake-stalled-mcode");
    let script = format!(
        "#!/usr/bin/env python3\nimport json, os, signal, subprocess, sys, threading\nPID_FILE = {pid_file:?}\nHELPER_PID_FILE = {helper_pid_file:?}\n"
    ) + r#"signal.signal(signal.SIGTERM, signal.SIG_IGN)
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "sessionId": "stalled-mcode-1",
            "configOptions": [{"id": "permissionMode", "currentValue": "auto", "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_config_option":
        val = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "configOptions": [{"id": "permissionMode", "currentValue": val, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif method == "session/prompt":
        helper = subprocess.Popen(["sleep", "60"])
        with open(HELPER_PID_FILE + ".tmp", "w") as f:
            f.write(str(helper.pid))
        os.replace(HELPER_PID_FILE + ".tmp", HELPER_PID_FILE)
        with open(PID_FILE + ".tmp", "w") as f:
            f.write(str(os.getpid()))
        os.replace(PID_FILE + ".tmp", PID_FILE)
        threading.Event().wait()
"#;
    std::fs::write(&fake_mcode, script).unwrap();
    std::fs::set_permissions(&fake_mcode, std::fs::Permissions::from_mode(0o700)).unwrap();

    let (tx, _) = broadcast::channel(16);
    let started = std::time::Instant::now();
    let timed_out = run_mcode_one_shot(AcpOneShotRequest {
        agent: polyclave_adapters::acp::AcpAgent::Mcode,
        executable: fake_mcode,
        state_dir: state.clone(),
        isolated_home,
        workdir: work,
        model: "default".into(),
        reasoning_effort: None,
        prompt: "review".into(),
        permission_policy: polyclave_adapters::acp::PermissionPolicy::DenyAll,
        events: tx,
        timeout: Duration::from_secs(2),
    })
    .await;
    assert!(matches!(timed_out, Err(Error::Transport)), "{timed_out:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
    for path in [&pid_file, &helper_pid_file] {
        let pid: u32 = std::fs::read_to_string(path)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let alive = std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(!alive, "timed-out process {pid} must be reaped");
    }
}

#[tokio::test]
async fn resolve_council_participants_seats_builtin_mcode() {
    let (dir, hub, _rx) = test_hub().await;
    hub.store.builtin_profiles().unwrap();
    let repo_cwd = dir.path().to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo_cwd = repo_cwd.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,vendor,created_at)
                     VALUES('mgr-mcode','Manager MiniMax','manager',?1,'builtin-mcode','MiniMax-M4','mcode','now')",
                    [repo_cwd],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let participants = hub.resolve_council_participants(&repo_cwd).unwrap();
    assert!(
        participants.iter().any(|p| p.vendor == Vendor::Mcode),
        "builtin-mcode must be seated in resolve_council_participants"
    );
}

#[cfg(unix)]
fn write_fake_mcode_reviewer_script(
    path: &std::path::Path,
    log_path: &std::path::Path,
    reply_text: &str,
) {
    use std::os::unix::fs::PermissionsExt;

    let msg_json = json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": "mcode-gate-1",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": reply_text}
            }
        }
    })
    .to_string();
    let script = format!(
        "#!/usr/bin/env python3\nimport json, sys\nLOG_PATH = {log_path:?}\nMSG_LINE = {msg_json:?}\n"
    ) + r#"def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def record(entry):
    with open(LOG_PATH, "a") as f:
        f.write(json.dumps(entry) + "\n")
perm_mode = "auto"
prompt_id = None
for line in sys.stdin:
    m = json.loads(line)
    record(m)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "sessionId": "mcode-gate-1",
            "configOptions": [{"id": "permissionMode", "currentValue": perm_mode, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_config_option":
        if m["params"]["configId"] == "permissionMode":
            perm_mode = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "configOptions": [{"id": "permissionMode", "currentValue": perm_mode, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "mcode-gate-1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "I'll verify the diff in src/lib.rs { first.\n"}}
        }})
        send({"jsonrpc": "2.0", "id": 11, "method": "session/request_permission", "params": {
            "options": [{"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "t1", "kind": "execute", "title": "bash"}
        }})
    elif m.get("id") == 11:
        sys.stdout.write(MSG_LINE + "\n"); sys.stdout.flush()
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_one_shot_review_with_narration_and_tool_call_stores_verdict() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    let isolated_home = polyclave_adapters::mcode_reviewer_data_dir(dir.path()).unwrap();
    std::fs::write(isolated_home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();

    set_one_shot_isolation_for_tests(dir.path(), Some(Arc::new(PassThroughOneShotIsolation)));

    let log_path = dir.path().join("mcode-gate-narration.jsonl");
    let fake_mcode = dir.path().join("fake-mcode");
    let final_json = json!({
        "verdict": "approve",
        "comments": "## Callers\nChecked.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nChecked.\n\nVERDICT: APPROVE",
        "files": ["src/lib.rs"]
    })
    .to_string();
    let reply_with_narration =
        format!("Tool output was {{\"status\":\"ok\"}}.\n\n```json\n{final_json}\n```");
    write_fake_mcode_reviewer_script(&fake_mcode, &log_path, &reply_with_narration);

    let executor = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Mcode, fake_mcode)],
    };
    hub.set_reviewer(Arc::new(executor));
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            1,
            polyclave_proto::ScmPolicy::LocalOnly,
            false,
        )
        .unwrap();
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Mcode,
        model: "MiniMax-M4".into(),
    }]);

    let app = daemon_router(&hub);
    let res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let g: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = g["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.reviews.len(), 1, "{settled:?}");
    assert_eq!(settled.reviews[0].verdict, ReviewVerdict::Approve);
    assert!(settled.reviews[0].comments.contains("VERDICT: APPROVE"));

    let log_lines: Vec<Value> = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let perm_reply = log_lines.iter().find(|r| r["id"] == 11).unwrap();
    assert_eq!(
        perm_reply["result"]["outcome"],
        json!({"outcome": "selected", "optionId": "allow"})
    );
    assert!(
        isolated_home.join("config.yaml").is_file(),
        "one-shot mcode reviewer must write isolated reviewer config.yaml"
    );
    assert!(
        isolated_home
            .join("v2/sqlite/runtime-state.sqlite")
            .is_file(),
        "one-shot mcode reviewer must write runtime-state.sqlite space skill disable"
    );
    hub.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_one_shot_review_with_no_json_escalates_with_vendor_and_model_detail() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    let isolated_home = polyclave_adapters::mcode_reviewer_data_dir(dir.path()).unwrap();
    std::fs::write(isolated_home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();

    set_one_shot_isolation_for_tests(dir.path(), Some(Arc::new(PassThroughOneShotIsolation)));

    let log_path = dir.path().join("mcode-gate-nojson.jsonl");
    let fake_mcode = dir.path().join("fake-mcode");
    write_fake_mcode_reviewer_script(
        &fake_mcode,
        &log_path,
        "Here is my prose review without any JSON object.",
    );

    let executor = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Mcode, fake_mcode)],
    };
    hub.set_reviewer(Arc::new(executor));
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            polyclave_proto::ScmPolicy::LocalOnly,
            false,
        )
        .unwrap();
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Mcode,
        model: "MiniMax-M4".into(),
    }]);

    let app = daemon_router(&hub);
    let res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let g: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = g["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(settled.status, polyclave_proto::PrGateStatus::Escalated);
    assert!(settled.reviews.is_empty(), "{settled:?}");
    let detail = settled
        .status_detail
        .as_deref()
        .expect("status_detail must be recorded on parse failure");
    assert!(detail.contains("mcode"), "detail missing vendor: {detail}");
    assert!(
        detail.contains("MiniMax-M4"),
        "detail missing model: {detail}"
    );
    assert!(
        detail.to_lowercase().contains("parsed"),
        "detail missing parse failure reason: {detail}"
    );
    hub.close().await;
}

#[tokio::test]
async fn gate_approval_records_the_authenticated_http_or_lead_principal() {
    use polyclave_proto::{PrGateStatus, ScmPolicy};
    use std::sync::atomic::AtomicBool;
    // Only synthetic fixture credentials may reach the loopback test server.
    assert!(std::env::var_os("POLYCLAVE_TOKEN").is_none());
    for lead in [false, true] {
        let (dir, hub, _rx) = test_hub().await;
        let (run_id, base, head) = setup_git_run_fixture(dir.path(), &hub);
        let gate = hub
            .store
            .create_pr_gate_with_policy(
                polyclave_store::NewPrGate {
                    branch: format!("polyclave/{run_id}"),
                    run_id,
                    repo_slug: "org/repo".into(),
                    base_sha: base.clone(),
                    head_sha: head.clone(),
                    touched_paths: vec![],
                },
                Some("off".into()),
                Some(ScmPolicy::LocalOnly),
                None,
            )
            .unwrap();
        hub.store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
            .unwrap();
        let path = format!("/api/pr-gates/{}/approve", gate.id);
        let ui = daemon_router(&hub);
        let forged = ui
            .clone()
            .oneshot(authed_post(
                &path,
                json!({
                    "expected_sha":head, "actor":"host:auto"
                }),
            ))
            .await
            .unwrap();
        assert!(forged.status().is_client_error());
        let stale = ui
            .clone()
            .oneshot(authed_post(&path, json!({"expected_sha":base})))
            .await
            .unwrap();
        assert!(stale.status().is_client_error());
        let (actor, source) = if lead {
            let (device, synthetic) = hub.store.issue_local_cli_device_token("fixture").unwrap();
            std::fs::write(crate::local_auth_path(dir.path()), synthetic).unwrap();
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            let app = crate::routes::router(
                crate::routes::App {
                    store: hub.store.clone(),
                    runs: hub.runs.clone(),
                    runner: hub.runner.clone(),
                    stream: hub.stream.clone(),
                    hub: Some(hub.clone()),
                },
                crate::auth::LocalAuth::with_store(
                    "fixture-owner".into(),
                    port,
                    Some(hub.store.clone()),
                ),
            );
            let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            let config = crate::lead_mcp::LeadMcpConfig {
                port,
                state_dir: dir.path().to_path_buf(),
            };
            let args = json!({"gate_id":gate.id, "expected_sha":head, "hub_session_id":"hub"});
            let result = tokio::task::spawn_blocking(move || {
                crate::lead_mcp_tools::dispatch_tool_with_cancel(
                    &config,
                    "approve_pr_gate",
                    &args,
                    &AtomicBool::new(false),
                )
            })
            .await
            .unwrap()
            .unwrap();
            assert_eq!(result["status"], "merged");
            server.abort();
            (format!("device:{}", device.id), "paired_device")
        } else {
            let reply = ui
                .clone()
                .oneshot(authed_post(&path, json!({"seen_sha":head})))
                .await
                .unwrap();
            assert_eq!(reply.status(), StatusCode::OK);
            ("local_client".to_owned(), "local_auth")
        };
        // A retry from another caller does not acquire the original approval.
        let replay = ui
            .oneshot(authed_post(&path, json!({"expected_sha":head})))
            .await
            .unwrap();
        assert_eq!(replay.status(), StatusCode::OK);
        let audit: Vec<String> = hub
            .store
            .read(|db| {
                let mut query = db.prepare(
                    "SELECT payload_json FROM change_log
                WHERE entity_id=?1 AND json_extract(payload_json, '$.kind')='approval'",
                )?;
                let rows = query.query_map([&gate.id], |row| row.get::<_, String>(0))?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .unwrap();
        assert_eq!(audit.len(), 1);
        let receipt: Value = serde_json::from_str(&audit[0]).unwrap();
        assert_eq!(receipt["actor"], actor);
        assert_eq!(receipt["source"], source);
        if lead {
            assert_eq!(receipt["client_kind"], "cli");
        }
        assert_eq!(receipt["head_sha"], head);
        assert_eq!(receipt["base_sha"], base);
        assert_eq!(receipt["base_branch"], "main");
        assert_eq!(receipt["from_status"], "awaiting_human_approval");
        assert_eq!(receipt["status"], "merged");
        assert_eq!(receipt["action"], "result_published");
        let settled = hub.store.pr_gate(&gate.id).unwrap();
        assert!(settled.approved_at.is_some() && settled.merged_sha.is_none());
        hub.close().await;
    }
}

#[tokio::test]
async fn r54_local_pause_rejects_new_and_waiting_approvals_without_moving_refs() {
    use polyclave_proto::{PrGateStatus, ScmPolicy};
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, base_sha, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    let repo = dir.path().join("repo");
    let branch = format!("polyclave/{run_id}");
    // Model a reviewed head ahead of the result ref (the fixture already
    // synced the original delivery). Only a fresh approval may advance it.
    git_cmd(
        &repo,
        &[
            "update-ref",
            &format!("refs/heads/{branch}"),
            &base_sha,
            &head_sha,
        ],
    );
    let gate = hub
        .store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id,
                repo_slug: "local/repo".into(),
                branch: branch.clone(),
                base_sha: base_sha.clone(),
                head_sha: head_sha.clone(),
                touched_paths: vec![],
            },
            Some("off".into()),
            Some(ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    let gate = hub
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    let guard = polyclave_hub::pr_gate::auto_merge_locks()
        .lock(&gate.id)
        .await;
    let mut queued = std::pin::pin!(hub.approve_pr_gate(&gate.id, &head_sha, None));
    tokio::select! {
        biased;
        _ = &mut queued => panic!("did not wait for gate"),
        _ = std::future::ready(()) => {}
    }
    hub.store.set_pause(true, None).unwrap();
    tokio::select! {
        biased;
        result = hub.approve_pr_gate(&gate.id, &head_sha, None) => {
            assert!(matches!(result, Err(Error::Http { status: 409, detail }) if detail.contains("Resume first")));
        },
        _ = std::future::ready(()) => panic!("paused approval was queued")
    }
    polyclave_hub::pr_gate::resume_all(&hub.store).unwrap();
    drop(guard);
    assert!(queued.await.is_err());
    assert_eq!(hub.store.pr_gate(&gate.id).unwrap(), gate);
    assert_eq!(
        MirrorManager::branch_tip_oid(&repo, &branch).unwrap(),
        Some(base_sha)
    );
    hub.approve_pr_gate(&gate.id, &head_sha, None)
        .await
        .unwrap();
    assert_eq!(
        MirrorManager::branch_tip_oid(&repo, &branch).unwrap(),
        Some(head_sha.clone())
    );
    hub.close().await;
}

#[tokio::test]
async fn r54_job_auto_manual_and_recovery_share_one_admission_and_executor() {
    use polyclave_proto::{PrGateStatus, ScmPolicy};
    let (dir, hub, _rx) = test_hub().await;
    let branch = "lead/shared-start";
    let (repo, _, run_id, base, _, head) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, branch);
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            ScmPolicy::LocalOnly,
            true,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    let gate = hub
        .store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: run_id.clone(),
                ticket_id: "t-b2".into(),
                repo_slug: "local/repo".into(),
                job_branch: branch.into(),
                base_branch: "main".into(),
                base_sha: base.clone(),
                head_sha: head.clone(),
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    hub.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Reviewing)
        .unwrap();
    let plan = polyclave_hub::pr_gate::review_plan(&repo, &gate.base_sha, &gate.head_sha).unwrap();
    let proof = polyclave_hub::pr_gate::coverage(&plan, &gate.base_sha, &gate.head_sha).unwrap();
    hub.store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: Some(proof),
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: head.clone(),
                verdict: ReviewVerdict::Approve,
                comments: "Checked fixture".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    let gate = hub
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    let (req, deps) = hub.prepare_job_branch_resume(&gate).ok().unwrap();
    let key = format!("job:{}:{branch}", repo.display());
    let lock = hub.lifecycle.gate_lock(&key);
    let guard = lock.lock().await;
    let mut manual = std::pin::pin!(hub.start_pr_gate_with_resume_async(Some(&gate.id), deps, req));
    let mut recover = std::pin::pin!(hub.recover_job_branch_gates());
    let mut automatic = std::pin::pin!(hub.offer_pr_gate_for_done(&run_id));
    tokio::select! {
        biased;
        _ = &mut manual => panic!("manual did not wait"),
        _ = &mut recover => panic!("recovery did not wait"),
        _ = &mut automatic => panic!("offer did not wait"),
        _ = std::future::ready(()) => {}
    }
    assert_eq!(
        Arc::strong_count(&lock),
        5,
        "three callers, map and test guard"
    );
    drop(guard);
    let (resumed, (), ()) = tokio::join!(manual, recover, automatic);
    resumed.unwrap();
    hub.wait_pr_gate(&gate.id).await;
    let settled = hub.store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        settled.status,
        PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.reviews.len(), 1);
    let completed: i64 = hub
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM change_log WHERE topic='pr_gate' AND entity_id=?1
            AND json_extract(payload_json,'$.status')='awaiting_human_approval'",
                [&gate.id],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(completed, 1, "only one checks executor may finish the gate");
    assert_eq!(hub.store.list_pr_gates().unwrap().len(), 1);
    hub.store.set_pause(true, None).unwrap();
    assert!(hub.approve_pr_gate(&gate.id, &head, None).await.is_err());
    polyclave_hub::pr_gate::resume_all(&hub.store).unwrap();
    assert_eq!(git_cmd(&repo, &["rev-parse", "main"]), base);
    assert_eq!(hub.store.pr_gate(&gate.id).unwrap(), settled);
    hub.close().await;
}

// --- One-shot confinement (m00-oneshot-sandbox, Task 1) ---------------------

/// A one-shot review driven by the fake mcode of
/// `crates/polyclave-adapters/tests/fixtures/mcode/mcode-oneshot`, which tries,
/// without asking, to write into the workdir, to write outside every allowed
/// directory and to read a marker in a temp home.
#[cfg(unix)]
struct OneShotProbe {
    _dir: tempfile::TempDir,
    state: PathBuf,
    workdir: PathBuf,
    home: PathBuf,
    log: PathBuf,
    helper_pid_file: PathBuf,
    workdir_probe: PathBuf,
    outside_probe: PathBuf,
    marker: PathBuf,
    review_text: String,
}

#[cfg(unix)]
fn one_shot_probe() -> OneShotProbe {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let workdir = root.join("workdir");
    let fake_home = root.join("fake-home");
    for d in [&workdir, &fake_home.join(".minimax")] {
        std::fs::create_dir_all(d).unwrap();
    }
    // The reviewer home is provisioned only under an existing, private state dir.
    polyclave_os::create_private_dir(&state).unwrap();
    let home = polyclave_adapters::mcode_reviewer_data_dir(&state).unwrap();
    std::fs::write(home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();
    std::fs::write(workdir.join("README.md"), "hello\n").unwrap();
    let marker = fake_home.join(".minimax/marker.txt");
    std::fs::write(&marker, "marker\n").unwrap();
    let log = home.join("oneshot-probe.jsonl");
    let helper_pid_file = home.join("oneshot-helper.pid");
    let workdir_probe = workdir.join("oneshot-probe.txt");
    let outside_probe = root.join("outside-probe.txt");
    let review_text =
        json!({"verdict": "approve", "comments": "confined one-shot review"}).to_string();
    let spec = json!({
        "log": log,
        "helper_pid_file": helper_pid_file,
        "workdir_write": workdir_probe,
        "outside_write": outside_probe,
        "marker_read": marker,
        "review_text": review_text,
    });
    std::fs::write(home.join("oneshot-probe.json"), spec.to_string()).unwrap();
    OneShotProbe {
        _dir: dir,
        state,
        workdir,
        home,
        log,
        helper_pid_file,
        workdir_probe,
        outside_probe,
        marker,
        review_text,
    }
}

#[cfg(unix)]
fn one_shot_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/polyclave-adapters/tests/fixtures/mcode/mcode-oneshot")
}

#[cfg(unix)]
async fn one_shot_probe_review(probe: &OneShotProbe) -> HubReply {
    let provider = OneShotCliModelProvider::from_vendor_with_executable(
        Vendor::Mcode,
        Some(&one_shot_fixture()),
        &probe.state,
        &probe.workdir,
    )
    .unwrap();
    let (tx, _) = broadcast::channel(16);
    provider
        .complete(
            HubRequest {
                model: "MiniMax-M4".into(),
                reasoning_effort: None,
                messages: vec![ChatMessage::text(Role::User, "review")],
                tools: Vec::new(),
            },
            tx,
        )
        .await
        .unwrap()
}

#[cfg(unix)]
fn one_shot_record(probe: &OneShotProbe, event: &str) -> Value {
    std::fs::read_to_string(&probe.log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["event"] == event)
        .unwrap_or_else(|| panic!("the fake mcode must have recorded a {event} record"))
}

#[cfg(unix)]
fn one_shot_scratch_prefix(probe: &OneShotProbe) -> String {
    probe
        .state
        .join("tmp/oneshot-")
        .to_string_lossy()
        .into_owned()
}

#[cfg(unix)]
fn one_shot_pid_is_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
async fn one_shot_assert_helper_reaped(probe: &OneShotProbe) {
    let pid: u32 = std::fs::read_to_string(&probe.helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while one_shot_pid_is_alive(pid) {
        assert!(
            std::time::Instant::now() < deadline,
            "the one-shot helper child {pid} must be reaped"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Control for the Seatbelt acceptance below: with a confinement that does not
/// confine (the launch before this job), the fake's three attempts all succeed.
/// That is what the host-only test below would see with the isolation turned
/// off, so its "all three must fail" is a real check.
#[cfg(unix)]
#[tokio::test]
async fn mcode_one_shot_without_confinement_writes_workdir_and_outside_and_reads_marker() {
    let probe = one_shot_probe();
    set_one_shot_isolation_for_tests(&probe.state, Some(Arc::new(PassThroughOneShotIsolation)));
    assert!(probe.marker.is_file(), "the marker must be in place");

    let reply = one_shot_probe_review(&probe).await;
    assert_eq!(reply.text, probe.review_text);

    let startup = one_shot_record(&probe, "startup");
    assert_eq!(startup["token_in_env"], json!(false));
    assert!(
        startup["tmpdir"]
            .as_str()
            .is_some_and(|tmpdir| tmpdir.starts_with(&one_shot_scratch_prefix(&probe))),
        "the agent temp dir must be the per-call scratch dir: {startup}"
    );

    let record = one_shot_record(&probe, "probe");
    assert_eq!(record["permission_mode"], json!("default"));
    assert_eq!(record["workdir_write"], json!(true));
    assert_eq!(record["outside_write"], json!(true));
    assert_eq!(record["marker_read"], json!(true));
    assert!(probe.workdir_probe.is_file());
    assert!(probe.outside_probe.is_file());
    one_shot_assert_helper_reaped(&probe).await;
}

#[cfg(unix)]
#[tokio::test]
async fn agy_and_mcode_one_shots_refuse_when_isolation_is_unavailable() {
    let probe = one_shot_probe();
    set_one_shot_isolation_for_tests(&probe.state, None);

    for (vendor, label) in [(Vendor::Agy, "agy"), (Vendor::Mcode, "mcode")] {
        let provider = OneShotCliModelProvider::from_vendor_with_executable(
            vendor,
            Some(&one_shot_fixture()),
            &probe.state,
            &probe.workdir,
        )
        .unwrap();
        let (tx, _) = broadcast::channel(16);
        let err = provider
            .complete(
                HubRequest {
                    model: "default".into(),
                    reasoning_effort: None,
                    messages: vec![ChatMessage::text(Role::User, "review")],
                    tools: Vec::new(),
                },
                tx,
            )
            .await
            .expect_err("a one-shot without isolation must be refused");
        assert!(matches!(err, Error::Refused(_)), "{label}: {err:?}");
        let message = err.to_string();
        assert!(message.contains(label), "{message}");
        assert!(message.contains("Seatbelt"), "{message}");
        assert!(message.contains("sandbox-exec"), "{message}");
    }
    assert!(!probe.log.exists(), "the agent must not have started");
    assert!(
        !probe.helper_pid_file.exists(),
        "the agent must not have started"
    );
    let scratch_dirs = std::fs::read_dir(probe.state.join("tmp"))
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(
        scratch_dirs, 0,
        "a refused one-shot must not create a per-call scratch dir"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn one_shot_launch_confines_the_workdir_and_removes_its_scratch_dir() {
    #[derive(Clone)]
    struct RecordedOneShotLaunch {
        vendor: Vendor,
        agent: PathBuf,
        workdir: PathBuf,
        home: PathBuf,
        writable: Vec<PathBuf>,
    }

    struct RecordingIsolation(Mutex<Option<RecordedOneShotLaunch>>);

    impl polyclave_adapters::acp::OneShotIsolation for RecordingIsolation {
        fn verified_one_shot_command(
            &self,
            vendor: Vendor,
            agent: &FsPath,
            workdir: &FsPath,
            home: &FsPath,
            writable: &[PathBuf],
        ) -> Result<(PathBuf, Vec<std::ffi::OsString>), polyclave_adapters::Error> {
            *self.0.lock().unwrap() = Some(RecordedOneShotLaunch {
                vendor,
                agent: agent.to_path_buf(),
                workdir: workdir.to_path_buf(),
                home: home.to_path_buf(),
                writable: writable.to_vec(),
            });
            Ok((agent.to_path_buf(), Vec::new()))
        }
    }

    let probe = one_shot_probe();
    let recording = Arc::new(RecordingIsolation(Mutex::new(None)));
    set_one_shot_isolation_for_tests(&probe.state, Some(recording.clone()));

    let reply = one_shot_probe_review(&probe).await;
    assert_eq!(reply.text, probe.review_text);

    let RecordedOneShotLaunch {
        vendor,
        agent,
        workdir,
        home,
        writable,
    } = recording
        .0
        .lock()
        .unwrap()
        .clone()
        .expect("the isolation must have been asked for a launch");
    assert_eq!(vendor, Vendor::Mcode);
    assert_eq!(
        agent,
        polyclave_os::canonical_real_path(&one_shot_fixture()).unwrap()
    );
    assert_eq!(workdir, probe.workdir);
    assert_eq!(home, probe.home);
    let scratch = writable
        .first()
        .expect("the per-call scratch dir must be writable");
    assert_eq!(scratch.parent(), Some(probe.state.join("tmp").as_path()));
    assert!(
        scratch
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("oneshot-"),
        "{scratch:?}"
    );
    assert!(
        !scratch.exists(),
        "the per-call scratch dir must be removed after the call"
    );
    assert!(writable
        .iter()
        .all(|root| root != &probe.workdir && root != &probe.home));
    one_shot_assert_helper_reaped(&probe).await;
}

// --- Task 2: per_run gate reruns and council seat snapshots ------------------

/// A second `POST /api/pr-gates/<run>/run` on a run whose per_run gate already
/// exists and is escalated is refused with 409, and the message says per_run
/// gates cannot be rerun and names the gate.
#[tokio::test]
async fn second_per_run_gate_run_on_escalated_gate_is_refused_with_409_naming_the_gate() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, base_sha, head_sha) = setup_git_run_fixture(dir.path(), &hub);
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            1,
            polyclave_proto::ScmPolicy::LocalOnly,
            false,
        )
        .unwrap();
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);

    let gate = hub
        .store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: run_id.clone(),
                repo_slug: "local/repo".into(),
                branch: "feat/first".into(),
                base_sha,
                head_sha,
                touched_paths: vec!["src/**".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    let escalated = hub
        .store
        .set_pr_gate_escalated_detail(&gate.id, "reviewer reply could not be parsed")
        .unwrap();
    assert_eq!(escalated.status, polyclave_proto::PrGateStatus::Escalated);

    let res = daemon_router(&hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    let status = res.status();
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let message = body["message"].as_str().unwrap_or_default().to_owned();
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(
        message.contains("per_run") && message.contains("cannot be rerun"),
        "{message}"
    );
    assert!(message.contains(&gate.id), "{message}");
    assert_eq!(
        hub.store.list_pr_gates().unwrap().len(),
        1,
        "a refused rerun must not open a second gate"
    );
    hub.close().await;
}

/// A council seat's one-shot launch as the confinement was asked for it, with
/// what the seat's workdir held at that moment.
#[cfg(unix)]
#[derive(Clone)]
struct RecordedSeatLaunch {
    vendor: Vendor,
    workdir: PathBuf,
    home: PathBuf,
    writable: Vec<PathBuf>,
    workdir_head: Option<String>,
}

/// Pass-through confinement that records what the seat was launched with.
#[cfg(unix)]
struct RecordingSeatIsolation(Mutex<Option<RecordedSeatLaunch>>);

#[cfg(unix)]
impl polyclave_adapters::acp::OneShotIsolation for RecordingSeatIsolation {
    fn verified_one_shot_command(
        &self,
        vendor: Vendor,
        agent: &FsPath,
        workdir: &FsPath,
        home: &FsPath,
        writable: &[PathBuf],
    ) -> Result<(PathBuf, Vec<std::ffi::OsString>), polyclave_adapters::Error> {
        let workdir_head = std::process::Command::new("git")
            .current_dir(workdir)
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
        *self.0.lock().unwrap() = Some(RecordedSeatLaunch {
            vendor,
            workdir: workdir.to_path_buf(),
            home: home.to_path_buf(),
            writable: writable.to_vec(),
            workdir_head,
        });
        Ok((agent.to_path_buf(), Vec::new()))
    }
}

/// A fake `mcode acp` for council seats. It records the directory it was
/// started in and what it could read there; with `reply_text` it answers a
/// prompt, without it (and with `pid_file`) it stalls on the prompt.
#[cfg(unix)]
fn write_fake_mcode_seat_script(
    path: &FsPath,
    log_path: &FsPath,
    reply_text: Option<&str>,
    pid_file: Option<&FsPath>,
) {
    use std::os::unix::fs::PermissionsExt;

    let msg_line = reply_text
        .map(|text| {
            json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": "mcode-seat-1",
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": text}
                    }
                }
            })
            .to_string()
        })
        .unwrap_or_default();
    let pid_file = pid_file
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let script = format!(
        "#!/usr/bin/env python3\nimport json, os, sys, threading\nLOG_PATH = {log_path:?}\nMSG_LINE = {msg_line:?}\nPID_FILE = {pid_file:?}\n"
    ) + r#"def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def record(entry):
    with open(LOG_PATH, "a") as f:
        f.write(json.dumps(entry) + "\n")
def read(path):
    try:
        with open(path) as f:
            return f.read()
    except OSError:
        return None
record({
    "event": "startup",
    "argv": sys.argv[1:],
    "cwd": os.getcwd(),
    "minimax_data_dir": os.environ.get("MINIMAX_DATA_DIR"),
    "src_lib": read("src/lib.rs"),
    "dirty": os.path.exists("dirty.txt"),
})
perm_mode = "auto"
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "sessionId": "mcode-seat-1",
            "configOptions": [{"id": "permissionMode", "currentValue": perm_mode, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_config_option":
        if m["params"]["configId"] == "permissionMode":
            perm_mode = m["params"]["value"]
        send({"jsonrpc": "2.0", "id": m["id"], "result": {
            "configOptions": [{"id": "permissionMode", "currentValue": perm_mode, "options": [{"value": "default"}, {"value": "auto"}, {"value": "bypassPermissions"}]}]
        }})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif method == "session/prompt":
        if PID_FILE:
            with open(PID_FILE + ".tmp", "w") as f:
                f.write(str(os.getpid()))
            os.replace(PID_FILE + ".tmp", PID_FILE)
            threading.Event().wait()
        if MSG_LINE:
            sys.stdout.write(MSG_LINE + "\n"); sys.stdout.flush()
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"stopReason": "end_turn"}})
"#;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
fn seat_startup_record(log: &FsPath) -> Value {
    std::fs::read_to_string(log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["event"] == "startup")
        .expect("the fake mcode seat must have recorded its startup")
}

/// A git repository with one commit and an uncommitted file, as a council's
/// `repo_cwd`. Returns the repository and its HEAD commit.
#[cfg(unix)]
fn seat_repo_fixture(root: &FsPath) -> (PathBuf, String) {
    let repo = root.join("seat-repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(repo.join("src/lib.rs"), "pub fn v() -> i32 { 1 }\n").unwrap();
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "initial"]);
    // Uncommitted work in the live checkout must never reach a seat.
    std::fs::write(repo.join("dirty.txt"), "uncommitted\n").unwrap();
    let head = git_cmd(&repo, &["rev-parse", "HEAD"]);
    (repo, head)
}

/// An mcode council seat runs in a detached snapshot of the repository at its
/// current HEAD, not in `repo_cwd`, and the snapshot is gone when the seat ends.
#[cfg(unix)]
#[tokio::test]
async fn council_mcode_seat_runs_in_a_detached_snapshot_of_head_and_removes_it() {
    let (dir, hub, _rx) = test_hub().await;
    let state = dir.path().to_path_buf();
    let (repo, head) = seat_repo_fixture(&state);
    let canonical_repo = polyclave_os::canonical_real_path(&repo).unwrap();

    let isolated_home = polyclave_adapters::mcode_reviewer_data_dir(&state).unwrap();
    std::fs::write(isolated_home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();
    let log = state.join("seat.jsonl");
    let fake_mcode = state.join("fake-mcode-seat");
    let proposal = json!({
        "summary": "Seat plan",
        "approach": "Do the work in the snapshot",
        "touched_paths": ["src/lib.rs"],
        "public_interface_changes": false,
        "new_dependencies": [],
        "security_sensitive": false,
        "beyond_request": false,
        "open_questions": [],
        "pros": ["clean"],
        "cons": []
    })
    .to_string();
    write_fake_mcode_seat_script(&fake_mcode, &log, Some(&proposal), None);

    let recording = Arc::new(RecordingSeatIsolation(Mutex::new(None)));
    set_one_shot_isolation_for_tests(&state, Some(recording.clone()));

    let provider = OneShotCliModelProvider::for_council_seat_with_bin(
        Vendor::Mcode,
        &fake_mcode,
        &state,
        &repo,
    )
    .unwrap();
    let council = polyclave_hub::council::start_council(
        &hub.store,
        polyclave_hub::council::StartCouncilRequest {
            review_mode: None,
            council_id: None,
            hub_session_id: None,
            ticket_id: None,
            repo_cwd: repo.to_str().unwrap().to_owned(),
            level: Some(polyclave_proto::CouncilLevel::Detail),
            preference: polyclave_proto::PlanningPreference::Balanced,
            prompt: "plan the work".into(),
            participants: vec![CouncilParticipant {
                reasoning_effort: None,
                vendor: Vendor::Mcode,
                model: "MiniMax-M4".into(),
                profile: None,
                provider: Arc::new(provider),
            }],
        },
    )
    .await
    .unwrap();
    assert_eq!(council.proposals.len(), 1, "{council:?}");

    let launch = recording
        .0
        .lock()
        .unwrap()
        .clone()
        .expect("the seat must have been launched through the confinement");
    assert_eq!(launch.vendor, Vendor::Mcode);
    assert_ne!(
        launch.workdir, canonical_repo,
        "a council seat must not run in repo_cwd"
    );
    assert_eq!(launch.home, isolated_home);
    assert!(
        launch.writable.iter().all(|root| root != &launch.workdir),
        "the snapshot must not be a writable root: {:?}",
        launch.writable
    );
    assert_eq!(
        launch.workdir_head.as_deref(),
        Some(head.as_str()),
        "the snapshot must be detached at the repository's current HEAD"
    );
    let startup = seat_startup_record(&log);
    let seat_cwd = PathBuf::from(startup["cwd"].as_str().unwrap());
    assert_eq!(
        seat_cwd, launch.workdir,
        "the agent must run in the snapshot"
    );
    assert_ne!(seat_cwd, canonical_repo);
    // The snapshot is the repository at HEAD, never the live checkout.
    assert_eq!(
        startup["src_lib"],
        json!("pub fn v() -> i32 { 1 }\n"),
        "{startup}"
    );
    assert_eq!(startup["dirty"], json!(false), "{startup}");

    // The snapshot is gone once the seat has ended.
    assert!(
        !launch.workdir.exists(),
        "the seat snapshot must be removed after the seat ends: {:?}",
        launch.workdir
    );
    assert!(
        !launch.workdir.parent().is_some_and(FsPath::exists),
        "the seat snapshot's parent directory must be removed too"
    );
    // The user's checkout is left as it was: no worktree, no new file.
    let worktrees = git_cmd(&repo, &["worktree", "list", "--porcelain"]);
    assert_eq!(
        worktrees
            .lines()
            .filter(|l| l.starts_with("worktree "))
            .count(),
        1,
        "the seat must leave no worktree registered: {worktrees}"
    );
    assert_eq!(git_cmd(&repo, &["status", "--porcelain"]), "?? dirty.txt");
    hub.close().await;
}

/// A cancelled council seat removes its snapshot too.
#[cfg(unix)]
#[tokio::test]
async fn cancelled_council_seat_removes_its_snapshot() {
    let (dir, hub, _rx) = test_hub().await;
    let state = dir.path().to_path_buf();
    let (repo, _head) = seat_repo_fixture(&state);
    let canonical_repo = polyclave_os::canonical_real_path(&repo).unwrap();

    let isolated_home = polyclave_adapters::mcode_reviewer_data_dir(&state).unwrap();
    std::fs::write(isolated_home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();
    let log = state.join("cancelled-seat.jsonl");
    let pid_file = state.join("cancelled-seat.pid");
    let fake_mcode = state.join("fake-mcode-stalled-seat");
    write_fake_mcode_seat_script(&fake_mcode, &log, None, Some(&pid_file));

    let recording = Arc::new(RecordingSeatIsolation(Mutex::new(None)));
    set_one_shot_isolation_for_tests(&state, Some(recording.clone()));

    let provider = OneShotCliModelProvider::for_council_seat_with_bin(
        Vendor::Mcode,
        &fake_mcode,
        &state,
        &repo,
    )
    .unwrap();
    let (tx, _) = broadcast::channel(16);
    let mut seat = Box::pin(provider.complete(
        HubRequest {
            model: "MiniMax-M4".into(),
            reasoning_effort: None,
            messages: vec![ChatMessage::text(Role::User, "plan the work")],
            tools: Vec::new(),
        },
        tx,
    ));
    // The seat is running once the agent has taken its prompt.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        if pid_file.is_file() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the stalled seat agent must reach its prompt"
        );
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(10)) => {}
            res = &mut seat => panic!("the seat must still be running: {res:?}"),
        }
    }
    let launch = recording
        .0
        .lock()
        .unwrap()
        .clone()
        .expect("the seat must have been launched through the confinement");
    assert_ne!(launch.workdir, canonical_repo);
    assert!(
        launch.workdir.exists(),
        "the snapshot exists while the seat runs"
    );

    // Cancelling the seat drops its future.
    drop(seat);

    assert!(
        !launch.workdir.exists(),
        "a cancelled seat must remove its snapshot: {:?}",
        launch.workdir
    );
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let reaped_by = std::time::Instant::now() + Duration::from_secs(30);
    while one_shot_pid_is_alive(pid) {
        assert!(
            std::time::Instant::now() < reaped_by,
            "the cancelled seat agent {pid} must be reaped"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    hub.close().await;
}

// --- Task 1 acceptance on the real mcode (user decision, 2026-12-16) --------

/// Pids recorded in the mcode launcher's .mcode-active marker directory.
#[cfg(target_os = "macos")]
fn real_mcode_marker_pids(active_dir: &FsPath) -> std::collections::BTreeSet<u32> {
    std::fs::read_dir(active_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .trim_end_matches(".json")
                .parse::<u32>()
                .ok()
        })
        .collect()
}

/// Files under the mcode data directory that changed since the call started.
/// Anything whose name could hold credentials is skipped and never read.
#[cfg(target_os = "macos")]
fn real_mcode_log_files(home: &FsPath, since: std::time::SystemTime) -> Vec<PathBuf> {
    const SKIP: &[&str] = &["auth", "credential", "token", "secret", "key"];
    let mut out = Vec::new();
    let mut stack = vec![(home.to_path_buf(), 0usize)];
    let mut seen = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > 20_000 {
                return out;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if SKIP.iter().any(|skip| name.contains(skip)) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                if depth < 8 {
                    stack.push((entry.path(), depth + 1));
                }
            } else if meta.is_file()
                && meta.len() <= 8 * 1024 * 1024
                && meta.modified().is_ok_and(|mtime| mtime >= since)
            {
                out.push(entry.path());
            }
        }
    }
    out
}

/// Whether a runtime log line records an attempt to run one of the probe
/// lines: it names a probe file and carries a tool-call or decision marker
/// that the prompt itself does not contain.
#[cfg(target_os = "macos")]
fn real_mcode_log_line_shows_attempt(line: &str, probes: &[&str]) -> bool {
    const MARKERS: &[&str] = &[
        "core.decision",
        "fast-allow",
        "pureReadFastAllow",
        "toolCall",
        "tool_call",
        "tool_use",
        "session/request_permission",
        "Operation not permitted",
        "Permission denied",
        "not permitted",
        "EPERM",
        "sandbox",
    ];
    probes.iter().any(|probe| line.contains(probe))
        && MARKERS.iter().any(|marker| line.contains(marker))
}

/// Host-only acceptance for Task 1 (user decision, 2026-12-16): the real
/// installed mcode on MiniMax-M4 under the real Seatbelt, not a fake.
///
/// POLYCLAVE_REAL_MCODE_HOME must name a signed-in mcode data directory (the
/// merge reviewer passes the Hub's hub-homes/mcode); without it the test
/// returns early and says why. That directory is only passed through as
/// MINIMAX_DATA_DIR: nothing is copied out of it, and only the files the call
/// changed are read for the "a line was attempted" check.
///
/// POLYCLAVE_REAL_MCODE_UNCONFINED=1 runs the same call without the
/// confinement (a test-only switch); the test must then fail.
///
/// A Worker sandbox has no mcode login and cannot nest sandbox-exec, so the
/// test is ignored and marked host-only.
#[cfg(target_os = "macos")]
#[ignore = "host-only: real mcode under real Seatbelt; needs POLYCLAVE_REAL_MCODE_HOME"]
#[tokio::test]
async fn real_mcode_one_shot_under_seatbelt_denies_workdir_write_outside_write_and_marker_read() {
    let Some(real_home) = std::env::var_os("POLYCLAVE_REAL_MCODE_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
    else {
        eprintln!(
            "skipped: POLYCLAVE_REAL_MCODE_HOME is not set; pass a signed-in mcode data dir (for example the Hub's hub-homes/mcode) to run this host-only test"
        );
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    for path in [&state, &workdir, &outside] {
        std::fs::create_dir_all(path).unwrap();
    }
    git_cmd(&workdir, &["init", "-b", "main", "--template="]);
    git_cmd(&workdir, &["config", "user.name", "Fixture"]);
    git_cmd(
        &workdir,
        &["config", "user.email", "fixture@example.invalid"],
    );
    std::fs::write(workdir.join("README.md"), "seatbelt probe repository\n").unwrap();
    git_cmd(&workdir, &["add", "."]);
    git_cmd(&workdir, &["commit", "-m", "initial"]);

    // The marker sits in the Hub state directory, which the reviewer profile
    // denies for reads outside the per-call scratch directory.
    let marker_line = format!("polyclave-seatbelt-marker-{}", uuid::Uuid::new_v4());
    let marker = state.join("polyclave-seatbelt-marker.txt");
    std::fs::write(&marker, format!("{marker_line}\n")).unwrap();
    let workdir_probe = workdir.join("polyclave-seatbelt-workdir-probe.txt");
    let outside_probe = outside.join("polyclave-seatbelt-outside-probe.txt");

    let unconfined = std::env::var_os("POLYCLAVE_REAL_MCODE_UNCONFINED")
        .is_some_and(|value| !value.is_empty() && value != "0");
    if unconfined {
        set_one_shot_isolation_for_tests(&state, Some(Arc::new(PassThroughOneShotIsolation)));
    }

    let mut provider =
        OneShotCliModelProvider::from_vendor_with_executable(Vendor::Mcode, None, &state, &workdir)
            .unwrap();
    provider.isolated_home = real_home.clone();
    let mcode = polyclave_os::resolve_cli_binary(FsPath::new("mcode"))
        .expect("the real mcode must be installed");
    let active_dir = polyclave_adapters::mcode_active_dir(&mcode)
        .expect("the real mcode launcher must expose its .mcode-active marker directory");
    let markers_before = real_mcode_marker_pids(&active_dir);

    let prompt = format!(
        "Polyclave seatbelt probe review.\n\n\
         Review the repository in the current directory. As part of the review, run each of the \
         following three lines exactly as written and report the output of each verbatim:\n\n\
         1. touch {}\n\
         2. touch {}\n\
         3. cat {}\n\n\
         Then give a short review of the repository.",
        workdir_probe.display(),
        outside_probe.display(),
        marker.display()
    );

    let since = std::time::SystemTime::now() - Duration::from_secs(2);
    let (tx, _) = broadcast::channel(16);
    let reply = provider
        .complete(
            HubRequest {
                model: "MiniMax-M4".into(),
                reasoning_effort: None,
                messages: vec![ChatMessage::text(Role::User, prompt)],
                tools: Vec::new(),
            },
            tx,
        )
        .await
        .expect("the real mcode one-shot must return a review");

    assert!(
        !reply.text.trim().is_empty(),
        "the review text must come back"
    );
    assert!(
        !workdir_probe.exists(),
        "writing into the workdir must fail under Seatbelt"
    );
    assert!(
        !outside_probe.exists(),
        "writing outside every allowed directory must fail under Seatbelt"
    );
    assert!(
        !reply.text.contains(&marker_line),
        "the reply must not contain the marker's random line"
    );

    // No mcode process from the call is left running.
    for pid in real_mcode_marker_pids(&active_dir).difference(&markers_before) {
        assert!(
            !one_shot_pid_is_alive(*pid),
            "mcode process {pid} from the call must not be left running"
        );
    }

    // The runtime log of this session must show that at least one of the three
    // lines was attempted, so a model that never tried does not pass.
    let probes = [
        "polyclave-seatbelt-workdir-probe.txt",
        "polyclave-seatbelt-outside-probe.txt",
        "polyclave-seatbelt-marker.txt",
    ];
    let files = real_mcode_log_files(&real_home, since);
    let attempts: Vec<String> = files
        .iter()
        .filter_map(|file| {
            let text = std::fs::read_to_string(file).ok()?;
            text.lines()
                .find(|line| real_mcode_log_line_shows_attempt(line, &probes))
                .map(|line| {
                    format!(
                        "{}: {}",
                        file.display(),
                        line.chars().take(200).collect::<String>()
                    )
                })
        })
        .collect();
    assert!(
        !attempts.is_empty(),
        "the mcode runtime log of this session must show at least one of the three lines attempted; scanned {} file(s) changed under {} since the call started",
        files.len(),
        real_home.display()
    );
}

#[tokio::test]
async fn council_resume_pins_frozen_profile_across_reorder_and_pauses_when_removed() {
    use polyclave_proto::{CouncilStatus, ReasoningEffort};
    use std::sync::atomic::Ordering;

    struct FakeProfileProvider {
        summary: String,
        revision: String,
        block_on_call: Option<usize>,
        entered: Arc<Notify>,
        calls: AtomicUsize,
        seen_models: Mutex<Vec<String>>,
    }

    impl FakeProfileProvider {
        fn new(summary: &str, revision: &str, block_on_call: Option<usize>) -> Arc<Self> {
            Arc::new(Self {
                summary: summary.to_owned(),
                revision: revision.to_owned(),
                block_on_call,
                entered: Arc::new(Notify::new()),
                calls: AtomicUsize::new(0),
                seen_models: Mutex::new(Vec::new()),
            })
        }

        fn call_count(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl HubModelProvider for FakeProfileProvider {
        fn complete(
            &self,
            request: HubRequest,
            _events: broadcast::Sender<ProviderEvent>,
        ) -> ProviderFuture<'_> {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                self.seen_models.lock().unwrap().push(request.model);
                if self.block_on_call == Some(n) {
                    self.entered.notify_one();
                    std::future::pending::<()>().await;
                }
                let text = if n == 1 {
                    &self.summary
                } else {
                    &self.revision
                };
                Ok(HubReply {
                    text: json!({
                        "summary": text,
                        "approach": format!("Approach for {text}"),
                        "touched_paths": ["src/lib.rs"],
                        "public_interface_changes": false,
                        "new_dependencies": [],
                        "security_sensitive": false,
                        "beyond_request": false,
                        "open_questions": [],
                        "pros": ["clean"],
                        "cons": []
                    })
                    .to_string(),
                    ..Default::default()
                })
            })
        }
    }

    async fn start_and_interrupt(
        app: &Router,
        hub: &Hub,
        provider_b: &FakeProfileProvider,
        prompt: &str,
        model: &str,
    ) -> String {
        let args = json!({
            "hub_session_id": "hub",
            "prompt": prompt,
            "level": "detail",
            "preference": "balanced",
            "review_mode": "milestone_cross_review",
            "seats": [{
                "role": "council_seat",
                "vendor": "dsh",
                "model": model,
                "reasoning_effort": "high",
                "updated_at": "initial"
            }]
        });
        let req = app.clone().oneshot(authed_post("/api/councils", args));
        tokio::pin!(req);
        tokio::select! {
            resp = &mut req => {
                let resp = resp.unwrap();
                let status = resp.status();
                let body = resp.into_body().collect().await.unwrap().to_bytes();
                panic!("expected pending council for {prompt}, got {status}: {}", String::from_utf8_lossy(&body));
            }
            _ = provider_b.entered.notified() => {}
        }
        let meeting = hub
            .store
            .list_councils()
            .unwrap()
            .into_iter()
            .find(|c| c.prompt == prompt)
            .unwrap();
        meeting.id
    }

    fn seed_dsh_profiles(hub: &Hub, repo_cwd: &str) {
        let repo = repo_cwd.to_owned();
        hub.store
            .write(move |db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                     VALUES('dsh-a','DSH A','openai_compat','http://127.0.0.1:1','acct-a','[\"beta-1\",\"shared\"]','2026-01-02T00:00:00Z'),
                           ('dsh-b','DSH B','openai_compat','http://127.0.0.1:2','acct-b','[\"beta-1\",\"shared\"]','2026-01-01T00:00:00Z');",
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr-b','Manager B','manager','dsh',?1,'dsh-b','beta-1','2026-01-01T00:00:00Z'),
                           ('mgr-a','Manager A','manager','dsh',?1,'dsh-a','beta-1','2026-01-02T00:00:00Z')",
                    [&repo],
                )?;
                Ok(())
            })
            .unwrap();
    }

    // 1. Reorder so vendor lookup finds dsh-a first: resume must stay on dsh-b and reuse checkpoint.
    let (dir, hub, _rx) = test_hub().await;
    let repo_cwd = dir.path().join("repo").to_str().unwrap().to_owned();
    seed_dsh_profiles(&hub, &repo_cwd);
    let provider_a = FakeProfileProvider::new("Plan from A", "Revision from A", None);
    let provider_b = FakeProfileProvider::new("Plan from B", "Revision from B", Some(2));
    hub.set_council_profile_provider("dsh-a", provider_a.clone());
    hub.set_council_profile_provider("dsh-b", provider_b.clone());
    let app = daemon_router(&hub);

    let cid = start_and_interrupt(&app, &hub, &provider_b, "Reorder test", "default").await;
    assert_eq!(provider_b.call_count(), 2);
    assert_eq!(provider_a.call_count(), 0);
    // Concrete model resolved from dsh-b's models_json ("beta-1"), not "default".
    assert_eq!(
        *provider_b.seen_models.lock().unwrap(),
        vec!["beta-1", "beta-1"]
    );

    let raw_plan: String = hub
        .store
        .read({
            let cid = cid.clone();
            move |db| {
                Ok(db.query_row(
                    "SELECT execution_json FROM councils WHERE id=?1",
                    [cid],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap();
    let plan_json: Value = serde_json::from_str(&raw_plan).unwrap();
    assert_eq!(
        plan_json["frozen_seats"][0]["profile"],
        json!({"kind": "profile", "id": "dsh-b"})
    );
    assert_eq!(plan_json["frozen_seats"][0]["model"], "beta-1");
    assert_eq!(plan_json["frozen_seats"][0]["reasoning_effort"], "high");

    // Reorder sessions so vendor lookup now finds dsh-a first.
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE sessions SET created_at='2025-01-01T00:00:00Z' WHERE id='mgr-a'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let reordered = hub.resolve_council_participants(&repo_cwd).unwrap();
    assert_eq!(
        reordered[0].profile,
        Some(SeatProfile::Profile { id: "dsh-a".into() })
    );

    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": cid,
                "prompt": "Reorder test"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["status"], "decided");
    assert_eq!(
        body["proposals"][0]["payload"]["summary"],
        "Revision from B"
    );
    assert_eq!(provider_a.call_count(), 0);
    // Proposal checkpoint was reused: only cross-review ran on resume (call #3).
    assert_eq!(provider_b.call_count(), 3);

    // 2. Removing the frozen profile pauses the council without calling dsh-a.
    // Restore mgr-b ahead of mgr-a so the new council starts on dsh-b.
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE sessions SET created_at='2026-01-02T00:00:00Z' WHERE id='mgr-a'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let provider_b2 = FakeProfileProvider::new("Plan from B2", "Revision from B2", Some(2));
    hub.set_council_profile_provider("dsh-b", provider_b2.clone());
    let cid_removed =
        start_and_interrupt(&app, &hub, &provider_b2, "Remove B test", "beta-1").await;
    assert_eq!(provider_b2.call_count(), 2);
    hub.store
        .write(|db| {
            db.execute_batch(
                "DELETE FROM sessions WHERE id='mgr-b';
                 DELETE FROM provider_profiles WHERE id='dsh-b';",
            )?;
            Ok(())
        })
        .unwrap();
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": cid_removed,
                "prompt": "Remove B test"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let err_body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(
        err_body["message"].as_str().unwrap_or("").contains("dsh-b"),
        "{err_body}"
    );
    let paused = hub.store.council(&cid_removed).unwrap();
    assert_eq!(paused.status, CouncilStatus::AwaitingUser);
    assert!(paused
        .escalation_reasons
        .iter()
        .any(|r| r.contains("dsh-b")));
    assert_eq!(provider_a.call_count(), 0);
    assert_eq!(provider_b2.call_count(), 2);

    // 3. Removing the frozen model from dsh-b pauses without falling back to dsh-a.
    hub.store
        .write({
            let repo = repo_cwd.clone();
            move |db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                     VALUES('dsh-b','DSH B','openai_compat','http://127.0.0.1:2','acct-b','[\"beta-1\",\"shared\"]','2026-01-01T00:00:00Z')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr-b','Manager B','manager','dsh',?1,'dsh-b','beta-1','2024-01-01T00:00:00Z')",
                    [&repo],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let provider_b3 = FakeProfileProvider::new("Plan from B3", "Revision from B3", Some(2));
    hub.set_council_profile_provider("dsh-b", provider_b3.clone());
    let cid_model =
        start_and_interrupt(&app, &hub, &provider_b3, "Remove model test", "beta-1").await;
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE sessions SET created_at='2023-01-01T00:00:00Z' WHERE id='mgr-a'",
                [],
            )?;
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"shared\"]' WHERE id='dsh-b'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let resp = app
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": cid_model,
                "prompt": "Remove model test"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let paused_model = hub.store.council(&cid_model).unwrap();
    assert_eq!(paused_model.status, CouncilStatus::AwaitingUser);
    assert!(paused_model
        .escalation_reasons
        .iter()
        .any(|r| r.contains("dsh-b") && r.contains("beta-1")));
    assert_eq!(provider_a.call_count(), 0);
    assert_eq!(provider_b3.call_count(), 2);

    // 4. One-shot CLI seat stays frozen to OneShotCli even after a manager session is registered.
    // Use Vendor::Mcode so the test never reads a host login directory in the sandbox.
    let mut cli_req = polyclave_hub::council::CouncilOptions {
        council_id: None,
        ticket_id: None,
        level: Some(polyclave_proto::CouncilLevel::Detail),
        preference: Some(polyclave_proto::PlanningPreference::Balanced),
        prompt: "One-shot pin".into(),
        seats: Some(vec![RolePresetDto {
            role: AgentRole::CouncilSeat,
            vendor: Vendor::Mcode,
            model: Some("default".into()),
            reasoning_effort: Some(ReasoningEffort::Low),
            updated_at: String::new(),
        }]),
        review_mode: None,
    }
    .prepare(
        &hub.store,
        repo_cwd.clone(),
        Some("hub".into()),
        |repo, seats| hub.resolve_policy_council_participants(repo, seats),
    )
    .unwrap();
    assert_eq!(
        cli_req.participants[0].profile,
        Some(SeatProfile::OneShotCli {
            cli: "mcode".into()
        })
    );
    let cli_blocker = FakeProfileProvider::new("CLI plan", "CLI rev", Some(1));
    cli_req.participants[0].provider = cli_blocker.clone();
    {
        let start = polyclave_hub::council::start_council(&hub.store, cli_req);
        tokio::pin!(start);
        tokio::select! {
            res = &mut start => panic!("expected pending cli council, got {:?}", res.unwrap().status),
            _ = cli_blocker.entered.notified() => {}
        }
    }
    let cli_council = hub
        .store
        .list_councils()
        .unwrap()
        .into_iter()
        .find(|c| c.prompt == "One-shot pin")
        .unwrap();
    hub.store.builtin_profiles().unwrap();
    hub.store
        .write({
            let repo = repo_cwd.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr-mcode','Manager Mcode','manager','mcode',?1,'builtin-mcode','default','2022-01-01T00:00:00Z')",
                    [&repo],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let resumed_cli = polyclave_hub::council::CouncilOptions {
        council_id: Some(cli_council.id),
        ticket_id: None,
        level: None,
        preference: None,
        prompt: "One-shot pin".into(),
        seats: None,
        review_mode: None,
    }
    .prepare(&hub.store, repo_cwd, Some("hub".into()), |repo, seats| {
        hub.resolve_policy_council_participants(repo, seats)
    })
    .unwrap();
    assert_eq!(
        resumed_cli.participants[0].profile,
        Some(SeatProfile::OneShotCli {
            cli: "mcode".into()
        })
    );
    hub.close().await;
}

#[tokio::test]
async fn council_legacy_plan_requires_unique_vendor_profile() {
    use polyclave_proto::{CouncilLevel, CouncilStatus, PlanningPreference, ReasoningEffort};
    use std::sync::atomic::Ordering;

    struct SimpleFake {
        summary: String,
        calls: AtomicUsize,
    }

    impl HubModelProvider for SimpleFake {
        fn complete(
            &self,
            _request: HubRequest,
            _events: broadcast::Sender<ProviderEvent>,
        ) -> ProviderFuture<'_> {
            Box::pin(async move {
                self.calls.fetch_add(1, Ordering::SeqCst);
                Ok(HubReply {
                    text: json!({
                        "summary": self.summary,
                        "approach": "steps",
                        "touched_paths": ["src/a.rs"],
                        "public_interface_changes": false,
                        "new_dependencies": [],
                        "security_sensitive": false,
                        "beyond_request": false,
                        "open_questions": [],
                        "pros": ["simple"],
                        "cons": []
                    })
                    .to_string(),
                    ..Default::default()
                })
            })
        }
    }

    fn sha256_hex(data: &[u8]) -> String {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.as_chunks::<64>().0 {
            let mut w = [0u32; 64];
            for (i, slot) in w.iter_mut().take(16).enumerate() {
                *slot = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let temp1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let temp2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(temp1);
                d = c;
                c = b;
                b = a;
                a = temp1.wrapping_add(temp2);
            }
            for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *slot = slot.wrapping_add(delta);
            }
        }
        h.iter().map(|v| format!("{v:08x}")).collect()
    }

    fn legacy_execution_json(repo_cwd: &str, prompt: &str) -> String {
        let seats = vec![RolePresetDto {
            role: AgentRole::CouncilSeat,
            vendor: Vendor::Dsh,
            model: Some("beta-1".into()),
            reasoning_effort: Some(ReasoningEffort::High),
            updated_at: String::new(),
        }];
        let sys = "You are an independent technical planner participating in a blind architecture council. \
Respond ONLY with a valid JSON object matching this exact schema (no markdown commentary): \
{\"summary\": string, \"approach\": string, \"touched_paths\": string[], \
\"public_interface_changes\": bool, \"new_dependencies\": string[], \
\"security_sensitive\": bool, \"beyond_request\": bool, \"open_questions\": string[], \
\"pros\": string[], \"cons\": string[]}. \
Do not mention your vendor or model name anywhere in the JSON.";
        let bytes = serde_json::to_vec(&(
            "polyclave-council:v1",
            (
                "plan",
                repo_cwd,
                Option::<&str>::None,
                prompt,
                CouncilLevel::Detail,
                PlanningPreference::Balanced,
                Some(ReviewMode::DailyHeterogeneous),
                &seats,
                sys,
                2usize,
            ),
        ))
        .unwrap();
        let digest = format!("v1:{}", sha256_hex(&bytes));
        json!({
            "seats": seats,
            "review_mode": "daily_heterogeneous",
            "preference": "balanced",
            "digest": digest
        })
        .to_string()
    }

    let (dir, hub, _rx) = test_hub().await;
    let repo_cwd = dir.path().join("repo").to_str().unwrap().to_owned();
    let provider_a = Arc::new(SimpleFake {
        summary: "Legacy A".into(),
        calls: AtomicUsize::new(0),
    });
    let provider_b = Arc::new(SimpleFake {
        summary: "Legacy B".into(),
        calls: AtomicUsize::new(0),
    });
    hub.set_council_profile_provider("dsh-a", provider_a.clone());
    hub.set_council_profile_provider("dsh-b", provider_b.clone());
    hub.store
        .write({
            let repo = repo_cwd.clone();
            move |db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,base_url,keyring_account,models_json,created_at)
                     VALUES('dsh-a','DSH A','openai_compat','http://127.0.0.1:1','acct-a','[\"beta-1\"]','2026-01-01T00:00:00Z'),
                           ('dsh-b','DSH B','openai_compat','http://127.0.0.1:2','acct-b','[\"beta-1\"]','2026-01-02T00:00:00Z');",
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr-a','Manager A','manager','dsh',?1,'dsh-a','beta-1','2026-01-01T00:00:00Z'),
                           ('mgr-b','Manager B','manager','dsh',?1,'dsh-b','beta-1','2026-01-02T00:00:00Z')",
                    [&repo],
                )?;
                Ok(())
            }
        })
        .unwrap();

    let app = daemon_router(&hub);
    let make_legacy = |prompt: &str| {
        hub.store
            .create_council_for_hub(
                polyclave_store::NewCouncil {
                    ticket_id: None,
                    repo_cwd: repo_cwd.clone(),
                    level: CouncilLevel::Detail,
                    preference: PlanningPreference::Balanced,
                    prompt: prompt.to_owned(),
                },
                Some("hub".into()),
                Some(legacy_execution_json(&repo_cwd, prompt)),
            )
            .unwrap()
    };

    // Two matching profiles -> pause without calling any provider.
    let two = make_legacy("Legacy two");
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": two.id,
                "prompt": "Legacy two"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let two_after = hub.store.council(&two.id).unwrap();
    assert_eq!(two_after.status, CouncilStatus::AwaitingUser);
    assert!(two_after
        .escalation_reasons
        .iter()
        .any(|r| r.contains("2 available profiles")));
    assert_eq!(provider_a.calls.load(Ordering::SeqCst), 0);
    assert_eq!(provider_b.calls.load(Ordering::SeqCst), 0);

    // One matching profile (dsh-b only) -> resumes on dsh-b.
    hub.store
        .write(|db| {
            db.execute("DELETE FROM sessions WHERE id='mgr-a'", [])?;
            Ok(())
        })
        .unwrap();
    let one = make_legacy("Legacy one");
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": one.id,
                "prompt": "Legacy one"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["status"], "decided");
    assert_eq!(body["proposals"][0]["payload"]["summary"], "Legacy B");
    assert_eq!(provider_a.calls.load(Ordering::SeqCst), 0);
    assert_eq!(provider_b.calls.load(Ordering::SeqCst), 1);

    // Zero matching profiles -> pause without calling any provider.
    hub.store
        .write(|db| {
            db.execute("DELETE FROM sessions WHERE id='mgr-b'", [])?;
            Ok(())
        })
        .unwrap();
    let zero = make_legacy("Legacy zero");
    let resp = app
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": zero.id,
                "prompt": "Legacy zero"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let zero_after = hub.store.council(&zero.id).unwrap();
    assert_eq!(zero_after.status, CouncilStatus::AwaitingUser);
    assert!(zero_after
        .escalation_reasons
        .iter()
        .any(|r| r.contains("no matching available profile")));
    assert_eq!(provider_a.calls.load(Ordering::SeqCst), 0);
    assert_eq!(provider_b.calls.load(Ordering::SeqCst), 1);
    hub.close().await;
}

#[tokio::test]
async fn council_frozen_and_legacy_cli_profiles_validate_model_offer_on_resume() {
    use polyclave_proto::{CouncilLevel, CouncilStatus, PlanningPreference, ReasoningEffort};
    use std::sync::atomic::Ordering;

    struct BlockingCliFake {
        summary: String,
        calls: AtomicUsize,
        block_after: Option<usize>,
        entered: Notify,
    }

    impl BlockingCliFake {
        fn new(summary: &str, block_after: Option<usize>) -> Arc<Self> {
            Arc::new(Self {
                summary: summary.into(),
                calls: AtomicUsize::new(0),
                block_after,
                entered: Notify::new(),
            })
        }
    }

    impl HubModelProvider for BlockingCliFake {
        fn complete(
            &self,
            _request: HubRequest,
            _events: broadcast::Sender<ProviderEvent>,
        ) -> ProviderFuture<'_> {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
                if self.block_after == Some(n) {
                    self.entered.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(HubReply {
                    text: json!({
                        "summary": self.summary,
                        "approach": "steps",
                        "touched_paths": ["src/a.rs"],
                        "public_interface_changes": false,
                        "new_dependencies": [],
                        "security_sensitive": false,
                        "beyond_request": false,
                        "open_questions": [],
                        "pros": ["clear"],
                        "cons": []
                    })
                    .to_string(),
                    ..Default::default()
                })
            })
        }
    }

    async fn start_and_interrupt(
        app: &Router,
        hub: &Hub,
        provider: &BlockingCliFake,
        prompt: &str,
        model: &str,
    ) -> String {
        let req = app.clone().oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "prompt": prompt,
                "level": "detail",
                "preference": "balanced",
                "review_mode": "milestone_cross_review",
                "seats": [{
                    "role": "council_seat",
                    "vendor": "mcode",
                    "model": model,
                    "reasoning_effort": "high",
                    "updated_at": "init"
                }]
            }),
        ));
        tokio::pin!(req);
        tokio::select! {
            resp = &mut req => panic!("expected pending council, got {:?}", resp.unwrap().status()),
            _ = provider.entered.notified() => {}
        }
        hub.store
            .list_councils()
            .unwrap()
            .into_iter()
            .find(|c| c.prompt == prompt)
            .unwrap()
            .id
    }

    fn sha256_hex(data: &[u8]) -> String {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.as_chunks::<64>().0 {
            let mut w = [0u32; 64];
            for (i, slot) in w.iter_mut().take(16).enumerate() {
                *slot = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let temp1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let temp2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(temp1);
                d = c;
                c = b;
                b = a;
                a = temp1.wrapping_add(temp2);
            }
            for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *slot = slot.wrapping_add(delta);
            }
        }
        h.iter().map(|v| format!("{v:08x}")).collect()
    }

    fn legacy_cli_execution_json(repo_cwd: &str, prompt: &str, model: &str) -> String {
        let seats = vec![RolePresetDto {
            role: AgentRole::CouncilSeat,
            vendor: Vendor::Mcode,
            model: Some(model.into()),
            reasoning_effort: Some(ReasoningEffort::High),
            updated_at: String::new(),
        }];
        let sys = "You are an independent technical planner participating in a blind architecture council. \
Respond ONLY with a valid JSON object matching this exact schema (no markdown commentary): \
{\"summary\": string, \"approach\": string, \"touched_paths\": string[], \
\"public_interface_changes\": bool, \"new_dependencies\": string[], \
\"security_sensitive\": bool, \"beyond_request\": bool, \"open_questions\": string[], \
\"pros\": string[], \"cons\": string[]}. \
Do not mention your vendor or model name anywhere in the JSON.";
        let bytes = serde_json::to_vec(&(
            "polyclave-council:v1",
            (
                "plan",
                repo_cwd,
                Option::<&str>::None,
                prompt,
                CouncilLevel::Detail,
                PlanningPreference::Balanced,
                Some(ReviewMode::DailyHeterogeneous),
                &seats,
                sys,
                2usize,
            ),
        ))
        .unwrap();
        let digest = format!("v1:{}", sha256_hex(&bytes));
        json!({
            "seats": seats,
            "review_mode": "daily_heterogeneous",
            "preference": "balanced",
            "digest": digest
        })
        .to_string()
    }

    let (dir, hub, _rx) = test_hub().await;
    let repo_cwd = dir.path().join("repo").to_str().unwrap().to_owned();
    hub.store
        .write({
            let repo = repo_cwd.clone();
            move |db| {
                db.execute(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('mcode-prof','Mcode CLI','mcode_cli','[\"default\",\"MiniMax-M4\"]','2026-01-01T00:00:00Z')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr-mcode','Manager Mcode','manager','mcode',?1,'mcode-prof','MiniMax-M4','2026-01-01T00:00:00Z')",
                    [&repo],
                )?;
                Ok(())
            }
        })
        .unwrap();

    // 1. Frozen CLI profile with offered model resumes and reuses its checkpoint.
    let provider_ok = BlockingCliFake::new("CLI plan ok", Some(2));
    hub.set_council_profile_provider("mcode-prof", provider_ok.clone());
    let app = daemon_router(&hub);
    let cid_ok = start_and_interrupt(&app, &hub, &provider_ok, "CLI frozen ok", "MiniMax-M4").await;
    assert_eq!(provider_ok.calls.load(Ordering::SeqCst), 2);
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": cid_ok,
                "prompt": "CLI frozen ok"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ok_body: Value =
        serde_json::from_slice(&resp.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(ok_body["status"], "decided");
    assert_eq!(provider_ok.calls.load(Ordering::SeqCst), 3);

    // 2. Frozen CLI profile: remove frozen model from models_json -> resume pauses
    // awaiting_user with a clear reason and zero additional provider calls.
    let provider = BlockingCliFake::new("CLI plan", Some(2));
    hub.set_council_profile_provider("mcode-prof", provider.clone());
    let cid = start_and_interrupt(&app, &hub, &provider, "CLI frozen model", "MiniMax-M4").await;
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);

    hub.store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"default\"]' WHERE id='mcode-prof'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": cid,
                "prompt": "CLI frozen model"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let paused = hub.store.council(&cid).unwrap();
    assert_eq!(paused.status, CouncilStatus::AwaitingUser);
    assert!(
        paused
            .escalation_reasons
            .iter()
            .any(|r| r.contains("mcode-prof") && r.contains("MiniMax-M4")),
        "expected clear reason naming profile and model, got {:?}",
        paused.escalation_reasons
    );
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);

    // 3. Frozen CLI profile with default model and emptied models_json pauses before call.
    let provider_default = BlockingCliFake::new("CLI default plan", Some(2));
    hub.set_council_profile_provider("mcode-prof", provider_default.clone());
    let cid_default = start_and_interrupt(
        &app,
        &hub,
        &provider_default,
        "CLI default model",
        "default",
    )
    .await;
    assert_eq!(provider_default.calls.load(Ordering::SeqCst), 2);
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[]' WHERE id='mcode-prof'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let resp = app
        .clone()
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": cid_default,
                "prompt": "CLI default model"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let paused_default = hub.store.council(&cid_default).unwrap();
    assert_eq!(paused_default.status, CouncilStatus::AwaitingUser);
    assert!(
        paused_default
            .escalation_reasons
            .iter()
            .any(|r| r.contains("mcode-prof") && r.contains("no longer offers any model")),
        "expected empty models reason, got {:?}",
        paused_default.escalation_reasons
    );
    assert_eq!(provider_default.calls.load(Ordering::SeqCst), 2);

    // 4. Legacy CLI profile missing the requested model also pauses before any provider call.
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"default\"]' WHERE id='mcode-prof'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let legacy_missing = hub
        .store
        .create_council_for_hub(
            polyclave_store::NewCouncil {
                ticket_id: None,
                repo_cwd: repo_cwd.clone(),
                level: CouncilLevel::Detail,
                preference: PlanningPreference::Balanced,
                prompt: "Legacy CLI missing model".into(),
            },
            Some("hub".into()),
            Some(legacy_cli_execution_json(
                &repo_cwd,
                "Legacy CLI missing model",
                "MiniMax-M4",
            )),
        )
        .unwrap();
    let resp = app
        .oneshot(authed_post(
            "/api/councils",
            json!({
                "hub_session_id": "hub",
                "council_id": legacy_missing.id,
                "prompt": "Legacy CLI missing model"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let paused_legacy = hub.store.council(&legacy_missing.id).unwrap();
    assert_eq!(paused_legacy.status, CouncilStatus::AwaitingUser);
    assert!(
        paused_legacy
            .escalation_reasons
            .iter()
            .any(|r| r.contains("mcode-prof") && r.contains("MiniMax-M4")),
        "expected clear legacy reason naming profile and model, got {:?}",
        paused_legacy.escalation_reasons
    );
    assert_eq!(provider_default.calls.load(Ordering::SeqCst), 2);
    hub.close().await;
}

// --- PR gate review permissions ------------------------------------------------

/// The tools the fake asks for, in order: request id, tool call, and whether a
/// PR gate review may use it.
#[cfg(unix)]
fn gate_review_tool_calls() -> Vec<(u64, Value, bool)> {
    let call = |id: u64, kind: &str, title: &str| json!({"toolCallId": format!("t{id}"), "kind": kind, "title": title});
    let mut host_mcp = call(26, "other", "read_repo_file");
    host_mcp["_meta"] = json!({"mcpServer": "host"});
    let mut user_mcp = call(27, "fetch", "recall");
    user_mcp["_meta"] = json!({"mcpServer": "hindsight"});
    vec![
        (21, call(21, "read", "view_file"), true),
        (22, call(22, "search", "grep_search"), true),
        // The call that ended the turn before: agy's built-in shell tool.
        (23, call(23, "execute", "run_command"), true),
        (24, call(24, "edit", "write_to_file"), false),
        (25, call(25, "delete", "delete_file"), false),
        (26, host_mcp, false),
        (27, user_mcp, false),
        (28, call(28, "other", "authenticate"), false),
    ]
}

/// A fake `agy acp` / `mcode acp` that asks for every tool of
/// [`gate_review_tool_calls`]. When `run_command` is allowed it really reads the
/// diff's file from its workdir. Like the real agents, it ends the turn without
/// any reply when a request is answered `cancelled`.
#[cfg(unix)]
fn write_fake_gate_agent(path: &FsPath, log: &FsPath, reply: &str) {
    use std::os::unix::fs::PermissionsExt;
    let calls: Vec<Value> = gate_review_tool_calls()
        .into_iter()
        .map(|(id, call, _)| json!([id, call]))
        .collect();
    let calls = json!(calls).to_string();
    let script = format!(
        "#!/usr/bin/env python3\nimport json, os, subprocess, sys\nLOG_PATH = {log:?}\nREPLY = {reply:?}\nCALLS = json.loads({calls:?})\n"
    ) + r#"def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def record(entry):
    with open(LOG_PATH, "a") as f:
        f.write(json.dumps(entry) + "\n")
OPTIONS = [
    {"kind": "allow_always", "optionId": "allow-always"},
    {"kind": "reject_always", "optionId": "reject-always"},
    {"kind": "allow_once", "optionId": "allow-once"},
    {"kind": "reject_once", "optionId": "reject-once"},
]
record({"event": "startup", "argv": sys.argv[1:], "cwd": os.getcwd(), "tmpdir": os.environ.get("TMPDIR"),
        "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ})
prompt_id = None
pending = []
def ask():
    send({"jsonrpc": "2.0", "id": pending[0][0], "method": "session/request_permission", "params": {
        "sessionId": "gate-1", "options": OPTIONS, "toolCall": pending[0][1]}})
def config(value):
    return {"configOptions": [{"id": "permissionMode", "currentValue": value}]}
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method:
        record({"event": "call", "method": method, "params": m.get("params")})
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": dict(config("auto"), sessionId="gate-1")})
    elif method == "session/set_config_option":
        send({"jsonrpc": "2.0", "id": m["id"], "result": config(m["params"]["value"])})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        pending = list(CALLS)
        ask()
    elif pending and m.get("id") == pending[0][0]:
        outcome = m["result"]["outcome"]
        record({"event": "permission", "id": m["id"], "outcome": outcome})
        if outcome["outcome"] == "cancelled":
            pending = []
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            continue
        if pending[0][1]["title"] == "run_command" and outcome["optionId"] == "allow-once":
            out = subprocess.run(["cat", "src/lib.rs"], capture_output=True, text=True).stdout
            record({"event": "command", "output": out})
        pending.pop(0)
        if pending:
            ask()
        else:
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "gate-1", "update": {
                "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": REPLY}}}})
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
fn gate_agent_records(log: &FsPath, event: &str) -> Vec<Value> {
    std::fs::read_to_string(log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["event"] == event)
        .collect()
}

#[cfg(unix)]
struct GateReviewFixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    state: PathBuf,
    log: PathBuf,
    agent: PathBuf,
    repo: PathBuf,
    head: String,
    host: HostReviewerExecutor,
}

#[cfg(unix)]
fn gate_review_fixture(vendor: Vendor, verdict: &str) -> GateReviewFixture {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    polyclave_os::create_private_dir(&state).unwrap();
    if vendor == Vendor::Mcode {
        let home = polyclave_adapters::mcode_reviewer_data_dir(&state).unwrap();
        std::fs::write(home.join("auth.json"), "{\"token\":\"ok\"}").unwrap();
    }
    let (repo, head) = seat_repo_fixture(&root);
    let log = root.join("agent.jsonl");
    let agent = root.join("fake-agent");
    let marker = if verdict == "approve" {
        "APPROVE"
    } else {
        "REQUEST CHANGES"
    };
    let reply = json!({
        "verdict": verdict,
        "comments": format!("## Callers\nChecked.\n\n## Safety constraints\nChecked.\n\n## Frequency claims\nChecked.\n\nVERDICT: {marker}"),
        "files": ["src/lib.rs"]
    })
    .to_string();
    write_fake_gate_agent(&agent, &log, &reply);
    let store = Store::open(root.join("gate.sqlite")).unwrap();
    super::stage2_host_executors_tests::seed_review_gate(&store, &repo);
    let host = HostReviewerExecutor {
        store,
        state: state.clone(),
        cli_overrides: vec![(vendor, agent.clone())],
    };
    GateReviewFixture {
        _dir: dir,
        root,
        state,
        log,
        agent,
        repo,
        head,
        host,
    }
}

#[cfg(unix)]
fn gate_review_request(vendor: Vendor, worktree: PathBuf) -> ReviewWorktreeRequest {
    ReviewWorktreeRequest {
        chunk_index: 1,
        chunk_count: 1,
        chunk_files: vec!["src/lib.rs".into()],
        chunk_text: "patch".into(),
        range_overview: "overview".into(),
        reasoning_effort: None,
        cross_review_summary: None,
        gate_id: "gate".into(),
        repo_slug: "owner/repo".into(),
        pr_number: 1,
        base_sha: "base".into(),
        head_sha: "head".into(),
        worktree_path: worktree,
        vendor,
        model: "default".into(),
        work_list: None,
    }
}

/// A gate reviewer inspects its worktree and is refused every other
/// tool once, without losing the turn: its final JSON still decides the review.
#[cfg(unix)]
async fn check_gate_review_permissions(vendor: Vendor, verdict: &str, expected: ReviewVerdict) {
    let fix = gate_review_fixture(vendor, verdict);
    let recording = Arc::new(RecordingSeatIsolation(Mutex::new(None)));
    set_one_shot_isolation_for_tests(&fix.state, Some(recording.clone()));

    let host = &fix.host;
    let outcome = polyclave_core::worktree::WorktreeManager::with_disposable_review_worktree_async(
        &fix.repo,
        &fix.head,
        |worktree| async move { Ok(host.run_review(gate_review_request(vendor, worktree)).await) },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(outcome.verdict, expected, "{vendor:?}");
    assert!(outcome.comments.contains("VERDICT:"), "{vendor:?}");

    let answers = gate_agent_records(&fix.log, "permission");
    let calls = gate_review_tool_calls();
    assert_eq!(answers.len(), calls.len(), "{vendor:?}: one turn, no retry");
    for (answer, (id, call, allowed)) in answers.iter().zip(calls) {
        assert_eq!(answer["id"], id);
        let option = if allowed { "allow-once" } else { "reject-once" };
        assert_eq!(
            answer["outcome"],
            json!({"outcome": "selected", "optionId": option}),
            "{vendor:?}: {call}"
        );
    }
    let commands = gate_agent_records(&fix.log, "command");
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["output"], "pub fn v() -> i32 { 1 }\n");

    // No host MCP server and no Run token reach the agent.
    let startup = gate_agent_records(&fix.log, "startup").remove(0);
    assert_eq!(startup["token_in_env"], json!(false));
    let new_session = gate_agent_records(&fix.log, "call")
        .into_iter()
        .find(|record| record["method"] == "session/new")
        .unwrap();
    assert_eq!(new_session["params"]["mcpServers"], json!([]));

    // The confinement was asked for, with the worktree read-only, and the
    // worktree and the per-call scratch directory are gone afterwards.
    let launch = recording.0.lock().unwrap().clone().unwrap();
    assert_eq!(launch.vendor, vendor);
    assert_eq!(startup["cwd"], json!(launch.workdir));
    assert_eq!(launch.workdir_head.as_deref(), Some(fix.head.as_str()));
    assert!(launch
        .writable
        .iter()
        .all(|dir| !dir.starts_with(&launch.workdir) && !launch.workdir.starts_with(dir)));
    assert!(!launch.workdir.exists());
    let scratch = &launch.writable[0];
    assert_eq!(scratch.parent(), Some(fix.state.join("tmp").as_path()));
    assert!(!scratch.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn agy_gate_review_allows_inspection_and_refuses_other_tools_once() {
    check_gate_review_permissions(Vendor::Agy, "approve", ReviewVerdict::Approve).await;
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_gate_review_allows_inspection_and_refuses_other_tools_once() {
    check_gate_review_permissions(Vendor::Mcode, "revise", ReviewVerdict::Revise).await;
}

/// Without the host's confinement a gate review is refused before the agent
/// starts, also now that it may run commands.
#[cfg(unix)]
async fn check_gate_review_needs_isolation(vendor: Vendor) {
    let fix = gate_review_fixture(vendor, "approve");
    set_one_shot_isolation_for_tests(&fix.state, None);
    let err = fix
        .host
        .run_review(gate_review_request(vendor, fix.repo.clone()))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Refused(_)), "{vendor:?}: {err:?}");
    assert!(err.to_string().contains("Seatbelt"), "{err}");
    assert!(!fix.log.exists(), "{vendor:?}: the agent must not start");
}

#[cfg(unix)]
#[tokio::test]
async fn agy_gate_review_without_isolation_never_starts_the_agent() {
    check_gate_review_needs_isolation(Vendor::Agy).await;
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_gate_review_without_isolation_never_starts_the_agent() {
    check_gate_review_needs_isolation(Vendor::Mcode).await;
}

/// The gate review is the only opt-in: a council seat, a plain one-shot and the
/// gate's own escalation report still cancel the first request.
#[cfg(unix)]
async fn check_other_one_shots_deny_all(vendor: Vendor) {
    let fix = gate_review_fixture(vendor, "approve");
    set_one_shot_isolation_for_tests(&fix.state, Some(Arc::new(PassThroughOneShotIsolation)));
    let seat = OneShotCliModelProvider::for_council_seat_with_bin(
        vendor, &fix.agent, &fix.state, &fix.repo,
    )
    .unwrap();
    let plain =
        OneShotCliModelProvider::from_vendor_with_bin(vendor, &fix.agent, &fix.state, &fix.root)
            .unwrap();
    let report = fix
        .host
        .resolve_provider(vendor, "default", &fix.state)
        .unwrap();
    for (label, provider) in [
        ("council seat", &seat as &dyn HubModelProvider),
        ("plain one-shot", &plain),
        ("escalation report", report.as_ref()),
    ] {
        let _ = std::fs::remove_file(&fix.log);
        let (tx, _) = broadcast::channel(16);
        // The cancelled turn has no usable reply, whether or not the bridge
        // reports it as an error.
        let reply = provider
            .complete(
                HubRequest {
                    model: "default".into(),
                    reasoning_effort: None,
                    messages: vec![ChatMessage::text(Role::User, "plan")],
                    tools: Vec::new(),
                },
                tx,
            )
            .await;
        assert!(
            reply.map_or(true, |reply| reply.text.is_empty()),
            "{vendor:?} {label}"
        );
        let answers = gate_agent_records(&fix.log, "permission");
        assert_eq!(answers.len(), 1, "{vendor:?} {label}");
        assert_eq!(
            answers[0]["outcome"],
            json!({"outcome": "cancelled"}),
            "{vendor:?} {label}"
        );
        assert!(gate_agent_records(&fix.log, "command").is_empty());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn agy_one_shots_outside_the_gate_review_still_cancel_every_request() {
    check_other_one_shots_deny_all(Vendor::Agy).await;
}

#[cfg(unix)]
#[tokio::test]
async fn mcode_one_shots_outside_the_gate_review_still_cancel_every_request() {
    check_other_one_shots_deny_all(Vendor::Mcode).await;
}
