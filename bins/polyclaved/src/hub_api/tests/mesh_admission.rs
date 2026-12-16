use super::*;

#[tokio::test]
async fn mesh_replay_and_status_belong_only_to_the_admitting_node() {
    let f = mesh_cap_fixture().await;
    approve(&f.remote, &f.repo, &["own"], false, None);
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
    approve(&p.remote, &p.repo, &["hub/first", "hub/retry"], true, None);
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
    let changes: [fn(&Store); 5] = [
        |store| {
            store
                .write(|db| {
                    db.execute(
                        "UPDATE tickets SET mandate_json=?1 WHERE id='approved-waiting'",
                        [json!({
                            "goal":"Different scope", "allowed_paths":["other.md"],
                            "acceptance_criteria":[], "forbidden_actions":[]
                        })
                        .to_string()],
                    )?;
                    Ok(())
                })
                .unwrap();
        },
        |store| {
            store.set_pause(true, None).unwrap();
        },
        |store| {
            store.revoke_mesh_node("node-win").unwrap();
        },
        |store| {
            let probe = store
                .mesh_probe_targets()
                .unwrap()
                .into_iter()
                .find(|p| p.node().id == "node-win")
                .unwrap();
            store.update_mesh_node_status(probe, false).unwrap();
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
        approve(&f.remote, &f.repo, &["waiting"], false, None);
        let request = RunRequest {
            hub_session_id: session,
            request_id: "waiting".into(),
            repo_cwd: f.repo.clone().into(),
            instructions: input.instructions.clone(),
            vendor: Vendor::Codex,
            model: None,
            reasoning_effort: None,
            base_branch: "main".into(),
            ticket_id: Some("approved-waiting".into()),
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
        assert_eq!(ticket_use(store, "approved-waiting").0, 0);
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
    approve(&p.remote, &p.repo, &["hub/simultaneous"], true, None);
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

#[tokio::test]
async fn mesh_worker_run_cannot_invent_an_approval_or_a_project() {
    let f = mesh_cap_fixture().await;
    let counts = || {
        f.remote
            .store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT (SELECT COUNT(*) FROM sessions), (SELECT COUNT(*) FROM tickets),
                    (SELECT COUNT(*) FROM runs), (SELECT COUNT(*) FROM mesh_admissions)",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    },
                )?)
            })
            .unwrap()
    };
    let before = counts();
    let mut req = (f.request)("unapproved");
    req["instructions"] = json!("Only update CHANGELOG.md.");
    req["allowed_paths"] = json!(["CHANGELOG.md"]);
    req["ticket_id"] = json!("not-host-approved");
    let (code, _) = post_mesh_dispatch(&f.remote, req).await;
    assert_eq!(code, StatusCode::FORBIDDEN);
    assert_eq!(counts(), before);
    assert_eq!(
        f.remote
            .store
            .mesh_node_limit("node-win")
            .unwrap()
            .active_runs,
        0
    );
    f.remote.close().await;
}

// Supply explicit receiver-local approvals for the positive loopback cases.
// Nothing in the network request can create or broaden one of these records.
pub(super) fn approve(hub: &Hub, repo: &str, ids: &[&str], forwarded: bool, model: Option<&str>) {
    for id in ids {
        grant(hub, repo, id, forwarded, model, json!(["CHANGELOG.md"]));
    }
}

fn grant(hub: &Hub, repo: &str, id: &str, forwarded: bool, model: Option<&str>, paths: Value) {
    let (session, _) = hub.store.project_hub(repo, "Hub").unwrap();
    let ticket = format!("approved-{id}");
    insert_ticket(&hub.store, &ticket, &session, repo, 1, "active");
    let (_, mut mandate) = hub.store.hub_ticket_mandate(&ticket).unwrap();
    if mandate["allowed_paths"] != paths {
        mandate["allowed_paths"] = paths;
        let (key, value) = (ticket.clone(), mandate.to_string());
        hub.store
            .write(move |db| {
                db.execute(
                    "UPDATE tickets SET mandate_json=?1 WHERE id=?2",
                    params![value, key],
                )?;
                Ok(())
            })
            .unwrap();
    }
    let task = "Add a CHANGELOG entry.";
    let instructions = if forwarded {
        hub.triage
            .remote_ticket(&session, &ticket, repo, task, false)
            .unwrap()
            .1
    } else {
        task.to_owned()
    };
    let approval = crate::hub_api::http::MeshWriteGrant {
        snapshot: hub.store.mesh_admission_snapshot("node-win").unwrap(),
        session,
        ticket,
        mandate,
        request_id: id.into(),
        repo: repo.into(),
        vendor: "codex".into(),
        model: model.map(str::to_owned),
        base_branch: "main".into(),
        instructions,
    };
    hub.mesh_write_grants
        .lock()
        .unwrap()
        .push(Arc::new(approval));
}

#[tokio::test]
async fn mesh_only_exact_host_scoped_work_can_spend_a_ticket() {
    let f = mesh_cap_fixture().await;
    let store = &f.remote.store;
    for (id, paths) in [
        ("omitted", Value::Null),
        ("empty", json!([])),
        ("blank", json!([" "])),
        ("root", json!(["."])),
        ("broad", json!(["**"])),
        ("absolute", json!(["/other"])),
        ("outside", json!(["../other"])),
    ] {
        grant(&f.remote, &f.repo, id, false, None, paths);
        let (code, _) = post_mesh_dispatch(&f.remote, (f.request)(id)).await;
        assert!(!code.is_success(), "{id}");
        assert_eq!(ticket_use(store, &format!("approved-{id}")).0, 0);
    }
    approve(&f.remote, &f.repo, &["exact"], false, None);
    let mut substituted = (f.request)("exact");
    substituted["instructions"] = json!("Different instructions.");
    assert_eq!(
        post_mesh_dispatch(&f.remote, substituted).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(ticket_use(store, "approved-exact").0, 0);
    assert!(f.remote.runs.list().unwrap().is_empty());
    assert_eq!(store.mesh_node_limit("node-win").unwrap().active_runs, 0);
    let id = admit_running(&f, "exact").await;
    let run = f.remote.runs.get(&id).unwrap();
    assert_eq!(run.ticket_id, "approved-exact");
    let (_, scope) = store.hub_ticket_mandate(&run.ticket_id).unwrap();
    assert_eq!(scope["allowed_paths"], json!(["CHANGELOG.md"]));
    assert_eq!(ticket_use(store, &run.ticket_id).0, 1);
    // Losing the transient grant cannot create more work. An exact replay
    // for an admitted node still resolves the old Run without a second debit.
    f.remote.mesh_write_grants.lock().unwrap().clear();
    let (code, answer) = post_mesh_dispatch(&f.remote, (f.request)("exact")).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(answer["run_id"], id);
    assert_eq!(ticket_use(store, &run.ticket_id).0, 1);
    assert_eq!(
        post_mesh_dispatch(&f.remote, (f.request)("other")).await.0,
        StatusCode::FORBIDDEN
    );
    store.revoke_mesh_node("node-win").unwrap();
    assert_eq!(
        post_mesh_dispatch(&f.remote, (f.request)("exact")).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(f.remote.runs.list().unwrap().len(), 1);
    assert_eq!(store.mesh_node_limit("node-win").unwrap().active_runs, 1);
    f.remote.close().await;
}
