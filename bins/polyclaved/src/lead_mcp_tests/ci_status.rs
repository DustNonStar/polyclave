//! Tests for read-only `get_ci_status` MCP tool and Task 1 token-redaction regression.
//! All tests use isolated scratch git repositories and synthetic in-memory SCM doubles;
//! no live network, vendor CLIs, credentials, or external services are contacted.
use super::*;
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use polyclave_hub::scm::{
    CandidateChecksEvidence, CandidateCiEvidence, CandidateCiRequest, CheckEvidence, CheckSource,
    CiEvidenceGap, CiEvidenceScope, CiGapKind, OpenPrRequest, PrChecksAndComments, PrState,
    PreflightReport, PullRequestInfo, RequiredCheck, ScmClient, ScmError, SubmitReviewRequest,
    SubmittedReview, VerifiedTips, WorkflowJobEvidence, WorkflowRunEvidence,
};
use polyclave_proto::{ClientKind, ProtectedMode, RepoScmSettingDto};
use polyclave_store::{stage3::DeviceAccess, OriginSnapshot};
use std::future::Future;
use std::pin::Pin;
use tower::ServiceExt;

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type CiResponder =
    Box<dyn Fn(&CandidateCiRequest) -> Result<CandidateCiEvidence, ScmError> + Send + Sync>;

const GITHUB_ACTIONS_APP_ID: u64 = 15368;

struct StubCiScm {
    calls: AtomicUsize,
    requests: Mutex<Vec<CandidateCiRequest>>,
    responder: Mutex<CiResponder>,
}

impl StubCiScm {
    fn with_evidence(evidence: CandidateCiEvidence) -> Arc<Self> {
        Self::with_fn(move |_| Ok(evidence.clone()))
    }

    fn with_fn<F>(f: F) -> Arc<Self>
    where
        F: Fn(&CandidateCiRequest) -> Result<CandidateCiEvidence, ScmError> + Send + Sync + 'static,
    {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            requests: Mutex::new(Vec::new()),
            responder: Mutex::new(Box::new(f)),
        })
    }

    fn set_responder<F>(&self, f: F)
    where
        F: Fn(&CandidateCiRequest) -> Result<CandidateCiEvidence, ScmError> + Send + Sync + 'static,
    {
        *self.responder.lock().unwrap() = Box::new(f);
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn last_request(&self) -> Option<CandidateCiRequest> {
        self.requests.lock().unwrap().last().cloned()
    }
}

impl ScmClient for StubCiScm {
    fn preflight_repo<'a>(
        &'a self,
        _repo_slug: &'a str,
        _base_branch: &'a str,
        _policy: polyclave_proto::ScmPolicy,
    ) -> BoxFut<'a, Result<PreflightReport, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn open_or_find_pr<'a>(
        &'a self,
        _req: OpenPrRequest,
    ) -> BoxFut<'a, Result<PullRequestInfo, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn submit_review<'a>(
        &'a self,
        _req: SubmitReviewRequest,
    ) -> BoxFut<'a, Result<SubmittedReview, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn enable_auto_merge<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFut<'a, Result<(), ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn disable_auto_merge<'a>(&'a self, _pr_node_id: &'a str) -> BoxFut<'a, Result<(), ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn merge_pull_request<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFut<'a, Result<polyclave_hub::scm::MergeReceipt, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn get_pr_state<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
    ) -> BoxFut<'a, Result<PrState, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn list_pr_checks_and_comments<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
        _head_sha: &'a str,
    ) -> BoxFut<'a, Result<PrChecksAndComments, ScmError>> {
        Box::pin(async { Err(ScmError::EmptyToken("bot")) })
    }
    fn candidate_ci_evidence<'a>(
        &'a self,
        req: &'a CandidateCiRequest,
    ) -> BoxFut<'a, Result<CandidateCiEvidence, ScmError>> {
        let req_clone = req.clone();
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.requests.lock().unwrap().push(req_clone.clone());
            let f = self.responder.lock().unwrap();
            f(&req_clone)
        })
    }
}

