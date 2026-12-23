//! A stop anywhere in the landing of a local per-run result: the approval
//! route, a real repository, then a new Hub on the same store.
use super::*;
use axum::{body::Body, http::Request};
use polyclave_proto::{PrGateStatus, ScmPolicy};

struct Landing {
    dir: tempfile::TempDir,
    hub: Hub,
    gate: String,
    run: String,
    head: String,
}

fn sql(hub: &Hub, sql: &'static str) {
    hub.store
        .write(move |db| {
            db.execute_batch(sql)?;
            Ok(())
        })
        .unwrap();
}

/// Runs the real review pipeline for a local per-run gate. `before` is SQL that
/// is in force while it runs.
async fn reviewed(before: Option<&'static str>) -> Landing {
    let (dir, hub, _rx) = test_hub().await;
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            ScmPolicy::LocalOnly,
        )
        .unwrap();
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    let (run, _, head) = setup_git_run_fixture(dir.path(), &hub);
    let origin_run = run.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json='[]',push_urls_json='[]' WHERE run_id=?1",
                [&origin_run],
            )?;
            Ok(())
        })
        .unwrap();
    if let Some(statement) = before {
        sql(&hub, statement);
    }
    let response = daemon_router(&hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run}/run"),
            json!({"hub_session_id": "hub"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let gate = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    hub.wait_pr_gate(&gate).await;
    Landing {
        dir,
        hub,
        gate,
        run,
        head,
    }
}

pub(super) async fn approve(hub: &Hub, gate: &str, head: &str) -> StatusCode {
    let request: Request<Body> = authed_post(
        &format!("/api/pr-gates/{gate}/approve"),
        json!({"expected_sha": head, "hub_session_id": "hub"}),
    );
    daemon_router(hub).oneshot(request).await.unwrap().status()
}

/// A new process: nothing of the old Hub but what is on disk.
pub(super) async fn restart(dir: &FsPath, hub: Hub) -> Hub {
    hub.close().await;
    drop(hub);
    let store = Store::open(dir.join("hub.db")).unwrap();
    let runs = RunManager::new(store.clone(), Arc::new(MirrorManager::new(dir).unwrap()));
    let runner = TurnRunner::new(
        runs.clone(),
        dir,
        "restart".into(),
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
    let (stream, _) = broadcast::channel(64);
    Hub::new(
        store,
        runs,
        runner,
        "restart".into(),
        dir.to_path_buf(),
        stream,
    )
    .await
    .unwrap()
}

/// Status, approval receipts, journal step, ticket status, approval notices and
/// closing notices.
fn facts(hub: &Hub, gate: &str) -> (String, i64, Option<String>, String, i64, i64) {
    let gate = gate.to_owned();
    hub.store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT status,
                     json_array_length(COALESCE(approval_history_json,'[]')),
                     json_extract(settlement_json,'$.next'),
                     (SELECT status FROM tickets WHERE id='t-gate'),
                     (SELECT count(*) FROM messages WHERE source='host' AND text LIKE 'PR gate % approved locally:%'),
                     (SELECT count(*) FROM messages WHERE source='host' AND text LIKE 'Ticket t-gate closed:%')
                 FROM pr_gates WHERE id=?1",
                [&gate],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )?)
        })
        .unwrap()
}

fn landed() -> (String, i64, Option<String>, String, i64, i64) {
    (
        "merged".into(),
        1,
        Some("Complete".into()),
        "done".into(),
        1,
        1,
    )
}

fn result_reflog(landing: &Landing) -> String {
    git_cmd(
        &landing.dir.path().join("repo"),
        &["reflog", "show", &format!("polyclave/{}", landing.run)],
    )
}

#[tokio::test]
async fn local_result_landing_survives_a_stop_at_every_boundary() {
    // The stop, and the gate status that it leaves behind.
    for (stop, left) in [
        // The result branch has moved, nothing is recorded yet.
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF status ON pr_gates
             WHEN NEW.status='merged' BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            "awaiting_human_approval",
        ),
        // The journal cannot be written: publication is not recorded either.
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF settlement_json ON pr_gates
             WHEN OLD.settlement_json IS NULL BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            "awaiting_human_approval",
        ),
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF status ON tickets
             WHEN NEW.status='done' BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            "merged",
        ),
        (
            "CREATE TRIGGER stop BEFORE INSERT ON messages
             WHEN NEW.text LIKE 'PR gate % approved locally:%' BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            "merged",
        ),
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF settlement_json ON pr_gates
             WHEN json_extract(NEW.settlement_json,'$.next')='Complete'
             BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            "merged",
        ),
    ] {
        let mut landing = reviewed(None).await;
        let (gate, head) = (landing.gate.clone(), landing.head.clone());
        sql(&landing.hub, stop);
        assert_ne!(
            approve(&landing.hub, &gate, &head).await,
            StatusCode::OK,
            "{stop}"
        );
        let stopped = facts(&landing.hub, &gate);
        assert_eq!(stopped.0, left, "{stop}");
        // A publication and its journal exist together or not at all.
        assert_eq!(stopped.1, i64::from(left == "merged"), "{stop}");
        assert_eq!(stopped.2.is_some(), left == "merged", "{stop}");
        let published = result_reflog(&landing);

        sql(&landing.hub, "DROP TRIGGER stop");
        landing.hub = restart(landing.dir.path(), landing.hub).await;
        for _ in 0..2 {
            assert_eq!(
                approve(&landing.hub, &gate, &head).await,
                StatusCode::OK,
                "{stop}"
            );
            assert_eq!(facts(&landing.hub, &gate), landed(), "{stop}");
        }
        assert_eq!(result_reflog(&landing), published, "{stop}");
        landing.hub.close().await;
    }
}

