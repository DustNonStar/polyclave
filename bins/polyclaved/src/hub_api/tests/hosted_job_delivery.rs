//! Approving a hosted job-branch gate through `POST /api/pr-gates/{id}/approve`:
//! the real gate, a real project, mirror and bare "GitHub" repository. Only
//! GitHub's API is a stand-in; its merge really changes the bare repository.
use super::local_landing::restart;
use super::*;
use polyclave_hub::scm::{
    CandidateCi, CheckRunInfo, CheckSource, MergeReceipt, PrBase, RequiredCheck,
};
use polyclave_proto::{PrGateDto, PrGateKind, PrGateStatus, ScmPolicy};
use polyclave_store::{Delivery, SettlementStep};

const JOB: &str = "lead/hosted-delivery";
const PR: u64 = 42;

struct Remote {
    ci: CandidateCi,
    /// The target branch of every CI evidence read.
    ci_bases: Vec<String>,
    merge_state: &'static str,
    squash: bool,
    auto_merge: bool,
    merged: Option<String>,
    /// Mutations that GitHub received.
    merges: usize,
    arms: usize,
}

struct GitHub {
    repo: PathBuf,
    state: Mutex<Remote>,
}

fn ci_run(name: &str, status: &str, conclusion: Option<&str>) -> CheckRunInfo {
    CheckRunInfo {
        source: CheckSource::Run { app_id: None },
        id: 1,
        name: name.into(),
        status: status.into(),
        conclusion: conclusion.map(str::to_owned),
        html_url: None,
    }
}

impl GitHub {
    fn new(repo: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            repo,
            state: Mutex::new(Remote {
                ci: CandidateCi {
                    required: vec![RequiredCheck {
                        context: "ci".into(),
                        app_id: None,
                    }],
                    checks: vec![ci_run("ci", "completed", Some("success"))],
                },
                ci_bases: Vec::new(),
                merge_state: "CLEAN",
                squash: true,
                auto_merge: false,
                merged: None,
                merges: 0,
                arms: 0,
            }),
        })
    }
    fn tip(&self, branch: &str) -> String {
        git_cmd(&self.repo, &["rev-parse", &format!("refs/heads/{branch}")])
    }
    /// Lands the PR on `main`, as a merge button, a merge call or auto-merge does.
    fn land(&self) -> String {
        let squash = self.state.lock().unwrap().squash;
        let (base, head) = (self.tip("main"), self.tip(JOB));
        let landed = if squash {
            let tree = format!("{head}^{{tree}}");
            git_cmd(
                &self.repo,
                &[
                    "-c",
                    "user.name=GitHub",
                    "-c",
                    "user.email=github@example.invalid",
                    "commit-tree",
                    &tree,
                    "-p",
                    &base,
                    "-m",
                    "squashed",
                ],
            )
        } else {
            head
        };
        git_cmd(
            &self.repo,
            &["update-ref", "refs/heads/main", &landed, &base],
        );
        self.state.lock().unwrap().merged = Some(landed.clone());
        landed
    }
    /// Merges and arms that GitHub was asked for.
    fn mutations(&self) -> (usize, usize) {
        let state = self.state.lock().unwrap();
        (state.merges, state.arms)
    }
}

