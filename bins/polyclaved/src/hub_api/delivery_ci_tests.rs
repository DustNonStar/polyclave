//! Production-router tests for ticket-bound, read-only candidate CI status.
//! Uses only isolated scratch git repositories and a synthetic in-memory
//! `ScmClient`; never contacts external networks, services, or credentials.
use super::tests::test_hub;
use super::*;
use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use polyclave_core::mirror::MirrorManager;
use polyclave_hub::scm::{
    CandidateChecksEvidence, CandidateCiEvidence, CandidateCiRequest, CheckEvidence, CheckSource,
    CiEvidenceGap, CiEvidenceScope, CiGapKind, RequiredCheck, ScmClient, ScmError, VerifiedTips,
    WorkflowJobEvidence, WorkflowRunEvidence,
};
use polyclave_proto::{
    ClientKind, ProtectedMode, RepoScmSettingDto, ReviewMode, ScmPolicy, TestResultSource,
    TestStatus,
};
use polyclave_store::{
    stage3::DeviceAccess, CiMode, ControlMode, NewTestResult, OriginSnapshot, RepoCiPolicy,
};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use tower::ServiceExt;

const GITHUB_ACTIONS_APP_ID: u64 = 15368;

fn git_cmd(dir: &FsPath, args: &[&str]) -> String {
    let out = run_clean_git(dir, args).expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct CiBarrier {
    entered: Arc<Notify>,
    release: Arc<Notify>,
    armed: AtomicBool,
}

impl CiBarrier {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
            armed: AtomicBool::new(true),
        })
    }
}

type CiResponder =
    Box<dyn Fn(&CandidateCiRequest) -> Result<CandidateCiEvidence, ScmError> + Send + Sync>;

struct SyntheticCiScm {
    calls: AtomicUsize,
    requests: Mutex<Vec<CandidateCiRequest>>,
    responder: Mutex<CiResponder>,
    barrier: Mutex<Option<Arc<CiBarrier>>>,
    hang_forever: AtomicBool,
}

impl SyntheticCiScm {
    fn with_evidence(evidence: CandidateCiEvidence) -> Arc<Self> {
        Self::with_fn(move |_req| Ok(evidence.clone()))
    }

    fn with_fn<F>(f: F) -> Arc<Self>
    where
        F: Fn(&CandidateCiRequest) -> Result<CandidateCiEvidence, ScmError> + Send + Sync + 'static,
    {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            responder: Mutex::new(Box::new(f)),
            barrier: Mutex::new(None),
            hang_forever: AtomicBool::new(false),
        })
    }

    fn set_barrier(&self, barrier: Arc<CiBarrier>) {
        *self.barrier.lock().unwrap() = Some(barrier);
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn last_request(&self) -> Option<CandidateCiRequest> {
        self.requests.lock().unwrap().last().cloned()
    }
}

impl ScmClient for SyntheticCiScm {
    fn preflight_repo<'a>(
        &'a self,
        _repo_slug: &'a str,
        _base_branch: &'a str,
        _policy: ScmPolicy,
    ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn open_or_find_pr<'a>(
        &'a self,
        _req: OpenPrRequest,
    ) -> BoxFuture<'a, Result<PullRequestInfo, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn submit_review<'a>(
        &'a self,
        _req: SubmitReviewRequest,
    ) -> BoxFuture<'a, Result<SubmittedReview, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn enable_auto_merge<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn disable_auto_merge<'a>(
        &'a self,
        _pr_node_id: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn merge_pull_request<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFuture<'a, Result<polyclave_hub::scm::MergeReceipt, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn get_pr_state<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
    ) -> BoxFuture<'a, Result<PrState, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn list_pr_checks_and_comments<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
        _head_sha: &'a str,
    ) -> BoxFuture<'a, Result<PrChecksAndComments, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn candidate_ci_evidence<'a>(
        &'a self,
        req: &'a CandidateCiRequest,
    ) -> BoxFuture<'a, Result<CandidateCiEvidence, ScmError>> {
        let req_clone = req.clone();
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.requests.lock().unwrap().push(req_clone.clone());
            if self.hang_forever.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            let barrier = self.barrier.lock().unwrap().clone();
            if let Some(barrier) = barrier {
                if barrier.armed.swap(false, Ordering::SeqCst) {
                    let wait_release = barrier.release.notified();
                    barrier.entered.notify_waiters();
                    wait_release.await;
                }
            }
            let f = self.responder.lock().unwrap();
            f(&req_clone)
        })
    }
}

struct CiFixture {
    repo: PathBuf,
    mirror: PathBuf,
    base_sha: String,
    c1_sha: String,
    run_id: String,
    lead_branch: String,
}

