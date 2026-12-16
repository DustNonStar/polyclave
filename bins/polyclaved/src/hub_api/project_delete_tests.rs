use super::*;
use axum::{body::Body, http::Request};
use polyclave_core::{mirror::MirrorManager, runner::RunnerConfig};
use tower::ServiceExt;

#[tokio::test]
async fn deletion_route_refuses_unknown_projects() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.db")).unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _) = broadcast::channel(16);
    let hub = Hub::new(
        store,
        runs,
        runner,
        "host".into(),
        dir.path().to_path_buf(),
        stream,
    )
    .await
    .unwrap();
    let response = router(hub.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/settings/projects/delete")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"repo_cwd":"/missing"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    // A missing route also returns 404: require the structured API error.
    use http_body_util::BodyExt;
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&bytes).contains("not_found"));
    hub.close().await;
}

async fn make_hub() -> (tempfile::TempDir, Hub, Vec<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    std::fs::create_dir_all(&state).unwrap();
    let store = Store::open(state.join("state.db")).unwrap();
    let git = Arc::new(MirrorManager::new(&state).unwrap());
    let mut repos = Vec::new();
    for name in ["a", "b"] {
        let repo = root.join(name);
        std::fs::create_dir_all(&repo).unwrap();
        let run_git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        };
        run_git(&["init", "-b", "main"]);
        std::fs::write(repo.join("file"), b"repository bytes").unwrap();
        run_git(&["add", "file"]);
        run_git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "fixture",
        ]);
        let repo_text = repo.to_string_lossy().into_owned();
        let (hub_id, _) = store.project_hub(&repo_text, name).unwrap();
        let id = format!("r0000000{name}");
        let run = git.admit(&repo, &id, "main").unwrap();
        let worktree = git
            .prepare_attempt(&polyclave_core::mirror::AttemptGit { run, number: 1 })
            .unwrap()
            .cwd;
        let name = name.to_owned();
        let wt = worktree.to_string_lossy().into_owned();
        store.write(move |db| {
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES(?1,'worker','worker',?2,'builtin-hub','default','now')", params![format!("worker-{name}"), repo_text])?;
            db.execute("INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES(?1,?2,?3,'ticket','{}','explicit_user','done','now','now')", params![format!("ticket-{name}"),hub_id,repo_text])?;
            db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES(?1,?2,?3,?4,'request',?5,'codex','instructions','mirror','main','base','done','now','now')", params![id,format!("ticket-{name}"),hub_id,format!("worker-{name}"),repo_text])?;
            db.execute("INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at) VALUES(?1,1,'branch',?2,'completed','now')", params![id,wt])?;
            db.execute("INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,status,created_by,source_run_id,created_at,updated_at) VALUES(?1,'project',?2,'decision','title','content','verified','user',?3,'now','now')", params![format!("memory-{name}"),repo_text,id])?;
            Ok(())
        }).unwrap();
        repos.push(repo);
    }
    let runs = RunManager::new(store.clone(), git);
    let runner = TurnRunner::new(
        runs.clone(),
        &state,
        "host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _) = broadcast::channel(16);
    let hub = Hub::new(store, runs, runner, "host".into(), state, stream)
        .await
        .unwrap();
    (dir, hub, repos)
}

async fn delete(hub: &Hub, repo: &FsPath, token: &str) -> Response {
    let app = router(hub.clone()).layer(axum::middleware::from_fn_with_state(
        crate::auth::LocalAuth::with_store("owner".into(), 4310, Some(hub.store.clone())),
        crate::auth::require,
    ));
    app.oneshot(
        Request::builder()
            .method("POST")
            .uri("/settings/projects/delete")
            .header("host", "127.0.0.1:4310")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({"repo_cwd":repo}).to_string()))
            .unwrap(),
    )
    .await
    .unwrap()
}

fn snapshot(root: &FsPath) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &FsPath, dir: &FsPath, files: &mut std::collections::BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    std::fs::read(&path).unwrap(),
                );
            }
        }
    }
    let mut files = std::collections::BTreeMap::new();
    walk(root, root, &mut files);
    files
}

