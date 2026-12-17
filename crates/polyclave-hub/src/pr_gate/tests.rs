mod candidate;
use super::*;
use crate::scm::{
    GitHubConfig, GitHubScmClient, OpenPrRequest, PrChecksAndComments, PrState, PreflightReport,
    PullRequestInfo, SecretToken, SubmitReviewRequest, SubmittedReview,
};
use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::process::Command as StdCommand;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use tokio::net::TcpListener;

mod reconciliation;

#[tokio::test]
async fn immediate_merge_rejects_designated_merger_without_touching_refs() {
    let fix = setup_git_and_store();
    let gate = fix
        .store
        .create_pr_gate_with_policy(
            NewPrGate {
                run_id: "run1".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/notice".into(),
                base_sha: fix.base_sha.clone(),
                head_sha: fix.good_head_sha.clone(),
                touched_paths: vec![],
            },
            None,
            Some(ScmPolicy::DesignatedMerger),
            Some("merger".into()),
        )
        .unwrap();
    let scm = RacingScm::new(EnableAnswer::Armed);
    let before = git(&fix.mirror, &["show-ref"]);
    let deps = MergeDeps {
        window: fix.store.gate_action_window().unwrap(),
        store: &fix.store,
        scm: scm.as_ref(),
    };
    let guard = Arc::new(tokio::sync::Mutex::new(())).lock_owned().await;
    let result = merge_immediately(
        &deps,
        guard,
        gate,
        fix.good_head_sha.clone(),
        "pr".into(),
        None,
    )
    .await;
    assert!(matches!(result, Err(Error::Policy)));
    assert!(scm.state.ops.lock().unwrap().is_empty());
    assert_eq!(git(&fix.mirror, &["show-ref"]), before);
    assert!(fix.store.list_merge_branch_cleanups().unwrap().is_empty());
}

#[test]
fn gate_escalation_and_ticket_close_are_host_observations() {
    let fix = setup_git_and_store();
    let gate = fix
        .store
        .create_pr_gate(NewPrGate {
            run_id: "run1".into(),
            repo_slug: "org/repo".into(),
            branch: "feat/notice".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            touched_paths: Vec::new(),
        })
        .unwrap();
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(Vec::new()),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    escalate(&deps, &gate.id, Some("hub"), "test", "needs attention").unwrap();
    let gate2 = fix
        .store
        .create_pr_gate(NewPrGate {
            run_id: "run1".into(),
            repo_slug: "org/repo".into(),
            branch: "feat/notice".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            touched_paths: Vec::new(),
        })
        .unwrap();
    let merged = fix
        .store
        .set_pr_gate_status(&gate2.id, PrGateStatus::Merged)
        .unwrap();
    close_settled_ticket(&fix.store, &merged).unwrap();
    let notices = fix.store.hub_messages("hub").unwrap();
    assert_eq!(notices.len(), 2);
    assert!(notices[0].text.contains("escalated"));
    assert!(notices[1].text.contains("closed: gate merged"));
    for notice in notices {
        assert_eq!(notice.source, "host");
        assert_eq!(
            notice.metadata,
            Some(json!({"kind": polyclave_store::HOST_OBSERVATION_KIND}))
        );
        assert_eq!(
            crate::provider::prompt_text(&notice),
            format!("[host observation, not from the user] {}", notice.text)
        );
        assert!(matches!(
            fix.store
                .hub_ticket("hub", notice.id, "title", json!({}), 1),
            Err(polyclave_store::Error::ConflictError)
        ));
        assert!(matches!(
            fix.store
                .hub_ticket_precise("hub", notice.id, "title", json!({}), 1),
            Err(polyclave_store::Error::TicketMessageNotFound)
        ));
    }
}

#[test]
fn failure_detail_never_exposes_untrusted_error_text() {
    let error = Error::Http {
        status: 403,
        detail: "upstream-secret-canary".into(),
    };
    assert_eq!(sanitized_gate_failure(&error), "provider returned HTTP 403");
    assert_eq!(
        sanitized_gate_failure(&Error::Refused("token=secret".into())),
        "PR gate request was refused"
    );
    assert_eq!(
        sanitized_gate_failure(&Error::Credential),
        "provider credential is unavailable"
    );
}

#[test]
fn repository_merge_policy_requires_human_for_risk_and_special_policies() {
    use polyclave_proto::MergeMode;
    assert!(!automatic_merge_allowed(
        MergeMode::Human,
        ScmPolicy::Strict,
        false
    ));
    assert!(automatic_merge_allowed(
        MergeMode::Direct,
        ScmPolicy::Strict,
        true
    ));
    assert!(automatic_merge_allowed(
        MergeMode::ByRisk,
        ScmPolicy::SingleAccount,
        false
    ));
    assert!(!automatic_merge_allowed(
        MergeMode::ByRisk,
        ScmPolicy::Strict,
        true
    ));
    assert!(!automatic_merge_allowed(
        MergeMode::Direct,
        ScmPolicy::DesignatedMerger,
        false
    ));
    assert!(!automatic_merge_allowed(
        MergeMode::Direct,
        ScmPolicy::LocalOnly,
        false
    ));
}

#[test]
fn host_risk_identifies_each_path_rule() {
    for path in [
        ".GITHUB/workflows/check.yml",
        "Scripts/check.sh",
        "nested/Cargo.toml",
        "Cargo.lock",
        "package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "AGENTS.md",
        "REVIEWER.md",
        "src/Auth.rs",
        "src/credentials/file",
        "src/keychain.rs",
        "src/sandbox.rs",
        "src/seatbelt.rs",
        "src/secrets.rs",
        "src/token.rs",
        "src/migrations/one.rs",
    ] {
        assert!(host_high_risk_reason(&[path.into()]).is_some(), "{path}");
    }
    assert!(
        host_high_risk_reason(&(0..41).map(|i| format!("src/{i}.rs")).collect::<Vec<_>>())
            .is_some()
    );
    assert!(host_high_risk_reason(&["src/main.rs".into(), "README.md".into()]).is_none());
    assert!(
        host_high_risk_reason(&(0..40).map(|i| format!("src/{i}.rs")).collect::<Vec<_>>())
            .is_none()
    );
}

#[test]
fn repository_risk_uses_base_tree_and_scope() {
    let fix = setup_git_and_store();
    let existing = commit_paths(&fix, &["tests/check.rs".into()]);
    let allowed = vec!["**".into()];
    let check = |base: &str, paths: &[String], rules: &[String], sensitive: &[String]| {
        repository_high_risk_reason(&fix.mirror, base, paths, rules, sensitive).unwrap()
    };
    assert_eq!(
        check(&existing, &["tests/check.rs".into()], &allowed, &[]),
        Some("changes an existing test")
    );
    assert_eq!(
        check(&fix.base_sha, &["tests/check.rs".into()], &allowed, &[]),
        None
    );
    assert_eq!(
        check(
            &existing,
            &["tests/check.rs".into()],
            &["src/**".into()],
            &[]
        ),
        Some("outside the ticket's allowed paths")
    );
    assert_eq!(
        check(
            &existing,
            &["private/file.rs".into()],
            &allowed,
            &["private/".into()]
        ),
        Some("repository sensitive path")
    );
}

#[test]
fn host_and_caller_high_risk_require_two_different_vendor_reviewers() {
    for (path, caller_high_risk) in [
        (".github/workflows/check.yml", false),
        ("src/main.rs", true),
    ] {
        let fix = setup_git_and_store();
        let head = if caller_high_risk {
            fix.good_head_sha.clone()
        } else {
            commit_paths(&fix, &[path.to_owned()])
        };
        let mut req = range_request(&fix, &head, "feat/host-risk");
        req.touched_paths = vec!["**".into()];
        req.is_high_risk = caller_high_risk;
        req.reviewers = vec![ReviewerSpec {
            vendor: Vendor::Claude,
            model: "default".into(),
            reasoning_effort: None,
        }];
        assert!(matches!(
            admit_pr_gate(&fix.store, &req),
            Err(Error::ReviewerVendor(_))
        ));
        req.reviewers.push(ReviewerSpec {
            vendor: Vendor::Agy,
            model: "default".into(),
            reasoning_effort: None,
        });
        let (_, selected) = admit_pr_gate(&fix.store, &req).unwrap();
        assert_eq!(selected.len(), 2);
    }
}

fn commit_paths(fix: &GitFixture, paths: &[String]) -> String {
    let work = fix._dir.path().join("work");
    git(&work, &["checkout", "-B", "risk-test", &fix.base_sha]);
    for path in paths {
        let file = work.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "changed\n").unwrap();
    }
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "risk test"]);
    let head = git(&work, &["rev-parse", "HEAD"]);
    git(&fix.mirror, &["fetch", work.to_str().unwrap(), &head]);
    head
}

#[test]
fn mandate_glob_uses_real_diff_and_fails_closed() {
    for (paths, high_risk) in [
        (vec![".github/workflows/x.yml".to_owned()], true),
        ((0..41).map(|i| format!("src/{i}.rs")).collect(), true),
        (vec!["src/ordinary.rs".to_owned()], false),
    ] {
        let fix = setup_git_and_store();
        let head = commit_paths(&fix, &paths);
        let mut req = range_request(&fix, &head, "feat/real-diff");
        req.touched_paths = vec!["**".into()];
        req.reviewers = vec![ReviewerSpec {
            vendor: Vendor::Claude,
            model: "default".into(),
            reasoning_effort: None,
        }];
        if high_risk {
            assert!(matches!(
                admit_pr_gate(&fix.store, &req),
                Err(Error::ReviewerVendor(_))
            ));
            req.reviewers.push(ReviewerSpec {
                vendor: Vendor::Agy,
                model: "default".into(),
                reasoning_effort: None,
            });
            assert_eq!(admit_pr_gate(&fix.store, &req).unwrap().1.len(), 2);
        } else {
            assert_eq!(admit_pr_gate(&fix.store, &req).unwrap().1.len(), 1);
        }
    }
    let fix = setup_git_and_store();
    let mut req = range_request(&fix, &fix.good_head_sha, "feat/missing-diff");
    req.mirror_path = fix.mirror.join("missing");
    req.reviewers = vec![ReviewerSpec {
        vendor: Vendor::Claude,
        model: "default".into(),
        reasoning_effort: None,
    }];
    assert!(matches!(
        admit_pr_gate(&fix.store, &req),
        Err(Error::ReviewerVendor(_))
    ));
}

#[test]
fn risk_paths_normalize_backslashes() {
    assert!(host_high_risk_reason(&[r".github\workflows\check.yml".into()]).is_some());
    assert!(host_high_risk_reason(&[r"src\auth\file.rs".into()]).is_some());
}

#[derive(Default)]
struct FakeGhState {
    base_override: Mutex<Option<Value>>,
    move_during_query: AtomicBool,
    auto_merge_enabled: AtomicBool,
    enable_auto_merge_calls: Mutex<Vec<(String, String)>>,
    disable_auto_merge_calls: Mutex<Vec<String>>,
    submitted_reviews: Mutex<Vec<Value>>,
    store_armed_before_enable: Mutex<Option<bool>>,
}

struct AppState {
    gh: Arc<FakeGhState>,
    store: Store,
    gate_id: Mutex<Option<String>>,
}

async fn spawn_fake_github(
    store: Store,
) -> (
    String,
    Arc<FakeGhState>,
    Arc<AppState>,
    tokio::task::JoinHandle<()>,
) {
    let gh = Arc::new(FakeGhState::default());
    let app_state = Arc::new(AppState {
        gh: gh.clone(),
        store,
        gate_id: Mutex::new(None),
    });

    let router = Router::new()
        .route(
            "/user",
            get(|headers: axum::http::HeaderMap| async move {
                let auth = headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if auth.contains("bot-tok") {
                    Json(json!({"login": "polyclave-bot"}))
                } else {
                    Json(json!({"login": "polyclave-reviewer"}))
                }
            }),
        )
        .route(
            "/repos/{owner}/{repo}",
            get(|| async {
                Json(json!({
                    "default_branch": "main",
                    "allow_squash_merge": true,
                    "allow_auto_merge": true
                }))
            }),
        )
        .route(
            "/repos/{owner}/{repo}/branches/{branch}/protection",
            get(|| async {
                Json(json!({
                    "required_status_checks":{"contexts":["build"]},
                    "required_pull_request_reviews": {
                        "required_approving_review_count": 1
                    }
                }))
            }),
        )
        .route(
            "/repos/{owner}/{repo}/rules/branches/{branch}",
            get(|| async {Json(json!([]))}),
        )
        .route(
            "/repos/{owner}/{repo}/commits/{sha}/check-runs",
            get(|axum::extract::Path((_,_,sha)):axum::extract::Path<(String,String,String)>| async move {
                Json(json!({"total_count":1,"check_runs":[{"id":1,"head_sha":sha,"app":{"id":45},"status":"completed","name":"build","conclusion":"success"}]}))
            }),
        )
        .route(
            "/repos/{owner}/{repo}/commits/{sha}/status",
            get(|axum::extract::Path((_,_,sha)):axum::extract::Path<(String,String,String)>| async move {
                Json(json!({"total_count":0,"sha":sha,"state":"pending","statuses":[]}))
            }),
        )
        .route(
            "/repos/{owner}/{repo}/pulls",
            get(|| async { Json(json!([])) }).post(|| async {
                (
                    axum::http::StatusCode::CREATED,
                    Json(json!({
                        "number": 42,
                        "node_id": "PR_node_42",
                        "state": "open",
                        "html_url": "https://github.com/org/repo/pull/42",
                        "head": { "sha": "head_sha_placeholder" }
                    })),
                )
            }),
        )
        .route(
            "/repos/{owner}/{repo}/pulls/{num}",
            get(
                |State(st): State<Arc<AppState>>,
                 axum::extract::Path((owner, repo, num)): axum::extract::Path<(
                    String,
                    String,
                    u64,
                )>| async move {
                    // A real PR reports the head this gate pushed; the human
                    // approval compares that SHA, so the stand-in must too.
                    let head = st
                        .store
                        .pr_gate_head(&format!("{owner}/{repo}"), num as u32)
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| "head_sha_placeholder".to_owned());
                    let target = st.gh.base_override.lock().unwrap().clone().unwrap_or_else(|| {
                        let gate = st.store.list_pr_gates().unwrap().into_iter().find(|gate| gate.pr_number == Some(num as u32)).unwrap();
                        json!({"repo": {"full_name": "org/repo"}, "ref": "main", "sha": gate.base_sha})
                    });
                    Json(json!({
                        "number": 42,
                        "node_id": "PR_node_42",
                        "state": "open",
                        "merged": false,
                        "mergeable": true,
                        "mergeable_state": "clean",
                        "html_url": "https://github.com/org/repo/pull/42",
                        "base": target,
                        "head": { "sha": head },
                        "auto_merge": if st.gh.auto_merge_enabled.load(Ordering::SeqCst)
                            || st.gh.enable_auto_merge_calls.lock().unwrap().len()
                                > st.gh.disable_auto_merge_calls.lock().unwrap().len()
                        {
                            json!({"merge_method": "squash"})
                        } else {
                            Value::Null
                        }
                    }))
                },
            ),
        )
        .route(
            "/repos/{owner}/{repo}/pulls/{num}/reviews",
            post(
                |State(st): State<Arc<AppState>>, Json(body): Json<Value>| async move {
                    st.gh.submitted_reviews.lock().unwrap().push(body.clone());
                    Json(json!({
                        "id": 9001,
                        "commit_id": body["commit_id"],
                        "state": body["event"],
                        "html_url": "https://github.com/org/repo/pull/42#pullrequestreview-9001"
                    }))
                },
            ),
        )
        .route(
            "/graphql",
            post(
                |State(st): State<Arc<AppState>>, Json(body): Json<Value>| async move {
                    let query = body["query"].as_str().unwrap_or("");
                    if query.contains("PrMergeState") && st.gh.move_during_query.swap(false, Ordering::SeqCst) {
                        *st.gh.base_override.lock().unwrap() = Some(json!({"repo":{"full_name":"org/repo"},"ref":"release","sha":"changed"}));
                    }
                    if query.contains("enablePullRequestAutoMerge") {
                        let pr_id = body["variables"]["pullRequestId"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        let expected = body["variables"]["expectedHeadOid"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        // Verify SQLite already persisted auto_merge_armed = true BEFORE this call!
                        let armed = st
                            .gate_id
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|gid| st.store.pr_gate(gid).ok())
                            .map(|g| g.auto_merge_armed);
                        *st.gh.store_armed_before_enable.lock().unwrap() = armed;
                        st.gh
                            .enable_auto_merge_calls
                            .lock()
                            .unwrap()
                            .push((pr_id, expected));
                        Json(json!({"data": {"enablePullRequestAutoMerge": {"pullRequest": {"id": "PR_node_42"}}}}))
                    } else if query.contains("disablePullRequestAutoMerge") {
                        let pr_id = body["variables"]["pullRequestId"]
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        st.gh.disable_auto_merge_calls.lock().unwrap().push(pr_id);
                        Json(json!({"data": {"disablePullRequestAutoMerge": {"pullRequest": {"id": "PR_node_42", "merged": false, "autoMergeRequest": null}}}}))
                    } else {
                        Json(json!({"data": {}}))
                    }
                },
            ),
        )
        .with_state(app_state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (format!("http://{addr}"), gh, app_state, handle)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = StdCommand::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct GitFixture {
    _dir: tempfile::TempDir,
    mirror: PathBuf,
    base_sha: String,
    good_head_sha: String,
    bad_head_sha_1: String,
    bad_head_sha_2: String,
    store: Store,
}

fn setup_git_and_store() -> GitFixture {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    std::fs::create_dir_all(work.join("src")).unwrap();
    git(&work, &["init", "-b", "main", "--template="]);
    git(&work, &["config", "user.name", "Test"]);
    git(&work, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(work.join("src/lib.rs"), "pub fn base() {}\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "base"]);
    let base_sha = git(&work, &["rev-parse", "HEAD"]);

    // Good head touching src/lib.rs
    std::fs::write(work.join("src/lib.rs"), "pub fn base() -> i32 { 1 }\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "good"]);
    let good_head_sha = git(&work, &["rev-parse", "HEAD"]);

    // Bad head 1 touching README.md
    git(&work, &["checkout", "-b", "bad1", &base_sha]);
    std::fs::write(work.join("README.md"), "oops\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "bad1"]);
    let bad_head_sha_1 = git(&work, &["rev-parse", "HEAD"]);

    // Bad head 2 still touching README.md
    std::fs::write(work.join("README.md"), "still oops\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "bad2"]);
    let bad_head_sha_2 = git(&work, &["rev-parse", "HEAD"]);

    let mirror = dir.path().join("mirror.git");
    git(
        dir.path(),
        &[
            "clone",
            "--bare",
            work.to_str().unwrap(),
            mirror.to_str().unwrap(),
        ],
    );
    let mirror = polyclave_os::canonical_real_path(&mirror).unwrap();

    let store = Store::open(dir.path().join("ledger")).unwrap();
    store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','test','codex_cli','[]','now');
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','hub','hub','/tmp/repo','p','test','now');
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w1','w1','worker','/tmp/repo','p','gpt-5.3-codex','now');
                 INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t1','hub','/tmp/repo','t1','{}','explicit_user',4,1,'active','now','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                 VALUES('run1','t1','hub','w1','req1','/tmp/repo','codex','gpt-5.3-codex','do it','origin','main','base','done','now','now');
                 INSERT INTO run_publish_origins(run_id,urls_json,push_urls_json,captured_at)
                 VALUES('run1','[\"https://github.com/org/repo.git\"]','[]','now');",
            )?;
            Ok(())
        })
        .unwrap();

    GitFixture {
        _dir: dir,
        mirror,
        base_sha,
        good_head_sha,
        bad_head_sha_1,
        bad_head_sha_2,
        store,
    }
}

struct MockPusher {
    pushed: Mutex<Vec<(String, String)>>,
}

/// A pusher that refuses the way the real one does when the destination
/// branch is not the gate's to overwrite.
struct RefusingPusher;

impl MirrorPusher for RefusingPusher {
    fn confirm_review_base<'a>(
        &'a self,
        _target: &'a PublishTarget,
        _mirror_path: &'a Path,
        _base_branch: &'a str,
        _base_sha: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn push_verified_sha<'a>(
        &'a self,
        _target: &'a PublishTarget,
        _mirror_path: &'a Path,
        _sha: &'a str,
        _branch: &'a str,
        _expected_remote_tip: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { Err(Error::Publish) })
    }
}

impl MirrorPusher for MockPusher {
    fn confirm_review_base<'a>(
        &'a self,
        _target: &'a PublishTarget,
        _mirror_path: &'a Path,
        _base_branch: &'a str,
        _base_sha: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn push_verified_sha<'a>(
        &'a self,
        _target: &'a PublishTarget,
        _mirror_path: &'a Path,
        sha: &'a str,
        branch: &'a str,
        _expected_remote_tip: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.pushed
                .lock()
                .unwrap()
                .push((sha.to_owned(), branch.to_owned()));
            Ok(())
        })
    }
}

const COMPLETE_REVIEW_REPORT: &str = "## Callers\nNo unchanged callers affected.\n\n## Safety constraints\nChecked against ticket mandate and prior safety rules.\n\n## Frequency claims\nExecuted once per gate round.\n\nVERDICT: APPROVE";

struct MockReviewer {
    verdicts: Mutex<Vec<ReviewVerdict>>,
    seen_worktrees: Mutex<Vec<PathBuf>>,
}
impl ReviewerExecutor for MockReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async move {
            assert!(req.worktree_path.exists());
            self.seen_worktrees.lock().unwrap().push(req.worktree_path);
            let verdict = self.verdicts.lock().unwrap().remove(0);
            Ok(ReviewOutcome {
                verdict,
                comments: match verdict {
                    ReviewVerdict::Approve => COMPLETE_REVIEW_REPORT.to_owned(),
                    ReviewVerdict::Revise => COMPLETE_REVIEW_REPORT
                        .replace("VERDICT: APPROVE", "VERDICT: REQUEST CHANGES"),
                },
            })
        })
    }
}

struct MockRevise {
    next_sha: String,
    bounces: AtomicUsize,
}
impl WorkerReviseExecutor for MockRevise {
    fn bounce_scope_violation<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _violations: &'a [String],
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            self.bounces.fetch_add(1, Ordering::SeqCst);
            Ok(self.next_sha.clone())
        })
    }
    fn revise_pr<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _review_comments: &'a str,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move { Ok(self.next_sha.clone()) })
    }
}

#[tokio::test]
async fn approval_rechecks_the_remote_target_even_at_the_same_head() {
    let fix = setup_git_and_store();
    let (url, gh, _, server) = spawn_fake_github(fix.store.clone()).await;
    let mut deps = arming_deps(&fix, RacingScm::new(EnableAnswer::Armed)).await;
    deps.scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&url, format!("{url}/graphql")),
        )
        .unwrap(),
    );
    let gate = run_pr_gate(&deps, range_request(&fix, &fix.good_head_sha, "feat/bind"))
        .await
        .unwrap();
    for target in [
        json!({"repo":{"full_name":"org/repo"},"ref":"release","sha":fix.base_sha}),
        json!({"repo":{"full_name":"org/other"},"ref":"main","sha":fix.base_sha}),
        json!({"repo":{"full_name":"org/repo"},"ref":"main","sha":"new-tip"}),
        Value::Null,
    ] {
        *gh.base_override.lock().unwrap() = Some(target.clone());
        assert!(human_approve(&deps, &gate, None).await.is_err(), "{target}");
        let waiting = fix.store.pr_gate(&gate.id).unwrap();
        assert_eq!(waiting.status, PrGateStatus::AwaitingHumanApproval);
        assert!(waiting.approved_at.is_none());
    }
    // A mergeability lookup is a network yield after the first PR read.
    *gh.base_override.lock().unwrap() = None;
    gh.move_during_query.store(true, Ordering::SeqCst);
    assert!(human_approve(&deps, &gate, None).await.is_err());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    assert!(!fix.store.pr_gate(&gate.id).unwrap().auto_merge_armed);

    *gh.base_override.lock().unwrap() = None;
    let approved = human_approve(&deps, &gate, None).await.unwrap();
    assert_eq!(approved.base_branch.as_deref(), Some("main"));
    assert!(approved.auto_merge_armed);
    assert_eq!(gh.enable_auto_merge_calls.lock().unwrap().len(), 1);
    // If the target changes while the daemon is down, do not confirm this arm.
    gh.auto_merge_enabled.store(true, Ordering::SeqCst);
    *gh.base_override.lock().unwrap() =
        Some(json!({"repo":{"full_name":"org/repo"},"ref":"release","sha":fix.base_sha}));
    reconcile_auto_merge(&fix.store, deps.scm.as_ref())
        .await
        .unwrap();
    assert_eq!(gh.disable_auto_merge_calls.lock().unwrap().len(), 1);
    assert_ne!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AutoMergeArmed
    );
    server.abort();
}

#[tokio::test]
async fn base_movement_prevents_clean_merge_and_designated_approval_until_revalidated() {
    for policy in [
        ScmPolicy::SingleAccount,
        ScmPolicy::Strict,
        ScmPolicy::DesignatedMerger,
    ] {
        let fix = setup_git_and_store();
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&fix.good_head_sha);
        *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
        let deps = arming_deps(&fix, scm.clone()).await;
        let mut req = range_request(&fix, &fix.good_head_sha, "feat/move");
        req.scm_policy = policy;
        if policy == ScmPolicy::DesignatedMerger {
            req.merger_login = Some("reviewer".into());
        } else if policy == ScmPolicy::SingleAccount {
            authorize_review_off(&fix, req.scm_policy);
            req.review_mode = Some(ReviewMode::Off);
        }
        let gate = run_pr_gate(&deps, req).await.unwrap();
        *scm.state.base_sha.lock().unwrap() = "new-tip".into();
        assert!(matches!(human_approve(&deps, &gate, None).await,
            Err(Error::Http {status: 409, detail}) if detail.contains("revalidate")));
        assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);
        assert!(scm.ops().is_empty());
        assert!(scm.state.comments.lock().unwrap().is_empty());

        *scm.state.base_sha.lock().unwrap() = fix.base_sha.clone();
        let approved = human_approve(&deps, &gate, None).await.unwrap();
        if policy == ScmPolicy::DesignatedMerger {
            assert_eq!(approved.status, PrGateStatus::AwaitingMerger);
            *scm.state.base_sha.lock().unwrap() = "new-tip".into();
            assert!(approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
                .await
                .is_err());
            assert_eq!(scm.state.comments.lock().unwrap().len(), 1);
        } else {
            assert_eq!(approved.status, PrGateStatus::Merged);
            assert_eq!(scm.ops(), vec!["merge"]);
        }
    }
}

#[tokio::test]
async fn automatic_approval_cannot_reuse_a_review_against_a_different_base() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let gate = run_pr_gate(&deps, range_request(&fix, &fix.good_head_sha, "feat/auto"))
        .await
        .unwrap();
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    scm.state
        .check_runs
        .lock()
        .unwrap()
        .push(crate::scm::CheckRunInfo {
            source: crate::scm::CheckSource::Run { app_id: None },
            id: 1,
            name: "ci".into(),
            status: "completed".into(),
            conclusion: Some("success".into()),
            html_url: None,
        });
    *scm.state.base_sha.lock().unwrap() = "new-tip".into();
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());
    observer.poll_once().await.unwrap();
    let blocked = fix.store.pr_gate(&gate.id).unwrap();
    assert_eq!(blocked.status, PrGateStatus::AwaitingHumanApproval);
    assert!(blocked.approved_at.is_none());
    assert!(blocked
        .status_detail
        .as_deref()
        .unwrap()
        .contains("reviewed target"));
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn observer_revokes_a_stale_arm_without_waiting_for_restart() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.release.add_permits(1);
    scm.set_head(&fix.good_head_sha);
    let deps = arming_deps(&fix, scm.clone()).await;
    let gate = run_pr_gate(&deps, range_request(&fix, &fix.good_head_sha, "feat/armed"))
        .await
        .unwrap();
    let approved = human_approve(&deps, &gate, None).await.unwrap();
    assert!(approved.auto_merge_armed);
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());
    observer.poll_once().await.unwrap();
    assert_eq!(scm.ops(), vec!["enable"]);
    *scm.state.base_sha.lock().unwrap() = "new-tip".into();
    observer.poll_once().await.unwrap();
    assert_eq!(scm.ops(), vec!["enable", "disable"]);
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
}

#[tokio::test]
async fn full_pr_gate_disposable_worktree_crash_safe_automerge_and_pause_revocation() {
    let fix = setup_git_and_store();
    let (base_url, gh, app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let reviewer = Arc::new(MockReviewer {
        verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
        seen_worktrees: Mutex::new(Vec::new()),
    });
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };

    // 1. Same vendor+model reviewer must be refused
    let err = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: Some("hub".into()),
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/x".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            pr_title: "feat: x".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Codex,
                model: "gpt-5.3-codex".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, Error::ReviewerVendor(_)));

    // 2. Heterogeneous reviewer succeeds, arms auto-merge AFTER persisting in SQLite
    // Pre-populate gate_id observer hook via list_pr_gates after creation isn't needed if we
    // check store_armed_before_enable: let's set gate_id by wrapping or checking armed_pr_gates.
    let gate = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: Some("hub".into()),
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/x".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            pr_title: "feat: x".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap();

    let gate = human_approve(&deps, &gate, Some("hub")).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AutoMergeArmed);
    assert!(gate.auto_merge_armed);
    assert_eq!(gate.pr_number, Some(42));
    assert_eq!(pusher.pushed.lock().unwrap().len(), 1);
    // Disposable worktree must have been cleaned up after review
    {
        let wt_paths = reviewer.seen_worktrees.lock().unwrap();
        assert_eq!(wt_paths.len(), 1);
        assert!(!wt_paths[0].exists());
    }

    // Verify review commit_id pinning and marker
    {
        let reviews = gh.submitted_reviews.lock().unwrap();
        assert_eq!(reviews.len(), 1);
        assert_eq!(reviews[0]["commit_id"], fix.good_head_sha);
        assert!(reviews[0]["body"]
            .as_str()
            .unwrap()
            .contains("[agent-reviewer · claude/claude-sonnet-4-6 · "));
    }

    // Verify enableAutoMerge received expectedHeadOid
    {
        let enables = gh.enable_auto_merge_calls.lock().unwrap();
        assert_eq!(enables.len(), 1);
        assert_eq!(enables[0].1, fix.good_head_sha);
    }

    // 3. Global Pause revokes armed auto-merges on GitHub and blocks new dispatches
    let pause_state = pause_all(&fix.store, scm.as_ref(), Some("incident".into()))
        .await
        .unwrap();
    assert!(pause_state.paused);
    assert_eq!(gh.disable_auto_merge_calls.lock().unwrap().len(), 1);
    let paused_gate = fix.store.pr_gate(&gate.id).unwrap();
    assert!(!paused_gate.auto_merge_armed);
    assert_eq!(paused_gate.status, PrGateStatus::Paused);

    // New dispatch refused while paused
    let blocked = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: None,
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/y".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            pr_title: "feat: y".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(blocked, Error::Policy));

    let resumed = resume_all(&fix.store).unwrap();
    assert!(!resumed.paused);

    let _ = app_state;
    server.abort();
}

#[tokio::test]
async fn scope_violation_bounces_once_then_escalates_on_second_violation() {
    let fix = setup_git_and_store();
    let (base_url, _gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let revise = Arc::new(MockRevise {
        next_sha: fix.bad_head_sha_2.clone(),
        bounces: AtomicUsize::new(0),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: Some(revise.clone()),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };

    let gate = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: Some("hub".into()),
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/scope".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.bad_head_sha_1.clone(),
            pr_title: "feat: scope".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(revise.bounces.load(Ordering::SeqCst), 1);
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.scope_violations, vec!["README.md".to_owned()]);
    server.abort();
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EnableAnswer {
    Armed,
    /// The request may have reached GitHub; no answer came back.
    Unknown,
    /// GitHub answered and refused.
    Refused,
}

/// A GitHub stand-in whose `enable_auto_merge` can be held open while the
/// test interleaves a Pause, and which records the order in which remote
/// operations really completed.
struct RacingScm {
    answer: EnableAnswer,
    started: Arc<tokio::sync::Semaphore>,
    release: Arc<tokio::sync::Semaphore>,
    state: Arc<RacingState>,
}

#[derive(Default)]
struct RacingState {
    base_sha: Mutex<String>,
    /// Completed remote operations, in completion order.
    ops: Mutex<Vec<&'static str>>,
    /// What GitHub would report as the PR's auto-merge flag.
    enabled: Mutex<bool>,
    /// Repository slugs whose PR state GitHub refuses to answer for.
    unreadable: Mutex<Vec<String>>,
    /// When set, a disarm request gets no answer (the remote may have applied
    /// it, so the ledger must stay armed).
    lose_disable: AtomicBool,
    /// The head this stand-in reports for the PR.
    head: Mutex<String>,
    /// When set, the PR head is this bare repository's ref (falling back to
    /// `head`), so a published revision moves the head as on GitHub.
    head_from: Mutex<Option<(std::path::PathBuf, String)>>,
    merge_status: Mutex<Option<String>>,
    hold_state: AtomicBool,
    hold_merge: AtomicBool,
    review_decision: Mutex<Option<String>>,
    reviews: Mutex<Vec<SubmitReviewRequest>>,
    requests: Mutex<Vec<String>>,
    comments: Mutex<Vec<String>>,
    fail_request: AtomicBool,
    fail_merge_status: AtomicBool,
    closed: AtomicBool,
    merged: AtomicBool,
    check_runs: Mutex<Vec<crate::scm::CheckRunInfo>>,
}

impl RacingScm {
    fn new(answer: EnableAnswer) -> Arc<Self> {
        Arc::new(Self {
            answer,
            started: Arc::new(tokio::sync::Semaphore::new(0)),
            release: Arc::new(tokio::sync::Semaphore::new(0)),
            state: Arc::new(RacingState::default()),
        })
    }
    fn ops(&self) -> Vec<&'static str> {
        self.state.ops.lock().unwrap().clone()
    }
    /// The SHA this stand-in reports as the PR head.
    fn set_head(&self, sha: &str) {
        *self.state.head.lock().unwrap() = sha.to_owned();
    }
}

fn passing_ci<'a>() -> BoxFuture<'a, std::result::Result<crate::scm::CandidateCi, ScmError>> {
    use crate::scm::{CandidateCi, CheckRunInfo, CheckSource};
    Box::pin(async {
        Ok(CandidateCi {
            required: vec![],
            checks: vec![CheckRunInfo {
                source: CheckSource::Run { app_id: None },
                id: 1,
                name: "ci".into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                html_url: None,
            }],
        })
    })
}

impl ScmClient for RacingScm {
    fn candidate_ci<'a>(
        &'a self,
        _repo: &'a str,
        _base: &'a str,
        _head: &'a str,
    ) -> BoxFuture<'a, std::result::Result<crate::scm::CandidateCi, ScmError>> {
        passing_ci()
    }
    fn request_reviewers<'a>(
        &'a self,
        _repo: &'a str,
        _number: u64,
        logins: &'a [String],
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.state
            .requests
            .lock()
            .unwrap()
            .extend_from_slice(logins);
        let fail = self.state.fail_request.load(Ordering::SeqCst);
        Box::pin(async move {
            if fail {
                Err(ScmError::Transport {
                    op: "request_reviewers",
                })
            } else {
                Ok(())
            }
        })
    }
    fn comment_on_pr<'a>(
        &'a self,
        _repo: &'a str,
        _number: u64,
        body: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.state.comments.lock().unwrap().push(body.to_owned());
        Box::pin(async { Ok(()) })
    }
    fn get_pr_review_decision<'a>(
        &'a self,
        _id: &'a str,
    ) -> BoxFuture<'a, std::result::Result<Option<String>, ScmError>> {
        let decision = self.state.review_decision.lock().unwrap().clone();
        Box::pin(async move { Ok(decision) })
    }
    fn preflight_repo<'a>(
        &'a self,
        _repo_slug: &'a str,
        _base_branch: &'a str,
        _policy: polyclave_proto::ScmPolicy,
    ) -> BoxFuture<'a, std::result::Result<PreflightReport, ScmError>> {
        Box::pin(async {
            Ok(PreflightReport {
                bot_login: "polyclave-bot".into(),
                reviewer_login: "polyclave-reviewer".into(),
                default_branch: "main".into(),
                branch_protected: true,
                approval_required: true,
                required_approving_review_count: 1,
                squash_merge_allowed: true,
                merge_commit_allowed: false,
                rebase_merge_allowed: false,
                auto_merge_allowed: true,
                passed: true,
                issues: Vec::new(),
            })
        })
    }
    fn open_or_find_pr<'a>(
        &'a self,
        _req: OpenPrRequest,
    ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
        Box::pin(async {
            Ok(PullRequestInfo {
                number: 42,
                node_id: "PR_node_42".into(),
                head_sha: "sha".into(),
                state: "open".into(),
                html_url: "https://github.com/org/repo/pull/42".into(),
                created: true,
            })
        })
    }
    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
        self.state.reviews.lock().unwrap().push(req.clone());
        Box::pin(async move {
            Ok(SubmittedReview {
                id: 9001,
                commit_id: req.reviewed_sha,
                state: "APPROVED".into(),
                html_url: "https://github.com/org/repo/pull/42#pullrequestreview-9001".into(),
            })
        })
    }
    fn enable_auto_merge<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.started.add_permits(1);
        let release = self.release.clone();
        let answer = self.answer;
        let state = self.state.clone();
        Box::pin(async move {
            // Held open until the test has started a Pause.
            let _ = release.acquire().await;
            match answer {
                EnableAnswer::Armed => {
                    *state.enabled.lock().unwrap() = true;
                    state.ops.lock().unwrap().push("enable");
                    Ok(())
                }
                EnableAnswer::Unknown => Err(ScmError::Transport {
                    op: "enable_auto_merge",
                }),
                EnableAnswer::Refused => Err(ScmError::Http {
                    op: "enable_auto_merge",
                    status: 422,
                    message: "auto-merge is not allowed".into(),
                }),
            }
        })
    }
    fn disable_auto_merge<'a>(
        &'a self,
        pr_node_id: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        let _ = pr_node_id;
        // A lost answer: the remote may or may not have disarmed.
        self.state.ops.lock().unwrap().push("disable");
        if self.state.lose_disable.load(Ordering::SeqCst) {
            return Box::pin(async {
                Err(ScmError::Transport {
                    op: "disable_auto_merge",
                })
            });
        }
        *self.state.enabled.lock().unwrap() = false;
        Box::pin(async { Ok(()) })
    }
    fn merge_pull_request<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFuture<'a, std::result::Result<crate::scm::MergeReceipt, ScmError>> {
        self.state.ops.lock().unwrap().push("merge");
        Box::pin(async move {
            if self.state.hold_merge.load(Ordering::SeqCst) {
                self.started.add_permits(1);
                self.release.acquire().await.unwrap().forget();
            }
            Ok(crate::scm::MergeReceipt::fixture(42))
        })
    }
    fn get_pr_merge_state_status<'a>(
        &'a self,
        _id: &'a str,
    ) -> BoxFuture<'a, std::result::Result<Option<String>, ScmError>> {
        Box::pin(async move {
            if self.state.fail_merge_status.load(Ordering::SeqCst) {
                Err(ScmError::Http {
                    op: "merge_state",
                    status: 500,
                    message: "secret response".into(),
                })
            } else {
                Ok(None)
            }
        })
    }
    fn get_pr_state<'a>(
        &'a self,
        repo_slug: &'a str,
        pr_number: u64,
    ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
        let closed = self.state.closed.load(Ordering::SeqCst);
        let merged = self.state.merged.load(Ordering::SeqCst);
        let enabled = *self.state.enabled.lock().unwrap();
        let mut head = self.state.head.lock().unwrap().clone();
        if let Some((repo, git_ref)) = self.state.head_from.lock().unwrap().clone() {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(["rev-parse", "--verify", "--quiet", &git_ref])
                .output()
                .unwrap();
            if out.status.success() {
                head = String::from_utf8(out.stdout).unwrap().trim().to_owned();
            }
        }
        let merge_status = self.state.merge_status.lock().unwrap().clone();
        let unreadable = self
            .state
            .unreadable
            .lock()
            .unwrap()
            .iter()
            .any(|slug| slug == repo_slug);
        Box::pin(async move {
            if self.state.hold_state.load(Ordering::SeqCst) {
                self.started.add_permits(1);
                self.release.acquire().await.unwrap().forget();
            }
            if unreadable {
                return Err(ScmError::Http {
                    op: "get_pr_state",
                    status: 404,
                    message: "Not Found".into(),
                });
            }
            Ok(PrState {
                base: Some(crate::scm::PrBase {
                    repo_slug: repo_slug.into(),
                    branch: "main".into(),
                    sha: self.state.base_sha.lock().unwrap().clone(),
                }),
                merge_commit_sha: Some("f".repeat(40)),
                number: pr_number,
                node_id: format!("PR_node_{pr_number}"),
                state: if closed { "closed" } else { "open" }.into(),
                merged,
                merged_by: None,
                mergeable: Some(true),
                mergeable_state: Some("clean".into()),
                merge_state_status: merge_status,
                head_sha: head,
                auto_merge_enabled: enabled,
                html_url: format!("https://github.com/org/repo/pull/{pr_number}"),
            })
        })
    }
    fn list_pr_checks_and_comments<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
        _head_sha: &'a str,
    ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
        let check_runs = self.state.check_runs.lock().unwrap().clone();
        Box::pin(async move {
            Ok(PrChecksAndComments {
                check_runs,
                checks_complete: true,
                comments: Vec::new(),
                reviews: Vec::new(),
            })
        })
    }
}