fn setup_ci_fixture(
    root: &FsPath,
    hub: &Hub,
    ticket_id: &str,
    lead_branch: &str,
    slug: &str,
    origin_url: Option<&str>,
) -> CiFixture {
    let repo = root.join(format!("{ticket_id}-repo"));
    std::fs::create_dir_all(&repo).unwrap();
    git_cmd(&repo, &["init", "-b", "main"]);
    git_cmd(&repo, &["config", "core.autocrlf", "false"]);
    git_cmd(&repo, &["config", "core.eol", "lf"]);
    git_cmd(&repo, &["config", "user.name", "Owner"]);
    git_cmd(
        &repo,
        &["config", "user.email", "owner@users.noreply.github.com"],
    );
    std::fs::write(repo.join("README.md"), "base\n").unwrap();
    git_cmd(&repo, &["add", "README.md"]);
    git_cmd(&repo, &["commit", "-m", "base"]);
    let base_sha = git_cmd(&repo, &["rev-parse", "HEAD"]);

    let mirrors_dir = root.join(format!("{ticket_id}-mirrors"));
    std::fs::create_dir_all(&mirrors_dir).unwrap();
    let mirrors = MirrorManager::new(&mirrors_dir).unwrap();
    let run_id = match ticket_id {
        "t-ci" => "rb3000001",
        "t-pol" => "rb3000002",
        "t-deny" => "rb3000003",
        "t-gap" => "rb3000004",
        _ => "rb3000005",
    }
    .to_owned();
    let run_git = mirrors.admit(&repo, &run_id, "main").unwrap();
    let work = root.join(format!("{ticket_id}-work"));
    git_cmd(
        root,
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
    git_cmd(
        &work,
        &["config", "user.email", "worker@users.noreply.github.com"],
    );
    std::fs::create_dir_all(work.join("src")).unwrap();
    std::fs::write(work.join("src/lib.rs"), "pub fn ci_ok() -> bool { true }\n").unwrap();
    git_cmd(&work, &["add", "-A"]);
    git_cmd(
        &work,
        &[
            "commit",
            "-m",
            "candidate change",
            "--trailer",
            &format!("Run-Id: {run_id}"),
        ],
    );
    let c1_sha = git_cmd(&work, &["rev-parse", "HEAD"]);
    git_cmd(
        &work,
        &[
            "push",
            run_git.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run_id}/a1"),
        ],
    );
    git_cmd(&repo, &["branch", lead_branch, &base_sha]);
    git_cmd(
        &repo,
        &[
            "fetch",
            run_git.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run_id}/a1:refs/heads/{lead_branch}"),
        ],
    );

    let repo_canon = polyclave_os::canonical_real_path(&repo).unwrap();
    let repo_str = repo_canon.to_str().unwrap().to_owned();
    let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
    let base_db = base_sha.clone();
    let c1_db = c1_sha.clone();
    let lead_db = lead_branch.to_owned();
    let ticket_db = ticket_id.to_owned();
    let worker_db = format!("w-{ticket_id}");
    let req_db = format!("req-{ticket_id}");
    let run_db = run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT OR REPLACE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'api','m1','now')",
                params![repo_str],
            )?;
            db.execute(
                "INSERT OR REPLACE INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES(?1,'CiWorker','worker','codex',?2,'api','gpt-5','now')",
                params![worker_db, repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES(?1,'hub',?2,'Candidate CI','{\"goal\":\"ci\",\"allowed_paths\":[\"**\"]}','explicit_user',4,1,'active','now','now')",
                params![ticket_db, repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,?2,'hub',?3,?4,?5,'codex','gpt-5','ci task',?6,'main',?7,?8,?8,'done',NULL,'agent','now','now')",
                params![run_db, ticket_db, worker_db, req_db, repo_str, mirror_str, base_db, c1_db],
            )?;
            db.execute(
                "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(?1,1,?2,?3,'completed','now','now')",
                params![run_db, format!("agent/{run_db}/a1"), repo_str],
            )?;
            let attempt_id = db.last_insert_rowid();
            db.execute(
                "UPDATE runs SET accepted_attempt_id=?1 WHERE id=?2",
                params![attempt_id, run_db],
            )?;
            db.execute(
                "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(?1,?2,?3,'start','completed','authorized','host','boot',?4,'now','now')",
                params![worker_db, run_db, attempt_id, format!("tok-{run_db}")],
            )?;
            let turn_id = db.last_insert_rowid();
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,?2,?3,1,?4,'now')",
                params![
                    run_db,
                    attempt_id,
                    turn_id,
                    format!("{{\"sha\":\"{c1_db}\",\"tests\":null,\"branch\":\"{lead_db}\"}}")
                ],
            )?;
            Ok(())
        })
        .unwrap();
    if let Some(url) = origin_url {
        hub.store
            .record_run_origin_snapshot(
                &run_id,
                OriginSnapshot {
                    urls: vec![url.to_owned()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
    }
    hub.store
        .set_project_control_state(
            repo_canon.to_str().unwrap(),
            ControlMode::ExternalHub,
            Some(1),
            Some("external-lead"),
        )
        .unwrap();
    hub.store
        .set_repo_scm_setting(RepoScmSettingDto {
            repo_slug: slug.to_owned(),
            protected_mode: Some(ProtectedMode::DesignatedMerger),
            merger_login: Some("reviewer".into()),
            updated_at: String::new(),
            merge_mode: None,
            extra_sensitive_paths: Vec::new(),
        })
        .unwrap();

    CiFixture {
        repo: repo_canon,
        mirror: run_git.mirror,
        base_sha,
        c1_sha,
        run_id,
        lead_branch: lead_branch.to_owned(),
    }
}

fn production_router(hub: &Hub) -> Router {
    crate::routes::router(
        crate::routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store(
            "owner-secret-token".into(),
            4310,
            Some(hub.store.clone()),
        ),
    )
}

fn post_with_token(path: &str, token: &str, body: Value) -> Request<Body> {
    Request::post(path)
        .header("host", "127.0.0.1:4310")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn ci_payload(lead_branch: &str, head_sha: &str, base_sha: &str, epoch: i64) -> Value {
    json!({
        "lead_branch": lead_branch,
        "expected_sha": head_sha,
        "expected_base_sha": base_sha,
        "expected_epoch": epoch,
    })
}

async fn read_json(res: axum::response::Response) -> (StatusCode, String, Value) {
    let status = res.status();
    let raw = res.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let val = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("expected JSON response (status {status}): {e}: {text}"));
    (status, text, val)
}

fn passing_evidence(fix: &CiFixture, slug: &str) -> CandidateCiEvidence {
    CandidateCiEvidence {
        repo_slug: slug.to_owned(),
        tips: VerifiedTips {
            base_branch: "main".to_owned(),
            base_sha: fix.base_sha.clone(),
            lead_branch: fix.lead_branch.clone(),
            head_sha: fix.c1_sha.clone(),
            base_sha_matched_expected: Some(true),
        },
        checks: Some(CandidateChecksEvidence {
            required: vec![RequiredCheck {
                context: "Rust check (macOS)".to_owned(),
                app_id: Some(GITHUB_ACTIONS_APP_ID as i64),
            }],
            checks: vec![
                CheckEvidence {
                    source: CheckSource::Run {
                        app_id: Some(GITHUB_ACTIONS_APP_ID),
                    },
                    check_id: 101,
                    ledger_id: "101".to_owned(),
                    name: "Rust check (macOS)".to_owned(),
                    status: "completed".to_owned(),
                    conclusion: Some("success".to_owned()),
                    html_url: Some("https://github.com/org/repo/runs/101".to_owned()),
                },
                CheckEvidence {
                    source: CheckSource::CommitStatus,
                    check_id: 202,
                    ledger_id: "status-202".to_owned(),
                    name: "privacy-scan".to_owned(),
                    status: "completed".to_owned(),
                    conclusion: Some("success".to_owned()),
                    html_url: Some("https://github.com/org/repo/statuses/202".to_owned()),
                },
            ],
            checks_truncated: false,
            required_truncated: false,
        }),
        workflow_runs: vec![
            WorkflowRunEvidence {
                run_id: 500,
                workflow_id: Some(10),
                run_attempt: 1,
                name: "CI".to_owned(),
                event: "push".to_owned(),
                head_branch: fix.lead_branch.clone(),
                head_sha: fix.c1_sha.clone(),
                status: "completed".to_owned(),
                conclusion: Some("failure".to_owned()),
                created_at: Some("2026-12-21T01:00:00Z".to_owned()),
                run_started_at: Some("2026-12-21T01:00:05Z".to_owned()),
                updated_at: Some("2026-12-21T01:05:00Z".to_owned()),
                html_url: Some(
                    "https://github.com/org/repo/actions/runs/500/attempts/1".to_owned(),
                ),
                jobs_complete: true,
                jobs: vec![WorkflowJobEvidence {
                    job_id: 9001,
                    run_id: 500,
                    run_attempt: 1,
                    workflow_name: Some("CI".to_owned()),
                    name: "Rust check (macOS)".to_owned(),
                    status: "completed".to_owned(),
                    conclusion: Some("failure".to_owned()),
                    created_at: Some("2026-12-21T01:00:06Z".to_owned()),
                    started_at: Some("2026-12-21T01:00:10Z".to_owned()),
                    completed_at: Some("2026-12-21T01:04:59Z".to_owned()),
                    duration_seconds: Some(289),
                    runner_name: Some("macos-runner-1".to_owned()),
                    labels: vec!["macos-15".to_owned()],
                    html_url: Some(
                        "https://github.com/org/repo/actions/runs/500/job/9001".to_owned(),
                    ),
                }],
            },
            WorkflowRunEvidence {
                run_id: 500,
                workflow_id: Some(10),
                run_attempt: 2,
                name: "CI".to_owned(),
                event: "push".to_owned(),
                head_branch: fix.lead_branch.clone(),
                head_sha: fix.c1_sha.clone(),
                status: "completed".to_owned(),
                conclusion: Some("success".to_owned()),
                created_at: Some("2026-12-21T01:10:00Z".to_owned()),
                run_started_at: Some("2026-12-21T01:10:05Z".to_owned()),
                updated_at: Some("2026-12-21T01:15:00Z".to_owned()),
                html_url: Some(
                    "https://github.com/org/repo/actions/runs/500/attempts/2".to_owned(),
                ),
                jobs_complete: true,
                jobs: vec![WorkflowJobEvidence {
                    job_id: 9002,
                    run_id: 500,
                    run_attempt: 2,
                    workflow_name: Some("CI".to_owned()),
                    name: "Rust check (macOS)".to_owned(),
                    status: "completed".to_owned(),
                    conclusion: Some("success".to_owned()),
                    created_at: Some("2026-12-21T01:10:06Z".to_owned()),
                    started_at: Some("2026-12-21T01:10:10Z".to_owned()),
                    completed_at: Some("2026-12-21T01:14:55Z".to_owned()),
                    duration_seconds: Some(285),
                    runner_name: Some("macos-runner-2".to_owned()),
                    labels: vec!["macos-15".to_owned()],
                    html_url: Some(
                        "https://github.com/org/repo/actions/runs/500/job/9002".to_owned(),
                    ),
                }],
            },
        ],
        workflow_runs_complete: true,
        gaps: Vec::new(),
    }
}

fn db_snapshot_counts(store: &Store) -> (i64, i64, i64, i64, i64, i64) {
    store
        .read(|db| {
            let c = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
            Ok((
                c("SELECT COUNT(*) FROM tickets")?,
                c("SELECT COUNT(*) FROM runs")?,
                c("SELECT COUNT(*) FROM pr_gates")?,
                c("SELECT COUNT(*) FROM test_results")?,
                c("SELECT COUNT(*) FROM repo_scm_settings")?,
                c("SELECT COUNT(*) FROM change_log")?,
            ))
        })
        .unwrap()
}

fn set_ci_policy(hub: &Hub, slug: &str, policy: RepoCiPolicy) {
    hub.store
        .patch_repo_scm_with_ci(
            RepoScmSettingDto {
                repo_slug: slug.to_owned(),
                protected_mode: None,
                merger_login: None,
                updated_at: String::new(),
                merge_mode: None,
                extra_sensitive_paths: Vec::new(),
            },
            None,
            None,
            Some(policy),
        )
        .unwrap();
}

#[tokio::test]
async fn delivery_ci_returns_sanitized_passed_status_attempts_jobs_and_no_mutations() {
    let (dir, hub, _rx) = test_hub().await;
    let fix = setup_ci_fixture(
        dir.path(),
        &hub,
        "t-ci",
        "lead/ci-ok",
        "Org/Repo",
        Some("https://github.com/org/repo.git"),
    );
    let origin_secret = "fixture-live-origin-secret-900";
    git_cmd(
        &fix.repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{origin_secret}@example.invalid/evil/other.git"),
        ],
    );
    let scm = SyntheticCiScm::with_evidence(passing_evidence(&fix, "Org/Repo"));
    hub.set_scm(scm.clone());

    let (_, local_cli_token) = hub.store.issue_local_cli_device_token("lead").unwrap();
    let (_, owner_secret) = hub
        .store
        .create_device_invite(ClientKind::Cli, "owner-dev".into(), 60, DeviceAccess::Owner)
        .unwrap();
    let (_, owner_dev_token) = hub
        .store
        .exchange_pairing_ticket(&owner_secret, None)
        .unwrap();

    let repo_refs_before = git_cmd(&fix.repo, &["for-each-ref"]);
    let mirror_refs_before = git_cmd(&fix.mirror, &["for-each-ref"]);
    let counts_before = db_snapshot_counts(&hub.store);

    let app = production_router(&hub);
    let path = "/api/tickets/t-ci/delivery-ci";
    let payload = ci_payload(&fix.lead_branch, &fix.c1_sha, &fix.base_sha, 2);

    for token in [
        "owner-secret-token",
        local_cli_token.as_str(),
        owner_dev_token.as_str(),
    ] {
        let (status, text, body) = read_json(
            app.clone()
                .oneshot(post_with_token(path, token, payload.clone()))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body={text}");
        assert_eq!(body["verdict"], "passed");
        assert_eq!(body["ci_satisfied"], true);
        assert_eq!(body["read_complete"], true);
        assert_eq!(body["response_truncated"], false);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        assert_eq!(body["legacy_ready"], true);
        assert_eq!(body["repo_slug"], "Org/Repo");
        assert_eq!(body["source_branch"], fix.lead_branch);
        assert_eq!(body["source_sha"], fix.c1_sha);
        assert_eq!(body["target_branch"], "main");
        assert_eq!(body["target_sha"], fix.base_sha);
        assert_eq!(body["control_epoch"], 2);
        assert_eq!(body["observed_sources"]["required_check_count"], 1);
        assert_eq!(body["observed_sources"]["check_run_count"], 1);
        assert_eq!(body["observed_sources"]["commit_status_count"], 1);
        assert_eq!(body["observed_sources"]["workflow_run_count"], 2);
        assert_eq!(body["observed_sources"]["workflow_job_count"], 2);
        assert_eq!(body["observed_sources"]["recorded_result_count"], 0);
        assert_eq!(body["observed_workflow_runs"][0]["run_attempt"], 1);
        assert_eq!(body["observed_workflow_runs"][0]["is_latest"], false);
        assert_eq!(
            body["observed_workflow_runs"][0]["superseded_by_run_id"],
            500
        );
        assert_eq!(body["observed_workflow_runs"][1]["run_attempt"], 2);
        assert_eq!(body["observed_workflow_runs"][1]["is_latest"], true);
        assert_eq!(
            body["observed_workflow_runs"][1]["jobs"][0]["duration_seconds"],
            285
        );
        assert_eq!(
            body["observed_workflow_runs"][1]["jobs"][0]["runner_name"],
            "macos-runner-2"
        );
        assert_eq!(
            body["observed_workflow_runs"][1]["jobs"][0]["started_at"],
            "2026-12-21T01:10:10Z"
        );
        assert!(!text.contains("html_url"));
        assert!(!text.contains("https://"));
        assert!(!text.contains("http://"));
        assert!(!text.contains(origin_secret));
        assert!(!text.contains("owner-secret-token"));
        assert!(!text.contains(fix.repo.to_str().unwrap()));
    }

    let req = scm.last_request().expect("SCM called");
    assert_eq!(req.repo_slug, "Org/Repo");
    assert_eq!(req.lead_branch, fix.lead_branch);
    assert_eq!(req.base_branch, "main");
    assert_eq!(
        req.expected_base_sha.as_deref(),
        Some(fix.base_sha.as_str())
    );
    assert_eq!(req.head_sha, fix.c1_sha);
    assert_eq!(git_cmd(&fix.repo, &["for-each-ref"]), repo_refs_before);
    assert_eq!(git_cmd(&fix.mirror, &["for-each-ref"]), mirror_refs_before);
    assert_eq!(db_snapshot_counts(&hub.store), counts_before);
    hub.close().await;
}

#[tokio::test]
async fn delivery_ci_classifies_pending_optional_required_and_no_remote_ci() {
    let (dir, hub, _rx) = test_hub().await;
    let fix = setup_ci_fixture(
        dir.path(),
        &hub,
        "t-pol",
        "lead/ci-pol",
        "org/repo",
        Some("https://github.com/org/repo.git"),
    );
    let app = production_router(&hub);
    let path = "/api/tickets/t-pol/delivery-ci";
    let payload = ci_payload(&fix.lead_branch, &fix.c1_sha, &fix.base_sha, 2);

    // 1. Pending check -> verdict=pending, ci_satisfied=false.
    let mut pending_ev = passing_evidence(&fix, "org/repo");
    pending_ev.checks.as_mut().unwrap().checks[0].status = "in_progress".to_owned();
    pending_ev.checks.as_mut().unwrap().checks[0].conclusion = None;
    hub.set_scm(SyntheticCiScm::with_evidence(pending_ev));
    let (status, text, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={text}");
    assert_eq!(body["verdict"], "pending");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], true);
    assert_eq!(body["merge_approved"], false);

    // 2. Mode A optional failing check -> passed_with_warnings.
    set_ci_policy(
        &hub,
        "org/repo",
        RepoCiPolicy {
            mode: CiMode::Required,
            required: vec!["Rust check (macOS)".to_owned()],
            optional: vec!["docs-lint".to_owned()],
            no_remote_ci: false,
        },
    );
    let mut opt_ev = passing_evidence(&fix, "org/repo");
    opt_ev.checks.as_mut().unwrap().checks.push(CheckEvidence {
        source: CheckSource::Run {
            app_id: Some(GITHUB_ACTIONS_APP_ID),
        },
        check_id: 303,
        ledger_id: "303".to_owned(),
        name: "docs-lint".to_owned(),
        status: "completed".to_owned(),
        conclusion: Some("failure".to_owned()),
        html_url: None,
    });
    hub.set_scm(SyntheticCiScm::with_evidence(opt_ev.clone()));
    let (status, text, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={text}");
    assert_eq!(body["verdict"], "passed_with_warnings");
    assert_eq!(body["ci_satisfied"], true);
    assert_eq!(body["merge_approved"], false);
    assert_eq!(body["warnings"].as_array().unwrap().len(), 1);

    // 3. Same check required by GitHub -> blocked even though listed optional.
    let mut gh_req_ev = opt_ev.clone();
    gh_req_ev
        .checks
        .as_mut()
        .unwrap()
        .required
        .push(RequiredCheck {
            context: "docs-lint".to_owned(),
            app_id: Some(GITHUB_ACTIONS_APP_ID as i64),
        });
    hub.set_scm(SyntheticCiScm::with_evidence(gh_req_ev));
    let (_, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "blocked");
    assert_eq!(body["ci_satisfied"], false);

    // 4. Mode B (All) -> optional list does not exempt failure -> blocked.
    set_ci_policy(
        &hub,
        "org/repo",
        RepoCiPolicy {
            mode: CiMode::All,
            required: vec!["Rust check (macOS)".to_owned()],
            optional: vec!["docs-lint".to_owned()],
            no_remote_ci: false,
        },
    );
    hub.set_scm(SyntheticCiScm::with_evidence(opt_ev));
    let (_, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "blocked");
    assert_eq!(body["ci_satisfied"], false);

    // 5. no_remote_ci without passing verified host_run -> pending (awaiting_host_run).
    set_ci_policy(
        &hub,
        "org/repo",
        RepoCiPolicy {
            mode: CiMode::Required,
            required: Vec::new(),
            optional: Vec::new(),
            no_remote_ci: true,
        },
    );
    let empty_ev = CandidateCiEvidence {
        repo_slug: "org/repo".to_owned(),
        tips: VerifiedTips {
            base_branch: "main".to_owned(),
            base_sha: fix.base_sha.clone(),
            lead_branch: fix.lead_branch.clone(),
            head_sha: fix.c1_sha.clone(),
            base_sha_matched_expected: Some(true),
        },
        checks: Some(CandidateChecksEvidence {
            required: Vec::new(),
            checks: Vec::new(),
            checks_truncated: false,
            required_truncated: false,
        }),
        workflow_runs: Vec::new(),
        workflow_runs_complete: true,
        gaps: Vec::new(),
    };
    hub.set_scm(SyntheticCiScm::with_evidence(empty_ev.clone()));
    // Insert an old-SHA host_run and an unverified run's passing host_run on head SHA.
    let secret_summary = format!(
        "secret-summary-{} https://example.invalid/log",
        fix.repo.display()
    );
    let run_id_unv = "rb3000099".to_owned();
    let repo_str = fix.repo.to_str().unwrap().to_owned();
    let base_db = fix.base_sha.clone();
    let c1_db = fix.c1_sha.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w-unv','UnverifiedWorker','worker','codex',?1,'api','gpt-5','now')",
                params![repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,status,created_at,updated_at)
                 VALUES(?1,'t-pol','hub','w-unv','req-unv',?2,'codex','gpt-5','unv','/dev/null','main',?3,?4,'failed','now','now')",
                params![run_id_unv, repo_str, base_db, c1_db],
            )?;
            Ok(())
        })
        .unwrap();
    hub.store
        .record_test_result(NewTestResult {
            run_id: fix.run_id.clone(),
            sha: fix.base_sha.clone(),
            source: TestResultSource::HostRun,
            name: "host-gate".to_owned(),
            check_id: "h-old".to_owned(),
            status: TestStatus::Passed,
            summary: secret_summary.clone(),
        })
        .unwrap();
    hub.store
        .record_test_result(NewTestResult {
            run_id: "rb3000099".to_owned(),
            sha: fix.c1_sha.clone(),
            source: TestResultSource::HostRun,
            name: "host-gate".to_owned(),
            check_id: "h-unv".to_owned(),
            status: TestStatus::Passed,
            summary: secret_summary.clone(),
        })
        .unwrap();
    let (_, text, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "pending");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["host_run_passed"], false);
    assert_eq!(body["observed_sources"]["recorded_result_count"], 0);
    assert!(!text.contains(&secret_summary));

    // 6. Passing host_run on the verified run at exact head SHA -> passed, no summary leak.
    hub.store
        .record_test_result(NewTestResult {
            run_id: fix.run_id.clone(),
            sha: fix.c1_sha.clone(),
            source: TestResultSource::HostRun,
            name: "host-gate".to_owned(),
            check_id: "h-ok".to_owned(),
            status: TestStatus::Passed,
            summary: secret_summary.clone(),
        })
        .unwrap();
    let (_, text, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "passed");
    assert_eq!(body["ci_satisfied"], true);
    assert_eq!(body["host_run_passed"], true);
    assert_eq!(body["observed_sources"]["recorded_result_count"], 1);
    assert!(!text.contains("secret-summary"));
    assert!(!text.contains("https://"));

    // 7. Failing host_run on the unverified run at exact head SHA still blocks.
    hub.store
        .record_test_result(NewTestResult {
            run_id: "rb3000099".to_owned(),
            sha: fix.c1_sha.clone(),
            source: TestResultSource::HostRun,
            name: "host-fail".to_owned(),
            check_id: "h-fail".to_owned(),
            status: TestStatus::Failed,
            summary: secret_summary,
        })
        .unwrap();
    let (_, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "blocked");
    assert_eq!(body["ci_satisfied"], false);
    hub.close().await;
}