fn passing_ci_evidence(
    slug: &str,
    lead_branch: &str,
    base_sha: &str,
    head_sha: &str,
) -> CandidateCiEvidence {
    CandidateCiEvidence {
        repo_slug: slug.to_owned(),
        tips: VerifiedTips {
            base_branch: "main".to_owned(),
            base_sha: base_sha.to_owned(),
            lead_branch: lead_branch.to_owned(),
            head_sha: head_sha.to_owned(),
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
                head_branch: lead_branch.to_owned(),
                head_sha: head_sha.to_owned(),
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
                head_branch: lead_branch.to_owned(),
                head_sha: head_sha.to_owned(),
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

fn ci_db_snapshot(store: &Store) -> (i64, Vec<(String, String)>) {
    store
        .read(|db| {
            let results: i64 =
                db.query_row("SELECT COUNT(*) FROM test_results", [], |r| r.get(0))?;
            let mut stmt = db.prepare("SELECT id, status FROM tickets ORDER BY id")?;
            let tickets = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((results, tickets))
        })
        .unwrap()
}

struct SentinelFixture {
    key_ghp: String,
    pat: String,
    gho: String,
    ghs: String,
    ghu: String,
    colon_ghp: String,
    semi_ghp: String,
    bearer_nospace: &'static str,
    bearer_eq: &'static str,
    bearer_colon: &'static str,
    bearer_space: &'static str,
    bearer_json_hdr: &'static str,
    bearer_json_key: &'static str,
    bearer_kv: &'static str,
    bearer_hdr_eq: &'static str,
    raw_tails: Vec<&'static str>,
}

impl SentinelFixture {
    fn new() -> Self {
        let key_ghp_tail = "SynthKeyGhpTail111111";
        let pat_tail = "SynthPatTail222222";
        let gho_tail = "SynthGhoTail333333";
        let ghs_tail = "SynthGhsTail444444";
        let ghu_tail = "SynthGhuTail555555";
        let colon_ghp_tail = "SynthColonGhpTail666666";
        let semi_ghp_tail = "SynthSemiGhpTail777777";
        let bearer_nospace = "SynthBearerNoSpace888888";
        let bearer_eq = "SynthBearerEq999999";
        let bearer_colon = "SynthBearerColon121212";
        let bearer_space = "SynthBearerSpace343434";
        let bearer_json_hdr = "SynthBearerJsonHdr565656";
        let bearer_json_key = "SynthBearerJsonKey787878";
        let bearer_kv = "SynthBearerKv909090";
        let bearer_hdr_eq = "SynthBearerHdrEq131313";
        Self {
            key_ghp: format!("{}_{key_ghp_tail}", "ghp"),
            pat: format!("{}_{pat_tail}", concat!("github", "_", "pat")),
            gho: format!("{}_{gho_tail}", "gho"),
            ghs: format!("{}_{ghs_tail}", "ghs"),
            ghu: format!("{}_{ghu_tail}", "ghu"),
            colon_ghp: format!("{}_{colon_ghp_tail}", "ghp"),
            semi_ghp: format!("{}_{semi_ghp_tail}", "ghp"),
            bearer_nospace,
            bearer_eq,
            bearer_colon,
            bearer_space,
            bearer_json_hdr,
            bearer_json_key,
            bearer_kv,
            bearer_hdr_eq,
            raw_tails: vec![
                key_ghp_tail,
                pat_tail,
                gho_tail,
                ghs_tail,
                ghu_tail,
                colon_ghp_tail,
                semi_ghp_tail,
                bearer_nospace,
                bearer_eq,
                bearer_colon,
                bearer_space,
                bearer_json_hdr,
                bearer_json_key,
                bearer_kv,
                bearer_hdr_eq,
            ],
        }
    }

    fn dirty_evidence(
        &self,
        slug: &str,
        lead_branch: &str,
        base_sha: &str,
        head_sha: &str,
        repo_str: &str,
    ) -> CandidateCiEvidence {
        let mut ev = passing_ci_evidence(slug, lead_branch, base_sha, head_sha);
        ev.checks.as_mut().unwrap().checks.push(CheckEvidence {
            source: CheckSource::CommitStatus,
            check_id: 303,
            ledger_id: format!("key={}&ok=1", self.key_ghp),
            name: "non-bearer-check".to_owned(),
            status: "completed".to_owned(),
            conclusion: Some("success".to_owned()),
            html_url: Some("https://api.example.invalid/status/303".to_owned()),
        });
        ev.workflow_runs[1].jobs[0].runner_name =
            Some(format!("token={} ({}) in {repo_str}", self.pat, self.gho));
        ev.workflow_runs[1].jobs[0].labels = vec![
            "macos-15".to_owned(),
            format!("prefix/{}", self.ghs),
            format!("user:{}@host", self.colon_ghp),
            format!("foo;{},{}", self.semi_ghp, self.ghu),
            format!("Authorization:Bearer {}", self.bearer_nospace),
            format!("authorization:bearer={}", self.bearer_eq),
            format!("Authorization:Bearer:{}", self.bearer_colon),
        ];
        ev.gaps.push(CiEvidenceGap {
            scope: CiEvidenceScope::CandidateCi,
            kind: CiGapKind::Transport,
            message: format!(
                "Authorization: Bearer {} \"Authorization\":\"Bearer {}\" {{\"bearer\": \"{}\"}} bearer={} header=Authorization:Bearer {} http://example.invalid/x",
                self.bearer_space,
                self.bearer_json_hdr,
                self.bearer_json_key,
                self.bearer_kv,
                self.bearer_hdr_eq,
            ),
        });
        ev
    }

    fn dirty_http_error(&self, _repo_str: &str) -> String {
        format!(
            "denied key={} ({}) Authorization:Bearer {} Authorization:Bearer={}",
            self.key_ghp, self.gho, self.bearer_nospace, self.bearer_eq,
        )
    }

    fn dirty_http_error_url_and_path(&self, repo_str: &str) -> String {
        format!("denied at https://api.example.invalid/e in {repo_str}")
    }

    fn assert_no_leaks(&self, serialized: &str, repo_str: &str, state_str: &str) {
        let mut leaked = Vec::new();
        for needle in self
            .raw_tails
            .iter()
            .copied()
            .chain([repo_str, state_str, "https://", "http://"])
        {
            if serialized.contains(needle) {
                leaked.push(needle);
            }
        }
        assert!(
            leaked.is_empty(),
            "serialized CI response leaked sentinel(s) {leaked:?}: {serialized}"
        );
    }
}

#[tokio::test]
async fn delivery_ci_redacts_embedded_prefixes_and_bearer_combinations() {
    let dir = tempfile::tempdir().unwrap();
    let lead_branch = "lead/ci-redact";
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let (repo, _mirror, base_sha, _c1_sha, c2_sha) = setup_delivery_ticket_fixture(
        dir.path(),
        &store,
        lead_branch,
        "fixture@users.noreply.github.com",
        "worker@users.noreply.github.com",
        None,
    );
    for run_id in ["rd0000001", "rd0000002"] {
        store
            .record_run_origin_snapshot(
                run_id,
                OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
    }
    store
        .set_repo_scm_setting(RepoScmSettingDto {
            repo_slug: "org/repo".to_owned(),
            protected_mode: Some(ProtectedMode::DesignatedMerger),
            merger_login: Some("reviewer".into()),
            updated_at: String::new(),
            merge_mode: None,
            extra_sensitive_paths: Vec::new(),
        })
        .unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    let state_str = dir.path().to_str().unwrap().to_owned();
    store
        .set_project_control_state(
            &repo_str,
            polyclave_store::ControlMode::ExternalHub,
            Some(1),
            Some("ext-ci-redact"),
        )
        .unwrap();

    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "ci-redact-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: format!("http://{}:1/mcp", Ipv4Addr::LOCALHOST),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = tokio::sync::broadcast::channel(16);
    let hub = Hub::new(
        store.clone(),
        runs.clone(),
        runner.clone(),
        "ci-redact-host".into(),
        dir.path().to_path_buf(),
        stream.clone(),
    )
    .await
    .unwrap();
    let owner_token = "ci-redact-owner-token-3333";
    let sentinels = SentinelFixture::new();
    let dirty_ev = sentinels.dirty_evidence("org/repo", lead_branch, &base_sha, &c2_sha, &repo_str);
    let err_msg = sentinels.dirty_http_error(&repo_str);
    let err_url_path_msg = sentinels.dirty_http_error_url_and_path(&repo_str);
    let scm = StubCiScm::with_evidence(dirty_ev);
    hub.set_scm(scm.clone());

    let app = crate::routes::router(
        crate::routes::App {
            store,
            runs,
            runner,
            stream,
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store(owner_token.to_owned(), 4310, Some(hub.store.clone())),
    );
    let payload = json!({
        "lead_branch": lead_branch,
        "expected_sha": c2_sha,
        "expected_base_sha": base_sha,
        "expected_epoch": 2
    });
    let make_req = || {
        Request::post("/api/tickets/t-dp/delivery-ci")
            .header("host", "127.0.0.1:4310")
            .header("authorization", format!("Bearer {owner_token}"))
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    };

    let res = app.clone().oneshot(make_req()).await.unwrap();
    assert_eq!(res.status(), axum::http::StatusCode::OK);
    let raw = res.into_body().collect().await.unwrap().to_bytes();
    let san_text = String::from_utf8_lossy(&raw).into_owned();
    assert!(!san_text.contains(owner_token));
    sentinels.assert_no_leaks(&san_text, &repo_str, &state_str);
    let san_body: Value = serde_json::from_str(&san_text).unwrap();
    assert_eq!(san_body["verdict"], "incomplete");
    assert_eq!(san_body["ci_satisfied"], false);
    assert_eq!(san_body["read_complete"], false);
    assert_eq!(san_body["merge_approved"], false);
    assert!(san_text.contains("Rust check (macOS)"), "{san_text}");
    assert!(san_text.contains("non-bearer-check"), "{san_text}");
    assert!(san_text.contains("macos-15"), "{san_text}");
    assert!(san_text.contains("[redacted-token]"), "{san_text}");
    assert!(san_text.contains("[redacted-path]"), "{san_text}");
    assert!(san_text.contains("[redacted-url]"), "{san_text}");

    scm.set_responder(move |_| {
        Err(ScmError::Http {
            op: "candidate_ci",
            status: 403,
            message: err_msg.clone(),
        })
    });
    let err_res = app.clone().oneshot(make_req()).await.unwrap();
    assert_eq!(err_res.status(), axum::http::StatusCode::OK);
    let err_raw = err_res.into_body().collect().await.unwrap().to_bytes();
    let err_text = String::from_utf8_lossy(&err_raw).into_owned();
    assert!(!err_text.contains(owner_token));
    sentinels.assert_no_leaks(&err_text, &repo_str, &state_str);
    let err_body: Value = serde_json::from_str(&err_text).unwrap();
    assert_eq!(err_body["verdict"], "incomplete");
    assert_eq!(err_body["ci_satisfied"], false);
    assert_eq!(err_body["read_complete"], false);
    assert_eq!(err_body["gaps"][0]["kind"]["access_denied"]["status"], 403);
    assert!(err_text.contains("[redacted-token]"), "{err_text}");

    scm.set_responder(move |_| {
        Err(ScmError::Http {
            op: "candidate_ci",
            status: 403,
            message: err_url_path_msg.clone(),
        })
    });
    let err_path_res = app.oneshot(make_req()).await.unwrap();
    assert_eq!(err_path_res.status(), axum::http::StatusCode::OK);
    let err_path_raw = err_path_res.into_body().collect().await.unwrap().to_bytes();
    let err_path_text = String::from_utf8_lossy(&err_path_raw).into_owned();
    assert!(!err_path_text.contains(owner_token));
    sentinels.assert_no_leaks(&err_path_text, &repo_str, &state_str);
    let err_path_body: Value = serde_json::from_str(&err_path_text).unwrap();
    assert_eq!(err_path_body["verdict"], "incomplete");
    assert_eq!(err_path_body["ci_satisfied"], false);
    assert_eq!(err_path_body["read_complete"], false);
    assert_eq!(
        err_path_body["gaps"][0]["kind"]["access_denied"]["status"],
        403
    );
    assert!(err_path_text.contains("[redacted-url]"), "{err_path_text}");
    assert!(err_path_text.contains("[redacted-path]"), "{err_path_text}");
    assert_eq!(scm.call_count(), 3);

    hub.close().await;
}

#[test]
fn get_ci_status_schema_is_strict_read_only_and_open_world() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: tmp.path().to_path_buf(),
    };
    let replies = run_rpc(
        &cfg,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
    );
    let arr = replies[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(
        arr.iter().filter(|t| t["name"] == "get_ci_status").count(),
        1,
        "get_ci_status must appear exactly once in tools/list"
    );
    let tool = arr.iter().find(|t| t["name"] == "get_ci_status").unwrap();
    assert_eq!(
        tool["annotations"],
        json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": true
        })
    );
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        tool["inputSchema"]["required"],
        json!([
            "ticket_id",
            "lead_branch",
            "expected_sha",
            "expected_base_sha",
            "expected_epoch"
        ])
    );
    let props = tool["inputSchema"]["properties"].as_object().unwrap();
    assert_eq!(props.len(), 5);
    for key in [
        "ticket_id",
        "lead_branch",
        "expected_sha",
        "expected_base_sha",
    ] {
        assert_eq!(props[key]["type"], "string", "expected string for {key}");
    }
    assert_eq!(props["expected_epoch"]["type"], "integer");
    assert_eq!(props["expected_epoch"]["minimum"], 1);
    for forbidden in [
        "repo_cwd",
        "remote_url",
        "url",
        "credentials",
        "token",
        "refspec",
        "base_branch",
        "evidence",
        "ci_evidence",
        "checks",
        "workflow_runs",
        "policy",
        "ci_policy",
        "recorded_results",
        "rerun",
        "poll",
        "download_logs",
        "logs",
        "authorization",
        "approved",
        "merge",
        "publish",
        "force",
        "flags",
        "args",
        "command",
    ] {
        assert!(
            !props.contains_key(forbidden),
            "{forbidden} must not be exposed in get_ci_status schema"
        );
    }
    let desc = tool["description"].as_str().unwrap().to_ascii_lowercase();
    for term in ["read-only", "rerun", "merge", "incomplete"] {
        assert!(desc.contains(term), "description missing {term}: {desc}");
    }
}

#[test]
fn get_ci_status_rejects_invalid_args_before_http() {
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: PathBuf::new(),
    };
    let head_sha = "0123456789abcdef0123456789abcdef01234567";
    let base_sha = "fedcba9876543210fedcba9876543210fedcba98";
    let upper_sha = "0123456789ABCDEF0123456789ABCDEF01234567";
    let non_hex_sha = "0123456789abcdef0123456789abcdef0123456z";
    let sha_39 = &head_sha[..39];
    let sha_41 = format!("{head_sha}a");
    let overlong_branch = format!("lead/{}", "a".repeat(200));

    let valid = |key: &str, value: Value| {
        let mut obj = json!({
            "ticket_id": "t-1",
            "lead_branch": "lead/job",
            "expected_sha": head_sha,
            "expected_base_sha": base_sha,
            "expected_epoch": 2
        });
        obj[key] = value;
        obj
    };
    let mut cases: Vec<Value> = vec![
        json!(null),
        json!({}),
        json!({"lead_branch": "lead/job", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": head_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": head_sha, "expected_base_sha": base_sha}),
        valid("expected_sha", json!(base_sha)),
    ];
    for bad in [
        json!(""),
        json!("   "),
        json!("../bad"),
        json!("t/1"),
        json!("t\\1"),
        json!("t?x=1"),
        json!("t#frag"),
        json!("t%2f1"),
        json!(" t-1 "),
        json!("t\0id"),
        json!(123),
        json!(null),
    ] {
        cases.push(valid("ticket_id", bad));
    }
    for bad in [
        json!(""),
        json!("main"),
        json!("refs/heads/lead/job"),
        json!("refs/remotes/origin/lead/job"),
        json!("agent/r1/a1"),
        json!("lead/"),
        json!("lead/bad branch"),
        json!("lead/a:b"),
        json!("lead/a..b"),
        json!("lead/a@{0}"),
        json!("lead/a~1"),
        json!("lead/a^1"),
        json!("lead/a?b"),
        json!("lead/a*b"),
        json!("lead/a[b"),
        json!("lead/a\\b"),
        json!("lead/a//b"),
        json!("lead/a/"),
        json!("lead/.hidden"),
        json!("lead/a.lock"),
        json!("lead/a."),
        json!(" lead/job"),
        json!("lead/job "),
        json!("lead/a\nb"),
        json!(overlong_branch),
        json!(42),
        json!(null),
    ] {
        cases.push(valid("lead_branch", bad));
    }
    for sha_key in ["expected_sha", "expected_base_sha"] {
        for bad in [
            json!(""),
            json!("0123456789ab"),
            json!(upper_sha),
            json!(non_hex_sha),
            json!(sha_39),
            json!(sha_41),
            json!(format!(" {head_sha}")),
            json!(format!("{head_sha} ")),
            json!(99),
            json!(null),
        ] {
            cases.push(valid(sha_key, bad));
        }
    }
    for bad in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("2"),
        json!(true),
        json!(null),
        json!(u64::MAX),
    ] {
        cases.push(valid("expected_epoch", bad));
    }
    for (k, v) in [
        ("repo_cwd", json!("/tmp/repo")),
        ("remote_url", json!("https://example.invalid/r.git")),
        ("url", json!("https://example.invalid/r.git")),
        ("credentials", json!("tok")),
        ("token", json!("tok")),
        ("refspec", json!("HEAD:refs/heads/main")),
        ("base_branch", json!("main")),
        ("evidence", json!({"verdict": "passed"})),
        ("ci_evidence", json!({})),
        ("checks", json!([])),
        ("workflow_runs", json!([])),
        ("policy", json!({"no_remote_ci": true})),
        ("recorded_results", json!([])),
        ("rerun", json!(true)),
        ("poll", json!(true)),
        ("download_logs", json!(true)),
        ("authorization", json!(true)),
        ("approved", json!(true)),
        ("merge", json!(true)),
        ("publish", json!(true)),
        ("extra", json!(true)),
    ] {
        cases.push(valid(k, v));
    }

    let reqs: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(idx, args)| {
            json!({
                "jsonrpc": "2.0",
                "id": idx + 1,
                "method": "tools/call",
                "params": { "name": "get_ci_status", "arguments": args }
            })
        })
        .collect();
    let replies = run_rpc(&cfg, &reqs);
    assert_eq!(replies.len(), cases.len());
    for (reply, args) in replies.iter().zip(cases.iter()) {
        assert_eq!(
            reply["result"]["isError"], true,
            "get_ci_status({args}) should fail validation: {reply}"
        );
        let msg = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(
            !msg.contains("daemon auth file"),
            "get_ci_status({args}) reached auth/HTTP path: {msg}"
        );
        assert!(
            !msg.contains("connect"),
            "get_ci_status({args}) reached HTTP connect: {msg}"
        );
        assert!(
            !msg.to_ascii_lowercase().contains("unknown tool"),
            "get_ci_status({args}) hit unknown tool: {msg}"
        );
    }

    let non_object_reqs = [json!([]), json!("bad")]
        .into_iter()
        .enumerate()
        .map(|(idx, args)| {
            json!({
                "jsonrpc": "2.0",
                "id": 1000 + idx,
                "method": "tools/call",
                "params": { "name": "get_ci_status", "arguments": args }
            })
        })
        .collect::<Vec<_>>();
    let non_object_replies = run_rpc(&cfg, &non_object_reqs);
    assert_eq!(non_object_replies.len(), 2);
    for reply in non_object_replies {
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }
}

