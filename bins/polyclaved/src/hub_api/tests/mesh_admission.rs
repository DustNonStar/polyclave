use super::*;

#[tokio::test]
async fn mesh_replay_and_status_belong_only_to_the_admitting_node() {
    let f = mesh_cap_fixture().await;
    let run_id = admit_running(&f, "own").await;
    f.remote
        .store
        .upsert_mesh_node(mesh_node("other", "http://127.0.0.1:2".into(), &[&f.repo]))
        .unwrap();
    let token = |id: &str| {
        f.remote
            .mesh_policy()
            .issue(polyclave_mesh::MeshScope {
                node_id: id.into(),
                allowed_repos: vec![f.repo.clone()],
                allowed_actions: vec!["worker_run".into(), "run_status".into()],
                expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
            })
            .unwrap()
    };
    let mut req = (f.request)("own");
    req["token"] = json!(token("other"));
    let (code, _) = post_mesh_dispatch(&f.remote, req.clone()).await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    req["action"] = json!("run_status");
    req["run_id"] = json!(run_id);
    let (code, _) = post_mesh_dispatch(&f.remote, req.clone()).await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    req["token"] = json!(token("node-win"));
    let (code, answer) = post_mesh_dispatch(&f.remote, req).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(answer["run_id"], run_id);
    let mut changed = (f.request)("own");
    changed["instructions"] = json!("Different work");
    let (code, _) = post_mesh_dispatch(&f.remote, changed).await;
    assert!(!code.is_success());
    assert_eq!(f.remote.runs.list().unwrap().len(), 1);
    assert_eq!(
        f.remote
            .store
            .mesh_node_limit("node-win")
            .unwrap()
            .active_runs,
        1
    );
    assert_eq!(
        f.remote.store.mesh_node_limit("other").unwrap().active_runs,
        0
    );
    f.remote.close().await;
}

#[tokio::test]
async fn mesh_retry_after_limit_rejects_changed_work_without_another_debit() {
    let p = mesh_pair().await;
    insert_ticket(&p.primary.store, "bounded", "hub", &p.repo, 3, "active");
    let scope = ToolScope::new(1, "hub", "hub", &p.repo);
    p.remote
        .store
        .set_mesh_node_concurrency("node-win", 1)
        .unwrap();
    let first = p
        .primary
        .call_tool(
            &scope,
            "dispatch_remote",
            remote_worker_run("bounded", "first"),
        )
        .await
        .unwrap();
    let first = first["run_id"].as_str().unwrap();
    mesh_run_settled(&p.remote, first).await;
    force_run_status(&p.remote, first, "running");
    let retry = remote_worker_run("bounded", "retry");
    assert!(matches!(
        p.primary
            .call_tool(&scope, "dispatch_remote", retry.clone())
            .await,
        Err(Error::Http { status: 429, .. })
    ));
    force_run_status(&p.remote, first, "done");
    let mut changed = retry.clone();
    changed["instructions"] = json!("Different work");
    assert!(p
        .primary
        .call_tool(&scope, "dispatch_remote", changed)
        .await
        .is_err());
    assert_eq!(p.remote.runs.list().unwrap().len(), 1);
    assert_eq!(ticket_use(&p.primary.store, "bounded").0, 2);
    p.primary
        .call_tool(&scope, "dispatch_remote", retry)
        .await
        .unwrap();
    assert_eq!(p.remote.runs.list().unwrap().len(), 2);
    assert_eq!(ticket_use(&p.primary.store, "bounded").0, 2);
    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}

// A deterministic interleaving: the host commits a policy change after the
// real preflight passes but before accept_guarded starts its write.
struct ChangeAfterCheck {
    guard: crate::hub_api::http::MeshNodeCapacity,
    store: Store,
    change: fn(&Store),
}

impl polyclave_core::runs::AdmissionGuard for ChangeAfterCheck {
    fn check(&self, db: &rusqlite::Connection) -> polyclave_store::Result<()> {
        self.guard.check(db)?;
        (self.change)(&self.store);
        Ok(())
    }

    fn admitted(&self, db: &rusqlite::Connection, id: &str) -> polyclave_store::Result<()> {
        self.guard.admitted(db, id)
    }
}

#[tokio::test]
async fn mesh_policy_change_before_commit_rolls_back_the_whole_reservation() {
    let changes: [fn(&Store); 4] = [
        |store| {
            store.set_pause(true, None).unwrap();
        },
        |store| {
            store.revoke_mesh_node("node-win").unwrap();
        },
        |store| {
            store
                .update_mesh_node_status("node-win", polyclave_proto::MeshNodeStatus::Offline)
                .unwrap();
        },
        |store| {
            let repo = store.get_mesh_node("node-win").unwrap().allowed_repos[0].clone();
            let mut edited = mesh_node("node-win", "http://127.0.0.1:1".into(), &[&repo]);
            edited.allowed_actions = vec!["run_status".into()];
            store.upsert_mesh_node(edited).unwrap();
        },
    ];
    for change in changes {
        let f = mesh_cap_fixture().await;
        let store = &f.remote.store;
        let snapshot = store.mesh_admission_snapshot("node-win").unwrap();
        let input: polyclave_mesh::RemoteDispatchRequest =
            serde_json::from_value((f.request)("waiting")).unwrap();
        let (session, _) = store.project_hub(&f.repo, "Hub").unwrap();
        insert_ticket(store, "before-commit", &session, &f.repo, 1, "active");
        let request = RunRequest {
            hub_session_id: session,
            request_id: "waiting".into(),
            repo_cwd: f.repo.clone().into(),
            instructions: input.instructions.clone(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            base_branch: "main".into(),
            ticket_id: Some("before-commit".into()),
            review_only: false,
        };
        let guard = ChangeAfterCheck {
            guard: crate::hub_api::http::MeshNodeCapacity::new(&f.remote, snapshot, &input),
            store: store.clone(),
            change,
        };
        assert!(matches!(
            f.remote.runs.accept_guarded(request, Some(Arc::new(guard))),
            Err(polyclave_store::Error::ConflictError)
        ));
        assert_eq!(ticket_use(store, "before-commit").0, 0);
        assert!(f.remote.runs.list().unwrap().is_empty());
        assert_eq!(store.mesh_node_limit("node-win").unwrap().active_runs, 0);
        let rows: (i64,i64) = store.read(|db| Ok(db.query_row("SELECT (SELECT COUNT(*) FROM mesh_admissions), (SELECT COUNT(*) FROM sessions WHERE role='worker')",[],|r| Ok((r.get(0)?,r.get(1)?)))?)).unwrap();
        assert_eq!(rows, (0, 0));
        f.remote.close().await;
    }
}

#[tokio::test]
async fn mesh_simultaneous_retries_keep_the_last_debit_and_run_unique() {
    let p = mesh_pair().await;
    insert_ticket(&p.primary.store, "single", "hub", &p.repo, 1, "active");
    let scope = ToolScope::new(1, "hub", "hub", &p.repo);
    let work = remote_worker_run("single", "simultaneous");
    let (a, b) = tokio::join!(
        p.primary.call_tool(&scope, "dispatch_remote", work.clone()),
        p.primary.call_tool(&scope, "dispatch_remote", work),
    );
    assert_eq!(a.unwrap()["run_id"], b.unwrap()["run_id"]);
    assert_eq!(ticket_use(&p.primary.store, "single"), (1, "active".into()));
    assert_eq!(p.remote.runs.list().unwrap().len(), 1);
    p.srv.abort();
    p.remote.close().await;
    p.primary.close().await;
}
