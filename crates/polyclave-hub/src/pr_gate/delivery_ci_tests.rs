use super::*;
use crate::scm::{
    CandidateChecksEvidence, CheckEvidence, CheckSource, GitHubConfig, GitHubScmClient,
    SecretToken, WorkflowJobEvidence,
};
use axum::{
    extract::State,
    http::{StatusCode, Uri},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use polyclave_proto::TestResultSource;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

const REPO: &str = "Owner-1/repo_test";
const BASE_BRANCH: &str = "main";
const LEAD_BRANCH: &str = "lead/d35-ci";
const BASE_SHA: &str = "1111111111111111111111111111111111111111";
const OTHER_BASE_SHA: &str = "2222222222222222222222222222222222222222";
const HEAD_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ACTIONS_APP: u64 = 15368;
const THIRD_PARTY_APP: u64 = 20001;
const BOT_TOKEN: &str = "fixture-token-delivery-ci";

fn request() -> CandidateCiRequest {
    CandidateCiRequest {
        repo_slug: REPO.to_owned(),
        lead_branch: LEAD_BRANCH.to_owned(),
        base_branch: BASE_BRANCH.to_owned(),
        expected_base_sha: Some(BASE_SHA.to_owned()),
        head_sha: HEAD_SHA.to_owned(),
    }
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

fn status_json(id: u64, context: &str, state: &str) -> Value {
    json!({
        "id": id,
        "context": context,
        "state": state,
        "target_url": format!("https://ci.example.invalid/{id}")
    })
}

fn run_json(
    run_id: u64,
    workflow_id: u64,
    attempt: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
    (started, updated): (&str, &str),
) -> Value {
    json!({
        "id": run_id,
        "workflow_id": workflow_id,
        "run_attempt": attempt,
        "name": name,
        "event": "push",
        "head_branch": LEAD_BRANCH,
        "head_sha": HEAD_SHA,
        "status": status,
        "conclusion": conclusion,
        "created_at": "2026-12-21T06:00:00Z",
        "run_started_at": started,
        "updated_at": updated,
        "html_url": format!("https://github.com/{REPO}/actions/runs/{run_id}"),
        "repository": { "full_name": REPO },
        "head_repository": { "full_name": REPO }
    })
}

fn job_json(
    job_id: u64,
    run_id: u64,
    attempt: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
) -> Value {
    json!({
        "id": job_id,
        "run_id": run_id,
        "run_attempt": attempt,
        "head_sha": HEAD_SHA,
        "workflow_name": "CI",
        "name": name,
        "status": status,
        "conclusion": conclusion,
        "created_at": "2026-12-21T06:00:05Z",
        "started_at": "2026-12-21T06:00:10Z",
        "completed_at": "2026-12-21T06:00:55Z",
        "runner_name": "runner-1",
        "labels": ["macos-latest"],
        "html_url": format!("https://github.com/{REPO}/actions/runs/{run_id}/job/{job_id}")
    })
}

fn test_row(sha: &str, source: TestResultSource, status: TestStatus, name: &str) -> TestResultDto {
    TestResultDto {
        sha: sha.to_owned(),
        source,
        status,
        name: name.to_owned(),
        summary: "fixture".into(),
        recorded_at: "2026-12-21T06:01:00Z".into(),
    }
}

fn synthetic_evidence(
    checks: Vec<CheckEvidence>,
    required: Vec<RequiredCheck>,
    workflow_runs: Vec<WorkflowRunEvidence>,
) -> CandidateCiEvidence {
    CandidateCiEvidence {
        repo_slug: REPO.to_owned(),
        tips: VerifiedTips {
            base_branch: BASE_BRANCH.to_owned(),
            base_sha: BASE_SHA.to_owned(),
            lead_branch: LEAD_BRANCH.to_owned(),
            head_sha: HEAD_SHA.to_owned(),
            base_sha_matched_expected: Some(true),
        },
        checks: Some(CandidateChecksEvidence {
            required,
            checks,
            checks_truncated: false,
            required_truncated: false,
        }),
        workflow_runs,
        workflow_runs_complete: true,
        gaps: Vec::new(),
    }
}

fn check_ev(
    source: CheckSource,
    check_id: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
) -> CheckEvidence {
    let info = CheckRunInfo {
        source: source.clone(),
        id: check_id,
        name: name.to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        html_url: None,
    };
    let ledger_id = info.ledger_id();
    CheckEvidence {
        source,
        check_id,
        ledger_id,
        name: name.to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        html_url: None,
    }
}

fn workflow_run_ev(
    run_id: u64,
    workflow_id: Option<u64>,
    run_attempt: u64,
    name: &str,
    outcome: (&str, Option<&str>),
    (started, updated): (Option<&str>, Option<&str>),
    jobs: Vec<WorkflowJobEvidence>,
) -> WorkflowRunEvidence {
    let (status, conclusion) = outcome;
    WorkflowRunEvidence {
        run_id,
        workflow_id,
        run_attempt,
        name: name.to_owned(),
        event: "push".into(),
        head_branch: LEAD_BRANCH.to_owned(),
        head_sha: HEAD_SHA.to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        created_at: Some("2026-12-21T06:00:00Z".into()),
        run_started_at: started.map(str::to_owned),
        updated_at: updated.map(str::to_owned),
        html_url: None,
        jobs,
        jobs_complete: true,
    }
}

fn job_ev(
    job_id: u64,
    run_id: u64,
    run_attempt: u64,
    name: &str,
    status: &str,
    conclusion: Option<&str>,
) -> WorkflowJobEvidence {
    WorkflowJobEvidence {
        job_id,
        run_id,
        run_attempt,
        workflow_name: Some("CI".into()),
        name: name.to_owned(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        created_at: Some("2026-12-21T06:00:05Z".into()),
        started_at: Some("2026-12-21T06:00:10Z".into()),
        completed_at: Some("2026-12-21T06:00:55Z".into()),
        duration_seconds: Some(45),
        runner_name: Some("runner-1".into()),
        labels: vec!["macos-latest".into()],
        html_url: None,
    }
}

fn has_reason(summary: &DeliveryCiSummary, code: DeliveryCiReasonCode) -> bool {
    summary.reasons.iter().any(|r| r.code == code)
}

#[derive(Clone)]
struct HttpFixture {
    base_sha_before: String,
    base_sha_after: String,
    lead_sha_before: String,
    lead_sha_after: String,
    required_checks: Vec<Value>,
    check_runs: Vec<Value>,
    statuses: Vec<Value>,
    status_state: String,
    workflow_runs: Vec<Value>,
    jobs_by_attempt: HashMap<(u64, u64), Vec<Value>>,
    protection_status: StatusCode,
    workflow_status: StatusCode,
    override_jobs_total: Option<((u64, u64), u64)>,
}

impl Default for HttpFixture {
    fn default() -> Self {
        let mut jobs_by_attempt = HashMap::new();
        jobs_by_attempt.insert(
            (9001, 1),
            vec![
                job_json(5001, 9001, 1, "build", "completed", Some("success")),
                job_json(5002, 9001, 1, "lint", "completed", Some("success")),
            ],
        );
        Self {
            base_sha_before: BASE_SHA.to_owned(),
            base_sha_after: BASE_SHA.to_owned(),
            lead_sha_before: HEAD_SHA.to_owned(),
            lead_sha_after: HEAD_SHA.to_owned(),
            required_checks: vec![json!({ "context": "build", "app_id": ACTIONS_APP })],
            check_runs: vec![
                check_run_json(101, ACTIONS_APP, "build", "completed", Some("success")),
                check_run_json(102, ACTIONS_APP, "lint", "completed", Some("success")),
            ],
            statuses: Vec::new(),
            status_state: "pending".into(),
            workflow_runs: vec![run_json(
                9001,
                42,
                1,
                "CI",
                "completed",
                Some("success"),
                ("2026-12-21T06:00:05Z", "2026-12-21T06:01:05Z"),
            )],
            jobs_by_attempt,
            protection_status: StatusCode::OK,
            workflow_status: StatusCode::OK,
            override_jobs_total: None,
        }
    }
}

struct ServerState {
    fixture: HttpFixture,
    calls: HashMap<String, usize>,
}

async fn spawn_http_client(
    fixture: HttpFixture,
) -> (
    GitHubScmClient,
    Arc<Mutex<ServerState>>,
    tokio::task::JoinHandle<()>,
) {
    let state = Arc::new(Mutex::new(ServerState {
        fixture,
        calls: HashMap::new(),
    }));
    let app = Router::new()
        .fallback(get(
            |State(st): State<Arc<Mutex<ServerState>>>, uri: Uri| async move {
                let path = uri.path().to_owned();
                let (status, body) = {
                    let mut guard = st.lock().unwrap();
                    let count = guard.calls.entry(path.clone()).or_insert(0);
                    let call_idx = *count;
                    *count += 1;
                    let f = &guard.fixture;
                    if path == format!("/repos/{REPO}/branches/main") {
                        let sha = if call_idx == 0 {
                            &f.base_sha_before
                        } else {
                            &f.base_sha_after
                        };
                        (
                            StatusCode::OK,
                            json!({ "name": BASE_BRANCH, "commit": { "sha": sha }, "protected": true }),
                        )
                    } else if path == format!("/repos/{REPO}/branches/lead%2Fd35-ci") {
                        let sha = if call_idx == 0 {
                            &f.lead_sha_before
                        } else {
                            &f.lead_sha_after
                        };
                        (
                            StatusCode::OK,
                            json!({ "name": LEAD_BRANCH, "commit": { "sha": sha }, "protected": false }),
                        )
                    } else if path == format!("/repos/{REPO}/branches/main/protection") {
                        if f.protection_status == StatusCode::OK {
                            (
                                StatusCode::OK,
                                json!({
                                    "url": format!("https://api.github.com/repos/{REPO}/branches/main/protection"),
                                    "required_status_checks": {
                                        "contexts": [],
                                        "checks": f.required_checks
                                    }
                                }),
                            )
                        } else {
                            (f.protection_status, json!({ "message": "forbidden" }))
                        }
                    } else if path == format!("/repos/{REPO}/rules/branches/main") {
                        (StatusCode::OK, json!([]))
                    } else if path == format!("/repos/{REPO}/commits/{HEAD_SHA}/check-runs") {
                        (
                            StatusCode::OK,
                            json!({ "total_count": f.check_runs.len(), "check_runs": f.check_runs }),
                        )
                    } else if path == format!("/repos/{REPO}/commits/{HEAD_SHA}/status") {
                        (
                            StatusCode::OK,
                            json!({
                                "sha": HEAD_SHA,
                                "state": f.status_state,
                                "total_count": f.statuses.len(),
                                "statuses": f.statuses
                            }),
                        )
                    } else if path == format!("/repos/{REPO}/actions/runs") {
                        if f.workflow_status == StatusCode::OK {
                            (
                                StatusCode::OK,
                                json!({ "total_count": f.workflow_runs.len(), "workflow_runs": f.workflow_runs }),
                            )
                        } else {
                            (f.workflow_status, json!({ "message": format!("err {BOT_TOKEN}") }))
                        }
                    } else if let Some(rest) = path
                        .strip_prefix(&format!("/repos/{REPO}/actions/runs/"))
                        .and_then(|s| s.strip_suffix("/jobs"))
                    {
                        let parts: Vec<&str> = rest.split('/').collect();
                        if parts.len() == 3 && parts[1] == "attempts" {
                            let run_id = parts[0].parse::<u64>().unwrap_or(0);
                            let attempt = parts[2].parse::<u64>().unwrap_or(0);
                            let jobs = f
                                .jobs_by_attempt
                                .get(&(run_id, attempt))
                                .cloned()
                                .unwrap_or_default();
                            let total = match f.override_jobs_total {
                                Some((key, t)) if key == (run_id, attempt) => t,
                                _ => jobs.len() as u64,
                            };
                            (StatusCode::OK, json!({ "total_count": total, "jobs": jobs }))
                        } else {
                            (StatusCode::NOT_FOUND, json!({ "message": "bad jobs path" }))
                        }
                    } else {
                        (StatusCode::NOT_FOUND, json!({ "message": "unexpected path" }))
                    }
                };
                (status, Json(body)).into_response()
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

#[test]
fn offline_requires_expected_base_sha_and_valid_policy_and_tips() {
    let ev = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(THIRD_PARTY_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![],
    );
    let policy = RepoCiPolicy::default();

    let mut no_base = request();
    no_base.expected_base_sha = None;
    let summary = classify_candidate_ci(&no_base, &policy, &ev, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(!summary.verdict.is_satisfied());
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::MissingExpectedBaseSha
    ));

    let mut bad_tips = ev.clone();
    bad_tips.tips.base_sha_matched_expected = None;
    let summary = classify_candidate_ci(&request(), &policy, &bad_tips, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&summary, DeliveryCiReasonCode::TipMismatch));

    let mut wrong_lead = ev.clone();
    wrong_lead.tips.head_sha = OTHER_HEAD_SHA.to_owned();
    let summary = classify_candidate_ci(&request(), &policy, &wrong_lead, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&summary, DeliveryCiReasonCode::TipMismatch));

    let bad_policy = RepoCiPolicy {
        mode: CiMode::Required,
        required: vec!["Build".into()],
        optional: vec!["build".into()],
        no_remote_ci: false,
    };
    let summary = classify_candidate_ci(&request(), &bad_policy, &ev, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&summary, DeliveryCiReasonCode::InvalidPolicy));

    // Passing snapshot with distinct third-party app succeeds cleanly.
    let ok = classify_candidate_ci(&request(), &policy, &ev, &[]);
    assert_eq!(ok.verdict, DeliveryCiVerdict::Passed);
    assert!(ok.verdict.is_satisfied());
    assert!(ok.legacy_ready);

    // CommitStatus pass cannot satisfy a required check pinned to a specific app_id.
    let status_only = synthetic_evidence(
        vec![check_ev(
            CheckSource::CommitStatus,
            301,
            "build",
            "completed",
            Some("success"),
        )],
        vec![RequiredCheck {
            context: "build".into(),
            app_id: Some(ACTIONS_APP as i64),
        }],
        vec![],
    );
    let summary = classify_candidate_ci(&request(), &policy, &status_only, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::MissingRequiredCheck
    ));

    // Optional overlapping names in mode A stay PassedWithWarnings with source attribution;
    // mode B blocks the failing source.
    let overlap_opt = synthetic_evidence(
        vec![
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                10,
                "lint",
                "completed",
                Some("success"),
            ),
            check_ev(
                CheckSource::CommitStatus,
                301,
                "LINT",
                "completed",
                Some("failure"),
            ),
        ],
        vec![],
        vec![],
    );
    let opt_a = RepoCiPolicy {
        mode: CiMode::Required,
        required: vec![],
        optional: vec!["lint".into()],
        no_remote_ci: false,
    };
    let opt_b = RepoCiPolicy {
        mode: CiMode::All,
        ..opt_a.clone()
    };
    let sum_a = classify_candidate_ci(&request(), &opt_a, &overlap_opt, &[]);
    assert_eq!(sum_a.verdict, DeliveryCiVerdict::PassedWithWarnings);
    assert_eq!(sum_a.warnings.len(), 1);
    assert_eq!(sum_a.warnings[0].source, DeliveryCiSource::CommitStatus);
    assert!(sum_a.warnings[0].reason.contains("another source"));
    let sum_b = classify_candidate_ci(&request(), &opt_b, &overlap_opt, &[]);
    assert_eq!(sum_b.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(
        &sum_b,
        DeliveryCiReasonCode::OverlappingSourceConflict
    ));

    // no_remote_ci with remote required check still blocks even when checks are empty.
    let req_only = synthetic_evidence(
        vec![],
        vec![RequiredCheck {
            context: "build".into(),
            app_id: None,
        }],
        vec![],
    );
    let no_remote = RepoCiPolicy {
        no_remote_ci: true,
        ..RepoCiPolicy::default()
    };
    let host_ok = test_row(
        HEAD_SHA,
        TestResultSource::HostRun,
        TestStatus::Passed,
        "host",
    );
    let sum = classify_candidate_ci(&request(), &no_remote, &req_only, &[host_ok]);
    assert_eq!(sum.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(&sum, DeliveryCiReasonCode::NoRemoteCiConflict));
    assert!(has_reason(&sum, DeliveryCiReasonCode::MissingRequiredCheck));
}

#[test]
fn offline_rejects_duplicates_truncation_unknowns_skipped_and_mismatched_rows() {
    let policy = RepoCiPolicy {
        mode: CiMode::Required,
        required: vec!["build".into()],
        optional: vec!["docs".into()],
        no_remote_ci: false,
    };

    // Duplicate check id in same source (conflicting failure + success) stays Blocked with conflict reason.
    let dup = synthetic_evidence(
        vec![
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                10,
                "build",
                "completed",
                Some("failure"),
            ),
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                10,
                "build",
                "completed",
                Some("success"),
            ),
        ],
        vec![],
        vec![],
    );
    let summary = classify_candidate_ci(&request(), &policy, &dup, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::DuplicateOrConflictingEvidence
    ));

    // Duplicate check id with both passing still fails closed as Incomplete.
    let dup_ok = synthetic_evidence(
        vec![
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                10,
                "build",
                "completed",
                Some("success"),
            ),
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                10,
                "build",
                "completed",
                Some("success"),
            ),
        ],
        vec![],
        vec![],
    );
    let summary = classify_candidate_ci(&request(), &policy, &dup_ok, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::DuplicateOrConflictingEvidence
    ));

    // Truncated checks cannot pass.
    let mut trunc = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(THIRD_PARTY_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![],
    );
    trunc.checks.as_mut().unwrap().checks_truncated = true;
    let summary = classify_candidate_ci(&request(), &policy, &trunc, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(!summary.read_complete);

    // Skipped optional check stays Pending even in mode A (no exemption).
    let skipped = synthetic_evidence(
        vec![
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                10,
                "build",
                "completed",
                Some("success"),
            ),
            check_ev(
                CheckSource::Run {
                    app_id: Some(THIRD_PARTY_APP),
                },
                11,
                "docs",
                "completed",
                Some("skipped"),
            ),
        ],
        vec![],
        vec![],
    );
    let summary = classify_candidate_ci(&request(), &policy, &skipped, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Pending);
    assert!(!summary.legacy_ready);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::CheckSkippedOrNeutral
    ));

    // Unknown conclusion (`startup_failure`) stays Incomplete, never green.
    let unknown = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(THIRD_PARTY_APP),
            },
            10,
            "build",
            "completed",
            Some("startup_failure"),
        )],
        vec![],
        vec![],
    );
    let summary = classify_candidate_ci(&request(), &policy, &unknown, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::CheckUnknownState
    ));

    // Mismatched recorded SHA row cannot satisfy host_run or pass silently.
    let empty_ev = synthetic_evidence(vec![], vec![], vec![]);
    let no_remote = RepoCiPolicy {
        no_remote_ci: true,
        ..RepoCiPolicy::default()
    };
    let wrong_sha_row = test_row(
        OTHER_HEAD_SHA,
        TestResultSource::HostRun,
        TestStatus::Passed,
        "host",
    );
    let summary = classify_candidate_ci(&request(), &no_remote, &empty_ev, &[wrong_sha_row]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(!summary.host_run_passed);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::RecordedResultMismatch
    ));

    // WorkerClaim is ignored; incomplete marker always blocks.
    let base_ok = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(THIRD_PARTY_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![],
    );
    let summary = classify_candidate_ci(
        &request(),
        &policy,
        &base_ok,
        &[
            test_row(
                HEAD_SHA,
                TestResultSource::WorkerClaim,
                TestStatus::Failed,
                "",
            ),
            test_row(
                HEAD_SHA,
                TestResultSource::Ci,
                TestStatus::Pending,
                crate::scm_observer::INCOMPLETE_CHECKS_NAME,
            ),
        ],
    );
    assert_eq!(summary.verdict, DeliveryCiVerdict::Pending);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::RecordedResultBlocks
    ));

    // Distinct check/workflow/run/job IDs sharing numeric value 100 do not collide.
    let same_num = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(ACTIONS_APP),
            },
            100,
            "build",
            "completed",
            Some("success"),
        )],
        vec![RequiredCheck {
            context: "build".into(),
            app_id: Some(ACTIONS_APP as i64),
        }],
        vec![workflow_run_ev(
            100,
            Some(100),
            1,
            "CI",
            ("completed", Some("success")),
            (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
            vec![job_ev(100, 100, 1, "build", "completed", Some("success"))],
        )],
    );
    let summary = classify_candidate_ci(&request(), &policy, &same_num, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Passed);
    assert_eq!(summary.observed_checks[0].check_id, 100);
    assert_eq!(summary.observed_workflow_runs[0].run_id, 100);
    assert_eq!(summary.observed_workflow_runs[0].workflow_id, Some(100));
    assert_eq!(summary.observed_workflow_runs[0].jobs[0].job_id, 100);

    // Actions check run with zero push workflow runs stays Pending.
    let missing_wf = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(ACTIONS_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![],
    );
    let summary = classify_candidate_ci(&request(), &policy, &missing_wf, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Pending);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::MissingPushWorkflowRun
    ));
}