#[tokio::test]
async fn delivery_ci_denies_auth_bad_input_stale_binding_and_policy_before_any_scm_read() {
    let (dir, hub, _rx) = test_hub().await;
    let fix = setup_ci_fixture(
        dir.path(),
        &hub,
        "t-deny",
        "lead/ci-deny",
        "org/repo",
        Some("https://github.com/org/repo.git"),
    );
    let scm = SyntheticCiScm::with_evidence(passing_evidence(&fix, "org/repo"));
    hub.set_scm(scm.clone());

    let (_, pair_secret) = hub
        .store
        .create_pairing_ticket(ClientKind::Cli, "remote-cli", 60)
        .unwrap();
    let (_, remote_legacy_token) = hub
        .store
        .exchange_pairing_ticket(&pair_secret, Some("peer".into()))
        .unwrap();
    let (_, reader_secret) = hub
        .store
        .create_device_invite(
            ClientKind::Cli,
            "reader".into(),
            60,
            DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = hub
        .store
        .exchange_pairing_ticket(&reader_secret, Some("reader-peer".into()))
        .unwrap();

    let app = production_router(&hub);
    let path = "/api/tickets/t-deny/delivery-ci";
    let valid = ci_payload(&fix.lead_branch, &fix.c1_sha, &fix.base_sha, 2);

    // Unauthenticated & non-owner auth.
    let unauth = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("host", "127.0.0.1:4310")
                .header("content-type", "application/json")
                .body(Body::from(valid.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    for (login, token) in [
        ("peer", remote_legacy_token.as_str()),
        ("reader-peer", reader_token.as_str()),
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::post(path)
                    .header("host", "remote.example")
                    .header("Tailscale-User-Login", login)
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(valid.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    // Strict four-field JSON and input checks (no caller overrides).
    let bad_payloads = [
        json!({}),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "repo_slug": "evil/repo" }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "remote_url": "https://example.invalid/r.git" }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "base_branch": "develop" }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "policy": { "no_remote_ci": true } }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2, "recorded_results": [] }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 0 }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": -1 }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": "2" }),
        json!({ "lead_branch": "main", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": "refs/heads/lead/ci-deny", "expected_sha": fix.c1_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.c1_sha.to_ascii_uppercase(), "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
        json!({ "lead_branch": fix.lead_branch, "expected_sha": fix.base_sha, "expected_base_sha": fix.base_sha, "expected_epoch": 2 }),
    ];
    for bad in bad_payloads {
        let (status, _, body) = read_json(
            app.clone()
                .oneshot(post_with_token(path, "owner-secret-token", bad))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["ci_satisfied"], false);
        assert_eq!(body["merge_approved"], false);
    }

    // Missing ticket -> 404.
    let (status, _, _) = read_json(
        app.clone()
            .oneshot(post_with_token(
                "/api/tickets/t-missing/delivery-ci",
                "owner-secret-token",
                valid.clone(),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Stale epoch -> 409 control_epoch_changed.
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(
                path,
                "owner-secret-token",
                ci_payload(&fix.lead_branch, &fix.c1_sha, &fix.base_sha, 1),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "control_epoch_changed");

    // Local-only policy -> 409 local_only_policy.
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            ScmPolicy::LocalOnly,
        )
        .unwrap();
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", valid.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "local_only_policy");
    hub.store
        .set_review_policy(
            ReviewMode::DailyHeterogeneous,
            vec![],
            2,
            ScmPolicy::SingleAccount,
        )
        .unwrap();

    // Ambiguous origin -> 409 origin_ambiguous.
    let run_id = fix.run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json=?1 WHERE run_id=?2",
                params![
                    r#"["https://github.com/org/repo.git","https://github.com/org/other.git"]"#,
                    run_id
                ],
            )?;
            Ok(())
        })
        .unwrap();
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", valid.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "origin_ambiguous");
    let run_id = fix.run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "UPDATE run_publish_origins SET urls_json=?1 WHERE run_id=?2",
                params![r#"["https://github.com/org/repo.git"]"#, run_id],
            )?;
            Ok(())
        })
        .unwrap();

    // Unrelated project PR gate -> 409 destination_mismatch.
    let run_id = fix.run_id.clone();
    hub.store
        .write(move |db| {
            db.execute(
                "INSERT INTO pr_gates(id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,status,created_at,updated_at)
                 VALUES('g-other',?1,'t-deny','other/project','lead/x','1111111111111111111111111111111111111111','2222222222222222222222222222222222222222','pending','now','now')",
                [run_id],
            )?;
            Ok(())
        })
        .unwrap();
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", valid.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "destination_mismatch");
    hub.store
        .write(|db| {
            db.execute("DELETE FROM pr_gates WHERE id='g-other'", [])?;
            Ok(())
        })
        .unwrap();

    // Corrupt ci_policy -> 409 policy_invalid.
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE repo_scm_settings SET ci_policy=?1 WHERE lower(repo_slug)='org/repo'",
                [r#"{"no_remote_ci":true,"required":["build"]}"#],
            )?;
            Ok(())
        })
        .unwrap();
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", valid.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "policy_invalid");
    hub.store
        .write(|db| {
            db.execute(
                "UPDATE repo_scm_settings SET ci_policy=NULL WHERE lower(repo_slug)='org/repo'",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    // Unowned foreign commit on lead branch -> 409 foreign_commit.
    let work_foreign = dir.path().join("foreign-work");
    git_cmd(
        dir.path(),
        &[
            "clone",
            fix.repo.to_str().unwrap(),
            work_foreign.to_str().unwrap(),
        ],
    );
    git_cmd(&work_foreign, &["config", "user.name", "Other"]);
    git_cmd(
        &work_foreign,
        &["config", "user.email", "other@users.noreply.github.com"],
    );
    git_cmd(&work_foreign, &["checkout", &fix.lead_branch]);
    std::fs::write(work_foreign.join("foreign.txt"), "unowned\n").unwrap();
    git_cmd(&work_foreign, &["add", "foreign.txt"]);
    git_cmd(&work_foreign, &["commit", "-m", "foreign commit"]);
    let foreign_sha = git_cmd(&work_foreign, &["rev-parse", "HEAD"]);
    git_cmd(
        &fix.repo,
        &[
            "fetch",
            work_foreign.to_str().unwrap(),
            &format!("{foreign_sha}:refs/heads/{}", fix.lead_branch),
        ],
    );
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(
                path,
                "owner-secret-token",
                ci_payload(&fix.lead_branch, &foreign_sha, &fix.base_sha, 2),
            ))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["reason"], "foreign_commit");

    assert_eq!(scm.call_count(), 0, "denied requests must not call SCM");
    hub.close().await;
}