#[tokio::test]
async fn deletes_one_project_without_touching_the_other_or_repository() {
    let (_dir, hub, repos) = make_hub().await;
    let before = snapshot(&repos[0]);
    let tables = [
        "sessions",
        "tickets",
        "runs",
        "attempts",
        "turns",
        "messages",
        "hub_provider_threads",
        "hub_thread_ack",
        "hub_input_requests",
        "hub_input_recovery",
        "hub_turn_profiles",
        "hub_api_replay",
        "remote_dispatches",
        "events",
        "results",
        "hub_consumed_receipts",
        "mesh_admissions",
        "run_publish_origins",
        "test_results",
        "memory_items",
        "councils",
        "council_proposals",
        "council_checkpoints",
        "pr_gates",
        "pr_reviews",
        "pr_gate_checks",
        "pr_gate_fix_commits",
        "admission_policies",
        "project_settings",
        "project_branch_cleanups",
        "merge_branch_cleanups",
        "hidden_projects",
    ];
    let counts = hub
        .store
        .read(move |db| {
            tables
                .into_iter()
                .map(|table| {
                    let count: i64 =
                        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
                    Ok((table, count))
                })
                .collect::<polyclave_store::Result<Vec<_>>>()
        })
        .unwrap();
    assert_eq!(
        delete(&hub, &repos[0], "owner").await.status(),
        StatusCode::OK
    );
    assert_eq!(snapshot(&repos[0]), before);
    assert!(!hub.runs.git.mirror_path(&repos[0]).exists());
    assert!(!hub.state.join("worktrees/r0000000a-a1").exists());
    assert!(hub.runs.git.mirror_path(&repos[1]).exists());
    assert!(hub.state.join("worktrees/r0000000b-a1").exists());
    assert!(!hub.state.join("staging/r0000000a-a1.git").exists());
    assert!(hub.state.join("staging/r0000000b-a1.git").exists());
    let a = repos[0].to_string_lossy().into_owned();
    let b = repos[1].to_string_lossy().into_owned();
    hub.store
        .read(move |db| {
            for (table, before) in counts {
                let after: i64 =
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
                assert_eq!(after, before / 2, "{table}");
            }
            for table in ["sessions", "tickets", "runs", "memory_items"] {
                let sql = format!("SELECT count(*) FROM {table} WHERE repo_cwd=?1");
                assert_eq!(
                    db.query_row(&sql, [&a], |r| r.get::<_, i64>(0))?,
                    0,
                    "{table}"
                );
                assert!(
                    db.query_row(&sql, [&b], |r| r.get::<_, i64>(0))? > 0,
                    "{table}"
                );
            }
            Ok(())
        })
        .unwrap();
    hub.close().await;
}

#[tokio::test]
async fn deletes_missing_repository_and_excludes_it_from_startup_cleanup() {
    let (_dir, hub, repos) = make_hub().await;
    std::fs::remove_dir_all(&repos[0]).unwrap();
    assert_eq!(
        delete(&hub, &repos[0], "owner").await.status(),
        StatusCode::OK
    );
    assert!(!hub.runs.git.mirror_path(&repos[0]).exists());
    let db = hub.state.join("state.db");
    hub.close().await;
    let reopened = Store::open(db).unwrap();
    assert!(!reopened
        .distinct_project_repos_for_cleanup()
        .unwrap()
        .contains(&repos[0].to_string_lossy().into_owned()));
    assert!(
        polyclave_hub::branch_cleanup::run_one_time_cleanup_all_projects(&reopened)
            .iter()
            .all(|(repo, _)| repo != &repos[0].to_string_lossy())
    );
}

#[tokio::test]
async fn refuses_paired_device_and_live_run_without_removing_files() {
    let (_dir, hub, repos) = make_hub().await;
    let (_, ticket) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "phone", 600)
        .unwrap();
    let (_, device) = hub.store.exchange_pairing_ticket(&ticket, None).unwrap();
    assert_eq!(
        delete(&hub, &repos[0], &device).await.status(),
        StatusCode::FORBIDDEN
    );
    let (_, ticket) = hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Ios, "phone", 600)
        .unwrap();
    let (_, remote) = hub
        .store
        .exchange_pairing_ticket(&ticket, Some("peer".into()))
        .unwrap();
    let app = router(hub.clone()).layer(axum::middleware::from_fn_with_state(
        crate::auth::LocalAuth::with_store("owner".into(), 4310, Some(hub.store.clone())),
        crate::auth::require,
    ));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/settings/projects/delete")
                .header("host", "device.example:443")
                .header("tailscale-user-login", "peer")
                .header("authorization", format!("Bearer {remote}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({"repo_cwd":repos[0]}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    hub.store
        .write(|db| {
            db.execute("UPDATE runs SET status='running' WHERE id='r0000000a'", [])?;
            Ok(())
        })
        .unwrap();
    let response = delete(&hub, &repos[0], "owner").await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    use http_body_util::BodyExt;
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&bytes).contains("r0000000a"));
    assert!(hub.runs.git.mirror_path(&repos[0]).exists());
    assert!(hub.state.join("worktrees/r0000000a-a1").exists());
    hub.close().await;
}

