//! Hosted job-branch delivery through the real gate, a real bare mirror and the
//! real pusher against a local bare repository. Only GitHub's API is a stand-in.
use super::*;
use tokio::sync::Notify;

const JOB: &str = "lead/hosted";
const PR: u64 = 42;

/// Where the daemon "dies": the call never returns and the test drops the gate.
#[derive(Clone, Copy, Debug, PartialEq)]
enum HangAt {
    /// GitHub created the PR, but the answer never arrived.
    PrCreated,
    /// Before the review with this index reaches GitHub.
    Review(usize),
}

/// GitHub's API over the bare repository the pusher writes to.
struct FakeHub {
    remote: PathBuf,
    /// Every PR that was really created, as opposed to found.
    created: Mutex<Vec<OpenPrRequest>>,
    reviews: Mutex<Vec<SubmitReviewRequest>>,
    /// Arming, disarming or merging: only after an approval.
    merge_calls: Mutex<Vec<&'static str>>,
    hang_at: Mutex<Option<HangAt>>,
    hung: Notify,
}

impl FakeHub {
    fn hangs(&self, at: HangAt) -> bool {
        let hangs = *self.hang_at.lock().unwrap() == Some(at);
        if hangs {
            self.hung.notify_one();
        }
        hangs
    }
}

impl ScmClient for FakeHub {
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
        _policy: ScmPolicy,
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
        req: OpenPrRequest,
    ) -> BoxFuture<'a, std::result::Result<PullRequestInfo, ScmError>> {
        Box::pin(async move {
            let head_sha = remote_ref(&self.remote, &req.head_branch).expect("PR head is pushed");
            let created = {
                let mut prs = self.created.lock().unwrap();
                let new = !prs.iter().any(|pr| pr.head_branch == req.head_branch);
                if new {
                    prs.push(req);
                }
                new
            };
            if self.hangs(HangAt::PrCreated) {
                std::future::pending::<()>().await;
            }
            Ok(PullRequestInfo {
                number: PR,
                node_id: "PR_node_42".into(),
                head_sha,
                state: "open".into(),
                html_url: format!("https://github.com/org/repo/pull/{PR}"),
                created,
            })
        })
    }
    fn submit_review<'a>(
        &'a self,
        req: SubmitReviewRequest,
    ) -> BoxFuture<'a, std::result::Result<SubmittedReview, ScmError>> {
        Box::pin(async move {
            let index = self.reviews.lock().unwrap().len();
            if self.hangs(HangAt::Review(index)) {
                std::future::pending::<()>().await;
            }
            let commit_id = req.reviewed_sha.clone();
            self.reviews.lock().unwrap().push(req);
            Ok(SubmittedReview {
                id: 9001 + index as u64,
                commit_id,
                state: "COMMENTED".into(),
                html_url: String::new(),
            })
        })
    }
    fn enable_auto_merge<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.merge_calls.lock().unwrap().push("enable");
        Box::pin(async { Ok(()) })
    }
    fn disable_auto_merge<'a>(
        &'a self,
        _pr_node_id: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), ScmError>> {
        self.merge_calls.lock().unwrap().push("disable");
        Box::pin(async { Ok(()) })
    }
    fn merge_pull_request<'a>(
        &'a self,
        _pr_node_id: &'a str,
        _expected_head_oid: &'a str,
    ) -> BoxFuture<'a, std::result::Result<crate::scm::MergeReceipt, ScmError>> {
        self.merge_calls.lock().unwrap().push("merge");
        Box::pin(async { Ok(crate::scm::MergeReceipt::fixture(PR)) })
    }
    fn get_pr_state<'a>(
        &'a self,
        repo_slug: &'a str,
        number: u64,
    ) -> BoxFuture<'a, std::result::Result<PrState, ScmError>> {
        Box::pin(async move {
            Ok(PrState {
                base: Some(crate::scm::PrBase {
                    repo_slug: repo_slug.into(),
                    branch: "main".into(),
                    sha: remote_ref(&self.remote, "main").unwrap(),
                }),
                merge_commit_sha: None,
                number,
                node_id: "PR_node_42".into(),
                state: "open".into(),
                merged: false,
                merged_by: None,
                mergeable: Some(true),
                mergeable_state: Some("clean".into()),
                merge_state_status: Some("CLEAN".into()),
                head_sha: remote_ref(&self.remote, JOB).unwrap(),
                auto_merge_enabled: false,
                html_url: String::new(),
            })
        })
    }
    /// CI already failed, which would send an automatic gate to a person.
    fn list_pr_checks_and_comments<'a>(
        &'a self,
        _repo_slug: &'a str,
        _pr_number: u64,
        _head_sha: &'a str,
    ) -> BoxFuture<'a, std::result::Result<PrChecksAndComments, ScmError>> {
        Box::pin(async {
            Ok(PrChecksAndComments {
                check_runs: vec![crate::scm::CheckRunInfo {
                    source: crate::scm::CheckSource::Run { app_id: None },
                    id: 1,
                    name: "ci".into(),
                    status: "completed".into(),
                    conclusion: Some("failure".into()),
                    html_url: None,
                }],
                checks_complete: true,
                comments: Vec::new(),
                reviews: Vec::new(),
            })
        })
    }
}

