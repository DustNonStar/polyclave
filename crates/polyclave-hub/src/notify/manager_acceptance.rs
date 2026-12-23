//! D34 Manager acceptance, M12 decision verification and the M08 outbox.
//!
//! This module holds the rules and their serializable state. It starts no
//! process, changes no OS permission and sends nothing itself: the caller asks
//! [`AcceptanceSession::permits`] before each action. Alerts are delivered by
//! [`crate::notify`] alone: [`DurableAlert::journal`] puts them in its queue.
//! [`NotificationOutbox`] only describes an outbox a caller still holds. Times are caller-supplied Unix milliseconds.
use super::{classify_attention_change, NotificationMetadata};
use crate::pr_gate::is_full_oid;
use polyclave_proto::ChangeTopic;
use polyclave_store::Store;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};

// D34: plan and environment

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AcceptanceEnv {
    IsolatedEnv { id: String },
    RealDesktop { id: String },
}

/// Environments the project configured for this acceptance.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct AcceptanceEnvConfig {
    pub isolated_env: Option<String>,
    pub real_desktop: Option<String>,
}

impl AcceptanceEnvConfig {
    /// The one environment to use. An isolated environment always wins, so the
    /// real desktop is used only when it is the sole configured choice.
    pub fn preferred(&self) -> Option<AcceptanceEnv> {
        if let Some(id) = self.isolated_env.clone() {
            return Some(AcceptanceEnv::IsolatedEnv { id });
        }
        let id = self.real_desktop.clone()?;
        Some(AcceptanceEnv::RealDesktop { id })
    }
}

/// Environments that are ready now, each with the devices it offers.
pub type AvailableEnvironments = BTreeMap<AcceptanceEnv, BTreeSet<String>>;

/// What is missing before acceptance can start. It is reported, never worked
/// around by choosing another environment.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, thiserror::Error)]
#[serde(tag = "gap", rename_all = "snake_case")]
pub enum EnvironmentGap {
    /// `requested` is `None` when no environment is configured.
    #[error("the acceptance environment is unavailable: {requested:?}")]
    EnvironmentUnavailable { requested: Option<AcceptanceEnv> },
    #[error("{requested:?} lacks required devices: {}", devices.join(", "))]
    MissingDevice {
        requested: AcceptanceEnv,
        devices: Vec<String>,
    },
}

/// Binds an acceptance to one candidate, one decision version and one
/// environment configuration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AcceptancePlan {
    pub candidate_sha: String,
    pub decision_id: String,
    pub decision_version: u64,
    pub environment: AcceptanceEnvConfig,
    pub required_devices: BTreeSet<String>,
}

impl AcceptancePlan {
    /// Returns the preferred environment if it is ready, otherwise the gap.
    pub fn resolve_environment(
        &self,
        available: &AvailableEnvironments,
    ) -> Result<AcceptanceEnv, EnvironmentGap> {
        let Some(env) = self.environment.preferred() else {
            return Err(EnvironmentGap::EnvironmentUnavailable { requested: None });
        };
        let Some(devices) = available.get(&env) else {
            return Err(EnvironmentGap::EnvironmentUnavailable {
                requested: Some(env),
            });
        };
        let missing: Vec<_> = self.required_devices.difference(devices).cloned().collect();
        if !missing.is_empty() {
            return Err(EnvironmentGap::MissingDevice {
                requested: env,
                devices: missing,
            });
        }
        Ok(env)
    }

    fn check_current(
        &self,
        decision: &ApprovedDecision,
        current_candidate_sha: &str,
    ) -> Result<(), VerificationRefusal> {
        check_candidate(current_candidate_sha, &self.candidate_sha)?;
        check_decision(decision, &self.decision_id, self.decision_version)
    }
}

// D34: session, grants and evidence

/// Operating permissions only. Approval, merge, payment and external sending
/// are deliberately not grantable here.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptancePermission {
    ComputerUse,
    ScreenCapture,
    FileAccess,
    CommandExecution,
    Network,
}

/// A temporary permission. It has effect only through its session's
/// [`AcceptanceSession::permits`]; a copy of it authorizes nothing.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AcceptanceGrant {
    pub grant_id: u64,
    pub session_id: String,
    pub permission: AcceptancePermission,
    pub granted_at_ms: u64,
    pub revoked_at_ms: Option<u64>,
}