/// Refuses the pre-push base confirmation, as a remote base branch that
/// moved off the reviewed baseline does.
struct MovedBasePusher {
    pushed: Mutex<Vec<(String, String)>>,
}

impl MirrorPusher for MovedBasePusher {
    fn confirm_review_base<'a>(
        &'a self,
        _target: &'a PublishTarget,
        _mirror_path: &'a Path,
        _base_branch: &'a str,
        _base_sha: &'a str,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Err(Error::Policy) })
    }
    fn push_verified_sha<'a>(
        &'a self,
        _target: &'a PublishTarget,
        _mirror_path: &'a Path,
        sha: &'a str,
        branch: &'a str,
        _expected_remote_tip: Option<&'a str>,
    ) -> BoxFuture<'a, Result<()>> {
        self.pushed
            .lock()
            .unwrap()
            .push((sha.to_owned(), branch.to_owned()));
        Box::pin(async { Ok(()) })
    }
}

/// Drives the human approval a gate now waits for and returns the armed gate.
/// Reaching `AutoMergeArmed` without this is exactly what Item 3.3 forbids.
async fn human_approve(
    deps: &PrGateDeps,
    gate: &PrGateDto,
    hub: Option<&str>,
) -> Result<PrGateDto> {
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert!(!gate.auto_merge_armed);
    approve_pr_gate(deps, &gate.id, &gate.head_sha, hub).await
}

/// A gate whose reviews all approve, so `run_pr_gate` reaches the auto-merge
/// step, with the given remote stand-in.
async fn arming_deps(fix: &GitFixture, scm: Arc<RacingScm>) -> PrGateDeps {
    *scm.state.base_sha.lock().unwrap() = fix.base_sha.clone();
    if scm.state.head.lock().unwrap().is_empty() {
        scm.set_head(&fix.good_head_sha);
    }
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher,
        check_runner: None,
    }
}

fn authorize_review_off(fix: &GitFixture, scm_policy: ScmPolicy) {
    fix.store
        .set_review_policy(ReviewMode::Off, vec![], 2, scm_policy)
        .unwrap();
}

#[tokio::test]
async fn off_approval_only_merges_when_immediately_mergeable() {
    for state in ["BLOCKED", "BEHIND", "CLEAN"] {
        let fix = setup_git_and_store();
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&fix.good_head_sha);
        *scm.state.merge_status.lock().unwrap() = Some(state.into());
        let deps = arming_deps(&fix, scm.clone()).await;
        let mut request = range_request(&fix, &fix.good_head_sha, "feat/off-approval");
        authorize_review_off(&fix, request.scm_policy);
        request.review_mode = Some(ReviewMode::Off);
        let gate = run_pr_gate(&deps, request).await.unwrap();
        assert_eq!(
            fix.store.pr_gate_review_mode(&gate.id).unwrap().as_deref(),
            Some("off")
        );
        let result = approve_pr_gate(&deps, &gate.id, &gate.head_sha, None).await;
        if state == "CLEAN" {
            assert_eq!(result.unwrap().status, PrGateStatus::Merged);
            assert_eq!(scm.ops(), vec!["merge"]);
        } else {
            match result.unwrap_err() {
                Error::Http { status, detail } => {
                    assert_eq!(status, 409);
                    assert_eq!(detail, format!("GitHub reports this PR is not mergeable yet ({state}); approve again when it is"));
                }
                other => panic!("unexpected error: {other:?}"),
            }
            let after = fix.store.pr_gate(&gate.id).unwrap();
            assert_eq!(after.status, PrGateStatus::AwaitingHumanApproval);
            assert!(!after.auto_merge_armed);
            assert!(scm.ops().is_empty());
            assert_eq!(scm.started.available_permits(), 0);
        }
    }
}

#[tokio::test]
async fn off_approval_merge_state_error_preserves_kind_without_writes() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    scm.state.fail_merge_status.store(true, Ordering::SeqCst);
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/off-error");
    authorize_review_off(&fix, request.scm_policy);
    request.review_mode = Some(ReviewMode::Off);
    let gate = run_pr_gate(&deps, request).await.unwrap();
    let error = approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
        .await
        .unwrap_err();
    match error {
        Error::Http { status, detail } => {
            assert_eq!(status, 409);
            assert_eq!(
                detail,
                "GitHub merge state could not be read (http); approve again later"
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn off_blocked_can_be_approved_after_becoming_clean() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    *scm.state.merge_status.lock().unwrap() = Some("BLOCKED".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/off-retry");
    authorize_review_off(&fix, request.scm_policy);
    request.review_mode = Some(ReviewMode::Off);
    let gate = run_pr_gate(&deps, request).await.unwrap();
    let before: i64 = fix
        .store
        .read(|db| Ok(db.query_row("SELECT count(*) FROM change_log", [], |r| r.get(0))?))
        .unwrap();
    assert!(matches!(
        approve_pr_gate(&deps, &gate.id, &gate.head_sha, None).await,
        Err(Error::Http { status: 409, .. })
    ));
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    let after: i64 = fix
        .store
        .read(|db| Ok(db.query_row("SELECT count(*) FROM change_log", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(before, after);
    assert!(scm.ops().is_empty());
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    assert_eq!(
        approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
            .await
            .unwrap()
            .status,
        PrGateStatus::Merged
    );
    assert_eq!(scm.ops(), vec!["merge"]);
}

#[tokio::test]
async fn off_unknown_merge_state_keeps_gate_waiting() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    *scm.state.merge_status.lock().unwrap() = None;
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/off-unknown");
    authorize_review_off(&fix, request.scm_policy);
    request.review_mode = Some(ReviewMode::Off);
    let gate = run_pr_gate(&deps, request).await.unwrap();
    match approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
        .await
        .unwrap_err()
    {
        Error::Http { status, detail } => {
            assert_eq!(status, 409);
            assert!(detail.contains("(unknown)"));
        }
        err => panic!("{err:?}"),
    }
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn reviewed_and_legacy_gates_still_arm_when_blocked() {
    for mode in [Some("daily_heterogeneous".to_owned()), None] {
        let fix = setup_git_and_store();
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&fix.good_head_sha);
        *scm.state.merge_status.lock().unwrap() = Some("BLOCKED".into());
        scm.release.add_permits(1);
        let deps = arming_deps(&fix, scm.clone()).await;
        let gate = fix
            .store
            .create_pr_gate_with_review_mode(
                NewPrGate {
                    run_id: "run1".into(),
                    repo_slug: "org/repo".into(),
                    branch: "feat/legacy".into(),
                    base_sha: fix.base_sha.clone(),
                    head_sha: fix.good_head_sha.clone(),
                    touched_paths: Vec::new(),
                },
                mode,
            )
            .unwrap();
        fix.store
            .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
            .unwrap();
        fix.store
            .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
            .unwrap();
        fix.store
            .await_human_approval(&gate.id, &gate.head_sha)
            .unwrap();
        let approved = approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
            .await
            .unwrap();
        assert!(approved.auto_merge_armed);
        assert_eq!(scm.ops(), vec!["enable"]);
    }
}

#[tokio::test]
async fn pause_revokes_an_auto_merge_that_is_still_in_flight() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/race");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);

    // GitHub is only asked during the human approval, so that is where the
    // in-flight enable has to be held open while a Pause starts.
    scm.set_head(&fix.good_head_sha);
    let approve_deps = deps.clone();
    let gate_id = gate.id.clone();
    let head = fix.good_head_sha.clone();
    let approve_task =
        tokio::spawn(
            async move { approve_pr_gate(&approve_deps, &gate_id, &head, Some("hub")).await },
        );
    let _ = scm.started.acquire().await.unwrap();
    let store = fix.store.clone();
    let pause_scm = scm.clone();
    let pause_task = tokio::spawn(async move { pause_all(&store, pause_scm.as_ref(), None).await });
    // Let the Pause reach the gate lock (it cannot pass the in-flight enable).
    tokio::task::yield_now().await;
    scm.release.add_permits(1);
    let _ = approve_task.await.unwrap();
    pause_task.await.unwrap().unwrap();

    // Whatever the ordering was, Pause wins: nothing may be armed afterwards.
    let after = fix.store.pr_gate(&gate.id).unwrap();
    assert!(!after.auto_merge_armed, "{after:?}");
    assert_eq!(after.status, PrGateStatus::Paused);
    assert_eq!(
        fix.store.pr_gate_remote_intent(&gate.id).unwrap(),
        None,
        "a confirmed disarm leaves no pending intent"
    );
    // The enable either finished before the disarm or never reached GitHub;
    // an enable completing after the disarm would arm a paused PR.
    assert_eq!(scm.ops(), vec!["enable", "disable"], "{:?}", scm.ops());
    assert!(!*scm.state.enabled.lock().unwrap());
}

/// Pauses the whole host from inside the review loop, so the Pause lands
/// after the gate was created and opened and before the arm transaction runs:
/// `pause_all` reads the armed gates while this gate is not armed yet. The
/// test pins the outcome for that interleaving (nothing is armed, GitHub is
/// never called, no gate is left for a Pause snapshot to miss). The
/// transaction-level guarantee itself is pinned by
/// `pr_gate_auto_merge_ledger_and_pause_flag_persist_across_reopen`, which
/// fails if the pause check leaves `arm_auto_merge`'s write transaction.
struct PausingReviewer {
    store: Store,
    scm: Arc<RacingScm>,
    paused: AtomicBool,
}

impl ReviewerExecutor for PausingReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome>> {
        assert!(req.worktree_path.exists());
        let paused = self.paused.swap(true, Ordering::SeqCst);
        let store = self.store.clone();
        let scm = self.scm.clone();
        Box::pin(async move {
            if !paused {
                // The real Pause path, on the real ledger.
                pause_all(&store, scm.as_ref(), Some("interleaved".into()))
                    .await
                    .unwrap();
            }
            Ok(ReviewOutcome {
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.into(),
            })
        })
    }
}

/// A GitHub stand-in whose PR read fails, so the approval cannot be checked.
struct UnreadableStateScm {
    inner: Arc<RacingScm>,
}

impl ScmClient for UnreadableStateScm {
    fn candidate_ci<'a>(
        &'a self,
        repo: &'a str,
        base: &'a str,
        head: &'a str,
    ) -> BoxFuture<'a, std::result::Result<crate::scm::CandidateCi, ScmError>> {
        self.inner.candidate_ci(repo, base, head)
    }
    fn preflight_repo<'a>(
        &'a self,
        repo: &'a str,
        base: &'a str,
        policy: polyclave_proto::ScmPolicy,
    ) -> BoxFuture<'a, std::result::Result<PreflightReport, ScmError>> {
        self.inner.preflight_repo(repo, base, policy)
    }
    fn open_or_find_pr<'a>(
        &'a self,
        req: OpenPrRequest,
    ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
        self.inner.open_or_find_pr(req)
    }
    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
        self.inner.submit_review(req)
    }
    fn enable_auto_merge<'a>(
        &'a self,
        node: &'a str,
        head: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.inner.enable_auto_merge(node, head)
    }
    fn disable_auto_merge<'a>(
        &'a self,
        node: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.inner.disable_auto_merge(node)
    }
    fn merge_pull_request<'a>(
        &'a self,
        node: &'a str,
        head: &'a str,
    ) -> BoxFuture<'a, std::result::Result<crate::scm::MergeReceipt, ScmError>> {
        self.inner.merge_pull_request(node, head)
    }
    fn get_pr_state<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
    ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
        Box::pin(async { Err(ScmError::Transport { op: "get_pr_state" }) })
    }
    fn list_pr_checks_and_comments<'a>(
        &'a self,
        repo: &'a str,
        pr: u64,
        head: &'a str,
    ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
        self.inner.list_pr_checks_and_comments(repo, pr, head)
    }
}

#[tokio::test]
async fn an_approval_that_cannot_be_checked_leaves_the_gate_approvable_again() {
    let fix = setup_git_and_store();
    let race = RacingScm::new(EnableAnswer::Armed);
    let mut deps = arming_deps(&fix, race.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/unchecked");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();

    // GitHub cannot be read when human approval arrives, so nothing is approved and nothing is armed...
    deps.scm = Arc::new(UnreadableStateScm {
        inner: race.clone(),
    });
    assert!(approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
        .await
        .is_err());
    let after = fix.store.pr_gate(&gate.id).unwrap();
    assert_eq!(after.status, PrGateStatus::AwaitingHumanApproval);
    assert!(!after.auto_merge_armed);
    // ...and the gate is still approvable once GitHub answers again.
    let mut deps = deps.clone();
    race.set_head(&fix.good_head_sha);
    race.release.add_permits(1);
    deps.scm = race.clone();
    let armed = approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
        .await
        .unwrap();
    assert_eq!(armed.status, PrGateStatus::AutoMergeArmed);
}

#[tokio::test]
async fn a_pause_between_approval_and_arming_never_reaches_github() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: Arc::new(PausingReviewer {
            store: fix.store.clone(),
            scm: scm.clone(),
            paused: AtomicBool::new(false),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/pause-race");
    request.hub_session_id = Some("hub".into());

    let gate = run_pr_gate(&deps, request).await.unwrap();
    // The pause landed while the gate was approved but not yet armed: the arm
    // transaction refuses, so GitHub is never told to enable auto-merge.
    assert_eq!(gate.status, PrGateStatus::Paused, "{gate:?}");
    assert!(!gate.auto_merge_armed, "{gate:?}");
    assert!(scm.ops().is_empty(), "no remote operation: {:?}", scm.ops());
    assert!(!*scm.state.enabled.lock().unwrap());
    // Nothing for a Pause snapshot to miss: no gate is left armed.
    assert!(fix.store.armed_pr_gates().unwrap().is_empty());
    assert_eq!(fix.store.pr_gate_remote_intent(&gate.id).unwrap(), None);
    // A pause inside review now prevents the first publication as well.
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(gate.pr_number.is_none());
    assert!(scm.state.reviews.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_lost_disarm_answer_leaves_the_gate_armed_and_still_settles_the_others() {
    let fix = setup_git_and_store();
    fix.store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w2','w2','worker','repo','p','gpt-5','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                 VALUES('run2','t1','hub','w2','req2','repo','codex','gpt-5','do 2','origin','main','base','done','now','now');",
            )?;
            Ok(())
        })
        .unwrap();
    let mut gates = Vec::new();
    for (run_id, slug) in [("run1", "org/repo"), ("run2", "org/other")] {
        let gate = fix
            .store
            .create_pr_gate(NewPrGate {
                run_id: run_id.into(),
                repo_slug: slug.into(),
                branch: format!("feat/{}", slug.replace('/', "-")),
                base_sha: fix.base_sha.clone(),
                head_sha: fix.good_head_sha.clone(),
                touched_paths: vec!["src/**".into()],
            })
            .unwrap();
        fix.store
            .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
            .unwrap();
        fix.store
            .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
            .unwrap();
        let armed = fix
            .store
            .arm_auto_merge(&gate.id, &fix.good_head_sha)
            .unwrap()
            .unwrap();
        gates.push(armed.id);
    }
    let scm = RacingScm::new(EnableAnswer::Armed);
    *scm.state.enabled.lock().unwrap() = true;
    scm.state.lose_disable.store(true, Ordering::SeqCst);
    fix.store.set_pause(true, Some("restart".into())).unwrap();

    // The disarm answer is lost for every gate: none may be reported settled,
    // every gate keeps its armed bit, and the loop still finishes.
    assert_eq!(
        reconcile_auto_merge(&fix.store, scm.as_ref())
            .await
            .unwrap(),
        0
    );
    for gate in &gates {
        let kept = fix.store.pr_gate(gate).unwrap();
        assert!(kept.auto_merge_armed, "{kept:?}");
        assert_eq!(
            fix.store.pr_gate_remote_intent(gate).unwrap().as_deref(),
            Some("disable")
        );
    }
    let notices: Vec<String> = fix
        .store
        .hub_messages("hub")
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(
        notices
            .iter()
            .filter(|n| n.contains("could not be revoked"))
            .count(),
        2,
        "{notices:?}"
    );

    // A later confirmed disarm settles both gates.
    scm.state.lose_disable.store(false, Ordering::SeqCst);
    assert_eq!(
        reconcile_auto_merge(&fix.store, scm.as_ref())
            .await
            .unwrap(),
        2
    );
    assert!(fix.store.armed_pr_gates().unwrap().is_empty());
}

#[tokio::test]
async fn one_gate_github_cannot_answer_for_does_not_stop_the_others_reconciling() {
    let fix = setup_git_and_store();
    fix.store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('w2','w2','worker','repo','p','gpt-5','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                 VALUES('run2','t1','hub','w2','req2','repo','codex','gpt-5','do 2','origin','main','base','done','now','now');",
            )?;
            Ok(())
        })
        .unwrap();
    // Two armed gates in different repositories; GitHub 404s the first.
    let mut gates = Vec::new();
    for (run_id, slug) in [("run1", "org/repo"), ("run2", "org/other")] {
        let gate = fix
            .store
            .create_pr_gate(NewPrGate {
                run_id: run_id.into(),
                repo_slug: slug.into(),
                branch: format!("feat/{}", slug.replace('/', "-")),
                base_sha: fix.base_sha.clone(),
                head_sha: fix.good_head_sha.clone(),
                touched_paths: vec!["src/**".into()],
            })
            .unwrap();
        fix.store
            .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
            .unwrap();
        fix.store
            .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
            .unwrap();
        let armed = fix
            .store
            .arm_auto_merge(&gate.id, &fix.good_head_sha)
            .unwrap()
            .unwrap();
        gates.push(armed.id);
    }
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.state.unreadable.lock().unwrap().push("org/repo".into());
    fix.store.set_pause(true, Some("restart".into())).unwrap();

    // The unreadable gate stays armed and does not block the other one.
    assert_eq!(
        reconcile_auto_merge(&fix.store, scm.as_ref())
            .await
            .unwrap(),
        1
    );
    let unreadable = fix.store.pr_gate(&gates[0]).unwrap();
    assert!(unreadable.auto_merge_armed, "{unreadable:?}");
    let settled = fix.store.pr_gate(&gates[1]).unwrap();
    assert!(!settled.auto_merge_armed, "{settled:?}");
    assert_eq!(settled.status, PrGateStatus::Paused);
    let notices: Vec<String> = fix
        .store
        .hub_messages("hub")
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(
        notices
            .iter()
            .any(|n| n.contains("could not be reconciled")),
        "{notices:?}"
    );
}

#[tokio::test]
async fn a_lost_enable_answer_stays_armed_and_startup_reconciliation_settles_it() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Unknown);
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/lost");
    request.hub_session_id = Some("hub".into());
    scm.set_head(&fix.good_head_sha);
    scm.release.add_permits(1);
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert!(human_approve(&deps, &gate, Some("hub")).await.is_err());

    // No answer: the ledger must not claim the PR is disarmed.
    let gate_id = fix.store.list_pr_gates().unwrap()[0].id.clone();
    let lost = fix.store.pr_gate(&gate_id).unwrap();
    assert!(lost.auto_merge_armed, "{lost:?}");
    assert_eq!(
        fix.store
            .pr_gate_remote_intent(&gate_id)
            .unwrap()
            .as_deref(),
        Some("enable")
    );
    let notices: Vec<String> = fix
        .store
        .hub_messages("hub")
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(
        notices.iter().any(|n| n.contains("could not be confirmed")),
        "{notices:?}"
    );

    // A definite refusal is different: GitHub answered, so the ledger may
    // leave the armed state without help from reconciliation.
    let refused_fix = setup_git_and_store();
    let refused = RacingScm::new(EnableAnswer::Refused);
    refused.set_head(&refused_fix.good_head_sha);
    let refused_deps = arming_deps(&refused_fix, refused.clone()).await;
    refused.release.add_permits(1);
    let pending = run_pr_gate(
        &refused_deps,
        range_request(&refused_fix, &refused_fix.good_head_sha, "feat/refused"),
    )
    .await
    .unwrap();
    assert!(human_approve(&refused_deps, &pending, None).await.is_err());
    let refused_gate = refused_fix.store.pr_gate(&pending.id).unwrap();
    assert!(!refused_gate.auto_merge_armed, "{refused_gate:?}");
    assert_eq!(
        refused_fix
            .store
            .pr_gate_remote_intent(&refused_gate.id)
            .unwrap(),
        None
    );

    // Startup reconciliation while paused: the enable did reach GitHub, so it
    // is revoked and the ledger settles on Paused.
    *scm.state.enabled.lock().unwrap() = true;
    fix.store.set_pause(true, Some("restart".into())).unwrap();
    assert_eq!(
        reconcile_auto_merge(&fix.store, scm.as_ref())
            .await
            .unwrap(),
        1
    );
    let settled = fix.store.pr_gate(&gate_id).unwrap();
    assert!(!settled.auto_merge_armed, "{settled:?}");
    assert_eq!(settled.status, PrGateStatus::Paused);
    assert!(scm.ops().contains(&"disable"), "{:?}", scm.ops());

    // The same gate again, this time not paused and never armed remotely:
    // the ledger follows GitHub instead of guessing.
    fix.store.set_pause(false, None).unwrap();
    let approved = fix
        .store
        .set_pr_gate_status(&gate_id, PrGateStatus::Approved)
        .unwrap();
    let gate = fix
        .store
        .arm_auto_merge(&gate_id, &approved.head_sha)
        .unwrap()
        .unwrap();
    assert!(gate.auto_merge_armed);
    *scm.state.enabled.lock().unwrap() = false;
    assert_eq!(
        reconcile_auto_merge(&fix.store, scm.as_ref())
            .await
            .unwrap(),
        1
    );
    let tracked = fix.store.pr_gate(&gate_id).unwrap();
    assert!(!tracked.auto_merge_armed, "{tracked:?}");
    assert_eq!(tracked.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(fix.store.pr_gate_remote_intent(&gate_id).unwrap(), None);
}

#[tokio::test]
async fn an_empty_reviewed_range_is_refused_before_any_push() {
    let fix = setup_git_and_store();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    // The verified head is the reviewed base itself: there is no range.
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/empty");
    request.head_sha = request.base_sha.clone();
    assert!(matches!(
        run_pr_gate(&deps, request).await.unwrap_err(),
        Error::Policy
    ));
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(fix.store.list_pr_gates().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn a_remote_base_branch_off_the_reviewed_range_is_refused_before_any_push() {
    let fix = setup_git_and_store();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let pusher = Arc::new(MovedBasePusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/moved-base");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.pr_number, None);
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    let notices: Vec<String> = fix
        .store
        .hub_messages("hub")
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(
        notices
            .iter()
            .any(|n| n.contains("no longer contains the reviewed base")),
        "{notices:?}"
    );
    server.abort();
}

#[tokio::test]
async fn git_pusher_requires_the_remote_base_branch_to_hold_the_reviewed_baseline() {
    let fix = setup_git_and_store();
    let github = fix._dir.path().join("github");
    let remote = github.join("org/repo.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(
        fix._dir.path(),
        &["init", "--bare", "--template=", remote.to_str().unwrap()],
    );
    let work = fix._dir.path().join("work");
    let pusher = GitMirrorPusher::with_local_base(&github);
    let target = PublishTarget::for_tests("org/repo");
    let base = fix.base_sha.as_str();

    // No base branch on the remote yet: the PR could not even be opened.
    assert!(matches!(
        pusher
            .confirm_review_base(&target, &fix.mirror, "main", base)
            .await,
        Err(Error::Policy)
    ));

    // The remote base branch contains the reviewed baseline.
    git(
        &work,
        &[
            "push",
            remote.to_str().unwrap(),
            &format!("{base}:refs/heads/main"),
        ],
    );
    pusher
        .confirm_review_base(&target, &fix.mirror, "main", base)
        .await
        .unwrap();

    // An unrelated history rewritten on top of the base branch no longer
    // contains it, so the reviewed range is not the PR's range.
    let unrelated = fix._dir.path().join("unrelated");
    std::fs::create_dir_all(&unrelated).unwrap();
    git(&unrelated, &["init", "-b", "other", "--template="]);
    git(&unrelated, &["config", "user.name", "Other"]);
    git(
        &unrelated,
        &["config", "user.email", "other@example.invalid"],
    );
    std::fs::write(unrelated.join("README.md"), "rewritten\n").unwrap();
    git(&unrelated, &["add", "."]);
    git(&unrelated, &["commit", "-m", "unrelated root"]);
    let rewritten = git(&unrelated, &["rev-parse", "HEAD"]);
    git(
        &unrelated,
        &[
            "push",
            "-f",
            remote.to_str().unwrap(),
            &format!("{rewritten}:refs/heads/main"),
        ],
    );
    assert!(matches!(
        pusher
            .confirm_review_base(&target, &fix.mirror, "main", base)
            .await,
        Err(Error::Policy)
    ));
    // The gate can still publish after the base is restored.
    git(
        &work,
        &[
            "push",
            "-f",
            remote.to_str().unwrap(),
            &format!("{base}:refs/heads/main"),
        ],
    );
    pusher
        .confirm_review_base(&target, &fix.mirror, "main", base)
        .await
        .unwrap();
    // A malformed baseline is refused without touching the remote.
    assert!(pusher
        .confirm_review_base(&target, &fix.mirror, "main", "deadbeef")
        .await
        .is_err());
}

#[tokio::test]
async fn git_pusher_pushes_exact_sha_with_lease_and_confirms_remote_tip() {
    let fix = setup_git_and_store();
    let github = fix._dir.path().join("github");
    let remote = github.join("org/repo.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(
        fix._dir.path(),
        &["init", "--bare", "--template=", remote.to_str().unwrap()],
    );
    let pusher = GitMirrorPusher::with_local_base(&github);
    let target = PublishTarget::for_tests("org/repo");
    let tip = |branch: &str| git(&remote, &["rev-parse", &format!("refs/heads/{branch}")]);

    // First push: the branch is absent, so the lease is "must not exist".
    pusher
        .push_verified_sha(&target, &fix.mirror, &fix.good_head_sha, "feat/x", None)
        .await
        .unwrap();
    assert_eq!(tip("feat/x"), fix.good_head_sha);
    // Nothing else was published from the mirror.
    let refs = git(&remote, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs, "refs/heads/feat/x");

    // Re-pushing the same SHA is a no-op that still confirms the tip.
    pusher
        .push_verified_sha(&target, &fix.mirror, &fix.good_head_sha, "feat/x", None)
        .await
        .unwrap();

    // A revise round leases on the SHA it pushed last; a stale lease is refused
    // and leaves the remote untouched.
    let stale = pusher
        .push_verified_sha(
            &target,
            &fix.mirror,
            &fix.bad_head_sha_2,
            "feat/x",
            Some(fix.bad_head_sha_1.as_str()),
        )
        .await;
    assert!(stale.is_err());
    assert_eq!(tip("feat/x"), fix.good_head_sha);

    // With the right lease a non-fast-forward revise head is published exactly.
    pusher
        .push_verified_sha(
            &target,
            &fix.mirror,
            &fix.bad_head_sha_2,
            "feat/x",
            Some(fix.good_head_sha.as_str()),
        )
        .await
        .unwrap();
    assert_eq!(tip("feat/x"), fix.bad_head_sha_2);

    // Abbreviated SHAs, unknown commits and bad branch names are refused.
    assert!(pusher
        .push_verified_sha(
            &target,
            &fix.mirror,
            &fix.good_head_sha[..12],
            "feat/y",
            None
        )
        .await
        .is_err());
    assert!(pusher
        .push_verified_sha(&target, &fix.mirror, &"a".repeat(40), "feat/y", None)
        .await
        .is_err());
    assert!(pusher
        .push_verified_sha(&target, &fix.mirror, &fix.good_head_sha, "bad..name", None)
        .await
        .is_err());
    assert!(git(&remote, &["for-each-ref", "--format=%(refname)"]) == "refs/heads/feat/x");
}

#[tokio::test]
async fn git_pusher_never_overwrites_a_branch_it_did_not_create() {
    let fix = setup_git_and_store();
    let github = fix._dir.path().join("github");
    let remote = github.join("org/repo.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(
        fix._dir.path(),
        &["init", "--bare", "--template=", remote.to_str().unwrap()],
    );
    let pusher = GitMirrorPusher::with_local_base(&github);
    let target = PublishTarget::for_tests("org/repo");
    let tip = |branch: &str| git(&remote, &["rev-parse", &format!("refs/heads/{branch}")]);

    // Another Run (or a person) already owns `feat/x` at a different commit.
    pusher
        .push_verified_sha(&target, &fix.mirror, &fix.bad_head_sha_1, "feat/x", None)
        .await
        .unwrap();
    assert_eq!(tip("feat/x"), fix.bad_head_sha_1);

    // A first push of a different SHA is refused, and the branch is untouched:
    // a lease read from the remote just before the push would have allowed it.
    let refused = pusher
        .push_verified_sha(&target, &fix.mirror, &fix.good_head_sha, "feat/x", None)
        .await;
    assert!(matches!(refused, Err(Error::Publish)));
    assert_eq!(tip("feat/x"), fix.bad_head_sha_1);

    // The branch owner may still publish that exact SHA, so a rerun of the
    // same gate after a crash is not blocked.
    pusher
        .push_verified_sha(&target, &fix.mirror, &fix.bad_head_sha_1, "feat/x", None)
        .await
        .unwrap();
    assert_eq!(tip("feat/x"), fix.bad_head_sha_1);
    assert_eq!(
        git(&remote, &["for-each-ref", "--format=%(refname)"]),
        "refs/heads/feat/x"
    );
}

#[tokio::test]
async fn gate_pushes_the_verified_head_sha_not_a_side_ref() {
    let fix = setup_git_and_store();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let gate = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: None,
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/sha".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            pr_title: "feat: sha".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap();
    let gate = human_approve(&deps, &gate, None).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AutoMergeArmed);
    assert_eq!(
        *pusher.pushed.lock().unwrap(),
        vec![(fix.good_head_sha.clone(), "feat/sha".to_owned())]
    );
    assert_eq!(
        gh.enable_auto_merge_calls.lock().unwrap()[0].1,
        fix.good_head_sha
    );
    server.abort();
}

/// A revise turn that ends with only an observed (unverified) tip: the host
/// executor reports no R1-verified result.
struct UnverifiedRevise {
    revisions: AtomicUsize,
}
impl WorkerReviseExecutor for UnverifiedRevise {
    fn bounce_scope_violation<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _violations: &'a [String],
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { Err(Error::Policy) })
    }
    fn revise_pr<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _review_comments: &'a str,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            self.revisions.fetch_add(1, Ordering::SeqCst);
            Err(Error::Policy)
        })
    }
}

#[tokio::test]
async fn unverified_revise_result_escalates_instead_of_reaching_review() {
    let fix = setup_git_and_store();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    // Only one verdict: a second review would panic on the empty queue.
    let reviewer = Arc::new(MockReviewer {
        verdicts: Mutex::new(vec![ReviewVerdict::Revise]),
        seen_worktrees: Mutex::new(Vec::new()),
    });
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let revise = Arc::new(UnverifiedRevise {
        revisions: AtomicUsize::new(0),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: reviewer.clone(),
        worker_revise: Some(revise.clone()),
        pusher: pusher.clone(),
        check_runner: None,
    };
    let gate = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: Some("hub".into()),
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/revise".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            pr_title: "feat: revise".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(!gate.auto_merge_armed);
    assert_eq!(gate.head_sha, fix.good_head_sha);
    assert_eq!(revise.revisions.load(Ordering::SeqCst), 1);
    // Reviewed once (the verified head), never the revise output.
    assert_eq!(reviewer.seen_worktrees.lock().unwrap().len(), 1);
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(gate.pr_number.is_none());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn per_run_revision_must_extend_the_last_published_head_not_just_its_base() {
    for case in ["fork", "advance", "repeat"] {
        let fix = setup_git_and_store();
        let work = fix._dir.path().join("work");
        let next = match case {
            "advance" => extend_good_head(&fix, "src/revised.rs", "pub fn revised() {}"),
            "repeat" => fix.good_head_sha.clone(),
            _ => {
                // In scope and based on the same reviewed base, but discards
                // the first published commit. A matching lease alone allows it.
                git(&work, &["checkout", "-b", "sibling", &fix.base_sha]);
                std::fs::write(work.join("src/side.rs"), "pub fn side() {}").unwrap();
                git(&work, &["add", "src/side.rs"]);
                git(&work, &["commit", "-m", "sibling"]);
                git(
                    &work,
                    &[
                        "push",
                        fix.mirror.to_str().unwrap(),
                        "HEAD:refs/heads/sibling",
                    ],
                );
                git(&work, &["rev-parse", "HEAD"])
            }
        };
        let github = fix._dir.path().join("github");
        let remote = github.join("org/repo.git");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "--template="]);
        git(
            &work,
            &[
                "push",
                remote.to_str().unwrap(),
                &format!("{}:refs/heads/main", fix.base_sha),
            ],
        );
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&fix.good_head_sha);
        *scm.state.head_from.lock().unwrap() =
            Some((remote.clone(), "refs/heads/feat/revise".into()));
        *scm.state.enabled.lock().unwrap() = true;
        let mut deps = arming_deps(&fix, scm.clone()).await;
        deps.pusher = Arc::new(GitMirrorPusher::with_local_base(&github));
        deps.reviewer = Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Revise, ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        });
        deps.worker_revise = Some(Arc::new(MockRevise {
            next_sha: next.clone(),
            bounces: AtomicUsize::new(0),
        }));
        let mut req = range_request(&fix, &fix.good_head_sha, "feat/revise");
        req.hub_session_id = Some("hub".into());
        let gate = run_pr_gate(&deps, req).await.unwrap();
        if case == "fork" {
            assert!(git(&remote, &["show-ref"])
                .lines()
                .all(|line| !line.ends_with("refs/heads/feat/revise")));
            assert_eq!(gate.status, PrGateStatus::Escalated);
            assert_eq!(gate.reviews.len(), 1);
            assert_eq!(gate.head_sha, fix.good_head_sha);
            assert!(fix
                .store
                .hub_messages("hub")
                .unwrap()
                .iter()
                .any(|m| m.text.contains("fast-forward")));
        } else {
            let tip = git(&remote, &["rev-parse", "refs/heads/feat/revise"]);
            assert_eq!(tip, next);
            assert_eq!(gate.head_sha, tip);
            assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
            assert_eq!(gate.reviews.len(), 2);
        }
        assert!(scm.ops().is_empty(), "{case}");
    }
}