fn remote_ref(remote: &Path, branch: &str) -> Option<String> {
    let out = StdCommand::new("git")
        .arg("-C")
        .arg(remote)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("refs/heads/{branch}"))
        .output()
        .unwrap();
    out.status
        .success()
        .then(|| String::from_utf8(out.stdout).unwrap().trim().to_owned())
}

struct Checks {
    remote: PathBuf,
    sandbox: bool,
    any: bool,
    runs: AtomicUsize,
    pause: Option<Store>,
}

impl HostCheckRunner for Checks {
    fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
        let command = HostCheckCommand {
            program: "scripts/check.sh".into(),
            args: Vec::new(),
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        };
        self.any.then_some(command).into_iter().collect()
    }
    fn sandbox_available(&self) -> bool {
        self.sandbox
    }
    fn run_check<'a>(
        &'a self,
        _worktree_path: &'a Path,
        _base_sha: &'a str,
        _head_sha: &'a str,
        cmd: &'a HostCheckCommand,
    ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
        // Publication may only follow the checks.
        if self.runs.fetch_add(1, Ordering::SeqCst) == 0 {
            assert_eq!(remote_ref(&self.remote, JOB), None, "pushed before checks");
        }
        if let Some(store) = &self.pause {
            store.set_pause(true, None).unwrap();
        }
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

struct Hosted {
    fix: JobScratchFixture,
    remote: PathBuf,
    scm: Arc<FakeHub>,
    reviewer: Arc<CapturingJobReviewer>,
    deps: PrGateDeps,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HostChecks {
    Pass,
    PauseWhileRunning,
    Disabled,
    NoSandbox,
    NoneApply,
}

fn hosted(checks: HostChecks, approvals: usize) -> Hosted {
    let fix = setup_job_branch_scratch(JOB);
    fix.store
        .set_job_branch_host_checks_enabled(
            fix.repo.to_str().unwrap(),
            checks != HostChecks::Disabled,
        )
        .unwrap();
    let github = fix._dir.path().join("github");
    let remote = github.join("org/repo.git");
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "--bare", "--template="]);
    push(&fix, &remote, &fix.base_sha, "main");
    let scm = Arc::new(FakeHub {
        remote: remote.clone(),
        created: Mutex::default(),
        reviews: Mutex::default(),
        merge_calls: Mutex::default(),
        hang_at: Mutex::default(),
        hung: Notify::new(),
    });
    let reviewer = Arc::new(CapturingJobReviewer {
        verdicts: Mutex::new(vec![ReviewVerdict::Approve; approvals]),
        seen: Mutex::default(),
    });
    let deps = PrGateDeps {
        store: fix.store.clone(),
        scm: scm.clone(),
        reviewer: reviewer.clone(),
        worker_revise: None,
        pusher: Arc::new(GitMirrorPusher::with_local_base(&github)),
        check_runner: Some(Arc::new(Checks {
            remote: remote.clone(),
            sandbox: checks != HostChecks::NoSandbox,
            any: checks != HostChecks::NoneApply,
            runs: AtomicUsize::new(0),
            pause: (checks == HostChecks::PauseWhileRunning).then(|| fix.store.clone()),
        })),
    };
    Hosted {
        fix,
        remote,
        scm,
        reviewer,
        deps,
    }
}