impl ScmClient for GitHub {
    fn candidate_ci<'a>(
        &'a self,
        _repo: &'a str,
        base: &'a str,
        _head: &'a str,
    ) -> BoxFuture<'a, Result<CandidateCi, ScmError>> {
        let mut state = self.state.lock().unwrap();
        state.ci_bases.push(base.to_owned());
        let ci = CandidateCi {
            required: state.ci.required.clone(),
            checks: state.ci.checks.clone(),
        };
        Box::pin(async move { Ok(ci) })
    }
    fn preflight_repo<'a>(
        &'a self,
        _repo: &'a str,
        base: &'a str,
        _policy: ScmPolicy,
    ) -> BoxFuture<'a, Result<PreflightReport, ScmError>> {
        Box::pin(async move {
            Ok(PreflightReport {
                bot_login: "polyclave-bot".into(),
                reviewer_login: "polyclave-reviewer".into(),
                default_branch: base.into(),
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
        req: OpenPrRequest,
    ) -> BoxFuture<'a, Result<PullRequestInfo, ScmError>> {
        Box::pin(async move {
            Ok(PullRequestInfo {
                number: PR,
                node_id: "PR_node_42".into(),
                head_sha: self.tip(&req.head_branch),
                state: "open".into(),
                html_url: "https://github.com/org/repo/pull/42".into(),
                created: true,
            })
        })
    }
    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, Result<SubmittedReview, ScmError>> {
        Box::pin(async move {
            Ok(SubmittedReview {
                id: 9001,
                commit_id: req.reviewed_sha,
                state: "COMMENTED".into(),
                html_url: String::new(),
            })
        })
    }
    fn enable_auto_merge<'a>(
        &'a self,
        _node: &'a str,
        head: &'a str,
    ) -> BoxFuture<'a, Result<(), ScmError>> {
        assert_eq!(head, self.tip(JOB));
        let mut state = self.state.lock().unwrap();
        state.arms += 1;
        state.auto_merge = true;
        Box::pin(async { Ok(()) })
    }
    fn disable_auto_merge<'a>(&'a self, _node: &'a str) -> BoxFuture<'a, Result<(), ScmError>> {
        self.state.lock().unwrap().auto_merge = false;
        Box::pin(async { Ok(()) })
    }
    fn merge_pull_request<'a>(
        &'a self,
        _node: &'a str,
        head: &'a str,
    ) -> BoxFuture<'a, Result<MergeReceipt, ScmError>> {
        assert_eq!(head, self.tip(JOB));
        self.state.lock().unwrap().merges += 1;
        let merged_sha = self.land();
        Box::pin(async move {
            Ok(MergeReceipt {
                number: PR,
                repo_slug: "org/repo".into(),
                base_branch: "main".into(),
                merged_sha,
            })
        })
    }
    fn get_pr_state<'a>(
        &'a self,
        repo: &'a str,
        number: u64,
    ) -> BoxFuture<'a, Result<PrState, ScmError>> {
        let state = self.state.lock().unwrap();
        let merged = state.merged.clone();
        let pr = PrState {
            base: Some(PrBase {
                repo_slug: repo.into(),
                branch: "main".into(),
                sha: self.tip("main"),
            }),
            number,
            node_id: "PR_node_42".into(),
            state: if merged.is_some() { "closed" } else { "open" }.into(),
            merged: merged.is_some(),
            merged_by: merged.is_some().then(|| "polyclave-bot".into()),
            merge_commit_sha: merged,
            mergeable: Some(true),
            mergeable_state: None,
            merge_state_status: Some(state.merge_state.into()),
            head_sha: self.tip(JOB),
            auto_merge_enabled: state.auto_merge,
            html_url: String::new(),
        };
        Box::pin(async move { Ok(pr) })
    }
    fn list_pr_checks_and_comments<'a>(
        &'a self,
        _repo: &'a str,
        _number: u64,
        _head: &'a str,
    ) -> BoxFuture<'a, Result<PrChecksAndComments, ScmError>> {
        Box::pin(async {
            Ok(PrChecksAndComments {
                check_runs: Vec::new(),
                checks_complete: true,
                comments: Vec::new(),
                reviews: Vec::new(),
            })
        })
    }
}

/// Pushes from the host mirror into the bare repository.
struct Pusher(PathBuf);

impl MirrorPusher for Pusher {
    fn confirm_review_base<'a>(
        &'a self,
        _target: &'a polyclave_hub::publish_origin::PublishTarget,
        _mirror: &'a FsPath,
        _base: &'a str,
        _sha: &'a str,
    ) -> BoxFuture<'a, HubResult<()>> {
        Box::pin(async { Ok(()) })
    }
    fn push_verified_sha<'a>(
        &'a self,
        _target: &'a polyclave_hub::publish_origin::PublishTarget,
        mirror: &'a FsPath,
        sha: &'a str,
        branch: &'a str,
        _tip: Option<&'a str>,
    ) -> BoxFuture<'a, HubResult<()>> {
        let refspec = format!("{sha}:refs/heads/{branch}");
        git_cmd(mirror, &["push", self.0.to_str().unwrap(), &refspec]);
        Box::pin(async { Ok(()) })
    }
}