#[tokio::test]
async fn repeat_revision_still_checks_the_remote_tip_without_disarming() {
    let fix = setup_git_and_store();
    let scm = RacingScm::new(EnableAnswer::Armed);
    *scm.state.enabled.lock().unwrap() = true;
    let pusher = Arc::new(RefusingPusher);
    let mut deps = arming_deps(&fix, scm.clone()).await;
    deps.pusher = pusher;
    deps.reviewer = Arc::new(MockReviewer {
        verdicts: Mutex::new(vec![ReviewVerdict::Revise, ReviewVerdict::Approve]),
        seen_worktrees: Mutex::new(Vec::new()),
    });
    deps.worker_revise = Some(Arc::new(MockRevise {
        next_sha: fix.good_head_sha.clone(),
        bounces: AtomicUsize::new(0),
    }));
    let gate = run_pr_gate(&deps, range_request(&fix, &fix.good_head_sha, "feat/retry"))
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.head_sha, fix.good_head_sha);
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn a_branch_that_moved_under_a_revise_escalates_instead_of_being_forced() {
    let fix = setup_git_and_store();
    // An in-scope revision: another commit touching src/lib.rs.
    let revised = {
        let work = fix._dir.path().join("work");
        git(&work, &["checkout", "main"]);
        std::fs::write(work.join("src/lib.rs"), "pub fn base() -> i32 { 2 }\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-m", "revised"]);
        let sha = git(&work, &["rev-parse", "HEAD"]);
        git(
            &work,
            &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/main"],
        );
        sha
    };
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Revise, ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: revised.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: Arc::new(RefusingPusher),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/moved");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    // Both local candidates are accounted for, but the first (and only)
    // remote push must still refuse an occupied destination.
    assert_eq!(gate.reviews.len(), 2);
    assert_eq!(gate.reviews[0].reviewed_sha, fix.good_head_sha);
    assert_eq!(gate.reviews[1].reviewed_sha, revised);
    assert_eq!(gate.head_sha, revised);
    assert!(gate.pr_number.is_none());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    assert!(
        fix.store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .any(|m| m.text.contains("the branch moved")),
        "a moved branch must reach the Hub"
    );
    server.abort();
}

#[tokio::test]
async fn out_of_scope_revise_escalates_with_a_hub_notice_and_pushes_nothing() {
    let fix = setup_git_and_store();
    // A commit off the base that touches README.md, outside `src/**`.
    let out_of_scope = fix.bad_head_sha_1.clone();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let reviewer = Arc::new(MockReviewer {
        verdicts: Mutex::new(vec![ReviewVerdict::Revise]),
        seen_worktrees: Mutex::new(Vec::new()),
    });
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer,
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: out_of_scope.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: pusher.clone(),
        check_runner: None,
    };
    let gate = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: Some("hub".into()),
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/scope".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            pr_title: "feat: scope".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    // Neither the rejected original nor its out-of-scope revision may be published.
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(gate.pr_number.is_none());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert_eq!(gate.head_sha, fix.good_head_sha);
    assert!(!gate.scope_violations.is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    // The human is told, like every other escalation on this path.
    assert!(
        fix.store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .any(|m| m.text.contains("outside the Run's mandate")),
        "a revise scope violation must reach the Hub"
    );
    server.abort();
}

#[tokio::test]
async fn unverified_scope_bounce_result_escalates_without_push() {
    let fix = setup_git_and_store();
    let (base_url, _gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: Some(Arc::new(UnverifiedRevise {
            revisions: AtomicUsize::new(0),
        })),
        pusher: pusher.clone(),
        check_runner: None,
    };
    let gate = run_pr_gate(
        &deps,
        RunPrGateRequest {
            kind: PrGateKind::PerRun,
            scm_policy: ScmPolicy::Strict,
            merger_login: None,
            review_mode: None,
            max_revise_rounds: None,
            run_id: "run1".into(),
            hub_session_id: None,
            repo_cwd: None,
            cargo_target_dir: None,
            mirror_path: fix.mirror.clone(),
            repo_slug: "org/repo".into(),
            branch: "feat/bounce".into(),
            base_branch: "main".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.bad_head_sha_1.clone(),
            pr_title: "feat: bounce".into(),
            pr_body: "body".into(),
            touched_paths: vec!["src/**".into()],
            is_high_risk: false,
            reviewers: vec![ReviewerSpec {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
            }],
            work_list: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(pusher.pushed.lock().unwrap().is_empty());
    server.abort();
}

/// Adds one commit on top of the good head (writing `file`) and publishes it
/// to the mirror's `main`, so `base..new` spans two commits.
fn extend_good_head(fix: &GitFixture, file: &str, contents: &str) -> String {
    let work = fix._dir.path().join("work");
    git(&work, &["checkout", "main"]);
    std::fs::write(work.join(file), contents).unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "second"]);
    let sha = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/main"],
    );
    sha
}

struct RangeReviewer {
    seen: Mutex<Vec<(ReviewWorktreeRequest, ReviewPlan)>>,
}
impl ReviewerExecutor for RangeReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async move {
            let diff = review_plan(&req.worktree_path, &req.base_sha, &req.head_sha)?;
            self.seen.lock().unwrap().push((req, diff));
            Ok(ReviewOutcome {
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.to_owned(),
            })
        })
    }
}

fn range_request(fix: &GitFixture, head: &str, branch: &str) -> RunPrGateRequest {
    RunPrGateRequest {
        kind: PrGateKind::PerRun,
        scm_policy: ScmPolicy::Strict,
        merger_login: None,
        review_mode: None,
        max_revise_rounds: None,
        run_id: "run1".into(),
        hub_session_id: None,
        repo_cwd: None,
        cargo_target_dir: None,
        mirror_path: fix.mirror.clone(),
        repo_slug: "org/repo".into(),
        branch: branch.into(),
        base_branch: "main".into(),
        base_sha: fix.base_sha.clone(),
        head_sha: head.to_owned(),
        pr_title: "feat: range".into(),
        pr_body: "body".into(),
        touched_paths: vec!["src/**".into()],
        is_high_risk: false,
        reviewers: vec![ReviewerSpec {
            reasoning_effort: None,
            vendor: Vendor::Claude,
            model: "claude-sonnet-4-6".into(),
        }],
        work_list: None,
    }
}

#[test]
fn review_plan_rejects_empty_file_patch() {
    assert!(matches!(checked_review_patch(""), Err(Error::Policy)));
}

#[test]
fn review_coverage_rejects_a_dropped_path() {
    let plan = ReviewPlan {
        commits: String::new(),
        stat: String::new(),
        files: vec![ReviewFile {
            path: "missing".into(),
            excluded: None,
        }],
        chunks: vec![],
        too_large: false,
    };
    assert!(matches!(
        coverage(&plan, "base", "head"),
        Err(Error::ReviewCoverage)
    ));
}

#[test]
fn empty_seat_outcomes_are_not_an_approval() {
    assert!(matches!(
        aggregate_review_outcomes(Vec::new(), 0),
        Err(Error::ReviewCoverage)
    ));
}

#[tokio::test]
async fn excluded_only_ranges_require_human_review_unless_off() {
    for off in [false, true] {
        let fix = setup_git_and_store();
        let work = fix._dir.path().join("work");
        git(&work, &["checkout", "-b", "lock-only", &fix.base_sha]);
        std::fs::write(work.join("src/Cargo.lock"), "lock data").unwrap();
        git(&work, &["add", "src/Cargo.lock"]);
        git(&work, &["commit", "-m", "lock only"]);
        let head = git(&work, &["rev-parse", "HEAD"]);
        git(
            &work,
            &[
                "push",
                fix.mirror.to_str().unwrap(),
                "HEAD:refs/heads/lock-only",
            ],
        );
        assert!(review_plan(&fix.mirror, &fix.base_sha, &head)
            .unwrap()
            .chunks
            .is_empty());
        let (base_url, gh, _, server) = spawn_fake_github(fix.store.clone()).await;
        let scm = Arc::new(
            GitHubScmClient::new(
                GitHubConfig::new(
                    SecretToken::new("bot-tok"),
                    Some(SecretToken::new("rev-tok")),
                )
                .with_base_urls(&base_url, format!("{base_url}/graphql")),
            )
            .unwrap(),
        );
        let pusher = Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        });
        let reviewer = Arc::new(RangeReviewer {
            seen: Mutex::new(Vec::new()),
        });
        let deps = PrGateDeps {
            store: fix.store.clone(),
            scm,
            reviewer: reviewer.clone(),
            worker_revise: None,
            pusher: pusher.clone(),
            check_runner: None,
        };
        let mut request = range_request(&fix, &head, "feat/lock");
        request.hub_session_id = Some("hub".into());
        request.reviewers.push(ReviewerSpec {
            vendor: Vendor::Agy,
            model: "gemini-4-hydrogen-medium".into(),
            reasoning_effort: None,
        });
        if off {
            authorize_review_off(&fix, request.scm_policy);
            request.review_mode = Some(ReviewMode::Off);
        }
        let gate = run_pr_gate(&deps, request).await.unwrap();
        assert_eq!(
            gate.status,
            if off {
                PrGateStatus::AwaitingHumanApproval
            } else {
                PrGateStatus::Escalated
            }
        );
        assert_eq!(pusher.pushed.lock().unwrap().len(), usize::from(off));
        assert!(gate.reviews.is_empty());
        assert!(reviewer.seen.lock().unwrap().is_empty());
        assert!(gh.submitted_reviews.lock().unwrap().is_empty());
        if !off {
            assert_eq!(gate.pr_number, None);
            assert!(fix.store.hub_messages("hub").unwrap().iter().any(|m| m.text.contains("every changed file is excluded from review text (lockfile, generated or binary); a human must review it")));
        }
        server.abort();
    }
}

#[tokio::test]
async fn dropped_path_in_plan_escalates_through_gate_loop() {
    let fix = setup_git_and_store();
    std::fs::create_dir_all(fix._dir.path().join("work/src/back (part 1")).unwrap();
    let head = extend_good_head(&fix, "src/back (part 1/2)", "text\n");
    let plan = review_plan(&fix.mirror, &fix.base_sha, &head).unwrap();
    assert!(matches!(
        coverage(&plan, &fix.base_sha, &head),
        Err(Error::ReviewCoverage)
    ));
    let (base_url, gh, _, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(RangeReviewer {
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut request = range_request(&fix, &head, "feat/dropped");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(gate.reviews.is_empty());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(fix.store.hub_messages("hub").unwrap().iter().any(|m| m
        .text
        .contains("Review plan does not cover every changed file")));
    server.abort();
}

#[tokio::test]
async fn chunk_verdicts_are_aggregated_into_one_seat_review() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/large.rs", &"line of review text\n".repeat(6000));
    let (base_url, _, _, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let count = review_plan(&fix.mirror, &fix.base_sha, &head)
        .unwrap()
        .chunks
        .len();
    let mut verdicts = vec![ReviewVerdict::Approve; count];
    verdicts[0] = ReviewVerdict::Revise;
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(verdicts),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let gate = run_pr_gate(&deps, range_request(&fix, &head, "feat/chunks"))
        .await
        .unwrap();
    assert_eq!(gate.reviews.len(), 1);
    assert_eq!(gate.reviews[0].verdict, ReviewVerdict::Revise);
    assert!(gate.reviews[0].comments.contains("### Part 1/"));
    assert_eq!(
        gate.reviews[0].coverage.as_ref().unwrap().chunks.len(),
        count
    );
    server.abort();
}

struct CoverageFailureReviewer;
impl ReviewerExecutor for CoverageFailureReviewer {
    fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(&'a self, _: ReviewWorktreeRequest) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async { Err(Error::ReviewCoverage) })
    }
}

#[tokio::test]
async fn coverage_failure_escalates_without_recording_a_review() {
    let fix = setup_git_and_store();
    let (base_url, _, _, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(CoverageFailureReviewer),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let gate = run_pr_gate(
        &deps,
        range_request(&fix, &fix.good_head_sha, "feat/coverage"),
    )
    .await
    .unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(gate.reviews.is_empty());
    server.abort();
}

#[test]
fn review_plan_multiline_parts_and_generated_filename() {
    let fix = setup_git_and_store();
    let work = fix._dir.path().join("work");
    git(&work, &["checkout", "main"]);
    std::fs::write(work.join("src/generated"), "ordinary file").unwrap();
    std::fs::write(work.join("src/large"), "a long line of text\n".repeat(6500)).unwrap();
    std::fs::write(work.join("src/Cargo.lock"), "excluded").unwrap();
    std::fs::create_dir_all(work.join("src/generated_dir/generated")).unwrap();
    std::fs::write(work.join("src/generated_dir/generated/out"), "excluded").unwrap();
    std::fs::write(work.join("src/binary"), b"\0binary").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "large multiline"]);
    let head = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/main"],
    );
    let plan = review_plan(&fix.mirror, &fix.base_sha, &head).unwrap();
    assert!(plan
        .files
        .iter()
        .any(|f| f.path == "src/generated" && f.excluded.is_none()));
    let labels: Vec<_> = plan
        .chunks
        .iter()
        .flat_map(|c| &c.files)
        .filter(|f| f.starts_with("src/large (part "))
        .collect();
    assert!(labels.len() >= 3);
    for (i, label) in labels.iter().enumerate() {
        assert_eq!(
            **label,
            format!("src/large (part {}/{})", i + 1, labels.len())
        );
    }
    for path in [
        "src/Cargo.lock",
        "src/generated_dir/generated/out",
        "src/binary",
    ] {
        assert!(plan
            .chunks
            .iter()
            .all(|c| !c.files.iter().any(|f| f == path)));
    }
    assert!(coverage(&plan, &fix.base_sha, &head).is_ok());
}

#[cfg(unix)]
#[test]
fn review_plan_rejects_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;
    let fix = setup_git_and_store();
    let work = fix._dir.path().join("work");
    git(&work, &["checkout", "main"]);
    let blob = git(&work, &["hash-object", "-w", "src/lib.rs"]);
    let mut entry = format!("100644,{blob},x").into_bytes();
    entry.push(0xff);
    let status = Command::new("git")
        .arg("-C")
        .arg(&work)
        .args(["update-index", "--add", "--cacheinfo"])
        .arg(std::ffi::OsString::from_vec(entry))
        .status()
        .unwrap();
    assert!(status.success());
    git(&work, &["commit", "-m", "nonutf8"]);
    let head = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/main"],
    );
    assert!(matches!(
        review_plan(&fix.mirror, &fix.base_sha, &head),
        Err(Error::Policy)
    ));
}

#[test]
fn review_plan_chunks_files_and_excludes_generated_lock_and_binary() {
    let fix = setup_git_and_store();
    let work = fix._dir.path().join("work");
    git(&work, &["checkout", "main"]);
    std::fs::create_dir_all(work.join("src/generated")).unwrap();
    std::fs::write(work.join("src/a.rs"), "a".repeat(30_000)).unwrap();
    std::fs::write(work.join("src/b.rs"), "b".repeat(30_000)).unwrap();
    std::fs::write(work.join("src/Cargo.lock"), "lock secret").unwrap();
    std::fs::write(work.join("src/generated/out"), "generated secret").unwrap();
    std::fs::write(work.join("src/binary"), b"\0binary secret").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "review files"]);
    let head = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/main"],
    );
    let plan = review_plan(&fix.mirror, &fix.base_sha, &head).unwrap();
    assert_eq!(plan.chunks.len(), 2);
    for path in ["src/a.rs", "src/b.rs"] {
        assert!(plan
            .chunks
            .iter()
            .any(|c| c.files.iter().any(|f| f == path)));
    }
    for (path, reason) in [
        ("src/Cargo.lock", "lockfile"),
        ("src/generated/out", "generated"),
        ("src/binary", "binary"),
    ] {
        assert!(plan
            .files
            .iter()
            .any(|f| f.path == path && f.excluded == Some(reason)));
    }
    let text = plan
        .chunks
        .iter()
        .map(|c| c.text.as_str())
        .collect::<String>();
    assert!(
        !text.contains("lock secret")
            && !text.contains("generated secret")
            && !text.contains("binary secret")
    );
}

#[test]
fn review_plan_splits_long_utf8_line_without_losing_bytes() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/long.rs", &format!("{}\n", "界".repeat(40_000)));
    let plan = review_plan(&fix.mirror, &fix.base_sha, &head).unwrap();
    let parts: Vec<_> = plan
        .chunks
        .iter()
        .filter(|c| c.files.iter().any(|f| f.starts_with("src/long.rs (part ")))
        .collect();
    assert!(parts.len() >= 3);
    assert!(parts.iter().all(|c| c.text.len() <= REVIEW_CHUNK_BYTES));
    let joined = parts.iter().map(|c| c.text.as_str()).collect::<String>();
    assert!(joined.contains(&"界".repeat(40_000)));
    for (i, chunk) in parts.iter().enumerate() {
        assert!(chunk
            .files
            .contains(&format!("src/long.rs (part {}/{})", i + 1, parts.len())));
    }
    let original = format!("{}\n", "界".repeat(40_000));
    let split = split_review_patch(&original);
    assert!(split.iter().all(|part| part.len() <= REVIEW_CHUNK_BYTES));
    assert_eq!(split.concat(), original);
}

#[tokio::test]
async fn merged_github_gate_reapproval_is_idempotent() {
    for policy in [ScmPolicy::SingleAccount, ScmPolicy::Strict] {
        for off in [false, true] {
            let fix = setup_git_and_store();
            let head = extend_good_head(&fix, "src/parity.rs", "parity");
            let mut req = range_request(&fix, &head, "polyclave/parity");
            req.scm_policy = policy;
            if off {
                authorize_review_off(&fix, req.scm_policy);
                req.review_mode = Some(ReviewMode::Off);
            }
            let scm = RacingScm::new(EnableAnswer::Armed);
            scm.set_head(&head);
            let deps = arming_deps(&fix, scm.clone()).await;
            let gate = run_pr_gate(&deps, req).await.unwrap();
            scm.state.merged.store(true, Ordering::SeqCst);
            scm.state.closed.store(true, Ordering::SeqCst);
            fix.store
                .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
                .unwrap();
            assert_eq!(
                approve_pr_gate(&deps, &gate.id, &head, None)
                    .await
                    .unwrap()
                    .status,
                PrGateStatus::Merged
            );
            assert!(approve_pr_gate(&deps, &gate.id, "wrong", None)
                .await
                .is_err());
            assert!(scm.ops().is_empty());
        }
    }
}

#[tokio::test]
async fn designated_merger_failure_records_detail() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/missing.rs", "missing");
    let mut req = range_request(&fix, &head, "polyclave/missing");
    req.scm_policy = ScmPolicy::DesignatedMerger;
    req.hub_session_id = Some("hub".into());
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = arming_deps(&fix, scm).await;
    assert!(matches!(run_pr_gate(&deps, req).await, Err(Error::Policy)));
    let gates = fix.store.list_pr_gates().unwrap();
    assert_eq!(gates[0].status, PrGateStatus::Failed);
    assert_eq!(
        gates[0].status_detail.as_deref(),
        Some("designated merger login is missing")
    );
}

#[tokio::test]
async fn designated_merger_missing_login_fails_gate() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/missing.rs", "missing");
    let mut req = range_request(&fix, &head, "polyclave/missing");
    req.scm_policy = ScmPolicy::DesignatedMerger;
    req.hub_session_id = Some("hub".into());
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = arming_deps(&fix, scm).await;
    assert!(matches!(run_pr_gate(&deps, req).await, Err(Error::Policy)));
    let gates = fix.store.list_pr_gates().unwrap();
    assert_eq!(gates[0].status, PrGateStatus::Failed);
}

#[tokio::test]
async fn publication_rejects_malformed_private_or_unsourced_drafts_before_push() {
    let fix = setup_git_and_store();
    let head = &fix.good_head_sha;
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(head);
    let mut deps = arming_deps(&fix, scm.clone()).await;
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    deps.pusher = pusher.clone();
    let cases = [
        ("first\nsecond".to_owned(), "notes".to_owned()),
        ("a".repeat(257), "notes".into()),
        ("valid".into(), "a".repeat(65_536)),
        ("valid".into(), "Bearer fake-private-fixture".into()),
        ("valid".into(), "path: /tmp/fixture/secret".into()),
        (
            "valid".into(),
            "[agent-reviewer · other/model · stale]".into(),
        ),
    ];
    for (i, (title, body)) in cases.into_iter().enumerate() {
        let mut req = range_request(&fix, head, &format!("feat/draft-{i}"));
        req.pr_title = title;
        req.pr_body = body;
        let gate = run_pr_gate(&deps, req).await.unwrap();
        assert_eq!(gate.status, PrGateStatus::Escalated, "case {i}");
        assert!(gate.pr_number.is_none());
        assert!(!gate
            .status_detail
            .unwrap_or_default()
            .contains("fake-private-fixture"));
        assert!(pusher.pushed.lock().unwrap().is_empty());
        assert!(scm.state.reviews.lock().unwrap().is_empty());
    }
    let mut req = range_request(&fix, head, "feat/normal");
    req.pr_title = "修正清理边界".into();
    req.pr_body.clear(); // A title-only request still gets the host provenance.
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(pusher.pushed.lock().unwrap().len(), 1);
    assert_eq!(scm.state.reviews.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn publication_checks_admitted_source_before_pushing_a_draft() {
    let fix = setup_git_and_store();
    let head = &fix.good_head_sha;
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(head);
    let mut deps = arming_deps(&fix, scm.clone()).await;
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    deps.pusher = pusher.clone();
    // A valid-looking description cannot be reused for a different candidate.
    let mut req = range_request(&fix, head, "feat/source");
    let (gate, reviewers) = admit_pr_gate(&deps.store, &req).unwrap();
    req.branch = "feat/other".into();
    let wrong_target =
        execute_admitted_pr_gate(&deps, gate.clone(), req.clone(), reviewers.clone()).await;
    assert!(matches!(wrong_target, Err(Error::Policy)));
    req.branch = gate.branch.clone();
    fix.store
        .set_pr_head(&gate.id, &fix.bad_head_sha_1)
        .unwrap();
    let result = execute_admitted_pr_gate(&deps, gate, req, reviewers).await;
    assert!(matches!(result, Err(Error::Policy)));
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(scm.state.reviews.lock().unwrap().is_empty());
}

#[tokio::test]
async fn publication_never_posts_an_unsafe_reviewer_report_or_records_approval() {
    struct FixtureReviewer;
    impl ReviewerExecutor for FixtureReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            Box::pin(async move {
                Ok(ReviewOutcome {
                    comments: format!("{}\n{COMPLETE_REVIEW_REPORT}", req.worktree_path.display()),
                    verdict: ReviewVerdict::Approve,
                })
            })
        }
    }
    let fix = setup_git_and_store();
    let head = &fix.good_head_sha;
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(head);
    let mut deps = arming_deps(&fix, scm.clone()).await;
    deps.reviewer = Arc::new(FixtureReviewer);
    let gate = run_pr_gate(&deps, range_request(&fix, head, "feat/review"))
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(gate.pr_number.is_none());
    assert!(gate.reviews.is_empty());
    assert!(!gate
        .status_detail
        .unwrap_or_default()
        .contains("polyclave-review-"));
    assert!(scm.state.reviews.lock().unwrap().is_empty());
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn single_account_gate_posts_comment_and_merges_only_after_approval() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/single.rs", "single account");
    let mut req = range_request(&fix, &head, "polyclave/single");
    req.scm_policy = ScmPolicy::SingleAccount;
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(!gate.auto_merge_armed);
    let reviews = scm.state.reviews.lock().unwrap().clone();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].event, ReviewEvent::Comment);
    assert!(reviews[0]
        .body
        .starts_with("Polyclave review verdict: approve\n"));
    assert!(!scm.ops().contains(&"enable"));
    let merged = approve_pr_gate(&deps, &gate.id, &head, None).await.unwrap();
    assert_eq!(merged.status, PrGateStatus::Merged);
    assert_eq!(scm.ops(), vec!["merge"]);
}

#[tokio::test]
async fn repository_modes_route_reviewed_low_and_sensitive_paths() {
    for mode in [
        polyclave_proto::MergeMode::Human,
        polyclave_proto::MergeMode::Direct,
        polyclave_proto::MergeMode::ByRisk,
    ] {
        for sensitive in [false, true] {
            let fix = setup_git_and_store();
            let head = extend_good_head(&fix, "src/mode.rs", "mode");
            fix.store
                .set_repo_scm_setting(polyclave_proto::RepoScmSettingDto {
                    repo_slug: "org/repo".into(),
                    protected_mode: None,
                    merger_login: None,
                    merge_mode: Some(mode),
                    extra_sensitive_paths: if sensitive {
                        vec!["src/".into()]
                    } else {
                        vec![]
                    },
                    updated_at: String::new(),
                })
                .unwrap();
            let mut req = range_request(&fix, &head, "polyclave/mode");
            req.scm_policy = ScmPolicy::SingleAccount;
            let scm = RacingScm::new(EnableAnswer::Armed);
            scm.set_head(&head);
            req.reviewers.push(candidate::second_seat());
            let mut deps = arming_deps(&fix, scm).await;
            deps.reviewer = Arc::new(MockReviewer {
                verdicts: Mutex::new(vec![ReviewVerdict::Approve; if sensitive { 2 } else { 1 }]),
                seen_worktrees: Mutex::new(vec![]),
            });
            let gate = run_pr_gate(&deps, req).await.unwrap();
            assert_eq!(gate.reviews.len(), if sensitive { 2 } else { 1 });
            let human = mode == polyclave_proto::MergeMode::Human
                || (mode == polyclave_proto::MergeMode::ByRisk && sensitive);
            assert_eq!(
                gate.status,
                if human {
                    PrGateStatus::AwaitingHumanApproval
                } else {
                    PrGateStatus::AwaitingChecks
                },
                "{mode:?}, sensitive={sensitive}"
            );
            if mode == polyclave_proto::MergeMode::ByRisk && sensitive {
                assert_eq!(
                    gate.status_detail.as_deref(),
                    Some("repository sensitive path")
                );
            }
        }
    }
}

#[tokio::test]
async fn single_account_blocked_review_decision_explains_both_approval_paths() {
    for off in [false, true] {
        for decision in ["REVIEW_REQUIRED", "APPROVED"] {
            let fix = setup_git_and_store();
            let head = extend_good_head(&fix, "src/decision.rs", "decision");
            let mut req = range_request(&fix, &head, "polyclave/decision");
            req.scm_policy = ScmPolicy::SingleAccount;
            if off {
                authorize_review_off(&fix, req.scm_policy);
                req.review_mode = Some(ReviewMode::Off);
            }
            let scm = RacingScm::new(EnableAnswer::Armed);
            scm.set_head(&head);
            *scm.state.merge_status.lock().unwrap() = Some("BLOCKED".into());
            *scm.state.review_decision.lock().unwrap() = Some(decision.into());
            let deps = arming_deps(&fix, scm.clone()).await;
            let gate = run_pr_gate(&deps, req).await.unwrap();
            let err = approve_pr_gate(&deps, &gate.id, &head, None)
                .await
                .unwrap_err();
            let expected = if decision == "REVIEW_REQUIRED" {
                format!("GitHub requires an approving review on this branch; single-account cannot provide one. Turn on protected-branch mode for {}.", gate.repo_slug)
            } else {
                "GitHub reports this PR is not mergeable yet (BLOCKED); approve again when it is"
                    .into()
            };
            assert!(matches!(err, Error::Http { status: 409, detail } if detail == expected));
            assert!(scm.ops().is_empty());
        }
    }
}

#[tokio::test]
async fn single_account_approval_refuses_non_mergeable_pr() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/single-blocked.rs", "single account");
    let mut req = range_request(&fix, &head, "polyclave/single-blocked");
    req.scm_policy = ScmPolicy::SingleAccount;
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    *scm.state.merge_status.lock().unwrap() = Some("BLOCKED".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    let err = approve_pr_gate(&deps, &gate.id, &head, None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Http { status: 409, ref detail } if detail.contains("not mergeable yet (BLOCKED)"))
    );
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    assert!(!scm.ops().contains(&"merge"));
    assert!(!scm.ops().contains(&"enable"));
}

#[tokio::test]
async fn single_account_approval_refuses_a_moved_head() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/single-moved.rs", "single account");
    let mut req = range_request(&fix, &head, "polyclave/single-moved");
    req.scm_policy = ScmPolicy::SingleAccount;
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    let deps = arming_deps(&fix, scm.clone()).await;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    scm.set_head("another-head");
    assert!(approve_pr_gate(&deps, &gate.id, &head, None).await.is_err());
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    assert!(!scm.ops().contains(&"merge"));
    assert!(!scm.ops().contains(&"enable"));
}

#[tokio::test]
async fn designated_merger_refuses_closed_or_merged_pr_without_comment() {
    for merged in [false, true] {
        let fix = setup_git_and_store();
        let head = extend_good_head(&fix, "src/closed.rs", "closed");
        let mut req = range_request(&fix, &head, "polyclave/closed");
        req.scm_policy = ScmPolicy::DesignatedMerger;
        req.merger_login = Some("reviewer".into());
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&head);
        let deps = arming_deps(&fix, scm.clone()).await;
        let gate = run_pr_gate(&deps, req).await.unwrap();
        scm.state.closed.store(!merged, Ordering::SeqCst);
        scm.state.merged.store(merged, Ordering::SeqCst);
        assert!(matches!(
            approve_pr_gate(&deps, &gate.id, &head, None).await,
            Err(Error::Policy)
        ));
        assert!(scm.state.comments.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn designated_merger_requests_review_and_awaits_merge() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/merger.txt", "change");
    let mut req = range_request(&fix, &head, "polyclave/merger");
    req.scm_policy = ScmPolicy::DesignatedMerger;
    req.merger_login = Some("reviewer".into());
    req.hub_session_id = Some("hub".into());
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let mut deps = arming_deps(&fix, scm.clone()).await;
    deps.pusher = pusher.clone();
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.scm_policy, Some(ScmPolicy::DesignatedMerger));
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().merger_login.as_deref(),
        Some("reviewer")
    );
    assert!(!pusher.pushed.lock().unwrap().is_empty());
    assert_eq!(*scm.state.requests.lock().unwrap(), vec!["reviewer"]);
    {
        let reviews = scm.state.reviews.lock().unwrap();
        assert!(!reviews.is_empty());
        assert!(reviews
            .iter()
            .all(|r| r.event == ReviewEvent::Comment
                && r.body.starts_with("Polyclave review verdict: ")));
    }
    let approved = approve_pr_gate(&deps, &gate.id, &head, Some("hub"))
        .await
        .unwrap();
    assert_eq!(approved.status, PrGateStatus::AwaitingMerger);
    approve_pr_gate(&deps, &gate.id, &head, Some("hub"))
        .await
        .unwrap();
    assert_eq!(
        *scm.state.comments.lock().unwrap(),
        vec![format!(
            "Approved in Polyclave for merge at {head}. @reviewer please review and merge."
        )]
    );
    assert!(!scm.ops().contains(&"merge"));
    assert!(!scm.ops().contains(&"enable"));
    scm.state.merged.store(true, Ordering::SeqCst);
    scm.state.closed.store(true, Ordering::SeqCst);
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
        .unwrap();
    approve_pr_gate(&deps, &gate.id, &head, Some("hub"))
        .await
        .unwrap();
    assert_eq!(scm.state.comments.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn designated_merger_review_request_failure_is_a_notice() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/merger-failure.txt", "change");
    let mut req = range_request(&fix, &head, "polyclave/merger-failure");
    req.scm_policy = ScmPolicy::DesignatedMerger;
    req.merger_login = Some("reviewer".into());
    req.hub_session_id = Some("hub".into());
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    scm.state.fail_request.store(true, Ordering::SeqCst);
    let deps = arming_deps(&fix, scm).await;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(fix
        .store
        .hub_messages("hub")
        .unwrap()
        .iter()
        .any(|m| m.text.contains("Could not request the designated merger")));
}

#[tokio::test]
async fn local_only_gate_is_snapshotted_and_escalates_before_scm() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/local.txt", "local change");
    let mut req = range_request(&fix, &head, "polyclave/local");
    req.scm_policy = ScmPolicy::LocalOnly;
    req.hub_session_id = Some("hub".into());
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = arming_deps(&fix, scm.clone()).await;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert!(scm.ops().is_empty());
    assert_eq!(gate.scm_policy, Some(ScmPolicy::LocalOnly));
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(gate.pr_number.is_none());
    assert!(gate.pr_url.is_none());
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().scm_policy,
        Some(ScmPolicy::LocalOnly)
    );
    assert_eq!(gate.reviews.len(), 1);
    assert!(gate.reviews[0].github_review_id.is_none());
    let err = approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Http { status: 409, detail } if detail == "a local gate is approved by the host daemon, which fast-forwards its result branch")
    );
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn local_gate_review_off_awaits_approval_without_scm_even_when_paused() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/local.txt", "local change");
    let mut req = range_request(&fix, &head, "polyclave/local");
    req.scm_policy = ScmPolicy::LocalOnly;
    authorize_review_off(&fix, req.scm_policy);
    req.review_mode = Some(ReviewMode::Off);
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = arming_deps(&fix, scm.clone()).await;
    fix.store.set_pause(true, None).unwrap();
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(gate.pr_number.is_none());
    assert!(gate.pr_url.is_none());
    assert!(scm.ops().is_empty());
}

#[tokio::test]
async fn local_gate_reviews_the_revised_head_without_publishing() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/local.txt", "revision");
    let scm = RacingScm::new(EnableAnswer::Armed);
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Revise, ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: head.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: pusher.clone(),
        check_runner: None,
    };
    let mut req = range_request(&fix, &fix.good_head_sha, "polyclave/local");
    req.scm_policy = ScmPolicy::LocalOnly;
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.head_sha, head);
    assert_eq!(gate.reviews.len(), 2);
    assert!(gate.reviews.iter().all(|r| r.github_review_id.is_none()));
    assert!(scm.ops().is_empty());
    assert!(pusher.pushed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reviewer_sees_the_whole_two_commit_pr_range() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/two.rs", "pub fn two() {}\n");

    // The helper covers both commits; `git show <head>` would miss src/lib.rs.
    let plan = review_plan(&fix.mirror, &fix.base_sha, &head).unwrap();
    assert_eq!(plan.commits.lines().count(), 2);
    assert!(plan.commits.contains(&fix.good_head_sha) && plan.commits.contains(&head));
    let text = &plan.chunks[0].text;
    assert!(text.contains("src/lib.rs") && text.contains("src/two.rs"));
    assert!(text.contains("pub fn base() -> i32 { 1 }") && text.contains("pub fn two()"));
    assert!(review_plan(&fix.mirror, &fix.base_sha[..12], &head).is_err());

    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let reviewer = Arc::new(RangeReviewer {
        seen: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let gate = run_pr_gate(&deps, range_request(&fix, &head, "feat/range"))
        .await
        .unwrap();
    let gate = human_approve(&deps, &gate, None).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AutoMergeArmed);
    let seen = reviewer.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.base_sha, fix.base_sha);
    assert_eq!(seen[0].0.head_sha, head);
    // Inside the disposable worktree the reviewer got the same full range.
    assert_eq!(seen[0].1, plan);
    assert_eq!(gh.enable_auto_merge_calls.lock().unwrap()[0].1, head);
    server.abort();
}

#[tokio::test]
async fn oversized_pr_range_escalates_instead_of_a_truncated_review() {
    let fix = setup_git_and_store();
    let big: String = (0..(MAX_REVIEW_CHUNKS + 2) * REVIEW_CHUNK_BYTES / 16)
        .map(|i| format!("// line {i:08}\n"))
        .collect();
    let head = extend_good_head(&fix, "src/big.rs", &big);
    assert!(matches!(
        review_plan(&fix.mirror, &fix.base_sha, &head).unwrap(),
        ReviewPlan {
            too_large: true,
            ..
        }
    ));

    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let reviewer = Arc::new(RangeReviewer {
        seen: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let gate = run_pr_gate(&deps, range_request(&fix, &head, "feat/big"))
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(!gate.auto_merge_armed);
    assert!(reviewer.seen.lock().unwrap().is_empty());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    server.abort();
}

/// Only `available` vendors resolve a provider; every review is recorded.
struct PartlyAvailableReviewer {
    available: Vec<Vendor>,
    checked: Mutex<Vec<Vendor>>,
    reviews: AtomicUsize,
}
impl ReviewerExecutor for PartlyAvailableReviewer {
    fn check_available(&self, spec: &ReviewerSpec) -> Result<()> {
        self.checked.lock().unwrap().push(spec.vendor);
        if self.available.contains(&spec.vendor) {
            Ok(())
        } else {
            Err(Error::Credential)
        }
    }
    fn run_review<'a>(
        &'a self,
        _req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async move {
            self.reviews.fetch_add(1, Ordering::SeqCst);
            Ok(ReviewOutcome {
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.to_owned(),
            })
        })
    }
}

