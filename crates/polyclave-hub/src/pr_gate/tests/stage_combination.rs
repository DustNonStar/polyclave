//! The production combination verifier against real Git repositories, the real
//! gate pipeline and the real approval path. Only GitHub, the Reviewer and the
//! host check commands are stand-ins, so every platform runs these tests.
use super::*;
use crate::stage_delivery::{DeliveryTarget, StageTicketCandidate};
use polyclave_proto::delivery_receipt::FailureCategory;

const STAGE: &str = "lead/stage-1";

struct StageRunner {
    passes: bool,
}

impl HostCheckRunner for StageRunner {
    fn sandbox_available(&self) -> bool {
        true
    }
    fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
        vec![HostCheckCommand {
            program: "full-gate".into(),
            args: Vec::new(),
            workdir_rel: None,
            when_touches_prefix: None,
            pass_base_sha: false,
            env: Vec::new(),
        }]
    }
    fn run_check<'a>(
        &'a self,
        worktree_path: &'a Path,
        _base_sha: &'a str,
        head_sha: &'a str,
        cmd: &'a HostCheckCommand,
    ) -> BoxFuture<'a, Result<HostCheckOutcome>> {
        // The gate must check out exactly the commit it records.
        assert_eq!(git(worktree_path, &["rev-parse", "HEAD"]), head_sha);
        let command = cmd.display_command();
        Box::pin(async move {
            Ok(HostCheckOutcome {
                command,
                exit_status: i32::from(!self.passes),
                output: "ran".into(),
                passed: self.passes,
            })
        })
    }
}

struct NoReviewer;

impl ReviewerExecutor for NoReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<()> {
        Err(Error::Profile)
    }
    fn run_review<'a>(
        &'a self,
        _req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome>> {
        unreachable!("an unavailable reviewer must not run")
    }
}

fn stage_deps(fix: &JobScratchFixture, scm: Arc<RacingScm>, checks_pass: bool) -> PrGateDeps {
    fix.store
        .set_job_branch_host_checks_enabled(fix.repo.to_str().unwrap(), true)
        .unwrap();
    PrGateDeps {
        store: fix.store.clone(),
        scm,
        reviewer: Arc::new(CapturingJobReviewer {
            verdicts: Mutex::new(vec![ReviewVerdict::Approve; 2]),
            seen: Mutex::new(Vec::new()),
        }),
        worker_revise: None,
        pusher: Arc::new(MockPusher {
            pushed: Mutex::new(Vec::new()),
        }),
        check_runner: Some(Arc::new(StageRunner {
            passes: checks_pass,
        })),
    }
}

/// One commit on a new branch from `main`, also present in the mirror.
fn ticket(fix: &JobScratchFixture, id: &str, file: &str, content: &str) -> StageTicketCandidate {
    let branch = format!("agent/{id}");
    git(&fix.repo, &["checkout", "-q", "-b", &branch, "main"]);
    std::fs::write(fix.repo.join(file), content).unwrap();
    git(&fix.repo, &["add", "--", file]);
    git(&fix.repo, &["commit", "-q", "-m", &format!("ticket {id}")]);
    let head_sha = git(&fix.repo, &["rev-parse", "HEAD"]);
    git(&fix.repo, &["checkout", "-q", "main"]);
    to_mirror(fix, &branch);
    StageTicketCandidate {
        ticket_id: id.into(),
        base_sha: fix.base_sha.clone(),
        head_sha,
    }
}

fn to_mirror(fix: &JobScratchFixture, branch: &str) {
    let refspec = format!("+{branch}:{branch}");
    git(
        &fix.repo,
        &["push", "-q", fix.mirror.to_str().unwrap(), &refspec],
    );
}

fn stage_target(fix: &JobScratchFixture) -> DeliveryTarget {
    DeliveryTarget::StageBranch {
        stage_branch: STAGE.into(),
        expected_stage_sha: fix.c2_sha.clone(),
        base_main: "main".into(),
        expected_main_sha: fix.base_sha.clone(),
    }
}

