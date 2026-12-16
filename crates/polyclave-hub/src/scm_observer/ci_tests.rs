use super::tests::{observer_for, store_with_sha, PAGED_SHA};
use super::*;
use axum::{extract::State, http::StatusCode, Json, Router};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Mutex,
};

struct Mock {
    runs: Mutex<Vec<Value>>,
    status: Mutex<Value>,
    protection: Mutex<Value>,
    rules: Mutex<Value>,
    merge_state: Mutex<&'static str>,
    armed: AtomicBool,
    writes: AtomicUsize,
}

fn check(name: &str, conclusion: Option<&str>) -> Value {
    json!({"id":1,"name":name,"app":{"id":45},"head_sha":PAGED_SHA,
        "status":if conclusion.is_some() {"completed"} else {"in_progress"},
        "conclusion":conclusion})
}

fn legacy(state: &str) -> Value {
    json!({"sha":PAGED_SHA,"total_count":1,"state":state,
        "statuses":[{"id":1,"context":"legacy","state":state}]})
}

async fn respond(
    State(gh): State<Arc<Mock>>,
    uri: axum::http::Uri,
    bytes: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    let path = uri.path();
    let auto = gh
        .armed
        .load(Ordering::SeqCst)
        .then(|| json!({"enabled":true}));
    let value = if path == "/repos/org/repo/pulls/42" {
        json!({"number":42,"node_id":"test","state":"open","head":{"sha":PAGED_SHA},
          "base":{"ref":"main","sha":"base","repo":{"full_name":"org/repo"}},
          "html_url":"fixture","merged":false,"mergeable":true,"auto_merge":auto})
    } else if path == format!("/repos/org/repo/commits/{PAGED_SHA}/check-runs") {
        let rows = gh.runs.lock().unwrap();
        json!({"total_count":rows.len(),"check_runs":*rows})
    } else if path == format!("/repos/org/repo/commits/{PAGED_SHA}/status") {
        gh.status.lock().unwrap().clone()
    } else if path == "/repos/org/repo/branches/main/protection" {
        gh.protection.lock().unwrap().clone()
    } else if path == "/repos/org/repo/rules/branches/main" {
        gh.rules.lock().unwrap().clone()
    } else if path.ends_with("/reviews") || path.ends_with("/comments") {
        json!([])
    } else if path == "/graphql" {
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        let query = body["query"].as_str().unwrap();
        if query.contains("disablePullRequestAutoMerge") {
            gh.armed.store(false, Ordering::SeqCst);
            json!({"data":{"disablePullRequestAutoMerge":{"pullRequest":{"id":"test","autoMergeRequest":null}}}})
        } else if query.contains("mutation") {
            gh.writes.fetch_add(1, Ordering::SeqCst);
            json!({"data":{"mergePullRequest":{"pullRequest":{"id":"test","merged":true,
                "headRefOid":PAGED_SHA,"number":42,"baseRefName":"main",
                "repository":{"nameWithOwner":"org/repo"},
                "mergeCommit":{"oid":"f".repeat(40)}}}}})
        } else {
            json!({"data":{"node":{"mergeStateStatus":*gh.merge_state.lock().unwrap()}}})
        }
    } else {
        return (StatusCode::NOT_FOUND, Json(json!({})));
    };
    if value.is_null() {
        return (StatusCode::FORBIDDEN, Json(json!({})));
    }
    (StatusCode::OK, Json(value))
}