#[tokio::test]
async fn oversized_pr_range_escalates_before_the_push_and_opens_no_pr() {
    let fix = setup_git_and_store();
    let big: String = (0..(MAX_REVIEW_CHUNKS + 2) * REVIEW_CHUNK_BYTES / 16)
        .map(|i| format!("// line {i:08}\n"))
        .collect();
    let head = extend_good_head(&fix, "src/big.rs", &big);
    assert!(matches!(
        review_plan(&fix.mirror, &fix.base_sha, &head).unwrap(),
        ReviewPlan {
            too_large: true,
            ..
        }
    ));

    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(RangeReviewer {
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let gate = run_pr_gate(&deps, range_request(&fix, &head, "feat/big"))
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    // The size is known before anything leaves the machine.
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert_eq!(gate.pr_number, None);
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn review_off_pushes_even_when_range_exceeds_chunk_limit() {
    let fix = setup_git_and_store();
    let big: String = (0..(MAX_REVIEW_CHUNKS + 2) * REVIEW_CHUNK_BYTES / 16)
        .map(|i| format!("// line {i:08}\n"))
        .collect();
    let head = extend_good_head(&fix, "src/big.rs", &big);
    assert!(
        review_plan(&fix.mirror, &fix.base_sha, &head)
            .unwrap()
            .too_large
    );
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(RangeReviewer {
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let mut request = range_request(&fix, &head, "feat/off-big");
    authorize_review_off(&fix, request.scm_policy);
    request.review_mode = Some(ReviewMode::Off);
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(!pusher.pushed.lock().unwrap().is_empty());
    assert!(gate.pr_number.is_some());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn unavailable_reviewer_escalates_before_any_push_or_pr() {
    let fix = setup_git_and_store();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    // High risk needs two reviewers: Claude resolves, Agy does not.
    let reviewer = Arc::new(PartlyAvailableReviewer {
        available: vec![Vendor::Claude],
        checked: Mutex::new(Vec::new()),
        reviews: AtomicUsize::new(0),
    });
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/preflight");
    request.hub_session_id = Some("hub".into());
    request.is_high_risk = true;
    request.reviewers = vec![
        ReviewerSpec {
            reasoning_effort: None,
            vendor: Vendor::Claude,
            model: "claude-sonnet-4-6".into(),
        },
        ReviewerSpec {
            reasoning_effort: None,
            vendor: Vendor::Agy,
            model: "gemini-3-pro".into(),
        },
    ];
    let gate = run_pr_gate(&deps, request).await.unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.pr_number, None);
    assert_eq!(
        *reviewer.checked.lock().unwrap(),
        vec![Vendor::Claude, Vendor::Agy]
    );
    assert_eq!(reviewer.reviews.load(Ordering::SeqCst), 0);
    assert!(pusher.pushed.lock().unwrap().is_empty());
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn refused_first_push_escalates_with_a_hub_notice_and_no_pr() {
    let fix = setup_git_and_store();
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(RefusingPusher),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/not-ours");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.pr_number, None);
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(gh.enable_auto_merge_calls.lock().unwrap().is_empty());
    let notices = fix.store.hub_messages("hub").unwrap();
    assert!(
        notices
            .iter()
            .any(|m| m.text.contains("pushing would overwrite work")),
        "escalation must reach the Hub: {notices:?}"
    );
    server.abort();
}

fn replace_origin_snapshot(store: &Store, snapshot: Option<polyclave_store::OriginSnapshot>) {
    store
        .write(move |db| {
            db.execute("DELETE FROM run_publish_origins WHERE run_id='run1'", [])?;
            if let Some(snapshot) = snapshot {
                polyclave_store::insert_run_origin_snapshot(db, "run1", &snapshot)?;
            }
            Ok(())
        })
        .unwrap();
}

fn origin(urls: &[&str], push_urls: &[&str]) -> Option<polyclave_store::OriginSnapshot> {
    Some(polyclave_store::OriginSnapshot {
        urls: urls.iter().map(|s| (*s).to_owned()).collect(),
        push_urls: push_urls.iter().map(|s| (*s).to_owned()).collect(),
    })
}

#[tokio::test]
async fn unusable_origin_snapshot_escalates_before_any_push_or_pr() {
    // `\u{40}` is '@': scripts/privacy-scan.sh reads a user, an at sign and a host as an email address.
    let cases = [
        ("no snapshot", None),
        ("missing origin", origin(&[], &[])),
        (
            "non-GitHub host",
            origin(&["https://gitlab.com/org/repo.git"], &[]),
        ),
        (
            "slug mismatch",
            origin(&["git\u{40}github.com:org/other.git"], &[]),
        ),
        (
            "separate pushurl",
            origin(
                &["https://github.com/org/repo.git"],
                &["https://github.com/org/repo.git"],
            ),
        ),
        (
            "several URLs",
            origin(
                &[
                    "https://github.com/org/repo.git",
                    "git\u{40}github.com:org/repo.git",
                ],
                &[],
            ),
        ),
    ];
    for (label, snapshot) in cases {
        let fix = setup_git_and_store();
        replace_origin_snapshot(&fix.store, snapshot);
        let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
        let scm = Arc::new(
            GitHubScmClient::new(
                GitHubConfig::new(
                    SecretToken::new("bot-tok"),
                    Some(SecretToken::new("rev-tok")),
                )
                .with_base_urls(&base_url, format!("{base_url}/graphql")),
            )
            .unwrap(),
        );
        let reviewer = Arc::new(PartlyAvailableReviewer {
            available: vec![Vendor::Claude],
            checked: Mutex::new(Vec::new()),
            reviews: AtomicUsize::new(0),
        });
        let pusher = Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        });
        let deps = PrGateDeps {
            store: fix.store.clone(),
            scm,
            reviewer: reviewer.clone(),
            worker_revise: None,
            pusher: pusher.clone(),
            check_runner: None,
        };
        let mut request = range_request(&fix, &fix.good_head_sha, "feat/origin");
        request.hub_session_id = Some("hub".into());
        let gate = run_pr_gate(&deps, request).await.unwrap();

        assert_eq!(gate.status, PrGateStatus::Escalated, "{label}");
        assert_eq!(gate.pr_number, None, "{label}");
        assert!(pusher.pushed.lock().unwrap().is_empty(), "{label}");
        assert!(reviewer.checked.lock().unwrap().is_empty(), "{label}");
        assert!(gh.submitted_reviews.lock().unwrap().is_empty(), "{label}");
        assert!(
            gh.enable_auto_merge_calls.lock().unwrap().is_empty(),
            "{label}"
        );
        let notices = fix.store.hub_messages("hub").unwrap();
        let notice = notices
            .iter()
            .find(|m| m.text.contains(&gate.id))
            .unwrap_or_else(|| panic!("{label}: no Hub notice"));
        assert!(
            notice.text.contains("cannot publish to org/repo")
                && notice.text.contains("nothing was pushed"),
            "{label}: {}",
            notice.text
        );
        assert!(!notice.text.contains("://"), "{label}: {}", notice.text);
        server.abort();
    }
}

#[tokio::test]
async fn gate_publishes_to_the_admission_origin_even_after_origin_changes() {
    let fix = setup_git_and_store();
    let work = fix._dir.path().join("work");
    git(
        &work,
        &["remote", "add", "origin", "https://github.com/Org/Repo.git"],
    );
    let state = fix._dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let mirrors = polyclave_core::mirror::MirrorManager::new(&state).unwrap();
    replace_origin_snapshot(&fix.store, Some(mirrors.origin_snapshot(&work)));
    // Re-pointing origin after admission must not redirect the publish.
    git(
        &work,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/evil/repo.git",
        ],
    );

    // Local bare repositories stand in for GitHub.
    let github = fix._dir.path().join("github");
    for slug in ["org/repo.git", "evil/repo.git"] {
        let remote = github.join(slug);
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "--template="]);
    }
    // A real GitHub repository has the PR's base branch, and it contains the
    // Run's reviewed baseline.
    git(
        &work,
        &[
            "push",
            github.join("org/repo.git").to_str().unwrap(),
            &format!("{}:refs/heads/main", fix.base_sha),
        ],
    );
    let (base_url, gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(GitMirrorPusher::with_local_base(&github)),
        check_runner: None,
    };
    let gate = run_pr_gate(
        &deps,
        range_request(&fix, &fix.good_head_sha, "feat/origin"),
    )
    .await
    .unwrap();
    let gate = human_approve(&deps, &gate, Some("hub")).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AutoMergeArmed);
    assert_eq!(
        git(
            &github.join("org/repo.git"),
            &["rev-parse", "refs/heads/feat/origin"]
        ),
        fix.good_head_sha
    );
    assert_eq!(
        git(
            &github.join("evil/repo.git"),
            &["for-each-ref", "--format=%(refname)"]
        ),
        ""
    );
    assert_eq!(
        gh.enable_auto_merge_calls.lock().unwrap()[0].1,
        fix.good_head_sha
    );
    server.abort();
}

const SENTINEL_TOKEN: &str = "SENTINEL-publish-token-7f3a9c";

#[test]
fn publish_credential_helper_answers_with_the_token_and_drops_other_helpers() {
    let fix = setup_git_and_store();
    // A helper already configured on the mirror must never be consulted.
    git(
        &fix.mirror,
        &[
            "config",
            "credential.helper",
            "!f() { echo username=u; echo password=LEAKED-LOCAL; }; f",
        ],
    );
    let git_bin = resolve_cli_binary(Path::new("git")).unwrap();
    let token = SecretToken::new(SENTINEL_TOKEN);
    let mut cmd = remote_git(&git_bin, &fix.mirror, "https", &token);
    cmd.args(["credential", "fill"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    assert!(
        cmd.get_args()
            .all(|a| !a.to_string_lossy().contains(SENTINEL_TOKEN)),
        "the token must not be in argv"
    );
    assert!(PUBLISH_CREDENTIAL_HELPER.contains(&format!("${PUBLISH_TOKEN_ENV}")));
    let mut child = cmd.spawn().unwrap();
    {
        use std::io::Write as _;
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(b"protocol=https\nhost=github.com\npath=org/repo.git\n\n")
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("username=x-access-token"), "{stdout}");
    assert!(
        stdout.contains(&format!("password={SENTINEL_TOKEN}")),
        "{stdout}"
    );
    assert!(!stdout.contains("LEAKED-LOCAL"), "{stdout}");
}

/// Every text value in every table of the ledger.
#[cfg(unix)]
fn dump_database(store: &Store) -> String {
    store
        .read(|db| {
            let mut tables = Vec::new();
            let mut stmt = db.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                tables.push(row.get::<_, String>(0)?);
            }
            let mut dump = String::new();
            for table in tables {
                let mut stmt = db.prepare(&format!("SELECT * FROM \"{table}\""))?;
                let columns = stmt.column_count();
                let mut rows = stmt.query([])?;
                while let Some(row) = rows.next()? {
                    for i in 0..columns {
                        if let Ok(Some(text)) = row.get::<_, Option<String>>(i) {
                            dump.push_str(&text);
                            dump.push('\n');
                        }
                    }
                }
            }
            Ok(dump)
        })
        .unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn publish_token_never_reaches_argv_stderr_errors_events_or_the_database() {
    use std::os::unix::fs::PermissionsExt as _;

    let fix = setup_git_and_store();
    let github = fix._dir.path().join("github");
    let remote = github.join("org/repo.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "--template="]);
    // The remote's base branch contains the reviewed baseline, as on GitHub.
    let work = fix._dir.path().join("work");
    git(
        &work,
        &[
            "push",
            remote.to_str().unwrap(),
            &format!("{}:refs/heads/main", fix.base_sha),
        ],
    );

    // A git wrapper that records argv, whether the token variable was set,
    // and git's stderr, then runs the real git.
    let real_git = resolve_cli_binary(Path::new("git")).unwrap();
    let argv_log = fix._dir.path().join("argv.log");
    let stderr_log = fix._dir.path().join("stderr.log");
    let wrapper = fix._dir.path().join("git-wrapper");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf 'ARGV:' >> '{argv}'\nfor a in \"$@\"; do printf ' [%s]' \"$a\" >> '{argv}'; done\nprintf '\\nTOKEN:%s\\n' \"${{{env}:+set}}\" >> '{argv}'\n'{git}' \"$@\" 2>> '{stderr}'\n",
            argv = argv_log.display(),
            env = PUBLISH_TOKEN_ENV,
            git = real_git.display(),
            stderr = stderr_log.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let pusher = Arc::new(
        GitMirrorPusher::with_local_base(&github)
            .with_token(SENTINEL_TOKEN)
            .with_git_binary(wrapper),
    );

    let (base_url, _gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/token");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();
    let gate = human_approve(&deps, &gate, Some("hub")).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AutoMergeArmed);
    assert_eq!(
        git(&remote, &["rev-parse", "refs/heads/feat/token"]),
        fix.good_head_sha
    );

    // A refused push (stale lease) and a failing remote also keep it out
    // of the returned error.
    let target = PublishTarget::for_tests("org/repo");
    let stale = pusher
        .push_verified_sha(
            &target,
            &fix.mirror,
            &fix.bad_head_sha_2,
            "feat/token",
            Some(fix.bad_head_sha_1.as_str()),
        )
        .await
        .unwrap_err();
    let missing = pusher
        .push_verified_sha(
            &PublishTarget::for_tests("org/absent"),
            &fix.mirror,
            &fix.good_head_sha,
            "feat/token",
            None,
        )
        .await
        .unwrap_err();
    for err in [stale, missing] {
        assert!(!format!("{err} {err:?}").contains(SENTINEL_TOKEN));
    }

    let argv = std::fs::read_to_string(&argv_log).unwrap();
    assert!(!argv.contains(SENTINEL_TOKEN), "{argv}");
    let canonical = format!("[{}]", github.join("org/repo.git").display());
    let mut remote_commands = 0;
    let mut lines = argv.lines();
    while let (Some(call), Some(token)) = (lines.next(), lines.next()) {
        let talks_to_remote =
            call.contains("[ls-remote]") || call.contains("[push]") || call.contains("[fetch]");
        if talks_to_remote {
            remote_commands += 1;
            assert!(call.contains("[credential.helper=]"), "{call}");
            assert!(!call.contains("[origin]"), "{call}");
            if !call.contains("org/absent") {
                assert!(call.contains(&canonical), "{call}");
            }
        }
        // The token variable is set only on commands that talk to the remote.
        assert_eq!(token == "TOKEN:set", talks_to_remote, "{call} {token}");
    }
    // Check the remote base before review and again after the last review;
    // then ls-remote, push, ls-remote; then the stale lease's
    // ls-remote, and the missing repository's ls-remote. Every one of them
    // carries the one-shot credential helper and none carries the token.
    assert_eq!(remote_commands, 7, "{argv}");
    let stderr = std::fs::read_to_string(&stderr_log).unwrap_or_default();
    assert!(!stderr.contains(SENTINEL_TOKEN), "{stderr}");

    let notices: Vec<String> = fix
        .store
        .hub_messages("hub")
        .unwrap()
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert!(!notices.concat().contains(SENTINEL_TOKEN));
    let dump = dump_database(&fix.store);
    // The dump does see the gate's own rows.
    assert!(dump.contains("feat/token") && dump.contains("github.com/org/repo"));
    assert!(!dump.contains(SENTINEL_TOKEN));
    server.abort();
}

#[tokio::test]
async fn uncertain_clean_merge_failure_returns_gate_to_awaiting_human_approval() {
    struct FlakyCleanMergeScm {
        base_sha: String,
        head_sha: String,
        merge_calls: AtomicUsize,
    }
    impl ScmClient for FlakyCleanMergeScm {
        fn candidate_ci<'a>(
            &'a self,
            _repo: &'a str,
            _base: &'a str,
            _head: &'a str,
        ) -> BoxFuture<'a, std::result::Result<crate::scm::CandidateCi, ScmError>> {
            passing_ci()
        }
        fn preflight_repo<'a>(
            &'a self,
            _repo_slug: &'a str,
            _base_branch: &'a str,
            _policy: polyclave_proto::ScmPolicy,
        ) -> BoxFuture<'a, std::result::Result<PreflightReport, ScmError>> {
            Box::pin(async { unreachable!("not called in approve_pr_gate") })
        }
        fn open_or_find_pr<'a>(
            &'a self,
            _req: OpenPrRequest,
        ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
            Box::pin(async { unreachable!("not called in approve_pr_gate") })
        }
        fn submit_review<'a>(
            &'a self,
            _req: SubmitReviewRequest,
        ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
            Box::pin(async { unreachable!("not called in approve_pr_gate") })
        }
        fn enable_auto_merge<'a>(
            &'a self,
            _pr_node_id: &'a str,
            _expected_head_oid: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            Box::pin(async { panic!("enable_auto_merge should not run for CLEAN PR") })
        }
        fn disable_auto_merge<'a>(
            &'a self,
            _pr_node_id: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            Box::pin(async { Ok(()) })
        }
        fn merge_pull_request<'a>(
            &'a self,
            _pr_node_id: &'a str,
            expected_head_oid: &'a str,
        ) -> BoxFuture<'a, std::result::Result<crate::scm::MergeReceipt, ScmError>> {
            let attempt = self.merge_calls.fetch_add(1, Ordering::SeqCst);
            let expected = self.head_sha.clone();
            let got = expected_head_oid.to_owned();
            Box::pin(async move {
                assert_eq!(got, expected);
                if attempt == 0 {
                    Err(ScmError::Http {
                        op: "merge_pull_request",
                        status: 503,
                        message: "upstream timeout".into(),
                    })
                } else {
                    Ok(crate::scm::MergeReceipt::fixture(42))
                }
            })
        }
        fn get_pr_state<'a>(
            &'a self,
            _repo_slug: &'a str,
            pr_number: u64,
        ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
            let head = self.head_sha.clone();
            Box::pin(async move {
                Ok(PrState {
                    base: Some(crate::scm::PrBase {
                        repo_slug: _repo_slug.into(),
                        branch: "main".into(),
                        sha: self.base_sha.clone(),
                    }),
                    merge_commit_sha: None,
                    number: pr_number,
                    node_id: format!("PR_node_{pr_number}"),
                    state: "open".into(),
                    merged: false,
                    merged_by: None,
                    mergeable: Some(true),
                    mergeable_state: Some("clean".into()),
                    merge_state_status: Some("CLEAN".into()),
                    head_sha: head,
                    auto_merge_enabled: false,
                    html_url: format!("https://github.com/org/repo/pull/{pr_number}"),
                })
            })
        }
        fn list_pr_checks_and_comments<'a>(
            &'a self,
            _repo_slug: &'a str,
            _pr_number: u64,
            _head_sha: &'a str,
        ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
            Box::pin(async { unreachable!("not called in approve_pr_gate") })
        }
    }

    let fix = setup_git_and_store();
    let gate = fix
        .store
        .create_pr_gate(NewPrGate {
            run_id: "run1".into(),
            repo_slug: "org/repo".into(),
            branch: "feat/clean-retry".into(),
            base_sha: fix.base_sha.clone(),
            head_sha: fix.good_head_sha.clone(),
            touched_paths: Vec::new(),
        })
        .unwrap();
    fix.store
        .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
        .unwrap();
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    fix.store
        .await_human_approval(&gate.id, &fix.good_head_sha)
        .unwrap();

    let scm = Arc::new(FlakyCleanMergeScm {
        base_sha: fix.base_sha.clone(),
        head_sha: fix.good_head_sha.clone(),
        merge_calls: AtomicUsize::new(0),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: Arc::new(MockReviewer {
            verdicts: Mutex::new(Vec::new()),
            seen_worktrees: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };

    let err = approve_pr_gate(&deps, &gate.id, &fix.good_head_sha, Some("hub"))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Http { status: 503, .. }), "{err:?}");
    let after_first = fix.store.pr_gate(&gate.id).unwrap();
    assert_eq!(after_first.status, PrGateStatus::AwaitingHumanApproval);

    let merged = approve_pr_gate(&deps, &gate.id, &fix.good_head_sha, Some("hub"))
        .await
        .unwrap();
    assert_eq!(merged.status, PrGateStatus::Merged);
    assert_eq!(scm.merge_calls.load(Ordering::SeqCst), 2);
}
#[tokio::test]
async fn review_modes_use_expected_rounds_and_hide_identity() {
    for (mode, count) in [
        (ReviewMode::DailyHeterogeneous, 1),
        (ReviewMode::TokenSaverBlind, 2),
        (ReviewMode::MilestoneCrossReview, 4),
    ] {
        let fix = setup_git_and_store();
        let (base_url, _gh, _app_state, server) = spawn_fake_github(fix.store.clone()).await;
        let scm = Arc::new(
            GitHubScmClient::new(
                GitHubConfig::new(
                    SecretToken::new("bot-tok"),
                    Some(SecretToken::new("rev-tok")),
                )
                .with_base_urls(&base_url, format!("{base_url}/graphql")),
            )
            .unwrap(),
        );
        let reviewer = Arc::new(RangeReviewer {
            seen: Mutex::new(Vec::new()),
        });
        let deps = PrGateDeps {
            store: fix.store.clone(),
            scm,
            reviewer: reviewer.clone(),
            worker_revise: None,
            pusher: Arc::new(MockPusher {
                pushed: Mutex::new(Vec::new()),
            }),
            check_runner: None,
        };
        let mut request = range_request(&fix, &fix.good_head_sha, "feat/modes");
        request.review_mode = Some(mode);
        request.reviewers.push(ReviewerSpec {
            vendor: Vendor::Agy,
            model: "gemini-private".into(),
            reasoning_effort: None,
        });
        let gate = run_pr_gate(&deps, request).await.unwrap();
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
        let seen = reviewer.seen.lock().unwrap();
        assert_eq!(seen.len(), count);
        if mode == ReviewMode::MilestoneCrossReview {
            for (request, _) in seen.iter().skip(2) {
                let summary = request
                    .cross_review_summary
                    .as_ref()
                    .unwrap()
                    .to_lowercase();
                assert!(summary.contains("reviewer a"));
                assert!(!summary.contains("claude"));
                assert!(!summary.contains("gemini-private"));
            }
        }
        server.abort();
    }
}

#[test]
fn identical_vendor_model_effort_is_rejected_but_distinct_effort_is_admitted_for_non_high_risk() {
    for mode in [
        ReviewMode::DailyHeterogeneous,
        ReviewMode::TokenSaverBlind,
        ReviewMode::MilestoneCrossReview,
    ] {
        let fix = setup_git_and_store();
        let mut identical = range_request(&fix, &fix.good_head_sha, "feat/same-identical");
        identical.review_mode = Some(mode);
        identical.reviewers = vec![ReviewerSpec {
            vendor: Vendor::Codex,
            model: "default".into(),
            reasoning_effort: None,
        }];
        assert!(matches!(
            admit_pr_gate(&fix.store, &identical),
            Err(Error::ReviewerVendor(_))
        ));

        // Different reasoning effort does not make a same-vendor reviewer distinct.
        let mut distinct_effort = range_request(&fix, &fix.good_head_sha, "feat/same-effort");
        distinct_effort.review_mode = Some(mode);
        distinct_effort.reviewers = vec![ReviewerSpec {
            vendor: Vendor::Codex,
            model: "default".into(),
            reasoning_effort: Some(ReasoningEffort::Xhigh),
        }];
        assert!(matches!(
            admit_pr_gate(&fix.store, &distinct_effort),
            Err(Error::ReviewerVendor(_))
        ));
    }

    // High-risk requires two different-vendor reviewers.
    let fix = setup_git_and_store();
    let mut high_risk = range_request(&fix, &fix.good_head_sha, "feat/high-risk-same");
    high_risk.is_high_risk = true;
    high_risk.review_mode = Some(ReviewMode::DailyHeterogeneous);
    high_risk.reviewers = vec![
        ReviewerSpec {
            vendor: Vendor::Codex,
            model: "default".into(),
            reasoning_effort: Some(ReasoningEffort::Xhigh),
        },
        ReviewerSpec {
            vendor: Vendor::Codex,
            model: "gpt-6.2-sol".into(),
            reasoning_effort: Some(ReasoningEffort::Max),
        },
    ];
    assert!(matches!(
        admit_pr_gate(&fix.store, &high_risk),
        Err(Error::ReviewerVendor(_))
    ));
}

#[test]
fn agy_claude_model_is_not_heterogeneous_to_claude_worker() {
    let fix = setup_git_and_store();
    fix.store
        .write(|db| {
            db.execute(
                "UPDATE runs SET vendor='claude', model='default' WHERE id='run1'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let mut req = range_request(&fix, &fix.good_head_sha, "feat/vendor-claude");
    req.reviewers = vec![ReviewerSpec {
        vendor: Vendor::Agy,
        model: "claude-opus-5.5".into(),
        reasoning_effort: None,
    }];
    let err = admit_pr_gate(&fix.store, &req).unwrap_err();
    assert!(matches!(err, Error::ReviewerVendor(_)));
    assert!(err.to_string().to_lowercase().matches("anthropic").count() >= 2);
}

#[test]
fn agy_gemini_reviews_claude_worker() {
    let fix = setup_git_and_store();
    fix.store
        .write(|db| {
            db.execute(
                "UPDATE runs SET vendor='claude', model='default' WHERE id='run1'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let mut req = range_request(&fix, &fix.good_head_sha, "feat/vendor-gemini");
    req.reviewers = vec![ReviewerSpec {
        vendor: Vendor::Agy,
        model: "gemini-4-hydrogen-medium".into(),
        reasoning_effort: None,
    }];
    assert!(admit_pr_gate(&fix.store, &req).is_ok());
}

#[test]
fn admission_without_configured_reviewers_returns_policy() {
    let fix = setup_git_and_store();
    let mut req = range_request(&fix, &fix.good_head_sha, "feat/no-reviewers");
    req.reviewers.clear();
    assert!(!fix
        .store
        .get_role_presets()
        .unwrap()
        .iter()
        .any(|p| p.role == AgentRole::Reviewer));
    assert!(matches!(
        admit_pr_gate(&fix.store, &req),
        Err(Error::Policy)
    ));
}

#[test]
fn cross_vendor_admission_requires_enough_different_vendor_seats() {
    for mode in [
        ReviewMode::DailyHeterogeneous,
        ReviewMode::TokenSaverBlind,
        ReviewMode::MilestoneCrossReview,
    ] {
        for (vendors, high_risk, admitted) in [
            (vec![Vendor::Codex], false, false),
            (vec![Vendor::Claude], false, true),
            (vec![Vendor::Codex, Vendor::Codex], false, false),
            (vec![Vendor::Codex, Vendor::Claude], false, true),
            (vec![Vendor::Codex, Vendor::Claude], true, false),
            (vec![Vendor::Claude, Vendor::Agy], true, true),
        ] {
            let fix = setup_git_and_store();
            let mut req = range_request(&fix, &fix.good_head_sha, "feat/vendor-test");
            req.review_mode = Some(mode);
            req.is_high_risk = high_risk;
            req.reviewers = vendors
                .into_iter()
                .map(|vendor| ReviewerSpec {
                    vendor,
                    model: "default".into(),
                    reasoning_effort: Some(ReasoningEffort::Xhigh),
                })
                .collect();
            let result = admit_pr_gate(&fix.store, &req);
            if admitted {
                let (_, selected) = result.unwrap();
                if mode == ReviewMode::DailyHeterogeneous {
                    assert!(selected.iter().all(|r| r.vendor != Vendor::Codex));
                }
            } else {
                assert!(
                    matches!(result, Err(Error::ReviewerVendor(_))),
                    "mode {mode:?}, high risk {high_risk}"
                );
            }
        }
        let fix = setup_git_and_store();
        let mut req = range_request(&fix, &fix.good_head_sha, "feat/model-only");
        req.review_mode = Some(mode);
        req.reviewers = vec![ReviewerSpec {
            vendor: Vendor::Codex,
            model: "default".into(),
            reasoning_effort: None,
        }];
        assert!(matches!(
            admit_pr_gate(&fix.store, &req),
            Err(Error::ReviewerVendor(_))
        ));
    }
}

struct RevisionSeatReviewer {
    calls: AtomicUsize,
}
impl ReviewerExecutor for RevisionSeatReviewer {
    fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(&'a self, _: ReviewWorktreeRequest) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async move {
            let seat = self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(ReviewOutcome {
                verdict: if seat == 0 {
                    ReviewVerdict::Revise
                } else {
                    ReviewVerdict::Approve
                },
                comments: if seat == 0 {
                    "fix this\nVERDICT: REQUEST CHANGES".into()
                } else {
                    COMPLETE_REVIEW_REPORT.to_owned()
                },
            })
        })
    }
}
#[tokio::test]
async fn token_saver_requests_revision_without_cross_review() {
    let fix = setup_git_and_store();
    let (base_url, _gh, _state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let reviewer = Arc::new(RevisionSeatReviewer {
        calls: AtomicUsize::new(0),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/token-saver");
    request.review_mode = Some(ReviewMode::TokenSaverBlind);
    request.reviewers.push(ReviewerSpec {
        vendor: Vendor::Agy,
        model: "other".into(),
        reasoning_effort: None,
    });
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::ReviseRequested);
    assert_eq!(reviewer.calls.load(Ordering::SeqCst), 2);
    server.abort();
}

struct EscalationReviewer {
    reviews: AtomicUsize,
    reports: AtomicUsize,
    invalid: bool,
}
impl ReviewerExecutor for EscalationReviewer {
    fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(&'a self, _: ReviewWorktreeRequest) -> BoxFuture<'a, Result<ReviewOutcome>> {
        let n = self.reviews.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(ReviewOutcome {
                verdict: ReviewVerdict::Revise,
                comments: format!("round {n}\nVERDICT: REQUEST CHANGES"),
            })
        })
    }
    fn write_escalation_report<'a>(
        &'a self,
        _: EscalationReportRequest,
    ) -> BoxFuture<'a, Result<EscalationReport>> {
        self.reports.fetch_add(1, Ordering::SeqCst);
        let invalid = self.invalid;
        Box::pin(async move {
            Ok(EscalationReport {
                what_happened: if invalid { "" } else { "history" }.into(),
                why: "cause".into(),
                recommendation: "revise".into(),
                options: vec![
                    EscalationOption {
                        label: "a".into(),
                        meaning: "a".into(),
                        pros: "a".into(),
                        cons: "a".into()
                    };
                    2
                ],
                author_model_vendor: ModelVendor::Other,
                author_model: "incorrect".into(),
                generated_by: "incorrect".into(),
            })
        })
    }
}
async fn run_escalation_fixture(fix: &GitFixture, reviewer: Arc<EscalationReviewer>) -> PrGateDto {
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer,
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: fix.good_head_sha.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let request = range_request(fix, &fix.good_head_sha, "feat/escalation");
    run_pr_gate(&deps, request).await.unwrap()
}
fn escalation_reviewer(invalid: bool) -> Arc<EscalationReviewer> {
    Arc::new(EscalationReviewer {
        reviews: AtomicUsize::new(0),
        reports: AtomicUsize::new(0),
        invalid,
    })
}
#[tokio::test]
async fn revise_limit_is_two() {
    let fix = setup_git_and_store();
    let reviewer = escalation_reviewer(false);
    let gate = run_escalation_fixture(&fix, reviewer.clone()).await;
    assert_eq!(reviewer.reviews.load(Ordering::SeqCst), 3);
    assert_eq!(gate.revise_rounds, 2);
    assert_eq!(gate.status, PrGateStatus::Escalated);
    let report = gate.escalation_report.unwrap();
    assert_eq!(report.generated_by, "reviewer");
    assert_eq!(report.author_model_vendor, ModelVendor::Anthropic);
    assert_eq!(report.author_model, "claude-sonnet-4-6");
    assert!((2..=3).contains(&report.options.len()));
}
#[tokio::test]
async fn escalation_report_falls_back_after_two_bad_replies() {
    let fix = setup_git_and_store();
    let reviewer = escalation_reviewer(true);
    let gate = run_escalation_fixture(&fix, reviewer.clone()).await;
    assert_eq!(reviewer.reports.load(Ordering::SeqCst), 2);
    let report = gate.escalation_report.unwrap();
    assert_eq!(report.generated_by, "host_fallback");
    for n in 0..3 {
        assert!(report.what_happened.contains(&format!("round {n}")));
    }
}
#[tokio::test]
async fn escalation_routes_through_route_problem() {
    let fix = setup_git_and_store();
    let gate = run_escalation_fixture(&fix, escalation_reviewer(false)).await;
    assert_eq!(
        gate.escalation_route,
        Some(polyclave_proto::RouteTarget::Hub {
            session_id: "hub".into()
        })
    );
    let messages: Vec<String> = fix
        .store
        .read(|db| {
            let mut q = db.prepare(
                "SELECT text FROM messages WHERE session_id='hub' AND source='host' AND queued=1",
            )?;
            let rows = q
                .query_map([], |r| r.get(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap();
    assert_eq!(messages.len(), 1);
    for part in [
        &gate.id[..],
        "## What Happened",
        "## Why",
        "## Options",
        "## Recommendation",
    ] {
        assert!(messages[0].contains(part));
    }
}
#[tokio::test]
async fn escalation_report_survives_restart() {
    let fix = setup_git_and_store();
    let gate = run_escalation_fixture(&fix, escalation_reviewer(false)).await;
    let reopened = Store::open(fix._dir.path().join("ledger"))
        .unwrap()
        .pr_gate(&gate.id)
        .unwrap();
    assert_eq!(reopened.escalation_report, gate.escalation_report);
    assert_eq!(reopened.escalation_route, gate.escalation_route);
}

struct AlwaysReviseReviewer;
impl ReviewerExecutor for AlwaysReviseReviewer {
    fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(&'a self, _: ReviewWorktreeRequest) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async {
            Ok(ReviewOutcome {
                verdict: ReviewVerdict::Revise,
                comments: "needs another round\nVERDICT: REQUEST CHANGES".into(),
            })
        })
    }
}

#[tokio::test]
async fn review_mode_off_skips_reviewers_and_awaits_human_approval_without_auto_merge() {
    let fix = setup_git_and_store();
    let (base_url, _gh, _state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let reviewer = Arc::new(RevisionSeatReviewer {
        calls: AtomicUsize::new(0),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/review-off");
    authorize_review_off(&fix, request.scm_policy);
    request.review_mode = Some(ReviewMode::Off);
    request.reviewers.clear();
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(!gate.auto_merge_armed);
    assert!(gate.reviews.is_empty());
    assert_eq!(reviewer.calls.load(Ordering::SeqCst), 0);
    server.abort();
}

#[tokio::test]
async fn custom_max_revise_rounds_escalates_at_configured_limit() {
    let fix = setup_git_and_store();
    let (base_url, _gh, _state, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(AlwaysReviseReviewer),
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: fix.good_head_sha.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/max-revise-1");
    request.review_mode = Some(ReviewMode::DailyHeterogeneous);
    request.max_revise_rounds = Some(1);
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.revise_rounds, 1);
    assert_eq!(gate.status, PrGateStatus::Escalated);
    server.abort();
}

#[tokio::test]
async fn observer_escalation_during_inflight_review_keeps_escalated() {
    struct BlockingReviewer {
        started: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
        release: Arc<tokio::sync::Notify>,
    }
    impl ReviewerExecutor for BlockingReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            assert!(req.worktree_path.exists());
            let release = self.release.clone();
            if let Some(tx) = self.started.lock().unwrap().take() {
                let _ = tx.send(());
            }
            Box::pin(async move {
                release.notified().await;
                Ok(ReviewOutcome {
                    verdict: ReviewVerdict::Approve,
                    comments: COMPLETE_REVIEW_REPORT.into(),
                })
            })
        }
    }

    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/inflight.txt", "change");
    let req = range_request(&fix, &head, "polyclave/inflight");
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let release = Arc::new(tokio::sync::Notify::new());
    let mut deps = arming_deps(&fix, scm.clone()).await;
    deps.reviewer = Arc::new(BlockingReviewer {
        started: Mutex::new(Some(started_tx)),
        release: release.clone(),
    });

    let gate_task = tokio::spawn(async move { run_pr_gate(&deps, req).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), started_rx)
        .await
        .expect("reviewer started")
        .unwrap();

    let gate = fix
        .store
        .list_pr_gates()
        .unwrap()
        .into_iter()
        .next()
        .expect("gate created");
    assert_eq!(gate.status, PrGateStatus::Reviewing);

    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Escalated)
        .unwrap();
    release.notify_one();

    let finished = tokio::time::timeout(std::time::Duration::from_secs(10), gate_task)
        .await
        .expect("gate task finished")
        .unwrap()
        .unwrap();
    assert_eq!(finished.status, PrGateStatus::Escalated);
    assert!(!finished.auto_merge_armed);
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Escalated
    );
    assert!(!scm.ops().contains(&"enable"));
    assert!(!scm.ops().contains(&"merge"));
}

#[tokio::test]
async fn designated_merger_approval_retry_after_status_write_failure_posts_one_comment() {
    let fix = setup_git_and_store();
    let head = extend_good_head(&fix, "src/merger-retry.txt", "change");
    let mut req = range_request(&fix, &head, "polyclave/merger-retry");
    req.scm_policy = ScmPolicy::DesignatedMerger;
    req.merger_login = Some("reviewer".into());
    req.hub_session_id = Some("hub".into());
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&head);
    let deps = arming_deps(&fix, scm.clone()).await;

    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);

    fix.store
        .write(|db| {
            db.execute_batch(
                "CREATE TRIGGER fail_awaiting_merger_once
                 BEFORE UPDATE OF status ON pr_gates
                 WHEN NEW.status = 'awaiting_merger'
                 BEGIN
                     SELECT RAISE(ABORT, 'simulated awaiting_merger write failure');
                 END;",
            )?;
            Ok(())
        })
        .unwrap();

    let err = approve_pr_gate(&deps, &gate.id, &head, Some("hub"))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Store), "unexpected error: {err:?}");
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    assert_eq!(
        fix.store.merger_comment_sha(&gate.id).unwrap().as_deref(),
        Some(head.as_str())
    );
    assert_eq!(scm.state.comments.lock().unwrap().len(), 1);

    fix.store
        .write(|db| {
            db.execute_batch("DROP TRIGGER fail_awaiting_merger_once;")?;
            Ok(())
        })
        .unwrap();

    let approved = approve_pr_gate(&deps, &gate.id, &head, Some("hub"))
        .await
        .unwrap();
    assert_eq!(approved.status, PrGateStatus::AwaitingMerger);
    assert_eq!(
        *scm.state.comments.lock().unwrap(),
        vec![format!(
            "Approved in Polyclave for merge at {head}. @reviewer please review and merge."
        )]
    );
    assert!(!scm.ops().contains(&"merge"));
    assert!(!scm.ops().contains(&"enable"));
}