#[test]
fn offline_workflow_retry_ordering_handles_attempts_fractional_seconds_and_ties() {
    let policy = RepoCiPolicy::default();
    let checks = vec![check_ev(
        CheckSource::Run {
            app_id: Some(ACTIONS_APP),
        },
        10,
        "build",
        "completed",
        Some("success"),
    )];

    // Fractional `.9Z` is strictly newer than whole-second `Z`.
    let newer_retry_fails = synthetic_evidence(
        checks.clone(),
        vec![],
        vec![
            workflow_run_ev(
                9001,
                Some(42),
                1,
                "CI",
                ("completed", Some("success")),
                (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
                vec![job_ev(1, 9001, 1, "build", "completed", Some("success"))],
            ),
            workflow_run_ev(
                9002,
                Some(42),
                1,
                "CI",
                ("completed", Some("failure")),
                (
                    Some("2026-12-21T06:00:05.9Z"),
                    Some("2026-12-21T06:01:05.9Z"),
                ),
                vec![job_ev(2, 9002, 1, "build", "completed", Some("failure"))],
            ),
        ],
    );
    let summary = classify_candidate_ci(&request(), &policy, &newer_retry_fails, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Blocked);
    assert!(!summary.observed_workflow_runs[0].is_latest);
    assert_eq!(
        summary.observed_workflow_runs[0].superseded_by_run_id,
        Some(9002)
    );
    assert!(summary.observed_workflow_runs[1].is_latest);

    // Inverted start/update ordering is ambiguous and cannot establish success.
    let ambiguous = synthetic_evidence(
        checks,
        vec![],
        vec![
            workflow_run_ev(
                9001,
                Some(42),
                1,
                "CI",
                ("completed", Some("success")),
                (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:05:00Z")),
                vec![job_ev(1, 9001, 1, "build", "completed", Some("success"))],
            ),
            workflow_run_ev(
                9002,
                Some(42),
                1,
                "CI",
                ("completed", Some("success")),
                (Some("2026-12-21T06:02:00Z"), Some("2026-12-21T06:03:00Z")),
                vec![job_ev(2, 9002, 1, "build", "completed", Some("success"))],
            ),
        ],
    );
    let summary = classify_candidate_ci(&request(), &policy, &ambiguous, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::AmbiguousWorkflowOrdering
    ));

    // Rerun of an older run_id (attempt 2) with newer timestamps invalidates a higher run_id's success.
    let older_run_rerun = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(ACTIONS_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![
            workflow_run_ev(
                9001,
                Some(42),
                2,
                "CI",
                ("completed", Some("failure")),
                (Some("2026-12-21T06:10:00Z"), Some("2026-12-21T06:11:00Z")),
                vec![job_ev(1, 9001, 2, "build", "completed", Some("failure"))],
            ),
            workflow_run_ev(
                9002,
                Some(42),
                1,
                "CI",
                ("completed", Some("success")),
                (Some("2026-12-21T06:05:00Z"), Some("2026-12-21T06:06:00Z")),
                vec![job_ev(2, 9002, 1, "build", "completed", Some("success"))],
            ),
        ],
    );
    let summary = classify_candidate_ci(&request(), &policy, &older_run_rerun, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Blocked);
    assert!(summary.observed_workflow_runs[0].is_latest);
    assert!(!summary.observed_workflow_runs[1].is_latest);
    assert_eq!(
        summary.observed_workflow_runs[1].superseded_by_run_id,
        Some(9001)
    );

    // Same run_id with attempt 1 success and attempt 2 failure blocks.
    let attempt_retry = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(ACTIONS_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![
            workflow_run_ev(
                9001,
                Some(42),
                1,
                "CI",
                ("completed", Some("success")),
                (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
                vec![job_ev(1, 9001, 1, "build", "completed", Some("success"))],
            ),
            workflow_run_ev(
                9001,
                Some(42),
                2,
                "CI",
                ("completed", Some("failure")),
                (Some("2026-12-21T06:02:05Z"), Some("2026-12-21T06:03:05Z")),
                vec![job_ev(2, 9001, 2, "build", "completed", Some("failure"))],
            ),
        ],
    );
    let summary = classify_candidate_ci(&request(), &policy, &attempt_retry, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Blocked);
    assert!(!summary.observed_workflow_runs[0].is_latest);
    assert!(summary.observed_workflow_runs[1].is_latest);

    // Contradictory workflow failure with all jobs passing still blocks in mode A.
    let mode_a = RepoCiPolicy {
        mode: CiMode::Required,
        required: vec!["build".into()],
        optional: vec!["lint".into()],
        no_remote_ci: false,
    };
    let contradiction = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(ACTIONS_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![workflow_run_ev(
            9001,
            Some(42),
            1,
            "CI",
            ("completed", Some("failure")),
            (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
            vec![
                job_ev(1, 9001, 1, "build", "completed", Some("success")),
                job_ev(2, 9001, 1, "lint", "completed", Some("success")),
            ],
        )],
    );
    let summary = classify_candidate_ci(&request(), &mode_a, &contradiction, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(
        &summary,
        DeliveryCiReasonCode::WorkflowRunFailed
    ));

    // Active optional job warns in mode A and stays Pending in mode B.
    let opt_pending = synthetic_evidence(
        vec![
            check_ev(
                CheckSource::Run {
                    app_id: Some(ACTIONS_APP),
                },
                10,
                "build",
                "completed",
                Some("success"),
            ),
            check_ev(
                CheckSource::Run {
                    app_id: Some(ACTIONS_APP),
                },
                11,
                "lint",
                "in_progress",
                None,
            ),
        ],
        vec![],
        vec![workflow_run_ev(
            9001,
            Some(42),
            1,
            "lint",
            ("in_progress", None),
            (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
            vec![job_ev(1, 9001, 1, "lint", "in_progress", None)],
        )],
    );
    let mode_b = RepoCiPolicy {
        mode: CiMode::All,
        ..mode_a.clone()
    };
    assert_eq!(
        classify_candidate_ci(&request(), &mode_a, &opt_pending, &[]).verdict,
        DeliveryCiVerdict::PassedWithWarnings
    );
    assert_eq!(
        classify_candidate_ci(&request(), &mode_b, &opt_pending, &[]).verdict,
        DeliveryCiVerdict::Pending
    );

    // Mismatched workflow run event stays Incomplete.
    let mut wrong_event = workflow_run_ev(
        9001,
        Some(42),
        1,
        "CI",
        ("completed", Some("success")),
        (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
        vec![job_ev(1, 9001, 1, "build", "completed", Some("success"))],
    );
    wrong_event.event = "pull_request".into();
    let bad_ev = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(ACTIONS_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![wrong_event],
    );
    let summary = classify_candidate_ci(&request(), &policy, &bad_ev, &[]);
    assert_eq!(summary.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&summary, DeliveryCiReasonCode::TipMismatch));

    // Mode A optional failure warns across check, job, and derived workflow; Mode B and remote required block.
    let opt_fail = synthetic_evidence(
        vec![
            check_ev(
                CheckSource::Run {
                    app_id: Some(ACTIONS_APP),
                },
                101,
                "build",
                "completed",
                Some("success"),
            ),
            check_ev(
                CheckSource::Run {
                    app_id: Some(ACTIONS_APP),
                },
                102,
                "lint",
                "completed",
                Some("failure"),
            ),
        ],
        vec![RequiredCheck {
            context: "build".into(),
            app_id: Some(ACTIONS_APP as i64),
        }],
        vec![workflow_run_ev(
            9001,
            Some(42),
            1,
            "CI",
            ("completed", Some("failure")),
            (Some("2026-12-21T06:00:05Z"), Some("2026-12-21T06:01:05Z")),
            vec![
                job_ev(5001, 9001, 1, "build", "completed", Some("success")),
                job_ev(5002, 9001, 1, "lint", "completed", Some("failure")),
            ],
        )],
    );
    let sum_a = classify_candidate_ci(&request(), &mode_a, &opt_fail, &[]);
    assert_eq!(sum_a.verdict, DeliveryCiVerdict::PassedWithWarnings);
    assert!(sum_a.legacy_ready);
    assert_eq!(sum_a.warnings.len(), 3);
    let sum_b = classify_candidate_ci(&request(), &mode_b, &opt_fail, &[]);
    assert_eq!(sum_b.verdict, DeliveryCiVerdict::Blocked);
    assert!(!sum_b.legacy_ready);
    assert!(sum_b.warnings.is_empty());
    let mut opt_fail_protected = opt_fail;
    opt_fail_protected
        .checks
        .as_mut()
        .unwrap()
        .required
        .push(RequiredCheck {
            context: "lint".into(),
            app_id: Some(ACTIONS_APP as i64),
        });
    let sum_prot = classify_candidate_ci(&request(), &mode_a, &opt_fail_protected, &[]);
    assert_eq!(sum_prot.verdict, DeliveryCiVerdict::Blocked);
    assert!(sum_prot.warnings.is_empty());
    assert!(has_reason(
        &sum_prot,
        DeliveryCiReasonCode::RequiredCheckUnsuccessful
    ));
}

#[tokio::test]
async fn offline_read_and_classify_maps_scm_errors_and_blocks_missing_base_without_calling_scm() {
    use crate::scm::{
        BoxFuture, OpenPrRequest, PrChecksAndComments, PrState, PreflightReport, PullRequestInfo,
        SubmitReviewRequest, SubmittedReview,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    enum StubReply {
        Ok(Box<CandidateCiEvidence>),
        TipStale,
        Denied,
        Transport,
    }

    struct StubScm {
        calls: AtomicUsize,
        reply: StubReply,
    }

    impl ScmClient for StubScm {
        fn candidate_ci_evidence<'a>(
            &'a self,
            _req: &'a CandidateCiRequest,
        ) -> BoxFuture<'a, std::result::Result<CandidateCiEvidence, ScmError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let res = match &self.reply {
                StubReply::Ok(ev) => Ok((**ev).clone()),
                StubReply::TipStale => Err(ScmError::Http {
                    op: "candidate_ci_base_moved",
                    status: 409,
                    message: "base moved\nnow".into(),
                }),
                StubReply::Denied => Err(ScmError::Http {
                    op: "candidate_ci_workflow_runs",
                    status: 403,
                    message: "forbidden".into(),
                }),
                StubReply::Transport => Err(ScmError::Transport {
                    op: "candidate_ci_lead_tip",
                }),
            };
            Box::pin(async move { res })
        }
        fn candidate_ci<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<crate::scm::CandidateCi, ScmError>> {
            unreachable!()
        }
        fn preflight_repo<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
            _: polyclave_proto::ScmPolicy,
        ) -> BoxFuture<'a, std::result::Result<PreflightReport, ScmError>> {
            unreachable!()
        }
        fn open_or_find_pr<'a>(
            &'a self,
            _: OpenPrRequest,
        ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
            unreachable!()
        }
        fn submit_review<'a>(
            &'a self,
            _: SubmitReviewRequest,
        ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
            unreachable!()
        }
        fn request_reviewers<'a>(
            &'a self,
            _: &'a str,
            _: u64,
            _: &'a [String],
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            unreachable!()
        }
        fn comment_on_pr<'a>(
            &'a self,
            _: &'a str,
            _: u64,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            unreachable!()
        }
        fn get_pr_review_decision<'a>(
            &'a self,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<Option<String>, ScmError>> {
            unreachable!()
        }
        fn enable_auto_merge<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            unreachable!()
        }
        fn disable_auto_merge<'a>(
            &'a self,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            unreachable!()
        }
        fn merge_pull_request<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<crate::scm::MergeReceipt, ScmError>> {
            unreachable!()
        }
        fn get_pr_state<'a>(
            &'a self,
            _: &'a str,
            _: u64,
        ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
            unreachable!()
        }
        fn list_pr_checks_and_comments<'a>(
            &'a self,
            _: &'a str,
            _: u64,
            _: &'a str,
        ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
            unreachable!()
        }
    }

    let policy = RepoCiPolicy::default();
    let stub = StubScm {
        calls: AtomicUsize::new(0),
        reply: StubReply::TipStale,
    };
    let mut no_base = request();
    no_base.expected_base_sha = None;
    let sum = read_and_classify_candidate_ci(&stub, &no_base, &policy, &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(
        &sum,
        DeliveryCiReasonCode::MissingExpectedBaseSha
    ));
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);

    let sum = read_and_classify_candidate_ci(&stub, &request(), &policy, &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&sum, DeliveryCiReasonCode::TipMismatch));
    assert_eq!(sum.gaps[0].kind, CiGapKind::ChangingData);
    assert!(!sum.gaps[0].message.contains('\n'));
    assert_eq!(stub.calls.load(Ordering::SeqCst), 1);

    let denied = StubScm {
        calls: AtomicUsize::new(0),
        reply: StubReply::Denied,
    };
    let sum = read_and_classify_candidate_ci(&denied, &request(), &policy, &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert_eq!(sum.gaps[0].kind, CiGapKind::AccessDenied { status: 403 });

    let transport = StubScm {
        calls: AtomicUsize::new(0),
        reply: StubReply::Transport,
    };
    let sum = read_and_classify_candidate_ci(&transport, &request(), &policy, &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert_eq!(sum.gaps[0].kind, CiGapKind::Transport);

    let ev = synthetic_evidence(
        vec![check_ev(
            CheckSource::Run {
                app_id: Some(THIRD_PARTY_APP),
            },
            10,
            "build",
            "completed",
            Some("success"),
        )],
        vec![],
        vec![],
    );
    let ok = StubScm {
        calls: AtomicUsize::new(0),
        reply: StubReply::Ok(Box::new(ev)),
    };
    let sum = read_and_classify_candidate_ci(&ok, &request(), &policy, &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Passed);
    assert!(sum.legacy_ready);
}

#[tokio::test]
async fn http_mode_a_and_b_policy_switch_and_remote_required_override() {
    let mut fixture = HttpFixture {
        check_runs: vec![
            check_run_json(101, ACTIONS_APP, "build", "completed", Some("success")),
            check_run_json(102, ACTIONS_APP, "lint", "completed", Some("failure")),
        ],
        workflow_runs: vec![run_json(
            9001,
            42,
            1,
            "CI",
            "completed",
            Some("failure"),
            ("2026-12-21T06:00:05Z", "2026-12-21T06:01:05Z"),
        )],
        ..Default::default()
    };
    fixture.jobs_by_attempt.insert(
        (9001, 1),
        vec![
            job_json(5001, 9001, 1, "build", "completed", Some("success")),
            job_json(5002, 9001, 1, "lint", "completed", Some("failure")),
        ],
    );
    let (client, _st, task) = spawn_http_client(fixture).await;

    let evidence = client.candidate_ci_evidence(&request()).await.unwrap();
    let mode_a = RepoCiPolicy {
        mode: CiMode::Required,
        required: vec!["build".into()],
        optional: vec!["lint".into()],
        no_remote_ci: false,
    };
    let mode_b = RepoCiPolicy {
        mode: CiMode::All,
        ..mode_a.clone()
    };

    let sum_a = classify_candidate_ci(&request(), &mode_a, &evidence, &[]);
    assert_eq!(sum_a.verdict, DeliveryCiVerdict::PassedWithWarnings);
    assert!(sum_a.verdict.is_satisfied());
    assert!(sum_a.legacy_ready);
    assert_eq!(sum_a.warnings.len(), 3); // check run + job + derived workflow warning

    let sum_b = classify_candidate_ci(&request(), &mode_b, &evidence, &[]);
    assert_eq!(sum_b.verdict, DeliveryCiVerdict::Blocked);
    assert!(!sum_b.verdict.is_satisfied());
    assert!(!sum_b.legacy_ready);
    assert!(sum_b.warnings.is_empty());

    // Switching back to mode A re-evaluates cleanly without writes.
    let sum_a_again = read_and_classify_candidate_ci(&client, &request(), &mode_a, &[]).await;
    assert_eq!(sum_a_again.verdict, DeliveryCiVerdict::PassedWithWarnings);
    task.abort();

    // Remote required check overrides local optional even in mode A.
    let mut protected_lint = HttpFixture {
        required_checks: vec![
            json!({ "context": "build", "app_id": ACTIONS_APP }),
            json!({ "context": "lint", "app_id": ACTIONS_APP }),
        ],
        check_runs: vec![
            check_run_json(101, ACTIONS_APP, "build", "completed", Some("success")),
            check_run_json(102, ACTIONS_APP, "lint", "completed", Some("failure")),
        ],
        workflow_runs: vec![run_json(
            9001,
            42,
            1,
            "CI",
            "completed",
            Some("failure"),
            ("2026-12-21T06:00:05Z", "2026-12-21T06:01:05Z"),
        )],
        ..Default::default()
    };
    protected_lint.jobs_by_attempt.insert(
        (9001, 1),
        vec![
            job_json(5001, 9001, 1, "build", "completed", Some("success")),
            job_json(5002, 9001, 1, "lint", "completed", Some("failure")),
        ],
    );
    let (client, _st, task) = spawn_http_client(protected_lint).await;
    let sum = read_and_classify_candidate_ci(&client, &request(), &mode_a, &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Blocked);
    assert!(!sum.legacy_ready);
    assert!(sum.warnings.is_empty());
    assert!(has_reason(
        &sum,
        DeliveryCiReasonCode::RequiredCheckUnsuccessful
    ));
    task.abort();
}

#[tokio::test]
async fn http_overlapping_source_names_and_app_mismatch_block() {
    // CheckRun `build` (Actions) passes while legacy CommitStatus `BUILD` fails.
    let fixture = HttpFixture {
        statuses: vec![status_json(301, "BUILD", "failure")],
        status_state: "failure".into(),
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(fixture).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(
        &sum,
        DeliveryCiReasonCode::OverlappingSourceConflict
    ));
    assert!(sum
        .observed_checks
        .iter()
        .any(|c| matches!(c.source, CheckSource::CommitStatus) && c.check_id == 301));
    assert!(sum.observed_checks.iter().any(|c| matches!(
        c.source,
        CheckSource::Run {
            app_id: Some(ACTIONS_APP)
        }
    ) && c.check_id == 101));
    task.abort();

    // Only a different app_id passes `build` while branch protection pins ACTIONS_APP.
    let wrong_app = HttpFixture {
        check_runs: vec![
            check_run_json(201, THIRD_PARTY_APP, "build", "completed", Some("success")),
            check_run_json(202, ACTIONS_APP, "build", "completed", Some("failure")),
        ],
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(wrong_app).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Blocked);
    assert!(has_reason(
        &sum,
        DeliveryCiReasonCode::OverlappingSourceConflict
    ));
    task.abort();
}

#[tokio::test]
async fn http_retries_invalidate_old_success_and_rerun_replaces_old_failure() {
    // Stale passing check run + newer in-progress retry workflow run stays Pending.
    let mut retry_pending = HttpFixture {
        check_runs: vec![
            check_run_json(101, ACTIONS_APP, "build", "completed", Some("success")),
            check_run_json(102, ACTIONS_APP, "lint", "completed", Some("success")),
        ],
        workflow_runs: vec![
            run_json(
                9001,
                42,
                1,
                "CI",
                "completed",
                Some("success"),
                ("2026-12-21T06:00:05Z", "2026-12-21T06:01:05Z"),
            ),
            run_json(
                9002,
                42,
                1,
                "CI",
                "in_progress",
                None,
                ("2026-12-21T06:05:05Z", "2026-12-21T06:05:10Z"),
            ),
        ],
        ..Default::default()
    };
    retry_pending.jobs_by_attempt.insert(
        (9002, 1),
        vec![job_json(5003, 9002, 1, "build", "in_progress", None)],
    );
    let (client, _st, task) = spawn_http_client(retry_pending).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Pending);
    assert!(has_reason(&sum, DeliveryCiReasonCode::WorkflowRunPending));
    assert!(sum
        .observed_workflow_runs
        .iter()
        .any(|r| r.run_id == 9001 && !r.is_latest));
    assert!(sum
        .observed_workflow_runs
        .iter()
        .any(|r| r.run_id == 9002 && r.is_latest));
    task.abort();

    // Passing rerun (check 103 + workflow 9002) supersedes earlier failure and recorded CI row.
    let mut rerun_ok = HttpFixture {
        check_runs: vec![
            check_run_json(101, ACTIONS_APP, "build", "completed", Some("failure")),
            check_run_json(102, ACTIONS_APP, "lint", "completed", Some("success")),
            check_run_json(103, ACTIONS_APP, "build", "completed", Some("success")),
        ],
        workflow_runs: vec![
            run_json(
                9001,
                42,
                1,
                "CI",
                "completed",
                Some("failure"),
                ("2026-12-21T06:00:05Z", "2026-12-21T06:01:05Z"),
            ),
            run_json(
                9002,
                42,
                1,
                "CI",
                "completed",
                Some("success"),
                ("2026-12-21T06:05:05Z", "2026-12-21T06:06:05Z"),
            ),
        ],
        ..Default::default()
    };
    rerun_ok.jobs_by_attempt.insert(
        (9002, 1),
        vec![
            job_json(5003, 9002, 1, "build", "completed", Some("success")),
            job_json(5004, 9002, 1, "lint", "completed", Some("success")),
        ],
    );
    let (client, _st, task) = spawn_http_client(rerun_ok).await;
    let recorded_fail = test_row(HEAD_SHA, TestResultSource::Ci, TestStatus::Failed, "build");
    let sum = read_and_classify_candidate_ci(
        &client,
        &request(),
        &RepoCiPolicy::default(),
        &[recorded_fail],
    )
    .await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Passed);
    assert!(sum.legacy_ready);
    task.abort();
}