#[tokio::test]
async fn owner_delete_waits_for_dispatch_and_a_live_manager_without_cancelling_it() {
    use http_body_util::BodyExt;
    let (_dir, hub, repos) = make_hub().await;
    let repo = &repos[0];
    let repo_text = repo.to_str().unwrap();
    let (owner, _) = hub.store.project_hub(repo_text, "Hub").unwrap();
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"default\"]' WHERE id='builtin-hub'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let manager = hub
        .store
        .register_manager(&owner, "builtin-hub", "default", "Advisor")
        .unwrap();
    let before = snapshot(repo);
    let mirror = hub.runs.git.mirror_path(repo);
    let worktree = hub.state.join("worktrees/r0000000a-a1");
    let checkout = snapshot(&worktree);
    let refs = snapshot(&mirror);
    hub.store
        .hub_enqueue(&manager, "question", "Check this")
        .unwrap();

    // The driver owns the dispatch but has not acquired its SQLite turn yet.
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *hub.lifecycle.claim_fault.lock().unwrap() = Some((entered_tx, release_rx));
    hub.kick(manager.clone());
    tokio::time::timeout(Duration::from_secs(10), entered_rx)
        .await
        .unwrap()
        .unwrap();
    let response = delete(&hub, repo, "owner").await;
    let drained = hub.lifecycle.drained.notified();
    tokio::pin!(drained);
    drained.as_mut().enable();
    release_tx.send(()).unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    tokio::time::timeout(Duration::from_secs(10), drained)
        .await
        .unwrap();

    let claim = hub
        .store
        .hub_claim(&manager, "test", "boot")
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(claim.id, None).unwrap();
    let response = delete(&hub, repo, "owner").await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert!(String::from_utf8_lossy(&bytes).contains("ManagerTurn"));
    assert_eq!(snapshot(repo), before);
    assert_eq!(snapshot(&worktree), checkout);
    assert_eq!(snapshot(&mirror), refs);
    hub.store
        .hub_finish(claim, polyclave_store::HubCompletion::default())
        .unwrap();

    assert_eq!(delete(&hub, repo, "owner").await.status(), StatusCode::OK);
    assert_eq!(snapshot(repo), before);
    assert!(!worktree.exists());
    assert!(!mirror.exists());
    assert_eq!(
        delete(&hub, repo, "owner").await.status(),
        StatusCode::NOT_FOUND
    );
    assert!(hub.store.project_hub(repo_text, "fresh").unwrap().1);
    hub.close().await;
}

#[tokio::test]
async fn owner_retry_after_partial_cleanup_does_not_delete_a_neighbor() {
    use http_body_util::BodyExt;
    let (_dir, hub, repos) = make_hub().await;
    let repo = &repos[0];
    let worktrees = hub.state.join("worktrees");
    let held = hub.state.join("held");
    std::fs::rename(&worktrees, &held).unwrap();
    // A non-directory parent produces an actual, portable filesystem failure.
    std::fs::write(&worktrees, b"not a workspace").unwrap();
    let response = delete(&hub, repo, "owner").await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(
        !serde_json::from_slice::<Value>(&body).unwrap()["cleanup_errors"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(hub
        .store
        .project_hub(repo.to_str().unwrap(), "early")
        .is_err());
    assert_eq!(std::fs::read(&worktrees).unwrap(), b"not a workspace");
    std::fs::remove_file(&worktrees).unwrap();
    std::fs::rename(&held, &worktrees).unwrap();
    let retry = delete(&hub, repo, "owner").await;
    assert_eq!(retry.status(), StatusCode::OK);
    let body = retry.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["cleanup_errors"],
        json!([])
    );
    assert!(!worktrees.join("r0000000a-a1").exists());
    assert!(worktrees.join("r0000000b-a1").exists());
    assert!(hub.runs.git.mirror_path(&repos[1]).exists());
    assert!(
        hub.store
            .project_hub(repo.to_str().unwrap(), "fresh")
            .unwrap()
            .1
    );
    hub.close().await;
}