#[test]
fn reviewer_prompt_includes_required_sections_mandate_work_list_and_truncates_oversized() {
    for heading in REVIEW_REQUIRED_HEADINGS {
        assert!(
            REVIEWER_SYSTEM_PROMPT.contains(heading),
            "system prompt missing {heading}"
        );
    }
    assert!(REVIEWER_SYSTEM_PROMPT.contains("VERDICT:"));
    assert!(REVIEWER_SYSTEM_PROMPT.contains("file:line"));
    assert!(REVIEWER_SYSTEM_PROMPT.contains("2nd, 10th, and 100th"));

    let req = ReviewWorktreeRequest {
        chunk_index: 1,
        chunk_count: 1,
        chunk_files: vec!["src/lib.rs".into()],
        chunk_text: "+pub fn changed() {}".into(),
        range_overview: "overview".into(),
        reasoning_effort: None,
        cross_review_summary: None,
        gate_id: "g-prompt".into(),
        repo_slug: "org/repo".into(),
        pr_number: 7,
        base_sha: "base".into(),
        head_sha: "head".into(),
        worktree_path: PathBuf::new(),
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
        work_list: Some("Task A3: prior constraint from worker-sandbox".into()),
    };
    let mandate = r#"{"goal":"enforce review sections","allowed_paths":["src/lib.rs"]}"#;
    let prompt = build_reviewer_prompt(&req, Some(mandate));
    for needle in [
        "## Callers",
        "## Safety constraints",
        "## Frequency claims",
        "VERDICT:",
        "per turn, per Run, once at startup",
        "2nd, 10th, and 100th call in production",
        "enforce review sections",
        "Task A3: prior constraint from worker-sandbox",
    ] {
        assert!(prompt.contains(needle), "prompt missing {needle}");
    }
    assert!(!prompt.contains("[Work list truncated by host]"));

    let mut oversized_req = req;
    let marker = "TAIL_MARKER_SHOULD_BE_CUT";
    oversized_req.work_list = Some(format!("{}{marker}", "w".repeat(MAX_WORK_LIST_BYTES + 200)));
    let truncated_prompt = build_reviewer_prompt(&oversized_req, Some(mandate));
    assert!(truncated_prompt.contains("[Work list truncated by host]"));
    assert!(!truncated_prompt.contains(marker));
}

#[test]
fn missing_review_sections_checks_exact_headings() {
    assert!(missing_review_sections(COMPLETE_REVIEW_REPORT).is_empty());
    assert_eq!(
        missing_review_sections(
            "Mentioned ## Callers inline only.\n## Safety constraints\nok\n## Frequency claims\nok\nVERDICT: APPROVE"
        ),
        vec!["## Callers"]
    );
    assert_eq!(
        missing_review_sections("## Callers\nok\n## Safety constraints\nok\nVERDICT: APPROVE"),
        vec!["## Frequency claims"]
    );
    // Normalized heading syntax (`### callers:`, case-insensitive, trailing `:`) counts.
    assert!(missing_review_sections(
        "### callers:\nmain -> run (src/lib.rs:1)\n# SAFETY CONSTRAINTS:\nok\n#### frequency claims\n2nd, 10th, 100th ok\nVERDICT: APPROVE"
    )
    .is_empty());
    // Headings with empty bodies (before next heading, unrelated heading, or VERDICT) count as missing.
    assert_eq!(
        missing_review_sections(
            "## Callers\n   \n## Safety constraints\nok\n## Frequency claims\n\nVERDICT: APPROVE"
        ),
        vec!["## Callers", "## Frequency claims"]
    );
    assert_eq!(
        missing_review_sections(
            "## Callers\n\n## Notes\nunrelated body\n## Safety constraints\nok\n## Frequency claims\nok\nVERDICT: APPROVE"
        ),
        vec!["## Callers"]
    );
    // Pasted template inside ``` or ~~~ fenced code blocks is ignored.
    let fenced_template = concat!(
        "```\n",
        "## Callers\nok\n",
        "## Safety constraints\nok\n",
        "## Frequency claims\nok\n",
        "VERDICT: APPROVE\n",
        "```\n",
        "~~~\n",
        "## Safety constraints\nok\n",
        "~~~\n",
        "## Callers\nreal caller\n"
    );
    assert_eq!(
        missing_review_sections(fenced_template),
        vec!["## Safety constraints", "## Frequency claims"]
    );
}

#[tokio::test]
async fn gate_rejects_approving_review_missing_callers_section_and_counts_revise_round() {
    struct ScriptedReviewer {
        replies: Mutex<Vec<ReviewOutcome>>,
        seen_work_lists: Mutex<Vec<Option<String>>>,
    }
    impl ReviewerExecutor for ScriptedReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
            Ok(())
        }
        fn run_review<'a>(
            &'a self,
            req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            self.seen_work_lists.lock().unwrap().push(req.work_list);
            let reply = self.replies.lock().unwrap().remove(0);
            Box::pin(async move { Ok(reply) })
        }
    }

    let missing_callers = ReviewOutcome {
        verdict: ReviewVerdict::Approve,
        comments: "Mentioned ## Callers inline only.\n## Safety constraints\nok\n## Frequency claims\nok\nVERDICT: APPROVE".into(),
    };
    let complete = ReviewOutcome {
        verdict: ReviewVerdict::Approve,
        comments: COMPLETE_REVIEW_REPORT.into(),
    };

    // 1. Without worker_revise, an approving report missing `## Callers` stops at ReviseRequested.
    let fix1 = setup_git_and_store();
    let scm1 = RacingScm::new(EnableAnswer::Armed);
    scm1.set_head(&fix1.good_head_sha);
    let reviewer1 = Arc::new(ScriptedReviewer {
        replies: Mutex::new(vec![missing_callers.clone()]),
        seen_work_lists: Mutex::new(Vec::new()),
    });
    let deps1 = PrGateDeps {
        store: fix1.store.clone(),
        scm: scm1,
        reviewer: reviewer1.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut req1 = range_request(&fix1, &fix1.good_head_sha, "feat/missing-callers-1");
    req1.work_list = Some("Job work list: include callers".into());
    let gate1 = run_pr_gate(&deps1, req1).await.unwrap();
    assert_eq!(gate1.status, PrGateStatus::ReviseRequested);
    assert_eq!(gate1.reviews.len(), 1);
    assert_eq!(gate1.reviews[0].verdict, ReviewVerdict::Revise);
    assert_eq!(
        gate1.reviews[0].comments,
        format!(
            "Review approval rejected by host: missing required section(s): ## Callers.\n\n{}",
            missing_callers.comments
        )
    );
    assert_eq!(
        *reviewer1.seen_work_lists.lock().unwrap(),
        vec![Some("Job work list: include callers".into())]
    );

    // 2. With worker_revise, missing `## Callers` counts a revise round and passes once complete.
    let fix2 = setup_git_and_store();
    let scm2 = RacingScm::new(EnableAnswer::Armed);
    scm2.set_head(&fix2.good_head_sha);
    let reviewer2 = Arc::new(ScriptedReviewer {
        replies: Mutex::new(vec![missing_callers.clone(), complete]),
        seen_work_lists: Mutex::new(Vec::new()),
    });
    let deps2 = PrGateDeps {
        store: fix2.store.clone(),
        scm: scm2,
        reviewer: reviewer2,
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: fix2.good_head_sha.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req2 = range_request(&fix2, &fix2.good_head_sha, "feat/missing-callers-2");
    let gate2 = run_pr_gate(&deps2, req2).await.unwrap();
    assert_eq!(gate2.revise_rounds, 1);
    assert_eq!(gate2.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate2.reviews.len(), 2);
    assert_eq!(gate2.reviews[0].verdict, ReviewVerdict::Revise);
    assert!(
        gate2.reviews[0].comments.starts_with(
            "Review approval rejected by host: missing required section(s): ## Callers.\n\n"
        ),
        "{}",
        gate2.reviews[0].comments
    );
    assert_eq!(gate2.reviews[1].verdict, ReviewVerdict::Approve);

    // 3. Repeated missing `## Callers` hits MAX_REVISE_ROUNDS (2) and escalates.
    let fix3 = setup_git_and_store();
    let scm3 = RacingScm::new(EnableAnswer::Armed);
    scm3.set_head(&fix3.good_head_sha);
    let reviewer3 = Arc::new(ScriptedReviewer {
        replies: Mutex::new(vec![
            missing_callers.clone(),
            missing_callers.clone(),
            missing_callers,
        ]),
        seen_work_lists: Mutex::new(Vec::new()),
    });
    let deps3 = PrGateDeps {
        store: fix3.store.clone(),
        scm: scm3,
        reviewer: reviewer3,
        worker_revise: Some(Arc::new(MockRevise {
            next_sha: fix3.good_head_sha.clone(),
            bounces: AtomicUsize::new(0),
        })),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut req3 = range_request(&fix3, &fix3.good_head_sha, "feat/missing-callers-3");
    req3.hub_session_id = Some("hub".into());
    let gate3 = run_pr_gate(&deps3, req3).await.unwrap();
    assert_eq!(gate3.revise_rounds, 2);
    assert_eq!(gate3.status, PrGateStatus::Escalated);
}

fn compare_workflow_and_host_checks(
    check_yml: &str,
    privacy_yml: &str,
    sandboxed: &[HostCheckCommand],
    skipped: &[(HostCheckCommand, &str)],
) -> std::result::Result<(), String> {
    let mut expected_from_workflows = Vec::new();
    let lines: Vec<&str> = check_yml.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        let after_run = trimmed
            .strip_prefix("- run:")
            .or_else(|| trimmed.strip_prefix("run:"));
        if let Some(rest) = after_run {
            let block_anchor_indent = if trimmed.starts_with("- run:") {
                indent + 2
            } else {
                indent
            };
            let rest = rest.trim();
            if matches!(rest, "|" | "|-" | "|+") {
                i += 1;
                while i < lines.len() {
                    let sub = lines[i];
                    let sub_trimmed = sub.trim();
                    if sub_trimmed.is_empty() {
                        i += 1;
                        continue;
                    }
                    let sub_indent = sub.len() - sub.trim_start().len();
                    if sub_indent <= block_anchor_indent {
                        break;
                    }
                    if !sub_trimmed.starts_with('#')
                        && !sub_trimmed.starts_with("rustup ")
                        && !sub_trimmed.starts_with("npm ci")
                    {
                        expected_from_workflows.push(sub_trimmed.to_owned());
                    }
                    i += 1;
                }
                continue;
            } else if !rest.is_empty()
                && !rest.starts_with("npm ci")
                && !rest.starts_with("rustup ")
            {
                expected_from_workflows.push(rest.to_owned());
            }
        }
        i += 1;
    }
    if !privacy_yml.contains("scripts/privacy-scan.sh") {
        return Err("privacy-scan.yml missing scripts/privacy-scan.sh".to_owned());
    }
    expected_from_workflows.push("scripts/privacy-scan.sh".to_owned());

    let cmd_str = |c: &HostCheckCommand| {
        let mut parts = vec![c.program.as_str()];
        parts.extend(c.args.iter().map(String::as_str));
        parts.join(" ")
    };
    let sandboxed_cmds: Vec<String> = sandboxed.iter().map(cmd_str).collect();
    let skipped_cmds: Vec<(String, &str)> = skipped.iter().map(|(c, r)| (cmd_str(c), *r)).collect();

    for expected in &expected_from_workflows {
        let in_sandboxed = sandboxed_cmds.contains(expected);
        let skip_entry = skipped_cmds.iter().find(|(c, _)| c == expected);
        match (in_sandboxed, skip_entry) {
            (true, Some(_)) => {
                return Err(format!(
                    "workflow check command appears in both sandboxed and skipped lists: {expected:?}"
                ));
            }
            (false, None) => {
                return Err(format!(
                    "workflow check command missing from sandboxed subset and skip list: {expected:?}"
                ));
            }
            (false, Some((_, reason))) if reason.trim().is_empty() => {
                return Err(format!(
                    "skipped workflow check command {expected:?} has empty skip reason"
                ));
            }
            _ => {}
        }
    }
    for code in &sandboxed_cmds {
        if !expected_from_workflows.contains(code) {
            return Err(format!(
                "sandboxed host check not in .github/workflows: {code:?} (workflows have {expected_from_workflows:?})"
            ));
        }
    }
    for (code, _) in &skipped_cmds {
        if !expected_from_workflows.contains(code) {
            return Err(format!(
                "skipped host check not in .github/workflows: {code:?} (workflows have {expected_from_workflows:?})"
            ));
        }
    }
    Ok(())
}

#[test]
fn ci_aligned_host_checks_match_github_workflows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let check_yml = std::fs::read_to_string(root.join(".github/workflows/check.yml")).unwrap();
    let privacy_yml =
        std::fs::read_to_string(root.join(".github/workflows/privacy-scan.yml")).unwrap();
    let ui_pkg: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("apps/polyclave-app/ui/package.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        ui_pkg["scripts"]["typecheck"].as_str(),
        Some("tsc --noEmit"),
        "UI typecheck script must stay tsc --noEmit"
    );

    let full_checks = ci_aligned_host_checks();

    // RealHostCheckRunner::ci_aligned() with all prerequisites present runs exactly the
    // sandboxed subset and records every other CI check as skipped ("left to the host gate and CI").
    let full_wt = tempfile::tempdir().unwrap();
    std::fs::write(full_wt.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::create_dir_all(full_wt.path().join("apps/polyclave-app/ui")).unwrap();
    std::fs::write(
        full_wt.path().join("apps/polyclave-app/ui/package.json"),
        "{}",
    )
    .unwrap();
    std::fs::create_dir_all(full_wt.path().join("scripts")).unwrap();
    std::fs::write(
        full_wt.path().join("scripts/privacy-scan.sh"),
        "#!/bin/sh\n",
    )
    .unwrap();

    let runner = RealHostCheckRunner::ci_aligned();
    let rust_only = runner.commands_for_range(&["crates/polyclave-hub/src/pr_gate.rs".into()]);
    assert_eq!(rust_only, full_checks);
    let with_ui =
        runner.commands_for_range(&["apps/polyclave-app/ui/src/views/inspector.ts".into()]);
    assert_eq!(with_ui, full_checks);

    let mut runner_sandboxed = Vec::new();
    let mut runner_skipped = Vec::new();
    for cmd in runner.commands_for_range(&[]) {
        match runner.skip_reason_for_check(full_wt.path(), &cmd) {
            None => runner_sandboxed.push(cmd),
            Some(reason) => runner_skipped.push((cmd, reason)),
        }
    }
    let skipped_refs: Vec<(HostCheckCommand, &str)> = runner_skipped
        .iter()
        .map(|(cmd, reason)| (cmd.clone(), reason.as_str()))
        .collect();
    compare_workflow_and_host_checks(&check_yml, &privacy_yml, &runner_sandboxed, &skipped_refs)
        .unwrap();
    for (_, got_reason) in &runner_skipped {
        assert_eq!(got_reason, LEFT_TO_HOST_GATE_AND_CI_REASON);
    }

    // Mutation test: adding an extra command inside a multi-line `run: |` block fails comparison
    // unless that step is in the sandboxed subset or the skip list.
    let mutated = check_yml.replacen(
        "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts",
        "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts\n          cargo test --locked -p polyclave-core --smoke-extra",
        1,
    );
    assert_ne!(mutated, check_yml);
    let drift =
        compare_workflow_and_host_checks(&mutated, &privacy_yml, &runner_sandboxed, &skipped_refs)
            .unwrap_err();
    assert!(
        drift.contains("cargo test --locked -p polyclave-core --smoke-extra"),
        "{drift}"
    );
}

struct JobScratchFixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    mirror: PathBuf,
    base_sha: String,
    #[cfg(target_os = "macos")]
    c1_sha: String,
    c2_sha: String,
    store: Store,
}

fn setup_job_branch_scratch(job_branch: &str) -> JobScratchFixture {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.eol", "lf"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "main base"]);
    let base_sha = git(&repo, &["rev-parse", "HEAD"]);

    git(&repo, &["checkout", "-b", job_branch]);
    std::fs::write(repo.join("src/one.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "commit",
            "-m",
            "task 1 commit",
            "--trailer",
            "Run-Id: r00000001",
        ],
    );
    let c1_sha = git(&repo, &["rev-parse", "HEAD"]);

    std::fs::write(repo.join("src/two.rs"), "pub fn two() -> i32 { 2 }\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "commit",
            "-m",
            "task 2 commit",
            "--trailer",
            "Run-Id: r00000002",
        ],
    );
    let c2_sha = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "main"]);

    let mirror = dir.path().join("mirror.git");
    git(
        dir.path(),
        &[
            "clone",
            "--bare",
            repo.to_str().unwrap(),
            mirror.to_str().unwrap(),
        ],
    );
    let mirror = polyclave_os::canonical_real_path(&mirror).unwrap();
    let repo = polyclave_os::canonical_real_path(&repo).unwrap();

    let store = Store::open(dir.path().join("ledger")).unwrap();
    let repo_str = repo.to_string_lossy().into_owned();
    let mirror_str = mirror.to_string_lossy().into_owned();
    let job_branch_owned = job_branch.to_owned();
    let base_clone = base_sha.clone();
    #[cfg(target_os = "macos")]
    let c1_clone = c1_sha.clone();
    #[cfg(not(target_os = "macos"))]
    let c1_clone = c1_sha;
    let c2_clone = c2_sha.clone();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','test','codex_cli','[]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','hub','hub',?1,'p','test','now'),
                       ('w1','w1','worker',?1,'p','gpt-5.3-codex','now'),
                       ('w2','w2','worker',?1,'p','gpt-5.3-codex','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-job','hub',?1,'Job B1','{\"goal\":\"deliver job\",\"allowed_paths\":[\"src/**\"]}','explicit_user',6,2,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                 VALUES('r00000001','t-job','hub','w1','req-1',?1,'codex','gpt-5.3-codex','task 1',?2,'main',?3,?4,'done','now','now'),
                       ('r00000002','t-job','hub','w2','req-2',?1,'codex','gpt-5.3-codex','task 2',?2,?5,?4,?6,'done','now','now')",
                [&repo_str, &mirror_str, &base_clone, &c1_clone, &job_branch_owned, &c2_clone],
            )?;
            db.execute(
                "INSERT INTO run_publish_origins(run_id,urls_json,push_urls_json,captured_at)
                 VALUES('r00000002','[\"https://github.com/org/repo.git\"]','[]','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    JobScratchFixture {
        _dir: dir,
        repo,
        mirror,
        base_sha,
        #[cfg(target_os = "macos")]
        c1_sha,
        c2_sha,
        store,
    }
}

struct CapturingJobReviewer {
    verdicts: Mutex<Vec<ReviewVerdict>>,
    seen: Mutex<Vec<ReviewWorktreeRequest>>,
}

impl ReviewerExecutor for CapturingJobReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome>> {
        let verdict = self.verdicts.lock().unwrap().remove(0);
        self.seen.lock().unwrap().push(req);
        Box::pin(async move {
            Ok(ReviewOutcome {
                verdict,
                comments: match verdict {
                    ReviewVerdict::Approve => COMPLETE_REVIEW_REPORT.to_owned(),
                    ReviewVerdict::Revise => {
                        "Please fix findings.\nVERDICT: REQUEST CHANGES".to_owned()
                    }
                },
            })
        })
    }
}

fn job_branch_request(
    fix: &JobScratchFixture,
    job_branch: &str,
    head_sha: &str,
    scm_policy: ScmPolicy,
) -> RunPrGateRequest {
    RunPrGateRequest {
        kind: PrGateKind::JobBranch,
        scm_policy,
        merger_login: None,
        review_mode: Some(ReviewMode::DailyHeterogeneous),
        max_revise_rounds: None,
        run_id: "r00000002".into(),
        hub_session_id: Some("hub".into()),
        repo_cwd: Some(fix.repo.clone()),
        cargo_target_dir: None,
        mirror_path: fix.mirror.clone(),
        repo_slug: if scm_policy == ScmPolicy::LocalOnly {
            "local/repo".into()
        } else {
            "org/repo".into()
        },
        branch: job_branch.into(),
        base_branch: "main".into(),
        base_sha: fix.base_sha.clone(),
        head_sha: head_sha.to_owned(),
        pr_title: "Job B1".into(),
        pr_body: String::new(),
        touched_paths: vec!["src/**".into()],
        is_high_risk: false,
        reviewers: vec![ReviewerSpec {
            reasoning_effort: None,
            vendor: Vendor::Claude,
            model: "claude-sonnet-4-6".into(),
        }],
        work_list: Some("Job B1 work list: check callers and safety".into()),
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_real_path_reviews_two_commits_runs_checks_and_stops_at_approval() {
    let fix = setup_job_branch_scratch("lead/gate-local");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
        seen: Mutex::new(Vec::new()),
    });
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let check_runner = Arc::new(RealHostCheckRunner::with_commands(vec![
        HostCheckCommand {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                "test -f src/one.rs && test -f src/two.rs && test -z \"$GITHUB_TOKEN\" && test -z \"$GH_TOKEN\" && test -z \"$POLYCLAVE_PUBLISH_TOKEN\" && echo checks-ok".into(),
            ],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
        HostCheckCommand {
            program: "git".into(),
            args: vec!["rev-parse".into(), "HEAD".into()],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
    ]));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: Some(check_runner),
    };
    let req = job_branch_request(&fix, "lead/gate-local", &fix.c2_sha, ScmPolicy::LocalOnly);
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    assert_eq!(admitted.kind, PrGateKind::JobBranch);
    assert_eq!(admitted.job_branch.as_deref(), Some("lead/gate-local"));

    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.head_sha, fix.c2_sha);
    assert!(!gate.auto_merge_armed);
    assert!(pusher.pushed.lock().unwrap().is_empty());

    let seen = reviewer.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].base_sha, fix.base_sha);
    assert_eq!(seen[0].head_sha, fix.c2_sha);
    assert!(seen[0].range_overview.contains(&fix.c1_sha));
    assert!(seen[0].range_overview.contains(&fix.c2_sha));
    assert!(seen[0].chunk_text.contains("pub fn one()"));
    assert!(seen[0].chunk_text.contains("pub fn two()"));
    assert_eq!(
        seen[0].work_list.as_deref(),
        Some("Job B1 work list: check callers and safety")
    );

    assert_eq!(gate.host_checks.len(), 2);
    assert!(gate
        .host_checks
        .iter()
        .all(|c| c.passed && c.exit_status == 0));
    assert!(gate.host_checks[0].output.contains("checks-ok"));
    assert_eq!(gate.host_checks[1].output.trim(), fix.c2_sha);
}

#[tokio::test]
async fn job_branch_gate_on_single_account_never_pushes_or_opens_pr() {
    let fix = setup_job_branch_scratch("lead/gh-no-push");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let scm = RacingScm::new(EnableAnswer::Armed);
    let pusher = Arc::new(MockPusher {
        pushed: Mutex::new(Vec::new()),
    });
    let check_runner = Arc::new(RealHostCheckRunner::with_commands(vec![HostCheckCommand {
        program: "git".into(),
        args: vec!["status".into(), "--short".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    }]));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: pusher.clone(),
        check_runner: Some(check_runner),
    };
    let req = job_branch_request(
        &fix,
        "lead/gh-no-push",
        &fix.c2_sha,
        ScmPolicy::SingleAccount,
    );
    let gate = run_pr_gate(&deps, req).await.unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.pr_number, None);
    assert!(pusher.pushed.lock().unwrap().is_empty(), "must never push");
    assert!(
        scm.ops().is_empty(),
        "must never touch GitHub: {:?}",
        scm.ops()
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_failing_check_keeps_gate_and_names_command() {
    let fix = setup_job_branch_scratch("lead/failing-check");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let failing_cmd = "sh -c echo check-boom >&2; exit 7";
    let check_runner = Arc::new(RealHostCheckRunner::with_commands(vec![
        HostCheckCommand {
            program: "git".into(),
            args: vec!["rev-parse".into(), "HEAD".into()],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
        HostCheckCommand {
            program: "sh".into(),
            args: vec!["-c".into(), "echo check-boom >&2; exit 7".into()],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
    ]));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(check_runner),
    };
    let req = job_branch_request(
        &fix,
        "lead/failing-check",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let gate = run_pr_gate(&deps, req).await.unwrap();

    assert_ne!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status, PrGateStatus::AwaitingChecks);
    assert!(
        gate.status_detail
            .as_deref()
            .is_some_and(|d| d.contains(failing_cmd)),
        "expected failing command in detail: {:?}",
        gate.status_detail
    );
    assert_eq!(gate.host_checks.len(), 2);
    assert!(gate.host_checks[0].passed);
    assert!(!gate.host_checks[1].passed);
    assert_eq!(gate.host_checks[1].exit_status, 7);
    assert!(gate.host_checks[1].output.contains("check-boom"));
    assert!(
        fix.store
            .hub_messages("hub")
            .unwrap()
            .iter()
            .any(|m| m.text.contains(failing_cmd)),
        "Hub notice must name failing command"
    );
}

#[tokio::test]
async fn job_branch_gate_over_24_chunks_refuses_before_any_review() {
    let fix = setup_job_branch_scratch("lead/too-big");
    let work = fix._dir.path().join("big-work");
    git(
        fix._dir.path(),
        &[
            "clone",
            fix.mirror.to_str().unwrap(),
            work.to_str().unwrap(),
        ],
    );
    git(&work, &["config", "user.name", "Test"]);
    git(&work, &["config", "user.email", "test@example.invalid"]);
    git(&work, &["checkout", "lead/too-big"]);
    let big: String = (0..(MAX_REVIEW_CHUNKS + 2) * REVIEW_CHUNK_BYTES / 16)
        .map(|i| format!("// line {i:08}\n"))
        .collect();
    std::fs::write(work.join("src/big.rs"), &big).unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "huge commit"]);
    let big_sha = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &[
            "push",
            fix.mirror.to_str().unwrap(),
            "HEAD:refs/heads/lead/too-big",
        ],
    );
    let plan = review_plan(&fix.mirror, &fix.base_sha, &big_sha).unwrap();
    assert!(plan.too_large);
    let chunk_count = plan.chunks.len();

    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![]),
        seen: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req = job_branch_request(&fix, "lead/too-big", &big_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(
        reviewer.seen.lock().unwrap().is_empty(),
        "must never review part of range"
    );
    let detail = gate.status_detail.unwrap();
    assert!(detail.contains(&chunk_count.to_string()), "{detail}");
    assert!(detail.contains("24"), "{detail}");
}

struct JobCommitRevise {
    mirror: PathBuf,
    work: PathBuf,
    next_shas: Mutex<Vec<String>>,
}

impl WorkerReviseExecutor for JobCommitRevise {
    fn bounce_scope_violation<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _violations: &'a [String],
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { Err(Error::Policy) })
    }
    fn revise_pr<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _review_comments: &'a str,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async { Err(Error::Policy) })
    }
    fn revise_job_branch<'a>(
        &'a self,
        _gate: &'a PrGateDto,
        _review_comments: &'a str,
    ) -> BoxFuture<'a, Result<String>> {
        let mut queue = self.next_shas.lock().unwrap();
        let sha = queue.remove(0);
        let _ = (&self.mirror, &self.work);
        Box::pin(async move { Ok(sha) })
    }
}