#[test]
fn get_ci_status_forwards_strict_payload_and_redacts_daemon_output() {
    let cred = "fixture-ci-bearer-secret-9494";
    let head_sha = "abcdef0123456789abcdef0123456789abcdef01";
    let base_sha = "1111111111111111111111111111111111111111";
    let recorded: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec = recorded.clone();
    let (port, handle) = spawn_mock_daemon(
        Arc::new((Mutex::new(false), Condvar::new())),
        move |method, path, _auth, body| {
            rec.lock()
                .unwrap()
                .push((method.to_owned(), path.to_owned(), body.to_owned()));
            match (method, path) {
                ("POST", "/api/tickets/t-ok/delivery-ci") => (
                    200,
                    json!({
                        "verdict": "passed",
                        "ci_satisfied": true,
                        "read_complete": true,
                        "publish_authorized": false,
                        "merge_approved": false,
                        "echo": format!("leaked {cred}")
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-stale/delivery-ci") => (
                    409,
                    json!({
                        "code": "stale",
                        "reason": "control_epoch_changed",
                        "message": format!("refused with {cred}"),
                        "verdict": "incomplete",
                        "ci_satisfied": false,
                        "read_complete": false,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-unavail/delivery-ci") => (
                    503,
                    json!({
                        "code": "scm_unavailable",
                        "reason": "scm_unavailable",
                        "message": format!("unavailable {cred}"),
                        "verdict": "incomplete",
                        "ci_satisfied": false,
                        "read_complete": false,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-timeout/delivery-ci") => (
                    504,
                    json!({
                        "code": "timed_out",
                        "reason": "timed_out",
                        "message": format!("timeout {cred}"),
                        "verdict": "incomplete",
                        "ci_satisfied": false,
                        "read_complete": false,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                _ => (404, "not found".to_owned()),
            }
        },
    );
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), format!("{cred}\n")).unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };
    let req = |id: u64, ticket_id: &str| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "get_ci_status",
                "arguments": {
                    "ticket_id": ticket_id,
                    "lead_branch": "lead/job",
                    "expected_sha": head_sha,
                    "expected_base_sha": base_sha,
                    "expected_epoch": 2
                }
            }
        })
    };
    let replies = run_rpc(
        &cfg,
        &[
            req(1, "t-ok"),
            req(2, "t-stale"),
            req(3, "t-unavail"),
            req(4, "t-timeout"),
        ],
    );

    assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
    let ok_text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!ok_text.contains(cred));
    assert!(ok_text.contains("[REDACTED]"));
    let ok_body: Value = serde_json::from_str(ok_text).unwrap();
    assert_eq!(ok_body["verdict"], "passed");
    assert_eq!(ok_body["publish_authorized"], false);
    assert_eq!(ok_body["merge_approved"], false);

    for (idx, status, code) in [
        (1, 409, "stale"),
        (2, 503, "scm_unavailable"),
        (3, 504, "timed_out"),
    ] {
        let body = parse_http_error_json(&replies[idx], status);
        assert_eq!(body["code"], code);
        assert_eq!(body["verdict"], "incomplete");
        assert_eq!(body["ci_satisfied"], false);
        assert_eq!(body["read_complete"], false);
        assert_eq!(body["publish_authorized"], false);
        assert_eq!(body["merge_approved"], false);
        assert!(!body["message"].as_str().unwrap().contains(cred));
        assert!(body["message"].as_str().unwrap().contains("[REDACTED]"));
    }

    let calls = recorded.lock().unwrap();
    assert_eq!(calls.len(), 4);
    for (idx, tid) in ["t-ok", "t-stale", "t-unavail", "t-timeout"]
        .iter()
        .enumerate()
    {
        assert_eq!(calls[idx].0, "POST");
        assert_eq!(calls[idx].1, format!("/api/tickets/{tid}/delivery-ci"));
        assert_eq!(
            serde_json::from_str::<Value>(&calls[idx].2).unwrap(),
            json!({
                "lead_branch": "lead/job",
                "expected_sha": head_sha,
                "expected_base_sha": base_sha,
                "expected_epoch": 2
            })
        );
    }
    drop(calls);

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_ci_status_real_router_isolated_e2e_and_no_leaks() {
    let dir = tempfile::tempdir().unwrap();
    let lead_branch = "lead/ci-mcp";
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let (repo, mirror, base_sha, c1_sha, c2_sha) = setup_delivery_ticket_fixture(
        dir.path(),
        &store,
        lead_branch,
        "fixture@users.noreply.github.com",
        "worker@users.noreply.github.com",
        None,
    );
    for run_id in ["rd0000001", "rd0000002"] {
        store
            .record_run_origin_snapshot(
                run_id,
                OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
    }
    store
        .set_repo_scm_setting(RepoScmSettingDto {
            repo_slug: "org/repo".to_owned(),
            protected_mode: Some(ProtectedMode::DesignatedMerger),
            merger_login: Some("reviewer".into()),
            updated_at: String::new(),
            merge_mode: None,
            extra_sensitive_paths: Vec::new(),
        })
        .unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    let state_str = dir.path().to_str().unwrap().to_owned();

    let synthetic_origin_secret = "fixture-only-mcp-ci-origin-9393";
    let net_sentinel = dir.path().join("network-git-invoked");
    dp_git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{synthetic_origin_secret}@example.invalid/evil/other.git"),
        ],
    );
    #[cfg(unix)]
    {
        let sentinel_str = net_sentinel.to_str().unwrap();
        dp_git(
            &repo,
            &[
                "config",
                "credential.helper",
                &format!("!/bin/sh -c 'touch \"{sentinel_str}\"; exit 1'"),
            ],
        );
        dp_git(
            &repo,
            &[
                "config",
                "core.sshCommand",
                &format!("touch \"{sentinel_str}\""),
            ],
        );
    }

    let owner_token = "ci-owner-fixture-token-1111";
    let (_, cli_token) = store.issue_local_cli_device_token("ci-lead").unwrap();
    let (_, legacy_secret) = store
        .create_pairing_ticket(ClientKind::Cli, "ci-legacy", 60)
        .unwrap();
    let (_, legacy_token) = store.exchange_pairing_ticket(&legacy_secret, None).unwrap();
    let (_, reader_secret) = store
        .create_device_invite(
            ClientKind::Cli,
            "ci-reader".into(),
            60,
            DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = store.exchange_pairing_ticket(&reader_secret, None).unwrap();

    // Synthetic sentinel secrets (never real tokens) for Task 1 redaction regression.
    let sentinels = SentinelFixture::new();

    let mut forbidden = vec![
        synthetic_origin_secret,
        owner_token,
        cli_token.as_str(),
        legacy_token.as_str(),
        reader_token.as_str(),
        repo_str.as_str(),
        state_str.as_str(),
        "https://",
        "http://",
    ];
    forbidden.extend(sentinels.raw_tails.iter().copied());

    let (auth_file, in_tx, out_rx, srv_stdio, hub, srv) =
        start_delivery_mcp_harness(dir.path(), &store, owner_token).await;

    let scm = StubCiScm::with_evidence(passing_ci_evidence(
        "org/repo",
        lead_branch,
        &base_sha,
        &c2_sha,
    ));
    hub.set_scm(scm.clone());

    let call = |id: u64, name: &str, arguments: Value| -> Value {
        let checks: &[&str] = if name == "get_ci_status" {
            &forbidden
        } else {
            &[owner_token, cli_token.as_str()]
        };
        call_mcp_checked(&in_tx, &out_rx, id, name, arguments, checks)
    };
    let ci_args = |tid: &str, branch: &str, sha: &str, base: &str, epoch: i64| {
        json!({
            "ticket_id": tid,
            "lead_branch": branch,
            "expected_sha": sha,
            "expected_base_sha": base,
            "expected_epoch": epoch
        })
    };

    let repo_refs_initial = dp_git(&repo, &["for-each-ref"]);
    let repo_head_initial = dp_git(&repo, &["rev-parse", "HEAD"]);
    let mirror_refs_initial = dp_git(&mirror, &["for-each-ref"]);
    let status_initial = dp_git(&repo, &["status", "--porcelain"]);
    let db_initial = ci_db_snapshot(&store);

    // 1. Default internal_hub refuses with 409 and 0 SCM calls.
    let mode_err = parse_http_error_json(
        &call(
            1,
            "get_ci_status",
            ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 1),
        ),
        409,
    );
    assert_eq!(mode_err["reason"], "control_mode_changed");
    assert_eq!(mode_err["ci_satisfied"], false);
    assert_eq!(mode_err["merge_approved"], false);
    assert_eq!(scm.call_count(), 0);

    // Switch to external_hub (epoch 1 -> 2).
    let ext = call(
        2,
        "set_control_mode",
        json!({
            "repo_cwd": repo_str,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-ci"
        }),
    );
    assert_eq!(ext["result"]["isError"], false, "{ext}");

    // 2a. ReadOnly token is rejected by auth::require middleware before the router with an empty HTTP 403 and 0 SCM calls.
    std::fs::write(&auth_file, format!("{reader_token}\n")).unwrap();
    let readonly_denied = call(
        3,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(
        readonly_denied["result"]["isError"], true,
        "{readonly_denied}"
    );
    assert_eq!(
        readonly_denied["result"]["content"][0]["text"].as_str(),
        Some("HTTP 403: "),
        "expected empty HTTP 403 from auth middleware, got: {readonly_denied}"
    );
    assert_eq!(scm.call_count(), 0);

    // 2b. Legacy token passes middleware but is denied by the delivery_ci handler with structured HTTP 403 and 0 SCM calls.
    std::fs::write(&auth_file, format!("{legacy_token}\n")).unwrap();
    let legacy_denied = parse_http_error_json(
        &call(
            4,
            "get_ci_status",
            ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
        ),
        403,
    );
    assert_eq!(legacy_denied["code"], "forbidden");
    assert_eq!(legacy_denied["reason"], "forbidden");
    assert_eq!(legacy_denied["message"], "Owner token required");
    assert_eq!(legacy_denied["verdict"], "incomplete");
    assert_eq!(legacy_denied["ci_satisfied"], false);
    assert_eq!(legacy_denied["read_complete"], false);
    assert_eq!(legacy_denied["publish_authorized"], false);
    assert_eq!(legacy_denied["merge_approved"], false);
    assert_eq!(scm.call_count(), 0);

    // 3. LocalCli and Owner succeed with exact bounded evidence, 1 SCM call per read, no mutations.
    std::fs::write(&auth_file, format!("{cli_token}\n")).unwrap();
    let ok_cli = call(
        5,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(ok_cli["result"]["isError"], false, "{ok_cli}");
    let body: Value =
        serde_json::from_str(ok_cli["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["verdict"], "passed");
    assert_eq!(body["ci_satisfied"], true);
    assert_eq!(body["read_complete"], true);
    assert_eq!(body["response_truncated"], false);
    assert_eq!(body["publish_authorized"], false);
    assert_eq!(body["merge_approved"], false);
    assert_eq!(body["ticket_id"], "t-dp");
    assert_eq!(body["repo_slug"], "org/repo");
    assert_eq!(body["source_branch"], lead_branch);
    assert_eq!(body["source_sha"], c2_sha);
    assert_eq!(body["target_branch"], "main");
    assert_eq!(body["target_sha"], base_sha);
    assert_eq!(body["control_mode"], "external_hub");
    assert_eq!(body["control_epoch"], 2);
    assert_eq!(body["observed_sources"]["required_check_count"], 1);
    assert_eq!(body["observed_sources"]["check_run_count"], 1);
    assert_eq!(body["observed_sources"]["commit_status_count"], 1);
    assert_eq!(body["observed_sources"]["workflow_run_count"], 2);
    assert_eq!(body["observed_sources"]["workflow_job_count"], 2);
    assert_eq!(body["observed_workflow_runs"][0]["run_attempt"], 1);
    assert_eq!(body["observed_workflow_runs"][0]["is_latest"], false);
    assert_eq!(body["observed_workflow_runs"][1]["run_attempt"], 2);
    assert_eq!(body["observed_workflow_runs"][1]["is_latest"], true);
    assert_eq!(
        body["observed_workflow_runs"][1]["jobs"][0]["duration_seconds"],
        285
    );
    assert_eq!(scm.call_count(), 1);
    let last_req = scm.last_request().unwrap();
    assert_eq!(last_req.repo_slug, "org/repo");
    assert_eq!(last_req.lead_branch, lead_branch);
    assert_eq!(last_req.base_branch, "main");
    assert_eq!(
        last_req.expected_base_sha.as_deref(),
        Some(base_sha.as_str())
    );
    assert_eq!(last_req.head_sha, c2_sha);

    std::fs::write(&auth_file, format!("{owner_token}\n")).unwrap();
    let ok_owner = call(
        6,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(ok_owner["result"]["isError"], false, "{ok_owner}");
    assert_eq!(
        serde_json::from_str::<Value>(ok_owner["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap(),
        body
    );
    assert_eq!(scm.call_count(), 2);

    // 4. Stale / missing ticket bindings fail before SCM calls.
    for (id, tid, sha, base, epoch, expected_status, expected_reason) in [
        (
            7,
            "t-dp",
            c2_sha.as_str(),
            base_sha.as_str(),
            1,
            409,
            "control_epoch_changed",
        ),
        (
            8,
            "t-dp",
            c2_sha.as_str(),
            base_sha.as_str(),
            3,
            409,
            "control_epoch_changed",
        ),
        (
            9,
            "t-dp",
            c2_sha.as_str(),
            c1_sha.as_str(),
            2,
            409,
            "base_sha_mismatch",
        ),
        (
            10,
            "t-dp",
            c1_sha.as_str(),
            base_sha.as_str(),
            2,
            409,
            "head_sha_mismatch",
        ),
        (
            11,
            "t-missing",
            c2_sha.as_str(),
            base_sha.as_str(),
            2,
            404,
            "ticket_missing",
        ),
    ] {
        let err = parse_http_error_json(
            &call(
                id,
                "get_ci_status",
                ci_args(tid, lead_branch, sha, base, epoch),
            ),
            expected_status,
        );
        assert_eq!(err["reason"], expected_reason, "id={id}: {err}");
        assert_eq!(err["verdict"], "incomplete");
        assert_eq!(err["ci_satisfied"], false);
        assert_eq!(err["read_complete"], false);
        assert_eq!(err["publish_authorized"], false);
        assert_eq!(err["merge_approved"], false);
    }
    assert_eq!(scm.call_count(), 2);

    // 5. Missing CI evidence returns incomplete (never false success).
    scm.set_responder(|req| {
        Ok(CandidateCiEvidence {
            repo_slug: req.repo_slug.clone(),
            tips: VerifiedTips {
                base_branch: req.base_branch.clone(),
                base_sha: req.expected_base_sha.clone().unwrap(),
                lead_branch: req.lead_branch.clone(),
                head_sha: req.head_sha.clone(),
                base_sha_matched_expected: Some(true),
            },
            checks: None,
            workflow_runs: Vec::new(),
            workflow_runs_complete: false,
            gaps: vec![CiEvidenceGap {
                scope: CiEvidenceScope::CheckRuns,
                kind: CiGapKind::Transport,
                message: "no check data".to_owned(),
            }],
        })
    });
    let missing_ev = call(
        12,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(missing_ev["result"]["isError"], false, "{missing_ev}");
    let missing_body: Value =
        serde_json::from_str(missing_ev["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(missing_body["verdict"], "incomplete");
    assert_eq!(missing_body["ci_satisfied"], false);
    assert_eq!(missing_body["read_complete"], false);
    assert_eq!(missing_body["publish_authorized"], false);
    assert_eq!(missing_body["merge_approved"], false);
    assert_eq!(scm.call_count(), 3);

    // 6. Task 1 sanitization regression: embedded token prefixes after key= or punctuation
    //    and Authorization:Bearer combinations across SCM fields and error messages.
    let dirty_ev = sentinels.dirty_evidence("org/repo", lead_branch, &base_sha, &c2_sha, &repo_str);
    scm.set_responder(move |_| Ok(dirty_ev.clone()));
    let sanitized = call(
        13,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(sanitized["result"]["isError"], false, "{sanitized}");
    let san_text = sanitized["result"]["content"][0]["text"].as_str().unwrap();
    sentinels.assert_no_leaks(san_text, &repo_str, &state_str);
    let san_body: Value = serde_json::from_str(san_text).unwrap();
    assert_eq!(san_body["verdict"], "incomplete");
    assert_eq!(san_body["ci_satisfied"], false);
    assert_eq!(san_body["read_complete"], false);
    assert_eq!(san_body["merge_approved"], false);
    assert!(san_text.contains("Rust check (macOS)"), "{san_text}");
    assert!(san_text.contains("non-bearer-check"), "{san_text}");
    assert!(san_text.contains("macos-15"), "{san_text}");
    assert!(san_text.contains("[redacted-token]"), "{san_text}");
    assert!(san_text.contains("[redacted-path]"), "{san_text}");
    assert!(san_text.contains("[redacted-url]"), "{san_text}");
    assert_eq!(scm.call_count(), 4);

    // Same synthetic sentinel patterns inside an SCM HTTP error message.
    let err_msg = sentinels.dirty_http_error(&repo_str);
    scm.set_responder(move |_| {
        Err(ScmError::Http {
            op: "candidate_ci",
            status: 403,
            message: err_msg.clone(),
        })
    });
    let san_err = call(
        14,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(san_err["result"]["isError"], false, "{san_err}");
    let san_err_text = san_err["result"]["content"][0]["text"].as_str().unwrap();
    sentinels.assert_no_leaks(san_err_text, &repo_str, &state_str);
    let san_err_body: Value = serde_json::from_str(san_err_text).unwrap();
    assert_eq!(san_err_body["verdict"], "incomplete");
    assert_eq!(san_err_body["ci_satisfied"], false);
    assert_eq!(san_err_body["read_complete"], false);
    assert_eq!(
        san_err_body["gaps"][0]["kind"]["access_denied"]["status"],
        403
    );
    assert!(san_err_text.contains("[redacted-token]"), "{san_err_text}");
    assert_eq!(scm.call_count(), 5);

    let err_url_path_msg = sentinels.dirty_http_error_url_and_path(&repo_str);
    scm.set_responder(move |_| {
        Err(ScmError::Http {
            op: "candidate_ci",
            status: 403,
            message: err_url_path_msg.clone(),
        })
    });
    let san_err_path = call(
        15,
        "get_ci_status",
        ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(san_err_path["result"]["isError"], false, "{san_err_path}");
    let san_err_path_text = san_err_path["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    sentinels.assert_no_leaks(san_err_path_text, &repo_str, &state_str);
    assert!(
        san_err_path_text.contains("[redacted-path]"),
        "{san_err_path_text}"
    );
    assert!(
        san_err_path_text.contains("[redacted-url]"),
        "{san_err_path_text}"
    );
    assert_eq!(scm.call_count(), 6);

    // 7. Moved lead branch rejects stale expected_sha with 409 and 0 extra SCM calls.
    dp_git(
        &repo,
        &["update-ref", &format!("refs/heads/{lead_branch}"), &c1_sha],
    );
    let moved = parse_http_error_json(
        &call(
            16,
            "get_ci_status",
            ci_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
        ),
        409,
    );
    assert_eq!(moved["reason"], "head_sha_mismatch");
    assert_eq!(scm.call_count(), 6);
    dp_git(
        &repo,
        &["update-ref", &format!("refs/heads/{lead_branch}"), &c2_sha],
    );

    // Verify no git, mirror, DB, or network mutations occurred.
    assert_eq!(dp_git(&repo, &["for-each-ref"]), repo_refs_initial);
    assert_eq!(dp_git(&repo, &["rev-parse", "HEAD"]), repo_head_initial);
    assert_eq!(dp_git(&repo, &["status", "--porcelain"]), status_initial);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);
    assert_eq!(ci_db_snapshot(&store), db_initial);
    assert!(dp_git(&repo, &["for-each-ref", "refs/remotes"]).is_empty());
    assert!(!net_sentinel.exists());

    drop(in_tx);
    srv_stdio.await.unwrap();
    hub.close().await;
    srv.abort();

    // 8. Missing SCM client on a fresh isolated hub returns 503 scm_unavailable (no false success).
    let no_scm_dir = tempfile::tempdir().unwrap();
    let no_scm_branch = "lead/ci-noscm";
    let no_scm_store = Store::open(no_scm_dir.path().join("hub.db")).unwrap();
    let (no_scm_repo, _no_scm_mirror, no_scm_base, _no_scm_c1, no_scm_head) =
        setup_delivery_ticket_fixture(
            no_scm_dir.path(),
            &no_scm_store,
            no_scm_branch,
            "fixture@users.noreply.github.com",
            "worker@users.noreply.github.com",
            None,
        );
    for run_id in ["rd0000001", "rd0000002"] {
        no_scm_store
            .record_run_origin_snapshot(
                run_id,
                OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
    }
    no_scm_store
        .set_repo_scm_setting(RepoScmSettingDto {
            repo_slug: "org/repo".to_owned(),
            protected_mode: Some(ProtectedMode::DesignatedMerger),
            merger_login: Some("reviewer".into()),
            updated_at: String::new(),
            merge_mode: None,
            extra_sensitive_paths: Vec::new(),
        })
        .unwrap();
    let no_scm_owner = "ci-noscm-owner-token-2222";
    let (_nf, n_in, n_out, n_stdio, n_hub, n_srv) =
        start_delivery_mcp_harness(no_scm_dir.path(), &no_scm_store, no_scm_owner).await;
    let n_ext = call_mcp_checked(
        &n_in,
        &n_out,
        1,
        "set_control_mode",
        json!({
            "repo_cwd": no_scm_repo.to_str().unwrap(),
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-ci-noscm"
        }),
        &[no_scm_owner],
    );
    assert_eq!(n_ext["result"]["isError"], false, "{n_ext}");
    let unavail = parse_http_error_json(
        &call_mcp_checked(
            &n_in,
            &n_out,
            2,
            "get_ci_status",
            ci_args("t-dp", no_scm_branch, &no_scm_head, &no_scm_base, 2),
            &[
                no_scm_owner,
                no_scm_repo.to_str().unwrap(),
                no_scm_dir.path().to_str().unwrap(),
            ],
        ),
        503,
    );
    assert_eq!(unavail["code"], "scm_unavailable");
    assert_eq!(unavail["verdict"], "incomplete");
    assert_eq!(unavail["ci_satisfied"], false);
    assert_eq!(unavail["read_complete"], false);
    assert_eq!(unavail["publish_authorized"], false);
    assert_eq!(unavail["merge_approved"], false);

    drop(n_in);
    n_stdio.await.unwrap();
    n_hub.close().await;
    n_srv.abort();
}