#[tokio::test]
async fn delivery_ci_handles_missing_scm_access_denied_truncation_redaction_and_timeout() {
    let (dir, hub, _rx) = test_hub().await;
    let fix = setup_ci_fixture(
        dir.path(),
        &hub,
        "t-gap",
        "lead/ci-gap",
        "org/repo",
        Some("https://github.com/org/repo.git"),
    );
    let app = production_router(&hub);
    let path = "/api/tickets/t-gap/delivery-ci";
    let payload = ci_payload(&fix.lead_branch, &fix.c1_sha, &fix.base_sha, 2);

    // 1. Missing host SCM client -> 503 scm_unavailable.
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["code"], "scm_unavailable");
    assert_eq!(body["verdict"], "incomplete");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);
    assert_eq!(body["publish_authorized"], false);
    assert_eq!(body["merge_approved"], false);

    // 2. SCM 403 access denied -> incomplete with redacted URL/token/path.
    let fake_tok = format!("{}_{}", "ghp", "SyntheticToken1234567890");
    let fake_tok_for_msg = fake_tok.clone();
    let repo_leak = fix.repo.to_str().unwrap().to_owned();
    hub.set_scm(SyntheticCiScm::with_fn(move |_| {
        Err(ScmError::Http {
            op: "candidate_ci",
            status: 403,
            message: format!(
                "denied at https://api.github.com/secret with {fake_tok_for_msg} in {repo_leak}"
            ),
        })
    }));
    let (status, text, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "body={text}");
    assert_eq!(body["verdict"], "incomplete");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);
    assert_eq!(body["merge_approved"], false);
    assert_eq!(body["gaps"][0]["kind"]["access_denied"]["status"], 403);
    assert!(!text.contains("https://"));
    assert!(!text.contains(&fake_tok));
    assert!(!text.contains(fix.repo.to_str().unwrap()));

    // 3. Upstream truncation gap -> incomplete, no false success.
    let mut trunc_ev = passing_evidence(&fix, "org/repo");
    trunc_ev.checks.as_mut().unwrap().checks_truncated = true;
    trunc_ev.gaps.push(CiEvidenceGap {
        scope: CiEvidenceScope::CheckRuns,
        kind: CiGapKind::Truncated,
        message: "check runs truncated".to_owned(),
    });
    hub.set_scm(SyntheticCiScm::with_evidence(trunc_ev));
    let (_, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "incomplete");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);

    // 4. Response-level bound overflow (501 checks, unmarked) -> response_truncated + incomplete.
    let mut over_ev = passing_evidence(&fix, "org/repo");
    over_ev.checks.as_mut().unwrap().checks = (1..=501u64)
        .map(|i| CheckEvidence {
            source: CheckSource::Run {
                app_id: Some(GITHUB_ACTIONS_APP_ID),
            },
            check_id: i,
            ledger_id: i.to_string(),
            name: if i == 1 {
                "Rust check (macOS)".to_owned()
            } else {
                format!("chk-{i}")
            },
            status: "completed".to_owned(),
            conclusion: Some("success".to_owned()),
            html_url: None,
        })
        .collect();
    hub.set_scm(SyntheticCiScm::with_evidence(over_ev.clone()));
    let (_, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "incomplete");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);
    assert_eq!(body["response_truncated"], true);
    assert_eq!(body["observed_checks"].as_array().unwrap().len(), 500);

    // 5. Response-level bound overflow WITH a failing check preserves blocked verdict.
    over_ev.checks.as_mut().unwrap().checks[500].conclusion = Some("failure".to_owned());
    hub.set_scm(SyntheticCiScm::with_evidence(over_ev));
    let (_, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "blocked");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);
    assert_eq!(body["response_truncated"], true);

    // 6. Mismatched verified_tips from SCM -> incomplete with tip_mismatch, no false success.
    let mut mismatch_ev = passing_evidence(&fix, "org/repo");
    mismatch_ev.tips.base_sha = fix.c1_sha.clone();
    mismatch_ev.workflow_runs[1].jobs[0].runner_name =
        Some(format!("runner-{}", fix.repo.display()));
    hub.set_scm(SyntheticCiScm::with_evidence(mismatch_ev));
    let (_, text, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload.clone()))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["verdict"], "incomplete");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);
    assert!(!text.contains(fix.repo.to_str().unwrap()));

    // 7. Timeout bound -> 504 timed_out, incomplete.
    let hanging = SyntheticCiScm::with_evidence(passing_evidence(&fix, "org/repo"));
    hanging.hang_forever.store(true, Ordering::SeqCst);
    hub.set_scm(hanging);
    hub.set_delivery_ci_timeout(Some(Duration::from_millis(50)));
    let (status, _, body) = read_json(
        app.clone()
            .oneshot(post_with_token(path, "owner-secret-token", payload))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(body["code"], "timed_out");
    assert_eq!(body["verdict"], "incomplete");
    assert_eq!(body["ci_satisfied"], false);
    assert_eq!(body["read_complete"], false);
    assert_eq!(body["merge_approved"], false);
    hub.close().await;
}

