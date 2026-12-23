//! D28 §8 independent stage review: one read-only flagship seat judges the
//! combined result of a stage.
//!
//! The engine holds state and applies rules. It starts no model, runs no check
//! and writes nothing. The host supplies facts, forwards the reviewer's
//! statements and persists [`StageReviewSession`] so a restart keeps the budget
//! and the recorded verdicts. The serialized session contains sealed opinions:
//! give the reviewer only [`StageReviewSession::blind_packet`] and
//! [`StageReviewSession::open_reconciliation`].

use crate::pr_gate::is_full_oid;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

type Result<T> = std::result::Result<T, StageReviewError>;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum StageReviewError {
    #[error("the model identity of the {0} is unknown; ask the Hub to confirm it")]
    UnknownModelIdentity(&'static str),
    #[error("the requested stage reviewer {model} is not available ({availability:?}); ask the user to wait or choose another model")]
    RequestedModelUnavailable {
        model: String,
        availability: ModelAvailability,
    },
    #[error("the requested stage reviewer {0} is not a flagship model")]
    NotFlagship(String),
    #[error("the requested stage reviewer {model} is the Hub's own model; choose one of {alternatives:?}")]
    SameModelAsHub {
        model: String,
        alternatives: Vec<String>,
    },
    #[error("the review session runs {actual}, but {expected} was selected")]
    ReviewerModelMismatch { expected: String, actual: String },
    #[error("a stage review needs a new session; {0} was already used in this stage")]
    SessionNotFresh(String),
    #[error("review session {0} is not the current one; its statement is not recorded")]
    SessionNotCurrent(String),
    #[error("a stage reviewer is read-only and may not perform {0:?}")]
    ActionRefused(StageReviewAction),
    #[error("the stage review input is invalid: {0}")]
    InvalidInput(String),
    #[error("the milestone review already covers every checklist item")]
    NothingToReview,
    #[error("the milestone review does not cover {0:?}")]
    CoverageIncomplete(Vec<String>),
    #[error("the blind initial verdict is not saved yet; items without one: {missing:?}")]
    BlindInitialIncomplete { missing: Vec<String> },
    #[error("this step is not allowed in the {0:?} phase")]
    WrongPhase(StageReviewPhase),
    #[error("checklist item {0} is not scheduled in this review round")]
    ItemNotScheduled(String),
    #[error("the initial verdict for {0} is already recorded and cannot be replaced")]
    InitialVerdictExists(String),
    #[error("a changed verdict needs a different opinion and a change reason")]
    ChangeReasonRequired,
    #[error("open the Hub summary and prior opinions first")]
    ReconciliationNotOpened,
    #[error("the stage is paused until the user decides on a P0 finding")]
    PausedForUser,
    #[error("the stage review budget is exhausted")]
    BudgetExhausted,
}

fn invalid(message: impl Into<String>) -> StageReviewError {
    StageReviewError::InvalidInput(message.into())
}

fn require_text(value: &str, name: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(invalid(format!("{name} is empty")));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Reviewer selection
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelAvailability {
    Available,
    Exhausted,
    Unavailable,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReviewerCandidate {
    pub model: String,
    pub flagship: bool,
    pub availability: ModelAvailability,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageRole {
    Worker,
    TaskReviewer,
    Manager,
}

/// One earlier session of the stage, with the role and model it really had.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageParticipation {
    pub role: StageRole,
    pub model: String,
    pub session_id: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageHub {
    pub model: String,
    pub session_id: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageReviewAction {
    ReadMaterial,
    ReadSource,
    RecordOpinion,
    ModifyCode,
    ApproveOwnChange,
    DispatchRun,
    Merge,
}

/// The selected seat, created by [`select_stage_reviewer`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReviewSeat {
    model: String,
    same_model_limitation_warning: bool,
    prior_participation: Vec<StageParticipation>,
    /// Every session already used in this stage, whatever model it ran.
    used_sessions: BTreeSet<String>,
    hub: StageHub,
}

impl StageReviewSeat {
    pub fn model(&self) -> &str {
        &self.model
    }

    /// True when the reviewer runs the Hub's own model. Show this to the user.
    pub fn same_model_limitation_warning(&self) -> bool {
        self.same_model_limitation_warning
    }

    /// Earlier work of the same model in this stage. It does not disqualify.
    pub fn prior_participation(&self) -> &[StageParticipation] {
        &self.prior_participation
    }

    pub fn authorize(&self, action: StageReviewAction) -> Result<()> {
        match action {
            StageReviewAction::ReadMaterial
            | StageReviewAction::ReadSource
            | StageReviewAction::RecordOpinion => Ok(()),
            StageReviewAction::ModifyCode
            | StageReviewAction::ApproveOwnChange
            | StageReviewAction::DispatchRun
            | StageReviewAction::Merge => Err(StageReviewError::ActionRefused(action)),
        }
    }

    /// Bind the seat to a session. `actual_model` is what the provider reports,
    /// so a silent substitution is refused here.
    pub fn open_session(&self, session_id: &str, actual_model: &str) -> Result<StageReviewer> {
        require_text(session_id, "the review session ID")?;
        if !actual_model.trim().eq_ignore_ascii_case(&self.model) {
            return Err(StageReviewError::ReviewerModelMismatch {
                expected: self.model.clone(),
                actual: actual_model.to_owned(),
            });
        }
        if session_id == self.hub.session_id || self.used_sessions.contains(session_id) {
            return Err(StageReviewError::SessionNotFresh(session_id.to_owned()));
        }
        Ok(StageReviewer {
            seat: self.clone(),
            session_id: session_id.to_owned(),
        })
    }
}

/// A seat bound to a new session of the selected model.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReviewer {
    seat: StageReviewSeat,
    session_id: String,
}

impl StageReviewer {
    pub fn seat(&self) -> &StageReviewSeat {
        &self.seat
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }
}

/// The model without provider prefix and reasoning effort, so one model at two
/// efforts does not count as two models. `None` when the name is empty.
fn model_identity(model: &str) -> Option<String> {
    const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
    let name = model.rsplit('/').next()?.to_ascii_lowercase();
    let mut words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|w| !w.is_empty())
        .collect();
    while words.len() > 1 && words.last().is_some_and(|w| EFFORTS.contains(w)) {
        words.pop();
    }
    (!words.is_empty()).then(|| words.join("-"))
}

/// Check the model the user designated. Never picks another one instead.
pub fn select_stage_reviewer(
    hub: &StageHub,
    requested_model: &str,
    roster: &[ReviewerCandidate],
    participation: &[StageParticipation],
) -> Result<StageReviewSeat> {
    let hub_identity =
        model_identity(&hub.model).ok_or(StageReviewError::UnknownModelIdentity("Hub"))?;
    let requested = requested_model.trim();
    let identity =
        model_identity(requested).ok_or(StageReviewError::UnknownModelIdentity("reviewer"))?;

    // One model may be listed once per account; any available entry will do.
    let entries = || {
        roster
            .iter()
            .filter(|c| c.model.trim().eq_ignore_ascii_case(requested))
    };
    let Some(candidate) = entries().find(|c| c.availability == ModelAvailability::Available) else {
        return Err(StageReviewError::RequestedModelUnavailable {
            model: requested.to_owned(),
            availability: entries()
                .next()
                .map_or(ModelAvailability::Unavailable, |c| c.availability),
        });
    };

    let same_model = identity == hub_identity;
    if same_model {
        // Only a model that could take the seat blocks the fallback.
        let alternatives: Vec<String> = roster
            .iter()
            .filter(|c| c.flagship && c.availability == ModelAvailability::Available)
            .filter(|c| model_identity(&c.model).is_some_and(|i| i != hub_identity))
            .map(|c| c.model.clone())
            .collect();
        if !alternatives.is_empty() {
            return Err(StageReviewError::SameModelAsHub {
                model: requested.to_owned(),
                alternatives,
            });
        }
    } else if !candidate.flagship {
        return Err(StageReviewError::NotFlagship(requested.to_owned()));
    }

    Ok(StageReviewSeat {
        model: requested.to_owned(),
        same_model_limitation_warning: same_model,
        prior_participation: participation
            .iter()
            .filter(|p| model_identity(&p.model).as_deref() == Some(identity.as_str()))
            .cloned()
            .collect(),
        used_sessions: participation.iter().map(|p| p.session_id.clone()).collect(),
        hub: hub.clone(),
    })
}

// ---------------------------------------------------------------------------
// Stage material
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecklistDimension {
    DesignConformance,
    FunctionalCompleteness,
    CrossTaskIntegration,
    RealPathVerification,
    ExceptionAndRecovery,
    CodeHealth,
    DeliveryConsistency,
}

impl ChecklistDimension {
    pub const ALL: [Self; 7] = [
        Self::DesignConformance,
        Self::FunctionalCompleteness,
        Self::CrossTaskIntegration,
        Self::RealPathVerification,
        Self::ExceptionAndRecovery,
        Self::CodeHealth,
        Self::DeliveryConsistency,
    ];
}

/// Host evidence a mandatory item needs besides the reviewer's opinion.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequiredEvidence {
    /// A passed host check; a fixture is enough.
    HostCheck,
    /// A passed run of the real path; a fixture is not enough.
    RealPath,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ChecklistItem {
    pub id: String,
    pub dimension: ChecklistDimension,
    pub requirement: String,
    pub mandatory: bool,
    pub required_evidence: Option<RequiredEvidence>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ApprovedGoal {
    pub id: String,
    pub text: String,
    /// The approval, followed by any approved changes.
    pub approval_refs: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TicketMapping {
    pub ticket_id: String,
    pub head_sha: String,
    /// The combined commit through which the ticket landed.
    pub combined_sha: String,
}

/// How much of the claim the evidence covers, as judged by the host.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClass {
    Real,
    Fixture,
    Partial,
    Unverified,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatus {
    Passed,
    Failed,
    /// Timed out, skipped, truncated or otherwise without a result.
    Incomplete,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    TestRun,
    Observation,
    /// The complete project gate. It covers the stage, not single items.
    FullGate,
}

/// One objective host record. It must never carry anyone's opinion.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HostEvidence {
    pub id: String,
    pub kind: EvidenceKind,
    /// Items the record supports. Empty for [`EvidenceKind::FullGate`].
    pub item_ids: Vec<String>,
    pub class: EvidenceClass,
    pub status: EvidenceStatus,
    pub sha: String,
    pub platform: String,
    pub source_ref: String,
    /// `None` when unknown. Test runs and gates need a positive count to pass.
    pub tests_executed: Option<u64>,
    /// Why a record of another SHA still applies. Never accepted for the gate.
    pub reuse_reason: Option<String>,
}

impl HostEvidence {
    fn passed(&self) -> bool {
        self.status == EvidenceStatus::Passed
            && (self.kind == EvidenceKind::Observation
                || self.tests_executed.is_some_and(|n| n > 0))
    }

    fn applies_to(&self, end_sha: &str) -> bool {
        self.sha == end_sha
            || (self.kind != EvidenceKind::FullGate
                && self
                    .reuse_reason
                    .as_deref()
                    .is_some_and(|r| !r.trim().is_empty()))
    }

    fn satisfies(&self, required: RequiredEvidence, end_sha: &str) -> bool {
        self.passed()
            && self.applies_to(end_sha)
            && match required {
                RequiredEvidence::RealPath => self.class == EvidenceClass::Real,
                RequiredEvidence::HostCheck => {
                    matches!(self.class, EvidenceClass::Real | EvidenceClass::Fixture)
                }
            }
    }
}

/// The facts the host fixed for the stage.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageMaterial {
    pub stage_id: String,
    pub goals: Vec<ApprovedGoal>,
    pub checklist: Vec<ChecklistItem>,
    pub start_sha: String,
    pub end_sha: String,
    pub tickets: Vec<TicketMapping>,
    pub evidence: Vec<HostEvidence>,
}

impl StageMaterial {
    fn validate(&self) -> Result<()> {
        require_text(&self.stage_id, "the stage ID")?;
        if self.goals.is_empty() {
            return Err(invalid("there are no approved goals"));
        }
        for goal in &self.goals {
            require_text(&goal.id, "a goal ID")?;
            require_text(&goal.text, "a goal")?;
            if goal.approval_refs.is_empty() {
                return Err(invalid(format!("goal {} has no approval", goal.id)));
            }
        }
        if !is_full_oid(&self.start_sha) {
            return Err(invalid("the stage start is not a full commit SHA"));
        }
        validate_combination(&self.start_sha, &self.end_sha, &self.tickets)?;

        let mut ids = HashSet::new();
        for item in &self.checklist {
            require_text(&item.id, "a checklist item ID")?;
            require_text(&item.requirement, "a checklist requirement")?;
            if !ids.insert(item.id.as_str()) {
                return Err(invalid(format!("checklist item {} is repeated", item.id)));
            }
        }
        for dimension in ChecklistDimension::ALL {
            if !self.checklist.iter().any(|i| i.dimension == dimension) {
                return Err(invalid(format!("the checklist has no {dimension:?} item")));
            }
        }
        self.validate_evidence(&self.evidence)
    }

    fn validate_evidence(&self, evidence: &[HostEvidence]) -> Result<()> {
        let mut ids = HashSet::new();
        for record in evidence {
            require_text(&record.id, "an evidence ID")?;
            require_text(&record.source_ref, "an evidence source")?;
            if !ids.insert(record.id.as_str()) {
                return Err(invalid(format!("evidence {} is repeated", record.id)));
            }
            if !is_full_oid(&record.sha) {
                return Err(invalid(format!("evidence {} has no full SHA", record.id)));
            }
            if (record.kind == EvidenceKind::FullGate) != record.item_ids.is_empty() {
                return Err(invalid(format!(
                    "evidence {} must name items, unless it is the full gate",
                    record.id
                )));
            }
            if let Some(id) = record.item_ids.iter().find(|id| self.item(id).is_none()) {
                return Err(invalid(format!(
                    "evidence {} names unknown checklist item {id}",
                    record.id
                )));
            }
        }
        Ok(())
    }

    fn item(&self, id: &str) -> Option<&ChecklistItem> {
        self.checklist.iter().find(|i| i.id == id)
    }

    fn evidence_for<'a>(&'a self, item_id: &'a str) -> impl Iterator<Item = &'a HostEvidence> {
        self.evidence
            .iter()
            .filter(move |e| e.item_ids.iter().any(|id| id == item_id))
    }

    fn full_gate(&self) -> impl Iterator<Item = &HostEvidence> {
        self.evidence
            .iter()
            .filter(|e| e.kind == EvidenceKind::FullGate)
    }

    /// Facts about the `scheduled` items, without anyone's opinion.
    fn blind_packet(&self, scheduled: &BTreeSet<String>) -> BlindPacket {
        BlindPacket {
            stage_id: self.stage_id.clone(),
            goals: self.goals.clone(),
            start_sha: self.start_sha.clone(),
            end_sha: self.end_sha.clone(),
            tickets: self.tickets.clone(),
            items: self
                .checklist
                .iter()
                .filter(|i| scheduled.contains(&i.id))
                .map(|item| BlindItem {
                    item: item.clone(),
                    evidence_class: self.item_class(&item.id),
                    evidence: self.evidence_for(&item.id).cloned().collect(),
                })
                .collect(),
            full_gate: self.full_gate().cloned().collect(),
        }
    }

    /// The strongest class with a passed, applicable record.
    fn item_class(&self, item_id: &str) -> EvidenceClass {
        [
            EvidenceClass::Real,
            EvidenceClass::Fixture,
            EvidenceClass::Partial,
        ]
        .into_iter()
        .find(|class| {
            self.evidence_for(item_id)
                .any(|e| e.class == *class && e.passed() && e.applies_to(&self.end_sha))
        })
        .unwrap_or(EvidenceClass::Unverified)
    }

    /// Citations must exist, and host evidence must belong to the item.
    fn check_citations(&self, item_id: &str, citations: &[EvidenceCitation]) -> Result<()> {
        if citations.is_empty() {
            return Err(invalid(format!("{item_id} has no evidence citation")));
        }
        for citation in citations {
            match citation {
                EvidenceCitation::Source { path, .. } => require_text(path, "a cited path")?,
                EvidenceCitation::HostEvidence { evidence_id } => {
                    let known = self
                        .evidence_for(item_id)
                        .chain(self.full_gate())
                        .any(|e| e.id == *evidence_id);
                    if !known {
                        return Err(invalid(format!(
                            "{item_id} cites evidence {evidence_id}, which does not cover it"
                        )));
                    }
                }
            }
        }
        Ok(())
    }

    fn check_verdict(&self, item_id: &str, verdict: &ItemVerdict) -> Result<()> {
        require_text(&verdict.rationale, "the verdict rationale")?;
        self.check_citations(item_id, &verdict.citations)
    }

    fn check_finding(&self, finding: &NewFinding) -> Result<()> {
        require_text(&finding.id, "a finding ID")?;
        require_text(&finding.summary, "a finding summary")?;
        if self.item(&finding.item_id).is_none() {
            return Err(invalid(format!(
                "finding {} names an unknown checklist item",
                finding.id
            )));
        }
        match &finding.class {
            FindingClass::P2 {
                responsible_feature,
                review_point,
            } => {
                require_text(responsible_feature, "the feature responsible for a P2")?;
                require_text(review_point, "the review point of a P2")?;
            }
            FindingClass::EvidenceGap { smallest_next_step } => {
                require_text(smallest_next_step, "the next step of an evidence gap")?;
                // What is missing cannot always be cited.
                if finding.citations.is_empty() {
                    return Ok(());
                }
            }
            FindingClass::P0 | FindingClass::P1 | FindingClass::P3 => {}
        }
        self.check_citations(&finding.item_id, &finding.citations)
    }
}

fn validate_combination(start: &str, end: &str, tickets: &[TicketMapping]) -> Result<()> {
    if !is_full_oid(end) || start == end {
        return Err(invalid("the stage end is not a new full commit SHA"));
    }
    if tickets.is_empty() {
        return Err(invalid("there is no ticket mapping"));
    }
    let mut ids = HashSet::new();
    for ticket in tickets {
        require_text(&ticket.ticket_id, "a ticket ID")?;
        if !ids.insert(ticket.ticket_id.as_str()) {
            return Err(invalid(format!("ticket {} is repeated", ticket.ticket_id)));
        }
        if !is_full_oid(&ticket.head_sha) || !is_full_oid(&ticket.combined_sha) {
            return Err(invalid(format!(
                "ticket {} has no full SHAs",
                ticket.ticket_id
            )));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Opinions and findings
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EvidenceCitation {
    HostEvidence {
        evidence_id: String,
    },
    /// A location in the reviewed commit.
    Source {
        path: String,
        line: u32,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Opinion {
    Pass,
    Fail,
    InsufficientEvidence,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ItemVerdict {
    pub opinion: Opinion,
    pub rationale: String,
    pub citations: Vec<EvidenceCitation>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct VerdictRevision {
    pub verdict: ItemVerdict,
    pub change_reason: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewSource {
    StageReviewer { session_id: String, model: String },
    MilestoneManager { manager: String, model: String },
}

/// One reviewer's judgement of one item. `initial` never changes.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ItemReview {
    pub item_id: String,
    pub source: ReviewSource,
    pub end_sha: String,
    pub initial: ItemVerdict,
    pub revisions: Vec<VerdictRevision>,
}

impl ItemReview {
    pub fn current(&self) -> &ItemVerdict {
        self.revisions.last().map_or(&self.initial, |r| &r.verdict)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "class", rename_all = "snake_case")]
pub enum FindingClass {
    /// Safety, data loss or overreach: pause now and notify the user.
    P0,
    /// Core gap or broken combination: blocks the stage.
    P1,
    /// Not blocking; handled with the named feature at the named point.
    P2 {
        responsible_feature: String,
        review_point: String,
    },
    /// Improvement for the §7 code health review.
    P3,
    /// Something could not be judged. Blocks when the item is mandatory.
    EvidenceGap { smallest_next_step: String },
}

/// What the host must do with a finding, decided by its class.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingAction {
    PauseAndNotifyUser,
    ReworkWithinBudget,
    TrackWithFeature,
    CodeHealthReview,
    CompleteEvidence,
}

impl FindingClass {
    pub fn action(&self) -> FindingAction {
        match self {
            Self::P0 => FindingAction::PauseAndNotifyUser,
            Self::P1 => FindingAction::ReworkWithinBudget,
            Self::P2 { .. } => FindingAction::TrackWithFeature,
            Self::P3 => FindingAction::CodeHealthReview,
            Self::EvidenceGap { .. } => FindingAction::CompleteEvidence,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonAudience {
    Worker,
    Reviewer,
    Scheduling,
}

/// A check a program could run instead of a reminder in a prompt.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DeterministicCheck {
    pub trigger: String,
    pub counterexample: String,
    pub expected_result: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReusableLesson {
    pub audience: LessonAudience,
    pub applies_when: String,
    pub recommendation: String,
    pub deterministic_check: Option<DeterministicCheck>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct NewFinding {
    pub id: String,
    pub item_id: String,
    pub class: FindingClass,
    pub summary: String,
    pub citations: Vec<EvidenceCitation>,
    /// Set when the finding is worth reusing beyond this stage.
    pub lesson: Option<ReusableLesson>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionKind {
    /// Verified as repaired in a later combination, or a gap now closed.
    Fixed,
    /// The finding was wrong.
    Withdrawn,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FindingResolution {
    pub kind: ResolutionKind,
    pub reason: String,
    pub citations: Vec<EvidenceCitation>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageFinding {
    pub finding: NewFinding,
    /// The combination the finding was made on.
    pub end_sha: String,
    /// `None` while the finding is open.
    pub resolution: Option<FindingResolution>,
}

// ---------------------------------------------------------------------------
// Milestone deduplication
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MilestoneItemReview {
    /// The item as the Manager saw it; a changed requirement is not covered.
    pub item: ChecklistItem,
    pub manager: String,
    pub model: String,
    /// `None` when no independent verdict was saved before discussion.
    pub blind_initial: Option<ItemVerdict>,
    pub revisions: Vec<VerdictRevision>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MilestoneReview {
    pub stage_id: String,
    pub start_sha: String,
    pub end_sha: String,
    pub reviews: Vec<MilestoneItemReview>,
    pub findings: Vec<NewFinding>,
}

/// The part of a [`StageReviewPlan`] that is safe to show before the blind
/// initial verdicts are saved.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BlindStageReviewPlan {
    /// False when no item is left for a stage reviewer.
    pub required: bool,
    pub packet: BlindPacket,
}

/// Which items the stage seat must judge, and what the milestone settled.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageReviewPlan {
    material: StageMaterial,
    scheduled: BTreeSet<String>,
    covered: Vec<ItemReview>,
    findings: Vec<StageFinding>,
    milestone_scope_mismatch: bool,
}

impl StageReviewPlan {
    pub fn scheduled_items(&self) -> &BTreeSet<String> {
        &self.scheduled
    }

    /// Everything the stage reviewer may see before the blind initial verdicts
    /// are saved. It carries no opinion, and not even a hint that one exists.
    pub fn blind_initial_view(&self) -> BlindStageReviewPlan {
        BlindStageReviewPlan {
            required: self.needs_stage_reviewer(),
            packet: self.material.blind_packet(&self.scheduled),
        }
    }

    /// The covered milestone opinions, only once `session`, started from this
    /// plan, has saved its blind initial verdicts.
    pub fn reconciliation_opinions(&self, session: &StageReviewSession) -> Result<&[ItemReview]> {
        let (own, reviewed) = (&self.material, &session.material);
        if own.stage_id != reviewed.stage_id
            || own.start_sha != reviewed.start_sha
            || own.end_sha != reviewed.end_sha
            || self.scheduled != session.scheduled
        {
            return Err(invalid("the review session belongs to another plan"));
        }
        match session.phase {
            StageReviewPhase::BlindInitial => Err(StageReviewError::BlindInitialIncomplete {
                missing: session.missing_initial(),
            }),
            StageReviewPhase::Reconciliation | StageReviewPhase::Finalized => Ok(&self.covered),
            phase => Err(StageReviewError::WrongPhase(phase)),
        }
    }

    /// Milestone verdicts taken over, each with its blind initial verdict. For
    /// the host only: a reviewer gets them from [`Self::reconciliation_opinions`].
    pub fn covered_reviews(&self) -> &[ItemReview] {
        &self.covered
    }

    pub fn needs_stage_reviewer(&self) -> bool {
        !self.scheduled.is_empty()
    }

    /// True when a milestone review was given but looked at another scope.
    pub fn milestone_scope_mismatch(&self) -> bool {
        self.milestone_scope_mismatch
    }
}

/// Schedule only the items that `milestone` did not independently judge on the
/// same stage and SHAs.
pub fn plan_stage_review(
    material: StageMaterial,
    milestone: Option<&MilestoneReview>,
) -> Result<StageReviewPlan> {
    material.validate()?;
    let matching = milestone.filter(|m| {
        m.stage_id == material.stage_id
            && m.start_sha == material.start_sha
            && m.end_sha == material.end_sha
    });
    let mut covered = Vec::new();
    let mut findings: Vec<StageFinding> = Vec::new();
    if let Some(milestone) = matching {
        for review in &milestone.reviews {
            let Some(initial) = &review.blind_initial else {
                continue;
            };
            let id = &review.item.id;
            let usable = material.item(id) == Some(&review.item)
                && material.check_verdict(id, initial).is_ok()
                && review.revisions.iter().all(|r| {
                    !r.change_reason.trim().is_empty()
                        && material.check_verdict(id, &r.verdict).is_ok()
                });
            if usable {
                covered.push(ItemReview {
                    item_id: id.clone(),
                    source: ReviewSource::MilestoneManager {
                        manager: review.manager.clone(),
                        model: review.model.clone(),
                    },
                    end_sha: material.end_sha.clone(),
                    initial: initial.clone(),
                    revisions: review.revisions.clone(),
                });
            }
        }
        // A finding stays open even when its item is scheduled again.
        for finding in &milestone.findings {
            material.check_finding(finding)?;
            if findings.iter().any(|f| f.finding.id == finding.id) {
                return Err(invalid(format!("finding {} is repeated", finding.id)));
            }
            findings.push(StageFinding {
                finding: finding.clone(),
                end_sha: material.end_sha.clone(),
                resolution: None,
            });
        }
    }
    let scheduled = material
        .checklist
        .iter()
        .map(|i| &i.id)
        .filter(|id| !covered.iter().any(|r| r.item_id == **id))
        .cloned()
        .collect();
    Ok(StageReviewPlan {
        milestone_scope_mismatch: milestone.is_some() && matching.is_none(),
        material,
        scheduled,
        covered,
        findings,
    })
}

// ---------------------------------------------------------------------------
// Review session
// ---------------------------------------------------------------------------

/// D19 allowance for one stage. The used counts persist with the session.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReviewBudget {
    pub full_limit: u32,
    pub incremental_limit: u32,
    pub full_used: u32,
    pub incremental_used: u32,
}

impl Default for StageReviewBudget {
    fn default() -> Self {
        Self {
            full_limit: 1,
            incremental_limit: 2,
            full_used: 0,
            incremental_used: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageReviewPhase {
    BlindInitial,
    Reconciliation,
    Finalized,
    /// Rework or new evidence arrived; the re-review has not started.
    AwaitingRereview,
    /// The budget is used up. Only the Hub and the user can decide what next.
    Halted,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PriorOpinion {
    pub author: String,
    pub text: String,
}

/// Withheld from the reviewer until the blind initial verdict is saved.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct SealedMaterial {
    pub hub_summary: String,
    pub prior_opinions: Vec<PriorOpinion>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BlindItem {
    pub item: ChecklistItem,
    pub evidence_class: EvidenceClass,
    pub evidence: Vec<HostEvidence>,
}

/// Everything the reviewer sees in phase 1.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct BlindPacket {
    pub stage_id: String,
    pub goals: Vec<ApprovedGoal>,
    pub start_sha: String,
    pub end_sha: String,
    pub tickets: Vec<TicketMapping>,
    pub items: Vec<BlindItem>,
    pub full_gate: Vec<HostEvidence>,
}

/// What phase 2 adds.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReconciliationPacket {
    pub hub_summary: String,
    pub prior_opinions: Vec<PriorOpinion>,
    /// Milestone verdicts and verdicts of earlier rounds.
    pub other_reviews: Vec<ItemReview>,
    pub open_findings: Vec<StageFinding>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReviewRound {
    pub incremental: bool,
    pub end_sha: String,
    pub reviewer: StageReviewer,
    pub items: BTreeSet<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StagePause {
    pub finding_ids: Vec<String>,
    /// The user's decision. The stage stays paused while this is `None`.
    pub user_decision_ref: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReworkImpact {
    Dimensions(BTreeSet<ChecklistDimension>),
    /// The impact cannot be bounded, so everything is reviewed again.
    Unbounded,
}

/// A new combination, or new evidence for the same one.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageUpdate {
    pub end_sha: String,
    pub tickets: Vec<TicketMapping>,
    pub impact: ReworkImpact,
    /// Collected on `end_sha`.
    pub evidence: Vec<HostEvidence>,
    pub sealed: SealedMaterial,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RereviewStart {
    Started,
    BudgetExhausted,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageVerdict {
    Passed,
    /// A known defect: an open P0 or P1, a failed item or a failed check.
    Blocked,
    /// No known defect, but something required is unproven.
    EvidenceIncomplete,
    PausedForUser,
    BudgetExhausted,
}

/// Why the stage does not pass.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GateBlocker {
    OpenFinding { finding_id: String },
    ItemFailed { item_id: String },
    EvidenceFailed { evidence_id: String },
    OpenEvidenceGap { finding_id: String },
    ItemNotReviewed { item_id: String },
    ItemUnproven { item_id: String },
    EvidenceMissing { item_id: String },
    FullGateMissing { end_sha: String },
}

impl GateBlocker {
    /// A known defect, as opposed to a gap in what is known.
    fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::OpenFinding { .. } | Self::ItemFailed { .. } | Self::EvidenceFailed { .. }
        )
    }
}

/// The result of a finalized review, created by
/// [`StageReviewSession::finalize`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReviewReceipt {
    stage_id: String,
    end_sha: String,
    verdict: StageVerdict,
    blockers: Vec<GateBlocker>,
    rounds: Vec<ReviewRound>,
    reviews: Vec<ItemReview>,
    superseded_reviews: Vec<ItemReview>,
    findings: Vec<StageFinding>,
    evidence: Vec<HostEvidence>,
    budget: StageReviewBudget,
}

impl StageReviewReceipt {
    pub fn end_sha(&self) -> &str {
        &self.end_sha
    }

    pub fn verdict(&self) -> StageVerdict {
        self.verdict
    }

    pub fn blockers(&self) -> &[GateBlocker] {
        &self.blockers
    }

    /// Who reviewed, in which session, and any same-model warning.
    pub fn rounds(&self) -> &[ReviewRound] {
        &self.rounds
    }

    pub fn reviews(&self) -> &[ItemReview] {
        &self.reviews
    }

    pub fn superseded_reviews(&self) -> &[ItemReview] {
        &self.superseded_reviews
    }

    pub fn findings(&self) -> &[StageFinding] {
        &self.findings
    }

    pub fn evidence(&self) -> &[HostEvidence] {
        &self.evidence
    }

    pub fn budget(&self) -> StageReviewBudget {
        self.budget
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReviewSession {
    material: StageMaterial,
    sealed: SealedMaterial,
    budget: StageReviewBudget,
    phase: StageReviewPhase,
    reconciliation_opened: bool,
    rounds: Vec<ReviewRound>,
    /// Items of the current or next round.
    scheduled: BTreeSet<String>,
    reviews: Vec<ItemReview>,
    superseded_reviews: Vec<ItemReview>,
    findings: Vec<StageFinding>,
    invalidated_evidence: Vec<HostEvidence>,
    pause: Option<StagePause>,
}

impl StageReviewSession {
    /// Start the full review of the scheduled items.
    pub fn start(
        plan: StageReviewPlan,
        reviewer: StageReviewer,
        sealed: SealedMaterial,
        mut budget: StageReviewBudget,
    ) -> Result<Self> {
        if !plan.needs_stage_reviewer() {
            return Err(StageReviewError::NothingToReview);
        }
        if budget.full_used >= budget.full_limit {
            return Err(StageReviewError::BudgetExhausted);
        }
        budget.full_used += 1;
        let mut session = Self::new(plan, sealed, budget, StageReviewPhase::BlindInitial);
        session.push_round(reviewer, false);
        Ok(session)
    }

    /// Gate a stage that the milestone review covered completely. No reviewer
    /// is dispatched; the host evidence rules still apply.
    pub fn from_milestone(plan: StageReviewPlan, budget: StageReviewBudget) -> Result<Self> {
        if plan.needs_stage_reviewer() {
            return Err(StageReviewError::CoverageIncomplete(
                plan.scheduled.into_iter().collect(),
            ));
        }
        let sealed = SealedMaterial::default();
        let mut session = Self::new(plan, sealed, budget, StageReviewPhase::Reconciliation);
        session.reconciliation_opened = true;
        Ok(session)
    }

    fn new(
        plan: StageReviewPlan,
        sealed: SealedMaterial,
        budget: StageReviewBudget,
        phase: StageReviewPhase,
    ) -> Self {
        let mut session = Self {
            material: plan.material,
            sealed,
            budget,
            phase,
            reconciliation_opened: false,
            rounds: Vec::new(),
            scheduled: plan.scheduled,
            reviews: plan.covered,
            superseded_reviews: Vec::new(),
            findings: Vec::new(),
            invalidated_evidence: Vec::new(),
            pause: None,
        };
        for finding in plan.findings {
            session.add_finding(finding);
        }
        session
    }

    fn push_round(&mut self, reviewer: StageReviewer, incremental: bool) {
        self.rounds.push(ReviewRound {
            incremental,
            end_sha: self.material.end_sha.clone(),
            reviewer,
            items: self.scheduled.clone(),
        });
    }

    pub fn phase(&self) -> StageReviewPhase {
        self.phase
    }

    pub fn budget(&self) -> StageReviewBudget {
        self.budget
    }

    /// Every round so far; the last one is current.
    pub fn rounds(&self) -> &[ReviewRound] {
        &self.rounds
    }

    pub fn invalidated_evidence(&self) -> &[HostEvidence] {
        &self.invalidated_evidence
    }

    pub fn pause(&self) -> Option<&StagePause> {
        self.pause.as_ref()
    }

    fn paused(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|p| p.user_decision_ref.is_none())
    }

    /// Facts for the reviewer's independent judgement. It says nothing about
    /// other opinions, not even that they exist.
    pub fn blind_packet(&self) -> Result<BlindPacket> {
        self.expect_phase(StageReviewPhase::BlindInitial)?;
        Ok(self.material.blind_packet(&self.scheduled))
    }

    pub fn record_initial_verdict(
        &mut self,
        session_id: &str,
        item_id: &str,
        verdict: ItemVerdict,
    ) -> Result<()> {
        self.expect_phase(StageReviewPhase::BlindInitial)?;
        let model = self.expect_session(session_id)?;
        self.expect_scheduled(item_id)?;
        self.material.check_verdict(item_id, &verdict)?;
        if self.reviews.iter().any(|r| r.item_id == item_id) {
            return Err(StageReviewError::InitialVerdictExists(item_id.to_owned()));
        }
        self.reviews.push(ItemReview {
            item_id: item_id.to_owned(),
            source: ReviewSource::StageReviewer {
                session_id: session_id.to_owned(),
                model,
            },
            end_sha: self.material.end_sha.clone(),
            initial: verdict,
            revisions: Vec::new(),
        });
        Ok(())
    }

    /// Fix the blind initial verdict. Refused until every scheduled item has
    /// one; together with milestone coverage that is all seven dimensions.
    pub fn save_blind_initial(&mut self) -> Result<()> {
        self.expect_phase(StageReviewPhase::BlindInitial)?;
        let missing = self.missing_initial();
        if !missing.is_empty() {
            return Err(StageReviewError::BlindInitialIncomplete { missing });
        }
        self.phase = StageReviewPhase::Reconciliation;
        Ok(())
    }

    fn missing_initial(&self) -> Vec<String> {
        self.scheduled
            .iter()
            .filter(|id| !self.reviews.iter().any(|r| r.item_id == **id))
            .cloned()
            .collect()
    }

    /// Reveal the Hub summary and all other opinions.
    pub fn open_reconciliation(&mut self) -> Result<ReconciliationPacket> {
        if self.phase == StageReviewPhase::BlindInitial {
            return Err(StageReviewError::BlindInitialIncomplete {
                missing: self.missing_initial(),
            });
        }
        self.expect_phase(StageReviewPhase::Reconciliation)?;
        self.reconciliation_opened = true;
        let settled_elsewhere = self
            .reviews
            .iter()
            .filter(|r| !self.scheduled.contains(&r.item_id));
        Ok(ReconciliationPacket {
            hub_summary: self.sealed.hub_summary.clone(),
            prior_opinions: self.sealed.prior_opinions.clone(),
            other_reviews: self
                .superseded_reviews
                .iter()
                .chain(settled_elsewhere)
                .cloned()
                .collect(),
            open_findings: self.open_findings().cloned().collect(),
        })
    }

    /// Change an opinion after reconciliation. The initial verdict is kept.
    pub fn revise_verdict(
        &mut self,
        session_id: &str,
        item_id: &str,
        verdict: ItemVerdict,
        change_reason: &str,
    ) -> Result<()> {
        self.expect_opened()?;
        self.expect_session(session_id)?;
        self.expect_scheduled(item_id)?;
        self.material.check_verdict(item_id, &verdict)?;
        let Some(review) = self.reviews.iter_mut().find(|r| r.item_id == item_id) else {
            return Err(StageReviewError::ItemNotScheduled(item_id.to_owned()));
        };
        if change_reason.trim().is_empty() || review.current().opinion == verdict.opinion {
            return Err(StageReviewError::ChangeReasonRequired);
        }
        review.revisions.push(VerdictRevision {
            verdict,
            change_reason: change_reason.to_owned(),
        });
        Ok(())
    }

    /// Record a finding in either review phase. A P0 pauses the stage at once.
    pub fn record_finding(
        &mut self,
        session_id: &str,
        finding: NewFinding,
    ) -> Result<FindingAction> {
        if self.phase != StageReviewPhase::BlindInitial {
            self.expect_phase(StageReviewPhase::Reconciliation)?;
        }
        self.expect_session(session_id)?;
        self.material.check_finding(&finding)?;
        if self.findings.iter().any(|f| f.finding.id == finding.id) {
            return Err(invalid(format!("finding {} already exists", finding.id)));
        }
        let action = finding.class.action();
        self.add_finding(StageFinding {
            finding,
            end_sha: self.material.end_sha.clone(),
            resolution: None,
        });
        Ok(action)
    }

    fn add_finding(&mut self, finding: StageFinding) {
        if finding.finding.class.action() == FindingAction::PauseAndNotifyUser {
            let pause = self.pause.get_or_insert_with(|| StagePause {
                finding_ids: Vec::new(),
                user_decision_ref: None,
            });
            pause.finding_ids.push(finding.finding.id.clone());
            // An earlier decision did not cover this finding.
            pause.user_decision_ref = None;
        }
        self.findings.push(finding);
    }

    fn open_findings(&self) -> impl Iterator<Item = &StageFinding> {
        self.findings.iter().filter(|f| f.resolution.is_none())
    }

    /// Close a finding on an item this round reviews.
    pub fn resolve_finding(
        &mut self,
        session_id: &str,
        id: &str,
        resolution: FindingResolution,
    ) -> Result<()> {
        self.expect_opened()?;
        self.expect_session(session_id)?;
        require_text(&resolution.reason, "the resolution reason")?;
        let Some(index) = self
            .findings
            .iter()
            .position(|f| f.finding.id == id && f.resolution.is_none())
        else {
            return Err(invalid(format!("there is no open finding {id}")));
        };
        let StageFinding {
            finding, end_sha, ..
        } = &self.findings[index];
        self.expect_scheduled(&finding.item_id)?;
        self.material
            .check_citations(&finding.item_id, &resolution.citations)?;
        if resolution.kind == ResolutionKind::Fixed
            && *end_sha == self.material.end_sha
            && !matches!(finding.class, FindingClass::EvidenceGap { .. })
        {
            return Err(invalid(format!(
                "finding {id} cannot be fixed on the commit it was found on"
            )));
        }
        self.findings[index].resolution = Some(resolution);
        Ok(())
    }

    /// Record the user's decision on the P0 findings. The findings stay open.
    pub fn resume_after_user_decision(&mut self, decision_ref: &str) -> Result<()> {
        require_text(decision_ref, "the user decision")?;
        match &mut self.pause {
            Some(pause) if pause.user_decision_ref.is_none() => {
                pause.user_decision_ref = Some(decision_ref.to_owned());
                Ok(())
            }
            _ => Err(invalid("the stage is not paused")),
        }
    }

    /// Take a new combined SHA, or new evidence for the current one. Verdicts
    /// and evidence of affected items stop counting immediately, whether or not
    /// a re-review follows. Returns the items to review again.
    ///
    /// Besides the declared impact this always includes items that do not pass
    /// yet. A new SHA or a new full gate also affects cross-task integration
    /// and every verdict that cites the old gate.
    pub fn apply_update(&mut self, update: StageUpdate) -> Result<&BTreeSet<String>> {
        if self.phase == StageReviewPhase::Halted {
            return Err(StageReviewError::BudgetExhausted);
        }
        validate_combination(&self.material.start_sha, &update.end_sha, &update.tickets)?;
        self.material.validate_evidence(&update.evidence)?;
        for record in &update.evidence {
            if record.sha != update.end_sha {
                return Err(invalid(format!(
                    "evidence {} was not collected on the new combination",
                    record.id
                )));
            }
            if self
                .material
                .evidence
                .iter()
                .chain(&self.invalidated_evidence)
                .any(|e| e.id == record.id)
            {
                return Err(invalid(format!("evidence {} was already used", record.id)));
            }
        }
        let new_sha = update.end_sha != self.material.end_sha;
        if !new_sha && update.evidence.is_empty() {
            return Err(invalid("there is neither a new commit nor new evidence"));
        }

        let gate_replaced = new_sha
            || update
                .evidence
                .iter()
                .any(|e| e.kind == EvidenceKind::FullGate);
        let affected: BTreeSet<String> = self
            .material
            .checklist
            .iter()
            .filter(|item| {
                let declared = match &update.impact {
                    ReworkImpact::Unbounded => true,
                    ReworkImpact::Dimensions(d) => d.contains(&item.dimension),
                };
                declared
                    || (gate_replaced
                        && (item.dimension == ChecklistDimension::CrossTaskIntegration
                            || self.cites_full_gate(&item.id)))
                    || update
                        .evidence
                        .iter()
                        .any(|e| e.item_ids.contains(&item.id))
                    || self.needs_another_look(item)
            })
            .map(|item| item.id.clone())
            .collect();

        let (stale, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.reviews)
            .into_iter()
            .partition(|r| affected.contains(&r.item_id));
        self.reviews = kept;
        self.superseded_reviews.extend(stale);

        let old_sha = std::mem::replace(&mut self.material.end_sha, update.end_sha);
        for mut record in std::mem::take(&mut self.material.evidence) {
            if record.kind == EvidenceKind::FullGate {
                if gate_replaced {
                    self.invalidated_evidence.push(record);
                } else {
                    self.material.evidence.push(record);
                }
                continue;
            }
            // A shared record stays valid for its unaffected items only.
            let (lost, still_valid): (Vec<_>, Vec<_>) = std::mem::take(&mut record.item_ids)
                .into_iter()
                .partition(|id| affected.contains(id));
            if !lost.is_empty() {
                self.invalidated_evidence.push(HostEvidence {
                    item_ids: lost,
                    ..record.clone()
                });
            }
            if !still_valid.is_empty() {
                record.item_ids = still_valid;
                // Evidence that was already stale must not become valid here.
                if new_sha && record.sha == old_sha {
                    record.reuse_reason = Some(format!(
                        "Not affected by the change from {old_sha} to {}",
                        self.material.end_sha
                    ));
                }
                self.material.evidence.push(record);
            }
        }
        self.material.evidence.extend(update.evidence);
        self.material.tickets = update.tickets;
        self.sealed = update.sealed;
        self.scheduled = affected;
        self.reconciliation_opened = false;
        self.phase = StageReviewPhase::AwaitingRereview;
        Ok(&self.scheduled)
    }

    fn cites_full_gate(&self, item_id: &str) -> bool {
        self.reviews
            .iter()
            .filter(|r| r.item_id == item_id)
            .flat_map(|r| &r.current().citations)
            .any(|c| {
                matches!(c, EvidenceCitation::HostEvidence { evidence_id }
                    if self.material.full_gate().any(|e| e.id == *evidence_id))
            })
    }

    fn needs_another_look(&self, item: &ChecklistItem) -> bool {
        !self.item_blockers(item).is_empty()
            || self.open_findings().any(|f| {
                f.finding.item_id == item.id
                    && matches!(
                        f.finding.class,
                        FindingClass::P0 | FindingClass::P1 | FindingClass::EvidenceGap { .. }
                    )
            })
    }

    /// Start a blind re-review of the affected items in a new session. When no
    /// re-review is left the stage halts and stays halted.
    pub fn begin_rereview(&mut self, reviewer: StageReviewer) -> Result<RereviewStart> {
        self.expect_phase(StageReviewPhase::AwaitingRereview)?;
        if self.paused() {
            return Err(StageReviewError::PausedForUser);
        }
        if self.budget.incremental_used >= self.budget.incremental_limit {
            self.phase = StageReviewPhase::Halted;
            return Ok(RereviewStart::BudgetExhausted);
        }
        if self
            .rounds
            .iter()
            .any(|r| r.reviewer.session_id == reviewer.session_id)
        {
            return Err(StageReviewError::SessionNotFresh(reviewer.session_id));
        }
        self.budget.incremental_used += 1;
        self.push_round(reviewer, true);
        self.phase = StageReviewPhase::BlindInitial;
        Ok(RereviewStart::Started)
    }

    /// Everything that keeps the stage from passing right now.
    pub fn blockers(&self) -> Vec<GateBlocker> {
        let mut blockers = Vec::new();
        for StageFinding { finding, .. } in self.open_findings() {
            let finding_id = finding.id.clone();
            match finding.class {
                FindingClass::P0 | FindingClass::P1 => {
                    blockers.push(GateBlocker::OpenFinding { finding_id });
                }
                FindingClass::EvidenceGap { .. } => {
                    let item = self.material.item(&finding.item_id);
                    if item.is_some_and(|i| i.mandatory) {
                        blockers.push(GateBlocker::OpenEvidenceGap { finding_id });
                    }
                }
                FindingClass::P2 { .. } | FindingClass::P3 => {}
            }
        }
        for item in &self.material.checklist {
            blockers.extend(self.item_blockers(item));
        }

        let end_sha = &self.material.end_sha;
        let gate = || self.material.full_gate().filter(|e| e.applies_to(end_sha));
        blockers.extend(failed_evidence(gate()));
        if !gate().any(|e| e.class == EvidenceClass::Real && e.passed()) {
            blockers.push(GateBlocker::FullGateMissing {
                end_sha: end_sha.clone(),
            });
        }
        blockers
    }

    /// Opinions and host evidence are checked separately: neither replaces the
    /// other. Every item needs a review, but only mandatory ones must pass it.
    fn item_blockers(&self, item: &ChecklistItem) -> Vec<GateBlocker> {
        let item_id = || item.id.clone();
        let opinions: Vec<Opinion> = self
            .reviews
            .iter()
            .filter(|r| r.item_id == item.id)
            .map(|r| r.current().opinion)
            .collect();
        let mut blockers = Vec::new();
        if opinions.is_empty() {
            blockers.push(GateBlocker::ItemNotReviewed { item_id: item_id() });
        }
        if !item.mandatory {
            return blockers;
        }
        if opinions.contains(&Opinion::Fail) {
            blockers.push(GateBlocker::ItemFailed { item_id: item_id() });
        }
        if opinions.contains(&Opinion::InsufficientEvidence) {
            blockers.push(GateBlocker::ItemUnproven { item_id: item_id() });
        }
        let end_sha = &self.material.end_sha;
        let evidence = || self.material.evidence_for(&item.id);
        blockers.extend(failed_evidence(
            evidence().filter(|e| e.applies_to(end_sha)),
        ));
        if let Some(required) = item.required_evidence {
            if !evidence().any(|e| e.satisfies(required, end_sha)) {
                blockers.push(GateBlocker::EvidenceMissing { item_id: item_id() });
            }
        }
        blockers
    }

    /// The host's verdict at this moment.
    pub fn verdict(&self) -> StageVerdict {
        if self.paused() {
            return StageVerdict::PausedForUser;
        }
        if self.phase == StageReviewPhase::Halted {
            return StageVerdict::BudgetExhausted;
        }
        let blockers = self.blockers();
        if blockers.is_empty() {
            StageVerdict::Passed
        } else if blockers.iter().any(GateBlocker::is_failure) {
            StageVerdict::Blocked
        } else {
            StageVerdict::EvidenceIncomplete
        }
    }

    /// Close the round, or report a halted stage.
    pub fn finalize(&mut self) -> Result<StageReviewReceipt> {
        if self.phase != StageReviewPhase::Halted {
            self.expect_opened()?;
            self.phase = StageReviewPhase::Finalized;
        }
        Ok(StageReviewReceipt {
            stage_id: self.material.stage_id.clone(),
            end_sha: self.material.end_sha.clone(),
            verdict: self.verdict(),
            blockers: self.blockers(),
            rounds: self.rounds.clone(),
            reviews: self.reviews.clone(),
            superseded_reviews: self.superseded_reviews.clone(),
            findings: self.findings.clone(),
            evidence: self.material.evidence.clone(),
            budget: self.budget,
        })
    }

    /// Refuse a late statement from a replaced session, or from any session
    /// when no stage reviewer was dispatched. Returns the reviewer model.
    fn expect_session(&self, session_id: &str) -> Result<String> {
        match self.rounds.last() {
            Some(round) if round.reviewer.session_id == session_id => {
                Ok(round.reviewer.seat.model.clone())
            }
            _ => Err(StageReviewError::SessionNotCurrent(session_id.to_owned())),
        }
    }

    fn expect_phase(&self, phase: StageReviewPhase) -> Result<()> {
        if self.phase != phase {
            return Err(StageReviewError::WrongPhase(self.phase));
        }
        Ok(())
    }

    fn expect_opened(&self) -> Result<()> {
        self.expect_phase(StageReviewPhase::Reconciliation)?;
        if !self.reconciliation_opened {
            return Err(StageReviewError::ReconciliationNotOpened);
        }
        Ok(())
    }

    fn expect_scheduled(&self, item_id: &str) -> Result<()> {
        if !self.scheduled.contains(item_id) {
            return Err(StageReviewError::ItemNotScheduled(item_id.to_owned()));
        }
        Ok(())
    }
}

/// A failure always blocks; another passed record does not outweigh it. Zero
/// executed tests count as a failure (D52 §8).
fn failed_evidence<'a>(records: impl Iterator<Item = &'a HostEvidence>) -> Vec<GateBlocker> {
    records
        .filter(|e| {
            e.status == EvidenceStatus::Failed
                || (e.kind != EvidenceKind::Observation && e.tests_executed == Some(0))
        })
        .map(|e| GateBlocker::EvidenceFailed {
            evidence_id: e.id.clone(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Handoff to the D15 stage retrospective
// ---------------------------------------------------------------------------

/// One proposed lesson. D15 decides whether it becomes verified knowledge.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RetrospectiveCandidate {
    /// Stable per stage and finding, so a replay can be recognized.
    pub source_key: String,
    /// The finding with its evidence and, if closed, its re-check.
    pub source: StageFinding,
    pub lesson: ReusableLesson,
}

/// An empty `candidates` list means there is nothing new to learn.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RetrospectiveHandoff {
    pub stage_id: String,
    pub end_sha: String,
    pub stage_verdict: StageVerdict,
    /// Lessons with a deterministic check suggestion come first.
    pub candidates: Vec<RetrospectiveCandidate>,
    pub open_blockers: Vec<GateBlocker>,
}

/// Collect the reusable findings of a finalized review. Withdrawn findings were
/// wrong and teach nothing. The receipt and its verdict stay as they are.
pub fn extract_retrospective_candidates(receipt: &StageReviewReceipt) -> RetrospectiveHandoff {
    let mut candidates: Vec<RetrospectiveCandidate> = receipt
        .findings
        .iter()
        .filter(|f| {
            f.resolution
                .as_ref()
                .is_none_or(|r| r.kind != ResolutionKind::Withdrawn)
        })
        .filter_map(|f| {
            Some(RetrospectiveCandidate {
                source_key: format!("stage-review:{}:{}", receipt.stage_id, f.finding.id),
                source: f.clone(),
                lesson: f.finding.lesson.clone()?,
            })
        })
        .collect();
    candidates.sort_by_key(|c| c.lesson.deterministic_check.is_none());
    RetrospectiveHandoff {
        stage_id: receipt.stage_id.clone(),
        end_sha: receipt.end_sha.clone(),
        stage_verdict: receipt.verdict,
        candidates,
        open_blockers: receipt.blockers.clone(),
    }
}