fn push(fix: &JobScratchFixture, remote: &Path, sha: &str, branch: &str) {
    let refspec = format!("{sha}:refs/heads/{branch}");
    git(&fix.repo, &["push", remote.to_str().unwrap(), &refspec]);
}

impl Hosted {
    fn request(&self, policy: ScmPolicy) -> RunPrGateRequest {
        job_branch_request(&self.fix, JOB, &self.fix.c2_sha, policy)
    }
    fn assert_nothing_published(&self, context: &str) {
        assert!(self.scm.created.lock().unwrap().is_empty(), "{context}");
        assert!(self.scm.reviews.lock().unwrap().is_empty(), "{context}");
        assert!(self.scm.merge_calls.lock().unwrap().is_empty(), "{context}");
    }
    fn awaiting_notices(&self) -> usize {
        let notices = self.fix.store.hub_messages("hub").unwrap();
        notices
            .iter()
            .filter(|m| m.text.contains("awaiting human approval"))
            .count()
    }
}

#[tokio::test]
async fn hosted_job_branch_gate_publishes_after_checks_and_waits_for_a_person() {
    for (checks, detail) in [
        (HostChecks::Pass, None),
        (HostChecks::Disabled, Some(DISABLED_HOST_CHECKS_REASON)),
        (HostChecks::NoSandbox, Some(NO_SANDBOX_REASON)),
        (HostChecks::NoneApply, Some(NO_MATCHING_CHECKS_REASON)),
    ] {
        let t = hosted(checks, 1);
        let gate = run_pr_gate(&t.deps, t.request(ScmPolicy::SingleAccount))
            .await
            .unwrap();
        assert_eq!(
            gate.status,
            PrGateStatus::AwaitingHumanApproval,
            "{checks:?}: {gate:?}"
        );
        assert_eq!(gate.status_detail.as_deref(), detail, "{checks:?}");
        assert_eq!(gate.pr_number, Some(PR as u32), "{checks:?}");
        assert_eq!(
            gate.pr_url.as_deref(),
            Some("https://github.com/org/repo/pull/42")
        );
        assert!(!gate.auto_merge_armed);
        assert_eq!(gate.approved_at, None);
        assert_eq!(
            gate.host_checks.len(),
            usize::from(checks == HostChecks::Pass)
        );

        // Exactly the reviewed head, on the job branch; the base did not move.
        assert_eq!(
            remote_ref(&t.remote, JOB).as_ref(),
            Some(&t.fix.c2_sha),
            "{checks:?}"
        );
        assert_eq!(
            remote_ref(&t.remote, "main").as_ref(),
            Some(&t.fix.base_sha)
        );
        {
            let created = t.scm.created.lock().unwrap();
            assert_eq!(created.len(), 1, "{checks:?}");
            assert_eq!(created[0].repo_slug, "org/repo");
            assert_eq!(created[0].head_branch, JOB);
            assert_eq!(created[0].base_branch, "main");
            assert!(created[0]
                .body
                .contains(&format!("{}..{}", t.fix.base_sha, t.fix.c2_sha)));
        }
        {
            let reviews = t.scm.reviews.lock().unwrap();
            assert_eq!(reviews.len(), 1, "{checks:?}");
            assert_eq!(reviews[0].pr_number, PR);
            assert_eq!(reviews[0].reviewed_sha, t.fix.c2_sha);
            assert_eq!(reviews[0].event, ReviewEvent::Comment);
        }
        assert_eq!(gate.reviews.len(), 1);
        assert_eq!(gate.reviews[0].github_review_id, Some(9001));
        assert!(t.scm.merge_calls.lock().unwrap().is_empty(), "{checks:?}");
        assert_eq!(t.awaiting_notices(), 1, "{checks:?}");
    }
}