#[tokio::test]
async fn simultaneous_approvals_publish_once() {
    let landing = reviewed(None).await;
    let (first, second) = tokio::join!(
        approve(&landing.hub, &landing.gate, &landing.head),
        approve(&landing.hub, &landing.gate, &landing.head),
    );
    assert_eq!((first, second), (StatusCode::OK, StatusCode::OK));
    assert_eq!(facts(&landing.hub, &landing.gate), landed());
    landing.hub.close().await;
}

#[tokio::test]
async fn reviewed_local_gate_reaches_the_human_in_one_write() {
    // Any write of `approved` would be a place to stop with nobody to act.
    let landing = reviewed(Some(
        "CREATE TRIGGER no_approved BEFORE UPDATE OF status ON pr_gates
         WHEN NEW.status='approved' BEGIN SELECT RAISE(ABORT, 'approved'); END;",
    ))
    .await;
    assert_eq!(
        landing.hub.store.pr_gate(&landing.gate).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    landing.hub.close().await;
}

#[tokio::test]
async fn startup_returns_an_interrupted_hand_over_to_the_human() {
    let mut landing = reviewed(None).await;
    let (gate, head) = (landing.gate.clone(), landing.head.clone());
    // What a stop between the two writes of an earlier version left behind.
    landing
        .hub
        .store
        .set_pr_gate_status(&gate, PrGateStatus::Approved)
        .unwrap();
    landing.hub = restart(landing.dir.path(), landing.hub).await;
    landing.hub.recover_job_branch_gates().await;
    let recovered = landing.hub.store.pr_gate(&gate).unwrap();
    assert_eq!(recovered.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(recovered.head_sha, head);
    assert_eq!(recovered.approved_at, None);
    assert_eq!(facts(&landing.hub, &gate).1, 0, "recovery approves nothing");
    assert_eq!(approve(&landing.hub, &gate, &head).await, StatusCode::OK);
    assert_eq!(facts(&landing.hub, &gate), landed());
    landing.hub.close().await;
}

#[tokio::test]
async fn startup_leaves_a_hosted_or_already_approved_gate_alone() {
    let landing = reviewed(None).await;
    let gate = landing.gate.clone();
    landing
        .hub
        .store
        .set_pr_gate_status(&gate, PrGateStatus::Approved)
        .unwrap();
    for change in [
        "UPDATE pr_gates SET scm_policy='single_account'",
        "UPDATE pr_gates SET scm_policy='local_only', approved_at='2026-12-01T00:00:00Z'",
    ] {
        sql(&landing.hub, change);
        landing.hub.recover_job_branch_gates().await;
        assert_eq!(
            landing.hub.store.pr_gate(&gate).unwrap().status,
            PrGateStatus::Approved,
            "{change}"
        );
    }
    landing.hub.close().await;
}

#[tokio::test]
async fn startup_needs_the_reviewers_approval_of_that_commit() {
    let landing = reviewed(None).await;
    let gate = landing.gate.clone();
    landing
        .hub
        .store
        .set_pr_gate_status(&gate, PrGateStatus::Approved)
        .unwrap();
    for change in [
        "UPDATE pr_reviews SET verdict='revise'",
        "UPDATE pr_reviews SET verdict='approve', reviewed_sha='another'",
        "DELETE FROM pr_reviews",
    ] {
        sql(&landing.hub, change);
        landing.hub.recover_job_branch_gates().await;
        assert_eq!(
            landing.hub.store.pr_gate(&gate).unwrap().status,
            PrGateStatus::Approved,
            "{change}"
        );
    }
    landing.hub.close().await;
}

#[tokio::test]
async fn published_gate_without_a_journal_is_never_settled_by_itself() {
    let landing = reviewed(None).await;
    let (gate, head) = (landing.gate.clone(), landing.head.clone());
    // What an earlier version left when it stopped before the journal.
    sql(
        &landing.hub,
        "UPDATE pr_gates SET status='merged', result_published_sha=head_sha",
    );
    landing.hub.recover_job_branch_gates().await;
    assert_eq!(
        approve(&landing.hub, &gate, &head).await,
        StatusCode::OK,
        "the gate stays readable"
    );
    assert_eq!(
        facts(&landing.hub, &gate),
        ("merged".into(), 0, None, "active".into(), 0, 0)
    );
    landing.hub.close().await;
}

/// Recovery waits for the lock under which a gate of that kind is started, then
/// decides on what it finds there. `gate` waits for the human.
pub(super) async fn hand_over_respects_current_state(hub: &Hub, gate: &str, key: &str) {
    let status = || hub.store.pr_gate(gate).unwrap().status;
    let notices = || {
        let messages = hub.store.hub_messages("hub").unwrap();
        messages
            .iter()
            .filter(|m| m.text.contains("review finished before an interruption"))
            .count()
    };
    // The earlier version stopped before the notice, which is sent only once.
    sql(hub, "DELETE FROM hub_input_requests; DELETE FROM messages");
    hub.store
        .set_pr_gate_status(gate, PrGateStatus::Approved)
        .unwrap();

    // Another owner still runs the gate.
    let running = tokio::spawn(std::future::pending());
    hub.lifecycle
        .pr_gate_tasks
        .lock()
        .await
        .insert(gate.to_owned(), running);
    hub.recover_job_branch_gates().await;
    assert_eq!((status(), notices()), (PrGateStatus::Approved, 0));
    let running = hub.lifecycle.pr_gate_tasks.lock().await.remove(gate);
    running.unwrap().abort();

    // The gate settles while recovery waits with its older snapshot.
    let lock = hub.lifecycle.gate_lock(key);
    let guard = lock.lock().await;
    let mut recover = std::pin::pin!(hub.recover_job_branch_gates());
    tokio::select! {
        biased;
        _ = &mut recover => panic!("recovery did not wait"),
        _ = std::future::ready(()) => {}
    }
    hub.store
        .set_pr_gate_status(gate, PrGateStatus::Escalated)
        .unwrap();
    drop(guard);
    recover.await;
    assert_eq!((status(), notices()), (PrGateStatus::Escalated, 0));
}

#[tokio::test]
async fn startup_hand_over_of_a_result_gate_respects_its_current_state() {
    let landing = reviewed(None).await;
    hand_over_respects_current_state(&landing.hub, &landing.gate, &landing.run).await;
    landing.hub.close().await;
}

#[tokio::test]
async fn startup_refuses_a_hand_over_with_open_scope_or_checks() {
    let landing = reviewed(None).await;
    let (hub, gate, head) = (&landing.hub, &landing.gate, &landing.head);
    let check = |sha: &str, passed: bool| polyclave_store::NewPrGateCheck {
        checked_sha: sha.to_owned(),
        command: "check".into(),
        exit_status: i32::from(!passed),
        output: String::new(),
        passed,
        skipped: false,
    };
    let record = |sha: &str, passed| {
        hub.store
            .record_pr_gate_check(gate, check(sha, passed))
            .unwrap();
    };
    let recovered = || async {
        hub.recover_job_branch_gates().await;
        hub.store.pr_gate(gate).unwrap().status
    };
    let approved = PrGateStatus::Approved;
    hub.store.set_pr_gate_status(gate, approved).unwrap();

    sql(
        hub,
        "UPDATE pr_gates SET scope_violations_json='[\"outside\"]'",
    );
    assert_eq!(recovered().await, approved, "scope");
    sql(hub, "UPDATE pr_gates SET scope_violations_json='[]'");
    hub.store.begin_pr_gate_check(gate, head, "check").unwrap();
    assert_eq!(recovered().await, approved, "unfinished");
    record(head, false);
    assert_eq!(recovered().await, approved, "failed");

    // A failure of another commit says nothing about this one.
    record("another", false);
    record(head, true);
    assert_eq!(recovered().await, PrGateStatus::AwaitingHumanApproval);
    landing.hub.close().await;
}

#[tokio::test]
async fn a_held_gate_records_no_local_publication() {
    let landing = reviewed(None).await;
    let (gate, head) = (landing.gate.clone(), landing.head.clone());
    sql(&landing.hub, "UPDATE pr_gates SET merger_anomaly='held'");
    let answer = approve(&landing.hub, &gate, &head).await;
    assert_eq!(
        facts(&landing.hub, &gate),
        (
            "awaiting_human_approval".into(),
            0,
            None,
            "active".into(),
            0,
            0
        )
    );
    assert_eq!(answer, StatusCode::CONFLICT);
    landing.hub.close().await;
}