async fn setup() -> (
    tempfile::TempDir,
    ScmObserver,
    Arc<Mock>,
    tokio::task::JoinHandle<()>,
) {
    let (dir, store) = store_with_sha();
    let isolated = dir.path().join("unused").to_string_lossy().into_owned();
    store
        .write(move |db| {
            db.execute("UPDATE runs SET repo_cwd=?1", [isolated])?;
            Ok(())
        })
        .unwrap();
    let gate = store.list_pr_gates().unwrap().pop().unwrap();
    store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "test".into(),
                reviewed_sha: PAGED_SHA.into(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: String::new(),
                github_review_id: None,
            },
        )
        .unwrap();
    store
        .write(|db| {
            db.execute(
                "UPDATE pr_gates SET status='awaiting_checks',scm_policy='strict'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let gh = Arc::new(Mock {
        runs: Mutex::new(Vec::new()),
        status: Mutex::new(
            json!({"sha":PAGED_SHA,"total_count":0,"statuses":[],"state":"pending"}),
        ),
        protection: Mutex::new(json!({"required_status_checks":{"contexts":[]}})),
        rules: Mutex::new(json!([])),
        merge_state: Mutex::new("CLEAN"),
        armed: AtomicBool::new(false),
        writes: AtomicUsize::new(0),
    });
    let app = Router::new().fallback(respond).with_state(gh.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (dir, observer_for(&store, &base), gh, handle)
}

#[tokio::test]
async fn empty_is_not_proof_and_a_late_check_must_finish() {
    let (_dir, observer, gh, server) = setup().await;
    for runs in [
        vec![],
        vec![check("build", None)],
        vec![check("build", Some("success"))],
    ] {
        let expected = usize::from(
            runs.first()
                .is_some_and(|row| row["conclusion"] == "success"),
        );
        *gh.runs.lock().unwrap() = runs;
        observer.poll_once().await.unwrap();
        assert_eq!(gh.writes.load(Ordering::SeqCst), expected);
    }
    server.abort();
}

#[tokio::test]
async fn legacy_status_and_check_runs_are_joint_evidence_for_one_sha() {
    for (run, status) in [
        (Some("success"), "failure"),
        (Some("failure"), "success"),
        (Some("success"), "pending"),
        (Some("success"), "success"),
    ] {
        let (_dir, observer, gh, server) = setup().await;
        gh.runs.lock().unwrap().push(check("build", run));
        *gh.status.lock().unwrap() = legacy(status);
        observer.poll_once().await.unwrap();
        let pass = run == Some("success") && status == "success";
        assert_eq!(
            gh.writes.load(Ordering::SeqCst),
            usize::from(pass),
            "{run:?}/{status}"
        );
        let rows = observer
            .store
            .test_results_for_sha("run1", PAGED_SHA)
            .unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows.iter().any(|r| r.name == "legacy"
            && r.status
                == match status {
                    "failure" => TestStatus::Failed,
                    "pending" => TestStatus::Pending,
                    _ => TestStatus::Passed,
                }));
        server.abort();
    }
}

#[tokio::test]
async fn a_green_check_does_not_override_missing_protection_or_another_sha() {
    let (_dir, observer, gh, server) = setup().await;
    gh.runs
        .lock()
        .unwrap()
        .push(check("build", Some("success")));
    for bad in 0..11 {
        let mut run = check("build", Some("success"));
        let mut status = legacy("success");
        let mut protection = json!({"required_status_checks":{"contexts":["build"]}});
        let mut rules = json!([]);
        match bad {
            0 => protection = json!({"required_status_checks":{"contexts":["late"]}}),
            1 => protection = Value::Null,
            2 => {
                rules = json!([{"type":"required_status_checks","parameters":{"required_status_checks":[{"context":"build","integration_id":46}]}}])
            }
            3 => status["sha"] = json!("other"),
            4 => run["head_sha"] = json!("other"),
            5 => status = Value::Null,
            6 => rules = Value::Null,
            7 => rules = json!([{"type":"workflows"}]),
            8 => {
                protection = json!({"required_status_checks":{"contexts":["build"],"checks":[{"context":"build","app_id":56}]}})
            }
            9 => run["app"] = Value::Null,
            _ => status["statuses"][0]["state"] = json!("unrecognized"),
        }
        *gh.runs.lock().unwrap() = vec![run];
        *gh.status.lock().unwrap() = status;
        *gh.protection.lock().unwrap() = protection;
        *gh.rules.lock().unwrap() = rules;
        observer.poll_once().await.unwrap();
        assert_eq!(gh.writes.load(Ordering::SeqCst), 0, "case {bad}");
    }
    *gh.status.lock().unwrap() = legacy("success");
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 1);
    server.abort();
}

fn policy(store: &Store, value: Value) -> polyclave_store::Result<()> {
    store.patch_repo_scm_with_ci(
        polyclave_proto::RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: None,
            merger_login: None,
            merge_mode: None,
            extra_sensitive_paths: vec![],
            updated_at: String::new(),
        },
        None,
        None,
        Some(serde_json::from_value(value).unwrap()),
    )?;
    Ok(())
}

