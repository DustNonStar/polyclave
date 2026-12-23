//! D19 stage-split budget and D50 stage authorization with endpoint stop.
//!
//! Live dispatches are gated by `Store::check_stage_dispatch` inside the Run
//! admission transaction, which counts usage from the `runs` rows. This module
//! holds the same rules as a value for planning and what-if checks. It must not
//! become a second persisted ledger beside those rows.
//!
//! [`DispatchGuard`] owns the authorization, the pause holds and the
//! [`StageBudgetLedger`], so one `&mut` call checks and reserves as a unit.
//! Callers that share a guard must hold one lock for the whole call. This module
//! does no I/O and starts no model.
//!
//! Life of a dispatch: [`DispatchGuard::admit_dispatch`] reserves,
//! [`DispatchGuard::confirm_start`] rechecks immediately before launch, and
//! [`DispatchGuard::record_outcome`] settles. Unknown outcomes keep their charge.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Consecutive failed Runs that pause a stage unless the caller sets another value.
pub const DEFAULT_CONSECUTIVE_FAILURE_LIMIT: u32 = 3;

/// What a dispatch is for. No account can pay for another, and both stage
/// review buckets are part of the review account, [`BudgetBucket::TaskReview`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BudgetBucket {
    /// Implementation and quality rework Runs.
    Worker,
    /// The one review account of the stage (D19). Reviews of one job are charged
    /// to it directly, reviews of the whole stage through their own sub-caps.
    TaskReview,
    /// A sub-cap within the review account, not an extra allowance.
    StageReviewFull,
    /// A sub-cap within the review account, not an extra allowance.
    StageReviewIncremental,
    /// Opened cleanup tickets. This counts tickets, not Runs.
    CleanupTicket,
    /// Worker Runs on an opened cleanup ticket, including its rework.
    CleanupRun,
    /// Runs whose verified outcome was an infrastructure fault.
    InfraFault,
}

/// Limits of one stage. `overall` and `consecutive_failures` are not accounts:
/// the first caps all Runs together, the second trips the fault pause.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetLimits {
    pub worker: u32,
    pub task_review: u32,
    pub stage_review_full: u32,
    pub stage_review_incremental: u32,
    pub cleanup_ticket: u32,
    pub cleanup_run: u32,
    pub infra_fault: u32,
    pub overall: u32,
    pub consecutive_failures: u32,
}

impl BudgetLimits {
    /// The D19 trial limits for `planned_tasks` distinct planned tasks.
    pub fn for_planned_tasks(planned_tasks: u32) -> Self {
        Self {
            worker: planned_tasks.saturating_add(planned_tasks.div_ceil(2)),
            task_review: planned_tasks,
            stage_review_full: 1,
            stage_review_incremental: 2,
            cleanup_ticket: 1,
            cleanup_run: 3,
            infra_fault: planned_tasks.div_ceil(5),
            overall: planned_tasks.saturating_mul(5).div_ceil(2),
            consecutive_failures: DEFAULT_CONSECUTIVE_FAILURE_LIMIT,
        }
    }

    pub fn get(&self, target: LimitTarget) -> u32 {
        match target {
            LimitTarget::Bucket(BudgetBucket::Worker) => self.worker,
            LimitTarget::Bucket(BudgetBucket::TaskReview) => self.task_review,
            LimitTarget::Bucket(BudgetBucket::StageReviewFull) => self.stage_review_full,
            LimitTarget::Bucket(BudgetBucket::StageReviewIncremental) => {
                self.stage_review_incremental
            }
            LimitTarget::Bucket(BudgetBucket::CleanupTicket) => self.cleanup_ticket,
            LimitTarget::Bucket(BudgetBucket::CleanupRun) => self.cleanup_run,
            LimitTarget::Bucket(BudgetBucket::InfraFault) => self.infra_fault,
            LimitTarget::Overall => self.overall,
        }
    }