#[tokio::test]
async fn http_empty_evidence_no_remote_ci_and_skipped_jobs() {
    let mut empty = HttpFixture {
        required_checks: vec![],
        check_runs: vec![],
        workflow_runs: vec![],
        ..Default::default()
    };
    empty.jobs_by_attempt.clear();
    let (client, _st, task) = spawn_http_client(empty).await;

    let default_sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(default_sum.verdict, DeliveryCiVerdict::Pending);
    assert!(has_reason(
        &default_sum,
        DeliveryCiReasonCode::EmptyEvidence
    ));

    let no_remote = RepoCiPolicy {
        no_remote_ci: true,
        ..RepoCiPolicy::default()
    };
    let awaiting = read_and_classify_candidate_ci(&client, &request(), &no_remote, &[]).await;
    assert_eq!(awaiting.verdict, DeliveryCiVerdict::Pending);
    assert!(has_reason(&awaiting, DeliveryCiReasonCode::AwaitingHostRun));

    let passed_host = test_row(
        HEAD_SHA,
        TestResultSource::HostRun,
        TestStatus::Passed,
        "host",
    );
    let ok = read_and_classify_candidate_ci(&client, &request(), &no_remote, &[passed_host]).await;
    assert_eq!(ok.verdict, DeliveryCiVerdict::Passed);
    assert!(ok.host_run_passed);
    task.abort();

    // Remote check present while no_remote_ci is enabled fails closed.
    let conflict = HttpFixture {
        required_checks: vec![],
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(conflict).await;
    let passed_host = test_row(
        HEAD_SHA,
        TestResultSource::HostRun,
        TestStatus::Passed,
        "host",
    );
    let sum = read_and_classify_candidate_ci(&client, &request(), &no_remote, &[passed_host]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&sum, DeliveryCiReasonCode::NoRemoteCiConflict));
    task.abort();

    // Skipped job inside a passing workflow run stays Pending (ignored-path safety).
    let mut skipped_job = HttpFixture::default();
    skipped_job.jobs_by_attempt.insert(
        (9001, 1),
        vec![
            job_json(5001, 9001, 1, "build", "completed", Some("success")),
            job_json(5002, 9001, 1, "docs", "completed", Some("skipped")),
        ],
    );
    let (client, _st, task) = spawn_http_client(skipped_job).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Pending);
    assert!(has_reason(
        &sum,
        DeliveryCiReasonCode::WorkflowJobSkippedOrNeutral
    ));
    task.abort();
}