#[tokio::test]
async fn hosted_job_branch_gate_refuses_to_publish_without_touching_the_remote() {
    for (case, notice) in [
        ("private title", "PR draft withheld"),
        ("moved branch", "the branch moved"),
        ("moved base", "no longer contains the reviewed base"),
    ] {
        let t = hosted(HostChecks::Pass, 1);
        let mut req = t.request(ScmPolicy::SingleAccount);
        let mut branch_before = None;
        match case {
            "private title" => req.pr_title = "Bearer fake-private-fixture".into(),
            "moved branch" => {
                push(&t.fix, &t.remote, &t.fix.base_sha, JOB);
                branch_before = Some(t.fix.base_sha.clone());
            }
            _ => {
                git(&t.remote, &["update-ref", "-d", "refs/heads/main"]);
            }
        }
        if branch_before.is_some() {
            // The check runner's "not pushed yet" probe does not apply here.
            t.fix
                .store
                .set_job_branch_host_checks_enabled(t.fix.repo.to_str().unwrap(), false)
                .unwrap();
        }
        let gate = run_pr_gate(&t.deps, req).await.unwrap();
        assert_eq!(gate.status, PrGateStatus::Escalated, "{case}: {gate:?}");
        assert_eq!(gate.pr_number, None, "{case}");
        let detail = gate.status_detail.unwrap();
        assert!(detail.contains(notice), "{case}: {detail}");
        assert!(!detail.contains("fake-private-fixture"), "{detail}");
        assert_eq!(remote_ref(&t.remote, JOB), branch_before, "{case}");
        t.assert_nothing_published(case);
        assert_eq!(t.awaiting_notices(), 0, "{case}");
    }
}

#[tokio::test]
async fn hosted_job_branch_gate_paused_during_checks_publishes_nothing() {
    let t = hosted(HostChecks::PauseWhileRunning, 1);
    let gate = run_pr_gate(&t.deps, t.request(ScmPolicy::SingleAccount))
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::Paused, "{gate:?}");
    assert_eq!(remote_ref(&t.remote, JOB), None);
    t.assert_nothing_published("paused");
}

#[tokio::test]
async fn hosted_job_branch_gate_resumes_an_interrupted_publication_without_duplicates() {
    for hang_at in [HangAt::PrCreated, HangAt::Review(0), HangAt::Review(1)] {
        let t = hosted(HostChecks::Pass, 2);
        let mut req = t.request(ScmPolicy::SingleAccount);
        // Two seats, so that one review can be linked and the other not.
        req.is_high_risk = true;
        req.reviewers.push(ReviewerSpec {
            vendor: Vendor::Agy,
            model: "gemini-4-hydrogen-medium".into(),
            reasoning_effort: None,
        });
        let (admitted, seats) = admit_pr_gate(&t.fix.store, &req).unwrap();
        let id = admitted.id.clone();
        *t.scm.hang_at.lock().unwrap() = Some(hang_at);
        tokio::select! {
            ended = execute_admitted_pr_gate(&t.deps, admitted, req.clone(), seats) => {
                panic!("{hang_at:?}: publication was not reached: {ended:?}")
            }
            () = t.scm.hung.notified() => {}
        }
        *t.scm.hang_at.lock().unwrap() = None;

        let linked = |gate: &PrGateDto| {
            gate.reviews
                .iter()
                .filter_map(|r| r.github_review_id)
                .collect::<Vec<_>>()
        };
        let stopped = t.fix.store.pr_gate(&id).unwrap();
        assert_eq!(stopped.status, PrGateStatus::AwaitingChecks, "{hang_at:?}");
        assert_eq!(stopped.pr_number.is_some(), hang_at != HangAt::PrCreated);
        let linked_before = usize::from(hang_at == HangAt::Review(1));
        assert_eq!(linked(&stopped).len(), linked_before, "{hang_at:?}");

        // A poll of the open PR must not move a gate that is still publishing.
        let observer = crate::scm_observer::ScmObserver::new(t.fix.store.clone(), t.scm.clone());
        observer.poll_once().await.unwrap();
        assert_eq!(
            t.fix.store.pr_gate(&id).unwrap().status,
            PrGateStatus::AwaitingChecks,
            "{hang_at:?}"
        );

        // As after a restart: no seats are resolved, the title is derived again,
        // and another Run of the Ticket under a changed policy may ask.
        req.reviewers.clear();
        req.run_id = "r00000001".into();
        req.scm_policy = ScmPolicy::LocalOnly;
        let gate = recover_and_resume_job_branch_gate(&t.deps, stopped, req.clone())
            .await
            .unwrap();
        assert_eq!(
            gate.status,
            PrGateStatus::AwaitingHumanApproval,
            "{hang_at:?}: {gate:?}"
        );
        assert_eq!(gate.pr_number, Some(PR as u32));
        assert_eq!(linked(&gate), [9001, 9002], "{hang_at:?}");

        // Stopped again just before the hand-over: everything is published.
        let again = t
            .fix
            .store
            .set_pr_gate_status(&id, PrGateStatus::AwaitingChecks)
            .unwrap();
        req.pr_title = "Bearer fake-private-fixture".into();
        let gate = recover_and_resume_job_branch_gate(&t.deps, again, req)
            .await
            .unwrap();
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
        assert_eq!(linked(&gate), [9001, 9002], "{hang_at:?}");

        assert_eq!(t.scm.created.lock().unwrap().len(), 1, "{hang_at:?}");
        let models: Vec<_> = t
            .scm
            .reviews
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.model.clone())
            .collect();
        assert_eq!(
            models,
            ["claude-sonnet-4-6", "gemini-4-hydrogen-medium"],
            "{hang_at:?}"
        );
        assert_eq!(t.reviewer.seen.lock().unwrap().len(), 2, "reviewed once");
        assert_eq!(remote_ref(&t.remote, JOB).as_ref(), Some(&t.fix.c2_sha));
        assert!(t.scm.merge_calls.lock().unwrap().is_empty(), "{hang_at:?}");
    }
}