    fn set(&mut self, target: LimitTarget, value: u32) {
        *match target {
            LimitTarget::Bucket(BudgetBucket::Worker) => &mut self.worker,
            LimitTarget::Bucket(BudgetBucket::TaskReview) => &mut self.task_review,
            LimitTarget::Bucket(BudgetBucket::StageReviewFull) => &mut self.stage_review_full,
            LimitTarget::Bucket(BudgetBucket::StageReviewIncremental) => {
                &mut self.stage_review_incremental
            }
            LimitTarget::Bucket(BudgetBucket::CleanupTicket) => &mut self.cleanup_ticket,
            LimitTarget::Bucket(BudgetBucket::CleanupRun) => &mut self.cleanup_run,
            LimitTarget::Bucket(BudgetBucket::InfraFault) => &mut self.infra_fault,
            LimitTarget::Overall => &mut self.overall,
        } = value;
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitTarget {
    Bucket(BudgetBucket),
    Overall,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunRole {
    Worker,
    Reviewer,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    Succeeded,
    /// Includes failures of unknown cause; D19 charges those to the original account.
    Failed,
    /// Verified network, quota, login, host or vendor fault.
    InfraFault,
    Cancelled,
}

/// What one Run actually used. `None` means unknown and is never read as zero.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UsageRecord {
    pub event_id: String,
    pub run_id: String,
    pub attempt_no: u32,
    pub role: RunRole,
    /// The vendor and model that ran, which may differ from those requested.
    pub vendor: String,
    pub model: String,
    pub duration_secs: Option<u64>,
    pub outcome: RunOutcome,
    pub rework_round: u32,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cost_micro_usd: Option<u64>,
}

/// Sum of the known figures. A sum is `None` when no Run reported the figure;
/// `*_unknown_runs` says how many Runs a present sum leaves out.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UsageTotals {
    pub runs: u32,
    pub duration_secs: Option<u64>,
    pub duration_unknown_runs: u32,
    pub input_tokens: Option<u64>,
    pub input_tokens_unknown_runs: u32,
    pub output_tokens: Option<u64>,
    pub output_tokens_unknown_runs: u32,
    pub cost_micro_usd: Option<u64>,
    pub cost_unknown_runs: u32,
}

impl UsageTotals {
    fn add(&mut self, usage: &UsageRecord) {
        fn sum(total: &mut Option<u64>, unknown: &mut u32, value: Option<u64>) {
            match value {
                Some(value) => *total = Some(total.unwrap_or(0).saturating_add(value)),
                None => *unknown += 1,
            }
        }
        self.runs += 1;
        sum(
            &mut self.duration_secs,
            &mut self.duration_unknown_runs,
            usage.duration_secs,
        );
        sum(
            &mut self.input_tokens,
            &mut self.input_tokens_unknown_runs,
            usage.input_tokens,
        );
        sum(
            &mut self.output_tokens,
            &mut self.output_tokens_unknown_runs,
            usage.output_tokens,
        );
        sum(
            &mut self.cost_micro_usd,
            &mut self.cost_unknown_runs,
            usage.cost_micro_usd,
        );
    }
}

/// One requested dispatch. `(run_id, attempt_no)` is its idempotency key.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchRequest {
    pub stage_id: String,
    pub auth_epoch: u64,
    pub run_id: String,
    pub attempt_no: u32,
    pub bucket: BudgetBucket,
    pub role: RunRole,
    /// Required for ticket work, absent for reviews of the whole stage.
    pub ticket_id: Option<String>,
    pub vendor: String,
    pub model: String,
    pub rework_round: u32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DispatchState {
    Reserved,
    Started,
    Settled { usage: UsageRecord },
    Released { proof: String },
}

/// Audit entry of one corrected outcome. The settled [`UsageRecord`] stays as
/// it was reported.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeCorrection {
    pub correction_id: String,
    pub from: RunOutcome,
    pub to: RunOutcome,
    pub reason: String,
    pub corrected_by: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchEntry {
    pub request: DispatchRequest,
    pub state: DispatchState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correction: Option<OutcomeCorrection>,
}

impl DispatchEntry {
    /// The one account this dispatch is charged to. A verified infrastructure
    /// fault moves the charge, so its replacement is paid by the fault account
    /// (D19) and does not consume quality rework.
    pub fn charged_bucket(&self) -> Option<BudgetBucket> {
        if matches!(self.state, DispatchState::Released { .. }) {
            None
        } else if self.outcome() == Some(RunOutcome::InfraFault) {
            Some(BudgetBucket::InfraFault)
        } else {
            Some(self.request.bucket)
        }
    }

    /// The settled outcome, after any correction.
    pub fn outcome(&self) -> Option<RunOutcome> {
        match (&self.state, &self.correction) {
            (DispatchState::Settled { .. }, Some(correction)) => Some(correction.to),
            (DispatchState::Settled { usage }, None) => Some(usage.outcome),
            _ => None,
        }
    }

    fn is_unsettled(&self) -> bool {
        matches!(self.state, DispatchState::Reserved | DispatchState::Started)
    }
}

/// A user decision. The caller must have verified who gave it. It is bound to
/// the current `auth_epoch` and can be used once.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub approval_id: String,
    pub approved_by: String,
    pub auth_epoch: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LimitRaise {
    pub target: LimitTarget,
    pub new_limit: u32,
    pub reason: String,
}

/// Audit entry of one limit raise.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetAdjustment {
    pub approval: Approval,
    pub target: LimitTarget,
    pub from: u32,
    pub to: u32,
    pub reason: String,
}