/// Why a session ended. `Completed` says only that it ran to its end; whether
/// the candidate passed is in [`PlanVerification`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionEnd {
    Completed,
    Failed,
    TimedOut,
    Aborted,
    /// The host stopped while the session was open.
    Interrupted,
}

/// Written exactly once, when the session ends, even if nothing was granted.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RevocationReceipt {
    pub session_id: String,
    pub reason: SessionEnd,
    pub revoked_grant_ids: Vec<u64>,
    pub revoked_at_ms: u64,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptanceEvidenceKind {
    /// A person or Agent operated the running candidate.
    RealInteractive,
    /// Mock receipts, browser fixtures and other simulated results.
    SyntheticFixture,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceResult {
    Passed,
    Failed,
    /// The step could not be carried out.
    Blocked,
}

/// What an operator observed for one criterion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation {
    pub criterion_id: String,
    pub kind: AcceptanceEvidenceKind,
    /// The build that was actually running, read back after launch.
    pub observed_candidate_sha: String,
    pub result: EvidenceResult,
    pub evidence_ref: String,
}

/// An observation bound to the session that made it. In code, only
/// [`AcceptanceSession::record_evidence`] creates one.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AcceptanceEvidence {
    session_id: String,
    environment: AcceptanceEnv,
    criterion_id: String,
    kind: AcceptanceEvidenceKind,
    candidate_sha: String,
    decision_id: String,
    decision_version: u64,
    result: EvidenceResult,
    evidence_ref: String,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum AcceptanceError {
    #[error(transparent)]
    Environment(#[from] EnvironmentGap),
    #[error(transparent)]
    Refused(#[from] VerificationRefusal),
    #[error("the acceptance session has already ended: {0:?}")]
    Ended(SessionEnd),
    #[error("the acceptance input is invalid: {0}")]
    Invalid(&'static str),
}

/// One acceptance run. Every error from a method that takes `&mut self` ends the
/// session and revokes its grants. A deserialized session is never live: the
/// process that held it is gone, so it permits nothing and can only be ended.
/// It is not `Clone`: a copy would outlive the revocation of the original.
#[derive(Debug, Deserialize, Serialize)]
pub struct AcceptanceSession {
    session_id: String,
    plan: AcceptancePlan,
    environment: AcceptanceEnv,
    deadline_ms: u64,
    grants: Vec<AcceptanceGrant>,
    evidence: Vec<AcceptanceEvidence>,
    /// `Some` once the session has ended.
    revocation: Option<RevocationReceipt>,
    #[serde(skip)]
    live: bool,
}

impl AcceptanceSession {
    /// Opens a session if the plan is current and its environment is ready.
    pub fn start(
        session_id: impl Into<String>,
        plan: AcceptancePlan,
        decision: &ApprovedDecision,
        current_candidate_sha: &str,
        available: &AvailableEnvironments,
        now_ms: u64,
        deadline_ms: u64,
    ) -> Result<Self, AcceptanceError> {
        let session_id = session_id.into();
        if session_id.trim().is_empty() {
            return Err(AcceptanceError::Invalid("the session has no ID"));
        }
        if deadline_ms <= now_ms {
            return Err(AcceptanceError::Invalid("the deadline has passed"));
        }
        plan.check_current(decision, current_candidate_sha)?;
        let environment = plan.resolve_environment(available)?;
        Ok(Self {
            session_id,
            plan,
            environment,
            deadline_ms,
            grants: Vec::new(),
            evidence: Vec::new(),
            revocation: None,
            live: true,
        })
    }

    pub fn plan(&self) -> &AcceptancePlan {
        &self.plan
    }

    pub fn environment(&self) -> &AcceptanceEnv {
        &self.environment
    }

    pub fn evidence(&self) -> &[AcceptanceEvidence] {
        &self.evidence
    }

    /// The receipt, once the session has ended.
    pub fn revocation(&self) -> Option<&RevocationReceipt> {
        self.revocation.as_ref()
    }

    /// Grants not yet revoked. After a restart this is what remains to revoke.
    pub fn active_grants(&self) -> impl Iterator<Item = &AcceptanceGrant> {
        self.grants.iter().filter(|g| g.revoked_at_ms.is_none())
    }

    /// Whether an action needing `permission` may start now.
    pub fn permits(&self, permission: AcceptancePermission, now_ms: u64) -> bool {
        self.live
            && self.revocation.is_none()
            && now_ms < self.deadline_ms
            && self.active_grants().any(|g| g.permission == permission)
    }

    /// Grants `permission` until the session ends and returns the grant ID.
    /// Asking again for an active permission returns the same grant.
    pub fn grant(
        &mut self,
        permission: AcceptancePermission,
        now_ms: u64,
    ) -> Result<u64, AcceptanceError> {
        self.check_open(now_ms)?;
        if let Some(existing) = self.active_grants().find(|g| g.permission == permission) {
            return Ok(existing.grant_id);
        }
        let grant_id = self.grants.len() as u64 + 1;
        self.grants.push(AcceptanceGrant {
            grant_id,
            session_id: self.session_id.clone(),
            permission,
            granted_at_ms: now_ms,
            revoked_at_ms: None,
        });
        Ok(grant_id)
    }

    /// Records an observation of the bound candidate. An observation of any
    /// other build ends the session.
    pub fn record_evidence(
        &mut self,
        observation: Observation,
        now_ms: u64,
    ) -> Result<(), AcceptanceError> {
        self.check_open(now_ms)?;
        let checked = check_candidate(
            &self.plan.candidate_sha,
            &observation.observed_candidate_sha,
        );
        self.end_on_error(checked.map_err(Into::into), now_ms)?;
        if observation.evidence_ref.trim().is_empty() {
            let invalid = AcceptanceError::Invalid("the evidence has no reference");
            return self.end_on_error(Err(invalid), now_ms);
        }
        self.evidence.push(AcceptanceEvidence {
            session_id: self.session_id.clone(),
            environment: self.environment.clone(),
            criterion_id: observation.criterion_id,
            kind: observation.kind,
            candidate_sha: observation.observed_candidate_sha,
            decision_id: self.plan.decision_id.clone(),
            decision_version: self.plan.decision_version,
            result: observation.result,
            evidence_ref: observation.evidence_ref,
        });
        Ok(())
    }

    /// Ends the session and verifies its evidence. `Ok` means the evidence could
    /// be judged; read [`PlanVerification::satisfied`] for the verdict.
    pub fn complete(
        &mut self,
        decision: &ApprovedDecision,
        current_candidate_sha: &str,
        now_ms: u64,
    ) -> Result<PlanVerification, AcceptanceError> {
        self.check_open(now_ms)?;
        let verified =
            verify_against_decision(&self.plan, decision, current_candidate_sha, &self.evidence);
        let verification = self.end_on_error(verified.map_err(Into::into), now_ms)?;
        self.revoke_grants(SessionEnd::Completed, now_ms);
        Ok(verification)
    }

    /// Ends the session and revokes every active grant. Call it on any outside
    /// error, on abort or takeover, and with `Interrupted` for each open session
    /// found after a restart. Repeating it returns the original receipt.
    pub fn revoke_grants(&mut self, reason: SessionEnd, now_ms: u64) -> &RevocationReceipt {
        let session_id = &self.session_id;
        let grants = &mut self.grants;
        self.revocation.get_or_insert_with(|| {
            let mut revoked_grant_ids = Vec::new();
            for grant in grants.iter_mut().filter(|g| g.revoked_at_ms.is_none()) {
                grant.revoked_at_ms = Some(now_ms);
                revoked_grant_ids.push(grant.grant_id);
            }
            RevocationReceipt {
                session_id: session_id.clone(),
                reason,
                revoked_grant_ids,
                revoked_at_ms: now_ms,
            }
        })
    }

    fn check_open(&mut self, now_ms: u64) -> Result<(), AcceptanceError> {
        let end = if let Some(receipt) = &self.revocation {
            receipt.reason
        } else if !self.live {
            SessionEnd::Interrupted
        } else if now_ms >= self.deadline_ms {
            SessionEnd::TimedOut
        } else {
            return Ok(());
        };
        self.revoke_grants(end, now_ms);
        Err(AcceptanceError::Ended(end))
    }

    fn end_on_error<T>(
        &mut self,
        result: Result<T, AcceptanceError>,
        now_ms: u64,
    ) -> Result<T, AcceptanceError> {
        if result.is_err() {
            self.revoke_grants(SessionEnd::Failed, now_ms);
        }
        result
    }
}

// M12: verification against the approved decision

/// A criterion of the approved decision. A required one needs
/// [`AcceptanceEvidenceKind::RealInteractive`] evidence.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AcceptanceCriterion {
    pub id: String,
    pub required: bool,
}

/// The decision version currently in force.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ApprovedDecision {
    pub decision_id: String,
    pub version: u64,
    pub criteria: Vec<AcceptanceCriterion>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, thiserror::Error)]