#[tokio::test]
async fn http_branch_movement_errors_and_incomplete_jobs_never_turn_green() {
    // Base branch moves while reading CI evidence.
    let base_moved = HttpFixture {
        base_sha_after: OTHER_BASE_SHA.to_owned(),
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(base_moved).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&sum, DeliveryCiReasonCode::TipMismatch));
    task.abort();

    // Lead branch stale before reading.
    let lead_stale = HttpFixture {
        lead_sha_before: OTHER_HEAD_SHA.to_owned(),
        lead_sha_after: OTHER_HEAD_SHA.to_owned(),
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(lead_stale).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(&sum, DeliveryCiReasonCode::TipMismatch));
    task.abort();

    // 403 on workflow runs redacts token and keeps checks visible while Incomplete.
    let denied = HttpFixture {
        workflow_status: StatusCode::FORBIDDEN,
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(denied).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(!sum.read_complete);
    assert!(sum.legacy_ready);
    assert!(!sum.gaps.is_empty());
    let serialized = serde_json::to_string(&sum).unwrap();
    assert!(!serialized.contains(BOT_TOKEN));
    task.abort();

    // Confirmed check failure stays Blocked even when workflow endpoint fails.
    let failed_and_gap = HttpFixture {
        check_runs: vec![check_run_json(
            101,
            ACTIONS_APP,
            "build",
            "completed",
            Some("failure"),
        )],
        workflow_status: StatusCode::FORBIDDEN,
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(failed_and_gap).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Blocked);
    assert!(!sum.read_complete);
    assert!(!sum.gaps.is_empty());
    assert!(has_reason(&sum, DeliveryCiReasonCode::CheckFailed));
    task.abort();

    // Truncated job total_count prevents green.
    let incomplete_jobs = HttpFixture {
        override_jobs_total: Some(((9001, 1), 3)),
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(incomplete_jobs).await;
    let sum =
        read_and_classify_candidate_ci(&client, &request(), &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(!sum.read_complete);
    task.abort();

    // no_remote_ci must not downgrade to green on unreadable GitHub protection.
    let unreadable_no_remote = HttpFixture {
        protection_status: StatusCode::FORBIDDEN,
        ..Default::default()
    };
    let (client, _st, task) = spawn_http_client(unreadable_no_remote).await;
    let no_remote = RepoCiPolicy {
        no_remote_ci: true,
        ..RepoCiPolicy::default()
    };
    let passed_host = test_row(
        HEAD_SHA,
        TestResultSource::HostRun,
        TestStatus::Passed,
        "host",
    );
    let sum = read_and_classify_candidate_ci(&client, &request(), &no_remote, &[passed_host]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(!sum.read_complete);
    task.abort();

    // Missing expected_base_sha fails before making any HTTP call.
    let (client, st, task) = spawn_http_client(HttpFixture::default()).await;
    let mut no_base = request();
    no_base.expected_base_sha = None;
    let sum =
        read_and_classify_candidate_ci(&client, &no_base, &RepoCiPolicy::default(), &[]).await;
    assert_eq!(sum.verdict, DeliveryCiVerdict::Incomplete);
    assert!(has_reason(
        &sum,
        DeliveryCiReasonCode::MissingExpectedBaseSha
    ));
    assert!(st.lock().unwrap().calls.is_empty());
    task.abort();
}