fn is_stage_review(bucket: BudgetBucket) -> bool {
    matches!(
        bucket,
        BudgetBucket::StageReviewFull | BudgetBucket::StageReviewIncremental
    )
}

/// Charges of one stage. Usage is always computed from the entries, so there is
/// no counter that could drift. Read-only outside [`DispatchGuard`].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageBudgetLedger {
    stage_id: String,
    limits: BudgetLimits,
    dispatches: Vec<DispatchEntry>,
    cleanup_tickets: BTreeSet<String>,
    adjustments: Vec<BudgetAdjustment>,
    consecutive_failures: u32,
}

impl StageBudgetLedger {
    fn new(stage_id: String, limits: BudgetLimits) -> Self {
        Self {
            stage_id,
            limits,
            dispatches: Vec::new(),
            cleanup_tickets: BTreeSet::new(),
            adjustments: Vec::new(),
            consecutive_failures: 0,
        }
    }

    pub fn stage_id(&self) -> &str {
        &self.stage_id
    }

    pub fn limits(&self) -> &BudgetLimits {
        &self.limits
    }

    pub fn dispatches(&self) -> &[DispatchEntry] {
        &self.dispatches
    }

    pub fn adjustments(&self) -> &[BudgetAdjustment] {
        &self.adjustments
    }

    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    /// The recorded dispatch for a key, for callers that lost a reply.
    pub fn dispatch(&self, run_id: &str, attempt_no: u32) -> Option<&DispatchEntry> {
        self.dispatches
            .iter()
            .find(|e| e.request.run_id == run_id && e.request.attempt_no == attempt_no)
    }

    /// Reserved plus used. The review account includes the stage reviews.
    pub fn used(&self, target: LimitTarget) -> u32 {
        let count = match target {
            LimitTarget::Bucket(BudgetBucket::CleanupTicket) => self.cleanup_tickets.len(),
            LimitTarget::Bucket(bucket) => self
                .dispatches
                .iter()
                .filter(|e| {
                    e.charged_bucket().is_some_and(|charged| {
                        charged == bucket
                            || (bucket == BudgetBucket::TaskReview && is_stage_review(charged))
                    })
                })
                .count(),
            LimitTarget::Overall => self
                .dispatches
                .iter()
                .filter(|e| e.charged_bucket().is_some())
                .count(),
        };
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// Left under this one limit. A stage review also needs room in the review
    /// account, and every Run needs room in `overall`.
    pub fn remaining(&self, target: LimitTarget) -> u32 {
        self.limits.get(target).saturating_sub(self.used(target))
    }

    /// Settled usage by `(vendor, model)`.
    pub fn usage_by_model(&self) -> BTreeMap<(String, String), UsageTotals> {
        let mut totals = BTreeMap::<_, UsageTotals>::new();
        for entry in &self.dispatches {
            if let DispatchState::Settled { usage } = &entry.state {
                totals
                    .entry((usage.vendor.clone(), usage.model.clone()))
                    .or_default()
                    .add(usage);
            }
        }
        totals
    }

    fn position(&self, run_id: &str, attempt_no: u32) -> Result<usize, StageBudgetError> {
        self.dispatches
            .iter()
            .position(|e| e.request.run_id == run_id && e.request.attempt_no == attempt_no)
            .ok_or_else(|| StageBudgetError::UnknownDispatch {
                run_id: run_id.to_owned(),
                attempt_no,
            })
    }

    fn require_available(&self, target: LimitTarget) -> Result<(), StageBudgetError> {
        if self.remaining(target) == 0 {
            return Err(StageBudgetError::BudgetExhausted {
                target,
                limit: self.limits.get(target),
            });
        }
        Ok(())
    }

    fn check_raise(&self, raise: &LimitRaise) -> Result<(), StageBudgetError> {
        require_text("reason", &raise.reason)?;
        let from = self.limits.get(raise.target);
        if raise.new_limit <= from {
            return Err(StageBudgetError::NotARaise {
                from,
                to: raise.new_limit,
            });
        }
        Ok(())
    }

    fn apply_raise(&mut self, approval: Approval, raise: LimitRaise) {
        self.adjustments.push(BudgetAdjustment {
            approval,
            target: raise.target,
            from: self.limits.get(raise.target),
            to: raise.new_limit,
            reason: raise.reason,
        });
        self.limits.set(raise.target, raise.new_limit);
    }
}

/// Effective pause level, ordered from weakest to strongest.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseState {
    Running,
    PausedForFault,
    PausedForUserDecision,
    PausedAtStageEndpoint,
    Revoked,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PauseReason {
    InfraFaultLimit { used: u32, limit: u32 },
    ConsecutiveFailures { count: u32, limit: u32 },
    UserDecision { detail: String },
    StageEndpointReached,
    Revoked { detail: String },
}

/// What the user approved: one stage, exact tickets, one epoch.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StageAuthorization {
    stage_id: String,
    approved_scope: BTreeSet<String>,
    auth_epoch: u64,
    stage_endpoint_reached: bool,
}