#[serde(tag = "refusal", rename_all = "snake_case")]
pub enum VerificationRefusal {
    #[error("expected candidate {expected}, found {observed}")]
    StaleCandidate { expected: String, observed: String },
    #[error("decision version {current} is in force, found version {observed}")]
    SupersededDecision { current: u64, observed: u64 },
    #[error("expected decision {approved}, found {observed}")]
    DecisionMismatch { approved: String, observed: String },
    #[error("the evidence for {criterion_id} comes from another environment")]
    EnvironmentMismatch { criterion_id: String },
    #[error("the approved decision has no criterion {criterion_id}")]
    UnknownCriterion { criterion_id: String },
    #[error("the approved decision has blank or repeated criteria, or none that is required")]
    InvalidCriteria,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CriterionStatus {
    Satisfied {
        evidence_ref: String,
    },
    Failed {
        evidence_ref: String,
    },
    Blocked {
        evidence_ref: String,
    },
    /// Only simulated evidence passed.
    SyntheticOnly {
        evidence_ref: String,
    },
    Missing,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CriterionCoverage {
    pub criterion_id: String,
    pub required: bool,
    #[serde(flatten)]
    pub status: CriterionStatus,
}

/// Gates with their own evidence and owner.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MandatoryGate {
    IndependentReview,
    Ci,
}

/// The functional verdict of a Manager. It is not an approval to merge.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[must_use]
pub struct PlanVerification {
    pub candidate_sha: String,
    pub decision_id: String,
    pub decision_version: u64,
    /// Every required criterion is satisfied.
    pub satisfied: bool,
    pub coverage: Vec<CriterionCoverage>,
    /// Always `true`: acceptance never waives independent review or CI.
    pub preserves_mandatory_gates: bool,
    /// The gates that must still pass, whatever `satisfied` says.
    pub mandatory_gates: Vec<MandatoryGate>,
}

/// Judges `evidence` for `plan` against the decision and candidate in force.
/// Any evidence for another candidate, decision or environment refuses the whole
/// verification.
pub fn verify_against_decision(
    plan: &AcceptancePlan,
    decision: &ApprovedDecision,
    current_candidate_sha: &str,
    evidence: &[AcceptanceEvidence],
) -> Result<PlanVerification, VerificationRefusal> {
    plan.check_current(decision, current_candidate_sha)?;

    let mut ids = HashSet::new();
    let unique = decision
        .criteria
        .iter()
        .all(|c| !c.id.trim().is_empty() && ids.insert(c.id.as_str()));
    if !unique || !decision.criteria.iter().any(|c| c.required) {
        return Err(VerificationRefusal::InvalidCriteria);
    }

    let environment = plan.environment.preferred();
    for item in evidence {
        check_candidate(&plan.candidate_sha, &item.candidate_sha)?;
        check_decision(decision, &item.decision_id, item.decision_version)?;
        let criterion_id = item.criterion_id.clone();
        if Some(&item.environment) != environment.as_ref() {
            return Err(VerificationRefusal::EnvironmentMismatch { criterion_id });
        }
        if !ids.contains(item.criterion_id.as_str()) {
            return Err(VerificationRefusal::UnknownCriterion { criterion_id });
        }
    }

    let coverage: Vec<_> = decision
        .criteria
        .iter()
        .map(|criterion| CriterionCoverage {
            criterion_id: criterion.id.clone(),
            required: criterion.required,
            status: criterion_status(&criterion.id, evidence),
        })
        .collect();
    let satisfied = coverage
        .iter()
        .filter(|c| c.required)
        .all(|c| matches!(c.status, CriterionStatus::Satisfied { .. }));
    Ok(PlanVerification {
        candidate_sha: plan.candidate_sha.clone(),
        decision_id: decision.decision_id.clone(),
        decision_version: decision.version,
        satisfied,
        coverage,
        preserves_mandatory_gates: true,
        mandatory_gates: vec![MandatoryGate::IndependentReview, MandatoryGate::Ci],
    })
}

/// A failure of either kind stands, because a later pass on the same candidate
/// does not explain it away.
fn criterion_status(id: &str, evidence: &[AcceptanceEvidence]) -> CriterionStatus {
    use AcceptanceEvidenceKind::{RealInteractive, SyntheticFixture};
    use EvidenceResult::{Blocked, Failed, Passed};
    let find = |result, kinds: &[AcceptanceEvidenceKind]| {
        evidence
            .iter()
            .find(|e| e.criterion_id == id && e.result == result && kinds.contains(&e.kind))
            .map(|e| e.evidence_ref.clone())
    };
    let any = [RealInteractive, SyntheticFixture];
    if let Some(evidence_ref) = find(Failed, &any) {
        CriterionStatus::Failed { evidence_ref }
    } else if let Some(evidence_ref) = find(Passed, &[RealInteractive]) {
        CriterionStatus::Satisfied { evidence_ref }
    } else if let Some(evidence_ref) = find(Blocked, &any) {
        CriterionStatus::Blocked { evidence_ref }
    } else if let Some(evidence_ref) = find(Passed, &[SyntheticFixture]) {
        CriterionStatus::SyntheticOnly { evidence_ref }
    } else {
        CriterionStatus::Missing
    }
}

/// Only equal, full commit SHAs match; an abbreviated one is never exact.
fn check_candidate(expected: &str, observed: &str) -> Result<(), VerificationRefusal> {
    if expected == observed && is_full_oid(expected) {
        return Ok(());
    }
    Err(VerificationRefusal::StaleCandidate {
        expected: expected.to_owned(),
        observed: observed.to_owned(),
    })
}

fn check_decision(
    decision: &ApprovedDecision,
    id: &str,
    version: u64,
) -> Result<(), VerificationRefusal> {
    if decision.decision_id != id {
        return Err(VerificationRefusal::DecisionMismatch {
            approved: decision.decision_id.clone(),
            observed: id.to_owned(),
        });
    }
    if decision.version != version {
        return Err(VerificationRefusal::SupersededDecision {
            current: decision.version,
            observed: version,
        });
    }
    Ok(())
}

// M08: notification outbox

/// Ordered from least to most urgent.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationPriority {
    Normal,
    StageEndpoint,
    FaultPause,
    P0Immediate,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DeliveryState {
    Pending,
    /// Handed to a channel, with no answer recorded yet.
    InFlight,
    Acknowledged {
        at_ms: u64,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct OutboxEntry {
    pub sequence: u64,
    /// Stable across redelivery, so a receiver can drop repeats.
    pub dedup_key: String,
    pub priority: NotificationPriority,
    pub metadata: NotificationMetadata,
    pub attempts: u32,
    pub delivery: DeliveryState,
}

/// Records that a channel accepted a notification.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DeliveryReceipt {
    pub sequence: u64,
    pub dedup_key: String,
    pub attempts: u32,
    pub acknowledged_at_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Enqueued {
    pub sequence: u64,
    /// The event was already in the outbox and nothing was added.
    pub duplicate: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum OutboxError {
    #[error("the notification has no dedup key")]
    MissingKey,
    #[error("dedup key {0} already names a different notification")]
    KeyConflict(String),
    #[error("no notification has sequence {0}")]
    UnknownSequence(u64),
    #[error("notification {0} is already acknowledged")]
    AlreadyAcknowledged(u64),
    #[error("the outbox has no sequence numbers left")]
    SequenceExhausted,
    #[error("the stored outbox has repeated keys or out-of-order sequences")]
    Corrupt,
}

/// An acceptance or stage alert in the form [`crate::notify`] delivers: an event
/// in the change log. From there the existing dispatcher owns retry, position
/// and failure records for each channel.
///
/// The alert asks the user to look at its ticket, so it wakes the phone like any
/// ticket that waits for the user. It does not change the ticket itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DurableAlert {
    ticket_id: String,
    dedup_key: String,
    priority: NotificationPriority,
}

impl DurableAlert {
    pub fn new(
        ticket_id: impl Into<String>,
        dedup_key: impl Into<String>,
        priority: NotificationPriority,
    ) -> Result<Self, OutboxError> {
        let (ticket_id, dedup_key) = (ticket_id.into(), dedup_key.into());
        if dedup_key.trim().is_empty() {
            return Err(OutboxError::MissingKey);
        }
        Ok(Self {
            ticket_id,
            dedup_key,
            priority,
        })
    }

    /// The result of a Manager acceptance. An unsatisfied one gets its own key,
    /// so it cannot hide a later satisfied one.
    pub fn from_verification(
        ticket_id: impl Into<String>,
        verification: &PlanVerification,
    ) -> Result<Self, OutboxError> {
        let v = verification;
        let result = if v.satisfied { "" } else { ":unsatisfied" };
        let key = format!(
            "manager_acceptance:{}:{}:{}{result}",
            v.decision_id, v.decision_version, v.candidate_sha
        );
        Self::new(ticket_id, key, NotificationPriority::Normal)
    }

    pub fn stage_endpoint(
        ticket_id: impl Into<String>,
        stage_id: &str,
        end_sha: &str,
    ) -> Result<Self, OutboxError> {
        let key = format!("stage_endpoint:{stage_id}:{end_sha}");
        Self::new(ticket_id, key, NotificationPriority::StageEndpoint)
    }

    /// Moves an entry of an old outbox over. `None` if it was acknowledged.
    pub fn from_outbox_entry(ticket_id: impl Into<String>, entry: &OutboxEntry) -> Option<Self> {
        if matches!(entry.delivery, DeliveryState::Acknowledged { .. }) {
            return None;
        }
        Self::new(ticket_id, entry.dedup_key.as_str(), entry.priority).ok()
    }

    fn payload(&self) -> serde_json::Value {
        // `status` selects the wakeup in `classify_attention_change`.
        serde_json::json!({
            "status": "blocked_on_user",
            "alert": {"dedup_key": self.dedup_key, "priority": self.priority},
        })
    }

    /// What the dispatcher will send, without the key it adds.
    pub fn metadata(&self) -> Option<NotificationMetadata> {
        classify_attention_change("ticket", &self.ticket_id, &self.payload())
    }

    /// Queues the alert for durable delivery. A replay returns the first
    /// sequence for as long as the change log keeps that event.
    pub fn journal(&self, store: &Store) -> polyclave_store::Result<Enqueued> {
        let alert = self.clone();
        store.write(move |db| {
            let known: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM tickets WHERE id=?1)",
                [&alert.ticket_id],
                |r| r.get(0),
            )?;
            if !known {
                return Err(polyclave_store::Error::NotFound);
            }
            let earlier: Option<u64> = db.query_row(
                "SELECT MIN(seq) FROM change_log WHERE topic='ticket' AND entity_id=?1
                    AND json_extract(payload_json,'$.alert.dedup_key')=?2",
                [&alert.ticket_id, &alert.dedup_key],
                |r| r.get(0),
            )?;
            if let Some(sequence) = earlier {
                return Ok(Enqueued {
                    sequence,
                    duplicate: true,
                });
            }
            let seq =
                Store::append_change(db, ChangeTopic::Ticket, &alert.ticket_id, &alert.payload())?;
            Ok(Enqueued {
                sequence: seq.unsigned_abs(),
                duplicate: false,
            })
        })
    }
}

/// Superseded by [`DurableAlert`]: do not deliver from here. Its delivery steps
/// are `#[deprecated]`; the type itself is not, because the daemon still echoes
/// it in `hub_api/stage2.rs` and builds with warnings denied.
///
/// Notifications and their delivery progress. Persist the serialized outbox
/// after each change, before acting on it. Delivery is at least once.
/// Acknowledged entries are kept so that a replayed event stays a duplicate.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "OutboxRecord")]
pub struct NotificationOutbox {
    last_sequence: u64,
    entries: Vec<OutboxEntry>,
}

/// The stored form, checked before use.
#[derive(Deserialize)]
struct OutboxRecord {
    last_sequence: u64,
    entries: Vec<OutboxEntry>,
}

impl TryFrom<OutboxRecord> for NotificationOutbox {
    type Error = OutboxError;