#[tokio::test]
async fn only_known_optional_exceptions_warn_and_platform_requirements_win() {
    for (mode, state, required, allowed) in [
        ("required", "failure", false, true),
        ("required", "pending", false, true),
        ("all", "failure", false, false),
        ("all", "pending", false, false),
        ("required", "failure", true, false),
        ("required", "pending", true, false),
        ("required", "unexpected", false, false),
    ] {
        let (_dir, observer, gh, server) = setup().await;
        policy(
            &observer.store,
            json!({"mode":mode,"required":["build"],"optional":["legacy"]}),
        )
        .unwrap();
        gh.runs
            .lock()
            .unwrap()
            .push(check("build", Some("success")));
        *gh.status.lock().unwrap() = legacy(state);
        *gh.merge_state.lock().unwrap() = "UNSTABLE";
        if required {
            *gh.protection.lock().unwrap() =
                json!({"required_status_checks":{"contexts":["Legacy"]}});
        }
        observer.poll_once().await.unwrap();
        assert_eq!(
            gh.writes.load(Ordering::SeqCst),
            usize::from(allowed),
            "{mode} {state} {required}"
        );
        let warned:bool=observer.store.read(|db| Ok(db.query_row(
          "SELECT EXISTS(SELECT 1 FROM change_log WHERE json_extract(payload_json,'$.kind')='ci_warning'
           AND payload_json LIKE '%legacy%' AND payload_json LIKE '%optional%')", [],|row|row.get(0))?)).unwrap();
        assert_eq!(warned, allowed);
        server.abort();
    }
}

#[tokio::test]
async fn no_remote_ci_needs_an_explicit_policy_and_a_matching_host_pass() {
    let (_dir, observer, gh, server) = setup().await;
    let record = |sha: &str, source, status| {
        observer
            .store
            .record_test_result(NewTestResult {
                run_id: "run1".into(),
                sha: sha.into(),
                source,
                status,
                name: "local".into(),
                check_id: "local".into(),
                summary: "fixture".into(),
            })
            .unwrap()
    };
    record(PAGED_SHA, TestResultSource::WorkerClaim, TestStatus::Passed);
    record(
        &"b".repeat(40),
        TestResultSource::HostRun,
        TestStatus::Passed,
    );
    policy(&observer.store, json!({"no_remote_ci":true})).unwrap();
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    record(PAGED_SHA, TestResultSource::HostRun, TestStatus::Failed);
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    record(PAGED_SHA, TestResultSource::HostRun, TestStatus::Passed);
    *gh.protection.lock().unwrap() = json!({"required_status_checks":{"contexts":["must-run"]}});
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    *gh.protection.lock().unwrap() = json!({"required_status_checks":null});
    policy(&observer.store, json!({})).unwrap();
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    policy(&observer.store, json!({"no_remote_ci":true})).unwrap();
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn commit_status_updates_its_own_context_without_overwriting_a_check_run() {
    let (_dir, observer, gh, server) = setup().await;
    gh.runs
        .lock()
        .unwrap()
        .push(check("legacy", Some("success")));
    *gh.status.lock().unwrap() = legacy("pending");
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    let mut updated = legacy("success");
    updated["statuses"][0]["id"] = json!(100);
    updated["statuses"][0]["context"] = json!("Legacy");
    *gh.status.lock().unwrap() = updated;
    observer.poll_once().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 1);
    let rows = observer
        .store
        .test_results_for_sha("run1", PAGED_SHA)
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.status == TestStatus::Passed));
    server.abort();
}

#[tokio::test]
async fn human_approval_cannot_bypass_pending_or_partial_status_evidence() {
    let (_dir, observer, gh, server) = setup().await;
    let gate = observer.store.list_pr_gates().unwrap().pop().unwrap();
    observer
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    let approve = || {
        crate::pr_gate::merge_or_arm_approved_gate(
            &observer.store,
            observer.scm.as_ref(),
            &gate.id,
            PAGED_SHA,
            polyclave_store::ApprovalActor::LocalClient,
            None,
        )
    };
    *gh.status.lock().unwrap() = legacy("pending");
    assert!(matches!(
        approve().await,
        Err(Error::Http { status: 409, .. })
    ));
    let mut partial = legacy("success");
    partial["total_count"] = json!(2);
    *gh.status.lock().unwrap() = partial;
    assert!(matches!(
        approve().await,
        Err(Error::Http { status: 409, .. })
    ));
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    *gh.status.lock().unwrap() = legacy("success");
    approve().await.unwrap();
    assert_eq!(gh.writes.load(Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn recovery_does_not_confirm_an_armed_request_with_late_failure() {
    let (_dir, observer, gh, server) = setup().await;
    let store = &observer.store;
    let gate = store.list_pr_gates().unwrap().pop().unwrap();
    store
        .approve_pr_gate_from(&gate.id, PAGED_SHA, PrGateStatus::AwaitingChecks)
        .unwrap();
    store.arm_auto_merge(&gate.id, PAGED_SHA).unwrap().unwrap();
    gh.armed.store(true, Ordering::SeqCst);
    *gh.status.lock().unwrap() = legacy("success");
    assert!(policy(store, json!({"mode":"all"})).is_err());
    crate::pr_gate::reconcile_auto_merge(store, observer.scm.as_ref())
        .await
        .unwrap();
    assert!(gh.armed.load(Ordering::SeqCst));
    assert!(store.pr_gate(&gate.id).unwrap().auto_merge_armed);
    *gh.status.lock().unwrap() = legacy("failure");
    crate::pr_gate::reconcile_auto_merge(store, observer.scm.as_ref())
        .await
        .unwrap();
    assert!(!gh.armed.load(Ordering::SeqCst));
    assert!(!store.pr_gate(&gate.id).unwrap().auto_merge_armed);
    assert_eq!(gh.writes.load(Ordering::SeqCst), 0);
    server.abort();
}
