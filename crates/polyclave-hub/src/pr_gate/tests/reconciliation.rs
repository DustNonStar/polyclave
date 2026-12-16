use super::*;
use axum::http::StatusCode;

fn approved(fix: &GitFixture) -> PrGateDto {
    let gate = fix
        .store
        .create_pr_gate_with_policy(
            NewPrGate {
                run_id: "run1".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/reconcile".into(),
                base_sha: fix.base_sha.clone(),
                head_sha: fix.good_head_sha.clone(),
                touched_paths: vec!["src/lib.rs".into()],
            },
            None,
            Some(ScmPolicy::Strict),
            None,
        )
        .unwrap();
    fix.store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
        .unwrap();
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    fix.store.approve_pr_gate(&gate.id, &gate.head_sha).unwrap()
}

fn armed(fix: &GitFixture) -> PrGateDto {
    let gate = approved(fix);
    fix.store
        .arm_auto_merge(&gate.id, &gate.head_sha)
        .unwrap()
        .unwrap();
    fix.store.confirm_auto_merge(&gate.id).unwrap()
}

// Only the two endpoints used for recovery. Count every GraphQL request:
// reconciliation must never send a second merge or enable.
struct Remote {
    pr: Mutex<Value>,
    answer: Mutex<(StatusCode, Value)>,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

async fn remote(gate: &PrGateDto) -> (GitHubScmClient, Arc<Remote>) {
    let remote = Arc::new(Remote {
        pr: Mutex::new(json!({
            "number": 42, "node_id": "node-42", "state": "open", "merged": false,
            "html_url": "https://example.invalid/42", "head": {"sha": gate.head_sha},
            "base": {"repo": {"full_name": gate.repo_slug}, "ref": "main", "sha": gate.base_sha},
            "auto_merge": {"merge_method": "squash"}
        })),
        answer: Mutex::new((StatusCode::FORBIDDEN, json!({"message":"forbidden"}))),
        reads: AtomicUsize::new(0),
        writes: AtomicUsize::new(0),
    });
    let app = Router::new()
        .route(
            "/repos/org/repo/pulls/42",
            get(|State(r): State<Arc<Remote>>| async move {
                r.reads.fetch_add(1, Ordering::SeqCst);
                Json(r.pr.lock().unwrap().clone())
            }),
        )
        .route(
            "/graphql",
            post(
                |State(r): State<Arc<Remote>>, Json(body): Json<Value>| async move {
                    r.writes.fetch_add(1, Ordering::SeqCst);
                    assert!(body["query"]
                        .as_str()
                        .unwrap()
                        .contains("disablePullRequestAutoMerge"));
                    assert_eq!(body["variables"]["pullRequestId"], "node-42");
                    let (status, body) = r.answer.lock().unwrap().clone();
                    (status, Json(body))
                },
            ),
        )
        .route(
            "/repos/org/repo/branches/main/protection",
            get(|| async { Json(json!({"required_status_checks":{"contexts":[]}})) }),
        )
        .route(
            "/repos/org/repo/rules/branches/main",
            get(|| async { Json(json!([])) }),
        )
        .route(
            "/repos/org/repo/commits/{sha}/check-runs",
            get(
                |axum::extract::Path(sha): axum::extract::Path<String>| async move {
                    Json(json!({
                        "total_count": 1,
                        "check_runs": [{
                            "id": 1,
                            "name": "build",
                            "app": {"id": 45},
                            "head_sha": sha,
                            "status": "completed",
                            "conclusion": "success"
                        }]
                    }))
                },
            ),
        )
        .route(
            "/repos/org/repo/commits/{sha}/status",
            get(
                |axum::extract::Path(sha): axum::extract::Path<String>| async move {
                    Json(json!({"sha": sha, "total_count": 0, "statuses": [], "state": "pending"}))
                },
            ),
        )
        .with_state(remote.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = GitHubScmClient::new(
        GitHubConfig::new(SecretToken::new("fixture"), None)
            .with_base_urls(&url, format!("{url}/graphql")),
    )
    .unwrap();
    (client, remote)
}

fn pending_disable(store: &Store, id: &str) {
    let gate = store.pr_gate(id).unwrap();
    assert!(gate.auto_merge_armed);
    assert_eq!(gate.status, PrGateStatus::AutoMergeArmed);
    assert_eq!(
        store.pr_gate_remote_intent(id).unwrap().as_deref(),
        Some("disable")
    );
}

#[tokio::test]
async fn rejected_or_ambiguous_disable_survives_restart_until_explicit_acknowledgment() {
    let fix = setup_git_and_store();
    let gate = armed(&fix);
    let (client, remote) = remote(&gate).await;
    assert!(pause_all(&fix.store, &client, None).await.unwrap().paused);
    pending_disable(&fix.store, &gate.id);
    drop(fix.store);
    let store = Store::open(fix._dir.path().join("ledger")).unwrap();
    pending_disable(&store, &gate.id);
    // Local resume must not cancel an unresolved revocation.
    resume_all(&store).unwrap();
    let response = |pr: Value| json!({"data":{"disablePullRequestAutoMerge":{"pullRequest":pr}}});
    let mut calls = 1;
    for answer in [
        json!({"errors":[{"message":"denied"}]}),
        json!({}),
        response(json!({"id":"node-42"})),
        response(json!({"id":"other","autoMergeRequest":null})),
        response(json!({"id":"node-42","merged":true,"autoMergeRequest":null})),
        response(json!({"id":"node-42","autoMergeRequest":{"enabledAt":"now"}})),
    ] {
        *remote.answer.lock().unwrap() = (StatusCode::OK, answer);
        assert_eq!(reconcile_auto_merge(&store, &client).await.unwrap(), 0);
        pending_disable(&store, &gate.id);
        calls += 1;
    }
    *remote.answer.lock().unwrap() = (
        StatusCode::OK,
        response(json!({"id":"node-42","autoMergeRequest":null})),
    );
    assert_eq!(reconcile_auto_merge(&store, &client).await.unwrap(), 1);
    assert_eq!(
        store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Paused
    );
    assert_eq!(store.pr_gate_remote_intent(&gate.id).unwrap(), None);
    assert_eq!(remote.writes.load(Ordering::SeqCst), calls + 1);
    assert_eq!(remote.reads.load(Ordering::SeqCst), calls + 1);
}

#[tokio::test]
async fn readback_distinguishes_missing_wrong_and_merged_from_an_explicitly_disabled_pr() {
    let fix = setup_git_and_store();
    let gate = armed(&fix);
    let (client, remote) = remote(&gate).await;
    remote
        .pr
        .lock()
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("auto_merge");
    pause_all(&fix.store, &client, None).await.unwrap();
    pending_disable(&fix.store, &gate.id);
    for (number, merged, auto_merge) in [
        (42, false, json!(false)),
        (42, false, json!({})),
        (43, false, Value::Null),
        (42, true, Value::Null),
    ] {
        {
            let mut pr = remote.pr.lock().unwrap();
            pr["number"] = json!(number);
            pr["merged"] = json!(merged);
            pr["auto_merge"] = auto_merge;
        }
        assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 0);
        pending_disable(&fix.store, &gate.id);
    }
    remote.pr.lock().unwrap()["merged"] = json!(false);
    assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 1);
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Paused
    );
    assert_eq!(remote.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn observer_can_resolve_a_lost_disable_from_its_normal_read_only() {
    let fix = setup_git_and_store();
    let gate = armed(&fix);
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&gate.head_sha);
    *scm.state.base_sha.lock().unwrap() = gate.base_sha.clone();
    *scm.state.enabled.lock().unwrap() = true;
    scm.state.lose_disable.store(true, Ordering::SeqCst);
    pause_all(&fix.store, scm.as_ref(), None).await.unwrap();
    pending_disable(&fix.store, &gate.id);
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());
    observer.poll_once().await.unwrap();
    pending_disable(&fix.store, &gate.id);
    *scm.state.enabled.lock().unwrap() = false;
    observer.poll_once().await.unwrap();
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Paused
    );
    assert_eq!(fix.store.pr_gate_remote_intent(&gate.id).unwrap(), None);
    assert_eq!(scm.ops(), ["disable"]);
}