impl StageAuthorization {
    pub fn new(
        stage_id: impl Into<String>,
        approved_scope: impl IntoIterator<Item = String>,
        auth_epoch: u64,
    ) -> Result<Self, StageBudgetError> {
        let stage_id = stage_id.into();
        let approved_scope: BTreeSet<_> = approved_scope.into_iter().collect();
        require_text("stage_id", &stage_id)?;
        for ticket in &approved_scope {
            require_text("approved_scope", ticket)?;
        }
        Ok(Self {
            stage_id,
            approved_scope,
            auth_epoch,
            stage_endpoint_reached: false,
        })
    }

    pub fn stage_id(&self) -> &str {
        &self.stage_id
    }

    pub fn approved_scope(&self) -> &BTreeSet<String> {
        &self.approved_scope
    }

    pub fn auth_epoch(&self) -> u64 {
        self.auth_epoch
    }

    pub fn stage_endpoint_reached(&self) -> bool {
        self.stage_endpoint_reached
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use = "only a new admission may lead to a launch"]
pub enum Admission {
    Admitted,
    /// The same request was already recorded. Nothing was charged again.
    Replayed,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum StageBudgetError {
    #[error("the stage authorization is revoked")]
    Revoked,
    #[error("the stage endpoint is reached; the next stage needs user confirmation")]
    StageEndpointReached,
    #[error("dispatch is paused: {0:?}")]
    Paused(PauseState),
    #[error("stage {actual} does not match the authorized stage {expected}")]
    StageMismatch { expected: String, actual: String },
    #[error("authorization epoch {actual} does not match {expected}")]
    EpochMismatch { expected: u64, actual: u64 },
    #[error("a new authorization epoch must be above {current}, got {proposed}")]
    EpochNotNewer { current: u64, proposed: u64 },
    #[error("ticket {ticket_id:?} is outside the approved scope of this account")]
    OutOfScope { ticket_id: Option<String> },
    #[error("role {role:?} cannot be charged to {bucket:?}")]
    InvalidBucket { bucket: BudgetBucket, role: RunRole },
    #[error("{target:?} is exhausted at its limit of {limit}")]
    BudgetExhausted { target: LimitTarget, limit: u32 },
    #[error("a different request already uses this identity: {id}")]
    ConflictingReplay { id: String },
    #[error("outcome {from:?} cannot be corrected to {to:?}")]
    InvalidCorrection {
        from: Option<RunOutcome>,
        to: RunOutcome,
    },
    #[error("no dispatch is recorded for {run_id} attempt {attempt_no}")]
    UnknownDispatch { run_id: String, attempt_no: u32 },
    #[error("the dispatch is already {0}")]
    DispatchClosed(&'static str),
    #[error("approval {0} was already used")]
    ApprovalAlreadyUsed(String),
    #[error("{0} must not be blank")]
    Blank(&'static str),
    #[error("a limit can only be raised, got {from} to {to}")]
    NotARaise { from: u32, to: u32 },
    #[error("the stage is not in {0:?}, or that pause is not lifted by resume")]
    NotResumable(PauseState),
    #[error("infrastructure faults are still at the limit: {used} of {limit}")]
    FaultLimitStillReached { used: u32, limit: u32 },
    #[error("the stage endpoint is not reached")]
    EndpointNotReached,
    #[error("{0} dispatches are not settled")]
    UnsettledDispatches(usize),
    #[error("stage {0} was already used; its budget cannot be reset")]
    StageAlreadyUsed(String),
}

fn require_text(name: &'static str, value: &str) -> Result<(), StageBudgetError> {
    if value.trim().is_empty() {
        return Err(StageBudgetError::Blank(name));
    }
    Ok(())
}

/// Admission control for one authorized route, stage by stage.
///
/// Every method either applies completely or returns an error with no change.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DispatchGuard {
    authorization: StageAuthorization,
    ledger: StageBudgetLedger,
    /// Independent holds. Lifting one never lifts another. The endpoint is not
    /// stored here: `authorization.stage_endpoint_reached` is its only record.
    holds: BTreeMap<PauseState, PauseReason>,
    used_approvals: Vec<Approval>,
    closed_stages: Vec<StageBudgetLedger>,
}

impl DispatchGuard {
    pub fn new(authorization: StageAuthorization, limits: BudgetLimits) -> Self {
        let ledger = StageBudgetLedger::new(authorization.stage_id.clone(), limits);
        Self {
            authorization,
            ledger,
            holds: BTreeMap::new(),
            used_approvals: Vec::new(),
            closed_stages: Vec::new(),
        }
    }

    pub fn authorization(&self) -> &StageAuthorization {
        &self.authorization
    }

    pub fn ledger(&self) -> &StageBudgetLedger {
        &self.ledger
    }

    pub fn closed_stages(&self) -> &[StageBudgetLedger] {
        &self.closed_stages
    }

    /// The strongest active hold.
    pub fn pause_state(&self) -> PauseState {
        let endpoint = if self.authorization.stage_endpoint_reached {
            PauseState::PausedAtStageEndpoint
        } else {
            PauseState::Running
        };
        self.holds
            .keys()
            .next_back()
            .map_or(endpoint, |hold| endpoint.max(*hold))
    }

    /// The reason for [`Self::pause_state`], or `None` while running.
    pub fn pause_reason(&self) -> Option<PauseReason> {
        match self.pause_state() {
            PauseState::PausedAtStageEndpoint => Some(PauseReason::StageEndpointReached),
            state => self.holds.get(&state).cloned(),
        }
    }

    fn check_open(&self) -> Result<(), StageBudgetError> {
        match self.pause_state() {
            PauseState::Running => Ok(()),
            PauseState::Revoked => Err(StageBudgetError::Revoked),
            PauseState::PausedAtStageEndpoint => Err(StageBudgetError::StageEndpointReached),
            state => Err(StageBudgetError::Paused(state)),
        }
    }

    fn check_epoch(&self, actual: u64) -> Result<(), StageBudgetError> {
        let expected = self.authorization.auth_epoch;
        if actual != expected {
            return Err(StageBudgetError::EpochMismatch { expected, actual });
        }
        Ok(())
    }

    fn check_identity(&self, stage_id: &str, auth_epoch: u64) -> Result<(), StageBudgetError> {
        if stage_id != self.authorization.stage_id {
            return Err(StageBudgetError::StageMismatch {
                expected: self.authorization.stage_id.clone(),
                actual: stage_id.to_owned(),
            });
        }
        self.check_epoch(auth_epoch)
    }

    fn check_approval(&self, approval: &Approval) -> Result<(), StageBudgetError> {
        require_text("approval_id", &approval.approval_id)?;
        require_text("approved_by", &approval.approved_by)?;
        if self
            .used_approvals
            .iter()
            .any(|used| used.approval_id == approval.approval_id)
        {
            return Err(StageBudgetError::ApprovalAlreadyUsed(
                approval.approval_id.clone(),
            ));
        }
        self.check_epoch(approval.auth_epoch)
    }

    fn check_scope(&self, request: &DispatchRequest) -> Result<(), StageBudgetError> {
        use BudgetBucket::*;
        let role_fits = match request.bucket {
            Worker | CleanupRun => request.role == RunRole::Worker,
            TaskReview | StageReviewFull | StageReviewIncremental => {
                request.role == RunRole::Reviewer
            }
            // Charged by `open_cleanup_ticket` and by a verified outcome.
            CleanupTicket | InfraFault => false,
        };
        if !role_fits {
            return Err(StageBudgetError::InvalidBucket {
                bucket: request.bucket,
                role: request.role,
            });
        }
        let planned = |t: &String| self.authorization.approved_scope.contains(t);
        let cleanup = |t: &String| self.ledger.cleanup_tickets.contains(t);
        let ticket = request.ticket_id.as_ref();
        let in_scope = match request.bucket {
            Worker => ticket.is_some_and(planned),
            CleanupRun => ticket.is_some_and(cleanup),
            TaskReview => ticket.is_some_and(|t| planned(t) || cleanup(t)),
            _ => ticket.is_none(),
        };
        if !in_scope {
            return Err(StageBudgetError::OutOfScope {
                ticket_id: request.ticket_id.clone(),
            });
        }
        Ok(())
    }

    /// Check everything and reserve one Run. Replays pass the same checks, so a
    /// paused stage refuses them too; read [`StageBudgetLedger::dispatch`] to
    /// learn what happened to an earlier request.
    pub fn admit_dispatch(
        &mut self,
        request: DispatchRequest,
    ) -> Result<Admission, StageBudgetError> {
        self.check_open()?;
        self.check_identity(&request.stage_id, request.auth_epoch)?;
        require_text("run_id", &request.run_id)?;
        require_text("vendor", &request.vendor)?;
        require_text("model", &request.model)?;
        self.check_scope(&request)?;
        if let Some(entry) = self.ledger.dispatch(&request.run_id, request.attempt_no) {
            if entry.request != request {
                return Err(StageBudgetError::ConflictingReplay { id: request.run_id });
            }
            if matches!(entry.state, DispatchState::Released { .. }) {
                return Err(StageBudgetError::DispatchClosed("released"));
            }
            return Ok(Admission::Replayed);
        }
        self.ledger
            .require_available(LimitTarget::Bucket(request.bucket))?;
        if is_stage_review(request.bucket) {
            self.ledger
                .require_available(LimitTarget::Bucket(BudgetBucket::TaskReview))?;
        }
        self.ledger.require_available(LimitTarget::Overall)?;
        self.ledger.dispatches.push(DispatchEntry {
            request,
            state: DispatchState::Reserved,
            correction: None,
        });
        Ok(Admission::Admitted)
    }

    /// Recheck a reservation immediately before launching its process. A pause,
    /// revocation or endpoint since admission refuses the launch; the caller
    /// then releases the reservation. `Replayed` means a launch was already
    /// confirmed, so reconcile that one instead of launching again.
    pub fn confirm_start(
        &mut self,
        run_id: &str,
        attempt_no: u32,
    ) -> Result<Admission, StageBudgetError> {
        self.check_open()?;
        let index = self.ledger.position(run_id, attempt_no)?;
        self.check_epoch(self.ledger.dispatches[index].request.auth_epoch)?;
        let state = &mut self.ledger.dispatches[index].state;
        match state {
            DispatchState::Reserved => {
                *state = DispatchState::Started;
                Ok(Admission::Admitted)
            }
            DispatchState::Started => Ok(Admission::Replayed),
            DispatchState::Settled { .. } => Err(StageBudgetError::DispatchClosed("settled")),
            DispatchState::Released { .. } => Err(StageBudgetError::DispatchClosed("released")),
        }
    }

    /// Return a charge when `proof` shows that the Run never executed and cannot
    /// start late. Timeouts and lost replies are not proof. Allowed while paused.
    pub fn release_unexecuted(
        &mut self,
        run_id: &str,
        attempt_no: u32,
        proof: impl Into<String>,
    ) -> Result<(), StageBudgetError> {
        let proof = proof.into();
        require_text("proof", &proof)?;
        let index = self.ledger.position(run_id, attempt_no)?;
        let state = &mut self.ledger.dispatches[index].state;
        match state {
            DispatchState::Settled { .. } => Err(StageBudgetError::DispatchClosed("settled")),
            DispatchState::Released { .. } => Ok(()),
            DispatchState::Reserved | DispatchState::Started => {
                *state = DispatchState::Released { proof };
                Ok(())
            }
        }
    }

    /// Settle a dispatch. Accepted in every pause state and from older epochs,
    /// because it reports work that already ran. May trip the fault pause.
    pub fn record_outcome(&mut self, usage: UsageRecord) -> Result<Admission, StageBudgetError> {
        require_text("event_id", &usage.event_id)?;
        require_text("vendor", &usage.vendor)?;
        require_text("model", &usage.model)?;
        let index = self.ledger.position(&usage.run_id, usage.attempt_no)?;
        let event_used_elsewhere = self.ledger.dispatches.iter().enumerate().any(|(i, e)| {
            i != index
                && matches!(&e.state, DispatchState::Settled { usage: other } if other.event_id == usage.event_id)
        });
        let entry = &mut self.ledger.dispatches[index];
        if event_used_elsewhere
            || entry.request.role != usage.role
            || entry.request.rework_round != usage.rework_round
        {
            return Err(StageBudgetError::ConflictingReplay { id: usage.event_id });
        }
        match &entry.state {
            DispatchState::Released { .. } => {
                return Err(StageBudgetError::DispatchClosed("released"));
            }
            DispatchState::Settled { usage: recorded } => {
                // A redelivery may carry a new event ID but not new facts.
                let same = UsageRecord {
                    event_id: recorded.event_id.clone(),
                    ..usage.clone()
                } == *recorded;
                return if same {
                    Ok(Admission::Replayed)
                } else {
                    Err(StageBudgetError::ConflictingReplay { id: usage.event_id })
                };
            }
            DispatchState::Reserved | DispatchState::Started => {}
        }
        let outcome = usage.outcome;
        entry.state = DispatchState::Settled { usage };
        self.apply_fault_policy(outcome);
        Ok(Admission::Admitted)
    }

    /// Move the charge of a settled `Failed` Run to the infrastructure account
    /// once its cause is proven (D19). The caller must have verified the proof
    /// and `corrected_by`. The original record stays, a replay of
    /// `correction_id` changes nothing, and a full fault account pauses the
    /// stage. The Run already counted as a failure, so the failure streak stays.
    /// Accepted in every pause state, for the current stage only.
    pub fn correct_outcome(
        &mut self,
        correction_id: &str,
        run_id: &str,
        attempt_no: u32,
        new_outcome: RunOutcome,
        reason: &str,
        corrected_by: &str,
    ) -> Result<Admission, StageBudgetError> {
        require_text("correction_id", correction_id)?;
        require_text("reason", reason)?;
        require_text("corrected_by", corrected_by)?;
        let correction = OutcomeCorrection {
            correction_id: correction_id.to_owned(),
            from: RunOutcome::Failed,
            to: new_outcome,
            reason: reason.to_owned(),
            corrected_by: corrected_by.to_owned(),
        };
        let recorded = self
            .closed_stages
            .iter()
            .chain([&self.ledger])
            .flat_map(|ledger| &ledger.dispatches)
            .find(|e| {
                e.correction
                    .as_ref()
                    .is_some_and(|c| c.correction_id == correction_id)
            });
        if let Some(entry) = recorded {
            let same = entry.request.run_id == run_id
                && entry.request.attempt_no == attempt_no
                && entry.correction.as_ref() == Some(&correction);
            return if same {
                Ok(Admission::Replayed)
            } else {
                Err(StageBudgetError::ConflictingReplay {
                    id: correction_id.to_owned(),
                })
            };
        }
        let index = self.ledger.position(run_id, attempt_no)?;
        let entry = &mut self.ledger.dispatches[index];
        let from = entry.outcome();
        if from != Some(RunOutcome::Failed) || new_outcome != RunOutcome::InfraFault {
            return Err(StageBudgetError::InvalidCorrection {
                from,
                to: new_outcome,
            });
        }
        entry.correction = Some(correction);
        self.pause_at_fault_limit(new_outcome);
        Ok(Admission::Admitted)
    }

    fn apply_fault_policy(&mut self, outcome: RunOutcome) {
        match outcome {
            RunOutcome::Succeeded => {
                self.ledger.consecutive_failures = 0;
                return;
            }
            RunOutcome::Cancelled => return,
            RunOutcome::Failed | RunOutcome::InfraFault => {
                self.ledger.consecutive_failures =
                    self.ledger.consecutive_failures.saturating_add(1);
            }
        }
        self.pause_at_fault_limit(outcome);
    }

    fn pause_at_fault_limit(&mut self, outcome: RunOutcome) {
        let used = self
            .ledger
            .used(LimitTarget::Bucket(BudgetBucket::InfraFault));
        let limit = self.ledger.limits.infra_fault;
        let count = self.ledger.consecutive_failures;
        let count_limit = self.ledger.limits.consecutive_failures;
        let reason = if outcome == RunOutcome::InfraFault && used >= limit {
            PauseReason::InfraFaultLimit { used, limit }
        } else if count >= count_limit {
            PauseReason::ConsecutiveFailures {
                count,
                limit: count_limit,
            }
        } else {
            return;
        };
        self.holds
            .entry(PauseState::PausedForFault)
            .or_insert(reason);
    }

    /// Open a cleanup ticket the user confirmed. It grants no Worker budget.
    pub fn open_cleanup_ticket(
        &mut self,
        ticket_id: &str,
        approval: Approval,
    ) -> Result<Admission, StageBudgetError> {
        self.check_open()?;
        self.check_epoch(approval.auth_epoch)?;
        require_text("ticket_id", ticket_id)?;
        if self.ledger.cleanup_tickets.contains(ticket_id) {
            return Ok(Admission::Replayed);
        }
        self.check_approval(&approval)?;
        if self.authorization.approved_scope.contains(ticket_id) {
            return Err(StageBudgetError::OutOfScope {
                ticket_id: Some(ticket_id.to_owned()),
            });
        }
        self.ledger
            .require_available(LimitTarget::Bucket(BudgetBucket::CleanupTicket))?;
        self.ledger.cleanup_tickets.insert(ticket_id.to_owned());
        self.used_approvals.push(approval);
        Ok(Admission::Admitted)
    }

    pub fn pause_for_user_decision(
        &mut self,
        detail: impl Into<String>,
    ) -> Result<(), StageBudgetError> {
        let detail = detail.into();
        require_text("detail", &detail)?;
        self.holds
            .entry(PauseState::PausedForUserDecision)
            .or_insert(PauseReason::UserDecision { detail });
        Ok(())
    }

    /// Stop at the authorized endpoint. Work already started may still settle.
    /// The identity check keeps a late message of an earlier stage from acting.
    pub fn reach_stage_endpoint(
        &mut self,
        stage_id: &str,
        auth_epoch: u64,
    ) -> Result<(), StageBudgetError> {
        self.check_identity(stage_id, auth_epoch)?;
        self.authorization.stage_endpoint_reached = true;
        Ok(())
    }

    /// Withdraw the authorization. Only [`Self::renew_authorization`] ends this.
    pub fn revoke(&mut self, detail: impl Into<String>) {
        self.holds
            .entry(PauseState::Revoked)
            .or_insert(PauseReason::Revoked {
                detail: detail.into(),
            });
    }

    /// Raise a limit without lifting any pause.
    pub fn raise_limit(
        &mut self,
        approval: Approval,
        raise: LimitRaise,
    ) -> Result<(), StageBudgetError> {
        self.check_approval(&approval)?;
        self.ledger.check_raise(&raise)?;
        self.used_approvals.push(approval.clone());
        self.ledger.apply_raise(approval, raise);
        Ok(())
    }

    /// Lift one fault or user-decision hold, optionally raising a limit in the
    /// same step. Other holds stay. A fault pause at an exhausted fault account
    /// needs a raise first, because the next fault would have no budget.
    pub fn resume(
        &mut self,
        hold: PauseState,
        approval: Approval,
        raise: Option<LimitRaise>,
    ) -> Result<(), StageBudgetError> {
        let resumable = matches!(
            hold,
            PauseState::PausedForFault | PauseState::PausedForUserDecision
        );
        if !resumable || !self.holds.contains_key(&hold) {
            return Err(StageBudgetError::NotResumable(hold));
        }
        self.check_approval(&approval)?;
        if let Some(raise) = &raise {
            self.ledger.check_raise(raise)?;
        }
        if hold == PauseState::PausedForFault {
            let infra = LimitTarget::Bucket(BudgetBucket::InfraFault);
            let used = self.ledger.used(infra);
            let limit = match &raise {
                Some(raise) if raise.target == infra => raise.new_limit,
                _ => self.ledger.limits.infra_fault,
            };
            if used > 0 && used >= limit {
                return Err(StageBudgetError::FaultLimitStillReached { used, limit });
            }
            self.ledger.consecutive_failures = 0;
        }
        self.used_approvals.push(approval.clone());
        if let Some(raise) = raise {
            self.ledger.apply_raise(approval, raise);
        }
        self.holds.remove(&hold);
        Ok(())
    }

    /// Replace the scope and epoch of the same stage, for a handover or after a
    /// revocation. Charges, the endpoint and the other holds stay.
    pub fn renew_authorization(
        &mut self,
        approval: Approval,
        renewed: StageAuthorization,
    ) -> Result<(), StageBudgetError> {
        self.check_approval(&approval)?;
        self.check_newer(&renewed)?;
        if renewed.stage_id != self.authorization.stage_id {
            return Err(StageBudgetError::StageMismatch {
                expected: self.authorization.stage_id.clone(),
                actual: renewed.stage_id,
            });
        }
        // Otherwise Worker budget could pay for cleanup.
        if let Some(ticket) = renewed
            .approved_scope
            .intersection(&self.ledger.cleanup_tickets)
            .next()
        {
            return Err(StageBudgetError::OutOfScope {
                ticket_id: Some(ticket.clone()),
            });
        }
        self.authorization = StageAuthorization {
            stage_endpoint_reached: self.authorization.stage_endpoint_reached,
            ..renewed
        };
        self.holds.remove(&PauseState::Revoked);
        self.used_approvals.push(approval);
        Ok(())
    }

    /// Enter the next stage after explicit user confirmation. The finished
    /// ledger is kept, and its stage ID cannot be used again for a new budget.
    pub fn enter_next_stage(
        &mut self,
        approval: Approval,
        next: StageAuthorization,
        limits: BudgetLimits,
    ) -> Result<(), StageBudgetError> {
        if !self.authorization.stage_endpoint_reached {
            return Err(StageBudgetError::EndpointNotReached);
        }
        if let Some(hold) = self.holds.keys().next_back() {
            return Err(StageBudgetError::Paused(*hold));
        }
        self.check_approval(&approval)?;
        self.check_newer(&next)?;
        let used_before = self
            .closed_stages
            .iter()
            .chain([&self.ledger])
            .any(|ledger| ledger.stage_id == next.stage_id);
        if used_before {
            return Err(StageBudgetError::StageAlreadyUsed(next.stage_id));
        }
        let unsettled = self
            .ledger
            .dispatches
            .iter()
            .filter(|e| e.is_unsettled())
            .count();
        if unsettled > 0 {
            return Err(StageBudgetError::UnsettledDispatches(unsettled));
        }
        let ledger = StageBudgetLedger::new(next.stage_id.clone(), limits);
        self.closed_stages
            .push(std::mem::replace(&mut self.ledger, ledger));
        self.authorization = next;
        self.used_approvals.push(approval);
        Ok(())
    }

    fn check_newer(&self, proposed: &StageAuthorization) -> Result<(), StageBudgetError> {
        let current = self.authorization.auth_epoch;
        if proposed.auth_epoch <= current {
            return Err(StageBudgetError::EpochNotNewer {
                current,
                proposed: proposed.auth_epoch,
            });
        }
        Ok(())
    }
}