    fn try_from(record: OutboxRecord) -> Result<Self, OutboxError> {
        let mut keys = HashSet::new();
        let mut previous = 0;
        for entry in &record.entries {
            if entry.sequence <= previous || !keys.insert(entry.dedup_key.as_str()) {
                return Err(OutboxError::Corrupt);
            }
            previous = entry.sequence;
        }
        if previous > record.last_sequence {
            return Err(OutboxError::Corrupt);
        }
        Ok(Self {
            last_sequence: record.last_sequence,
            entries: record.entries,
        })
    }
}

impl NotificationOutbox {
    pub fn entries(&self) -> &[OutboxEntry] {
        &self.entries
    }

    /// Adds an event once. Replaying it returns the original sequence; reusing
    /// its key for different content is an error, so no event is lost silently.
    pub fn enqueue(
        &mut self,
        dedup_key: impl Into<String>,
        priority: NotificationPriority,
        metadata: NotificationMetadata,
    ) -> Result<Enqueued, OutboxError> {
        let dedup_key = dedup_key.into();
        if dedup_key.trim().is_empty() {
            return Err(OutboxError::MissingKey);
        }
        let metadata = NotificationMetadata {
            key: metadata.key,
            ..NotificationMetadata::sanitized(
                metadata.topic,
                metadata.entity_id,
                metadata.title,
                metadata.attention_count,
            )
        };
        if let Some(existing) = self.entries.iter().find(|e| e.dedup_key == dedup_key) {
            if existing.priority != priority || existing.metadata != metadata {
                return Err(OutboxError::KeyConflict(dedup_key));
            }
            return Ok(Enqueued {
                sequence: existing.sequence,
                duplicate: true,
            });
        }
        let sequence = self
            .last_sequence
            .checked_add(1)
            .ok_or(OutboxError::SequenceExhausted)?;
        self.last_sequence = sequence;
        self.entries.push(OutboxEntry {
            sequence,
            dedup_key,
            priority,
            metadata,
            attempts: 0,
            delivery: DeliveryState::Pending,
        });
        Ok(Enqueued {
            sequence,
            duplicate: false,
        })
    }