struct Job {
    dir: tempfile::TempDir,
    hub: Hub,
    github: Arc<GitHub>,
    repo: PathBuf,
    gate: String,
    base: String,
    head: String,
}

/// Two Runs of one job, reviewed and published, waiting for a person.
async fn waiting(policy: ScmPolicy) -> Job {
    let (dir, hub, _rx) = test_hub().await;
    let (repo, run1, run2, base, first, head) =
        setup_two_run_job_branch_fixture(dir.path(), &hub, JOB);
    // As after a real promotion.
    git_cmd(&repo, &["branch", &format!("polyclave/{run1}"), &first]);
    git_cmd(&repo, &["branch", &format!("polyclave/{run2}"), &head]);
    let remote = dir.path().join("github.git");
    std::fs::create_dir(&remote).unwrap();
    git_cmd(&remote, &["init", "--bare", "--template="]);
    let to_main = format!("{base}:refs/heads/main");
    git_cmd(&repo, &["push", remote.to_str().unwrap(), &to_main]);
    let github = GitHub::new(remote.clone());
    if policy != ScmPolicy::LocalOnly {
        let runs = [run1, run2.clone()];
        hub.store
            .write(move |db| {
                for run in &runs {
                    polyclave_store::insert_run_origin_snapshot(
                        db,
                        run,
                        &polyclave_store::OriginSnapshot {
                            urls: vec!["https://github.com/org/repo.git".into()],
                            push_urls: vec![],
                        },
                    )?;
                }
                Ok(())
            })
            .unwrap();
    }
    hub.set_scm(github.clone());
    hub.set_pusher(Arc::new(Pusher(remote)));
    hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
    hub.store
        .set_job_branch_host_checks_enabled(repo.to_str().unwrap(), false)
        .unwrap();
    hub.store
        .set_review_policy(ReviewMode::DailyHeterogeneous, vec![], 2, policy)
        .unwrap();
    let response = daemon_router(&hub)
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run2}/run"),
            json!({"kind": "job_branch", "job_branch": JOB, "hub_session_id": "hub"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let id = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    hub.wait_pr_gate(&id).await;
    let gate = hub.store.pr_gate(&id).unwrap();
    assert_eq!(gate.kind, PrGateKind::JobBranch);
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    let published = (policy != ScmPolicy::LocalOnly).then_some(PR as u32);
    assert_eq!(gate.pr_number, published);
    assert_eq!(gate.head_sha, head);
    assert_eq!(github.mutations(), (0, 0), "approval comes first");
    Job {
        dir,
        hub,
        github,
        repo,
        gate: id,
        base,
        head,
    }
}

impl Job {
    async fn approve(&self) -> (StatusCode, Value) {
        self.approve_sha(&self.head).await
    }
    async fn approve_sha(&self, sha: &str) -> (StatusCode, Value) {
        let response = daemon_router(&self.hub)
            .oneshot(authed_post(
                &format!("/api/pr-gates/{}/approve", self.gate),
                json!({"expected_sha": sha, "hub_session_id": "hub"}),
            ))
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }
    fn gate(&self) -> PrGateDto {
        self.hub.store.pr_gate(&self.gate).unwrap()
    }
    fn sql(&self, sql: &'static str) {
        self.hub
            .store
            .write(move |db| {
                db.execute_batch(sql)?;
                Ok(())
            })
            .unwrap();
    }
    async fn poll(&self) {
        let observer = self.hub.scm_observer(self.github.clone());
        observer.poll_once().await.unwrap();
    }
    /// Local branches of the project.
    fn branches(&self) -> Vec<String> {
        let out = git_cmd(&self.repo, &["for-each-ref", "--format=%(refname:short)"]);
        out.lines().map(str::to_owned).collect()
    }
    /// Ticket status, its closing notices, and approval receipts of the gate.
    fn ledger(&self) -> (String, i64, i64) {
        let id = self.gate.clone();
        self.hub
            .store
            .read(move |db| {
                Ok(db.query_row(
                    "SELECT (SELECT status FROM tickets WHERE id='t-b2'),
                         (SELECT count(*) FROM messages WHERE source='host' AND text LIKE 'Ticket t-b2 closed:%'),
                         json_array_length(COALESCE(approval_history_json,'[]'))
                     FROM pr_gates WHERE id=?1",
                    [&id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .unwrap()
    }
    /// Everything that a delivery leaves behind, and nothing twice.
    fn assert_delivered(&self, observed: bool, context: &str) {
        let gate = self.gate();
        assert_eq!(gate.status, PrGateStatus::Merged, "{context}: {gate:?}");
        assert_eq!(gate.merged_sha, self.github.state.lock().unwrap().merged);
        assert_eq!(gate.head_sha, self.head, "{context}");
        assert!(gate.approved_at.is_some(), "{context}");
        let settled = self.hub.store.gate_settlement(&self.gate).unwrap().unwrap();
        assert_eq!(settled.next, SettlementStep::Complete, "{context}");
        assert_eq!(
            settled.delivery,
            Delivery::Hosted {
                repo_slug: "org/repo".into(),
                pr: PR as u32,
                merger: None,
                observed,
            },
            "{context}"
        );
        assert_eq!(self.ledger(), ("done".into(), 1, 1), "{context}");
        assert_eq!(self.branches(), ["main"], "{context}");
        // The project is not touched otherwise, and neither is GitHub's branch.
        assert_eq!(git_cmd(&self.repo, &["rev-parse", "main"]), self.base);
        assert_eq!(self.github.tip(JOB), self.head, "{context}");
    }
    /// A refusal changed nothing, here or on GitHub.
    fn assert_untouched(&self, context: &str) {
        assert_eq!(self.github.mutations(), (0, 0), "{context}");
        assert_eq!(
            self.gate().status,
            PrGateStatus::AwaitingHumanApproval,
            "{context}"
        );
        assert_eq!(self.gate().merged_sha, None, "{context}");
        assert_eq!(self.ledger(), ("active".into(), 0, 0), "{context}");
        assert_eq!(self.branches().len(), 4, "{context}");
    }
}

#[tokio::test]
async fn hosted_job_delivery_approval_merges_settles_and_cleans_up_once() {
    for policy in [ScmPolicy::SingleAccount, ScmPolicy::Strict] {
        for squash in [true, false] {
            let context = format!("{policy:?} squash={squash}");
            let job = waiting(policy).await;
            job.github.state.lock().unwrap().squash = squash;
            // A poll of the open PR is not an approval.
            job.poll().await;
            job.assert_untouched(&context);

            let (status, body) = job.approve().await;
            assert_eq!(status, StatusCode::OK, "{context}: {body}");
            assert_eq!(body["status"], "merged", "{context}");
            assert_eq!(body["merged_sha"] != json!(job.head), squash, "{context}");
            job.assert_delivered(false, &context);

            // Again, and once more after GitHub was polled.
            for _ in 0..2 {
                assert_eq!(job.approve().await.0, StatusCode::OK, "{context}");
                job.poll().await;
            }
            job.assert_delivered(false, &context);
            assert_eq!(job.github.mutations(), (1, 0), "{context}");
            // The Run is based on the job branch; the rules of `main` count.
            let bases = job.github.state.lock().unwrap().ci_bases.clone();
            assert!(!bases.is_empty(), "{context}");
            assert!(bases.iter().all(|b| b == "main"), "{context}");
            job.hub.close().await;
        }
    }
}

#[tokio::test]
async fn hosted_job_delivery_simultaneous_approvals_merge_once() {
    let job = waiting(ScmPolicy::SingleAccount).await;
    let (first, second) = tokio::join!(job.approve(), job.approve());
    assert_eq!((first.0, second.0), (StatusCode::OK, StatusCode::OK));
    assert_eq!(job.github.mutations(), (1, 0));
    job.assert_delivered(false, "simultaneous");
    job.hub.close().await;
}

#[tokio::test]
async fn hosted_job_delivery_refuses_unsatisfied_ci_without_merging_or_arming() {
    for policy in [ScmPolicy::SingleAccount, ScmPolicy::Strict] {
        let job = waiting(policy).await;
        for (case, checks) in [
            (
                "missing",
                vec![ci_run("other", "completed", Some("success"))],
            ),
            ("pending", vec![ci_run("ci", "in_progress", None)]),
            ("failed", vec![ci_run("ci", "completed", Some("failure"))]),
            ("none", vec![]),
        ] {
            {
                let mut state = job.github.state.lock().unwrap();
                state.ci.checks = checks;
                state.merge_state = "BLOCKED";
            }
            let (status, body) = job.approve().await;
            assert_eq!(status, StatusCode::CONFLICT, "{case}");
            assert!(
                body["message"].as_str().unwrap().contains("CI evidence"),
                "{case}: {body}"
            );
            job.assert_untouched(&format!("{policy:?} {case}"));
        }
        job.hub.close().await;
    }
}

#[tokio::test]
async fn hosted_job_delivery_refuses_unsafe_candidates_without_merging() {
    const HEAD: &str = "UPDATE pr_reviews SET reviewed_sha='another'";
    for (case, reason) in [
        ("stale sha", ""),
        ("missing PR", ""),
        ("paused", "Resume first"),
        ("failed check", "failing host checks"),
        ("unfinished check", "failing host checks"),
        ("scope", "scope violations"),
        ("review off", "require a reviewer"),
        ("revise verdict", "approving review"),
        ("other head reviewed", "approving review"),
        ("PR head moved", ""),
        ("base moved", "PR base moved"),
    ] {
        let job = waiting(ScmPolicy::SingleAccount).await;
        let mut sha = job.head.clone();
        let check = |passed: bool| polyclave_store::NewPrGateCheck {
            checked_sha: job.head.clone(),
            command: "check".into(),
            exit_status: i32::from(!passed),
            output: String::new(),
            passed,
            skipped: false,
        };
        let store = &job.hub.store;
        match case {
            "stale sha" => sha = job.base.clone(),
            "missing PR" => job.sql("UPDATE pr_gates SET pr_number=NULL"),
            "paused" => {
                store.set_pause(true, None).unwrap();
            }
            "failed check" => {
                store.record_pr_gate_check(&job.gate, check(false)).unwrap();
            }
            "unfinished check" => store
                .begin_pr_gate_check(&job.gate, &job.head, "check")
                .unwrap(),
            "scope" => job.sql("UPDATE pr_gates SET scope_violations_json='[\"outside\"]'"),
            "review off" => job.sql("UPDATE pr_gates SET review_mode='off'"),
            "revise verdict" => job.sql("UPDATE pr_reviews SET verdict='revise'"),
            "other head reviewed" => job.sql(HEAD),
            "PR head moved" => {
                let name = format!("refs/heads/{JOB}");
                git_cmd(&job.github.repo, &["update-ref", &name, &job.base]);
            }
            _ => {
                git_cmd(
                    &job.github.repo,
                    &["update-ref", "refs/heads/main", &job.head],
                );
            }
        }
        let (status, body) = job.approve_sha(&sha).await;
        assert_eq!(status, StatusCode::CONFLICT, "{case}: {body}");
        if case == "stale sha" {
            assert_eq!(body["code"], "stale_candidate", "{body}");
        } else {
            let message = body["message"].as_str().unwrap();
            assert!(message.contains(reason), "{case}: {body}");
        }
        job.assert_untouched(case);

        // A passing check, or one of another commit, is no obstacle.
        if case == "failed check" {
            store.record_pr_gate_check(&job.gate, check(true)).unwrap();
            let mut other = check(false);
            other.checked_sha = job.base.clone();
            store.record_pr_gate_check(&job.gate, other).unwrap();
            assert_eq!(job.approve().await.0, StatusCode::OK);
            job.assert_delivered(false, case);
        }
        job.hub.close().await;
    }
}

#[tokio::test]
async fn hosted_job_delivery_arms_only_with_ready_ci_and_never_for_a_single_account() {
    let job = waiting(ScmPolicy::SingleAccount).await;
    job.github.state.lock().unwrap().merge_state = "BLOCKED";
    assert_eq!(job.approve().await.0, StatusCode::CONFLICT);
    assert_eq!(job.github.mutations(), (0, 0));
    assert_eq!(job.gate().status, PrGateStatus::AwaitingHumanApproval);
    job.hub.close().await;

    let job = waiting(ScmPolicy::Strict).await;
    job.github.state.lock().unwrap().merge_state = "BLOCKED";
    let (status, body) = job.approve().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "auto_merge_armed");
    assert_eq!(job.github.mutations(), (0, 1));
    assert_eq!(job.ledger(), ("active".into(), 0, 1));
    assert_eq!(job.branches().len(), 4);

    // GitHub merges later; the observer finishes the same delivery.
    job.github.land();
    job.poll().await;
    job.poll().await;
    job.assert_delivered(true, "armed");
    assert_eq!(job.github.mutations(), (0, 1));
    job.hub.close().await;
}

/// Reconnects what a new process reads from its configuration.
async fn restarted(mut job: Job) -> Job {
    job.hub = restart(job.dir.path(), job.hub).await;
    job.hub.set_scm(job.github.clone());
    job
}

#[tokio::test]
async fn hosted_job_delivery_resumes_settlement_after_a_restart_without_merging_again() {
    for (stop, left) in [
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF status ON tickets
             WHEN NEW.status='done' BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            SettlementStep::Ticket,
        ),
        // The Ticket is closed, but the journal does not know it yet.
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF settlement_json ON pr_gates
             WHEN json_extract(NEW.settlement_json,'$.next')='Notice'
             BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            SettlementStep::Ticket,
        ),
        // The branches are gone, but the journal does not know it yet.
        (
            "CREATE TRIGGER stop BEFORE UPDATE OF settlement_json ON pr_gates
             WHEN json_extract(NEW.settlement_json,'$.next')='Complete'
             BEGIN SELECT RAISE(ABORT, 'stop'); END;",
            SettlementStep::Cleanup,
        ),
    ] {
        for by_observer in [false, true] {
            let job = waiting(ScmPolicy::SingleAccount).await;
            job.sql(stop);
            assert_ne!(job.approve().await.0, StatusCode::OK, "{stop}");
            assert_eq!(job.gate().status, PrGateStatus::Merged, "{stop}");
            let journal = job.hub.store.gate_settlement(&job.gate).unwrap();
            assert_eq!(journal.unwrap().next, left, "{stop}");
            job.sql("DROP TRIGGER stop");

            let job = restarted(job).await;
            if by_observer {
                job.poll().await;
            } else {
                assert_eq!(job.approve().await.0, StatusCode::OK, "{stop}");
            }
            job.assert_delivered(false, stop);
            assert_eq!(job.approve().await.0, StatusCode::OK, "{stop}");
            job.assert_delivered(false, stop);
            assert_eq!(job.github.mutations(), (1, 0), "{stop}");
            job.hub.close().await;
        }
    }
}

#[tokio::test]
async fn hosted_job_delivery_stopped_before_the_checkpoint_never_merges_again() {
    let job = waiting(ScmPolicy::SingleAccount).await;
    job.sql(
        "CREATE TRIGGER stop BEFORE UPDATE OF status ON pr_gates
         WHEN NEW.status='merged' BEGIN SELECT RAISE(ABORT, 'stop'); END;",
    );
    assert_ne!(job.approve().await.0, StatusCode::OK);
    assert_eq!(job.gate().status, PrGateStatus::Approved);
    job.sql("DROP TRIGGER stop");

    let job = restarted(job).await;
    // GitHub says merged: recovery leaves that to the observer.
    job.hub
        .reconcile_auto_merge(job.github.clone())
        .await
        .unwrap();
    assert_eq!(job.approve().await.0, StatusCode::CONFLICT);
    assert_eq!(job.github.mutations(), (1, 0));
    job.poll().await;
    job.assert_delivered(true, "observed");
    assert_eq!(job.github.mutations(), (1, 0));
    job.hub.close().await;
}

#[tokio::test]
async fn hosted_job_delivery_returns_an_interrupted_approval_to_the_person() {
    let job = waiting(ScmPolicy::SingleAccount).await;
    // A stop between the approval receipt and the request to GitHub.
    job.hub
        .store
        .approve_pr_gate_by(&job.gate, &job.head, ApprovalActor::LocalClient)
        .unwrap();
    let job = restarted(job).await;
    let recovered = job.hub.reconcile_auto_merge(job.github.clone()).await;
    assert_eq!(recovered.unwrap(), 1);
    let gate = job.gate();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(gate.approved_at, None);
    assert_eq!(job.github.mutations(), (0, 0));
    assert_eq!(job.approve().await.0, StatusCode::OK);
    assert_eq!(job.gate().status, PrGateStatus::Merged);
    assert_eq!(job.github.mutations(), (1, 0));
    job.hub.close().await;
}

#[tokio::test]
async fn hosted_job_delivery_keeps_a_job_branch_that_moved_on() {
    let job = waiting(ScmPolicy::SingleAccount).await;
    let name = format!("refs/heads/{JOB}");
    git_cmd(&job.repo, &["update-ref", &name, &job.base]);
    assert_eq!(job.approve().await.0, StatusCode::OK);
    assert_eq!(job.gate().status, PrGateStatus::Merged);
    assert_eq!(job.branches(), [JOB, "main"]);
    assert_eq!(git_cmd(&job.repo, &["rev-parse", JOB]), job.base);
    assert_eq!(job.github.tip(JOB), job.head);
    job.hub.close().await;
}

#[tokio::test]
async fn hosted_job_delivery_leaves_the_local_only_path_unchanged() {
    let job = waiting(ScmPolicy::LocalOnly).await;
    let (status, body) = job.approve().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "merged");
    assert_eq!(body["merged_sha"], json!(job.head));
    // Fast-forwarded here; settlement deletes the merged local job branch and
    // GitHub is not involved.
    assert_eq!(git_cmd(&job.repo, &["rev-parse", "main"]), job.head);
    assert_eq!(job.branches(), ["main"]);
    let settled = job.hub.store.gate_settlement(&job.gate).unwrap().unwrap();
    assert!(matches!(settled.delivery, Delivery::LocalJob { .. }));
    assert_eq!(settled.next, SettlementStep::Complete);
    assert_eq!(job.ledger(), ("done".into(), 1, 1));
    assert_eq!(job.github.mutations(), (0, 0));
    assert_eq!(job.github.tip("main"), job.base);
    job.hub.close().await;
}

/// Job E review `r60eb0361`: a gate named only by `resume_gate_id` got the SCM
/// client of the current global policy, not the one it was admitted with.
#[tokio::test]
async fn hosted_job_delivery_resume_gate_id_keeps_the_admitted_scm_policy() {
    // Another Run of the job, then its Ticket: neither path names the gate.
    for target in ["rb0000001", "t-b2"] {
        let job = waiting(ScmPolicy::SingleAccount).await;
        assert_ne!(job.gate().run_id, target);
        // As after a failed host check: reviewed, but not published yet.
        job.sql("UPDATE pr_gates SET status='awaiting_checks', pr_number=NULL");
        job.hub
            .store
            .set_review_policy(
                ReviewMode::DailyHeterogeneous,
                vec![],
                2,
                ScmPolicy::LocalOnly,
            )
            .unwrap();

        let response = daemon_router(&job.hub)
            .oneshot(authed_post(
                &format!("/api/pr-gates/{target}/run"),
                json!({
                    "kind": "job_branch",
                    "job_branch": JOB,
                    "resume_gate_id": job.gate,
                    "hub_session_id": "hub",
                }),
            ))
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(status, StatusCode::OK, "{target}: {body}");
        assert_eq!(body["id"], json!(job.gate), "{target}");
        job.hub.wait_pr_gate(&job.gate).await;

        // Published on GitHub again, and still a hosted gate.
        let gate = job.gate();
        assert_eq!(
            gate.status,
            PrGateStatus::AwaitingHumanApproval,
            "{target}: {gate:?}"
        );
        assert_eq!(gate.scm_policy, Some(ScmPolicy::SingleAccount), "{target}");
        assert_eq!(gate.pr_number, Some(PR as u32), "{target}: {gate:?}");
        assert_eq!(job.hub.store.list_pr_gates().unwrap().len(), 1, "{target}");
        job.assert_untouched(target);

        let (status, body) = job.approve().await;
        assert_eq!(status, StatusCode::OK, "{target}: {body}");
        job.assert_delivered(false, target);
        assert_eq!(job.github.mutations(), (1, 0), "{target}");
        job.hub.close().await;
    }
}