#[tokio::test]
async fn job_branch_gate_revise_advances_fast_forward_and_escalates_on_third_round_and_non_ff() {
    // A. 2 fast-forward revise rounds advance lead/gate-local; 3rd Revise escalates with diff and findings.
    let fix = setup_job_branch_scratch("lead/revise-ff");
    let work = fix._dir.path().join("revise-work");
    git(
        fix._dir.path(),
        &[
            "clone",
            fix.mirror.to_str().unwrap(),
            work.to_str().unwrap(),
        ],
    );
    git(&work, &["config", "user.name", "Test"]);
    git(&work, &["config", "user.email", "test@example.invalid"]);
    git(&work, &["checkout", "lead/revise-ff"]);

    std::fs::write(work.join("src/one.rs"), "pub fn one() -> i32 { 10 }\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "fix round 1"]);
    let c3 = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/fix1"],
    );

    std::fs::write(work.join("src/two.rs"), "pub fn two() -> i32 { 20 }\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "fix round 2"]);
    let c4 = git(&work, &["rev-parse", "HEAD"]);
    git(
        &work,
        &["push", fix.mirror.to_str().unwrap(), "HEAD:refs/heads/fix2"],
    );

    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![
            ReviewVerdict::Revise,
            ReviewVerdict::Revise,
            ReviewVerdict::Revise,
        ]),
        seen: Mutex::new(Vec::new()),
    });
    let revise = Arc::new(JobCommitRevise {
        mirror: fix.mirror.clone(),
        work: work.clone(),
        next_shas: Mutex::new(vec![c3.clone(), c4.clone()]),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: reviewer.clone(),
        worker_revise: Some(revise),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req = job_branch_request(&fix, "lead/revise-ff", &fix.c2_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();

    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert_eq!(gate.revise_rounds, 2);
    assert_eq!(gate.head_sha, c4);
    assert_eq!(
        git(&fix.repo, &["rev-parse", "refs/heads/lead/revise-ff"]),
        c4,
        "lead/revise-ff must have advanced by fast-forward across fix rounds"
    );
    let report = gate.escalation_report.unwrap();
    assert!(report.what_happened.contains(&fix.base_sha));
    assert!(report.what_happened.contains(&c4));
    assert!(report.what_happened.contains("Please fix findings."));

    // B. Non-fast-forward revise result is refused and escalates without moving lead/non-ff.
    let fix_b = setup_job_branch_scratch("lead/non-ff");
    let work_b = fix_b._dir.path().join("non-ff-work");
    git(
        fix_b._dir.path(),
        &[
            "clone",
            fix_b.mirror.to_str().unwrap(),
            work_b.to_str().unwrap(),
        ],
    );
    git(&work_b, &["config", "user.name", "Test"]);
    git(&work_b, &["config", "user.email", "test@example.invalid"]);
    git(&work_b, &["checkout", "-b", "diverged", &fix_b.base_sha]);
    std::fs::write(work_b.join("src/side.rs"), "pub fn side() {}\n").unwrap();
    git(&work_b, &["add", "."]);
    git(&work_b, &["commit", "-m", "diverged"]);
    let side = git(&work_b, &["rev-parse", "HEAD"]);
    git(
        &work_b,
        &[
            "push",
            fix_b.mirror.to_str().unwrap(),
            "HEAD:refs/heads/diverged",
        ],
    );

    let deps_b = PrGateDeps {
        store: fix_b.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Revise]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: Some(Arc::new(JobCommitRevise {
            mirror: fix_b.mirror.clone(),
            work: work_b,
            next_shas: Mutex::new(vec![side]),
        })),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req_b = job_branch_request(&fix_b, "lead/non-ff", &fix_b.c2_sha, ScmPolicy::LocalOnly);
    let gate_b = run_pr_gate(&deps_b, req_b).await.unwrap();
    assert_eq!(gate_b.status, PrGateStatus::Escalated);
    assert_eq!(gate_b.head_sha, fix_b.c2_sha);
    assert_eq!(
        git(&fix_b.repo, &["rev-parse", "refs/heads/lead/non-ff"]),
        fix_b.c2_sha
    );
    assert!(gate_b
        .status_detail
        .as_deref()
        .is_some_and(|d| d.contains("not a fast-forward")));
}

#[tokio::test]
async fn job_branch_gate_requires_reviewer_and_refuses_github_approval() {
    let fix = setup_job_branch_scratch("lead/gh-approve-refuse");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(RealHostCheckRunner::with_commands(vec![
            HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]))),
    };

    // ReviewMode::Off must be refused on job-branch gates.
    let mut off_req = job_branch_request(
        &fix,
        "lead/gh-approve-refuse",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    off_req.review_mode = Some(ReviewMode::Off);
    assert!(matches!(
        admit_pr_gate(&deps.store, &off_req),
        Err(Error::Policy)
    ));

    // GitHub-mode job-branch gate reaches awaiting_human_approval, then approval is refused.
    let req = job_branch_request(
        &fix,
        "lead/gh-approve-refuse",
        &fix.c2_sha,
        ScmPolicy::SingleAccount,
    );
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    let err = approve_pr_gate(&deps, &gate.id, &gate.head_sha, None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Http { status: 409, ref detail } if detail == "GitHub push for job-branch gates is a later job"),
        "{err:?}"
    );
    assert!(scm.ops().is_empty());
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn host_checks_set_shared_cargo_target_dir_and_enforce_cache_free_space_guard() {
    let fix = setup_job_branch_scratch("lead/cargo-cache");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let cache_dir = fix._dir.path().join("polyclave-cache");
    let shared_target = polyclave_core::worktree::shared_cargo_target_dir(&cache_dir, &fix.repo);
    assert!(shared_target.starts_with(&cache_dir));
    assert_ne!(shared_target, fix.repo.join("target"));

    // 1. Free-space guard below min_free_bytes refuses `cargo` checks before running them.
    polyclave_core::runs::write_min_free_bytes(&fix.store, 100).unwrap();
    let low_runner = RealHostCheckRunner::with_commands(vec![HostCheckCommand {
        program: "cargo".into(),
        args: vec!["--version".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    }])
    .with_cargo_target_dir(shared_target.clone())
    .with_free_space_guard(fix.store.clone(), |_| Ok(90));
    let low_deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(low_runner)),
    };
    let low_req = job_branch_request(&fix, "lead/cargo-cache", &fix.c2_sha, ScmPolicy::LocalOnly);
    let low_gate = run_pr_gate(&low_deps, low_req).await.unwrap();
    assert_eq!(low_gate.status, PrGateStatus::AwaitingChecks);
    assert_eq!(low_gate.host_checks.len(), 1);
    assert!(!low_gate.host_checks[0].passed);
    assert!(
        low_gate.host_checks[0].output.contains("90")
            && low_gate.host_checks[0].output.contains("100"),
        "{}",
        low_gate.host_checks[0].output
    );

    // 2. Above threshold: `CARGO_TARGET_DIR` points to the host-owned per-project cache dir,
    // NOT the checkout's `target/`.
    let fix2 = setup_job_branch_scratch("lead/cargo-cache-ok");
    fix2.store
        .set_job_branch_host_checks_enabled(fix2.repo.to_str().unwrap(), true)
        .unwrap();
    let cache_dir2 = fix2._dir.path().join("polyclave-cache");
    let shared_target2 = polyclave_core::worktree::shared_cargo_target_dir(&cache_dir2, &fix2.repo);
    let ok_runner = RealHostCheckRunner::with_commands(vec![HostCheckCommand {
        program: "sh".into(),
        args: vec!["-c".into(), "printf '%s' \"$CARGO_TARGET_DIR\"".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    }])
    .with_cargo_target_dir(shared_target2.clone())
    .with_free_space_guard(fix2.store.clone(), |_| Ok(200));
    let ok_deps = PrGateDeps {
        store: fix2.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(ok_runner)),
    };
    let mut ok_req = job_branch_request(
        &fix2,
        "lead/cargo-cache-ok",
        &fix2.c2_sha,
        ScmPolicy::LocalOnly,
    );
    ok_req.cargo_target_dir = Some(shared_target2.clone());
    let ok_gate = run_pr_gate(&ok_deps, ok_req).await.unwrap();
    assert_eq!(ok_gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(ok_gate.host_checks.len(), 1);
    assert!(ok_gate.host_checks[0].passed);
    assert_eq!(
        Path::new(ok_gate.host_checks[0].output.trim()),
        shared_target2.as_path()
    );
    assert!(!fix2.repo.join("target").exists());
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn ui_host_checks_reuse_matching_node_modules_and_fail_when_missing_or_stale() {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let checkout = root.join("checkout");
    let ui_rel = "apps/polyclave-app/ui";
    std::fs::create_dir_all(checkout.join(ui_rel)).unwrap();
    git(&checkout, &["init", "-b", "main", "--template="]);
    git(&checkout, &["config", "user.name", "Test"]);
    git(&checkout, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(
        checkout.join(ui_rel).join("package-lock.json"),
        "{\"lockfileVersion\":3,\"name\":\"ui\"}\n",
    )
    .unwrap();
    std::fs::write(
        checkout.join(ui_rel).join("index.ts"),
        "export const v = 1;\n",
    )
    .unwrap();
    git(&checkout, &["add", "."]);
    git(&checkout, &["commit", "-m", "base ui"]);
    let base_sha = git(&checkout, &["rev-parse", "HEAD"]);

    git(&checkout, &["checkout", "-b", "lead/ui-check"]);
    std::fs::write(
        checkout.join(ui_rel).join("index.ts"),
        "export const v = 2;\n",
    )
    .unwrap();
    git(&checkout, &["add", "."]);
    git(&checkout, &["commit", "-m", "ui change"]);
    let head_sha = git(&checkout, &["rev-parse", "HEAD"]);
    git(&checkout, &["checkout", "main"]);

    let mirror = root.join("mirror.git");
    git(
        &root,
        &[
            "clone",
            "--bare",
            checkout.to_str().unwrap(),
            mirror.to_str().unwrap(),
        ],
    );

    let ui_cmd = HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "test -L node_modules && cat node_modules/marker.txt".into(),
        ],
        workdir_rel: Some(ui_rel.into()),
        when_touches_prefix: Some(ui_rel.into()),
        pass_base_sha: false,
        env: Vec::new(),
    };
    let runner = RealHostCheckRunner::with_commands(vec![ui_cmd.clone()])
        .with_project_checkout(checkout.clone());

    // Branch 1: `node_modules` missing in checkout -> UI check FAILS with clear message.
    let missing =
        WorktreeManager::with_disposable_review_worktree_async(&mirror, &head_sha.clone(), {
            let runner = &runner;
            let base = base_sha.clone();
            let head = head_sha.clone();
            let cmd = ui_cmd.clone();
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(!missing.passed);
    assert!(
        missing.output.contains("node_modules missing or stale"),
        "{}",
        missing.output
    );

    // Create checkout's `node_modules` with identical `package-lock.json` -> reused via symlink, passes!
    std::fs::create_dir_all(checkout.join(ui_rel).join("node_modules")).unwrap();
    std::fs::write(
        checkout.join(ui_rel).join("node_modules/marker.txt"),
        "reused-ok",
    )
    .unwrap();
    let matched =
        WorktreeManager::with_disposable_review_worktree_async(&mirror, &head_sha.clone(), {
            let runner = &runner;
            let base = base_sha.clone();
            let head = head_sha.clone();
            let cmd = ui_cmd.clone();
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(matched.passed, "{}", matched.output);
    assert_eq!(matched.output.trim(), "reused-ok");
    // Disposable worktree cleanup must never delete the checkout's `node_modules`.
    assert_eq!(
        std::fs::read_to_string(checkout.join(ui_rel).join("node_modules/marker.txt")).unwrap(),
        "reused-ok"
    );

    // Branch 2: checkout's `package-lock.json` differs from gate head -> FAILS with "node_modules missing or stale".
    std::fs::write(
        checkout.join(ui_rel).join("package-lock.json"),
        "{\"lockfileVersion\":3,\"name\":\"ui-stale\"}\n",
    )
    .unwrap();
    let stale =
        WorktreeManager::with_disposable_review_worktree_async(&mirror, &head_sha.clone(), {
            let runner = &runner;
            let base = base_sha.clone();
            let head = head_sha.clone();
            let cmd = ui_cmd;
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(!stale.passed);
    assert!(
        stale.output.contains("node_modules missing or stale"),
        "{}",
        stale.output
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_restart_during_awaiting_checks_reruns_unfinished_check_without_duplicate_review(
) {
    let fix = setup_job_branch_scratch("lead/restart-checks");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let cache_dir = fix._dir.path().join("polyclave-cache");
    let shared_target = polyclave_core::worktree::shared_cargo_target_dir(&cache_dir, &fix.repo);
    std::fs::create_dir_all(&shared_target).unwrap();
    let shared_target = polyclave_os::canonical_real_path(&shared_target).unwrap();
    let mut req = job_branch_request(
        &fix,
        "lead/restart-checks",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    req.cargo_target_dir = Some(shared_target.clone());
    let (admitted, _) = admit_pr_gate(&fix.store, &req).unwrap();

    // Simulate completed review and transition to AwaitingChecks before the crash.
    fix.store
        .set_pr_gate_status(&admitted.id, PrGateStatus::Reviewing)
        .unwrap();
    let reviewed = fix
        .store
        .record_pr_review(
            &admitted.id,
            NewPrReview {
                coverage: Some(
                    coverage(
                        &review_plan(&fix.mirror, &fix.base_sha, &fix.c2_sha).unwrap(),
                        &fix.base_sha,
                        &fix.c2_sha,
                    )
                    .unwrap(),
                ),
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: fix.c2_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.into(),
                github_review_id: None,
            },
        )
        .unwrap();
    assert_eq!(reviewed.reviews.len(), 1);
    fix.store
        .set_pr_gate_status(&admitted.id, PrGateStatus::AwaitingChecks)
        .unwrap();

    // Simulate a started-but-unfinished check row left behind by a crash during AwaitingChecks.
    let counter_file = shared_target.join("check-runs.txt");
    let cmd = HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            format!(
                "echo run >> '{}' && echo recovered-ok",
                counter_file.display()
            ),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let display_cmd = cmd.display_command();
    fix.store
        .begin_pr_gate_check(&admitted.id, &fix.c2_sha, &display_cmd)
        .unwrap();

    // A check row without a finished status must never be reported as a pass.
    let pre_recovery = fix.store.pr_gate(&admitted.id).unwrap();
    assert_eq!(pre_recovery.host_checks.len(), 1);
    assert!(!pre_recovery.host_checks[0].passed);

    // `recover_stalled_pr_gates` does NOT escalate job-branch gates (they pushed nothing).
    assert_eq!(recover_stalled_pr_gates(&fix.store).unwrap(), 0);
    let after_stalled_scan = fix.store.pr_gate(&admitted.id).unwrap();
    assert_eq!(after_stalled_scan.status, PrGateStatus::AwaitingChecks);

    // Resume the job-branch gate after daemon restart: reviewer must NOT be called again,
    // the unfinished check must rerun from scratch, and the gate ends at awaiting_human_approval.
    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![]),
        seen: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(RealHostCheckRunner::with_commands(vec![cmd]))),
    };
    let settled = recover_and_resume_job_branch_gate(&deps, after_stalled_scan, req)
        .await
        .unwrap();

    assert_eq!(
        settled.status,
        PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert!(
        reviewer.seen.lock().unwrap().is_empty(),
        "existing review must not be re-run or duplicated"
    );
    assert_eq!(settled.reviews.len(), 1);
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
    assert_eq!(settled.host_checks[0].exit_status, 0);
    assert!(settled.host_checks[0].output.contains("recovered-ok"));
    let runs_recorded = std::fs::read_to_string(&counter_file).unwrap();
    assert_eq!(runs_recorded.lines().count(), 1);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_awaiting_checks_resumes_without_reviewer_lookup() {
    let fix = setup_job_branch_scratch("lead/resume-no-reviewer");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let mut req = job_branch_request(
        &fix,
        "lead/resume-no-reviewer",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, _) = admit_pr_gate(&fix.store, &req).unwrap();
    fix.store
        .set_pr_gate_status(&admitted.id, PrGateStatus::Reviewing)
        .unwrap();
    fix.store
        .record_pr_review(
            &admitted.id,
            NewPrReview {
                coverage: Some(
                    coverage(
                        &review_plan(&fix.mirror, &fix.base_sha, &fix.c2_sha).unwrap(),
                        &fix.base_sha,
                        &fix.c2_sha,
                    )
                    .unwrap(),
                ),
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: fix.c2_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.into(),
                github_review_id: None,
            },
        )
        .unwrap();
    let awaiting = fix
        .store
        .set_pr_gate_status(&admitted.id, PrGateStatus::AwaitingChecks)
        .unwrap();

    // Clear configured reviewers from the request; no role presets exist in the store either.
    req.reviewers.clear();

    struct NeverCalledReviewer;
    impl ReviewerExecutor for NeverCalledReviewer {
        fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
            panic!("reviewer availability must not be checked when resuming AwaitingChecks")
        }
        fn run_review<'a>(
            &'a self,
            _req: ReviewWorktreeRequest,
        ) -> BoxFuture<'a, Result<ReviewOutcome>> {
            panic!("reviewer must not run when resuming AwaitingChecks")
        }
    }

    let cmd = HostCheckCommand {
        program: "git".into(),
        args: vec!["rev-parse".into(), "HEAD".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(NeverCalledReviewer),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(RealHostCheckRunner::with_commands(vec![cmd]))),
    };

    let settled = recover_and_resume_job_branch_gate(&deps, awaiting, req)
        .await
        .unwrap();
    assert_eq!(settled.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(settled.reviews.len(), 1);
    assert_eq!(settled.host_checks.len(), 1);
    assert!(settled.host_checks[0].passed);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn ci_aligned_host_checks_include_browser_channel_and_report_missing_browser() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let check_yml = std::fs::read_to_string(root.join(".github/workflows/check.yml")).unwrap();
    let checks = ci_aligned_host_checks();
    let browser_cmd = checks
        .iter()
        .find(|c| c.program == "npm" && c.args == ["run", "test:browser"])
        .expect("ci_aligned_host_checks must match check.yml Offline UI browser checks step");
    assert!(check_yml.contains("POLYCLAVE_BROWSER_CHANNEL: chrome"));
    assert_eq!(
        browser_cmd.env,
        vec![("POLYCLAVE_BROWSER_CHANNEL".to_owned(), "chrome".to_owned())]
    );

    let fix = setup_job_branch_scratch("lead/missing-browser");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let runner = RealHostCheckRunner::with_commands(Vec::new());

    // 1. Missing Playwright Chromium reports "browser not installed".
    let missing_chromium = HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "echo 'browserType.launch: Executable doesn'\''t exist at /ms-playwright/chromium/chrome\nPlease run the following command to download new browsers:\n    npx playwright install' >&2; exit 1 # test:browser".into(),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let out1 =
        WorktreeManager::with_disposable_review_worktree_async(&fix.mirror, &fix.c2_sha.clone(), {
            let runner = &runner;
            let base = fix.base_sha.clone();
            let head = fix.c2_sha.clone();
            let cmd = missing_chromium.clone();
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(!out1.passed);
    assert!(
        out1.output.starts_with("browser not installed"),
        "{}",
        out1.output
    );

    // 2. Missing Chrome channel reports "browser not installed".
    let missing_chrome = HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "echo \"browserType.launch: Chromium distribution 'chrome' is not found at /Applications/Google Chrome.app\" >&2; exit 1 # test:browser".into(),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let out2 =
        WorktreeManager::with_disposable_review_worktree_async(&fix.mirror, &fix.c2_sha.clone(), {
            let runner = &runner;
            let base = fix.base_sha.clone();
            let head = fix.c2_sha.clone();
            let cmd = missing_chrome;
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(!out2.passed);
    assert!(
        out2.output.starts_with("browser not installed"),
        "{}",
        out2.output
    );

    // 3. Configured POLYCLAVE_CHROMIUM pointing to a missing binary fails immediately with "browser not installed".
    let missing_path_cmd = HostCheckCommand {
        program: "sh".into(),
        args: vec!["-c".into(), "echo should-not-run # test:browser".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: vec![(
            "POLYCLAVE_CHROMIUM".into(),
            fix._dir
                .path()
                .join("no-such-browser")
                .to_string_lossy()
                .into_owned(),
        )],
    };
    let out3 =
        WorktreeManager::with_disposable_review_worktree_async(&fix.mirror, &fix.c2_sha.clone(), {
            let runner = &runner;
            let base = fix.base_sha.clone();
            let head = fix.c2_sha.clone();
            let cmd = missing_path_cmd;
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(!out3.passed);
    assert!(
        out3.output.starts_with("browser not installed"),
        "{}",
        out3.output
    );

    // 4. Ordinary assertion failure in a browser check keeps its own error without mislabeling.
    let assertion_failure = HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "echo 'AssertionError: expected 1 to equal 2' >&2; exit 1 # test:browser".into(),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let out4 =
        WorktreeManager::with_disposable_review_worktree_async(&fix.mirror, &fix.c2_sha.clone(), {
            let runner = &runner;
            let base = fix.base_sha.clone();
            let head = fix.c2_sha.clone();
            let cmd = assertion_failure;
            move |wt| async move {
                runner
                    .run_check(&wt, &base, &head, &cmd)
                    .await
                    .map_err(|_| polyclave_core::GitError::Command("run check"))
            }
        })
        .await
        .unwrap();
    assert!(!out4.passed);
    assert!(
        !out4.output.contains("browser not installed"),
        "{}",
        out4.output
    );

    // 5. Gate failure detail names both the failing command and "browser not installed".
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(RealHostCheckRunner::with_commands(vec![
            missing_chromium.clone(),
        ]))),
    };
    let req = job_branch_request(
        &fix,
        "lead/missing-browser",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let failed_gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(failed_gate.status, PrGateStatus::AwaitingChecks);
    let detail = failed_gate.status_detail.as_deref().unwrap_or("");
    assert!(detail.contains("browser not installed"), "{detail}");
    assert!(
        detail.contains(&missing_chromium.display_command()),
        "{detail}"
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn host_check_streams_bounded_output_without_buffering_megabytes() {
    let fix = setup_job_branch_scratch("lead/bounded-output");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let check_runner = Arc::new(RealHostCheckRunner::with_commands(vec![HostCheckCommand {
        program: "sh".into(),
        args: vec![
            "-c".into(),
            "yes 0123456789abcdef | head -c 20971520; yes err0123456789abc | head -c 10485760 >&2; exit 0".into(),
        ],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    }]));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(check_runner),
    };
    let req = job_branch_request(
        &fix,
        "lead/bounded-output",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.host_checks.len(), 1);
    assert!(gate.host_checks[0].passed);
    assert_eq!(gate.host_checks[0].exit_status, 0);
    assert!(
        gate.host_checks[0].output.len() < 8300,
        "output len was {}",
        gate.host_checks[0].output.len()
    );
    assert!(
        gate.host_checks[0].output.contains("[output truncated]"),
        "{}",
        gate.host_checks[0].output
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_gate_host_checks_off_by_default_and_enabled_when_opted_in() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingRunner(AtomicUsize);
    impl HostCheckRunner for CountingRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let command = cmd.display_command();
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    // 1. Explicit opt-out path through execute_admitted_pr_gate.
    // The default is now platform-dependent (ON on macOS, OFF elsewhere).
    let fix_off = setup_job_branch_scratch("lead/checks-default-off");
    fix_off
        .store
        .set_job_branch_host_checks_enabled(fix_off.repo.to_str().unwrap(), false)
        .unwrap();
    assert!(!fix_off
        .store
        .job_branch_host_checks_enabled(fix_off.repo.to_str().unwrap())
        .unwrap());
    let off_runner = Arc::new(CountingRunner(AtomicUsize::new(0)));
    let deps_off = PrGateDeps {
        store: fix_off.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(off_runner.clone()),
    };
    let req_off = job_branch_request(
        &fix_off,
        "lead/checks-default-off",
        &fix_off.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted_off, selected_off) = admit_pr_gate(&deps_off.store, &req_off).unwrap();
    let gate_off = execute_admitted_pr_gate(&deps_off, admitted_off, req_off, selected_off)
        .await
        .unwrap();
    assert_eq!(gate_off.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(
        gate_off.status_detail.as_deref(),
        Some(DISABLED_HOST_CHECKS_REASON)
    );
    assert!(gate_off.host_checks.is_empty());
    assert_eq!(off_runner.0.load(Ordering::SeqCst), 0);

    // 2. Enabled path through execute_admitted_pr_gate still runs checks.
    let fix_on = setup_job_branch_scratch("lead/checks-opted-in");
    fix_on
        .store
        .set_job_branch_host_checks_enabled(fix_on.repo.to_str().unwrap(), true)
        .unwrap();
    let on_runner = Arc::new(CountingRunner(AtomicUsize::new(0)));
    let deps_on = PrGateDeps {
        store: fix_on.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(on_runner.clone()),
    };
    let req_on = job_branch_request(
        &fix_on,
        "lead/checks-opted-in",
        &fix_on.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted_on, selected_on) = admit_pr_gate(&deps_on.store, &req_on).unwrap();
    let gate_on = execute_admitted_pr_gate(&deps_on, admitted_on, req_on, selected_on)
        .await
        .unwrap();
    assert_eq!(gate_on.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate_on.status_detail, None);
    assert_eq!(gate_on.host_checks.len(), 1);
    assert!(gate_on.host_checks[0].passed);
    assert_eq!(on_runner.0.load(Ordering::SeqCst), 1);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_host_checks_sandbox_denies_network_and_credentials_and_allows_cache_write() {
    // Cases (a1), (a2), and (b) only prove sandbox denial together with positive control (c),
    // which exercises the same sandbox setup and succeeds for allowed worktree/cache writes.
    let run_sandboxed_case = |branch: &str,
                              cmd: HostCheckCommand,
                              fake_home: Option<PathBuf>,
                              cargo_target_dir: Option<PathBuf>| {
        let branch = branch.to_owned();
        async move {
            let fix = setup_job_branch_scratch(&branch);
            fix.store
                .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
                .unwrap();
            let state_token = fix._dir.path().join("device-token");
            std::fs::write(&state_token, "fixture-state-token-marker").unwrap();

            let mut runner = RealHostCheckRunner::with_commands(vec![cmd]);
            if let Some(home) = fake_home {
                runner = runner.with_home_dir(home);
            }
            let deps = PrGateDeps {
                store: fix.store.clone(),
                scm: RacingScm::new(EnableAnswer::Armed),
                reviewer: Arc::new(CapturingJobReviewer {
                    verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
                    seen: Mutex::new(Vec::new()),
                }),
                worker_revise: None,
                pusher: Arc::new(MockPusher {
                    pushed: Mutex::new(Vec::new()),
                }),
                check_runner: Some(Arc::new(runner)),
            };
            let mut req = job_branch_request(&fix, &branch, &fix.c2_sha, ScmPolicy::LocalOnly);
            req.cargo_target_dir = cargo_target_dir;
            let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
            let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
                .await
                .unwrap();
            (fix, gate)
        }
    };

    // (a1) Loopback TCP connection attempt fails with recorded reason and listener gets no connection.
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_fix_loop, gate_loop) = run_sandboxed_case(
        "lead/sb-loopback",
        HostCheckCommand {
            program: "/usr/bin/python3".into(),
            args: vec![
                "-c".into(),
                format!(
                    "import socket; socket.create_connection(('127.0.0.1', {port}), timeout=2)"
                ),
            ],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
        None,
        None,
    )
    .await;
    assert_eq!(gate_loop.status, PrGateStatus::AwaitingChecks);
    assert_eq!(gate_loop.host_checks.len(), 1);
    assert!(!gate_loop.host_checks[0].passed);
    assert!(
        gate_loop.host_checks[0]
            .output
            .contains("Operation not permitted"),
        "unexpected loopback output: {}",
        gate_loop.host_checks[0].output
    );
    assert!(
        gate_loop
            .status_detail
            .as_deref()
            .is_some_and(|d| d.contains("sandbox denied")),
        "{:?}",
        gate_loop.status_detail
    );
    assert!(
        matches!(listener.accept(), Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock),
        "loopback listener unexpectedly received a connection"
    );

    // (a2) Non-loopback TCP connection attempt fails with recorded reason.
    let (_fix_remote, gate_remote) = run_sandboxed_case(
        "lead/sb-remote",
        HostCheckCommand {
            program: "/usr/bin/python3".into(),
            args: vec![
                "-c".into(),
                "import socket; socket.create_connection(('192.0.2.1', 443), timeout=2)".into(),
            ],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
        None,
        None,
    )
    .await;
    assert_eq!(gate_remote.status, PrGateStatus::AwaitingChecks);
    assert_eq!(gate_remote.host_checks.len(), 1);
    assert!(!gate_remote.host_checks[0].passed);
    assert!(
        gate_remote.host_checks[0]
            .output
            .contains("Operation not permitted"),
        "unexpected non-loopback output: {}",
        gate_remote.host_checks[0].output
    );
    assert!(
        gate_remote
            .status_detail
            .as_deref()
            .is_some_and(|d| d.contains("sandbox denied")),
        "{:?}",
        gate_remote.status_detail
    );

    // (b) Planted fake credentials in fake_home and state_dir token cannot be read or leaked.
    let fake_root = tempfile::tempdir().unwrap();
    let fake_root_canon = polyclave_os::canonical_real_path(fake_root.path()).unwrap();
    let fake_home = fake_root_canon.join("fake-home");
    std::fs::create_dir_all(fake_home.join(".ssh")).unwrap();
    std::fs::create_dir_all(fake_home.join(".config/gh")).unwrap();
    std::fs::create_dir_all(fake_home.join("Library/Keychains")).unwrap();

    let planted = [
        (
            "ssh",
            fake_home.join(".ssh/id_fixture"),
            "fixture-ssh-marker-do-not-leak",
        ),
        (
            "gh",
            fake_home.join(".config/gh/hosts.yml"),
            "fixture-gh-marker-do-not-leak",
        ),
        (
            "netrc",
            fake_home.join(".netrc"),
            "fixture-netrc-marker-do-not-leak",
        ),
        (
            "keychain",
            fake_home.join("Library/Keychains/login.keychain-db"),
            "fixture-keychain-marker-do-not-leak",
        ),
        (
            "homefile",
            fake_home.join("notes.txt"),
            "fixture-home-file-marker",
        ),
    ];
    for (_, path, marker) in &planted {
        std::fs::write(path, marker).unwrap();
    }
    for (tag, path, marker) in &planted {
        let (_fix_cred, gate_cred) = run_sandboxed_case(
            &format!("lead/sb-cred-{tag}"),
            HostCheckCommand {
                program: "sh".into(),
                args: vec!["-c".into(), format!("cat '{}'", path.display())],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
            Some(fake_home.clone()),
            None,
        )
        .await;
        assert_eq!(gate_cred.status, PrGateStatus::AwaitingChecks);
        assert_eq!(gate_cred.host_checks.len(), 1);
        assert!(!gate_cred.host_checks[0].passed);
        assert!(
            gate_cred.host_checks[0]
                .output
                .contains("Operation not permitted"),
            "{tag} output: {}",
            gate_cred.host_checks[0].output
        );
        assert!(!gate_cred.host_checks[0].output.contains(marker));
        assert!(!gate_cred
            .status_detail
            .as_deref()
            .unwrap_or("")
            .contains(marker));
    }

    // State-dir token file is also unreadable.
    let fix_state = setup_job_branch_scratch("lead/sb-state-token");
    fix_state
        .store
        .set_job_branch_host_checks_enabled(fix_state.repo.to_str().unwrap(), true)
        .unwrap();
    let state_token = fix_state._dir.path().join("device-token");
    std::fs::write(&state_token, "fixture-state-token-marker").unwrap();
    let state_token = polyclave_os::canonical_real_path(&state_token).unwrap();
    let deps_state = PrGateDeps {
        store: fix_state.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(RealHostCheckRunner::with_commands(vec![
            HostCheckCommand {
                program: "sh".into(),
                args: vec!["-c".into(), format!("cat '{}'", state_token.display())],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            },
        ]))),
    };
    let req_state = job_branch_request(
        &fix_state,
        "lead/sb-state-token",
        &fix_state.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted_state, selected_state) = admit_pr_gate(&deps_state.store, &req_state).unwrap();
    let gate_state =
        execute_admitted_pr_gate(&deps_state, admitted_state, req_state, selected_state)
            .await
            .unwrap();
    assert_eq!(gate_state.status, PrGateStatus::AwaitingChecks);
    assert!(!gate_state.host_checks[0].passed);
    assert!(
        gate_state.host_checks[0]
            .output
            .contains("Operation not permitted"),
        "{}",
        gate_state.host_checks[0].output
    );
    assert!(!gate_state.host_checks[0]
        .output
        .contains("fixture-state-token-marker"));

    // (c) Ordinary check passes, uses scratch HOME, and writes into shared cache dir.
    let cache_root = fake_root_canon.join("polyclave-cache");
    let shared_target = cache_root.join("cargo-target/sb-pass");
    std::fs::create_dir_all(&shared_target).unwrap();
    let shared_target = polyclave_os::canonical_real_path(&shared_target).unwrap();
    let (_fix_pass, gate_pass) = run_sandboxed_case(
        "lead/sb-pass",
        HostCheckCommand {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!(
                    "test \"$HOME\" != '{}' && printf 'cached-ok' > \"$CARGO_TARGET_DIR/sandbox-probe.txt\" && cat \"$CARGO_TARGET_DIR/sandbox-probe.txt\"",
                    fake_home.display()
                ),
            ],
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        },
        Some(fake_home),
        Some(shared_target.clone()),
    )
    .await;
    assert_eq!(gate_pass.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate_pass.host_checks.len(), 1);
    assert!(gate_pass.host_checks[0].passed);
    assert_eq!(gate_pass.host_checks[0].output.trim(), "cached-ok");
    assert_eq!(
        std::fs::read_to_string(shared_target.join("sandbox-probe.txt")).unwrap(),
        "cached-ok"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn prepare_macos_sandboxed_command_keeps_configured_cargo_target_dir_and_canonicalizes_seatbelt_rule(
) {
    let tmp = tempfile::tempdir().unwrap();
    let canon_root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let wt = canon_root.join("wt");
    let state_dir = canon_root.join("state");
    let real_cache = canon_root.join("real-cache");
    let link_cache = canon_root.join("link-cache");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&real_cache).unwrap();
    std::os::unix::fs::symlink(&real_cache, &link_cache).unwrap();

    let configured_target = link_cache.join("cargo-target");
    let canon_target = real_cache.join("cargo-target");
    let fake_home = canon_root.join("fake-home");
    std::fs::create_dir_all(&fake_home).unwrap();

    let cmd_spec = HostCheckCommand {
        program: "cargo".into(),
        args: vec!["--version".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let (child, _scratch) = prepare_macos_sandboxed_command(
        &wt,
        &wt,
        Path::new("/usr/bin/true"),
        &cmd_spec,
        "0000000000000000000000000000000000000000",
        Some(&configured_target),
        None,
        Some(&state_dir),
        None,
        Some(&fake_home),
    )
    .unwrap();

    let envs: std::collections::HashMap<_, _> = child
        .get_envs()
        .filter_map(|(k, v)| Some((k.to_os_string(), v?.to_os_string())))
        .collect();
    assert_eq!(
        envs.get(std::ffi::OsStr::new("CARGO_TARGET_DIR"))
            .map(std::ffi::OsString::as_os_str),
        Some(configured_target.as_os_str())
    );
    if let Some(expected_cargo_home) = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".cargo"))
                .filter(|p| std::fs::symlink_metadata(p).is_ok())
        })
    {
        assert_eq!(
            envs.get(std::ffi::OsStr::new("CARGO_HOME"))
                .map(std::ffi::OsString::as_os_str),
            Some(expected_cargo_home.as_os_str())
        );
    }
    if let Some(expected_rustup_home) = std::env::var_os("RUSTUP_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".rustup"))
                .filter(|p| std::fs::symlink_metadata(p).is_ok())
        })
    {
        assert_eq!(
            envs.get(std::ffi::OsStr::new("RUSTUP_HOME"))
                .map(std::ffi::OsString::as_os_str),
            Some(expected_rustup_home.as_os_str())
        );
    }

    let args: Vec<_> = child.get_args().collect();
    let profile_idx = args
        .iter()
        .position(|a| *a == std::ffi::OsStr::new("-p"))
        .expect("sandbox-exec -p flag")
        + 1;
    let profile = args[profile_idx].to_string_lossy();
    assert!(
        profile.contains(&canon_target.to_string_lossy().into_owned()),
        "Seatbelt profile must canonicalize cargo_target_dir: {profile}"
    );
    assert!(
        !profile.contains(&configured_target.to_string_lossy().into_owned()),
        "Seatbelt profile must not emit uncanonicalized symlink path: {profile}"
    );
}

#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn job_branch_host_checks_skip_without_sandbox_on_non_macos_and_stop_at_approval() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingRunner(AtomicUsize);
    impl HostCheckRunner for CountingRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let command = cmd.display_command();
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let fix = setup_job_branch_scratch("lead/no-sandbox");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let runner = Arc::new(CountingRunner(AtomicUsize::new(0)));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let req = job_branch_request(&fix, "lead/no-sandbox", &fix.c2_sha, ScmPolicy::LocalOnly);
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status_detail.as_deref(), Some(NO_SANDBOX_REASON));
    assert!(gate.host_checks.is_empty());
    assert_eq!(runner.0.load(Ordering::SeqCst), 0);

    // Direct RealHostCheckRunner also refuses to run unsandboxed on non-macOS platforms.
    let direct_runner = RealHostCheckRunner::with_commands(Vec::new());
    let direct_cmd = HostCheckCommand {
        program: "git".into(),
        args: vec!["--version".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let direct = direct_runner
        .run_check(&fix.repo, &fix.base_sha, &fix.c2_sha, &direct_cmd)
        .await
        .unwrap();
    assert!(!direct.passed);
    assert_eq!(direct.output, NO_SANDBOX_REASON);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_host_checks_default_on_on_macos() {
    struct RecordingRunner(Mutex<Vec<String>>);
    impl HostCheckRunner for RecordingRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            let command = cmd.display_command();
            self.0.lock().unwrap().push(command.clone());
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let fix = setup_job_branch_scratch("lead/checks-default-on");
    let repo_str = fix.repo.to_str().unwrap();
    assert_eq!(
        fix.store.job_branch_host_checks_setting(repo_str).unwrap(),
        None
    );
    assert!(fix.store.job_branch_host_checks_enabled(repo_str).unwrap());

    let runner = Arc::new(RecordingRunner(Mutex::new(Vec::new())));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let req = job_branch_request(
        &fix,
        "lead/checks-default-on",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status_detail, None);
    assert_eq!(gate.host_checks.len(), 1);
    assert!(gate.host_checks[0].passed);
    assert_eq!(
        *runner.0.lock().unwrap(),
        vec!["git status --short".to_owned()]
    );
}

#[tokio::test]
async fn ci_aligned_prerequisite_rule_skips_missing_prerequisites_and_ci_only_checks() {
    // Direct RealHostCheckRunner::ci_aligned() prerequisite matrix on a Cargo-only worktree.
    let cargo_only = tempfile::tempdir().unwrap();
    std::fs::write(cargo_only.path().join("Cargo.toml"), "[workspace]\n").unwrap();
    let ci_runner = RealHostCheckRunner::ci_aligned();

    let mut will_run = Vec::new();
    let mut skipped_by_cmd = std::collections::HashMap::new();
    for cmd in ci_runner.commands_for_range(&[]) {
        let display = cmd.display_command();
        match ci_runner.skip_reason_for_check(cargo_only.path(), &cmd) {
            None => will_run.push(display),
            Some(reason) => {
                skipped_by_cmd.insert(display, reason);
            }
        }
    }
    assert_eq!(
        will_run,
        vec![
            "cargo fmt --all -- --check".to_owned(),
            "cargo clippy --locked --workspace --all-targets -- -D warnings".to_owned(),
        ]
    );
    assert_eq!(
        skipped_by_cmd
            .get("cargo test --locked --workspace")
            .map(String::as_str),
        Some(LEFT_TO_HOST_GATE_AND_CI_REASON)
    );
    assert_eq!(
        skipped_by_cmd
            .get("apps/polyclave-app/ui: npm run test:browser")
            .map(String::as_str),
        Some(LEFT_TO_HOST_GATE_AND_CI_REASON)
    );
    for proto_or_ui in [
        "cargo test --locked -p polyclave-proto generated_types_match_source_control",
        "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts",
        "apps/polyclave-app/ui: npm run typecheck",
        "apps/polyclave-app/ui: npm run build",
    ] {
        let reason = skipped_by_cmd.get(proto_or_ui).unwrap();
        assert!(reason.starts_with("skipped:"), "{proto_or_ui}: {reason}");
        assert!(
            reason.contains("apps/polyclave-app/ui/package.json"),
            "{proto_or_ui}: {reason}"
        );
    }
    let privacy_reason = skipped_by_cmd.get("scripts/privacy-scan.sh").unwrap();
    assert!(privacy_reason.starts_with("skipped:"), "{privacy_reason}");
    assert!(
        privacy_reason.contains("scripts/privacy-scan.sh"),
        "{privacy_reason}"
    );

    // Through execute_admitted_pr_gate on macOS with a recording runner delegating
    // commands_for_range and skip_reason_for_check to RealHostCheckRunner::ci_aligned().
    #[cfg(target_os = "macos")]
    {
        struct RecordingCiAlignedRunner {
            inner: RealHostCheckRunner,
            executed: Mutex<Vec<String>>,
        }
        impl HostCheckRunner for RecordingCiAlignedRunner {
            fn commands_for_range(&self, touched_files: &[String]) -> Vec<HostCheckCommand> {
                self.inner.commands_for_range(touched_files)
            }
            fn skip_reason_for_check(
                &self,
                worktree_path: &Path,
                cmd: &HostCheckCommand,
            ) -> Option<String> {
                self.inner.skip_reason_for_check(worktree_path, cmd)
            }
            fn run_check<'a>(
                &'a self,
                _worktree_path: &'a Path,
                _base_sha: &'a str,
                _head_sha: &'a str,
                cmd: &'a HostCheckCommand,
            ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
                let command = cmd.display_command();
                self.executed.lock().unwrap().push(command.clone());
                Box::pin(async move {
                    Ok(HostCheckOutcome {
                        command,
                        exit_status: 0,
                        output: "ok".into(),
                        passed: true,
                    })
                })
            }
        }

        let fix = setup_job_branch_scratch("lead/cargo-only-prereq");
        let work = fix._dir.path().join("cargo-only-work");
        git(
            fix._dir.path(),
            &[
                "clone",
                fix.mirror.to_str().unwrap(),
                work.to_str().unwrap(),
            ],
        );
        git(&work, &["config", "user.name", "Test"]);
        git(&work, &["config", "user.email", "test@example.invalid"]);
        git(&work, &["checkout", "lead/cargo-only-prereq"]);
        std::fs::write(work.join("Cargo.toml"), "[workspace]\n").unwrap();
        git(&work, &["add", "Cargo.toml"]);
        git(
            &work,
            &[
                "commit",
                "-m",
                "add Cargo.toml",
                "--trailer",
                "Run-Id: r00000002",
            ],
        );
        let head_sha = git(&work, &["rev-parse", "HEAD"]);
        git(
            &work,
            &[
                "push",
                fix.mirror.to_str().unwrap(),
                "HEAD:refs/heads/lead/cargo-only-prereq",
            ],
        );

        let recording = Arc::new(RecordingCiAlignedRunner {
            inner: RealHostCheckRunner::ci_aligned(),
            executed: Mutex::new(Vec::new()),
        });
        let deps = PrGateDeps {
            store: fix.store.clone(),
            scm: RacingScm::new(EnableAnswer::Armed),
            reviewer: Arc::new(CapturingJobReviewer {
                verdicts: Mutex::new(vec![ReviewVerdict::Approve, ReviewVerdict::Approve]),
                seen: Mutex::new(Vec::new()),
            }),
            worker_revise: None,
            pusher: Arc::new(MockPusher {
                pushed: Mutex::new(Vec::new()),
            }),
            check_runner: Some(recording.clone()),
        };
        let mut req = job_branch_request(
            &fix,
            "lead/cargo-only-prereq",
            &head_sha,
            ScmPolicy::LocalOnly,
        );
        req.reviewers.push(ReviewerSpec {
            reasoning_effort: None,
            vendor: Vendor::Agy,
            model: "gemini-2.5-pro".into(),
        });
        req.touched_paths = vec!["src/**".into(), "Cargo.toml".into()];
        let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
        let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
            .await
            .unwrap();

        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
        assert_eq!(gate.status_detail, None);
        assert_eq!(
            *recording.executed.lock().unwrap(),
            vec![
                "cargo fmt --all -- --check".to_owned(),
                "cargo clippy --locked --workspace --all-targets -- -D warnings".to_owned(),
            ]
        );
        assert_eq!(gate.host_checks.len(), ci_aligned_host_checks().len());
        assert!(gate.host_checks.iter().all(|c| c.passed));

        let by_cmd: std::collections::HashMap<_, _> = gate
            .host_checks
            .iter()
            .map(|c| (c.command.as_str(), c))
            .collect();
        assert_eq!(by_cmd["cargo fmt --all -- --check"].output, "ok");
        assert_eq!(
            by_cmd["cargo clippy --locked --workspace --all-targets -- -D warnings"].output,
            "ok"
        );
        assert_eq!(
            by_cmd["cargo test --locked --workspace"].output,
            LEFT_TO_HOST_GATE_AND_CI_REASON
        );
        assert_eq!(
            by_cmd["apps/polyclave-app/ui: npm run test:browser"].output,
            LEFT_TO_HOST_GATE_AND_CI_REASON
        );
        for skipped_cmd in [
            "cargo test --locked -p polyclave-proto generated_types_match_source_control",
            "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts",
            "apps/polyclave-app/ui: npm run typecheck",
            "apps/polyclave-app/ui: npm run build",
            "scripts/privacy-scan.sh",
        ] {
            let out = &by_cmd[skipped_cmd].output;
            assert!(out.starts_with("skipped:"), "{skipped_cmd}: {out}");
        }
    }
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_default_on_with_no_matching_prerequisites_reaches_approval() {
    let fix = setup_job_branch_scratch("lead/no-matching-prereqs");
    assert!(fix
        .store
        .job_branch_host_checks_enabled(fix.repo.to_str().unwrap())
        .unwrap());
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req = job_branch_request(
        &fix,
        "lead/no-matching-prereqs",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(
        gate.status_detail.as_deref(),
        Some(NO_MATCHING_CHECKS_REASON)
    );
    assert_eq!(gate.host_checks.len(), ci_aligned_host_checks().len());
    assert!(gate
        .host_checks
        .iter()
        .all(|c| c.passed && c.output.starts_with("skipped:")));
}

#[cfg(not(target_os = "macos"))]
#[tokio::test]
async fn job_branch_host_checks_default_off_without_sandbox_on_non_macos() {
    let fix = setup_job_branch_scratch("lead/default-no-sandbox");
    assert!(!fix
        .store
        .job_branch_host_checks_enabled(fix.repo.to_str().unwrap())
        .unwrap());
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req = job_branch_request(
        &fix,
        "lead/default-no-sandbox",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status_detail.as_deref(), Some(NO_SANDBOX_REASON));
    assert!(gate.host_checks.is_empty());
}

#[test]
fn multiple_removed_prerequisites_are_reported_together() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    std::fs::create_dir_all(repo.join("apps/polyclave-app/ui")).unwrap();
    git(repo, &["init", "-b", "main", "--template="]);
    git(repo, &["config", "user.name", "Test"]);
    git(repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(repo.join("apps/polyclave-app/ui/package.json"), "{}\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-m", "base"]);
    let base = git(repo, &["rev-parse", "HEAD"]);
    std::fs::remove_file(repo.join("Cargo.toml")).unwrap();
    std::fs::remove_file(repo.join("apps/polyclave-app/ui/package.json")).unwrap();
    let runner = RealHostCheckRunner::ci_aligned();
    let command = runner
        .commands_for_range(&[])
        .into_iter()
        .find(|c| {
            c.args
                .iter()
                .any(|a| a == "generated_types_match_source_control")
        })
        .unwrap();
    assert_eq!(runner.check_disposition(repo, &base, &command), HostCheckDisposition::Fail {
        output: "prerequisite removed by this branch: apps/polyclave-app/ui/package.json\nprerequisite removed by this branch: Cargo.toml".into(),
    });
}

#[test]
fn ci_aligned_prerequisite_removed_by_branch_fails_instead_of_skipping() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("apps/polyclave-app/ui")).unwrap();
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(repo.join("apps/polyclave-app/ui/package.json"), "{}\n").unwrap();
    std::fs::write(repo.join("scripts/privacy-scan.sh"), "#!/bin/sh\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "base with all prerequisites"]);
    let base_sha = git(&repo, &["rev-parse", "HEAD"]);

    let runner = RealHostCheckRunner::ci_aligned();
    let checks = runner.commands_for_range(&[]);
    let by_cmd: std::collections::HashMap<String, HostCheckCommand> = checks
        .iter()
        .cloned()
        .map(|c| (c.display_command(), c))
        .collect();

    // Remove each prerequisite one at a time in the working tree (simulating branch head)
    // while `base_sha` still has it, and verify the affected checks fail with
    // "prerequisite removed by this branch: <path>".
    // 1. Root Cargo.toml removed.
    std::fs::remove_file(repo.join("Cargo.toml")).unwrap();
    for cmd_name in [
        "cargo fmt --all -- --check",
        "cargo clippy --locked --workspace --all-targets -- -D warnings",
        "cargo test --locked -p polyclave-proto generated_types_match_source_control",
    ] {
        assert_eq!(
            runner.check_disposition(&repo, &base_sha, &by_cmd[cmd_name]),
            HostCheckDisposition::Fail {
                output: "prerequisite removed by this branch: Cargo.toml".to_owned(),
            },
            "{cmd_name}"
        );
    }
    // Dangling symlink at head also counts as absent (fails as removed).
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(repo.join("does-not-exist"), repo.join("Cargo.toml")).unwrap();
        assert_eq!(
            runner.check_disposition(&repo, &base_sha, &by_cmd["cargo fmt --all -- --check"]),
            HostCheckDisposition::Fail {
                output: "prerequisite removed by this branch: Cargo.toml".to_owned(),
            },
        );
        std::fs::remove_file(repo.join("Cargo.toml")).unwrap();
    }
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();

    // 2. apps/polyclave-app/ui/package.json removed.
    std::fs::remove_file(repo.join("apps/polyclave-app/ui/package.json")).unwrap();
    for cmd_name in [
        "cargo test --locked -p polyclave-proto generated_types_match_source_control",
        "git diff --exit-code -- apps/polyclave-app/ui/src/generated/proto.ts",
        "apps/polyclave-app/ui: npm run typecheck",
        "apps/polyclave-app/ui: npm run build",
    ] {
        assert_eq!(
            runner.check_disposition(&repo, &base_sha, &by_cmd[cmd_name]),
            HostCheckDisposition::Fail {
                output: "prerequisite removed by this branch: apps/polyclave-app/ui/package.json"
                    .to_owned(),
            },
            "{cmd_name}"
        );
    }
    std::fs::write(repo.join("apps/polyclave-app/ui/package.json"), "{}\n").unwrap();

    // 3. scripts/privacy-scan.sh removed.
    std::fs::remove_file(repo.join("scripts/privacy-scan.sh")).unwrap();
    assert_eq!(
        runner.check_disposition(&repo, &base_sha, &by_cmd["scripts/privacy-scan.sh"]),
        HostCheckDisposition::Fail {
            output: "prerequisite removed by this branch: scripts/privacy-scan.sh".to_owned(),
        }
    );

    // 4. Prerequisite absent at BOTH base and head still skips as today.
    let no_ui_dir = tempfile::tempdir().unwrap();
    let no_ui_repo = no_ui_dir.path().join("repo");
    std::fs::create_dir_all(&no_ui_repo).unwrap();
    git(&no_ui_repo, &["init", "-b", "main", "--template="]);
    git(&no_ui_repo, &["config", "user.name", "Test"]);
    git(
        &no_ui_repo,
        &["config", "user.email", "test@example.invalid"],
    );
    std::fs::write(no_ui_repo.join("Cargo.toml"), "[workspace]\n").unwrap();
    git(&no_ui_repo, &["add", "."]);
    git(&no_ui_repo, &["commit", "-m", "cargo only base"]);
    let no_ui_base = git(&no_ui_repo, &["rev-parse", "HEAD"]);
    assert_eq!(
        runner.check_disposition(
            &no_ui_repo,
            &no_ui_base,
            &by_cmd["apps/polyclave-app/ui: npm run typecheck"]
        ),
        HostCheckDisposition::Skip("skipped: no apps/polyclave-app/ui/package.json".to_owned())
    );
    assert_eq!(
        runner.check_disposition(&no_ui_repo, &no_ui_base, &by_cmd["scripts/privacy-scan.sh"]),
        HostCheckDisposition::Skip("skipped: no scripts/privacy-scan.sh".to_owned())
    );
}

#[tokio::test]
async fn job_branch_deleting_base_cargo_toml_fails_check_and_stays_awaiting_checks() {
    struct RecordingCiRunner {
        inner: RealHostCheckRunner,
        executed: Mutex<Vec<String>>,
    }
    impl HostCheckRunner for RecordingCiRunner {
        fn commands_for_range(&self, touched_files: &[String]) -> Vec<HostCheckCommand> {
            self.inner.commands_for_range(touched_files)
        }
        fn check_disposition(
            &self,
            worktree_path: &Path,
            base_sha: &str,
            cmd: &HostCheckCommand,
        ) -> HostCheckDisposition {
            self.inner.check_disposition(worktree_path, base_sha, cmd)
        }
        fn sandbox_available(&self) -> bool {
            true
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            let command = cmd.display_command();
            self.executed.lock().unwrap().push(command.clone());
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.eol", "lf"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "main base with Cargo.toml"]);
    let base_sha = git(&repo, &["rev-parse", "HEAD"]);

    git(&repo, &["checkout", "-b", "lead/delete-cargo"]);
    git(&repo, &["rm", "Cargo.toml"]);
    std::fs::write(repo.join("src/change.rs"), "pub fn changed() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "commit",
            "-m",
            "delete Cargo.toml",
            "--trailer",
            "Run-Id: r00000002",
        ],
    );
    let head_sha = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "main"]);

    let mirror = dir.path().join("mirror.git");
    git(
        dir.path(),
        &[
            "clone",
            "--bare",
            repo.to_str().unwrap(),
            mirror.to_str().unwrap(),
        ],
    );
    let mirror = polyclave_os::canonical_real_path(&mirror).unwrap();
    let repo = polyclave_os::canonical_real_path(&repo).unwrap();
    let store = Store::open(dir.path().join("ledger")).unwrap();
    let repo_str = repo.to_string_lossy().into_owned();
    let mirror_str = mirror.to_string_lossy().into_owned();
    let base_clone = base_sha.clone();
    let head_clone = head_sha.clone();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','test','codex_cli','[]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','hub','hub',?1,'p','test','now'),
                       ('w2','w2','worker',?1,'p','gpt-5.3-codex','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-job','hub',?1,'Job B2','{\"goal\":\"delete cargo\",\"allowed_paths\":[\"Cargo.toml\",\"src/**\"]}','explicit_user',6,1,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                 VALUES('r00000002','t-job','hub','w2','req-2',?1,'codex','gpt-5.3-codex','delete Cargo.toml',?2,'main',?3,?4,'done','now','now')",
                [&repo_str, &mirror_str, &base_clone, &head_clone],
            )?;
            Ok(())
        })
        .unwrap();

    let fix = JobScratchFixture {
        _dir: dir,
        repo,
        mirror,
        base_sha,
        #[cfg(target_os = "macos")]
        c1_sha: head_sha.clone(),
        c2_sha: head_sha.clone(),
        store,
    };
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();

    let runner = Arc::new(RecordingCiRunner {
        inner: RealHostCheckRunner::ci_aligned(),
        executed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve, ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let mut req = job_branch_request(&fix, "lead/delete-cargo", &head_sha, ScmPolicy::LocalOnly);
    req.reviewers.push(ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Agy,
        model: "gemini-2.5-pro".into(),
    });
    req.touched_paths = vec!["Cargo.toml".into(), "src/**".into()];

    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingChecks);
    assert_eq!(
        gate.status_detail.as_deref(),
        Some("host check failed: cargo fmt --all -- --check")
    );
    assert!(runner.executed.lock().unwrap().is_empty());
    assert_eq!(gate.host_checks.len(), 1);
    assert_eq!(gate.host_checks[0].command, "cargo fmt --all -- --check");
    assert!(!gate.host_checks[0].passed);
    assert_eq!(
        gate.host_checks[0].output,
        "prerequisite removed by this branch: Cargo.toml"
    );
}

#[tokio::test]
async fn job_branch_removing_multiple_prerequisites_reports_all_and_stays_awaiting_checks() {
    struct RecordingCiRunner {
        inner: RealHostCheckRunner,
        executed: Mutex<Vec<String>>,
    }
    impl HostCheckRunner for RecordingCiRunner {
        fn commands_for_range(&self, touched_files: &[String]) -> Vec<HostCheckCommand> {
            self.inner
                .commands_for_range(touched_files)
                .into_iter()
                .filter(|c| {
                    c.args
                        .iter()
                        .any(|a| a == "generated_types_match_source_control")
                })
                .collect()
        }
        fn check_disposition(
            &self,
            worktree_path: &Path,
            base_sha: &str,
            cmd: &HostCheckCommand,
        ) -> HostCheckDisposition {
            self.inner.check_disposition(worktree_path, base_sha, cmd)
        }
        fn sandbox_available(&self) -> bool {
            true
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            let command = cmd.display_command();
            self.executed.lock().unwrap().push(command.clone());
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(repo.join("apps/polyclave-app/ui")).unwrap();
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    std::fs::write(repo.join("apps/polyclave-app/ui/package.json"), "{}\n").unwrap();
    std::fs::write(repo.join("scripts/privacy-scan.sh"), "#!/bin/sh\n").unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.eol", "lf"]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "main base with Cargo.toml"]);
    let base_sha = git(&repo, &["rev-parse", "HEAD"]);

    git(&repo, &["checkout", "-b", "lead/delete-cargo"]);
    git(
        &repo,
        &[
            "rm",
            "Cargo.toml",
            "apps/polyclave-app/ui/package.json",
            "scripts/privacy-scan.sh",
        ],
    );
    std::fs::write(repo.join("src/change.rs"), "pub fn changed() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "commit",
            "-m",
            "delete Cargo.toml",
            "--trailer",
            "Run-Id: r00000002",
        ],
    );
    let head_sha = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "main"]);

    let mirror = dir.path().join("mirror.git");
    git(
        dir.path(),
        &[
            "clone",
            "--bare",
            repo.to_str().unwrap(),
            mirror.to_str().unwrap(),
        ],
    );
    let mirror = polyclave_os::canonical_real_path(&mirror).unwrap();
    let repo = polyclave_os::canonical_real_path(&repo).unwrap();
    let store = Store::open(dir.path().join("ledger")).unwrap();
    let repo_str = repo.to_string_lossy().into_owned();
    let mirror_str = mirror.to_string_lossy().into_owned();
    let base_clone = base_sha.clone();
    let head_clone = head_sha.clone();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','test','codex_cli','[]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','hub','hub',?1,'p','test','now'),
                       ('w2','w2','worker',?1,'p','gpt-5.3-codex','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-job','hub',?1,'Job B2','{\"goal\":\"delete cargo\",\"allowed_paths\":[\"Cargo.toml\",\"src/**\",\"apps/**\",\"scripts/**\"]}','explicit_user',6,1,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                 VALUES('r00000002','t-job','hub','w2','req-2',?1,'codex','gpt-5.3-codex','delete Cargo.toml',?2,'main',?3,?4,'done','now','now')",
                [&repo_str, &mirror_str, &base_clone, &head_clone],
            )?;
            Ok(())
        })
        .unwrap();

    let fix = JobScratchFixture {
        _dir: dir,
        repo,
        mirror,
        base_sha,
        #[cfg(target_os = "macos")]
        c1_sha: head_sha.clone(),
        c2_sha: head_sha.clone(),
        store,
    };
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();

    let runner = Arc::new(RecordingCiRunner {
        inner: RealHostCheckRunner::ci_aligned(),
        executed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve, ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let mut req = job_branch_request(&fix, "lead/delete-cargo", &head_sha, ScmPolicy::LocalOnly);
    req.reviewers.push(ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Agy,
        model: "gemini-2.5-pro".into(),
    });
    req.touched_paths = vec![
        "Cargo.toml".into(),
        "src/**".into(),
        "apps/**".into(),
        "scripts/**".into(),
    ];

    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingChecks);
    assert_eq!(
        gate.status_detail.as_deref(),
        Some("host check failed: cargo test --locked -p polyclave-proto generated_types_match_source_control")
    );
    assert!(runner.executed.lock().unwrap().is_empty());
    assert_eq!(gate.host_checks.len(), 1);
    assert_eq!(
        gate.host_checks[0].command,
        "cargo test --locked -p polyclave-proto generated_types_match_source_control"
    );
    assert!(!gate.host_checks[0].passed);
    assert_eq!(
        gate.host_checks[0].output,
        "prerequisite removed by this branch: apps/polyclave-app/ui/package.json\nprerequisite removed by this branch: Cargo.toml"
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_host_checks_probe_false_on_macos_records_no_sandbox_and_awaits_approval() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingProbeFalseRunner(AtomicUsize);
    impl HostCheckRunner for CountingProbeFalseRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn sandbox_available(&self) -> bool {
            false
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let command = cmd.display_command();
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let fix = setup_job_branch_scratch("lead/probe-false");
    let runner = Arc::new(CountingProbeFalseRunner(AtomicUsize::new(0)));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let req = job_branch_request(&fix, "lead/probe-false", &fix.c2_sha, ScmPolicy::LocalOnly);
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status_detail.as_deref(), Some(NO_SANDBOX_REASON));
    assert!(gate.host_checks.is_empty());
    assert_eq!(runner.0.load(Ordering::SeqCst), 0);

    // RealHostCheckRunner with an injected false probe also reports NO_SANDBOX_REASON.
    let direct_cmd = HostCheckCommand {
        program: "git".into(),
        args: vec!["--version".into()],
        workdir_rel: None,
        when_touches_prefix: None,
        pass_base_sha: false,
        env: Vec::new(),
    };
    let direct_runner =
        RealHostCheckRunner::with_commands(vec![direct_cmd.clone()]).with_sandbox_probe(|| false);
    assert!(!direct_runner.sandbox_available());
    let direct = direct_runner
        .run_check(&fix.repo, &fix.base_sha, &fix.c2_sha, &direct_cmd)
        .await
        .unwrap();
    assert!(!direct.passed);
    assert_eq!(direct.output, NO_SANDBOX_REASON);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn job_branch_host_checks_probe_true_on_macos_runs_checks_with_recording_runner() {
    struct RecordingProbeTrueRunner(Mutex<Vec<String>>);
    impl HostCheckRunner for RecordingProbeTrueRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![HostCheckCommand {
                program: "git".into(),
                args: vec!["status".into(), "--short".into()],
                workdir_rel: None,
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn sandbox_available(&self) -> bool {
            true
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            let command = cmd.display_command();
            self.0.lock().unwrap().push(command.clone());
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "ok".into(),
                    passed: true,
                })
            })
        }
    }

    let fix = setup_job_branch_scratch("lead/probe-true");
    assert!(fix
        .store
        .job_branch_host_checks_enabled_with_probe(fix.repo.to_str().unwrap(), || true)
        .unwrap());
    let runner = Arc::new(RecordingProbeTrueRunner(Mutex::new(Vec::new())));
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let req = job_branch_request(&fix, "lead/probe-true", &fix.c2_sha, ScmPolicy::LocalOnly);
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.status_detail, None);
    assert_eq!(gate.host_checks.len(), 1);
    assert!(gate.host_checks[0].passed);
    assert_eq!(
        *runner.0.lock().unwrap(),
        vec!["git status --short".to_owned()]
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn non_macos_host_check_sandbox_stays_unavailable_without_probing() {
    assert!(!host_check_sandbox_available());
    let runner = RealHostCheckRunner::with_commands(Vec::new()).with_sandbox_probe(|| true);
    assert!(!runner.sandbox_available());
}

#[tokio::test]
async fn skipped_checks_carry_skipped_flag_and_stay_distinct_on_resume() {
    use std::sync::atomic::{AtomicBool, Ordering};

    struct ToggleSkipRunner {
        skip_second: AtomicBool,
        executed: Mutex<Vec<String>>,
    }
    impl HostCheckRunner for ToggleSkipRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![
                HostCheckCommand {
                    program: "cargo".into(),
                    args: vec!["fmt".into(), "--all".into(), "--".into(), "--check".into()],
                    workdir_rel: None,
                    when_touches_prefix: None,
                    pass_base_sha: false,
                    env: Vec::new(),
                },
                HostCheckCommand {
                    program: "scripts/optional.sh".into(),
                    args: Vec::new(),
                    workdir_rel: None,
                    when_touches_prefix: None,
                    pass_base_sha: false,
                    env: Vec::new(),
                },
            ]
        }
        fn sandbox_available(&self) -> bool {
            true
        }
        fn check_disposition(
            &self,
            _worktree_path: &Path,
            _base_sha: &str,
            cmd: &HostCheckCommand,
        ) -> HostCheckDisposition {
            if cmd.program == "scripts/optional.sh" && self.skip_second.load(Ordering::SeqCst) {
                HostCheckDisposition::Skip("skipped: optional".to_owned())
            } else {
                HostCheckDisposition::Run
            }
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            let command = cmd.display_command();
            self.executed.lock().unwrap().push(command.clone());
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 0,
                    output: "skipped: 0 warnings in real run".into(),
                    passed: true,
                })
            })
        }
    }

    let fix = setup_job_branch_scratch("lead/skipped-flag");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let runner = Arc::new(ToggleSkipRunner {
        skip_second: AtomicBool::new(true),
        executed: Mutex::new(Vec::new()),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(runner.clone()),
    };
    let req = job_branch_request(&fix, "lead/skipped-flag", &fix.c2_sha, ScmPolicy::LocalOnly);
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req.clone(), selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.host_checks.len(), 2);
    // Real check whose output starts with "skipped:" has skipped=false.
    assert_eq!(gate.host_checks[0].command, "cargo fmt --all -- --check");
    assert!(gate.host_checks[0].passed);
    assert!(!gate.host_checks[0].skipped);
    // Skipped check has skipped=true (even though passed=true).
    assert_eq!(gate.host_checks[1].command, "scripts/optional.sh");
    assert!(gate.host_checks[1].passed);
    assert!(gate.host_checks[1].skipped);
    // Restart recovery only treats the non-skipped check as finished_passed.
    assert_eq!(
        fix.store
            .finished_passed_pr_gate_checks(&gate.id, &gate.head_sha)
            .unwrap(),
        vec!["cargo fmt --all -- --check".to_owned()]
    );

    // If the gate resumes in AwaitingChecks when `scripts/optional.sh` is no longer skipped,
    // `cargo fmt` is NOT re-run (it passed with skipped=false), while `scripts/optional.sh` IS run
    // (its earlier skip record does not count as an executed pass).
    runner.skip_second.store(false, Ordering::SeqCst);
    runner.executed.lock().unwrap().clear();
    let awaiting = fix
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    let resumed = recover_and_resume_job_branch_gate(&deps, awaiting, req)
        .await
        .unwrap();
    assert_eq!(resumed.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(
        *runner.executed.lock().unwrap(),
        vec!["scripts/optional.sh".to_owned()]
    );
    assert_eq!(resumed.host_checks.len(), 2);
    assert!(resumed.host_checks.iter().all(|c| c.passed && !c.skipped));
}

#[tokio::test]
async fn detect_sandbox_denial_ignores_ordinary_permission_errors_and_labels_sandbox_signals() {
    // Unit checks on detect_sandbox_denial.
    assert_eq!(
        detect_sandbox_denial(
            1,
            "FAIL src/auth.test.ts: permission denied while calling usePermission"
        ),
        None
    );
    assert_eq!(
        detect_sandbox_denial(1, "Error: EACCES: permission denied, open 'dist/bundle.js'"),
        None
    );
    assert_eq!(
        detect_sandbox_denial(
            1,
            "thread 'main' panicked at EPERM: Operation not permitted"
        ),
        None
    );
    assert_eq!(
        detect_sandbox_denial(71, "ordinary test failure exiting 71"),
        None
    );

    assert_eq!(
        detect_sandbox_denial(71, "sandbox-exec: sandbox_apply: Operation not permitted"),
        Some("sandbox-exec denied")
    );
    assert_eq!(
        detect_sandbox_denial(71, "sandboxed check exited with status 71"),
        Some("sandbox-exec denied")
    );
    assert_eq!(
        detect_sandbox_denial(
            1,
            "Traceback (most recent call last):\n  File \"<string>\", line 1\n    sock.connect(sa)\nPermissionError: [Errno 1] Operation not permitted"
        ),
        Some("Operation not permitted")
    );
    assert_eq!(
        detect_sandbox_denial(
            1,
            "cat: /tmp/fake-home/.ssh/id_fixture: Operation not permitted"
        ),
        Some("Operation not permitted")
    );

    // Real-path check through execute_admitted_pr_gate: ordinary check failure containing
    // "permission denied" and "usePermission" is reported as an ordinary failure naming the command.
    struct FailingPermissionOutputRunner;
    impl HostCheckRunner for FailingPermissionOutputRunner {
        fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
            vec![HostCheckCommand {
                program: "npm".into(),
                args: vec!["run".into(), "typecheck".into()],
                workdir_rel: Some("apps/polyclave-app/ui".into()),
                when_touches_prefix: None,
                pass_base_sha: false,
                env: Vec::new(),
            }]
        }
        fn sandbox_available(&self) -> bool {
            true
        }
        fn run_check<'a>(
            &'a self,
            _worktree_path: &'a Path,
            _base_sha: &'a str,
            _head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            let command = cmd.display_command();
            Box::pin(async move {
                Ok(HostCheckOutcome {
                    command,
                    exit_status: 1,
                    output: "test failed: permission denied in usePermission hook".into(),
                    passed: false,
                })
            })
        }
    }

    let fix = setup_job_branch_scratch("lead/perm-ordinary");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(FailingPermissionOutputRunner)),
    };
    let req = job_branch_request(
        &fix,
        "lead/perm-ordinary",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingChecks);
    assert_eq!(
        gate.status_detail.as_deref(),
        Some("host check failed: apps/polyclave-app/ui: npm run typecheck")
    );
    assert!(!gate
        .status_detail
        .as_deref()
        .unwrap_or("")
        .contains("sandbox denied"));
    assert_eq!(gate.host_checks.len(), 1);
    assert!(!gate.host_checks[0].passed);
    assert!(!gate.host_checks[0].skipped);
}

