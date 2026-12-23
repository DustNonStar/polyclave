//! Counterexamples for the D28 §8 independent stage review.

use polyclave_hub::{
    stage_delivery::{verify_stage_combination, DeliveryTarget, StageTicketCandidate},
    stage_review::*,
};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const HUB: &str = "gemini-4-neon-medium";
const ASTRA: &str = "gpt-6.3-astra";
const REAL_DELIVERY: &str = "real-delivery";
const GATE: &str = "gate-1";

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

fn hub() -> StageHub {
    StageHub {
        model: HUB.into(),
        session_id: "hub-session".into(),
    }
}

fn candidate(model: &str, availability: ModelAvailability) -> ReviewerCandidate {
    ReviewerCandidate {
        model: model.into(),
        flagship: true,
        availability,
    }
}

fn reviewer(session_id: &str) -> StageReviewer {
    let roster = [
        candidate(HUB, ModelAvailability::Available),
        candidate(ASTRA, ModelAvailability::Available),
    ];
    select_stage_reviewer(&hub(), ASTRA, &roster, &[])
        .unwrap()
        .open_session(session_id, ASTRA)
        .unwrap()
}

/// One mandatory item per dimension. Real delivery needs real evidence.
fn checklist() -> Vec<ChecklistItem> {
    use ChecklistDimension::*;
    [
        ("design", DesignConformance, None),
        ("complete", FunctionalCompleteness, None),
        (
            "integration",
            CrossTaskIntegration,
            Some(RequiredEvidence::HostCheck),
        ),
        (
            REAL_DELIVERY,
            RealPathVerification,
            Some(RequiredEvidence::RealPath),
        ),
        ("recovery", ExceptionAndRecovery, None),
        ("health", CodeHealth, None),
        ("consistent", DeliveryConsistency, None),
    ]
    .into_iter()
    .map(|(id, dimension, required_evidence)| ChecklistItem {
        id: id.into(),
        dimension,
        requirement: format!("requirement {id}"),
        mandatory: true,
        required_evidence,
    })
    .collect()
}

fn evidence(id: &str, item: &str, class: EvidenceClass, sha: &str) -> HostEvidence {
    HostEvidence {
        id: id.into(),
        kind: EvidenceKind::TestRun,
        item_ids: vec![item.into()],
        class,
        status: EvidenceStatus::Passed,
        sha: sha.into(),
        platform: "macos".into(),
        source_ref: format!("log:{id}"),
        tests_executed: Some(5),
        reuse_reason: None,
    }
}

fn gate(id: &str, sha: &str) -> HostEvidence {
    HostEvidence {
        kind: EvidenceKind::FullGate,
        item_ids: Vec::new(),
        ..evidence(id, "", EvidenceClass::Real, sha)
    }
}

fn tickets(combined: &str) -> Vec<TicketMapping> {
    (1..=5)
        .map(|n| TicketMapping {
            ticket_id: format!("T{n}"),
            head_sha: sha('1'),
            combined_sha: combined.into(),
        })
        .collect()
}

/// A stage whose host evidence is complete at `sha('b')`.
fn material() -> StageMaterial {
    let end = sha('b');
    StageMaterial {
        stage_id: "stage-1".into(),
        goals: vec![ApprovedGoal {
            id: "G1".into(),
            text: "Five consecutive real tickets are delivered".into(),
            approval_refs: vec!["plan:v1".into()],
        }],
        checklist: checklist(),
        start_sha: sha('a'),
        end_sha: end.clone(),
        tickets: tickets(&end),
        evidence: vec![
            gate(GATE, &end),
            evidence("e-int", "integration", EvidenceClass::Fixture, &end),
            evidence("e-real", REAL_DELIVERY, EvidenceClass::Real, &end),
        ],
    }
}

fn sealed() -> SealedMaterial {
    SealedMaterial {
        hub_summary: "HUB-SUMMARY everything works".into(),
        prior_opinions: vec![PriorOpinion {
            author: "task reviewer".into(),
            text: "PRIOR-OPINION approve".into(),
        }],
    }
}

fn source() -> Vec<EvidenceCitation> {
    vec![EvidenceCitation::Source {
        path: "src/lib.rs".into(),
        line: 7,
    }]
}

fn cite(id: &str) -> Vec<EvidenceCitation> {
    vec![EvidenceCitation::HostEvidence {
        evidence_id: id.into(),
    }]
}

fn vote(opinion: Opinion) -> ItemVerdict {
    ItemVerdict {
        opinion,
        rationale: "checked against the source".into(),
        citations: source(),
    }
}

fn start(material: StageMaterial) -> StageReviewSession {
    let plan = plan_stage_review(material, None).unwrap();
    StageReviewSession::start(plan, reviewer("r1"), sealed(), Default::default()).unwrap()
}

/// Vote `Pass` on everything scheduled and open the reconciliation.
fn pass_all(session: &mut StageReviewSession) -> ReconciliationPacket {
    let current = session.rounds().last().unwrap().reviewer.clone();
    for item in session.blind_packet().unwrap().items {
        session
            .record_initial_verdict(current.session_id(), &item.item.id, vote(Opinion::Pass))
            .unwrap();
    }
    session.save_blind_initial().unwrap();
    session.open_reconciliation().unwrap()
}

