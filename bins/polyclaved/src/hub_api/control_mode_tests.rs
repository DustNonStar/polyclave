use super::tests::{
    authed_get, authed_post, daemon_router, hub_driver_idle, setup_git_run_fixture, test_hub,
};
use super::*;
use axum::{body::Body, http::Request};
use polyclave_store::ControlMode;
use tower::ServiceExt;

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

fn hub_repo_cwd(hub: &Hub) -> String {
    hub.store
        .read(|db| {
            Ok(
                db.query_row("SELECT repo_cwd FROM sessions WHERE id='hub'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap()
}

fn table_count(hub: &Hub, table: &str) -> i64 {
    hub.store
        .read(|db| Ok(db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?))
        .unwrap()
}

#[tokio::test]
async fn external_hub_skips_wake_on_offer_pr_gate_and_preserves_event_then_internal_hub_wakes() {
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _base, _head) = setup_git_run_fixture(dir.path(), &hub);
    let repo = hub_repo_cwd(&hub);

    hub.store
        .set_project_control_state(&repo, ControlMode::ExternalHub, Some(1), Some("lead"))
        .unwrap();

    let (entered_tx, mut entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *hub.lifecycle.claim_fault.lock().unwrap() = Some((entered_tx, release_rx));

    hub.offer_pr_gate_for_done_locked(&run_id).await;

    // Event is persisted in SQLite for full internal Hub history.
    let offer_key = format!("pr_gate_offer:{run_id}");
    let persisted: bool = hub
        .store
        .read({
            let offer_key = offer_key.clone();
            move |db| {
                Ok(db.query_row(
                    "SELECT EXISTS(
                         SELECT 1 FROM hub_input_requests h
                         JOIN messages m ON m.id=h.message_id
                         WHERE h.session_id='hub' AND h.request_id=?1
                     )",
                    [offer_key],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap();
    assert!(persisted, "pr_gate_offer event must be persisted");

    // No internal Hub turn was woken or claimed.
    assert!(hub.lifecycle.sessions.lock().unwrap().is_empty());
    assert!(entered_rx.try_recv().is_err());

    // Direct gated wake also stays suppressed while in external_hub mode.
    hub.kick_if_internal_control("hub".into());
    assert!(hub.lifecycle.sessions.lock().unwrap().is_empty());
    assert!(entered_rx.try_recv().is_err());

    // Switching back to internal_hub restores automatic waking immediately.
    hub.store
        .set_project_control_state(&repo, ControlMode::InternalHub, Some(2), None)
        .unwrap();
    hub.kick_if_internal_control("hub".into());

    tokio::time::timeout(Duration::from_secs(5), &mut entered_rx)
        .await
        .expect("internal Hub should wake once restored to internal_hub mode")
        .unwrap();
    let _ = release_tx.send(());
    hub.close().await;
}

#[tokio::test]
async fn external_hub_refuses_all_control_write_tools_and_allows_reads() {
    let (_dir, hub, _rx) = test_hub().await;
    let repo = hub_repo_cwd(&hub);
    hub.store
        .set_project_control_state(&repo, ControlMode::ExternalHub, Some(1), Some("ext-lead"))
        .unwrap();

    let scope = ToolScope::new(1, "hub", "hub", &repo);

    for (name, args) in [
        (
            "create_or_update_ticket",
            json!({
                "title": "Blocked ticket",
                "mandate": {
                    "goal": "should not persist",
                    "allowed_paths": ["src/"],
                    "forbidden_actions": [],
                    "acceptance_criteria": []
                }
            }),
        ),
        (
            "dispatch_task",
            json!({
                "ticket_id": "t-none",
                "hub_session_id": "hub",
                "request_id": "req-1",
                "repo_cwd": repo,
                "base_branch": "main",
                "instructions": "should not run"
            }),
        ),
        (
            "start_council",
            json!({
                "ticket_id": "t-none",
                "level": "detail",
                "preference": "balanced",
                "prompt": "should not start"
            }),
        ),
        (
            "run_pr_gate",
            json!({
                "run_id": "r-none"
            }),
        ),
        (
            "dispatch_remote",
            json!({
                "node_id": "node-none",
                "action": "worker_run",
                "ticket_id": "t-none",
                "request_id": "req-remote-1",
                "instructions": "should not dispatch"
            }),
        ),
    ] {
        let err = hub
            .execute_tool(scope.clone(), name.into(), args.clone(), Stop::default())
            .await
            .expect_err(&format!("{name} must be refused in external_hub mode"));
        assert!(
            matches!(&err, Error::Refused(msg) if msg.contains("external_hub")),
            "unexpected error for {name}: {err:?}"
        );
        // call_tool (MCP path) enforces the same guard.
        let mcp_err = hub.call_tool(&scope, name, args).await.expect_err(&format!(
            "{name} MCP call must be refused in external_hub mode"
        ));
        assert!(
            matches!(&mcp_err, Error::Refused(msg) if msg.contains("external_hub")),
            "unexpected MCP error for {name}: {mcp_err:?}"
        );
    }

    assert_eq!(table_count(&hub, "tickets"), 0);
    assert_eq!(table_count(&hub, "runs"), 0);
    assert_eq!(table_count(&hub, "councils"), 0);
    assert_eq!(table_count(&hub, "pr_gates"), 0);

    // Read-only inspection tools remain allowed.
    let read = hub
        .execute_tool(
            scope.clone(),
            "read_repo_file".into(),
            json!({"rel_path": "hello.txt"}),
            Stop::default(),
        )
        .await
        .expect("read_repo_file must stay allowed in external_hub mode");
    assert!(read.to_string().contains("line1"));

    // Switching back to internal_hub restores write tools.
    hub.store
        .set_project_control_state(&repo, ControlMode::InternalHub, Some(2), None)
        .unwrap();
    let msg = hub
        .store
        .hub_enqueue("hub", "ticket-msg", "do work")
        .unwrap();
    let turn = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    hub.store.hub_authorize(turn.id, None).unwrap();
    let restored_scope = ToolScope::new(turn.id, "hub", "hub", &repo);
    let created = hub
        .execute_tool(
            restored_scope,
            "create_or_update_ticket".into(),
            json!({
                "message_id": msg.id,
                "title": "Restored ticket",
                "mandate": {
                    "goal": "works in internal_hub",
                    "allowed_paths": ["hello.txt"],
                    "forbidden_actions": [],
                    "acceptance_criteria": ["ok"]
                }
            }),
            Stop::default(),
        )
        .await
        .expect("create_or_update_ticket should work once back in internal_hub mode");
    assert!(created.get("id").is_some());
    assert_eq!(table_count(&hub, "tickets"), 1);

    hub.close().await;
}

#[tokio::test]
async fn http_control_mode_endpoints_handle_auth_roundtrip_stale_epoch_and_validation() {
    let (_dir, hub, _rx) = test_hub().await;
    let repo = hub_repo_cwd(&hub);
    let canonical_repo_raw = std::fs::canonicalize(&repo)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let canonical_repo = canonical_repo_raw
        .strip_prefix(r"\\?\UNC\")
        .map(|unc| format!(r"\\{unc}"))
        .or_else(|| canonical_repo_raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or(canonical_repo_raw);
    let app = daemon_router(&hub);
    let encoded_repo = percent_encode(&repo);

    // Unauthenticated requests are rejected with 401.
    let unauth_get = app
        .clone()
        .oneshot(
            Request::get(format!(
                "/api/projects/control-mode?repo_cwd={encoded_repo}"
            ))
            .header("host", "127.0.0.1:4310")
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_get.status(), StatusCode::UNAUTHORIZED);

    let unauth_post = app
        .clone()
        .oneshot(
            Request::post("/api/projects/control-mode")
                .header("host", "127.0.0.1:4310")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"repo_cwd": repo, "control_mode": "external_hub"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_post.status(), StatusCode::UNAUTHORIZED);

    // Default GET returns internal_hub epoch 1.
    let get_res = app
        .clone()
        .oneshot(authed_get(&format!(
            "/api/projects/control-mode?repo_cwd={encoded_repo}"
        )))
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    let initial: Value = serde_json::from_slice(
        &axum::body::to_bytes(get_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(initial["repo_cwd"], canonical_repo);
    assert_eq!(initial["control_mode"], "internal_hub");
    assert_eq!(initial["control_epoch"], 1);
    assert_eq!(initial["primary_controller_kind"], "internal_hub");

    // Validation failures return 400.
    for bad_get in [
        "/api/projects/control-mode",
        "/api/projects/control-mode?repo_cwd=%20%20",
    ] {
        let res = app.clone().oneshot(authed_get(bad_get)).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "GET {bad_get}");
    }
    for bad_body in [
        json!({"repo_cwd": repo, "control_mode": "hybrid_hub"}),
        json!({"repo_cwd": repo, "control_mode": "bogus"}),
        json!({"repo_cwd": "   ", "control_mode": "external_hub"}),
    ] {
        let res = app
            .clone()
            .oneshot(authed_post("/api/projects/control-mode", bad_body.clone()))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "POST {bad_body}");
    }

    // Switch to external_hub with expected_epoch=1.
    let to_ext = app
        .clone()
        .oneshot(authed_post(
            "/api/projects/control-mode",
            json!({
                "repo_cwd": repo,
                "control_mode": "external_hub",
                "expected_epoch": 1,
                "controller_label": "lead-cli"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(to_ext.status(), StatusCode::OK);
    let ext_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(to_ext.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(ext_body["control_mode"], "external_hub");
    assert_eq!(ext_body["control_epoch"], 2);
    assert_eq!(ext_body["primary_controller_kind"], "external_hub");
    assert_eq!(ext_body["primary_controller_label"], "lead-cli");

    // Stale expected_epoch returns 409 Conflict.
    let stale = app
        .clone()
        .oneshot(authed_post(
            "/api/projects/control-mode",
            json!({
                "repo_cwd": repo,
                "control_mode": "internal_hub",
                "expected_epoch": 1
            }),
        ))
        .await
        .unwrap();
    assert_eq!(stale.status(), StatusCode::CONFLICT);

    // Toggle back to internal_hub with expected_epoch=2.
    let to_int = app
        .clone()
        .oneshot(authed_post(
            "/api/projects/control-mode",
            json!({
                "repo_cwd": repo,
                "control_mode": "internal_hub",
                "expected_epoch": 2
            }),
        ))
        .await
        .unwrap();
    assert_eq!(to_int.status(), StatusCode::OK);
    let int_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(to_int.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(int_body["control_mode"], "internal_hub");
    assert_eq!(int_body["control_epoch"], 3);
    assert_eq!(int_body["primary_controller_kind"], "internal_hub");
    assert_eq!(int_body["primary_controller_label"], "");

    // Confirm GET reflects updated state.
    let after_res = app
        .clone()
        .oneshot(authed_get(&format!(
            "/api/projects/control-mode?repo_cwd={encoded_repo}"
        )))
        .await
        .unwrap();
    assert_eq!(after_res.status(), StatusCode::OK);
    let after_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(after_res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(after_body, int_body);

    hub.close().await;
}

async fn open_test_hub_at(state_dir: &std::path::Path, db_path: &std::path::Path) -> Hub {
    let store = Store::open(db_path).unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(polyclave_core::mirror::MirrorManager::new(state_dir).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        state_dir,
        "fixture-host".into(),
        polyclave_core::runner::RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = broadcast::channel(64);
    Hub::new(
        store,
        runs,
        runner,
        "fixture-host".into(),
        state_dir.to_path_buf(),
        stream,
    )
    .await
    .unwrap()
}

fn queued_unclaimed_count(hub: &Hub, session: &str) -> i64 {
    hub.store
        .read({
            let session = session.to_owned();
            move |db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM messages WHERE session_id=?1 AND queued=1 AND turn_id IS NULL",
                    [session],
                    |r| r.get(0),
                )?)
            }
        })
        .unwrap()
}

#[tokio::test]
async fn startup_wake_respects_external_hub_mode_preserves_queue_and_allows_manual_or_restored_wake(
) {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("hub.db");
    let repo_hub = dir.path().join("repo-hub");
    let repo_mgr = dir.path().join("repo-mgr");
    std::fs::create_dir_all(&repo_hub).unwrap();
    std::fs::create_dir_all(&repo_mgr).unwrap();
    let repo_hub_str = repo_hub.to_str().unwrap().to_owned();
    let repo_mgr_str = repo_mgr.to_str().unwrap().to_owned();

    // Seed persistent DB with a hub session, a manager session, queued events,
    // and both projects set to external_hub before daemon restart.
    {
        let store = Store::open(&db_path).unwrap();
        let hub_repo = repo_hub_str.clone();
        let mgr_repo = repo_mgr_str.clone();
        store
            .write(move |db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('api','API','openai_compat','[\"m1\"]','now');",
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub',?1,'api','m1','now')",
                    [&hub_repo],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('mgr','Manager','manager',?1,'api','m1','now')",
                    [&mgr_repo],
                )?;
                Ok(())
            })
            .unwrap();
        store
            .set_project_control_state(
                &repo_hub_str,
                ControlMode::ExternalHub,
                Some(1),
                Some("lead"),
            )
            .unwrap();
        store
            .set_project_control_state(
                &repo_mgr_str,
                ControlMode::ExternalHub,
                Some(1),
                Some("lead"),
            )
            .unwrap();
        store
            .hub_enqueue("hub", "receipt-1", "run completed while external")
            .unwrap();
        store
            .hub_enqueue("mgr", "scm-event-1", "ci finished while external")
            .unwrap();
        let mut idle = store.hub_idle_sessions().unwrap();
        idle.sort();
        assert_eq!(idle, vec!["hub", "mgr"]);
    }

    // Restart #1 in persistent external_hub mode: startup wake must skip both
    // queued internal Hub and Manager sessions without claiming turns.
    let hub_ext = open_test_hub_at(dir.path(), &db_path).await;
    let (entered_tx, mut entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *hub_ext.lifecycle.claim_fault.lock().unwrap() = Some((entered_tx, release_rx));

    hub_ext.wake_idle_sessions_on_startup().unwrap();
    assert!(hub_ext.lifecycle.sessions.lock().unwrap().is_empty());
    assert!(entered_rx.try_recv().is_err());
    assert_eq!(queued_unclaimed_count(&hub_ext, "hub"), 1);
    assert_eq!(queued_unclaimed_count(&hub_ext, "mgr"), 1);
    assert_eq!(table_count(&hub_ext, "turns"), 0);

    // Explicit manual wake still works even while external_hub mode is active.
    hub_ext.kick("hub".into());
    tokio::time::timeout(Duration::from_secs(5), &mut entered_rx)
        .await
        .expect("manual kick must still wake hub in external_hub mode")
        .unwrap();
    let _ = release_tx.send(());
    hub_ext.close().await;

    // Claim fault returned before hub_claim, so queued messages remain intact.
    let store_between = Store::open(&db_path).unwrap();
    let mut idle_between = store_between.hub_idle_sessions().unwrap();
    idle_between.sort();
    assert_eq!(idle_between, vec!["hub", "mgr"]);
    // Switch only repo_hub back to internal_hub; repo_mgr stays external_hub.
    store_between
        .set_project_control_state(&repo_hub_str, ControlMode::InternalHub, Some(2), None)
        .unwrap();
    drop(store_between);

    // Restart #2: startup wake claims the internal_hub session while keeping
    // the external_hub manager session suppressed and queued.
    let hub_mixed = open_test_hub_at(dir.path(), &db_path).await;
    let (entered_tx2, mut entered_rx2) = tokio::sync::oneshot::channel();
    let (release_tx2, release_rx2) = tokio::sync::oneshot::channel();
    *hub_mixed.lifecycle.claim_fault.lock().unwrap() = Some((entered_tx2, release_rx2));

    hub_mixed.wake_idle_sessions_on_startup().unwrap();
    tokio::time::timeout(Duration::from_secs(5), &mut entered_rx2)
        .await
        .expect("startup wake must wake session once restored to internal_hub mode")
        .unwrap();
    {
        let active = hub_mixed.lifecycle.sessions.lock().unwrap();
        assert!(active.contains_key("hub"));
        assert!(!active.contains_key("mgr"));
    }
    assert_eq!(queued_unclaimed_count(&hub_mixed, "hub"), 1);
    assert_eq!(queued_unclaimed_count(&hub_mixed, "mgr"), 1);
    assert_eq!(table_count(&hub_mixed, "turns"), 0);
    let _ = release_tx2.send(());
    hub_mixed.close().await;
}

// --- PR gate notices wake the Hub ---------------------------------------------

/// Counts the Hub turns that reach the model.
struct CountingHubProvider(Arc<std::sync::atomic::AtomicUsize>);
impl HubModelProvider for CountingHubProvider {
    fn complete(
        &self,
        _request: HubRequest,
        _events: broadcast::Sender<ProviderEvent>,
    ) -> polyclave_hub::provider::ProviderFuture<'_> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Box::pin(async {
            Ok(HubReply {
                text: "ok".into(),
                ..Default::default()
            })
        })
    }
}

/// A reviewer whose reply never parses, so the gate escalates.
struct UnparsableReviewer;
impl ReviewerExecutor for UnparsableReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> HubResult<()> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        _req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, HubResult<ReviewOutcome>> {
        Box::pin(async { Err(Error::Protocol) })
    }
}

#[derive(Clone, Copy, Debug)]
enum GateEnd {
    AwaitingApproval,
    Escalated,
    Merged,
    Failed,
    /// The task ends without queueing a notice.
    Silent,
}

/// A pending gate on the fixture Run, for a task whose outcome the test chooses.
fn pending_gate(hub: &Hub, run_id: &str, base: String, head: String) -> PrGateDto {
    hub.store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: run_id.into(),
                repo_slug: "local/repo".into(),
                branch: format!("polyclave/{run_id}"),
                base_sha: base,
                head_sha: head,
                touched_paths: vec!["src/lib.rs".into()],
            },
            Some("daily_heterogeneous".into()),
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap()
}

/// Runs one gate task to `end` and returns the gate once the task has finished.
/// The review outcomes go through the route and the real gate; the others end
/// the same spawned task with a chosen result.
async fn finish_gate_task(hub: &Hub, dir: &std::path::Path, end: GateEnd) -> PrGateDto {
    let (run_id, base, head) = setup_git_run_fixture(dir, hub);
    let gate_id = match end {
        GateEnd::AwaitingApproval | GateEnd::Escalated => {
            // With the AI review off a per_run gate queues its approval notice.
            let mode = if matches!(end, GateEnd::Escalated) {
                ReviewMode::DailyHeterogeneous
            } else {
                ReviewMode::Off
            };
            hub.store
                .set_review_policy_with_auto_gate(
                    mode,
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
            hub.set_reviewer(Arc::new(UnparsableReviewer));
            let res = daemon_router(hub)
                .oneshot(authed_post(
                    &format!("/api/pr-gates/{run_id}/run"),
                    json!({}),
                ))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            hub.store.list_pr_gates().unwrap().pop().unwrap().id
        }
        GateEnd::Merged | GateEnd::Failed | GateEnd::Silent => {
            let gate = pending_gate(hub, &run_id, base, head);
            let (store, done) = (hub.store.clone(), gate.clone());
            hub.spawn_pr_gate_task(
                gate.id.clone(),
                Some("hub".into()),
                hub.pr_gate_deps(true).unwrap(),
                async move {
                    match end {
                        GateEnd::Failed => return Err(Error::Transport),
                        GateEnd::Merged => {
                            store
                                .hub_enqueue_external(
                                    "hub",
                                    &format!("pr_gate:{}:merged", done.id),
                                    "PR gate merged",
                                )
                                .unwrap();
                        }
                        _ => {}
                    }
                    Ok(done)
                },
            )
            .await
            .unwrap();
            gate.id
        }
    };
    hub.wait_pr_gate(&gate_id).await;
    hub.store.pr_gate(&gate_id).unwrap()
}

/// (notices this gate queued, of those how many a turn has claimed)
fn gate_notice_counts(hub: &Hub, gate_id: &str) -> (i64, i64) {
    let prefix = format!("pr_gate:{gate_id}:%");
    hub.store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT count(*), count(m.turn_id) FROM hub_input_requests h
                 JOIN messages m ON m.id=h.message_id
                 WHERE h.session_id='hub' AND h.request_id LIKE ?1",
                [prefix],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap()
}

fn assert_gate_status(gate: &PrGateDto, end: GateEnd) {
    use polyclave_proto::PrGateStatus::{AwaitingHumanApproval, Escalated, Failed};
    match end {
        GateEnd::AwaitingApproval => assert_eq!(gate.status, AwaitingHumanApproval, "{gate:?}"),
        GateEnd::Escalated => assert_eq!(gate.status, Escalated, "{gate:?}"),
        GateEnd::Failed => assert_eq!(gate.status, Failed, "{gate:?}"),
        GateEnd::Merged | GateEnd::Silent => {}
    }
}

#[tokio::test]
async fn pr_gate_notices_wake_the_internal_hub_once_without_a_loop() {
    for end in [
        GateEnd::AwaitingApproval,
        GateEnd::Escalated,
        GateEnd::Merged,
        GateEnd::Failed,
    ] {
        let (dir, hub, _rx) = test_hub().await;
        let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        hub.set_test_provider(Arc::new(CountingHubProvider(turns.clone())));

        let gate = finish_gate_task(&hub, dir.path(), end).await;
        assert_gate_status(&gate, end);
        hub_driver_idle(&hub).await;

        assert_eq!(
            gate_notice_counts(&hub, &gate.id),
            (1, 1),
            "{end:?}: one notice, claimed by the automatic wake"
        );
        assert_eq!(queued_unclaimed_count(&hub, "hub"), 0, "{end:?}");
        assert_eq!(table_count(&hub, "hub_turn_profiles"), 1, "{end:?}");
        assert_eq!(
            turns.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "{end:?}"
        );

        // A second wake finds an empty queue and starts nothing.
        hub.kick_if_internal_control("hub".into());
        hub_driver_idle(&hub).await;
        assert_eq!(gate_notice_counts(&hub, &gate.id), (1, 1), "{end:?}");
        assert_eq!(
            turns.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "{end:?}"
        );
        hub.close().await;
    }
}

#[tokio::test]
async fn pr_gate_task_without_a_notice_starts_no_hub_turn() {
    let (dir, hub, _rx) = test_hub().await;
    let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    hub.set_test_provider(Arc::new(CountingHubProvider(turns.clone())));
    let gate = finish_gate_task(&hub, dir.path(), GateEnd::Silent).await;
    hub_driver_idle(&hub).await;
    assert_eq!(gate_notice_counts(&hub, &gate.id), (0, 0));
    assert_eq!(table_count(&hub, "hub_turn_profiles"), 0);
    assert_eq!(turns.load(std::sync::atomic::Ordering::SeqCst), 0);
    hub.close().await;
}

#[tokio::test]
async fn pr_gate_notices_stay_queued_without_a_wake_in_external_hub_mode() {
    for end in [
        GateEnd::AwaitingApproval,
        GateEnd::Escalated,
        GateEnd::Merged,
        GateEnd::Failed,
    ] {
        let (dir, hub, _rx) = test_hub().await;
        let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        hub.set_test_provider(Arc::new(CountingHubProvider(turns.clone())));
        let repo = hub_repo_cwd(&hub);
        hub.store
            .set_project_control_state(&repo, ControlMode::ExternalHub, Some(1), Some("lead"))
            .unwrap();

        let gate = finish_gate_task(&hub, dir.path(), end).await;
        assert_gate_status(&gate, end);
        // The wake decision is made inside the finished task, so no later wake
        // can still be on its way.
        assert!(
            hub.lifecycle.sessions.lock().unwrap().is_empty(),
            "{end:?}: external_hub must not start a Hub driver"
        );
        assert_eq!(gate_notice_counts(&hub, &gate.id), (1, 0), "{end:?}");
        assert_eq!(table_count(&hub, "hub_turn_profiles"), 0, "{end:?}");

        // Back in internal_hub, the kept notice is claimed exactly once.
        hub.store
            .set_project_control_state(&repo, ControlMode::InternalHub, Some(2), None)
            .unwrap();
        hub.kick_if_internal_control("hub".into());
        hub_driver_idle(&hub).await;
        assert_eq!(gate_notice_counts(&hub, &gate.id), (1, 1), "{end:?}");
        assert_eq!(
            turns.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "{end:?}"
        );
        hub.close().await;
    }
}
