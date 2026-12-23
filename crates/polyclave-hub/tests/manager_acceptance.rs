//! D34 acceptance, M12 verification and M08 outbox rules through the public API.
//! All environments, evidence and channels here are fixtures.

use polyclave_hub::notify::{manager_acceptance::*, NotificationMetadata};
use std::collections::BTreeSet;

const SHA: &str = "1111111111111111111111111111111111111111";
const NEW_SHA: &str = "2222222222222222222222222222222222222222";
const START: u64 = 1_000;
const DEADLINE: u64 = 9_000;

fn isolated() -> AcceptanceEnv {
    AcceptanceEnv::IsolatedEnv { id: "vm-1".into() }
}

fn desktop() -> AcceptanceEnv {
    AcceptanceEnv::RealDesktop { id: "mac".into() }
}

fn devices(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn plan() -> AcceptancePlan {
    AcceptancePlan {
        candidate_sha: SHA.into(),
        decision_id: "noter-order".into(),
        decision_version: 3,
        environment: AcceptanceEnvConfig {
            isolated_env: Some("vm-1".into()),
            real_desktop: Some("mac".into()),
        },
        required_devices: devices(&["trackpad"]),
    }
}

fn decision() -> ApprovedDecision {
    let criterion = |id: &str, required| AcceptanceCriterion {
        id: id.into(),
        required,
    };
    ApprovedDecision {
        decision_id: "noter-order".into(),
        version: 3,
        criteria: vec![
            criterion("reorder", true),
            criterion("restart", true),
            criterion("edge-scroll", false),
        ],
    }
}

fn ready() -> AvailableEnvironments {
    AvailableEnvironments::from([
        (isolated(), devices(&["trackpad"])),
        (desktop(), devices(&["trackpad"])),
    ])
}

fn start_in(
    plan: AcceptancePlan,
    available: &AvailableEnvironments,
) -> Result<AcceptanceSession, AcceptanceError> {
    AcceptanceSession::start("s1", plan, &decision(), SHA, available, START, DEADLINE)
}

/// A live session holding two grants.
fn session() -> AcceptanceSession {
    let mut session = start_in(plan(), &ready()).unwrap();
    session
        .grant(AcceptancePermission::ComputerUse, START)
        .unwrap();
    session
        .grant(AcceptancePermission::ScreenCapture, START)
        .unwrap();
    assert!(session.permits(AcceptancePermission::ComputerUse, START));
    assert!(!session.permits(AcceptancePermission::Network, START));
    assert_eq!(session.active_grants().count(), 2);
    session
}

fn observe(id: &str, kind: AcceptanceEvidenceKind, result: EvidenceResult) -> Observation {
    Observation {
        criterion_id: id.into(),
        kind,
        observed_candidate_sha: SHA.into(),
        result,
        evidence_ref: format!("evidence/{id}"),
    }
}

fn real_pass(id: &str) -> Observation {
    observe(
        id,
        AcceptanceEvidenceKind::RealInteractive,
        EvidenceResult::Passed,
    )
}

fn accepted_session() -> AcceptanceSession {
    let mut session = session();
    for id in ["reorder", "restart"] {
        session.record_evidence(real_pass(id), 2_000).unwrap();
    }
    session
}

#[track_caller]
fn assert_all_revoked(session: &AcceptanceSession, reason: SessionEnd, at: u64) {
    assert_eq!(session.active_grants().count(), 0);
    assert_eq!(
        session.revocation(),
        Some(&RevocationReceipt {
            session_id: "s1".into(),
            reason,
            revoked_grant_ids: vec![1, 2],
            revoked_at_ms: at,
        })
    );
    // Before the deadline, so only the revocation can explain the refusal.
    assert!(!session.permits(AcceptancePermission::ComputerUse, START));
    assert!(!session.permits(AcceptancePermission::ScreenCapture, START));
}

// D34: environment

#[test]
fn isolated_env_is_preferred_and_real_desktop_must_be_the_only_choice() {
    let preferred = start_in(plan(), &ready()).unwrap();
    assert_eq!(preferred.environment(), &isolated());

    let mut explicit = plan();
    explicit.environment.isolated_env = None;
    let explicit = start_in(explicit, &ready()).unwrap();
    assert_eq!(explicit.environment(), &desktop());
}

#[test]
fn a_missing_isolated_env_or_device_never_falls_back_to_the_ready_desktop() {
    let mut available = ready();
    available.remove(&isolated());
    assert_eq!(
        start_in(plan(), &available).unwrap_err(),
        AcceptanceError::Environment(EnvironmentGap::EnvironmentUnavailable {
            requested: Some(isolated())
        })
    );

    // The desktop has the device; the isolated environment does not.
    available.insert(isolated(), devices(&["keyboard"]));
    let gap = EnvironmentGap::MissingDevice {
        requested: isolated(),
        devices: vec!["trackpad".into()],
    };
    assert_eq!(serde_json::to_value(&gap).unwrap()["gap"], "missing_device");
    assert_eq!(
        start_in(plan(), &available).unwrap_err(),
        AcceptanceError::Environment(gap)
    );

    let mut unconfigured = plan();
    unconfigured.environment = AcceptanceEnvConfig::default();
    assert_eq!(
        unconfigured.resolve_environment(&ready()),
        Err(EnvironmentGap::EnvironmentUnavailable { requested: None })
    );
}

// D34: grants

#[test]
fn completion_revokes_every_grant() {
    let mut session = accepted_session();
    assert!(session.complete(&decision(), SHA, 3_000).unwrap().satisfied);
    assert_all_revoked(&session, SessionEnd::Completed, 3_000);
}

#[test]
fn abort_revokes_every_grant_once_and_closes_the_session() {
    let mut session = session();
    session.revoke_grants(SessionEnd::Aborted, 2_000);
    assert_all_revoked(&session, SessionEnd::Aborted, 2_000);

    // Repeats and later calls neither rewrite the receipt nor reopen anything.
    session.revoke_grants(SessionEnd::Completed, 2_500);
    let ended = AcceptanceError::Ended(SessionEnd::Aborted);
    assert_eq!(
        session.grant(AcceptancePermission::Network, 2_500),
        Err(ended.clone())
    );
    assert_eq!(
        session.record_evidence(real_pass("reorder"), 2_500),
        Err(ended.clone())
    );
    assert_eq!(session.complete(&decision(), SHA, 2_500), Err(ended));
    assert!(session.evidence().is_empty());
    assert_all_revoked(&session, SessionEnd::Aborted, 2_000);
}

#[test]
fn any_session_error_revokes_every_grant() {
    let mut wrong_build = session();
    let mut observation = real_pass("reorder");
    observation.observed_candidate_sha = NEW_SHA.into();
    let stale = VerificationRefusal::StaleCandidate {
        expected: SHA.into(),
        observed: NEW_SHA.into(),
    };
    assert_eq!(
        wrong_build.record_evidence(observation, 2_000),
        Err(AcceptanceError::Refused(stale))
    );
    assert!(wrong_build.evidence().is_empty());
    assert_all_revoked(&wrong_build, SessionEnd::Failed, 2_000);

    let mut no_reference = session();
    let mut observation = real_pass("reorder");
    observation.evidence_ref = " ".into();
    assert!(matches!(
        no_reference.record_evidence(observation, 2_000),
        Err(AcceptanceError::Invalid(_))
    ));
    assert_all_revoked(&no_reference, SessionEnd::Failed, 2_000);

    let mut moved = accepted_session();
    assert!(moved.complete(&decision(), NEW_SHA, 3_000).is_err());
    assert_all_revoked(&moved, SessionEnd::Failed, 3_000);
}

#[test]
fn timeout_stops_permission_at_the_deadline_and_revokes() {
    let mut session = accepted_session();
    assert!(session.permits(AcceptancePermission::ComputerUse, DEADLINE - 1));
    assert!(!session.permits(AcceptancePermission::ComputerUse, DEADLINE));
    assert_eq!(
        session.complete(&decision(), SHA, DEADLINE),
        Err(AcceptanceError::Ended(SessionEnd::TimedOut))
    );
    assert_all_revoked(&session, SessionEnd::TimedOut, DEADLINE);
}

#[test]
fn a_session_restored_after_a_restart_permits_nothing_and_can_only_be_revoked() {
    let json = serde_json::to_string(&session()).unwrap();
    let restore = || serde_json::from_str::<AcceptanceSession>(&json).unwrap();

    let mut swept = restore();
    assert!(!swept.permits(AcceptancePermission::ComputerUse, START));
    assert_eq!(swept.active_grants().count(), 2, "still to be revoked");
    swept.revoke_grants(SessionEnd::Interrupted, 2_000);
    assert_all_revoked(&swept, SessionEnd::Interrupted, 2_000);

    let mut reused = restore();
    assert_eq!(
        reused.grant(AcceptancePermission::Network, 2_000),
        Err(AcceptanceError::Ended(SessionEnd::Interrupted))
    );
    assert_all_revoked(&reused, SessionEnd::Interrupted, 2_000);
}

#[test]
fn repeating_a_grant_reuses_it() {
    let mut session = session();
    assert_eq!(
        session.grant(AcceptancePermission::ScreenCapture, 2_000),
        Ok(2)
    );
    assert_eq!(session.active_grants().count(), 2);
}

// M12: verification

#[test]
fn synthetic_evidence_cannot_satisfy_a_required_criterion() {
    let mut session = session();
    let synthetic = observe(
        "restart",
        AcceptanceEvidenceKind::SyntheticFixture,
        EvidenceResult::Passed,
    );
    for observation in [real_pass("reorder"), synthetic] {
        session.record_evidence(observation, 2_000).unwrap();
    }
    let verification = session.complete(&decision(), SHA, 3_000).unwrap();
    assert!(!verification.satisfied);
    let status: Vec<_> = verification
        .coverage
        .into_iter()
        .map(|c| c.status)
        .collect();
    assert_eq!(
        status,
        [
            CriterionStatus::Satisfied {
                evidence_ref: "evidence/reorder".into()
            },
            CriterionStatus::SyntheticOnly {
                evidence_ref: "evidence/restart".into()
            },
            CriterionStatus::Missing,
        ]
    );
}

#[test]
fn missing_blocked_or_failed_required_criteria_are_not_satisfied() {
    use AcceptanceEvidenceKind::RealInteractive;
    use EvidenceResult::{Blocked, Failed, Passed};
    let satisfied = |results: &[EvidenceResult]| {
        let mut session = session();
        session
            .record_evidence(real_pass("reorder"), 2_000)
            .unwrap();
        for result in results {
            session
                .record_evidence(observe("restart", RealInteractive, *result), 2_000)
                .unwrap();
        }
        session.complete(&decision(), SHA, 3_000).unwrap().satisfied
    };
    assert!(!satisfied(&[]));
    assert!(!satisfied(&[Blocked]));
    assert!(
        satisfied(&[Blocked, Passed]),
        "a blocked step may be retried"
    );
    assert!(!satisfied(&[Failed, Passed]), "a failure stands");
}

#[test]
fn stale_candidate_and_superseded_decision_are_refused() {
    let old = accepted_session();
    let mut newer = decision();
    newer.version = 4;
    let superseded = VerificationRefusal::SupersededDecision {
        current: 4,
        observed: 3,
    };

    // The plan itself is out of date, at start and at verification.
    let start = |decision: &ApprovedDecision, sha: &str| {
        AcceptanceSession::start("s2", plan(), decision, sha, &ready(), START, DEADLINE)
            .unwrap_err()
    };
    assert_eq!(
        start(&newer, SHA),
        AcceptanceError::Refused(superseded.clone())
    );
    assert!(matches!(
        start(&decision(), NEW_SHA),
        AcceptanceError::Refused(VerificationRefusal::StaleCandidate { .. })
    ));
    assert_eq!(
        verify_against_decision(old.plan(), &newer, SHA, old.evidence()),
        Err(superseded.clone())
    );

    // A current plan cannot reuse evidence from the old candidate or decision.
    let mut new_candidate = plan();
    new_candidate.candidate_sha = NEW_SHA.into();
    assert!(matches!(
        verify_against_decision(&new_candidate, &decision(), NEW_SHA, old.evidence()),
        Err(VerificationRefusal::StaleCandidate { .. })
    ));
    let mut new_decision = plan();
    new_decision.decision_version = 4;
    assert_eq!(
        verify_against_decision(&new_decision, &newer, SHA, old.evidence()),
        Err(superseded)
    );

    // An abbreviated SHA is not an exact candidate, even when both sides agree.
    let mut short = plan();
    short.candidate_sha = SHA[..12].into();
    assert!(matches!(
        verify_against_decision(&short, &decision(), &SHA[..12], &[]),
        Err(VerificationRefusal::StaleCandidate { .. })
    ));
}

#[test]
fn evidence_must_match_the_decision_criteria_and_environment() {
    let old = accepted_session();
    let mut desktop_plan = plan();
    desktop_plan.environment.isolated_env = None;
    assert!(matches!(
        verify_against_decision(&desktop_plan, &decision(), SHA, old.evidence()),
        Err(VerificationRefusal::EnvironmentMismatch { .. })
    ));

    let mut other = decision();
    other.decision_id = "another".into();
    assert!(matches!(
        verify_against_decision(&plan(), &other, SHA, old.evidence()),
        Err(VerificationRefusal::DecisionMismatch { .. })
    ));

    let mut renamed = decision();
    renamed.criteria[0].id = "renamed".into();
    assert_eq!(
        verify_against_decision(&plan(), &renamed, SHA, old.evidence()),
        Err(VerificationRefusal::UnknownCriterion {
            criterion_id: "reorder".into()
        })
    );

    // Nothing required, or a repeated criterion, must not pass by default.
    let mut optional = decision();
    for criterion in &mut optional.criteria {
        criterion.required = false;
    }
    let mut repeated = decision();
    repeated.criteria[1].id = "reorder".into();
    for invalid in [optional, repeated] {
        assert_eq!(
            verify_against_decision(&plan(), &invalid, SHA, &[]),
            Err(VerificationRefusal::InvalidCriteria)
        );
    }
}

#[test]
fn acceptance_never_waives_independent_review_or_ci() {
    let accepted = accepted_session()
        .complete(&decision(), SHA, 3_000)
        .unwrap();
    let rejected = session().complete(&decision(), SHA, 3_000).unwrap();
    assert!(accepted.satisfied);
    assert!(!rejected.satisfied);
    for verification in [accepted, rejected] {
        assert!(verification.preserves_mandatory_gates);
        assert_eq!(
            verification.mandatory_gates,
            [MandatoryGate::IndependentReview, MandatoryGate::Ci]
        );
        let json = serde_json::to_value(&verification).unwrap();
        assert_eq!(json["preserves_mandatory_gates"], true);
        assert_eq!(
            json["mandatory_gates"],
            serde_json::json!(["independent_review", "ci"])
        );
    }
}

// M08: outbox

fn wakeup(entity: &str) -> NotificationMetadata {
    NotificationMetadata::sanitized("run", entity, "Run needs review", 1)
}

/// The JSON round trip a host restart would make.
fn restart(outbox: &NotificationOutbox) -> NotificationOutbox {
    let restored = serde_json::from_str(&serde_json::to_string(outbox).unwrap()).unwrap();
    assert_eq!(outbox, &restored);
    restored
}

fn pending(outbox: &NotificationOutbox) -> Vec<u64> {
    let pending = outbox.pending_for_redelivery();
    pending.iter().map(|e| e.sequence).collect()
}

#[test]
fn replaying_an_event_adds_nothing_even_after_restart_and_ack() {
    use NotificationPriority::{Normal, P0Immediate};
    let mut outbox = NotificationOutbox::default();
    let added = |sequence, duplicate| {
        Ok(Enqueued {
            sequence,
            duplicate,
        })
    };
    assert_eq!(
        outbox.enqueue("run:r1", Normal, wakeup("r1")),
        added(1, false)
    );
    assert_eq!(
        outbox.enqueue("run:r1", Normal, wakeup("r1")),
        added(1, true)
    );

    outbox.acknowledge(1, 5_000).unwrap();
    let mut outbox = restart(&outbox);
    assert_eq!(
        outbox.enqueue("run:r1", Normal, wakeup("r1")),
        added(1, true)
    );
    assert_eq!(outbox.entries().len(), 1);
    assert!(pending(&outbox).is_empty());

    // A different event under a used key is reported, not swallowed.
    for (priority, entity) in [(Normal, "r2"), (P0Immediate, "r1")] {
        assert_eq!(
            outbox.enqueue("run:r1", priority, wakeup(entity)),
            Err(OutboxError::KeyConflict("run:r1".into()))
        );
    }
    assert_eq!(
        outbox.enqueue(" ", Normal, wakeup("r1")),
        Err(OutboxError::MissingKey)
    );

    // Sequences keep rising across the restart.
    assert_eq!(
        outbox.enqueue("run:r2", Normal, wakeup("r2")),
        added(2, false)
    );
}

#[test]
fn restart_redelivers_all_unacknowledged_by_priority_and_no_acknowledged() {
    use NotificationPriority::{FaultPause, Normal, P0Immediate, StageEndpoint};
    let mut outbox = NotificationOutbox::default();
    for (key, priority) in [
        ("queued", Normal),
        ("acked", P0Immediate),
        ("in-flight", StageEndpoint),
        ("failed", FaultPause),
        ("urgent", P0Immediate),
        ("queued-later", Normal),
    ] {
        outbox.enqueue(key, priority, wakeup(key)).unwrap();
    }
    for sequence in [2, 3, 4] {
        outbox.mark_in_flight(sequence).unwrap();
    }
    let receipt = outbox.acknowledge(2, 5_000).unwrap();
    outbox.mark_failed(4).unwrap();

    let mut outbox = restart(&outbox);
    assert_eq!(pending(&outbox), [5, 4, 3, 1, 6]);
    assert_eq!(outbox.entries()[2].delivery, DeliveryState::InFlight);
    assert_eq!(outbox.entries()[2].attempts, 1);

    // An acknowledged entry cannot be put back, and its receipt is stable.
    let acknowledged = Err(OutboxError::AlreadyAcknowledged(2));
    assert_eq!(outbox.mark_in_flight(2), acknowledged);
    assert_eq!(outbox.mark_failed(2), acknowledged);
    assert_eq!(receipt.acknowledged_at_ms, 5_000);
    assert_eq!(outbox.acknowledge(2, 9_000), Ok(receipt));

    // Redelivery after the restart settles the interrupted send.
    outbox.mark_in_flight(3).unwrap();
    assert_eq!(outbox.acknowledge(3, 6_000).unwrap().attempts, 2);
    assert_eq!(pending(&restart(&outbox)), [5, 4, 1, 6]);
}

#[test]
fn unknown_sequences_and_corrupt_storage_are_errors() {
    let mut outbox = NotificationOutbox::default();
    assert_eq!(
        outbox.acknowledge(1, 5_000),
        Err(OutboxError::UnknownSequence(1))
    );
    for key in ["a", "b"] {
        outbox
            .enqueue(key, NotificationPriority::Normal, wakeup(key))
            .unwrap();
    }
    let good = serde_json::to_value(&outbox).unwrap();
    let mut rewound = good.clone();
    rewound["last_sequence"] = 1.into();
    let mut repeated_sequence = good.clone();
    repeated_sequence["entries"][1]["sequence"] = 1.into();
    let mut repeated_key = good.clone();
    repeated_key["entries"][1]["dedup_key"] = "a".into();
    for bad in [rewound, repeated_sequence, repeated_key] {
        assert!(serde_json::from_value::<NotificationOutbox>(bad).is_err());
    }
    assert!(serde_json::from_value::<NotificationOutbox>(good).is_ok());
}