/// Integrates like the verifier and moves the stage branch to the result.
fn integrate(fix: &JobScratchFixture, candidates: &[StageTicketCandidate]) -> String {
    git(&fix.repo, &["checkout", "-q", STAGE]);
    for candidate in candidates {
        let time = git(
            &fix.repo,
            &["show", "-s", "--format=%ct", &candidate.head_sha],
        );
        let out = StdCommand::new("git")
            .current_dir(&fix.repo)
            .env("GIT_COMMITTER_NAME", "Polyclave Hub")
            .env("GIT_COMMITTER_EMAIL", "hub@example.invalid")
            .env("GIT_COMMITTER_DATE", format!("@{time} +0000"))
            .args(["cherry-pick", &candidate.head_sha])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let head = git(&fix.repo, &["rev-parse", "HEAD"]);
    git(&fix.repo, &["checkout", "-q", "main"]);
    to_mirror(fix, STAGE);
    head
}

/// Every ref, the checked-out branch and the worktree state.
fn repo_state(repo: &Path) -> [String; 3] {
    [
        git(repo, &["for-each-ref"]),
        git(repo, &["symbolic-ref", "HEAD"]),
        git(repo, &["status", "--porcelain", "--untracked-files=all"]),
    ]
}

fn refused(
    result: std::result::Result<impl std::fmt::Debug, StageCombinationError>,
) -> StructuredFailureReceipt {
    match result {
        Err(StageCombinationError::Refused(receipt)) => *receipt,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The write that approves a local job branch, after its merge.
fn local_approval(
    fix: &JobScratchFixture,
    gate_id: &str,
    head: &str,
) -> polyclave_store::Result<PrGateDto> {
    fix.store
        .record_local_job_branch_merged(gate_id, head, head, "merged")
}

#[tokio::test]
async fn stage_combination_is_approved_only_with_a_full_gate_on_the_combined_sha() {
    let fix = setup_job_branch_scratch(STAGE);
    let scm = RacingScm::new(EnableAnswer::Armed);
    let deps = stage_deps(&fix, scm.clone(), true);
    let one = ticket(&fix, "T1", "src/three.rs", "pub fn three() {}\n");
    let two = ticket(&fix, "T2", "src/four.rs", "pub fn four() {}\n");
    let tickets = [one.clone(), two];

    // A complete real gate, but only of the first ticket.
    scm.set_head(&one.head_sha);
    *scm.state.base_sha.lock().unwrap() = fix.base_sha.clone();
    *scm.state.merge_status.lock().unwrap() = Some("CLEAN".into());
    let mut req = job_branch_request(&fix, STAGE, &one.head_sha, ScmPolicy::SingleAccount);
    let gate = run_pr_gate(&deps, req.clone()).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    assert!(gate
        .host_checks
        .iter()
        .any(|c| c.passed && c.checked_sha == one.head_sha));

    let before = repo_state(&fix.repo);
    let result = verify_and_record_stage_combination(
        &fix.store,
        Some(&gate.id),
        &fix.repo,
        &stage_target(&fix),
        &tickets,
    )
    .await
    .unwrap();
    assert_eq!(repo_state(&fix.repo), before);
    assert!(result.requires_full_gate_on_combined_sha);
    assert_eq!(result.integrated_tickets, ["T1", "T2"]);
    let combined = result.combined_head_sha;
    assert_ne!(combined, one.head_sha);
    assert_eq!(
        fix.store.pr_gate_combined_head(&gate.id).unwrap().as_ref(),
        Some(&combined)
    );

    // 1. The ticket's own evidence does not deliver the combination.
    let refusal = approve_pr_gate(&deps, &gate.id, &one.head_sha, None).await;
    assert!(
        matches!(refusal, Err(Error::Http { status: 409, .. })),
        "{refusal:?}"
    );
    let receipt = fix
        .store
        .pr_gate_failure_receipt(&gate.id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.category, FailureCategory::PolicyRefused);
    assert_eq!(receipt.expected_sha.as_ref(), Some(&combined));
    assert_eq!(receipt.observed_sha.as_ref(), Some(&one.head_sha));
    // The ledger refuses on its own, also before a local merge moves a branch.
    assert!(matches!(
        fix.store.approve_pr_gate(&gate.id, &one.head_sha),
        Err(polyclave_store::Error::ConflictError)
    ));
    assert!(matches!(
        fix.store.authorize_gate_effect(
            begin_gate_approval(&fix.store).unwrap(),
            &gate.id,
            &one.head_sha,
            PrGateStatus::AwaitingHumanApproval,
        ),
        Err(polyclave_store::Error::ConflictError)
    ));

    // 2. The combined commit alone, without a gate run, is not evidence.
    assert_eq!(integrate(&fix, &tickets), combined);
    scm.set_head(&combined);
    fix.store.set_pr_head(&gate.id, &combined).unwrap();
    assert!(approve_pr_gate(&deps, &gate.id, &combined, None)
        .await
        .is_err());
    let receipt = fix
        .store
        .pr_gate_failure_receipt(&gate.id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.category, FailureCategory::ReviewBlocked);
    assert!(scm.ops().is_empty(), "{:?}", scm.ops());

    // 3. The real gate reviews and checks the combined commit.
    let resumed = fix
        .store
        .set_pr_gate_status(&gate.id, PrGateStatus::Reviewing)
        .unwrap();
    req.head_sha = combined.clone();
    let checked = recover_and_resume_job_branch_gate(&deps, resumed, req)
        .await
        .unwrap();
    assert_eq!(checked.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(checked.head_sha, combined);
    let merged = approve_pr_gate(&deps, &gate.id, &combined, None)
        .await
        .unwrap();
    assert_eq!(merged.status, PrGateStatus::Merged);
    assert_eq!(scm.ops(), ["merge"]);
    assert_eq!(fix.store.pr_gate_failure_receipt(&gate.id).unwrap(), None);
}

#[tokio::test]
async fn stage_combination_needs_a_passed_check_on_the_combined_sha() {
    let fix = setup_job_branch_scratch(STAGE);
    let deps = stage_deps(&fix, RacingScm::new(EnableAnswer::Armed), true);
    let one = ticket(&fix, "T1", "src/three.rs", "pub fn three() {}\n");
    let two = ticket(&fix, "T2", "src/four.rs", "pub fn four() {}\n");
    let tickets = [one.clone(), two];
    let req = job_branch_request(&fix, STAGE, &one.head_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    let combined = verify_and_record_stage_combination(
        &fix.store,
        Some(&gate.id),
        &fix.repo,
        &stage_target(&fix),
        &tickets,
    )
    .await
    .unwrap()
    .combined_head_sha;
    fix.store.set_pr_head(&gate.id, &combined).unwrap();
    fix.store
        .record_pr_review(
            &gate.id,
            NewPrReview {
                coverage: None,
                reviewer_vendor: Vendor::Claude,
                reviewer_model: "claude-sonnet-4-6".into(),
                reviewed_sha: combined.clone(),
                verdict: ReviewVerdict::Approve,
                comments: COMPLETE_REVIEW_REPORT.into(),
                github_review_id: None,
            },
        )
        .unwrap();
    let approve = || local_approval(&fix, &gate.id, &combined);
    let check = |command: &str, passed, skipped| {
        fix.store
            .record_pr_gate_check(
                &gate.id,
                NewPrGateCheck {
                    checked_sha: combined.clone(),
                    command: command.into(),
                    exit_status: 0,
                    output: String::new(),
                    passed,
                    skipped,
                },
            )
            .unwrap();
    };
    // Only the ticket SHA was checked, then the check was skipped, then one of
    // two checks failed. None of these is a full gate.
    assert!(approve().is_err());
    check("full-gate", true, true);
    assert!(approve().is_err());
    check("full-gate", true, false);
    check("other", false, false);
    assert!(approve().is_err());
    assert_eq!(
        fix.store
            .pr_gate_failure_receipt(&gate.id)
            .unwrap()
            .unwrap()
            .category,
        FailureCategory::HostCheckFailed
    );
    check("other", true, false);
    assert_eq!(approve().unwrap().status, PrGateStatus::Merged);
}

#[tokio::test]
async fn stage_combination_conflict_and_moved_target_persist_receipts_and_keep_refs() {
    for moved in [false, true] {
        let fix = setup_job_branch_scratch(STAGE);
        let deps = stage_deps(&fix, RacingScm::new(EnableAnswer::Armed), true);
        let one = ticket(&fix, "T1", "src/shared.rs", "pub fn first() {}\n");
        let file = if moved {
            "src/other.rs"
        } else {
            "src/shared.rs"
        };
        let two = ticket(&fix, "T2", file, "pub fn second() {}\n");
        let req = job_branch_request(&fix, STAGE, &one.head_sha, ScmPolicy::LocalOnly);
        let gate = run_pr_gate(&deps, req).await.unwrap();
        assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
        let target = stage_target(&fix);
        if moved {
            git(&fix.repo, &["branch", "-f", STAGE, &one.head_sha]);
        }

        let before = repo_state(&fix.repo);
        let receipt = refused(
            verify_and_record_stage_combination(
                &fix.store,
                Some(&gate.id),
                &fix.repo,
                &target,
                &[one.clone(), two],
            )
            .await,
        );
        assert_eq!(repo_state(&fix.repo), before, "moved={moved}");
        if moved {
            assert_eq!(receipt.category, FailureCategory::TargetMoved);
            assert_eq!(receipt.expected_sha.as_ref(), Some(&fix.c2_sha));
            assert_eq!(receipt.observed_sha.as_ref(), Some(&one.head_sha));
        } else {
            assert_eq!(receipt.category, FailureCategory::MergeConflict);
            assert_eq!(receipt.affected_paths, ["src/shared.rs"]);
        }
        assert_eq!(
            fix.store.pr_gate_failure_receipt(&gate.id).unwrap(),
            Some(receipt.clone())
        );
        let stopped = fix.store.pr_gate(&gate.id).unwrap();
        assert_eq!(stopped.status, PrGateStatus::Escalated);
        assert_eq!(stopped.status_detail, Some(receipt.summary));
        assert!(local_approval(&fix, &gate.id, &one.head_sha).is_err());
    }
}

#[tokio::test]
async fn stage_combination_for_main_binds_only_when_needed_and_rejects_foreign_gates() {
    let fix = setup_job_branch_scratch(STAGE);
    let deps = stage_deps(&fix, RacingScm::new(EnableAnswer::Armed), true);
    let one = ticket(&fix, "T1", "src/three.rs", "pub fn three() {}\n");
    let two = ticket(&fix, "T2", "src/four.rs", "pub fn four() {}\n");
    let req = job_branch_request(&fix, STAGE, &one.head_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    let main = |branch: &str| DeliveryTarget::PerTicketMain {
        main_branch: branch.into(),
        expected_main_sha: fix.base_sha.clone(),
    };
    let verify = |repo: PathBuf, target: DeliveryTarget, tickets: Vec<StageTicketCandidate>| {
        let (store, id) = (fix.store.clone(), gate.id.clone());
        async move {
            verify_and_record_stage_combination(&store, Some(&id), &repo, &target, &tickets).await
        }
    };

    // Another branch or repository must not touch this gate.
    for (repo, target) in [
        (fix.repo.clone(), main("release")),
        (fix.mirror.clone(), main("main")),
    ] {
        let result = verify(repo, target, vec![one.clone()]).await;
        assert!(
            matches!(result, Err(StageCombinationError::Gate(Error::Refused(_)))),
            "{result:?}"
        );
        assert_eq!(fix.store.pr_gate(&gate.id).unwrap(), gate);
    }

    // One fast-forward is the commit the gate already covers.
    let single = verify(fix.repo.clone(), main("main"), vec![one.clone()])
        .await
        .unwrap();
    assert!(!single.requires_full_gate_on_combined_sha);
    assert_eq!(single.combined_head_sha, one.head_sha);
    assert_eq!(fix.store.pr_gate_combined_head(&gate.id).unwrap(), None);

    // Two tickets need a full gate. A later single one cannot lift that.
    let both = verify(
        fix.repo.clone(),
        main("main"),
        vec![one.clone(), two.clone()],
    )
    .await
    .unwrap();
    assert!(both.requires_full_gate_on_combined_sha);
    verify(fix.repo.clone(), main("main"), vec![two.clone()])
        .await
        .unwrap();
    assert_eq!(
        fix.store.pr_gate_combined_head(&gate.id).unwrap(),
        Some(two.head_sha)
    );
    assert!(local_approval(&fix, &gate.id, &one.head_sha).is_err());

    // A request that names a missing commit is refused by policy.
    let missing = StageTicketCandidate {
        head_sha: "f".repeat(40),
        ..one
    };
    let receipt = refused(verify(fix.repo.clone(), main("main"), vec![missing]).await);
    assert_eq!(receipt.category, FailureCategory::PolicyRefused);
    assert_eq!(
        fix.store.pr_gate_failure_receipt(&gate.id).unwrap(),
        Some(receipt)
    );
    // A closed gate accepts no further combination.
    assert!(matches!(
        verify(fix.repo.clone(), main("main"), vec![two_again(&fix)]).await,
        Err(StageCombinationError::Gate(Error::Http { status: 409, .. }))
    ));
}

fn two_again(fix: &JobScratchFixture) -> StageTicketCandidate {
    StageTicketCandidate {
        ticket_id: "T2".into(),
        base_sha: fix.base_sha.clone(),
        head_sha: git(&fix.repo, &["rev-parse", "agent/T2"]),
    }
}

#[tokio::test]
async fn stage_combination_receipts_cover_pipeline_refusals() {
    // Scope: the candidate changes src/, but the request allows only docs/.
    let fix = setup_job_branch_scratch(STAGE);
    let deps = stage_deps(&fix, RacingScm::new(EnableAnswer::Armed), true);
    let mut req = job_branch_request(&fix, STAGE, &fix.c2_sha, ScmPolicy::LocalOnly);
    req.touched_paths = vec!["docs/**".into()];
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    let receipt = fix
        .store
        .pr_gate_failure_receipt(&gate.id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.category, FailureCategory::ScopeViolation);
    assert_eq!(receipt.affected_paths, ["src/one.rs", "src/two.rs"]);
    assert_eq!(receipt.evidence_refs, [format!("pr_gate:{}", gate.id)]);

    // A failed host check keeps the gate waiting, with its reason.
    let fix = setup_job_branch_scratch(STAGE);
    let deps = stage_deps(&fix, RacingScm::new(EnableAnswer::Armed), false);
    let req = job_branch_request(&fix, STAGE, &fix.c2_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingChecks);
    let receipt = fix
        .store
        .pr_gate_failure_receipt(&gate.id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.category, FailureCategory::HostCheckFailed);
    assert_eq!(receipt.observed_sha.as_ref(), Some(&fix.c2_sha));

    // No reviewer can read the candidate.
    let fix = setup_job_branch_scratch(STAGE);
    let mut deps = stage_deps(&fix, RacingScm::new(EnableAnswer::Armed), true);
    deps.reviewer = Arc::new(NoReviewer);
    let req = job_branch_request(&fix, STAGE, &fix.c2_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::Escalated);
    let receipt = fix
        .store
        .pr_gate_failure_receipt(&gate.id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.category, FailureCategory::ReviewBlocked);

    // The PR base moves while the gate waits for a person.
    let fix = setup_job_branch_scratch(STAGE);
    let scm = RacingScm::new(EnableAnswer::Armed);
    scm.set_head(&fix.c2_sha);
    let deps = stage_deps(&fix, scm.clone(), true);
    let req = job_branch_request(&fix, STAGE, &fix.c2_sha, ScmPolicy::SingleAccount);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    *scm.state.base_sha.lock().unwrap() = "e".repeat(40);
    assert!(approve_pr_gate(&deps, &gate.id, &fix.c2_sha, None)
        .await
        .is_err());
    let receipt = fix
        .store
        .pr_gate_failure_receipt(&gate.id)
        .unwrap()
        .unwrap();
    assert_eq!(receipt.category, FailureCategory::TargetMoved);
    assert_eq!(receipt.expected_sha.as_ref(), Some(&fix.base_sha));
    assert_eq!(receipt.observed_sha, Some("e".repeat(40)));
}