#[tokio::test]
async fn delivery_ci_revalidates_policy_results_tips_revocation_and_scm_after_await_without_store_lock(
) {
    for case in [
        "policy_changed",
        "recorded_results_changed",
        "head_moved",
        "base_moved",
        "paused",
        "epoch_bumped",
        "revoked_authority",
        "scm_changed",
    ] {
        let (dir, hub, _rx) = test_hub().await;
        let fix = setup_ci_fixture(
            dir.path(),
            &hub,
            "t-reval",
            "lead/ci-reval",
            "org/repo",
            Some("https://github.com/org/repo.git"),
        );
        let scm = SyntheticCiScm::with_evidence(passing_evidence(&fix, "org/repo"));
        let barrier = CiBarrier::new();
        scm.set_barrier(barrier.clone());
        hub.set_scm(scm.clone());

        let (_, dev_secret) = hub
            .store
            .create_device_invite(
                ClientKind::Cli,
                "revokable-owner".into(),
                60,
                DeviceAccess::Owner,
            )
            .unwrap();
        let (dev_dto, dev_token) = hub
            .store
            .exchange_pairing_ticket(&dev_secret, None)
            .unwrap();
        let app = production_router(&hub);
        let req = post_with_token(
            "/api/tickets/t-reval/delivery-ci",
            &dev_token,
            ci_payload(&fix.lead_branch, &fix.c1_sha, &fix.base_sha, 2),
        );

        let wait_entered = barrier.entered.notified();
        let task = tokio::spawn(async move { app.oneshot(req).await.unwrap() });
        wait_entered.await;

        // Mutate state while SCM await is parked: also proves no store lock is held.
        match case {
            "policy_changed" => {
                set_ci_policy(
                    &hub,
                    "org/repo",
                    RepoCiPolicy {
                        mode: CiMode::All,
                        required: Vec::new(),
                        optional: Vec::new(),
                        no_remote_ci: false,
                    },
                );
            }
            "recorded_results_changed" => {
                hub.store
                    .record_test_result(NewTestResult {
                        run_id: fix.run_id.clone(),
                        sha: fix.c1_sha.clone(),
                        source: TestResultSource::HostRun,
                        name: "late-check".to_owned(),
                        check_id: "late-1".to_owned(),
                        status: TestStatus::Failed,
                        summary: "failed during await".to_owned(),
                    })
                    .unwrap();
            }
            "head_moved" => {
                git_cmd(
                    &fix.repo,
                    &[
                        "update-ref",
                        &format!("refs/heads/{}", fix.lead_branch),
                        &fix.base_sha,
                    ],
                );
            }
            "base_moved" => {
                let main_work = dir.path().join("main-move-work");
                git_cmd(
                    dir.path(),
                    &[
                        "clone",
                        fix.repo.to_str().unwrap(),
                        main_work.to_str().unwrap(),
                    ],
                );
                git_cmd(&main_work, &["config", "user.name", "Owner"]);
                git_cmd(
                    &main_work,
                    &["config", "user.email", "owner@users.noreply.github.com"],
                );
                std::fs::write(main_work.join("main-move.txt"), "moved\n").unwrap();
                git_cmd(&main_work, &["add", "main-move.txt"]);
                git_cmd(&main_work, &["commit", "-m", "move main"]);
                let new_main = git_cmd(&main_work, &["rev-parse", "HEAD"]);
                git_cmd(
                    &fix.repo,
                    &["fetch", main_work.to_str().unwrap(), &new_main],
                );
                git_cmd(&fix.repo, &["update-ref", "refs/heads/main", &new_main]);
            }
            "paused" => {
                hub.store
                    .set_pause(true, Some("test pause".into()))
                    .unwrap();
            }
            "epoch_bumped" => {
                hub.store
                    .set_project_control_state(
                        fix.repo.to_str().unwrap(),
                        ControlMode::ExternalHub,
                        Some(2),
                        Some("other-lead"),
                    )
                    .unwrap();
            }
            "revoked_authority" => {
                hub.store.revoke_paired_device(&dev_dto.id).unwrap();
            }
            "scm_changed" => {
                hub.set_scm(SyntheticCiScm::with_evidence(passing_evidence(
                    &fix, "org/repo",
                )));
            }
            _ => unreachable!(),
        }
        barrier.release.notify_waiters();

        let (status, text, body) = read_json(task.await.unwrap()).await;
        match case {
            "revoked_authority" => {
                assert_eq!(status, StatusCode::FORBIDDEN, "case={case} body={text}");
                assert_eq!(body["reason"], "revoked_authority");
            }
            "head_moved" => {
                assert_eq!(status, StatusCode::CONFLICT, "case={case} body={text}");
                assert_eq!(body["reason"], "head_sha_mismatch");
            }
            "base_moved" => {
                assert_eq!(status, StatusCode::CONFLICT, "case={case} body={text}");
                assert_eq!(body["reason"], "range_unverified");
            }
            "paused" => {
                assert_eq!(status, StatusCode::CONFLICT, "case={case} body={text}");
                assert_eq!(body["reason"], "daemon_paused");
            }
            "epoch_bumped" => {
                assert_eq!(status, StatusCode::CONFLICT, "case={case} body={text}");
                assert_eq!(body["reason"], "control_epoch_changed");
            }
            expected_reason => {
                assert_eq!(status, StatusCode::CONFLICT, "case={case} body={text}");
                assert_eq!(body["reason"], expected_reason);
            }
        }
        assert_eq!(body["ci_satisfied"], false);
        assert_eq!(body["merge_approved"], false);
        hub.close().await;
    }
}
