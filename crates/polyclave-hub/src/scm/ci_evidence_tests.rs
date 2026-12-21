use super::{
    ci_evidence::{
        CandidateCiRequest, CiEvidenceScope, CiGapKind, MAX_JOB_LABELS, MAX_JOB_PAGES_PER_RUN,
        MAX_WORKFLOW_RUNS, MAX_WORKFLOW_RUN_PAGES,
    },
    CheckSource, GitHubConfig, GitHubScmClient, ScmClient, ScmError, SecretToken,
};
use axum::{
    extract::{Query, State},
    http::{header, StatusCode, Uri},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::net::TcpListener;

const REPO: &str = "Owner-1/repo_test";
const BASE_BRANCH: &str = "main";
const LEAD_BRANCH: &str = "lead/d35-ci";
const BASE_SHA: &str = "1111111111111111111111111111111111111111";
const OTHER_BASE_SHA: &str = "2222222222222222222222222222222222222222";
const HEAD_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const BOT_TOKEN: &str = "fixture-bot-token-987654";

#[derive(Clone)]
struct MockReply {
    status: StatusCode,
    body: Value,
    redirect: Option<String>,
}

impl MockReply {
    fn ok(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
            redirect: None,
        }
    }

    fn err(status: StatusCode, body: Value) -> Self {
        Self {
            status,
            body,
            redirect: None,
        }
    }

    fn redirect(location: &str) -> Self {
        Self {
            status: StatusCode::FOUND,
            body: json!({}),
            redirect: Some(location.to_owned()),
        }
    }
}

struct RecordedRequest {
    path: String,
    query: HashMap<String, String>,
    raw_uri: String,
}

type Handler = Box<dyn Fn(&RecordedRequest, usize) -> MockReply + Send + Sync>;

struct FixtureState {
    requests: Vec<RecordedRequest>,
    handler: Handler,
}

fn default_request() -> CandidateCiRequest {
    CandidateCiRequest {
        repo_slug: REPO.to_owned(),
        lead_branch: LEAD_BRANCH.to_owned(),
        base_branch: BASE_BRANCH.to_owned(),
        expected_base_sha: Some(BASE_SHA.to_owned()),
        head_sha: HEAD_SHA.to_owned(),
    }
}

fn branch_json(name: &str, sha: &str, protected: bool) -> Value {
    json!({
        "name": name,
        "commit": { "sha": sha },
        "protected": protected
    })
}

fn protection_json(required_context: &str, app_id: i64) -> Value {
    json!({
        "url": "https://api.github.com/repos/Owner-1/repo_test/branches/main/protection",
        "required_status_checks": {
            "contexts": [],
            "checks": [{ "context": required_context, "app_id": app_id }]
        }
    })
}

fn check_run_json(
    id: u64,
    app_id: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
) -> Value {
    json!({
        "id": id,
        "head_sha": HEAD_SHA,
        "app": { "id": app_id },
        "name": name,
        "status": status,
        "conclusion": conclusion,
        "html_url": format!("https://github.com/{REPO}/runs/{id}")
    })
}

fn workflow_run_json(
    run_id: u64,
    workflow_id: u64,
    run_attempt: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
) -> Value {
    json!({
        "id": run_id,
        "workflow_id": workflow_id,
        "run_attempt": run_attempt,
        "name": name,
        "event": "push",
        "head_branch": LEAD_BRANCH,
        "head_sha": HEAD_SHA,
        "status": status,
        "conclusion": conclusion,
        "created_at": "2026-12-21T06:00:00Z",
        "run_started_at": "2026-12-21T06:00:05Z",
        "updated_at": "2026-12-21T06:01:05Z",
        "html_url": format!("https://github.com/{REPO}/actions/runs/{run_id}"),
        "repository": { "full_name": REPO },
        "head_repository": { "full_name": REPO }
    })
}

fn workflow_job_json(
    job_id: u64,
    run_id: u64,
    run_attempt: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
) -> Value {
    json!({
        "id": job_id,
        "run_id": run_id,
        "run_attempt": run_attempt,
        "head_sha": HEAD_SHA,
        "workflow_name": "CI",
        "name": name,
        "status": status,
        "conclusion": conclusion,
        "created_at": "2026-12-21T06:00:05Z",
        "started_at": "2026-12-21T06:00:10Z",
        "completed_at": "2026-12-21T06:00:55Z",
        "runner_name": "GitHub Actions 2",
        "labels": ["macos-latest"],
        "html_url": format!("https://github.com/{REPO}/actions/runs/{run_id}/job/{job_id}")
    })
}

fn base_route_reply(req: &RecordedRequest) -> MockReply {
    match req.path.as_str() {
        p if p == format!("/repos/{REPO}/branches/main") => {
            MockReply::ok(branch_json(BASE_BRANCH, BASE_SHA, true))
        }
        p if p == format!("/repos/{REPO}/branches/lead%2Fd35-ci") => {
            MockReply::ok(branch_json(LEAD_BRANCH, HEAD_SHA, false))
        }
        p if p == format!("/repos/{REPO}/branches/main/protection") => {
            MockReply::ok(protection_json("ci", 15368))
        }
        p if p == format!("/repos/{REPO}/rules/branches/main") => MockReply::ok(json!([])),
        p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/check-runs") => MockReply::ok(json!({
            "total_count": 2,
            "check_runs": [
                check_run_json(101, 15368, "ci", "completed", Some("success")),
                check_run_json(102, 20001, "windows-test", "completed", Some("failure"))
            ]
        })),
        p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/status") => MockReply::ok(json!({
            "sha": HEAD_SHA,
            "state": "failure",
            "total_count": 1,
            "statuses": [{
                "id": 301,
                "context": "CI",
                "state": "failure",
                "target_url": "https://ci.example.invalid/build/301"
            }]
        })),
        p if p == format!("/repos/{REPO}/actions/runs") => MockReply::ok(json!({
            "total_count": 1,
            "workflow_runs": [
                workflow_run_json(9001, 42, 2, "CI", "completed", Some("failure"))
            ]
        })),
        p if p == format!("/repos/{REPO}/actions/runs/9001/attempts/2/jobs") => {
            MockReply::ok(json!({
                "total_count": 2,
                "jobs": [
                    workflow_job_json(5001, 9001, 2, "rust (macos-latest)", "completed", Some("success")),
                    workflow_job_json(5002, 9001, 2, "rust (windows-latest)", "completed", Some("failure"))
                ]
            }))
        }
        _ => MockReply::err(
            StatusCode::NOT_FOUND,
            json!({ "message": "unexpected path" }),
        ),
    }
}