    /// Records that a send is starting. Persist this before sending.
    #[deprecated(note = "use crate::notify durable delivery instead")]
    pub fn mark_in_flight(&mut self, sequence: u64) -> Result<(), OutboxError> {
        let entry = self.unacknowledged(sequence)?;
        entry.attempts = entry.attempts.saturating_add(1);
        entry.delivery = DeliveryState::InFlight;
        Ok(())
    }

    /// Returns a notification whose send failed to the queue.
    #[deprecated(note = "use crate::notify durable delivery instead")]
    pub fn mark_failed(&mut self, sequence: u64) -> Result<(), OutboxError> {
        self.unacknowledged(sequence)?.delivery = DeliveryState::Pending;
        Ok(())
    }

    /// Records that a channel accepted the notification. A repeated
    /// acknowledgement returns the first receipt.
    #[deprecated(note = "use crate::notify durable delivery instead")]
    pub fn acknowledge(
        &mut self,
        sequence: u64,
        now_ms: u64,
    ) -> Result<DeliveryReceipt, OutboxError> {
        let entry = self.entry_mut(sequence)?;
        let at_ms = match entry.delivery {
            DeliveryState::Acknowledged { at_ms } => at_ms,
            DeliveryState::Pending | DeliveryState::InFlight => now_ms,
        };
        entry.delivery = DeliveryState::Acknowledged { at_ms };
        Ok(DeliveryReceipt {
            sequence,
            dedup_key: entry.dedup_key.clone(),
            attempts: entry.attempts,
            acknowledged_at_ms: at_ms,
        })
    }

    /// Everything not acknowledged, most urgent first, then oldest first. This
    /// includes in-flight entries, so call it after an interruption, when no
    /// send is still running.
    pub fn pending_for_redelivery(&self) -> Vec<&OutboxEntry> {
        let mut pending: Vec<_> = self
            .entries
            .iter()
            .filter(|e| !matches!(e.delivery, DeliveryState::Acknowledged { .. }))
            .collect();
        pending.sort_by_key(|e| (std::cmp::Reverse(e.priority), e.sequence));
        pending
    }

    fn entry_mut(&mut self, sequence: u64) -> Result<&mut OutboxEntry, OutboxError> {
        self.entries
            .iter_mut()
            .find(|e| e.sequence == sequence)
            .ok_or(OutboxError::UnknownSequence(sequence))
    }

    fn unacknowledged(&mut self, sequence: u64) -> Result<&mut OutboxEntry, OutboxError> {
        let entry = self.entry_mut(sequence)?;
        if matches!(entry.delivery, DeliveryState::Acknowledged { .. }) {
            return Err(OutboxError::AlreadyAcknowledged(sequence));
        }
        Ok(entry)
    }
}