fn finding(id: &str, item: &str, class: FindingClass) -> NewFinding {
    NewFinding {
        id: id.into(),
        item_id: item.into(),
        class,
        summary: format!("problem {id}"),
        citations: source(),
        lesson: None,
    }
}

fn update(end: &str, impact: ReworkImpact, evidence: Vec<HostEvidence>) -> StageUpdate {
    StageUpdate {
        end_sha: end.into(),
        tickets: tickets(end),
        impact,
        evidence,
        sealed: sealed(),
    }
}

fn dimensions(d: &[ChecklistDimension]) -> ReworkImpact {
    ReworkImpact::Dimensions(d.iter().copied().collect())
}

fn ids(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn missing(item: &str) -> GateBlocker {
    GateBlocker::EvidenceMissing {
        item_id: item.into(),
    }
}

// 1. Reviewer selection

#[test]
fn heterogeneous_flagship_may_have_worked_in_the_stage() {
    let participation = [
        (StageRole::Worker, ASTRA, "w1"),
        (StageRole::TaskReviewer, ASTRA, "w2"),
        (StageRole::Worker, HUB, "w3"),
    ]
    .map(|(role, model, session)| StageParticipation {
        role,
        model: model.into(),
        session_id: session.into(),
    });
    let roster = [candidate(ASTRA, ModelAvailability::Available)];
    let seat = select_stage_reviewer(&hub(), ASTRA, &roster, &participation).unwrap();
    assert_eq!(seat.model(), ASTRA);
    assert!(!seat.same_model_limitation_warning());
    assert_eq!(seat.prior_participation(), &participation[..2]);

    // The review itself still needs a new session of exactly that model.
    // "w3" ran another model, but it is still a used session of this stage.
    for used in ["w1", "w3", "hub-session"] {
        assert_eq!(
            seat.open_session(used, ASTRA),
            Err(StageReviewError::SessionNotFresh(used.into()))
        );
    }
    assert!(matches!(
        seat.open_session("r1", HUB),
        Err(StageReviewError::ReviewerModelMismatch { .. })
    ));
    assert_eq!(seat.open_session("r1", ASTRA).unwrap().session_id(), "r1");
}

#[test]
fn unavailable_reviewer_is_escalated_and_never_replaced() {
    let other = candidate("claude-opus-5-6", ModelAvailability::Available);
    for (roster, availability) in [
        (
            vec![
                candidate(ASTRA, ModelAvailability::Exhausted),
                other.clone(),
            ],
            ModelAvailability::Exhausted,
        ),
        (vec![other], ModelAvailability::Unavailable),
    ] {
        assert_eq!(
            select_stage_reviewer(&hub(), ASTRA, &roster, &[]),
            Err(StageReviewError::RequestedModelUnavailable {
                model: ASTRA.into(),
                availability,
            })
        );
    }
    let mut small = candidate(ASTRA, ModelAvailability::Available);
    small.flagship = false;
    assert_eq!(
        select_stage_reviewer(&hub(), ASTRA, &[small], &[]),
        Err(StageReviewError::NotFlagship(ASTRA.into()))
    );
    assert_eq!(
        select_stage_reviewer(&hub(), " ", &[], &[]),
        Err(StageReviewError::UnknownModelIdentity("reviewer"))
    );
}

#[test]
fn same_model_is_allowed_only_alone_and_with_a_warning() {
    // Another effort of the Hub's model is still the Hub's model.
    for model in [HUB, "google/gemini-4-neon-high"] {
        let alone = [
            candidate(model, ModelAvailability::Available),
            candidate(ASTRA, ModelAvailability::Exhausted),
        ];
        let seat = select_stage_reviewer(&hub(), model, &alone, &[]).unwrap();
        assert!(seat.same_model_limitation_warning());

        let both = [
            candidate(model, ModelAvailability::Available),
            candidate(ASTRA, ModelAvailability::Available),
        ];
        assert_eq!(
            select_stage_reviewer(&hub(), model, &both, &[]),
            Err(StageReviewError::SameModelAsHub {
                model: model.into(),
                alternatives: vec![ASTRA.into()],
            })
        );
    }
}

#[test]
fn non_flagship_alternative_does_not_block_the_same_model_fallback() {
    let mut light = candidate("claude-haiku-5-5", ModelAvailability::Available);
    light.flagship = false;
    let mut roster = vec![
        candidate(HUB, ModelAvailability::Available),
        light.clone(),
        candidate(ASTRA, ModelAvailability::Exhausted),
    ];
    let seat = select_stage_reviewer(&hub(), HUB, &roster, &[]).unwrap();
    assert_eq!(seat.model(), HUB);
    assert!(seat.same_model_limitation_warning());
    // The light model itself is still no stage reviewer.
    assert_eq!(
        select_stage_reviewer(&hub(), &light.model, &roster, &[]),
        Err(StageReviewError::NotFlagship(light.model.clone()))
    );

    // Once another flagship is available, only that one is offered.
    roster[2].availability = ModelAvailability::Available;
    assert_eq!(
        select_stage_reviewer(&hub(), HUB, &roster, &[]),
        Err(StageReviewError::SameModelAsHub {
            model: HUB.into(),
            alternatives: vec![ASTRA.into()],
        })
    );
}

#[test]
fn same_model_warning_reaches_the_receipt() {
    let roster = [candidate(HUB, ModelAvailability::Available)];
    let seat = select_stage_reviewer(&hub(), HUB, &roster, &[]).unwrap();
    let plan = plan_stage_review(material(), None).unwrap();
    let reviewer = seat.open_session("r1", HUB).unwrap();
    let mut session =
        StageReviewSession::start(plan, reviewer, sealed(), Default::default()).unwrap();
    pass_all(&mut session);
    let receipt = session.finalize().unwrap();
    assert!(receipt.rounds()[0]
        .reviewer
        .seat()
        .same_model_limitation_warning());
}

#[test]
fn stage_reviewer_is_read_only() {
    let reviewer = reviewer("r1");
    let seat = reviewer.seat();
    use StageReviewAction::*;
    for action in [ReadMaterial, ReadSource, RecordOpinion] {
        assert_eq!(seat.authorize(action), Ok(()));
    }
    for action in [ModifyCode, ApproveOwnChange, DispatchRun, Merge] {
        assert_eq!(
            seat.authorize(action),
            Err(StageReviewError::ActionRefused(action))
        );
    }
}

// 2. Milestone deduplication

fn milestone(items: &[&str]) -> MilestoneReview {
    MilestoneReview {
        stage_id: "stage-1".into(),
        start_sha: sha('a'),
        end_sha: sha('b'),
        reviews: checklist()
            .into_iter()
            .filter(|i| items.contains(&i.id.as_str()))
            .map(|item| MilestoneItemReview {
                item,
                manager: "manager-1".into(),
                model: "claude-opus-5-6".into(),
                blind_initial: Some(ItemVerdict {
                    rationale: "MANAGER-RATIONALE".into(),
                    ..vote(Opinion::Pass)
                }),
                revisions: Vec::new(),
            })
            .collect(),
        findings: Vec::new(),
    }
}

#[test]
fn milestone_overlap_schedules_only_the_gaps() {
    let mut review = milestone(&["design", "complete", "integration", "recovery", "health"]);
    // No blind initial verdict, or another requirement text: not covered.
    review.reviews[3].blind_initial = None;
    review.reviews[4].item.requirement = "something else".into();
    let plan = plan_stage_review(material(), Some(&review)).unwrap();
    assert_eq!(
        *plan.scheduled_items(),
        ids(&[REAL_DELIVERY, "recovery", "health", "consistent"])
    );
    assert_eq!(plan.covered_reviews().len(), 3);
    assert_eq!(
        Some(&plan.covered_reviews()[0].initial),
        review.reviews[0].blind_initial.as_ref()
    );

    let mut session =
        StageReviewSession::start(plan, reviewer("r1"), sealed(), Default::default()).unwrap();
    let packet = serde_json::to_string(&session.blind_packet().unwrap()).unwrap();
    assert!(!packet.contains("MANAGER-RATIONALE") && !packet.contains("manager-1"));
    assert_eq!(
        session.record_initial_verdict("r1", "design", vote(Opinion::Fail)),
        Err(StageReviewError::ItemNotScheduled("design".into()))
    );
    let opened = pass_all(&mut session);
    assert_eq!(opened.other_reviews.len(), 3);
    assert_eq!(session.verdict(), StageVerdict::Passed);
}

#[test]
fn full_milestone_coverage_dispatches_nobody_but_is_still_gated() {
    let all: Vec<String> = checklist().into_iter().map(|i| i.id).collect();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let covering = milestone(&all);
    let plan = plan_stage_review(material(), Some(&covering)).unwrap();
    assert!(!plan.needs_stage_reviewer());
    assert_eq!(
        StageReviewSession::start(
            plan.clone(),
            reviewer("r1"),
            sealed(),
            StageReviewBudget::default()
        ),
        Err(StageReviewError::NothingToReview)
    );
    let mut session = StageReviewSession::from_milestone(plan, Default::default()).unwrap();
    let receipt = session.finalize().unwrap();
    assert_eq!(receipt.verdict(), StageVerdict::Passed);
    assert_eq!(receipt.budget().full_used, 0);

    let mut ungated = material();
    ungated.evidence.remove(0);
    let plan = plan_stage_review(ungated, Some(&covering)).unwrap();
    let session = StageReviewSession::from_milestone(plan, Default::default()).unwrap();
    assert_eq!(session.verdict(), StageVerdict::EvidenceIncomplete);

    // A milestone finding is carried over, and a P0 pauses the stage.
    let mut alarming = covering.clone();
    alarming.findings = vec![finding("M1", "design", FindingClass::P0)];
    let plan = plan_stage_review(material(), Some(&alarming)).unwrap();
    let session = StageReviewSession::from_milestone(plan, Default::default()).unwrap();
    assert_eq!(session.verdict(), StageVerdict::PausedForUser);

    // Another end SHA is another scope, and the plan says so.
    let mut other = covering;
    other.end_sha = sha('c');
    let plan = plan_stage_review(material(), Some(&other)).unwrap();
    assert!(plan.milestone_scope_mismatch());
    assert_eq!(plan.scheduled_items().len(), 7);
}

// 3. Blind first, then reconciliation

#[test]
fn summary_and_opinions_stay_sealed_until_the_blind_verdict_is_saved() {
    let mut session = start(material());
    let packet = session.blind_packet().unwrap();
    let text = serde_json::to_string(&packet).unwrap();
    assert!(!text.contains("HUB-SUMMARY") && !text.contains("PRIOR-OPINION"));
    let class = |id: &str| {
        let item = packet.items.iter().find(|i| i.item.id == id).unwrap();
        item.evidence_class
    };
    assert_eq!(class("integration"), EvidenceClass::Fixture);
    assert_eq!(class(REAL_DELIVERY), EvidenceClass::Real);
    assert_eq!(class("design"), EvidenceClass::Unverified);

    // Six of seven dimensions are not enough.
    for item in &packet.items[..6] {
        session
            .record_initial_verdict("r1", &item.item.id, vote(Opinion::Pass))
            .unwrap();
    }
    let refused = StageReviewError::BlindInitialIncomplete {
        missing: vec!["consistent".into()],
    };
    assert_eq!(session.open_reconciliation(), Err(refused.clone()));
    assert_eq!(session.save_blind_initial(), Err(refused));
    assert!(session.finalize().is_err());

    // A verdict without a citation, or citing evidence of another item, is not
    // a verdict. A recorded one cannot be replaced.
    for citations in [Vec::new(), cite("e-real"), cite("invented")] {
        let verdict = ItemVerdict {
            citations,
            ..vote(Opinion::Pass)
        };
        assert!(matches!(
            session.record_initial_verdict("r1", "consistent", verdict),
            Err(StageReviewError::InvalidInput(_))
        ));
    }
    assert_eq!(
        session.record_initial_verdict("r1", "design", vote(Opinion::Fail)),
        Err(StageReviewError::InitialVerdictExists("design".into()))
    );

    session
        .record_initial_verdict("r1", "consistent", vote(Opinion::Pass))
        .unwrap();
    // Recorded but not saved: still sealed.
    assert!(session.open_reconciliation().is_err());
    session.save_blind_initial().unwrap();
    assert_eq!(
        session.finalize(),
        Err(StageReviewError::ReconciliationNotOpened)
    );
    let opened = session.open_reconciliation().unwrap();
    assert_eq!(opened.hub_summary, sealed().hub_summary);
    assert_eq!(opened.prior_opinions, sealed().prior_opinions);
}

#[test]
fn reconciliation_keeps_the_blind_verdict_and_needs_a_reason() {
    let mut session = start(material());
    pass_all(&mut session);
    assert_eq!(
        session.revise_verdict("r1", "design", vote(Opinion::Fail), " "),
        Err(StageReviewError::ChangeReasonRequired)
    );
    session
        .revise_verdict(
            "r1",
            "design",
            vote(Opinion::Fail),
            "The summary admits a gap",
        )
        .unwrap();
    let receipt = session.finalize().unwrap();
    let review = receipt
        .reviews()
        .iter()
        .find(|r| r.item_id == "design")
        .unwrap();
    assert_eq!(review.initial, vote(Opinion::Pass));
    assert_eq!(review.current().opinion, Opinion::Fail);
    assert_eq!(
        review.revisions[0].change_reason,
        "The summary admits a gap"
    );
    assert_eq!(receipt.verdict(), StageVerdict::Blocked);
}

// 4. Mandatory evidence

#[test]
fn fixture_drill_cannot_prove_real_delivery() {
    for class in [
        EvidenceClass::Fixture,
        EvidenceClass::Partial,
        EvidenceClass::Unverified,
    ] {
        let mut stage = material();
        stage.evidence[2].class = class;
        let mut session = start(stage);
        pass_all(&mut session);
        let receipt = session.finalize().unwrap();
        assert_eq!(receipt.verdict(), StageVerdict::EvidenceIncomplete);
        assert_eq!(receipt.blockers(), [missing(REAL_DELIVERY)]);
        assert_eq!(receipt.evidence()[2].class, class);
    }
}

#[test]
fn missing_failed_or_misplaced_gate_blocks_a_unanimous_pass() {
    let gate_missing = GateBlocker::FullGateMissing { end_sha: sha('b') };
    type Edit = fn(&mut Vec<HostEvidence>);
    let gaps: [Edit; 6] = [
        |e| drop(e.remove(0)),
        |e| {
            e[0].sha = sha('1');
            e[0].reuse_reason = Some("the ticket passed alone".into());
        },
        |e| e[0].class = EvidenceClass::Fixture,
        |e| e[0].class = EvidenceClass::Partial,
        |e| e[0].status = EvidenceStatus::Incomplete,
        |e| e[0].tests_executed = None,
    ];
    for edit in gaps {
        let mut stage = material();
        edit(&mut stage.evidence);
        let mut session = start(stage);
        pass_all(&mut session);
        assert_eq!(session.blockers(), std::slice::from_ref(&gate_missing));
        assert_eq!(session.verdict(), StageVerdict::EvidenceIncomplete);
    }

    // A failure or an empty test run is not outweighed by another pass.
    let failures: [Edit; 3] = [
        |e| {
            e.push(HostEvidence {
                status: EvidenceStatus::Failed,
                ..gate("bad", &sha('b'))
            });
        },
        |e| {
            e.push(HostEvidence {
                status: EvidenceStatus::Failed,
                ..evidence("bad", REAL_DELIVERY, EvidenceClass::Real, &sha('b'))
            });
        },
        |e| {
            e.push(HostEvidence {
                tests_executed: Some(0),
                ..evidence("bad", REAL_DELIVERY, EvidenceClass::Real, &sha('b'))
            });
        },
    ];
    for edit in failures {
        let mut stage = material();
        edit(&mut stage.evidence);
        let mut session = start(stage);
        pass_all(&mut session);
        assert_eq!(
            session.blockers(),
            [GateBlocker::EvidenceFailed {
                evidence_id: "bad".into()
            }]
        );
        assert_eq!(session.verdict(), StageVerdict::Blocked);
    }
}

#[test]
fn evidence_of_another_commit_needs_a_reuse_reason() {
    let mut stage = material();
    stage.evidence[2].sha = sha('1');
    let mut session = start(stage.clone());
    pass_all(&mut session);
    assert_eq!(session.blockers(), [missing(REAL_DELIVERY)]);

    stage.evidence[2].reuse_reason = Some("only documentation changed since".into());
    let mut session = start(stage);
    pass_all(&mut session);
    assert_eq!(session.verdict(), StageVerdict::Passed);
}

#[test]
fn incomplete_material_is_refused() {
    let edits: [fn(&mut StageMaterial); 5] = [
        |m| drop(m.checklist.pop()),
        |m| m.goals.clear(),
        |m| m.tickets.clear(),
        |m| m.end_sha = m.start_sha.clone(),
        |m| m.evidence[1].item_ids = vec!["unknown".into()],
    ];
    for edit in edits {
        let mut stage = material();
        edit(&mut stage);
        assert!(matches!(
            plan_stage_review(stage, None),
            Err(StageReviewError::InvalidInput(_))
        ));
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .args(["-c", "user.name=Fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(["-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The verifier only says that a gate is needed. The stage review must not pass
/// until that gate ran on the combined commit it built.
#[test]
fn gate_must_run_on_the_commit_built_by_the_combination_verifier() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    let commit = |file: &str| {
        fs::write(repo.join(file), "content\n").unwrap();
        git(repo, &["add", "--", file]);
        git(repo, &["commit", "-q", "-m", file]);
        git(repo, &["rev-parse", "HEAD"])
    };
    git(repo, &["init", "-q", "-b", "main", "--template="]);
    let base = commit("base.txt");
    let candidates = ["T1", "T2"].map(|id| {
        git(repo, &["checkout", "-q", "-b", id, "main"]);
        StageTicketCandidate {
            ticket_id: id.into(),
            base_sha: base.clone(),
            head_sha: commit(&format!("{id}.txt")),
        }
    });
    let target = DeliveryTarget::PerTicketMain {
        main_branch: "main".into(),
        expected_main_sha: base.clone(),
    };
    let combined = verify_stage_combination(repo, &target, &candidates).unwrap();
    assert!(combined.requires_full_gate_on_combined_sha);

    let end = combined.combined_head_sha;
    let review = |gate_sha: &str| {
        let mut stage = material();
        stage.start_sha = base.clone();
        stage.end_sha = end.clone();
        stage.tickets = candidates
            .iter()
            .map(|c| TicketMapping {
                ticket_id: c.ticket_id.clone(),
                head_sha: c.head_sha.clone(),
                combined_sha: end.clone(),
            })
            .collect();
        stage.evidence.iter_mut().for_each(|e| e.sha = end.clone());
        stage.evidence[0].sha = gate_sha.into();
        let mut session = start(stage);
        pass_all(&mut session);
        session.verdict()
    };
    assert_eq!(
        review(&candidates[1].head_sha),
        StageVerdict::EvidenceIncomplete
    );
    assert_eq!(review(&end), StageVerdict::Passed);
}

// 5. Severity

#[test]
fn p0_pauses_at_once_and_only_the_user_resumes() {
    let mut session = start(material());
    // During the blind phase already.
    assert_eq!(
        session.record_finding("r1", finding("F1", "recovery", FindingClass::P0)),
        Ok(FindingAction::PauseAndNotifyUser)
    );
    assert_eq!(session.verdict(), StageVerdict::PausedForUser);
    assert_eq!(session.pause().unwrap().finding_ids, ["F1"]);

    pass_all(&mut session);
    assert_eq!(
        session.finalize().unwrap().verdict(),
        StageVerdict::PausedForUser
    );
    let fixed = update(
        &sha('c'),
        ReworkImpact::Unbounded,
        vec![gate("g2", &sha('c'))],
    );
    session.apply_update(fixed).unwrap();
    assert_eq!(
        session.begin_rereview(reviewer("r2")),
        Err(StageReviewError::PausedForUser)
    );
    assert_eq!(session.budget().incremental_used, 0);

    session
        .resume_after_user_decision("message:42 continue")
        .unwrap();
    // The decision ends the pause. The defect itself still blocks.
    assert_eq!(session.verdict(), StageVerdict::Blocked);
    assert_eq!(
        session.begin_rereview(reviewer("r2")),
        Ok(RereviewStart::Started)
    );
    session
        .record_finding("r2", finding("F2", "design", FindingClass::P0))
        .unwrap();
    assert_eq!(session.verdict(), StageVerdict::PausedForUser);
}

#[test]
fn severities_decide_what_blocks() {
    let p2 = |feature: &str| FindingClass::P2 {
        responsible_feature: feature.into(),
        review_point: "stage 2 end".into(),
    };
    let gap = FindingClass::EvidenceGap {
        smallest_next_step: "run the check on Windows".into(),
    };
    for (class, action, verdict) in [
        (
            FindingClass::P1,
            FindingAction::ReworkWithinBudget,
            StageVerdict::Blocked,
        ),
        (
            p2("delivery"),
            FindingAction::TrackWithFeature,
            StageVerdict::Passed,
        ),
        (
            FindingClass::P3,
            FindingAction::CodeHealthReview,
            StageVerdict::Passed,
        ),
        (
            gap,
            FindingAction::CompleteEvidence,
            StageVerdict::EvidenceIncomplete,
        ),
    ] {
        let mut session = start(material());
        pass_all(&mut session);
        assert_eq!(
            session.record_finding("r1", finding("F1", "design", class)),
            Ok(action)
        );
        assert_eq!(session.verdict(), verdict);
    }

    let mut session = start(material());
    assert!(session
        .record_finding("r1", finding("F1", "design", p2(" ")))
        .is_err());
    // Filing required work as a follow-up does not make the item pass.
    let mut stage = material();
    stage.evidence.remove(2);
    let mut session = start(stage);
    session
        .record_finding("r1", finding("F1", REAL_DELIVERY, p2("delivery")))
        .unwrap();
    pass_all(&mut session);
    assert_eq!(session.verdict(), StageVerdict::EvidenceIncomplete);
}

#[test]
fn a_finding_cannot_be_called_fixed_without_a_new_commit() {
    let mut session = start(material());
    pass_all(&mut session);
    session
        .record_finding("r1", finding("F1", "design", FindingClass::P1))
        .unwrap();
    let resolution = |kind| FindingResolution {
        kind,
        reason: "read it again".into(),
        citations: source(),
    };
    assert!(session
        .resolve_finding("r1", "F1", resolution(ResolutionKind::Fixed))
        .is_err());
    session
        .resolve_finding("r1", "F1", resolution(ResolutionKind::Withdrawn))
        .unwrap();
    assert_eq!(session.verdict(), StageVerdict::Passed);
}

// 6. Rework, stale evidence and budget

#[test]
fn rework_invalidates_affected_evidence_and_rereviews_blind() {
    let mut stage = material();
    // One record supports an affected and an unaffected item.
    stage.evidence[1].item_ids.push("design".into());
    let mut session = start(stage);
    for item in session.blind_packet().unwrap().items {
        let id = item.item.id;
        let mut verdict = vote(Opinion::Pass);
        if id == "consistent" {
            verdict.citations = cite(GATE);
        }
        session.record_initial_verdict("r1", &id, verdict).unwrap();
    }
    session.save_blind_initial().unwrap();
    session.open_reconciliation().unwrap();
    session
        .record_finding("r1", finding("F1", "recovery", FindingClass::P1))
        .unwrap();
    assert_eq!(session.finalize().unwrap().verdict(), StageVerdict::Blocked);

    let end = sha('c');
    // Old evidence cannot be passed off as new.
    for stale in [gate("g2", &sha('b')), gate(GATE, &end)] {
        let bad = update(&end, dimensions(&[]), vec![stale]);
        assert!(session.apply_update(bad).is_err());
        assert_eq!(session.phase(), StageReviewPhase::Finalized);
    }

    // Declared: health. Implied: integration, the open P1, the gate citation.
    let fix = update(
        &end,
        dimensions(&[ChecklistDimension::CodeHealth]),
        vec![gate("g2", &end)],
    );
    let affected = ids(&["health", "integration", "recovery", "consistent"]);
    assert_eq!(*session.apply_update(fix).unwrap(), affected);
    let lost: Vec<_> = session
        .invalidated_evidence()
        .iter()
        .map(|e| (e.id.as_str(), e.item_ids.clone()))
        .collect();
    assert_eq!(
        lost,
        [(GATE, vec![]), ("e-int", vec!["integration".to_string()])]
    );
    assert_eq!(session.verdict(), StageVerdict::Blocked);

    assert_eq!(
        session.begin_rereview(reviewer("r1")),
        Err(StageReviewError::SessionNotFresh("r1".into()))
    );
    session.begin_rereview(reviewer("r2")).unwrap();
    let packet = session.blind_packet().unwrap();
    assert_eq!(packet.end_sha, end);
    assert_eq!(packet.items.len(), 4);
    let text = serde_json::to_string(&packet).unwrap();
    assert!(!text.contains("HUB-SUMMARY") && !text.contains("problem F1"));
    assert!(session.open_reconciliation().is_err());
    // A late answer of the replaced session is not credited to the new one.
    let late = Err(StageReviewError::SessionNotCurrent("r1".into()));
    assert_eq!(
        session.record_initial_verdict("r1", "health", vote(Opinion::Pass)),
        late
    );
    let opened = pass_all(&mut session);
    assert_eq!(opened.open_findings.len(), 1);

    // The vote does not restore the invalidated evidence or close the P1.
    assert_eq!(
        session.blockers(),
        [
            GateBlocker::OpenFinding {
                finding_id: "F1".into()
            },
            missing("integration")
        ]
    );
    session
        .resolve_finding(
            "r2",
            "F1",
            FindingResolution {
                kind: ResolutionKind::Fixed,
                reason: "the restart test now covers it".into(),
                citations: cite("g2"),
            },
        )
        .unwrap();
    assert_eq!(
        session.finalize().unwrap().verdict(),
        StageVerdict::EvidenceIncomplete
    );

    // The missing record for the same commit completes the stage.
    let proof = evidence("e-int-2", "integration", EvidenceClass::Fixture, &end);
    let more = update(&end, dimensions(&[]), vec![proof]);
    assert_eq!(*session.apply_update(more).unwrap(), ids(&["integration"]));
    session.begin_rereview(reviewer("r3")).unwrap();
    pass_all(&mut session);
    let receipt = session.finalize().unwrap();
    assert_eq!(receipt.verdict(), StageVerdict::Passed);
    assert_eq!(receipt.end_sha(), end);
    // Four verdicts replaced by the rework, one by the added evidence.
    assert_eq!(receipt.superseded_reviews().len(), 5);
}

#[test]
fn unbounded_impact_reviews_everything_again() {
    let mut session = start(material());
    pass_all(&mut session);
    let end = sha('c');
    let all = update(&end, ReworkImpact::Unbounded, vec![gate("g2", &end)]);
    assert_eq!(session.apply_update(all).unwrap().len(), 7);
    assert_eq!(session.invalidated_evidence().len(), 3);
    // The earlier pass is void before anyone reviews again.
    assert_eq!(session.verdict(), StageVerdict::EvidenceIncomplete);
}

#[test]
fn a_new_commit_during_the_blind_phase_restarts_the_open_items() {
    let mut session = start(material());
    session
        .record_initial_verdict("r1", "design", vote(Opinion::Pass))
        .unwrap();
    let end = sha('c');
    let moved = update(&end, dimensions(&[]), vec![gate("g2", &end)]);
    let affected = session.apply_update(moved).unwrap();
    assert_eq!(affected.len(), 6);
    assert!(!affected.contains("design"));
}

#[test]
fn exhausted_budget_halts_and_survives_a_restart() {
    let mut session = start(material());
    pass_all(&mut session);
    for (n, c) in ['c', 'd', 'e'].into_iter().enumerate() {
        let end = sha(c);
        let evidence = vec![gate(&format!("g{c}"), &end)];
        session
            .apply_update(update(&end, ReworkImpact::Unbounded, evidence))
            .unwrap();
        // A restart between any two steps keeps the count.
        let saved = serde_json::to_string(&session).unwrap();
        let restored: StageReviewSession = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored, session);
        session = restored;

        let started = session.begin_rereview(reviewer(&format!("again-{n}")));
        if n < 2 {
            assert_eq!(started, Ok(RereviewStart::Started));
            pass_all(&mut session);
        } else {
            assert_eq!(started, Ok(RereviewStart::BudgetExhausted));
        }
    }
    assert_eq!(session.phase(), StageReviewPhase::Halted);
    assert!(session.begin_rereview(reviewer("one-more")).is_err());
    let end = sha('f');
    let late = update(&end, ReworkImpact::Unbounded, vec![gate("gf", &end)]);
    assert_eq!(
        session.apply_update(late),
        Err(StageReviewError::BudgetExhausted)
    );
    let receipt = session.finalize().unwrap();
    assert_eq!(receipt.verdict(), StageVerdict::BudgetExhausted);
    assert_eq!(receipt.rounds().len(), 3);

    // A second full review of the stage needs a new allowance.
    let plan = plan_stage_review(material(), None).unwrap();
    assert_eq!(
        StageReviewSession::start(plan, reviewer("r9"), sealed(), receipt.budget()),
        Err(StageReviewError::BudgetExhausted)
    );
}

// 7. Handoff to the retrospective

#[test]
fn handoff_extracts_lessons_without_touching_the_verdict() {
    let lesson = |check| ReusableLesson {
        audience: LessonAudience::Reviewer,
        applies_when: "a drill seeds worker results".into(),
        recommendation: "Separate fixture steps from real delivery".into(),
        deterministic_check: check,
    };
    let check = DeterministicCheck {
        trigger: "a filtered test command".into(),
        counterexample: "the filter matches no test".into(),
        expected_result: "report missing evidence".into(),
    };
    let mut stage = material();
    stage.evidence[2].class = EvidenceClass::Fixture;
    let mut session = start(stage);
    pass_all(&mut session);
    for (id, lesson) in [
        ("F1", Some(lesson(None))),
        ("F2", Some(lesson(Some(check.clone())))),
        ("F3", None),
        ("F4", Some(lesson(None))),
    ] {
        session
            .record_finding(
                "r1",
                NewFinding {
                    lesson,
                    ..finding(id, "health", FindingClass::P3)
                },
            )
            .unwrap();
    }
    session
        .resolve_finding(
            "r1",
            "F4",
            FindingResolution {
                kind: ResolutionKind::Withdrawn,
                reason: "misread".into(),
                citations: source(),
            },
        )
        .unwrap();
    let receipt = session.finalize().unwrap();
    let before = receipt.clone();
    let handoff = extract_retrospective_candidates(&receipt);
    assert_eq!(receipt, before);
    assert_eq!(session.verdict(), before.verdict());

    let keys: Vec<_> = handoff
        .candidates
        .iter()
        .map(|c| c.source_key.as_str())
        .collect();
    assert_eq!(keys, ["stage-review:stage-1:F2", "stage-review:stage-1:F1"]);
    assert_eq!(
        handoff.candidates[0].lesson.deterministic_check,
        Some(check)
    );
    // The drill teaches a lesson; it does not become proof of delivery.
    assert_eq!(handoff.stage_verdict, StageVerdict::EvidenceIncomplete);
    assert_eq!(handoff.open_blockers, [missing(REAL_DELIVERY)]);
    assert_eq!(handoff, extract_retrospective_candidates(&receipt));
}

#[test]
fn a_stage_without_lessons_hands_off_none() {
    let mut session = start(material());
    pass_all(&mut session);
    let receipt = session.finalize().unwrap();
    assert!(extract_retrospective_candidates(&receipt)
        .candidates
        .is_empty());
}

#[test]
fn the_blind_view_of_a_plan_has_no_milestone_opinion() {
    let milestone = milestone(&["design", "complete"]);
    let plan = plan_stage_review(material(), Some(&milestone)).unwrap();
    assert_eq!(plan.covered_reviews().len(), 2);
    let blind = plan.blind_initial_view();
    assert!(blind.required);
    let shown: BTreeSet<String> = blind
        .packet
        .items
        .iter()
        .map(|i| i.item.id.clone())
        .collect();
    assert_eq!(&shown, plan.scheduled_items());

    // Nothing the Manager wrote, not even a hint that a milestone exists.
    let json = serde_json::to_string(&blind).unwrap();
    for word in ["covered", "milestone", "opinion", "verdict", "rationale"] {
        assert!(!json.contains(word), "{word} leaked into {json}");
    }
    for review in plan.covered_reviews() {
        assert!(!json.contains(&review.initial.rationale));
    }

    // The session shows the reviewer exactly the same view.
    let budget = StageReviewBudget::default();
    let session = StageReviewSession::start(plan, reviewer("s1"), sealed(), budget).unwrap();
    assert_eq!(session.blind_packet().unwrap(), blind.packet);
}

#[test]
fn milestone_opinions_open_only_after_the_blind_verdicts_are_saved() {
    let milestone = milestone(&["design", "complete"]);
    let plan = plan_stage_review(material(), Some(&milestone)).unwrap();
    let budget = StageReviewBudget::default();
    let mut session =
        StageReviewSession::start(plan.clone(), reviewer("s1"), sealed(), budget).unwrap();
    assert!(matches!(
        plan.reconciliation_opinions(&session),
        Err(StageReviewError::BlindInitialIncomplete { missing }) if missing.len() == 5
    ));
    // Recorded is not yet saved.
    for id in plan.scheduled_items() {
        assert!(plan.reconciliation_opinions(&session).is_err());
        session
            .record_initial_verdict("s1", id, vote(Opinion::Pass))
            .unwrap();
    }
    assert!(plan.reconciliation_opinions(&session).is_err());
    session.save_blind_initial().unwrap();
    assert_eq!(
        plan.reconciliation_opinions(&session).unwrap(),
        plan.covered_reviews()
    );

    // The progress of one review does not open the opinions of another.
    let other = plan_stage_review(material(), None).unwrap();
    assert!(matches!(
        other.reconciliation_opinions(&session),
        Err(StageReviewError::InvalidInput(_))
    ));
}