async fn spawn_fixture(
    handler: impl Fn(&RecordedRequest, usize) -> MockReply + Send + Sync + 'static,
) -> (
    GitHubScmClient,
    Arc<Mutex<FixtureState>>,
    tokio::task::JoinHandle<()>,
) {
    let state = Arc::new(Mutex::new(FixtureState {
        requests: Vec::new(),
        handler: Box::new(handler),
    }));
    let app = Router::new()
        .fallback(get(
            |State(st): State<Arc<Mutex<FixtureState>>>,
             uri: Uri,
             Query(query): Query<HashMap<String, String>>| async move {
                let rec = RecordedRequest {
                    path: uri.path().to_owned(),
                    query,
                    raw_uri: uri.to_string(),
                };
                let reply = {
                    let mut guard = st.lock().unwrap();
                    let call_idx = guard.requests.iter().filter(|r| r.path == rec.path).count();
                    let reply = (guard.handler)(&rec, call_idx);
                    guard.requests.push(rec);
                    reply
                };
                let mut response = (reply.status, Json(reply.body)).into_response();
                if let Some(location) = reply.redirect {
                    response
                        .headers_mut()
                        .insert(header::LOCATION, location.parse().unwrap());
                }
                response
            },
        ))
        .with_state(state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = format!("http://{addr}");
    let client = GitHubScmClient::new(
        GitHubConfig::new(SecretToken::new(BOT_TOKEN), None)
            .with_base_urls(&base, format!("{base}/graphql")),
    )
    .unwrap();
    (client, state, task)
}

#[tokio::test]
async fn invalid_requests_are_rejected_before_any_http_call() {
    let (client, state, task) = spawn_fixture(|req, _| base_route_reply(req)).await;
    let valid = default_request();
    let lowercase_base_sha = "0123456789abcdef0123456789abcdef01234567";
    let uppercase_base_sha = lowercase_base_sha.to_ascii_uppercase();
    assert_ne!(uppercase_base_sha, lowercase_base_sha);
    let bad_requests = vec![
        CandidateCiRequest {
            repo_slug: "bad owner/repo".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            repo_slug: "org/repo/extra".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            lead_branch: "refs/heads/lead/d35-ci".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            base_branch: "refs/heads/main".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            lead_branch: BASE_BRANCH.into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            lead_branch: "a".repeat(201),
            ..valid.clone()
        },
        CandidateCiRequest {
            lead_branch: "bad branch".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            base_branch: "HEAD".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            head_sha: "abc123".into(),
            ..valid.clone()
        },
        CandidateCiRequest {
            head_sha: HEAD_SHA.to_ascii_uppercase(),
            ..valid.clone()
        },
        CandidateCiRequest {
            expected_base_sha: Some("not-a-sha".into()),
            ..valid.clone()
        },
        CandidateCiRequest {
            expected_base_sha: Some(uppercase_base_sha),
            ..valid
        },
    ];
    for req in bad_requests {
        assert!(
            client.candidate_ci_evidence(&req).await.is_err(),
            "expected rejection for {req:?}"
        );
    }
    assert!(state.lock().unwrap().requests.is_empty());
    task.abort();
}

#[tokio::test]
async fn happy_path_preserves_source_identities_ids_tips_and_candidate_ci_bridge() {
    let (client, state, task) = spawn_fixture(|req, _| base_route_reply(req)).await;
    let evidence = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();

    assert!(evidence.read_complete(), "{:?}", evidence.gaps);
    assert_eq!(evidence.repo_slug, REPO);
    assert_eq!(evidence.tips.base_branch, BASE_BRANCH);
    assert_eq!(evidence.tips.base_sha, BASE_SHA);
    assert_eq!(evidence.tips.lead_branch, LEAD_BRANCH);
    assert_eq!(evidence.tips.head_sha, HEAD_SHA);
    assert_eq!(evidence.tips.base_sha_matched_expected, Some(true));

    let checks = evidence.checks.as_ref().unwrap();
    assert!(!checks.checks_truncated && !checks.required_truncated);
    assert_eq!(checks.required.len(), 1);
    assert_eq!(checks.required[0].context, "ci");
    assert_eq!(checks.required[0].app_id, Some(15368));
    // Identical name "ci" exists from both CheckRun (101) and CommitStatus (301).
    assert_eq!(checks.checks.len(), 3);
    let run_ci = checks
        .checks
        .iter()
        .find(|c| c.check_id == 101)
        .expect("check run 101");
    let status_ci = checks
        .checks
        .iter()
        .find(|c| c.check_id == 301)
        .expect("commit status 301");
    assert_eq!(
        run_ci.source,
        CheckSource::Run {
            app_id: Some(15368)
        }
    );
    assert_eq!(status_ci.source, CheckSource::CommitStatus);
    assert_eq!(run_ci.name, "ci");
    assert_eq!(status_ci.name, "ci");
    assert_ne!(run_ci.ledger_id, status_ci.ledger_id);
    assert_eq!(checks.as_candidate_ci().checks.len(), 3);

    // Distinct IDs for workflow_id (42), run_id (9001), job_id (5001/5002), check_id (101/102/301).
    assert!(evidence.workflow_runs_complete);
    assert_eq!(evidence.workflow_runs.len(), 1);
    let wf = &evidence.workflow_runs[0];
    assert_eq!(wf.run_id, 9001);
    assert_eq!(wf.workflow_id, Some(42));
    assert_eq!(wf.run_attempt, 2);
    assert_eq!(wf.event, "push");
    assert_eq!(wf.head_branch, LEAD_BRANCH);
    assert_eq!(wf.head_sha, HEAD_SHA);
    assert_eq!(wf.status, "completed");
    assert_eq!(wf.conclusion.as_deref(), Some("failure"));
    assert!(wf.jobs_complete);
    assert_eq!(wf.jobs.len(), 2);
    assert_eq!(wf.jobs[0].job_id, 5001);
    assert_eq!(wf.jobs[0].name, "rust (macos-latest)");
    assert_eq!(wf.jobs[0].runner_name.as_deref(), Some("GitHub Actions 2"));
    assert_eq!(wf.jobs[0].labels, vec!["macos-latest"]);
    assert_eq!(wf.jobs[0].duration_seconds, Some(45));
    assert_eq!(wf.jobs[1].job_id, 5002);
    assert_eq!(wf.jobs[1].name, "rust (windows-latest)");
    assert_eq!(wf.jobs[1].conclusion.as_deref(), Some("failure"));

    {
        let requests = &state.lock().unwrap().requests;
        assert_eq!(requests[0].path, format!("/repos/{REPO}/branches/main"));
        assert_eq!(
            requests[1].path,
            format!("/repos/{REPO}/branches/lead%2Fd35-ci")
        );
        assert_eq!(
            requests[requests.len() - 2].path,
            format!("/repos/{REPO}/branches/main")
        );
        assert_eq!(
            requests[requests.len() - 1].path,
            format!("/repos/{REPO}/branches/lead%2Fd35-ci")
        );
        let runs_req = requests
            .iter()
            .find(|r| r.path == format!("/repos/{REPO}/actions/runs"))
            .unwrap();
        assert_eq!(
            runs_req.query.get("branch").map(String::as_str),
            Some(LEAD_BRANCH)
        );
        assert_eq!(
            runs_req.query.get("event").map(String::as_str),
            Some("push")
        );
        assert_eq!(
            runs_req.query.get("head_sha").map(String::as_str),
            Some(HEAD_SHA)
        );
        assert!(runs_req.raw_uri.contains("branch=lead%2Fd35-ci"));
    }

    // Without expected_base_sha, stability is still checked before and after.
    let without_expected = CandidateCiRequest {
        expected_base_sha: None,
        ..default_request()
    };
    let ev2 = client
        .candidate_ci_evidence(&without_expected)
        .await
        .unwrap();
    assert_eq!(ev2.tips.base_sha, BASE_SHA);
    assert_eq!(ev2.tips.base_sha_matched_expected, None);
    assert!(ev2.read_complete());
    task.abort();
}

#[tokio::test]
async fn stale_moved_mismatched_and_redirected_branch_tips_fail_closed() {
    // 1. Stale base before CI reads -> zero CI calls.
    let (client, state, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/branches/main") {
            MockReply::ok(branch_json(BASE_BRANCH, OTHER_BASE_SHA, true))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let err = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ScmError::Http {
            status: 409,
            op: "candidate_ci_base_stale",
            ..
        }
    ));
    assert_eq!(state.lock().unwrap().requests.len(), 1);
    task.abort();

    // 2. Stale lead before CI reads -> zero CI calls.
    let (client, state, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/branches/lead%2Fd35-ci") {
            MockReply::ok(branch_json(LEAD_BRANCH, OTHER_HEAD_SHA, false))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let err = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ScmError::Http {
            status: 409,
            op: "candidate_ci_lead_stale",
            ..
        }
    ));
    assert_eq!(state.lock().unwrap().requests.len(), 2);
    task.abort();

    // 3. Base moves between before and after reads.
    let (client, _, task) = spawn_fixture(|req, call_idx| {
        if req.path.ends_with("/branches/main") && call_idx >= 1 {
            MockReply::ok(branch_json(BASE_BRANCH, OTHER_BASE_SHA, true))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let err = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ScmError::Http {
            status: 409,
            op: "candidate_ci_base_moved",
            ..
        }
    ));
    task.abort();

    // 4. Lead moves between before and after reads.
    let (client, _, task) = spawn_fixture(|req, call_idx| {
        if req.path.ends_with("/branches/lead%2Fd35-ci") && call_idx >= 1 {
            MockReply::ok(branch_json(LEAD_BRANCH, OTHER_HEAD_SHA, false))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let err = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ScmError::Http {
            status: 409,
            op: "candidate_ci_lead_moved",
            ..
        }
    ));
    task.abort();

    // 5. Branch tip response returns mismatched branch name or uppercase SHA.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/branches/lead%2Fd35-ci") {
            MockReply::ok(branch_json("wrong/branch", HEAD_SHA, false))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    assert!(matches!(
        client.candidate_ci_evidence(&default_request()).await,
        Err(ScmError::InvalidResponse {
            op: "candidate_ci_lead_tip"
        })
    ));
    task.abort();

    // 6. Redirect on branch tip is never followed.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/branches/main") {
            MockReply::redirect("https://evil.example/redirect")
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let err = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap_err();
    assert!(matches!(err, ScmError::Http { status: 302, .. }));
    task.abort();
}

#[tokio::test]
async fn pagination_collects_all_pages_and_detects_changes_truncation_and_short_pages() {
    // 1. Multi-page check-runs, statuses, workflow runs, and jobs complete cleanly.
    let (client, _, task) = spawn_fixture(|req, _| {
        let page = req
            .query
            .get("page")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1);
        match req.path.as_str() {
            p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/check-runs") => {
                let row = if page == 1 {
                    check_run_json(11, 15368, "ci", "completed", Some("success"))
                } else {
                    check_run_json(12, 15368, "lint", "completed", Some("success"))
                };
                MockReply::ok(json!({ "total_count": 2, "check_runs": [row] }))
            }
            p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/status") => {
                let row = if page == 1 {
                    json!({ "id": 21, "context": "legacy-a", "state": "success" })
                } else {
                    json!({ "id": 22, "context": "legacy-b", "state": "success" })
                };
                MockReply::ok(json!({
                    "sha": HEAD_SHA,
                    "state": "success",
                    "total_count": 2,
                    "statuses": [row]
                }))
            }
            p if p == format!("/repos/{REPO}/actions/runs") => {
                let run = workflow_run_json(100 + page, 42, 1, "CI", "completed", Some("success"));
                MockReply::ok(json!({ "total_count": 3, "workflow_runs": [run] }))
            }
            p if p == format!("/repos/{REPO}/actions/runs/101/attempts/1/jobs") => {
                let job = workflow_job_json(
                    200 + page,
                    101,
                    1,
                    &format!("job-{page}"),
                    "completed",
                    Some("success"),
                );
                MockReply::ok(json!({ "total_count": 2, "jobs": [job] }))
            }
            p if p.starts_with(&format!("/repos/{REPO}/actions/runs/")) && p.ends_with("/jobs") => {
                MockReply::ok(json!({ "total_count": 0, "jobs": [] }))
            }
            _ => base_route_reply(req),
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(ev.read_complete(), "{:?}", ev.gaps);
    assert_eq!(ev.checks.as_ref().unwrap().checks.len(), 4);
    assert_eq!(ev.workflow_runs.len(), 3);
    assert_eq!(ev.workflow_runs[0].jobs.len(), 2);
    task.abort();

    // 2. Changing total_count on workflow runs page 2.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path == format!("/repos/{REPO}/actions/runs") {
            let page = req.query.get("page").map(String::as_str).unwrap_or("1");
            if page == "1" {
                MockReply::ok(json!({
                    "total_count": 2,
                    "workflow_runs": [workflow_run_json(10, 1, 1, "CI", "completed", Some("success"))]
                }))
            } else {
                MockReply::ok(json!({
                    "total_count": 3,
                    "workflow_runs": [workflow_run_json(11, 1, 1, "CI", "completed", Some("success"))]
                }))
            }
        } else if req.path.ends_with("/jobs") {
            MockReply::ok(json!({ "total_count": 0, "jobs": [] }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(ev
        .gaps
        .iter()
        .any(|g| g.scope == CiEvidenceScope::WorkflowRuns && g.kind == CiGapKind::ChangingData));
    task.abort();

    // 3. Empty page before total_count in workflow runs.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path == format!("/repos/{REPO}/actions/runs") {
            MockReply::ok(json!({ "total_count": 2, "workflow_runs": [] }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(ev.gaps.iter().any(|g| {
        g.scope == CiEvidenceScope::WorkflowRuns && g.kind == CiGapKind::IncompletePagination
    }));
    task.abort();

    // 4. Exceeding MAX_WORKFLOW_RUN_PAGES.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path == format!("/repos/{REPO}/actions/runs") {
            let page = req
                .query
                .get("page")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(1);
            MockReply::ok(json!({
                "total_count": (MAX_WORKFLOW_RUN_PAGES as u64) + 1,
                "workflow_runs": [workflow_run_json(500 + page, 42, 1, "CI", "completed", Some("success"))]
            }))
        } else if req.path.ends_with("/jobs") {
            MockReply::ok(json!({ "total_count": 0, "jobs": [] }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(ev
        .gaps
        .iter()
        .any(|g| g.scope == CiEvidenceScope::WorkflowRuns && g.kind == CiGapKind::Truncated));
    task.abort();

    // 5. Exceeding MAX_WORKFLOW_RUNS output bound on one page.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path == format!("/repos/{REPO}/actions/runs") {
            let runs: Vec<Value> = (1..=(MAX_WORKFLOW_RUNS as u64 + 1))
                .map(|id| workflow_run_json(id, 42, 1, "CI", "completed", Some("success")))
                .collect();
            MockReply::ok(json!({ "total_count": runs.len(), "workflow_runs": runs }))
        } else if req.path.ends_with("/jobs") {
            MockReply::ok(json!({ "total_count": 0, "jobs": [] }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert_eq!(ev.workflow_runs.len(), MAX_WORKFLOW_RUNS);
    assert!(ev
        .gaps
        .iter()
        .any(|g| g.scope == CiEvidenceScope::WorkflowRuns && g.kind == CiGapKind::Truncated));
    task.abort();

    // 6. Exceeding MAX_JOB_PAGES_PER_RUN and MAX_JOB_LABELS.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path == format!("/repos/{REPO}/actions/runs/9001/attempts/2/jobs") {
            let page = req
                .query
                .get("page")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(1);
            let mut job = workflow_job_json(
                800 + page,
                9001,
                2,
                &format!("job-{page}"),
                "completed",
                Some("success"),
            );
            if page == 1 {
                let labels: Vec<String> = (0..=MAX_JOB_LABELS).map(|i| format!("l{i}")).collect();
                job["labels"] = json!(labels);
            }
            MockReply::ok(json!({
                "total_count": (MAX_JOB_PAGES_PER_RUN as u64) + 1,
                "jobs": [job]
            }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(!ev.workflow_runs[0].jobs_complete);
    assert_eq!(ev.workflow_runs[0].jobs[0].labels.len(), MAX_JOB_LABELS);
    assert!(ev.gaps.iter().any(|g| g.kind == CiGapKind::Truncated
        && matches!(
            g.scope,
            CiEvidenceScope::WorkflowJobs {
                run_id: 9001,
                run_attempt: 2
            }
        )));
    task.abort();
}

#[tokio::test]
async fn missing_access_preserves_partial_evidence_and_redacts_tokens() {
    for (denied_suffix, expected_scope, expect_checks_some, expect_runs_len) in [
        ("/actions/runs", CiEvidenceScope::WorkflowRuns, true, 0usize),
        (
            "/actions/runs/9001/attempts/2/jobs",
            CiEvidenceScope::WorkflowJobs {
                run_id: 9001,
                run_attempt: 2,
            },
            true,
            1usize,
        ),
        (
            "/branches/main/protection",
            CiEvidenceScope::BranchRequirements,
            false,
            1usize,
        ),
        ("/check-runs", CiEvidenceScope::CheckRuns, false, 1usize),
    ] {
        let suffix = denied_suffix.to_owned();
        let (client, _, task) = spawn_fixture(move |req, _| {
            if req.path.ends_with(&suffix) {
                MockReply::err(
                    StatusCode::FORBIDDEN,
                    json!({ "message": format!("denied {BOT_TOKEN}") }),
                )
            } else {
                base_route_reply(req)
            }
        })
        .await;
        let ev = client
            .candidate_ci_evidence(&default_request())
            .await
            .unwrap();
        assert!(!ev.read_complete(), "suffix={denied_suffix}");
        assert_eq!(
            ev.checks.is_some(),
            expect_checks_some,
            "suffix={denied_suffix}"
        );
        assert_eq!(
            ev.workflow_runs.len(),
            expect_runs_len,
            "suffix={denied_suffix}"
        );
        assert!(
            ev.gaps.iter().any(|g| {
                g.scope == expected_scope && g.kind == CiGapKind::AccessDenied { status: 403 }
            }),
            "suffix={denied_suffix}, gaps={:?}",
            ev.gaps
        );
        let serialized = serde_json::to_string(&ev).unwrap();
        assert!(!serialized.contains(BOT_TOKEN));
        task.abort();
    }

    // Status 403 fails closed inside reused candidate_ci while keeping workflow runs observable.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/status") {
            MockReply::err(StatusCode::FORBIDDEN, json!({ "message": "forbidden" }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(ev.checks.is_none());
    assert_eq!(ev.workflow_runs.len(), 1);
    assert!(ev.gaps.iter().any(|g| {
        g.scope == CiEvidenceScope::CandidateCi && g.kind == CiGapKind::InvalidOrMismatchedData
    }));
    task.abort();
}

#[tokio::test]
async fn retries_and_reruns_preserve_attempts_and_reject_stale_attempt_jobs() {
    let (client, _, task) = spawn_fixture(|req, _| match req.path.as_str() {
        p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/check-runs") => MockReply::ok(json!({
            "total_count": 2,
            "check_runs": [
                check_run_json(10, 15368, "ci", "completed", Some("success")),
                check_run_json(11, 15368, "ci", "in_progress", None)
            ]
        })),
        p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/status") => MockReply::ok(json!({
            "sha": HEAD_SHA,
            "state": "pending",
            "total_count": 0,
            "statuses": []
        })),
        p if p == format!("/repos/{REPO}/actions/runs") => MockReply::ok(json!({
            "total_count": 2,
            "workflow_runs": [
                workflow_run_json(9002, 42, 1, "CI", "completed", Some("failure")),
                workflow_run_json(9001, 42, 2, "CI", "in_progress", None)
            ]
        })),
        p if p == format!("/repos/{REPO}/actions/runs/9001/attempts/2/jobs") => {
            // Stale attempt 1 job leaked under attempt 2 endpoint must be rejected.
            MockReply::ok(json!({
                "total_count": 1,
                "jobs": [workflow_job_json(5001, 9001, 1, "rust", "completed", Some("success"))]
            }))
        }
        p if p == format!("/repos/{REPO}/actions/runs/9002/attempts/1/jobs") => {
            MockReply::ok(json!({
                "total_count": 1,
                "jobs": [workflow_job_json(5002, 9002, 1, "rust", "completed", Some("failure"))]
            }))
        }
        _ => base_route_reply(req),
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    let checks = ev.checks.as_ref().unwrap();
    assert_eq!(checks.checks.len(), 1);
    assert_eq!(checks.checks[0].check_id, 11);
    assert_eq!(checks.checks[0].status, "in_progress");
    assert_eq!(ev.workflow_runs.len(), 2);
    assert_eq!(ev.workflow_runs[0].run_id, 9001);
    assert_eq!(ev.workflow_runs[0].run_attempt, 2);
    assert!(ev.workflow_runs[0].jobs.is_empty());
    assert!(!ev.workflow_runs[0].jobs_complete);
    assert_eq!(ev.workflow_runs[1].run_id, 9002);
    assert!(ev.workflow_runs[1].jobs_complete);
    assert!(ev.gaps.iter().any(|g| {
        g.scope
            == CiEvidenceScope::WorkflowJobs {
                run_id: 9001,
                run_attempt: 2,
            }
            && g.kind == CiGapKind::MismatchedTarget
    }));
    task.abort();
}

#[tokio::test]
async fn legacy_status_conflicts_duplicates_and_target_mismatches_are_detected() {
    // 1. Legacy status aggregate conflicts with individual status.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/status") {
            MockReply::ok(json!({
                "sha": HEAD_SHA,
                "state": "success",
                "total_count": 1,
                "statuses": [{ "id": 301, "context": "ci", "state": "failure" }]
            }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(ev.checks.is_none());
    assert_eq!(ev.workflow_runs.len(), 1);
    task.abort();

    // 2. Duplicate legacy status contexts differing only by case.
    let (client, _, task) = spawn_fixture(|req, _| {
        if req.path.ends_with("/status") {
            MockReply::ok(json!({
                "sha": HEAD_SHA,
                "state": "success",
                "total_count": 2,
                "statuses": [
                    { "id": 301, "context": "CI", "state": "success" },
                    { "id": 302, "context": "ci", "state": "success" }
                ]
            }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(ev.checks.is_none());
    task.abort();

    // 3. Duplicate workflow run id, mismatched repo/head_repo/branch/sha/event, duplicate job id/name.
    let (client, _, task) = spawn_fixture(|req, _| match req.path.as_str() {
        p if p == format!("/repos/{REPO}/actions/runs") => {
            let mut wrong_repo = workflow_run_json(9010, 42, 1, "CI", "completed", Some("success"));
            wrong_repo["repository"]["full_name"] = json!("other/repo");
            let mut wrong_head_repo =
                workflow_run_json(9011, 42, 1, "CI", "completed", Some("success"));
            wrong_head_repo["head_repository"]["full_name"] = json!("fork/repo");
            let mut wrong_branch =
                workflow_run_json(9012, 42, 1, "CI", "completed", Some("success"));
            wrong_branch["head_branch"] = json!("other-branch");
            let mut wrong_sha = workflow_run_json(9013, 42, 1, "CI", "completed", Some("success"));
            wrong_sha["head_sha"] = json!(OTHER_HEAD_SHA);
            let mut wrong_event =
                workflow_run_json(9014, 42, 1, "CI", "completed", Some("success"));
            wrong_event["event"] = json!("pull_request");
            MockReply::ok(json!({
                "total_count": 7,
                "workflow_runs": [
                    workflow_run_json(9001, 42, 2, "CI", "completed", Some("success")),
                    workflow_run_json(9001, 42, 2, "CI", "completed", Some("failure")),
                    wrong_repo,
                    wrong_head_repo,
                    wrong_branch,
                    wrong_sha,
                    wrong_event
                ]
            }))
        }
        p if p == format!("/repos/{REPO}/actions/runs/9001/attempts/2/jobs") => {
            let mut wrong_job_sha =
                workflow_job_json(5010, 9001, 2, "other-sha", "completed", Some("success"));
            wrong_job_sha["head_sha"] = json!(OTHER_HEAD_SHA);
            MockReply::ok(json!({
                "total_count": 5,
                "jobs": [
                    workflow_job_json(5001, 9001, 2, "Build", "completed", Some("success")),
                    workflow_job_json(5001, 9001, 2, "Build", "completed", Some("failure")),
                    workflow_job_json(5002, 9001, 2, "build", "completed", Some("failure")),
                    workflow_job_json(5003, 9999, 2, "wrong-run", "completed", Some("success")),
                    wrong_job_sha
                ]
            }))
        }
        _ => base_route_reply(req),
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert_eq!(ev.workflow_runs.len(), 1);
    let wf = &ev.workflow_runs[0];
    assert!(!wf.jobs_complete);
    // Duplicate job_id 5001 skipped, mismatched 5003 and 5010 skipped; 5001 and 5002 both kept for ambiguity.
    assert_eq!(wf.jobs.len(), 2);
    assert!(ev.gaps.iter().any(|g| {
        g.scope == CiEvidenceScope::WorkflowRuns && g.kind == CiGapKind::DuplicateOrConflict
    }));
    assert_eq!(
        ev.gaps
            .iter()
            .filter(|g| g.scope == CiEvidenceScope::WorkflowRuns
                && g.kind == CiGapKind::MismatchedTarget)
            .count(),
        5
    );
    assert!(ev.gaps.iter().any(|g| {
        matches!(
            g.scope,
            CiEvidenceScope::WorkflowJobs {
                run_id: 9001,
                run_attempt: 2
            }
        ) && g.kind == CiGapKind::DuplicateOrConflict
    }));
    assert_eq!(
        ev.gaps
            .iter()
            .filter(|g| matches!(
                g.scope,
                CiEvidenceScope::WorkflowJobs {
                    run_id: 9001,
                    run_attempt: 2
                }
            ) && g.kind == CiGapKind::MismatchedTarget)
            .count(),
        2
    );
    task.abort();
}

#[tokio::test]
async fn provider_strings_urls_and_timestamps_are_sanitized_and_bounded() {
    let secret = ["gh", "s_", "supersecretvalue123"].concat();
    let kv_secret = "pwvalue987";
    let home_path = ["/", "U", "sers/alice/key"].concat();
    let secret_for_server = secret.clone();
    let home_for_server = home_path.clone();
    let (client, _, task) = spawn_fixture(move |req, _| match req.path.as_str() {
        p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/check-runs") => {
            let mut cr = check_run_json(101, 15368, "ci", "completed", Some("success"));
            cr["html_url"] = json!("https://user:pass@example.invalid/run?access_token=abc");
            MockReply::ok(json!({ "total_count": 1, "check_runs": [cr] }))
        }
        p if p == format!("/repos/{REPO}/commits/{HEAD_SHA}/status") => MockReply::ok(json!({
            "sha": HEAD_SHA,
            "state": "success",
            "total_count": 1,
            "statuses": [{
                "id": 301,
                "context": "legacy",
                "state": "success",
                "target_url": "javascript:alert(1)"
            }]
        })),
        p if p == format!("/repos/{REPO}/actions/runs") => {
            let mut wf = workflow_run_json(
                9001,
                42,
                2,
                &format!("CI \u{202e}{secret_for_server} {BOT_TOKEN} ?password={kv_secret}"),
                "completed",
                Some("success"),
            );
            wf["created_at"] = json!("not-a-timestamp");
            wf["run_started_at"] = json!("2026-12-21T06:00:05.125Z");
            wf["html_url"] = json!("http://insecure.example/run");
            MockReply::ok(json!({ "total_count": 1, "workflow_runs": [wf] }))
        }
        p if p == format!("/repos/{REPO}/actions/runs/9001/attempts/2/jobs") => {
            let mut job = workflow_job_json(
                5001,
                9001,
                2,
                &format!("build\x1b[31m {}", "x".repeat(250)),
                "completed",
                Some("success"),
            );
            job["runner_name"] = json!(format!("runner {secret_for_server} {home_for_server}"));
            job["labels"] = json!(["macos-latest", format!("Bearer {secret_for_server}")]);
            job["started_at"] = json!("2026-12-21T06:00:10.200Z");
            job["completed_at"] = json!("2026-12-21T06:00:25.800Z");
            job["html_url"] = json!(format!(
                "https://github.com/{REPO}/runs/9001?token={BOT_TOKEN}"
            ));
            MockReply::ok(json!({ "total_count": 1, "jobs": [job] }))
        }
        _ => base_route_reply(req),
    })
    .await;

    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    let serialized = serde_json::to_string(&ev).unwrap();
    assert!(!serialized.contains(&secret));
    assert!(!serialized.contains(kv_secret));
    assert!(!serialized.contains(BOT_TOKEN));
    assert!(!serialized.contains(&home_path));
    assert!(!serialized.contains('\u{202e}'));
    assert!(!serialized.contains('\x1b'));

    let checks = ev.checks.as_ref().unwrap();
    assert!(checks.checks.iter().all(|c| c.html_url.is_none()));

    let wf = &ev.workflow_runs[0];
    assert!(wf.created_at.is_none());
    assert_eq!(
        wf.run_started_at.as_deref(),
        Some("2026-12-21T06:00:05.125Z")
    );
    assert!(wf.html_url.is_none());
    assert!(wf.jobs[0].name.len() <= 200);
    assert_eq!(wf.jobs[0].duration_seconds, Some(15));
    assert!(wf.jobs[0].html_url.is_none());
    task.abort();
}

#[tokio::test]
async fn oversized_workflow_runs_response_is_bounded_and_reported_truncated() {
    let huge = "a".repeat(2 * 1024 * 1024 + 1024);
    let (client, _, task) = spawn_fixture(move |req, _| {
        if req.path == format!("/repos/{REPO}/actions/runs") {
            MockReply::ok(json!({
                "total_count": 1,
                "workflow_runs": [workflow_run_json(9001, 42, 1, &huge, "completed", Some("success"))]
            }))
        } else {
            base_route_reply(req)
        }
    })
    .await;
    let ev = client
        .candidate_ci_evidence(&default_request())
        .await
        .unwrap();
    assert!(!ev.read_complete());
    assert!(!ev.workflow_runs_complete);
    assert!(ev
        .gaps
        .iter()
        .any(|g| g.scope == CiEvidenceScope::WorkflowRuns && g.kind == CiGapKind::Truncated));
    task.abort();
}

#[test]
fn offline_sanitizers_redact_secrets_controls_urls_and_timestamps() {
    use super::ci_evidence::{
        sanitize_provider_text, sanitize_status_token, sanitize_timestamp, sanitize_url,
        timestamp_whole_seconds, MAX_NAME_BYTES, MAX_URL_BYTES,
    };

    let client =
        GitHubScmClient::new(GitHubConfig::new(SecretToken::new(BOT_TOKEN), None)).unwrap();
    let ghs = ["gh", "s_", "fixturevalue123456"].concat();
    let ghu = ["gh", "u_", "fixturevalue123456"].concat();
    let ghr = ["gh", "r_", "fixturevalue123456"].concat();
    let xoxa = ["xox", "a-12345"].concat();
    let home = ["/", "U", "sers/alice/secret"].concat();
    let email = ["alice", "@", "example.test"].concat();
    let raw = format!(
        "CI\u{202e}\x1b {BOT_TOKEN} {ghs} {ghu} {ghr} {xoxa} Bearer tok123 {home} {email} ?access_token=abc&password=xyz api_key=k1"
    );
    let sanitized = sanitize_provider_text(&raw, MAX_NAME_BYTES, &client);
    assert!(sanitized.altered);
    for forbidden in [
        BOT_TOKEN, &ghs, &ghu, &ghr, &xoxa, "tok123", &home, &email, "abc", "xyz", "k1",
        "\u{202e}", "\x1b",
    ] {
        assert!(
            !sanitized.value.contains(forbidden),
            "leaked {forbidden:?} in {:?}",
            sanitized.value
        );
    }

    let cjk = "测".repeat(100);
    let truncated = sanitize_provider_text(&cjk, 10, &client);
    assert!(truncated.truncated);
    assert_eq!(truncated.value, "测测测");

    assert_eq!(
        sanitize_url("https://github.com/o/r/actions/runs/1", &client).as_deref(),
        Some("https://github.com/o/r/actions/runs/1")
    );
    for bad_url in [
        "http://github.com/o/r".to_owned(),
        "javascript:alert(1)".to_owned(),
        "https://user:pass@example.invalid/o/r".to_owned(),
        format!("https://github.com/o/r?token={BOT_TOKEN}"),
        "https://github.com/o/r?access_token=abc".to_owned(),
        "https://github.com/o/r\nfoo".to_owned(),
        format!("https://github.com/{}", "a".repeat(MAX_URL_BYTES)),
    ] {
        assert!(sanitize_url(&bad_url, &client).is_none(), "{bad_url}");
    }

    assert_eq!(
        sanitize_status_token("in_progress", &client).as_deref(),
        Some("in_progress")
    );
    for bad_status in ["", "COMPLETED", "ok\n", "ok fail", BOT_TOKEN] {
        assert!(sanitize_status_token(bad_status, &client).is_none());
    }

    assert_eq!(
        sanitize_timestamp(Some("2026-12-21T06:00:05.125Z")),
        Ok(Some("2026-12-21T06:00:05.125Z".into()))
    );
    assert_eq!(
        timestamp_whole_seconds(Some("2026-12-21T06:00:05.125Z")).as_deref(),
        Some("2026-12-21T06:00:05Z")
    );
    for bad_ts in [
        "not-a-time",
        "2026-12-21T06:00:05+00:00",
        "2026-13-01T00:00:00Z",
        "2026-12-21T24:00:00Z",
        "2026-12-21T00:00:00.Z",
    ] {
        assert!(sanitize_timestamp(Some(bad_ts)).is_err(), "{bad_ts}");
    }
}

#[test]
fn offline_error_classification_and_candidate_ci_sanitization_preserve_scopes_and_bounds() {
    use super::ci_evidence::{
        classify_scm_error, GapList, MAX_EVIDENCE_CHECKS, MAX_EVIDENCE_REQUIRED, MAX_GAPS,
    };
    use super::{CandidateCi, CheckRunInfo, RequiredCheck};

    let client =
        GitHubScmClient::new(GitHubConfig::new(SecretToken::new(BOT_TOKEN), None)).unwrap();

    let (scope, kind, msg) = classify_scm_error(
        ScmError::Http {
            op: "candidate_ci_workflow_runs",
            status: 403,
            message: format!("denied {BOT_TOKEN}"),
        },
        CiEvidenceScope::WorkflowRuns,
        &client,
    );
    assert_eq!(scope, CiEvidenceScope::WorkflowRuns);
    assert_eq!(kind, CiGapKind::AccessDenied { status: 403 });
    assert!(!msg.contains(BOT_TOKEN));

    let job_scope = CiEvidenceScope::WorkflowJobs {
        run_id: 9001,
        run_attempt: 2,
    };
    let (scope, kind, _) = classify_scm_error(
        ScmError::Http {
            op: "candidate_ci_workflow_jobs",
            status: 403,
            message: "denied".into(),
        },
        job_scope.clone(),
        &client,
    );
    assert_eq!(scope, job_scope);
    assert_eq!(kind, CiGapKind::AccessDenied { status: 403 });

    let (scope, kind, _) = classify_scm_error(
        ScmError::Http {
            op: "ci_protection",
            status: 403,
            message: "denied".into(),
        },
        CiEvidenceScope::CandidateCi,
        &client,
    );
    assert_eq!(scope, CiEvidenceScope::BranchRequirements);
    assert_eq!(kind, CiGapKind::AccessDenied { status: 403 });

    let (scope, kind, _) = classify_scm_error(
        ScmError::Http {
            op: "read-only request",
            status: 400,
            message: "GitHub response for candidate_ci_workflow_runs exceeded the size limit and was truncated".into(),
        },
        CiEvidenceScope::WorkflowRuns,
        &client,
    );
    assert_eq!(scope, CiEvidenceScope::WorkflowRuns);
    assert_eq!(kind, CiGapKind::Truncated);

    let (scope, kind, _) = classify_scm_error(
        ScmError::InvalidResponse { op: "candidate_ci" },
        CiEvidenceScope::CandidateCi,
        &client,
    );
    assert_eq!(scope, CiEvidenceScope::CandidateCi);
    assert_eq!(kind, CiGapKind::InvalidOrMismatchedData);

    // CandidateCi sanitization preserves distinct source identities, drops unsafe URLs,
    // flags invalid ids/names/statuses, and bounds output and gaps.
    let mut gaps = GapList::new();
    let sanitized = client.sanitize_candidate_ci(
        CandidateCi {
            required: vec![RequiredCheck {
                context: "ci".into(),
                app_id: Some(15368),
            }],
            checks: vec![
                CheckRunInfo {
                    source: CheckSource::Run {
                        app_id: Some(15368),
                    },
                    id: 101,
                    name: "ci".into(),
                    status: "completed".into(),
                    conclusion: Some("success".into()),
                    html_url: Some("https://github.com/o/r/runs/101".into()),
                },
                CheckRunInfo {
                    source: CheckSource::CommitStatus,
                    id: 301,
                    name: "ci".into(),
                    status: "completed".into(),
                    conclusion: Some("failure".into()),
                    html_url: Some("http://insecure.example/301".into()),
                },
                CheckRunInfo {
                    source: CheckSource::Run {
                        app_id: Some(15368),
                    },
                    id: 0,
                    name: "bad-id".into(),
                    status: "completed".into(),
                    conclusion: Some("success".into()),
                    html_url: None,
                },
            ],
        },
        &mut gaps,
    );
    assert_eq!(sanitized.checks.len(), 2);
    assert_ne!(sanitized.checks[0].ledger_id, sanitized.checks[1].ledger_id);
    assert!(sanitized.checks[0].html_url.is_some());
    assert!(sanitized.checks[1].html_url.is_none());
    assert_eq!(sanitized.as_candidate_ci().checks.len(), 2);
    assert!(!gaps.into_vec().is_empty());

    let mut bound_gaps = GapList::new();
    let bounded = client.sanitize_candidate_ci(
        CandidateCi {
            required: (0..=MAX_EVIDENCE_REQUIRED)
                .map(|i| RequiredCheck {
                    context: format!("req-{i}"),
                    app_id: None,
                })
                .collect(),
            checks: (1..=(MAX_EVIDENCE_CHECKS as u64 + 1))
                .map(|id| CheckRunInfo {
                    source: CheckSource::Run {
                        app_id: Some(15368),
                    },
                    id,
                    name: format!("chk-{id}"),
                    status: "completed".into(),
                    conclusion: Some("success".into()),
                    html_url: None,
                })
                .collect(),
        },
        &mut bound_gaps,
    );
    assert!(bounded.required_truncated);
    assert!(bounded.checks_truncated);
    assert_eq!(bounded.required.len(), MAX_EVIDENCE_REQUIRED);
    assert_eq!(bounded.checks.len(), MAX_EVIDENCE_CHECKS);

    let mut capped = GapList::new();
    for i in 0..(MAX_GAPS + 20) {
        capped.push(
            CiEvidenceScope::WorkflowRuns,
            CiGapKind::InvalidOrMismatchedData,
            format!("gap-{i}"),
        );
    }
    let capped = capped.into_vec();
    assert_eq!(capped.len(), MAX_GAPS);
    assert_eq!(capped.last().unwrap().kind, CiGapKind::Truncated);
}