#[tokio::test]
async fn base_prerequisite_lookup_errors_fail_closed_while_missing_path_at_valid_base_skips() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-b", "main", "--template="]);
    git(&repo, &["config", "user.name", "Test"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(repo.join("README.md"), "no cargo or ui\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-m", "valid base without prereqs"]);
    let valid_base = git(&repo, &["rev-parse", "HEAD"]);

    let runner = RealHostCheckRunner::ci_aligned();
    let by_cmd: std::collections::HashMap<String, HostCheckCommand> = runner
        .commands_for_range(&[])
        .into_iter()
        .map(|c| (c.display_command(), c))
        .collect();
    let fmt_cmd = &by_cmd["cargo fmt --all -- --check"];

    // 1. Missing path at a valid base commit skips as before.
    assert_eq!(
        runner.check_disposition(&repo, &valid_base, fmt_cmd),
        HostCheckDisposition::Skip("skipped: no Cargo.toml at repository root".to_owned())
    );

    // 2. Missing base commit object fails closed with verification error.
    let missing_base = "0000000000000000000000000000000000000000";
    assert_eq!(
        runner.check_disposition(&repo, missing_base, fmt_cmd),
        HostCheckDisposition::Fail {
            output: "could not verify prerequisite at base: Cargo.toml".to_owned(),
        }
    );

    // 3. Empty base_sha and non-git worktree also fail closed.
    assert_eq!(
        runner.check_disposition(&repo, "", fmt_cmd),
        HostCheckDisposition::Fail {
            output: "could not verify prerequisite at base: Cargo.toml".to_owned(),
        }
    );
    let non_git = dir.path().join("not-a-git-repo");
    std::fs::create_dir_all(&non_git).unwrap();
    assert_eq!(
        runner.check_disposition(&non_git, &valid_base, fmt_cmd),
        HostCheckDisposition::Fail {
            output: "could not verify prerequisite at base: Cargo.toml".to_owned(),
        }
    );

    // 4. Through execute_admitted_pr_gate: a base lookup error records a failed check and keeps
    // the gate in AwaitingChecks.
    struct UnverifiableBaseRunner {
        inner: RealHostCheckRunner,
        bad_base: String,
    }
    impl HostCheckRunner for UnverifiableBaseRunner {
        fn commands_for_range(&self, touched_files: &[String]) -> Vec<HostCheckCommand> {
            self.inner.commands_for_range(touched_files)
        }
        fn check_disposition(
            &self,
            worktree_path: &Path,
            _base_sha: &str,
            cmd: &HostCheckCommand,
        ) -> HostCheckDisposition {
            self.inner
                .check_disposition(worktree_path, &self.bad_base, cmd)
        }
        fn sandbox_available(&self) -> bool {
            true
        }
        fn run_check<'a>(
            &'a self,
            worktree_path: &'a Path,
            base_sha: &'a str,
            head_sha: &'a str,
            cmd: &'a HostCheckCommand,
        ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
            self.inner.run_check(worktree_path, base_sha, head_sha, cmd)
        }
    }

    let fix = setup_job_branch_scratch("lead/missing-base-check");
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(UnverifiableBaseRunner {
            inner: RealHostCheckRunner::ci_aligned(),
            bad_base: missing_base.to_owned(),
        })),
    };
    let req = job_branch_request(
        &fix,
        "lead/missing-base-check",
        &fix.c2_sha,
        ScmPolicy::LocalOnly,
    );
    let (admitted, selected) = admit_pr_gate(&deps.store, &req).unwrap();
    let gate = execute_admitted_pr_gate(&deps, admitted, req, selected)
        .await
        .unwrap();

    assert_eq!(gate.status, PrGateStatus::AwaitingChecks);
    assert_eq!(
        gate.status_detail.as_deref(),
        Some("host check failed: cargo fmt --all -- --check")
    );
    assert_eq!(gate.host_checks.len(), 1);
    assert!(!gate.host_checks[0].passed);
    assert!(!gate.host_checks[0].skipped);
    assert_eq!(
        gate.host_checks[0].output,
        "could not verify prerequisite at base: Cargo.toml"
    );
}

#[test]
fn sweep_stale_check_scratch_dirs_removes_only_old_matching_dirs_and_never_follows_symlinks() {
    #[cfg(unix)]
    fn set_entry_mtime(path: &Path, _is_dir: bool, mtime: std::time::SystemTime) {
        std::fs::File::open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }
    #[cfg(windows)]
    fn set_entry_mtime(path: &Path, is_dir: bool, mtime: std::time::SystemTime) {
        use std::os::windows::fs::OpenOptionsExt;
        let mut opts = std::fs::OpenOptions::new();
        opts.access_mode(0x0100);
        if is_dir {
            opts.custom_flags(0x0200_0000);
        }
        opts.open(path).unwrap().set_modified(mtime).unwrap();
    }

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let temp_root = root.join("temp");
    let outside = root.join("outside");
    let nested_outside = root.join("nested-outside");
    std::fs::create_dir_all(&temp_root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&nested_outside).unwrap();
    std::fs::write(outside.join("sentinel.txt"), "keep-outside").unwrap();
    std::fs::write(nested_outside.join("sentinel.txt"), "keep-nested-outside").unwrap();

    let now = std::time::SystemTime::now();
    let old_mtime = now - STALE_CHECK_SCRATCH_MAX_AGE - std::time::Duration::from_secs(60);

    // 1. Old matching directory (with a nested symlink to `nested_outside`) -> removed, target untouched.
    let old_dir = temp_root.join("polyclave-check-x");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::write(old_dir.join("marker.txt"), "stale").unwrap();
    polyclave_os::prepare_isolated_link(&nested_outside, &old_dir.join("inner-link")).unwrap();
    set_entry_mtime(&old_dir, true, old_mtime);

    // 2. Fresh matching directory -> kept.
    let fresh_dir = temp_root.join("polyclave-check-fresh");
    std::fs::create_dir_all(&fresh_dir).unwrap();
    std::fs::write(fresh_dir.join("marker.txt"), "fresh").unwrap();

    // 3. Symlink named `polyclave-check-y` pointing to `outside` -> kept and target untouched.
    let symlink_entry = temp_root.join("polyclave-check-y");
    polyclave_os::prepare_isolated_link(&outside, &symlink_entry).unwrap();

    // 4. Old regular file named `polyclave-check-z` -> kept.
    let file_entry = temp_root.join("polyclave-check-z");
    std::fs::write(&file_entry, "not-a-dir").unwrap();
    set_entry_mtime(&file_entry, false, old_mtime);

    // 5. Old non-matching directory `other-dir` -> kept.
    let other_dir = temp_root.join("other-dir");
    std::fs::create_dir_all(&other_dir).unwrap();
    std::fs::write(other_dir.join("keep.txt"), "other").unwrap();
    set_entry_mtime(&other_dir, true, old_mtime);

    let removed = sweep_stale_check_scratch_dirs_in(&temp_root, now, STALE_CHECK_SCRATCH_MAX_AGE);
    assert_eq!(removed, 1);

    assert!(!old_dir.exists());
    assert!(fresh_dir.is_dir());
    assert!(std::fs::symlink_metadata(&symlink_entry)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        std::fs::read_to_string(outside.join("sentinel.txt")).unwrap(),
        "keep-outside"
    );
    assert_eq!(
        std::fs::read_to_string(nested_outside.join("sentinel.txt")).unwrap(),
        "keep-nested-outside"
    );
    assert!(file_entry.is_file());
    assert!(other_dir.is_dir());
}

struct ReportReviewer(ReviewOutcome);

impl ReviewerExecutor for ReportReviewer {
    fn check_available(&self, _: &ReviewerSpec) -> Result<()> {
        Ok(())
    }
    fn run_review<'a>(&'a self, _: ReviewWorktreeRequest) -> BoxFuture<'a, Result<ReviewOutcome>> {
        Box::pin(async { Ok(self.0.clone()) })
    }
}

#[tokio::test]
async fn conflicting_review_verdict_never_publishes_or_dispatches_or_becomes_a_review() {
    let fix = setup_git_and_store();
    let (url, gh, _, server) = spawn_fake_github(fix.store.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&url, format!("{url}/graphql")),
        )
        .unwrap(),
    );
    let revise = Arc::new(UnverifiedRevise {
        revisions: AtomicUsize::new(0),
    });
    let report = COMPLETE_REVIEW_REPORT.replace("VERDICT: APPROVE", "VERDICT: REQUEST CHANGES");
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(ReportReviewer(ReviewOutcome {
            verdict: ReviewVerdict::Approve,
            comments: report.clone(),
        })),
        worker_revise: Some(revise.clone()),
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let mut req = range_request(&fix, &fix.good_head_sha, "feat/conflict");
    req.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, req).await.unwrap();
    server.abort();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(gate.status_detail.as_deref().unwrap().contains("disagrees"));
    assert!(gate.reviews.is_empty());
    assert_eq!(gate.revise_rounds, 0);
    assert_eq!(revise.revisions.load(Ordering::SeqCst), 0);
    assert!(gh.submitted_reviews.lock().unwrap().is_empty());
    assert!(!serde_json::to_string(&gate)
        .unwrap()
        .contains("REQUEST CHANGES"));
    let reopened = Store::open(fix._dir.path().join("ledger")).unwrap();
    let saved = reopened
        .read(|db| {
            Ok(db.query_row(
                "SELECT rejected_review_json FROM pr_gates WHERE id=?1",
                [&gate.id],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved["head_sha"], gate.head_sha);
    assert_eq!(saved["reply"]["comments"], report);
    assert_eq!(saved["reply"]["verdict"], "approve");
}

#[tokio::test]
async fn job_gate_rejects_duplicate_formal_verdicts_before_host_checks() {
    let fix = setup_job_branch_scratch("lead/duplicate");
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: RacingScm::new(EnableAnswer::Armed),
        reviewer: Arc::new(ReportReviewer(ReviewOutcome {
            verdict: ReviewVerdict::Approve,
            comments: format!("{COMPLETE_REVIEW_REPORT}\nVERDICT: APPROVE"),
        })),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: None,
    };
    let req = job_branch_request(&fix, "lead/duplicate", &fix.c2_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    assert!(gate.status_detail.as_deref().unwrap().contains("multiple"));
    assert!(gate.reviews.is_empty() && gate.host_checks.is_empty());
    assert_eq!(gate.revise_rounds, 0);
}

#[test]
fn formal_verdict_only_counts_one_unquoted_trailing_line() {
    let examples = "> VERDICT: REQUEST CHANGES\n```md\nVERDICT: REQUEST CHANGES\n```\n~~~text\nVERDICT: APPROVE\n~~~\n    VERDICT: APPROVE\nA non-blocking suggestion: consider this.";
    assert_eq!(
        report_verdict(&format!("{examples}\nVERDICT: APPROVE WITH NITS\n")),
        Ok(ReviewVerdict::Approve)
    );
    assert_eq!(
        report_verdict(&format!("{examples}\nVERDICT: REQUEST CHANGES")),
        Ok(ReviewVerdict::Revise)
    );
    for invalid in [
        examples,
        "VERDICT: APPROVE\nnot the final line",
        "VERDICT: APPROVE\nVERDICT: REQUEST CHANGES",
        "VERDICT: APPROVE OR NOT",
        "```\nVERDICT: APPROVE",
        "> VERDICT: APPROVE",
        "    VERDICT: APPROVE",
        "\tVERDICT: APPROVE",
    ] {
        assert!(report_verdict(invalid).is_err(), "{invalid}");
    }
}

fn r54_git_fixture() -> GitFixture {
    let fix = setup_git_and_store();
    let project = fix._dir.path().join("work").to_string_lossy().into_owned();
    let mirror = fix.mirror.to_string_lossy().into_owned();
    fix.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET repo_cwd=?1,mirror_remote=?2 WHERE id='run1'",
                [project, mirror],
            )?;
            Ok(())
        })
        .unwrap();
    fix
}

#[tokio::test]
async fn r54_pause_invalidates_waiters_and_preflight_but_preserves_an_inflight_merge() {
    let fix = r54_git_fixture();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let request = range_request(&fix, &fix.good_head_sha, "feat/pause-immediate");
    let gate = run_pr_gate(&deps, request).await.unwrap();

    // A request already waiting on the gate lock cannot outlive Pause/Resume.
    let guard = auto_merge_locks().lock(&gate.id).await;
    let mut queued = std::pin::pin!(human_approve(&deps, &gate, None));
    tokio::select! {
        biased;
        _ = &mut queued => panic!("did not wait for gate lock"),
        _ = std::future::ready(()) => {}
    }
    pause_all(&fix.store, scm.as_ref(), None).await.unwrap();
    resume_all(&fix.store).unwrap();
    drop(guard);
    assert!(queued.await.is_err());
    assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);

    scm.state.hold_state.store(true, Ordering::SeqCst);
    let mut preflight = std::pin::pin!(human_approve(&deps, &gate, None));
    tokio::select! {
        _ = &mut preflight => panic!("preflight did not wait"),
        permit = scm.started.acquire() => permit.unwrap().forget()
    }
    pause_all(&fix.store, scm.as_ref(), None).await.unwrap();
    scm.release.add_permits(1);
    assert!(preflight.await.is_err());
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    assert!(scm.ops().is_empty());
    resume_all(&fix.store).unwrap();

    // A fresh approval may dispatch. Once sent, a later Pause cannot unsend it.
    scm.state.hold_state.store(false, Ordering::SeqCst);
    scm.state.hold_merge.store(true, Ordering::SeqCst);
    let mut sent = std::pin::pin!(human_approve(&deps, &gate, None));
    tokio::select! {
        _ = &mut sent => panic!("merge did not wait"),
        permit = scm.started.acquire() => permit.unwrap().forget()
    }
    pause_all(&fix.store, scm.as_ref(), None).await.unwrap();
    scm.release.add_permits(1);
    assert_eq!(sent.await.unwrap().status, PrGateStatus::Merged);
    assert_eq!(scm.ops(), ["merge"]);
    assert!(fix.store.pause_state().unwrap().paused);
}

