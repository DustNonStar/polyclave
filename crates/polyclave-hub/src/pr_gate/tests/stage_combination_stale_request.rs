//! P2-1: a combination request is judged by the live branches. One that is out of
//! date by itself does not end a healthy gate; a branch that moved does.
use super::*;
use crate::stage_delivery::{DeliveryTarget, StageTicketCandidate};
use polyclave_proto::delivery_receipt::FailureCategory;

const STAGE: &str = "lead/stage-1";

async fn healthy_gate(fix: &JobScratchFixture) -> PrGateDto {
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
    let req = job_branch_request(fix, STAGE, &fix.c2_sha, ScmPolicy::LocalOnly);
    let gate = run_pr_gate(&deps, req).await.unwrap();
    assert_eq!(gate.status, PrGateStatus::AwaitingHumanApproval);
    gate
}

/// A commit on a new branch from `from`.
fn commit(fix: &JobScratchFixture, branch: &str, from: &str, file: &str) -> String {
    git(&fix.repo, &["checkout", "-q", "-b", branch, from]);
    std::fs::write(fix.repo.join(file), "pub fn added() {}\n").unwrap();
    git(&fix.repo, &["add", "--", file]);
    git(&fix.repo, &["commit", "-q", "-m", branch]);
    let head = git(&fix.repo, &["rev-parse", "HEAD"]);
    git(&fix.repo, &["checkout", "-q", "main"]);
    head
}

fn ticket(fix: &JobScratchFixture) -> StageTicketCandidate {
    StageTicketCandidate {
        ticket_id: "T1".into(),
        base_sha: fix.base_sha.clone(),
        head_sha: commit(fix, "agent/T1", "main", "src/three.rs"),
    }
}

fn target(stage_sha: &str, main_sha: &str) -> DeliveryTarget {
    DeliveryTarget::StageBranch {
        stage_branch: STAGE.into(),
        expected_stage_sha: stage_sha.into(),
        base_main: "main".into(),
        expected_main_sha: main_sha.into(),
    }
}

async fn combine(
    fix: &JobScratchFixture,
    gate: &PrGateDto,
    target: &DeliveryTarget,
    ticket: &StageTicketCandidate,
) -> std::result::Result<String, Box<StructuredFailureReceipt>> {
    let tickets = std::slice::from_ref(ticket);
    match verify_and_materialize_stage_combination(
        &fix.store,
        Some(&gate.id),
        &fix.repo,
        target,
        tickets,
    )
    .await
    {
        Ok(result) => Ok(result.combined_head_sha),
        Err(StageCombinationError::Refused(receipt)) => Err(receipt),
        Err(other) => panic!("{other:?}"),
    }
}

/// The gate is exactly as before, and holds no receipt.
#[track_caller]
fn assert_untouched(fix: &JobScratchFixture, gate: &PrGateDto) {
    assert_eq!(&fix.store.pr_gate(&gate.id).unwrap(), gate);
    assert_eq!(fix.store.pr_gate_failure_receipt(&gate.id).unwrap(), None);
}

#[tokio::test]
async fn stage_combination_stale_request_leaves_a_healthy_gate_alone() {
    let fix = setup_job_branch_scratch(STAGE);
    let gate = healthy_gate(&fix).await;
    let one = ticket(&fix);
    let sibling = commit(&fix, "elsewhere", "main", "src/elsewhere.rs");
    let older = git(&fix.repo, &["rev-parse", &format!("{}^", fix.c2_sha)]);

    // An older stage commit, one of another branch, and a wrong main commit.
    for stale in [
        target(&older, &fix.base_sha),
        target(&sibling, &fix.base_sha),
        target(&fix.c2_sha, &older),
    ] {
        let receipt = combine(&fix, &gate, &stale, &one).await.unwrap_err();
        assert_eq!(receipt.category, FailureCategory::TargetMoved);
        assert!(receipt.summary.contains("outdated"), "{}", receipt.summary);
        assert_untouched(&fix, &gate);
    }

    // The same gate still takes the right request, and is as safe once bound.
    let good = target(&fix.c2_sha, &fix.base_sha);
    let combined = combine(&fix, &gate, &good, &one).await.unwrap();
    let bound = fix.store.pr_gate(&gate.id).unwrap();
    assert_eq!(bound.head_sha, combined);
    combine(&fix, &gate, &target(&older, &fix.base_sha), &one)
        .await
        .unwrap_err();
    assert_untouched(&fix, &bound);
}

#[tokio::test]
async fn stage_combination_escalates_when_a_branch_moved_after_the_gate_opened() {
    // Whichever branch moves, and also when the request is stale on the other.
    for (moved, bound, stale_stage) in [
        (STAGE, false, false),
        ("main", false, false),
        ("main", false, true),
        (STAGE, true, false),
    ] {
        let case = format!("{moved} bound={bound} stale_stage={stale_stage}");
        let fix = setup_job_branch_scratch(STAGE);
        let gate = healthy_gate(&fix).await;
        let one = ticket(&fix);
        let good = target(&fix.c2_sha, &fix.base_sha);
        if bound {
            combine(&fix, &gate, &good, &one).await.unwrap();
        }
        let before = git(&fix.repo, &["rev-parse", moved]);
        let next = commit(&fix, "next", moved, "src/next.rs");
        git(
            &fix.repo,
            &["update-ref", &format!("refs/heads/{moved}"), &next],
        );
        let older = git(&fix.repo, &["rev-parse", &format!("{}^", fix.c2_sha)]);
        let request = if stale_stage {
            target(&older, &fix.base_sha)
        } else {
            good
        };

        let receipt = combine(&fix, &gate, &request, &one).await.unwrap_err();
        assert_eq!(receipt.category, FailureCategory::TargetMoved, "{case}");
        assert_eq!(receipt.expected_sha, Some(before), "{case}");
        assert_eq!(receipt.observed_sha, Some(next), "{case}");
        let stopped = fix.store.pr_gate(&gate.id).unwrap();
        assert_eq!(stopped.status, PrGateStatus::Escalated, "{case}");
        assert_eq!(
            fix.store.pr_gate_failure_receipt(&gate.id).unwrap(),
            Some(*receipt),
            "{case}"
        );
    }
}