#[test]
fn late_readbacks_cannot_settle_a_different_intent_or_rewind_a_merge() {
    let fix = setup_git_and_store();
    let gate = armed(&fix);
    let revoking = fix.store.begin_auto_merge_disable(&gate.id).unwrap();
    assert!(!fix
        .store
        .settle_auto_merge_readback(&gate, None, true)
        .unwrap());
    pending_disable(&fix.store, &gate.id);
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
        .unwrap();
    assert!(!fix
        .store
        .settle_auto_merge_readback(&revoking, Some("disable"), false)
        .unwrap());
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Merged
    );
}

#[tokio::test]
async fn startup_does_not_acknowledge_an_enable_on_a_different_head() {
    let fix = setup_git_and_store();
    let gate = approved(&fix);
    fix.store
        .arm_auto_merge(&gate.id, &gate.head_sha)
        .unwrap()
        .unwrap();
    let (client, remote) = remote(&gate).await;
    remote.pr.lock().unwrap()["head"]["sha"] = json!(fix.bad_head_sha_1);
    assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 0);
    assert_eq!(
        fix.store
            .pr_gate_remote_intent(&gate.id)
            .unwrap()
            .as_deref(),
        Some("enable")
    );
    remote.pr.lock().unwrap()["head"]["sha"] = json!(gate.head_sha);
    assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 1);
    assert!(fix.store.pr_gate(&gate.id).unwrap().auto_merge_armed);
    assert_eq!(fix.store.pr_gate_remote_intent(&gate.id).unwrap(), None);
    assert_eq!(remote.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn restart_reads_a_persisted_approval_before_returning_it_for_fresh_confirmation() {
    for paused in [false, true] {
        let fix = setup_git_and_store();
        // Crash after approve_pr_gate_from, before arm_auto_merge or an
        // immediate merge. The process that saved the approval is gone.
        let gate = approved(&fix);
        assert!(gate.approved_at.is_some());
        assert!(fix.store.armed_pr_gates().unwrap().is_empty());
        if paused {
            fix.store.set_pause(true, None).unwrap();
        }
        drop(fix.store);
        let store = Store::open(fix._dir.path().join("ledger")).unwrap();
        let (client, remote) = remote(&gate).await;
        remote.pr.lock().unwrap()["auto_merge"] = Value::Null;
        assert_eq!(reconcile_auto_merge(&store, &client).await.unwrap(), 1);
        let recovered = store.pr_gate(&gate.id).unwrap();
        assert_eq!(
            recovered.status,
            if paused {
                PrGateStatus::Paused
            } else {
                PrGateStatus::AwaitingHumanApproval
            }
        );
        assert!(recovered.approved_at.is_none());
        assert!(!recovered.auto_merge_armed);
        assert_eq!(store.pr_gate_remote_intent(&gate.id).unwrap(), None);
        assert_eq!(reconcile_auto_merge(&store, &client).await.unwrap(), 0);
        assert_eq!(remote.reads.load(Ordering::SeqCst), 1);
        assert_eq!(remote.writes.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn unregistered_approval_never_replays_an_unknown_or_already_merged_result() {
    let fix = setup_git_and_store();
    let gate = approved(&fix);
    let (client, remote) = remote(&gate).await;
    remote
        .pr
        .lock()
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("auto_merge");
    assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 0);
    assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);
    remote.pr.lock().unwrap()["merged"] = json!(true);
    assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 0);
    // Neither read is permission to mutate anything: only the merge observer
    // may verify and settle a remotely merged PR.
    assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);
    assert_eq!(remote.reads.load(Ordering::SeqCst), 2);
    assert_eq!(remote.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn recovery_does_not_adopt_a_foreign_request_or_reapprove_a_changed_candidate() {
    for problem in ["queued", "closed", "changed"] {
        let fix = setup_git_and_store();
        let gate = approved(&fix);
        let (client, remote) = remote(&gate).await;
        {
            let mut pr = remote.pr.lock().unwrap();
            if problem != "queued" {
                pr["auto_merge"] = Value::Null;
            }
            if problem == "changed" {
                pr["head"]["sha"] = json!(fix.bad_head_sha_1);
            } else if problem == "closed" {
                pr["state"] = json!("closed");
            }
        }
        assert_eq!(reconcile_auto_merge(&fix.store, &client).await.unwrap(), 1);
        let recovered = fix.store.pr_gate(&gate.id).unwrap();
        assert_eq!(recovered.status, PrGateStatus::Escalated);
        assert!(recovered.status_detail.is_some());
        assert!(!recovered.auto_merge_armed);
        assert_eq!(fix.store.pr_gate_remote_intent(&gate.id).unwrap(), None);
        assert_eq!(remote.reads.load(Ordering::SeqCst), 1);
        assert_eq!(remote.writes.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn a_late_approval_readback_cannot_erase_a_new_arm() {
    let fix = setup_git_and_store();
    let old = approved(&fix);
    assert_eq!(
        fix.store.unregistered_pr_approvals().unwrap(),
        std::slice::from_ref(&old)
    );
    fix.store
        .arm_auto_merge(&old.id, &old.head_sha)
        .unwrap()
        .unwrap();
    assert!(!fix
        .store
        .recover_unregistered_pr_approval(&old, None)
        .unwrap());
    assert_eq!(
        fix.store.pr_gate_remote_intent(&old.id).unwrap().as_deref(),
        Some("enable")
    );
    assert!(fix.store.unregistered_pr_approvals().unwrap().is_empty());
}