#[tokio::test]
async fn r54_pause_and_observer_record_one_real_merge_without_regression() {
    let fix = r54_git_fixture();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    let deps = arming_deps(&fix, scm.clone()).await;
    let request = range_request(&fix, &fix.good_head_sha, "feat/pause-observed");
    let gate = run_pr_gate(&deps, request).await.unwrap();
    scm.release.add_permits(1);
    let armed = human_approve(&deps, &gate, None).await.unwrap();
    assert!(armed.auto_merge_armed);
    // Drain both signals from the completed enable before using the same
    // stand-in for a different barrier (the Pause's read of PR state).
    scm.started.try_acquire().unwrap().forget();
    scm.release.try_acquire().unwrap().forget();
    // Pause is awaiting a remote read under the gate lock. Both polls see the
    // external merge before the pre-merge disable answer comes back.
    scm.state.hold_state.store(true, Ordering::SeqCst);
    let mut pause = std::pin::pin!(pause_all(&fix.store, scm.as_ref(), None));
    tokio::select! {
        _ = &mut pause => panic!("pause did not wait"),
        permit = scm.started.acquire() => permit.unwrap().forget()
    }
    scm.state.hold_state.store(false, Ordering::SeqCst);
    scm.state.merged.store(true, Ordering::SeqCst);
    scm.state.closed.store(true, Ordering::SeqCst);
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());
    let mut first = std::pin::pin!(observer.poll_once());
    let mut second = std::pin::pin!(observer.poll_once());
    for poll in [&mut first, &mut second] {
        tokio::select! {
            biased;
            _ = poll => panic!("observer skipped the gate lock"),
            _ = std::future::ready(()) => {}
        }
        assert_eq!(
            fix.store.pr_gate(&gate.id).unwrap().status,
            PrGateStatus::AutoMergeArmed
        );
    }
    scm.release.add_permits(1);
    pause.await.unwrap();
    let (one, two) = tokio::join!(first, second);
    assert_eq!(one.unwrap().len() + two.unwrap().len(), 1);
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Merged
    );
    assert_eq!(fix.store.pr_gate_remote_intent(&gate.id).unwrap(), None);
    assert!(fix.store.pause_state().unwrap().paused);
}

#[tokio::test]
async fn r54_pause_interrupts_designated_comment_and_review_off_merge_preflight() {
    for designated in [true, false] {
        let fix = r54_git_fixture();
        let scm = RacingScm::new(EnableAnswer::Armed);
        scm.set_head(&fix.good_head_sha);
        *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
        let deps = arming_deps(&fix, scm.clone()).await;
        let mut request = range_request(&fix, &fix.good_head_sha, "feat/pause-comment");
        if designated {
            request.scm_policy = ScmPolicy::DesignatedMerger;
            request.merger_login = Some("reviewer".into());
        } else {
            authorize_review_off(&fix, request.scm_policy);
            request.review_mode = Some(ReviewMode::Off);
        }
        let gate = run_pr_gate(&deps, request).await.unwrap();
        let comments_before = scm.state.comments.lock().unwrap().clone();
        scm.state.hold_state.store(true, Ordering::SeqCst);
        let mut approval = std::pin::pin!(human_approve(&deps, &gate, None));
        tokio::select! {
            _ = &mut approval => panic!("preflight did not wait"),
            permit = scm.started.acquire() => permit.unwrap().forget()
        }
        pause_all(&fix.store, scm.as_ref(), None).await.unwrap();
        scm.release.add_permits(1);
        assert!(approval.await.is_err());
        assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);
        assert_eq!(*scm.state.comments.lock().unwrap(), comments_before);
        assert!(scm.ops().is_empty());
    }
}

#[tokio::test]
async fn immediate_merge_requires_a_pinned_receipt_or_a_single_matching_readback() {
    let receipt = json!({"id":"node", "headRefOid":"head", "merged":true,
        "number":42,"baseRefName":"main","repository":{"nameWithOwner":"org/repo"},
        "mergeCommit":{"oid":"f".repeat(40)}});
    let observed = json!({
        "number":42, "node_id":"node", "state":"closed", "merged":true,
        "merge_commit_sha":"f".repeat(40),
        "head":{"sha":"head"}, "html_url":"https://github.com/org/repo/pull/42",
        "base":{"ref":"main","sha":"advanced","repo":{"full_name":"org/repo"}}
    });
    let altered = |obj: &Value, key: &str, value: Value| {
        let mut other = obj.clone();
        *other.pointer_mut(key).unwrap() = value;
        other
    };
    let refused = altered(&receipt, "/merged", json!(false));
    let mut cases = vec![
        ("no object", Value::Null, Value::Null, false, 1),
        ("refusal", refused, observed.clone(), false, 0),
        ("confirmed", receipt.clone(), Value::Null, true, 0),
        ("lost reply", Value::Null, observed.clone(), true, 1),
    ];
    for (key, value) in [
        ("/id", json!("other")),
        ("/number", json!(41)),
        ("/headRefOid", json!("other")),
        ("/baseRefName", json!("other")),
        ("/repository/nameWithOwner", json!("other/repo")),
        ("/mergeCommit", Value::Null),
        ("/merged", Value::Null),
    ] {
        cases.push((key, altered(&receipt, key, value), Value::Null, false, 1));
    }
    for (key, value) in [
        ("/node_id", json!("other")),
        ("/number", json!(41)),
        ("/head/sha", json!("other")),
        ("/base/ref", json!("other")),
        ("/base/repo/full_name", json!("other/repo")),
        ("/state", json!("open")),
        ("/merged", json!(false)),
        ("/merge_commit_sha", json!("short")),
    ] {
        cases.push((key, Value::Null, altered(&observed, key, value), false, 1));
    }
    for (case, payload, read, confirmed, reads) in cases {
        let calls = Arc::new(AtomicUsize::new(0));
        let read_calls = Arc::new(AtomicUsize::new(0));
        let (posts, gets) = (calls.clone(), read_calls.clone());
        let server = Router::new()
            .route(
                "/graphql",
                post(move |Json(body): Json<Value>| async move {
                    posts.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(body["variables"]["pullRequestId"], "node");
                    assert_eq!(body["variables"]["expectedHeadOid"], "head");
                    Json(json!({"data":{"mergePullRequest":{"pullRequest":payload}}}))
                }),
            )
            .route(
                "/repos/org/repo/pulls/42",
                get(move || async move {
                    gets.fetch_add(1, Ordering::SeqCst);
                    Json(read)
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, server).await.unwrap() });
        let scm = GitHubScmClient::new(
            GitHubConfig::new(SecretToken::new("bot"), Some(SecretToken::new("rev")))
                .with_base_urls(&base, format!("{base}/graphql")),
        )
        .unwrap();
        let fix = setup_git_and_store();
        let gate = fix
            .store
            .create_pr_gate(NewPrGate {
                run_id: "run1".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/x".into(),
                base_sha: fix.base_sha.clone(),
                head_sha: "head".into(),
                touched_paths: vec![],
            })
            .unwrap();
        fix.store
            .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
            .unwrap();
        fix.store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
            .unwrap();
        let gate = fix.store.approve_pr_gate(&gate.id, "head").unwrap();
        let id = gate.id.clone();
        let guard = auto_merge_locks().lock(&id).await;
        let merged = merge_immediately(
            &MergeDeps {
                window: fix.store.gate_action_window().unwrap(),
                store: &fix.store,
                scm: &scm,
            },
            guard,
            gate,
            "head".into(),
            "node".into(),
            Some("hub"),
        )
        .await;
        task.abort();
        assert_eq!(merged.is_ok(), confirmed, "{case}");
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{case}");
        assert_eq!(read_calls.load(Ordering::SeqCst), reads, "{case}");
        let gate = fix.store.pr_gate(&id).unwrap();
        assert_eq!(
            gate.status,
            if confirmed {
                PrGateStatus::Merged
            } else {
                PrGateStatus::AwaitingHumanApproval
            },
            "{case}"
        );
        assert_eq!(gate.merged_sha, confirmed.then(|| "f".repeat(40)), "{case}");
        let ticket: String = fix
            .store
            .read(|db| {
                Ok(db.query_row("SELECT status FROM tickets WHERE id='t1'", [], |r| r.get(0))?)
            })
            .unwrap();
        assert_eq!(ticket, if confirmed { "done" } else { "active" }, "{case}");
        if !confirmed && reads == 1 {
            assert!(
                gate.status_detail
                    .as_deref()
                    .is_some_and(|d| d.contains("not confirmed")),
                "{case}"
            );
        }
    }
}

#[tokio::test]
async fn hosted_approval_interrupt_between_landing_and_settlement_recovers_without_second_merge() {
    let fix = setup_git_and_store();
    let project = polyclave_os::canonical_real_path(&fix._dir.path().join("work"))
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let mirror = fix.mirror.to_string_lossy().into_owned();
    fix.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET repo_cwd=?1, mirror_remote=?2 WHERE id='run1'",
                [&project, &mirror],
            )?;
            db.execute("UPDATE tickets SET repo_cwd=?1 WHERE id='t1'", [&project])?;
            Ok(())
        })
        .unwrap();
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.good_head_sha);
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    let deps = arming_deps(&fix, scm.clone()).await;
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/atomic-settlement");
    authorize_review_off(&fix, request.scm_policy);
    request.review_mode = Some(ReviewMode::Off);
    let gate = run_pr_gate(&deps, request).await.unwrap();

    fix.store
        .write(|db| {
            db.execute_batch(
                "CREATE TRIGGER gap BEFORE UPDATE OF status ON tickets
                 WHEN NEW.status='done' BEGIN SELECT RAISE(ABORT, 'ticket'); END;",
            )?;
            Ok(())
        })
        .unwrap();

    let interrupted = approve_pr_gate_by(
        &deps,
        &gate.id,
        &gate.head_sha,
        None,
        ApprovalActor::LocalClient,
    )
    .await;
    assert!(interrupted.is_err());
    assert_eq!(scm.ops(), vec!["merge"]);

    let landed = fix.store.pr_gate(&gate.id).unwrap();
    assert_eq!(landed.status, PrGateStatus::Merged);
    assert!(landed.merged_sha.is_some());
    assert!(fix
        .store
        .pending_gate_settlements()
        .unwrap()
        .contains(&gate.id));
    let ticket_status = || {
        fix.store
            .read(|db| {
                Ok(
                    db.query_row("SELECT status FROM tickets WHERE id='t1'", [], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
            .unwrap()
    };
    assert_eq!(ticket_status(), "active");

    fix.store
        .write(|db| {
            db.execute_batch("DROP TRIGGER gap")?;
            Ok(())
        })
        .unwrap();
    scm.state.merged.store(true, Ordering::SeqCst);
    scm.state.closed.store(true, Ordering::SeqCst);

    let recovered = approve_pr_gate_by(
        &deps,
        &gate.id,
        &gate.head_sha,
        None,
        ApprovalActor::LocalClient,
    )
    .await
    .unwrap();
    assert_eq!(recovered.status, PrGateStatus::Merged);
    assert_eq!(scm.ops(), vec!["merge"]);
    assert_eq!(ticket_status(), "done");
    assert!(!fix
        .store
        .pending_gate_settlements()
        .unwrap()
        .contains(&gate.id));
    assert_eq!(
        fix.store.gate_settlement(&gate.id).unwrap().unwrap().next,
        polyclave_store::SettlementStep::Complete
    );

    let again = approve_pr_gate_by(
        &deps,
        &gate.id,
        &gate.head_sha,
        None,
        ApprovalActor::LocalClient,
    )
    .await
    .unwrap();
    assert_eq!(again.status, PrGateStatus::Merged);
    assert_eq!(scm.ops(), vec!["merge"]);
}

#[tokio::test]
async fn local_job_merge_recovery_freezes_original_approver_and_candidate() {
    let fix = setup_git_and_store();
    let work = fix._dir.path().join("local-job-work");
    std::fs::create_dir_all(work.join("src")).unwrap();
    git(&work, &["init", "-b", "main", "--template="]);
    git(&work, &["config", "user.name", "Test"]);
    git(&work, &["config", "user.email", "test@example.invalid"]);
    std::fs::write(work.join("src/lib.rs"), "pub fn base() {}\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "base"]);
    let base_sha = git(&work, &["rev-parse", "HEAD"]);

    git(&work, &["checkout", "-b", "lead/job"]);
    std::fs::write(work.join("src/lib.rs"), "pub fn base() -> i32 { 2 }\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "job"]);
    let head_sha = git(&work, &["rev-parse", "HEAD"]);
    git(&work, &["checkout", "main"]);

    let work_real = polyclave_os::canonical_real_path(&work).unwrap();
    let work_str = work_real.to_str().unwrap().to_owned();
    fix.store
        .write({
            let repo = work_str.clone();
            let base = base_sha.clone();
            move |db| {
                db.execute(
                    "UPDATE runs SET repo_cwd=?1, base_sha=?2 WHERE id='run1'",
                    [&repo, &base],
                )?;
                db.execute("UPDATE tickets SET repo_cwd=?1 WHERE id='t1'", [&repo])?;
                Ok(())
            }
        })
        .unwrap();

    let gate = fix
        .store
        .create_job_branch_pr_gate(
            NewJobBranchPrGate {
                run_id: "run1".into(),
                ticket_id: "t1".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/job".into(),
                base_branch: "main".into(),
                base_sha: base_sha.clone(),
                head_sha: head_sha.clone(),
                touched_paths: vec!["src/**".into()],
            },
            None,
            Some(ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    let gate = fix.store.await_human_approval(&gate.id, &head_sha).unwrap();

    let delivery = polyclave_store::Delivery::LocalJob {
        repo: work_str,
        target: "main".into(),
        job: "lead/job".into(),
        old_job: head_sha.clone(),
    };
    let progress = polyclave_store::GateSettlement::new(&gate, delivery, Some("hub".into()))
        .with_approver(ApprovalActor::LocalClient);
    fix.store
        .begin_local_job_merge(&gate, progress.clone())
        .unwrap();

    // Changing either the approver or the candidate must be rejected.
    let mut wrong_actor = progress.clone();
    wrong_actor.approver = Some(ApprovalActor::Internal);
    assert!(matches!(
        fix.store.begin_local_job_merge(&gate, wrong_actor),
        Err(polyclave_store::Error::ConflictError)
    ));
    let mut wrong_candidate = gate.clone();
    wrong_candidate.head_sha = "deadbeef".into();
    assert!(matches!(
        fix.store.begin_local_job_merge(&wrong_candidate, progress),
        Err(polyclave_store::Error::ConflictError)
    ));

    // Simulate crash after git fast-forward but before DB terminal status write.
    git(&work, &["merge", "--ff-only", &head_sha]);
    assert!(matches!(
        fix.store.record_local_job_branch_merged_by(
            &gate.id,
            &head_sha,
            &head_sha,
            "merged",
            ApprovalActor::Internal,
        ),
        Err(polyclave_store::Error::ConflictError)
    ));

    let mirror_root = fix._dir.path().join("mirror-manager");
    std::fs::create_dir_all(&mirror_root).unwrap();
    let mgr = Arc::new(polyclave_core::mirror::MirrorManager::new(&mirror_root).unwrap());
    let before_reflog = git(&work, &["reflog", "show", "main"]);
    let reconciled = crate::settlement::reconcile_local(&fix.store, mgr.clone(), &gate)
        .await
        .unwrap();
    assert_eq!(reconciled.status, PrGateStatus::Merged);
    assert_eq!(reconciled.merged_sha.as_deref(), Some(head_sha.as_str()));

    let (history, ticket_status): (String, String) = fix
        .store
        .read(|db| {
            Ok(db.query_row(
                "SELECT pr_gates.approval_history_json, tickets.status
                 FROM pr_gates JOIN tickets ON tickets.id = pr_gates.ticket_id
                 WHERE pr_gates.id=?1",
                [&gate.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    let receipts: Vec<Value> = serde_json::from_str(&history).unwrap();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["actor"], "local_client");
    assert_eq!(receipts[0]["source"], "local_auth");
    assert_eq!(receipts[0]["head_sha"], head_sha);
    assert_eq!(ticket_status, "done");

    let again = crate::settlement::reconcile_local(&fix.store, mgr, &reconciled)
        .await
        .unwrap();
    assert_eq!(again.status, PrGateStatus::Merged);
    assert_eq!(git(&work, &["reflog", "show", "main"]), before_reflog);
}

#[tokio::test]
async fn stale_observer_readback_before_pause_intent_does_not_clear_it() {
    let fix = setup_git_and_store();
    let gate = fix
        .store
        .create_pr_gate_with_policy(
            NewPrGate {
                run_id: "run1".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/stale-readback".into(),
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
    let approved = fix.store.approve_pr_gate(&gate.id, &gate.head_sha).unwrap();
    let armed = fix
        .store
        .arm_auto_merge(&approved.id, &approved.head_sha)
        .unwrap()
        .unwrap();
    let armed = fix.store.confirm_auto_merge(&armed.id).unwrap();
    assert_eq!(fix.store.pr_gate_remote_intent(&armed.id).unwrap(), None);

    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&armed.head_sha);
    *scm.state.base_sha.lock().unwrap() = armed.base_sha.clone();
    // Stale readback starts before Pause and observes auto_merge_enabled = false.
    *scm.state.enabled.lock().unwrap() = false;
    scm.state.hold_state.store(true, Ordering::SeqCst);

    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());
    let (poll_res, ()) = tokio::join!(observer.poll_once(), async {
        scm.started.acquire().await.unwrap().forget();

        // A newer Pause intent arrives while the observer's get_pr_state is in flight,
        // and the remote disable answer is lost so revoke uncertainty must stay.
        scm.state.hold_state.store(false, Ordering::SeqCst);
        *scm.state.enabled.lock().unwrap() = true;
        scm.state.lose_disable.store(true, Ordering::SeqCst);
        assert!(
            pause_all(&fix.store, scm.as_ref(), None)
                .await
                .unwrap()
                .paused
        );
        let after_pause = fix.store.pr_gate(&armed.id).unwrap();
        assert!(after_pause.auto_merge_armed);
        assert_eq!(after_pause.status, PrGateStatus::AutoMergeArmed);
        assert_eq!(
            fix.store
                .pr_gate_remote_intent(&armed.id)
                .unwrap()
                .as_deref(),
            Some("disable")
        );

        scm.release.add_permits(1);
    });
    poll_res.unwrap();

    let after_stale = fix.store.pr_gate(&armed.id).unwrap();
    assert!(after_stale.auto_merge_armed);
    assert_eq!(after_stale.status, PrGateStatus::AutoMergeArmed);
    assert_eq!(
        fix.store
            .pr_gate_remote_intent(&armed.id)
            .unwrap()
            .as_deref(),
        Some("disable")
    );

    // A fresh readback taken under the current disable intent confirms disarm and settles.
    *scm.state.enabled.lock().unwrap() = false;
    observer.poll_once().await.unwrap();

    let settled = fix.store.pr_gate(&armed.id).unwrap();
    assert!(!settled.auto_merge_armed);
    assert_eq!(settled.status, PrGateStatus::Paused);
    assert_eq!(fix.store.pr_gate_remote_intent(&armed.id).unwrap(), None);
}

struct CiRecheckFakeGh {
    head_sha: String,
    base_sha: String,
    runs: Mutex<Vec<Value>>,
    protection: Mutex<Value>,
    protection_error: AtomicBool,
    merge_state: Mutex<&'static str>,
    armed: AtomicBool,
    merges: AtomicUsize,
}

fn fake_check_run(id: u64, sha: &str, name: &str, conclusion: Option<&str>) -> Value {
    json!({
        "id": id,
        "name": name,
        "app": {"id": 45},
        "head_sha": sha,
        "status": if conclusion.is_some() { "completed" } else { "in_progress" },
        "conclusion": conclusion,
    })
}

async fn spawn_ci_recheck_fake_github(
    head_sha: String,
    base_sha: String,
) -> (String, Arc<CiRecheckFakeGh>, tokio::task::JoinHandle<()>) {
    let gh = Arc::new(CiRecheckFakeGh {
        head_sha,
        base_sha,
        runs: Mutex::new(Vec::new()),
        protection: Mutex::new(json!({"required_status_checks":{"contexts":["build"]}})),
        protection_error: AtomicBool::new(false),
        merge_state: Mutex::new("CLEAN"),
        armed: AtomicBool::new(false),
        merges: AtomicUsize::new(0),
    });
    let app = Router::new()
        .fallback(
            |State(gh): State<Arc<CiRecheckFakeGh>>,
             uri: axum::http::Uri,
             bytes: axum::body::Bytes| async move {
                let path = uri.path();
                let auto = gh
                    .armed
                    .load(Ordering::SeqCst)
                    .then(|| json!({"enabled": true}));
                let value = if path == "/repos/org/repo/pulls/42" {
                    json!({
                        "number": 42,
                        "node_id": "PR_node_42",
                        "state": "open",
                        "head": {"sha": gh.head_sha},
                        "base": {"ref": "main", "sha": gh.base_sha, "repo": {"full_name": "org/repo"}},
                        "html_url": "https://github.com/org/repo/pull/42",
                        "merged": false,
                        "mergeable": true,
                        "auto_merge": auto,
                    })
                } else if path == format!("/repos/org/repo/commits/{}/check-runs", gh.head_sha) {
                    let rows = gh.runs.lock().unwrap();
                    json!({"total_count": rows.len(), "check_runs": *rows})
                } else if path == format!("/repos/org/repo/commits/{}/status", gh.head_sha) {
                    json!({"sha": gh.head_sha, "total_count": 0, "statuses": [], "state": "pending"})
                } else if path == "/repos/org/repo/branches/main/protection" {
                    if gh.protection_error.load(Ordering::SeqCst) {
                        return (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            Json(json!({})),
                        );
                    }
                    gh.protection.lock().unwrap().clone()
                } else if path == "/repos/org/repo/rules/branches/main"
                    || path.ends_with("/reviews")
                    || path.ends_with("/comments")
                {
                    json!([])
                } else if path == "/graphql" {
                    let body: Value = serde_json::from_slice(&bytes).unwrap();
                    let query = body["query"].as_str().unwrap_or("");
                    if query.contains("enablePullRequestAutoMerge") {
                        gh.armed.store(true, Ordering::SeqCst);
                        json!({"data":{"enablePullRequestAutoMerge":{"pullRequest":{"id":"PR_node_42"}}}})
                    } else if query.contains("disablePullRequestAutoMerge") {
                        gh.armed.store(false, Ordering::SeqCst);
                        json!({"data":{"disablePullRequestAutoMerge":{"pullRequest":{"id":"PR_node_42","merged":false,"autoMergeRequest":null}}}})
                    } else if query.contains("mergePullRequest") {
                        gh.merges.fetch_add(1, Ordering::SeqCst);
                        json!({"data":{"mergePullRequest":{"pullRequest":{
                            "id":"PR_node_42",
                            "merged":true,
                            "headRefOid":gh.head_sha,
                            "number":42,
                            "baseRefName":"main",
                            "repository":{"nameWithOwner":"org/repo"},
                            "mergeCommit":{"oid":"f".repeat(40)}
                        }}}})
                    } else {
                        json!({"data":{"node":{"mergeStateStatus": *gh.merge_state.lock().unwrap()}}})
                    }
                } else {
                    return (axum::http::StatusCode::NOT_FOUND, Json(json!({})));
                };
                (axum::http::StatusCode::OK, Json(value))
            },
        )
        .with_state(gh.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), gh, handle)
}

fn setup_ci_recheck_gate(fix: &GitFixture, status: PrGateStatus) -> PrGateDto {
    let head_sha = fix.good_head_sha.clone();
    fix.store
        .write(move |db| {
            db.execute("UPDATE runs SET result_sha=?1 WHERE id='run1'", [&head_sha])?;
            Ok(())
        })
        .unwrap();
    let gate = fix
        .store
        .create_pr_gate_with_policy(
            NewPrGate {
                run_id: "run1".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/ci-recheck".into(),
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
        .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
        .unwrap();
    fix.store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "test".into(),
                reviewed_sha: fix.good_head_sha.clone(),
                verdict: ReviewVerdict::Approve,
                comments: String::new(),
                github_review_id: None,
            },
        )
        .unwrap();
    fix.store.set_pr_gate_status(&gate.id, status).unwrap();
    fix.store.pr_gate(&gate.id).unwrap()
}

fn set_ci_policy(store: &Store, policy: polyclave_store::RepoCiPolicy) {
    store
        .patch_repo_scm_with_ci(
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
            Some(policy),
        )
        .unwrap();
}

#[tokio::test]
async fn armed_gate_disarms_when_late_required_check_arrives() {
    let fix = setup_git_and_store();
    let gate = setup_ci_recheck_gate(&fix, PrGateStatus::AwaitingHumanApproval);
    let (base_url, gh, server) =
        spawn_ci_recheck_fake_github(fix.good_head_sha.clone(), fix.base_sha.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );

    *gh.runs.lock().unwrap() = vec![fake_check_run(
        1,
        &fix.good_head_sha,
        "build",
        Some("success"),
    )];
    *gh.merge_state.lock().unwrap() = "BLOCKED";
    let armed = merge_or_arm_approved_gate(
        &fix.store,
        scm.as_ref(),
        &gate.id,
        &fix.good_head_sha,
        polyclave_store::ApprovalActor::LocalClient,
        None,
    )
    .await
    .unwrap();
    assert!(armed.auto_merge_armed);
    assert!(gh.armed.load(Ordering::SeqCst));

    // A late required check arrives on the same SHA while auto-merge is armed.
    *gh.runs.lock().unwrap() = vec![
        fake_check_run(1, &fix.good_head_sha, "build", Some("success")),
        fake_check_run(2, &fix.good_head_sha, "late-required", None),
    ];
    crate::scm_observer::ScmObserver::new(fix.store.clone(), scm)
        .poll_once()
        .await
        .unwrap();

    let updated = fix.store.pr_gate(&gate.id).unwrap();
    assert!(!gh.armed.load(Ordering::SeqCst));
    assert!(!updated.auto_merge_armed);
    assert_eq!(updated.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gh.merges.load(Ordering::SeqCst), 0);
    server.abort();
}

#[tokio::test]
async fn successful_rerun_replaces_historical_failure_and_merges() {
    let fix = setup_git_and_store();
    let gate = setup_ci_recheck_gate(&fix, PrGateStatus::Reviewing);
    let (base_url, gh, server) =
        spawn_ci_recheck_fake_github(fix.good_head_sha.clone(), fix.base_sha.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm);

    // Poll 1 records a historical failure for check id 1.
    *gh.runs.lock().unwrap() = vec![fake_check_run(
        1,
        &fix.good_head_sha,
        "build",
        Some("failure"),
    )];
    observer.poll_once().await.unwrap();

    // A rerun of the same check (new check_run id 2) passes on the same SHA,
    // while GitHub still returns the superseded historical failure (id 1).
    *gh.runs.lock().unwrap() = vec![
        fake_check_run(1, &fix.good_head_sha, "build", Some("failure")),
        fake_check_run(2, &fix.good_head_sha, "build", Some("success")),
    ];
    *gh.merge_state.lock().unwrap() = "CLEAN";
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    observer.poll_once().await.unwrap();

    assert_eq!(gh.merges.load(Ordering::SeqCst), 1);
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::Merged
    );
    server.abort();
}

#[tokio::test]
async fn historical_failure_without_rerun_still_blocks() {
    let fix = setup_git_and_store();
    let gate = setup_ci_recheck_gate(&fix, PrGateStatus::Reviewing);
    let (base_url, gh, server) =
        spawn_ci_recheck_fake_github(fix.good_head_sha.clone(), fix.base_sha.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm);

    *gh.runs.lock().unwrap() = vec![fake_check_run(
        1,
        &fix.good_head_sha,
        "build",
        Some("failure"),
    )];
    observer.poll_once().await.unwrap();

    *gh.merge_state.lock().unwrap() = "CLEAN";
    fix.store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    observer.poll_once().await.unwrap();

    assert_eq!(gh.merges.load(Ordering::SeqCst), 0);
    assert_eq!(
        fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    server.abort();
}

#[tokio::test]
async fn armed_gate_stays_armed_when_candidate_ci_read_fails() {
    let fix = setup_git_and_store();
    let gate = setup_ci_recheck_gate(&fix, PrGateStatus::AwaitingHumanApproval);
    let (base_url, gh, server) =
        spawn_ci_recheck_fake_github(fix.good_head_sha.clone(), fix.base_sha.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());

    *gh.runs.lock().unwrap() = vec![fake_check_run(
        1,
        &fix.good_head_sha,
        "build",
        Some("success"),
    )];
    *gh.merge_state.lock().unwrap() = "BLOCKED";
    let armed = merge_or_arm_approved_gate(
        &fix.store,
        scm.as_ref(),
        &gate.id,
        &fix.good_head_sha,
        polyclave_store::ApprovalActor::LocalClient,
        None,
    )
    .await
    .unwrap();
    assert!(armed.auto_merge_armed);
    assert!(gh.armed.load(Ordering::SeqCst));

    // A transient candidate_ci read failure must not disarm or write disable_auto_merge.
    gh.protection_error.store(true, Ordering::SeqCst);
    observer.poll_once().await.unwrap();
    assert!(gh.armed.load(Ordering::SeqCst));
    assert!(fix.store.pr_gate(&gate.id).unwrap().auto_merge_armed);

    let current = fix.store.pr_gate(&gate.id).unwrap();
    reconcile_arms(&fix.store, scm.as_ref(), vec![current], false)
        .await
        .unwrap();
    assert!(gh.armed.load(Ordering::SeqCst));
    assert!(fix.store.pr_gate(&gate.id).unwrap().auto_merge_armed);
    server.abort();
}

#[tokio::test]
async fn optional_check_does_not_block_armed_or_default_approval() {
    let fix = setup_git_and_store();
    set_ci_policy(
        &fix.store,
        polyclave_store::RepoCiPolicy {
            mode: polyclave_store::CiMode::Required,
            required: vec!["build".into()],
            optional: vec!["lint".into()],
            no_remote_ci: false,
        },
    );
    let gate = setup_ci_recheck_gate(&fix, PrGateStatus::AwaitingHumanApproval);
    let (base_url, gh, server) =
        spawn_ci_recheck_fake_github(fix.good_head_sha.clone(), fix.base_sha.clone()).await;
    let scm = Arc::new(
        GitHubScmClient::new(
            GitHubConfig::new(
                SecretToken::new("bot-tok"),
                Some(SecretToken::new("rev-tok")),
            )
            .with_base_urls(&base_url, format!("{base_url}/graphql")),
        )
        .unwrap(),
    );
    let observer = crate::scm_observer::ScmObserver::new(fix.store.clone(), scm.clone());

    // Arm with build passing and optional lint failing.
    *gh.runs.lock().unwrap() = vec![
        fake_check_run(1, &fix.good_head_sha, "build", Some("success")),
        fake_check_run(2, &fix.good_head_sha, "lint", Some("failure")),
    ];
    *gh.merge_state.lock().unwrap() = "BLOCKED";
    let armed = merge_or_arm_approved_gate(
        &fix.store,
        scm.as_ref(),
        &gate.id,
        &fix.good_head_sha,
        polyclave_store::ApprovalActor::LocalClient,
        None,
    )
    .await
    .unwrap();
    assert!(armed.auto_merge_armed);

    // Optional check failure keeps auto-merge armed on observer poll.
    observer.poll_once().await.unwrap();
    assert!(gh.armed.load(Ordering::SeqCst));
    assert!(fix.store.pr_gate(&gate.id).unwrap().auto_merge_armed);
    // The store refuses a CI contract change under an armed gate, so the
    // late-required-check disarm is covered by
    // armed_gate_disarms_when_late_required_check_arrives.
    server.abort();
}

#[tokio::test]
async fn pr_head_moving_or_closing_before_review_submit_refuses_stale_review() {
    struct MutatePrOnOpenScm {
        inner: Arc<RacingScm>,
        moved_head: Option<String>,
        close_pr: bool,
    }
    impl ScmClient for MutatePrOnOpenScm {
        fn candidate_ci<'a>(
            &'a self,
            repo: &'a str,
            base: &'a str,
            head: &'a str,
        ) -> BoxFuture<'a, std::result::Result<crate::scm::CandidateCi, ScmError>> {
            self.inner.candidate_ci(repo, base, head)
        }
        fn request_reviewers<'a>(
            &'a self,
            repo: &'a str,
            number: u64,
            logins: &'a [String],
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            self.inner.request_reviewers(repo, number, logins)
        }
        fn comment_on_pr<'a>(
            &'a self,
            repo: &'a str,
            number: u64,
            body: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            self.inner.comment_on_pr(repo, number, body)
        }
        fn get_pr_review_decision<'a>(
            &'a self,
            id: &'a str,
        ) -> BoxFuture<'a, std::result::Result<Option<String>, ScmError>> {
            self.inner.get_pr_review_decision(id)
        }
        fn preflight_repo<'a>(
            &'a self,
            repo: &'a str,
            base: &'a str,
            policy: polyclave_proto::ScmPolicy,
        ) -> BoxFuture<'a, std::result::Result<PreflightReport, ScmError>> {
            self.inner.preflight_repo(repo, base, policy)
        }
        fn open_or_find_pr<'a>(
            &'a self,
            req: OpenPrRequest,
        ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
            let inner = self.inner.clone();
            let moved_head = self.moved_head.clone();
            let close_pr = self.close_pr;
            Box::pin(async move {
                let pr = inner.open_or_find_pr(req).await?;
                if let Some(sha) = moved_head {
                    inner.set_head(&sha);
                }
                if close_pr {
                    inner.state.closed.store(true, Ordering::SeqCst);
                }
                Ok(pr)
            })
        }
        fn submit_review<'a>(
            &'a self,
            req: SubmitReviewRequest,
        ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
            self.inner.submit_review(req)
        }
        fn enable_auto_merge<'a>(
            &'a self,
            node: &'a str,
            head: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            self.inner.enable_auto_merge(node, head)
        }
        fn disable_auto_merge<'a>(
            &'a self,
            node: &'a str,
        ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
            self.inner.disable_auto_merge(node)
        }
        fn merge_pull_request<'a>(
            &'a self,
            node: &'a str,
            head: &'a str,
        ) -> BoxFuture<'a, std::result::Result<crate::scm::MergeReceipt, ScmError>> {
            self.inner.merge_pull_request(node, head)
        }
        fn get_pr_state<'a>(
            &'a self,
            repo_slug: &'a str,
            pr_number: u64,
        ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
            self.inner.get_pr_state(repo_slug, pr_number)
        }
        fn list_pr_checks_and_comments<'a>(
            &'a self,
            repo: &'a str,
            pr: u64,
            head: &'a str,
        ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
            self.inner.list_pr_checks_and_comments(repo, pr, head)
        }
    }

    // 1. PR head moves between open_or_find_pr and submit_review.
    let fix = setup_git_and_store();
    let inner = RacingScm::new(EnableAnswer::Armed);
    let mut deps = arming_deps(&fix, inner.clone()).await;
    deps.scm = Arc::new(MutatePrOnOpenScm {
        inner: inner.clone(),
        moved_head: Some("moved-remote-head".into()),
        close_pr: false,
    });
    let mut request = range_request(&fix, &fix.good_head_sha, "feat/moved-before-review");
    request.hub_session_id = Some("hub".into());
    let gate = run_pr_gate(&deps, request).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated, "{gate:?}");
    assert!(
        inner.state.reviews.lock().unwrap().is_empty(),
        "stale review must not be submitted when PR head moved"
    );
    assert!(gate
        .status_detail
        .as_deref()
        .unwrap_or("")
        .contains("refusing stale review"));
    assert!(fix
        .store
        .hub_messages("hub")
        .unwrap()
        .iter()
        .any(|m| m.text.contains("refusing stale review")));

    // 2. PR closes between open_or_find_pr and submit_review.
    let fix_closed = setup_git_and_store();
    let inner_closed = RacingScm::new(EnableAnswer::Armed);
    let mut deps_closed = arming_deps(&fix_closed, inner_closed.clone()).await;
    deps_closed.scm = Arc::new(MutatePrOnOpenScm {
        inner: inner_closed.clone(),
        moved_head: None,
        close_pr: true,
    });
    let mut req_closed = range_request(
        &fix_closed,
        &fix_closed.good_head_sha,
        "feat/closed-before-review",
    );
    req_closed.hub_session_id = Some("hub".into());
    let gate_closed = run_pr_gate(&deps_closed, req_closed).await.unwrap();
    assert_eq!(
        gate_closed.status,
        PrGateStatus::Escalated,
        "{gate_closed:?}"
    );
    assert!(
        inner_closed.state.reviews.lock().unwrap().is_empty(),
        "stale review must not be submitted when PR is closed"
    );
    assert!(gate_closed
        .status_detail
        .as_deref()
        .unwrap_or("")
        .contains("refusing stale review"));
}