#[tokio::test]
async fn hosted_job_branch_gate_does_not_resume_onto_a_moved_pr() {
    let t = hosted(HostChecks::Pass, 1);
    let req = t.request(ScmPolicy::SingleAccount);
    let gate = run_pr_gate(&t.deps, req.clone()).await.unwrap();
    let gate = t
        .fix
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    git(
        &t.remote,
        &["update-ref", &format!("refs/heads/{JOB}"), &t.fix.base_sha],
    );
    let gate = recover_and_resume_job_branch_gate(&t.deps, gate, req)
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated, "{gate:?}");
    // The other commit is left alone, and nothing more is said on the PR.
    assert_eq!(remote_ref(&t.remote, JOB).as_ref(), Some(&t.fix.base_sha));
    assert_eq!(t.scm.reviews.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn local_job_branch_gate_still_publishes_nothing() {
    let t = hosted(HostChecks::Pass, 1);
    let gate = run_pr_gate(&t.deps, t.request(ScmPolicy::LocalOnly))
        .await
        .unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval, "{gate:?}");
    assert_eq!(gate.pr_number, None);
    assert_eq!(gate.reviews[0].github_review_id, None);
    assert_eq!(remote_ref(&t.remote, JOB), None);
    t.assert_nothing_published("local");
}

#[tokio::test]
async fn hosted_job_branch_gate_is_never_merged_by_the_host_on_its_own() {
    let t = hosted(HostChecks::Pass, 1);
    let gate = run_pr_gate(&t.deps, t.request(ScmPolicy::SingleAccount))
        .await
        .unwrap();
    let head = gate.head_sha.as_str();
    let auto = ApprovalActor::HostAuto;
    let store = &t.fix.store;
    for status in [
        PrGateStatus::AwaitingHumanApproval,
        PrGateStatus::AwaitingChecks,
    ] {
        store.set_pr_gate_status(&gate.id, status).unwrap();
        let merge =
            merge_or_arm_approved_gate(store, t.scm.as_ref(), &gate.id, head, auto.clone(), None);
        assert!(matches!(merge.await, Err(Error::Policy)), "{status:?}");
        let asked = approve_pr_gate_by(&t.deps, &gate.id, head, None, auto.clone());
        assert!(matches!(asked.await, Err(Error::Policy)), "{status:?}");
        // The ledger refuses it as well.
        assert!(store
            .approve_pr_gate_by(&gate.id, head, auto.clone())
            .is_err());
        assert_eq!(store.pr_gate(&gate.id).unwrap().status, status);
    }
    assert!(t.scm.merge_calls.lock().unwrap().is_empty());

    // A person may.
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    let merged = approve_pr_gate(&t.deps, &gate.id, head, None)
        .await
        .unwrap();
    assert_eq!(merged.status, PrGateStatus::Merged);
    assert_eq!(*t.scm.merge_calls.lock().unwrap(), ["merge"]);
}

#[tokio::test]
async fn hosted_job_branch_merge_path_still_refuses_a_local_gate() {
    let t = hosted(HostChecks::Pass, 1);
    let gate = run_pr_gate(&t.deps, t.request(ScmPolicy::LocalOnly))
        .await
        .unwrap();
    let err = approve_pr_gate(&t.deps, &gate.id, &gate.head_sha, None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Http { status: 409, ref detail } if detail.contains("local job-branch gate is approved by the host daemon")),
        "{err:?}"
    );
    assert!(t.scm.merge_calls.lock().unwrap().is_empty());
    assert_eq!(
        t.fix.store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
}

#[test]
fn registered_replay_commits_are_owned_and_unregistered_ones_stay_foreign() {
    let fix = setup_job_branch_scratch(JOB);
    let (repo, store) = (&fix.repo, &fix.store);
    let source = fix.c2_sha.clone();
    store
        .write(move |db| {
            db.execute_batch(&format!(
                r#"UPDATE runs SET result_source='agent', accepted_attempt_id=2 WHERE id='r00000002';
                INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at) VALUES(2,'r00000002',1,'b','/w','completed','now');
                INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(2,'w2','r00000002',2,'start','completed','authorized','h','b','tok-2','now');
                INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES('r00000002',2,2,1,'{{"sha":"{source}"}}','now');"#
            ))?;
            Ok(())
        })
        .unwrap();
    std::fs::write(repo.join("moved.txt"), "main moved\n").unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "-m", "main moved"]);
    let main = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["checkout", "--detach"]);
    git(
        repo,
        &["cherry-pick", &format!("{}..{}", fix.base_sha, fix.c2_sha)],
    );
    let replay = git(repo, &["rev-parse", "HEAD"]);
    let verify = |base: &str, head: &str| {
        verified_job_branch_commits(store, "t-job", repo, Some(&fix.mirror), base, head)
    };

    // The commit messages and Run-Id trailers are the same, and prove nothing.
    assert!(verify(&main, &replay)
        .unwrap_err()
        .contains("does not belong to ticket t-job"));

    // A record whose base is not an ancestor of the replay adds no trust.
    let sibling = git(
        repo,
        &["commit-tree", "HEAD^{tree}", "-p", &fix.base_sha, "-m", "s"],
    );
    store
        .register_ticket_replay("t-job", "r00000002", &fix.c2_sha, &sibling, &replay)
        .unwrap();
    assert!(verify(&main, &replay).is_err());
    store.remove_ticket_replay("t-job", &replay).unwrap();

    store
        .register_ticket_replay("t-job", "r00000002", &fix.c2_sha, &main, &replay)
        .unwrap();
    let commits = verify(&main, &replay).unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits.last(), Some(&replay));
    verify_job_branch_ticket_ownership(store, "t-job", repo, None, &main, &replay).unwrap();

    // Neither the commits outside the recorded range nor another Ticket gain.
    assert!(verify(&fix.base_sha, &replay).unwrap_err().contains(&main));
    git(repo, &["commit", "--allow-empty", "-m", "added by hand"]);
    let hand = git(repo, &["rev-parse", "HEAD"]);
    assert!(verify(&main, &hand).unwrap_err().contains(&hand));
    assert!(
        verify_job_branch_ticket_ownership(store, "t-other", repo, None, &main, &replay).is_err()
    );
}
