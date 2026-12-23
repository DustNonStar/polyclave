//! M14 one-page stage report and D28 §7 code health candidates.
//!
//! [`build_stage_report`] is a pure function of recorded execution facts. It
//! calls no model, reads no clock and touches neither disk nor network. The
//! caller supplies facts from the ledger and Git. Input order and replayed
//! facts do not change the result, and anything that was not observed is
//! reported as a gap or as unknown, never as a pass or a zero.
//!
//! [`collect_stage_report_from_store`] reads those facts from the live ledger.

use crate::{pr_gate::is_full_oid, Error, Result};
use polyclave_store::Store;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
};

/// D28 §7: a stage report lists at most this many cleanup candidates.
pub const MAX_CLEANUP_CANDIDATES: usize = 10;
/// D28 §7 / D19: cleanup tickets allowed per stage.
pub const MAX_CLEANUP_TICKETS: u64 = 1;
/// D28 §7 / D19: cleanup Worker Runs allowed per stage, rework included.
pub const MAX_CLEANUP_RUNS: u64 = 3;
/// Longest free text shown in Markdown. The structured report keeps it whole.
const MAX_TEXT_CHARS: usize = 240;

// ---------------------------------------------------------------------------
// Input facts
//
// `sequence` is the fact's position in the ledger. For one ID the highest
// sequence is current; an identical repeat is a replay and changes nothing.

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    InProgress,
    AwaitingUser,
    Blocked,
    Completed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageIdentity {
    pub stage_id: String,
    pub start_sha: String,
    pub end_sha: String,
    pub branch_or_main: String,
    pub status: StageStatus,
}

/// How a claim was proven. The order runs from strongest to weakest.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClass {
    Real,
    Partial,
    Fixture,
    Unverified,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketKind {
    Feature,
    Cleanup,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TicketFact {
    pub ticket_id: String,
    pub sequence: u64,
    pub title: String,
    pub kind: TicketKind,
    pub evidence: EvidenceClass,
    /// The commit observed on the target. A `Real` claim without one is
    /// reported as `Unverified`.
    pub delivered_sha: Option<String>,
    /// Full SHAs of the ticket's own commits.
    pub commits: Vec<String>,
}

/// The D19 account a started Run is charged to.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunAccount {
    Worker,
    Review,
    Infrastructure,
    Cleanup,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcome {
    Completed,
    Cancelled,
    Unknown,
    Failed,
}

/// A Run whose model actually started.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunFact {
    pub run_id: String,
    pub sequence: u64,
    pub ticket_id: Option<String>,
    pub vendor: String,
    pub model: String,
    pub account: RunAccount,
    pub is_rework: bool,
    pub outcome: RunOutcome,
    pub duration_ms: Option<u64>,
    /// Millionths of a US dollar. `None` when the vendor reported no cost.
    pub cost_usd_micros: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestKind {
    Rust,
    Browser,
    /// Checks that only exist on one operating system.
    Platform,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Macos,
    Windows,
    Linux,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TestCounts {
    pub passed: u64,
    pub failed: u64,
    pub ignored: u64,
}

/// One execution of a registered test command.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TestRunFact {
    pub event_id: String,
    pub sequence: u64,
    pub kind: TestKind,
    pub platform: Platform,
    pub suite: String,
    pub tested_sha: String,
    /// `None` when the output could not be parsed.
    pub counts: Option<TestCounts>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct RequiredTest {
    pub kind: TestKind,
    pub platform: Platform,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CiFailureCategory {
    Build,
    Test,
    Lint,
    Format,
    GeneratedProtocol,
    Privacy,
    Timeout,
    Infrastructure,
    Unclassified,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum CiConclusion {
    Success,
    Pending,
    Skipped,
    Cancelled,
    Failure { category: CiFailureCategory },
}

/// One CI job attempt. A rerun is a new event.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CiJobFact {
    pub event_id: String,
    pub sequence: u64,
    pub job: String,
    pub platform: Platform,
    pub sha: String,
    pub conclusion: CiConclusion,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approve,
    ApproveWithNits,
    Incomplete,
    RequestChanges,
}

/// A D28 §8 stage review. Counts are the findings still open after it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReviewFact {
    pub review_id: String,
    pub sequence: u64,
    pub reviewed_sha: String,
    pub verdict: ReviewVerdict,
    pub open_p0: u64,
    pub open_p1: u64,
    pub open_p2: u64,
    pub open_p3: u64,
    pub evidence_gaps: Vec<String>,
}

/// D15 stage retrospective totals.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RetrospectiveOutcome {
    pub promoted: u64,
    pub candidates: u64,
    pub conflicts: u64,
    pub check_suggestions: u64,
}

/// Something the project still has to prove. Only `Real` evidence closes it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ObligationFact {
    pub obligation_id: String,
    pub sequence: u64,
    pub description: String,
    pub evidence: EvidenceClass,
}

/// The D28 §7 dispositions, in the order they are listed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthCategory {
    FixNow,
    SafeCleanup,
    WithFeature,
    UserArchitectureDiscussion,
    Observe,
}

/// One code health finding. Unknown fields are refused so that a producer
/// cannot attach a composite score.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CodeHealthCandidate {
    pub candidate_id: String,
    pub sequence: u64,
    pub category: HealthCategory,
    pub evidence: String,
    pub impact: String,
    pub suggestion: String,
    pub recovery_cost: String,
    pub next_review_trigger: String,
    /// Full SHAs of the commits the finding comes from. A finding that comes
    /// only from cleanup commits is not proposed.
    pub source_commits: Vec<String>,
    /// Display only. Neither value affects acceptance or order.
    pub lines: Option<u64>,
    pub churn: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReportInput {
    pub stage: StageIdentity,
    pub tickets: Vec<TicketFact>,
    pub runs: Vec<RunFact>,
    pub required_tests: Vec<RequiredTest>,
    pub tests: Vec<TestRunFact>,
    pub required_ci_platforms: Vec<Platform>,
    pub ci_jobs: Vec<CiJobFact>,
    pub reviews: Vec<StageReviewFact>,
    pub retrospective: Option<RetrospectiveOutcome>,
    pub obligations: Vec<ObligationFact>,
    pub health_candidates: Vec<CodeHealthCandidate>,
    /// Cleanup commits from earlier stages. Those of this stage's cleanup
    /// tickets are added automatically.
    pub prior_cleanup_commits: Vec<String>,
}

// ---------------------------------------------------------------------------
// Report

/// A sum that stays unknown while any part of it is unknown.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Measured {
    /// `None` if any sample is unknown or there are no samples.
    pub total: Option<u64>,
    /// The sum of the known samples, `None` if there are none.
    pub known_subtotal: Option<u64>,
    pub unknown_samples: u64,
}

impl Measured {
    fn from_samples(samples: impl IntoIterator<Item = Option<u64>>) -> Self {
        let mut known: Option<u64> = None;
        let mut unknown_samples = 0;
        for sample in samples {
            // A sum too large to represent is as unknown as a missing one.
            match sample.and_then(|value| known.unwrap_or(0).checked_add(value)) {
                Some(sum) => known = Some(sum),
                None => unknown_samples += 1,
            }
        }
        Self {
            total: known.filter(|_| unknown_samples == 0),
            known_subtotal: known,
            unknown_samples,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TicketLine {
    pub ticket_id: String,
    pub title: String,
    pub kind: TicketKind,
    pub delivered_sha: Option<String>,
}

/// Tickets by evidence class. The classes are never added together.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct TicketSummary {
    pub real: Vec<TicketLine>,
    pub partial: Vec<TicketLine>,
    pub fixture: Vec<TicketLine>,
    pub unverified: Vec<TicketLine>,
}

/// Counts from the latest execution of each suite.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TestTotals {
    pub kind: TestKind,
    /// `None` on a row that adds up every platform.
    pub platform: Option<Platform>,
    pub suites: u64,
    pub passed: Measured,
    pub failed: Measured,
    pub ignored: Measured,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct QualitySummary {
    pub tests_by_kind: Vec<TestTotals>,
    pub tests_by_platform: Vec<TestTotals>,
    pub rework_runs: u64,
    pub ci_jobs: u64,
    pub ci_failures: BTreeMap<CiFailureCategory, u64>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct UsageRow {
    pub vendor: String,
    /// `None` on a row that adds up every model of the vendor.
    pub model: Option<String>,
    pub runs: u64,
    pub reworks: u64,
    pub failures: u64,
    pub unknown_outcomes: u64,
    pub duration_ms: Measured,
    pub cost_usd_micros: Measured,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct UsageSummary {
    pub by_model: Vec<UsageRow>,
    pub by_vendor: Vec<UsageRow>,
    pub runs_by_account: BTreeMap<RunAccount, u64>,
}

/// D19 cleanup account for one stage.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CleanupAllowance {
    pub max_cleanup_tickets: u64,
    pub max_cleanup_runs: u64,
    pub used_tickets: u64,
    pub used_runs: u64,
}

impl CleanupAllowance {
    pub fn new(used_tickets: u64, used_runs: u64) -> Self {
        Self {
            max_cleanup_tickets: MAX_CLEANUP_TICKETS,
            max_cleanup_runs: MAX_CLEANUP_RUNS,
            used_tickets,
            used_runs,
        }
    }

    pub fn is_exceeded(&self) -> bool {
        self.used_tickets > self.max_cleanup_tickets || self.used_runs > self.max_cleanup_runs
    }

    /// Whether another Run may start on an already open cleanup ticket.
    pub fn may_start_run(&self) -> bool {
        !self.is_exceeded() && self.used_runs < self.max_cleanup_runs
    }

    pub fn may_open_ticket(&self) -> bool {
        self.may_start_run() && self.used_tickets < self.max_cleanup_tickets
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum CandidateRefusal {
    MissingField { field: String },
    InvalidSourceCommit,
    CleanupCommitOnly,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RefusedCandidate {
    pub candidate_id: String,
    pub refusal: CandidateRefusal,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CodeHealthSummary {
    /// At most [`MAX_CLEANUP_CANDIDATES`], by category and then ID.
    pub candidates: Vec<CodeHealthCandidate>,
    /// Valid candidates beyond the cap.
    pub omitted: u64,
    pub refused: Vec<RefusedCandidate>,
    pub allowance: CleanupAllowance,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CarryoverItem {
    pub id: String,
    pub description: String,
    pub evidence: EvidenceClass,
}

/// Evidence that is absent, out of date or contradictory.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "gap", rename_all = "snake_case")]
pub enum EvidenceGap {
    TestRequirementsNotDeclared,
    CiRequirementsNotDeclared,
    MissingPlatformTests {
        kind: TestKind,
        platform: Platform,
    },
    ZeroTests {
        kind: TestKind,
        platform: Platform,
        suite: String,
    },
    UnknownTestCounts {
        kind: TestKind,
        platform: Platform,
        suite: String,
    },
    StaleTests {
        kind: TestKind,
        platform: Platform,
        suite: String,
        tested_sha: String,
    },
    MissingCi {
        platform: Platform,
    },
    CiNotGreen {
        platform: Platform,
        job: String,
    },
    RealClaimWithoutDelivery {
        ticket_id: String,
    },
    StageReviewMissing,
    StageReviewStale {
        reviewed_sha: String,
    },
    ApprovedWithBlockingFindings,
    RetrospectiveMissing,
    ConflictingFacts {
        fact: String,
        id: String,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct StageReport {
    pub stage: StageIdentity,
    pub tickets: TicketSummary,
    pub quality: QualitySummary,
    pub usage: UsageSummary,
    pub review: Option<StageReviewFact>,
    pub retrospective: Option<RetrospectiveOutcome>,
    pub evidence_gaps: Vec<EvidenceGap>,
    pub carryover: Vec<CarryoverItem>,
    pub code_health: CodeHealthSummary,
}

// ---------------------------------------------------------------------------
// Replay handling

trait Fact: Clone + PartialEq + Serialize {
    const NAME: &'static str;
    fn id(&self) -> &str;
    fn sequence(&self) -> u64;
    /// Higher is less favourable. Used only when facts contradict each other.
    fn caution(&self) -> u64;
}

macro_rules! fact {
    ($type:ty, $name:literal, $id:ident, $caution:expr) => {
        impl Fact for $type {
            const NAME: &'static str = $name;
            fn id(&self) -> &str {
                &self.$id
            }
            fn sequence(&self) -> u64 {
                self.sequence
            }
            fn caution(&self) -> u64 {
                let caution: fn(&Self) -> u64 = $caution;
                caution(self)
            }
        }
    };
}

fact!(TicketFact, "ticket", ticket_id, |t| t.evidence as u64);
fact!(RunFact, "run", run_id, |r| r.outcome as u64);
fact!(TestRunFact, "test run", event_id, |t| {
    match t.counts {
        Some(counts) if counts.failed > 0 => 2,
        Some(_) => 0,
        None => 1,
    }
});
fact!(CiJobFact, "CI job", event_id, |c| {
    match c.conclusion {
        CiConclusion::Success => 0,
        CiConclusion::Failure { .. } => 2,
        _ => 1,
    }
});
fact!(StageReviewFact, "stage review", review_id, |r| {
    r.verdict as u64
});
fact!(ObligationFact, "obligation", obligation_id, |o| {
    o.evidence as u64
});
fact!(
    CodeHealthCandidate,
    "code health candidate",
    candidate_id,
    |_| 0
);

/// Keep the current fact for each key, whatever the input order. Different
/// facts at the same sequence are a contradiction: the least favourable one is
/// kept and the contradiction is reported.
fn current<T: Fact, K: Ord>(
    facts: &[T],
    key: impl Fn(&T) -> K,
    gaps: &mut BTreeSet<EvidenceGap>,
) -> Vec<T> {
    let rank = |fact: &T| {
        (
            fact.caution(),
            serde_json::to_string(fact).unwrap_or_default(),
        )
    };
    let mut kept: BTreeMap<K, (&T, bool)> = BTreeMap::new();
    for fact in facts {
        let slot = kept.entry(key(fact)).or_insert((fact, false));
        if fact.sequence() > slot.0.sequence() {
            *slot = (fact, false);
        } else if fact.sequence() == slot.0.sequence() && fact != slot.0 {
            slot.1 = true;
            if rank(fact) > rank(slot.0) {
                slot.0 = fact;
            }
        }
    }
    kept.into_values()
        .map(|(fact, contradicted)| {
            if contradicted {
                gaps.insert(EvidenceGap::ConflictingFacts {
                    fact: T::NAME.into(),
                    id: fact.id().into(),
                });
            }
            fact.clone()
        })
        .collect()
}

fn by_id<T: Fact>(facts: &[T], gaps: &mut BTreeSet<EvidenceGap>) -> Vec<T> {
    current(facts, |fact| fact.id().to_owned(), gaps)
}

// ---------------------------------------------------------------------------
// Aggregation

/// Rebuild the stage report from execution facts.
///
/// Refuses input whose stage or cleanup commits cannot be identified exactly,
/// because staleness and the cleanup recursion rule depend on them.
pub fn build_stage_report(input: &StageReportInput) -> Result<StageReport> {
    validate(input)?;
    let mut gaps = BTreeSet::new();
    let end_sha = input.stage.end_sha.as_str();

    let ticket_facts = by_id(&input.tickets, &mut gaps);
    let mut runs = by_id(&input.runs, &mut gaps);
    let cleanup_tickets: BTreeSet<&str> = ticket_facts
        .iter()
        .filter(|ticket| ticket.kind == TicketKind::Cleanup)
        .map(|ticket| ticket.ticket_id.as_str())
        .collect();
    // D19: Worker Runs on a cleanup ticket, rework included, are cleanup Runs.
    for run in &mut runs {
        let on_cleanup = run
            .ticket_id
            .as_deref()
            .is_some_and(|id| cleanup_tickets.contains(id));
        if on_cleanup && run.account == RunAccount::Worker {
            run.account = RunAccount::Cleanup;
        }
    }

    let mut carryover: Vec<CarryoverItem> = by_id(&input.obligations, &mut gaps)
        .into_iter()
        .filter(|obligation| obligation.evidence != EvidenceClass::Real)
        .map(|obligation| CarryoverItem {
            id: obligation.obligation_id,
            description: obligation.description,
            evidence: obligation.evidence,
        })
        .collect();
    let tickets = summarize_tickets(&ticket_facts, &mut carryover, &mut gaps);

    let quality = summarize_quality(input, &runs, end_sha, &mut gaps);
    let review = current(&input.reviews, |_| (), &mut gaps).pop();
    match &review {
        None => {
            gaps.insert(EvidenceGap::StageReviewMissing);
        }
        Some(review) => {
            if review.reviewed_sha != end_sha {
                gaps.insert(EvidenceGap::StageReviewStale {
                    reviewed_sha: review.reviewed_sha.clone(),
                });
            }
            let approved = matches!(
                review.verdict,
                ReviewVerdict::Approve | ReviewVerdict::ApproveWithNits
            );
            if approved && (review.open_p0 > 0 || review.open_p1 > 0) {
                gaps.insert(EvidenceGap::ApprovedWithBlockingFindings);
            }
        }
    }
    if input.retrospective.is_none() {
        gaps.insert(EvidenceGap::RetrospectiveMissing);
    }
    let code_health = summarize_health(input, &cleanup_tickets, &runs, &mut gaps);

    Ok(StageReport {
        stage: input.stage.clone(),
        tickets,
        quality,
        usage: summarize_usage(&runs),
        review,
        retrospective: input.retrospective,
        evidence_gaps: gaps.into_iter().collect(),
        carryover,
        code_health,
    })
}

fn validate(input: &StageReportInput) -> Result<()> {
    let refuse = |message: &str| Err(Error::Refused(message.into()));
    if input.stage.stage_id.trim().is_empty() || input.stage.branch_or_main.trim().is_empty() {
        return refuse("The stage report needs a stage ID and a branch");
    }
    if !is_full_oid(&input.stage.start_sha) || !is_full_oid(&input.stage.end_sha) {
        return refuse("The stage report needs full start and end commit SHAs");
    }
    if !cleanup_commits(input).all(is_full_oid) {
        return refuse("Every cleanup commit must be a full commit SHA");
    }
    Ok(())
}

/// Every commit ever recorded for a cleanup ticket, superseded facts included.
/// The delivered commit counts too: a rebase or squash gives it a new SHA.
fn cleanup_commits(input: &StageReportInput) -> impl Iterator<Item = &str> {
    input
        .tickets
        .iter()
        .filter(|ticket| ticket.kind == TicketKind::Cleanup)
        .flat_map(|ticket| ticket.commits.iter().chain(&ticket.delivered_sha))
        .chain(&input.prior_cleanup_commits)
        .map(String::as_str)
}

fn summarize_tickets(
    facts: &[TicketFact],
    carryover: &mut Vec<CarryoverItem>,
    gaps: &mut BTreeSet<EvidenceGap>,
) -> TicketSummary {
    let mut summary = TicketSummary::default();
    for ticket in facts {
        let mut evidence = ticket.evidence;
        let delivered = ticket.delivered_sha.as_deref().is_some_and(is_full_oid);
        if evidence == EvidenceClass::Real && !delivered {
            evidence = EvidenceClass::Unverified;
            gaps.insert(EvidenceGap::RealClaimWithoutDelivery {
                ticket_id: ticket.ticket_id.clone(),
            });
        }
        let group = match evidence {
            EvidenceClass::Real => &mut summary.real,
            EvidenceClass::Partial => &mut summary.partial,
            EvidenceClass::Fixture => &mut summary.fixture,
            EvidenceClass::Unverified => &mut summary.unverified,
        };
        group.push(TicketLine {
            ticket_id: ticket.ticket_id.clone(),
            title: ticket.title.clone(),
            kind: ticket.kind,
            delivered_sha: ticket.delivered_sha.clone(),
        });
        if evidence != EvidenceClass::Real {
            carryover.push(CarryoverItem {
                id: format!("ticket:{}", ticket.ticket_id),
                description: format!("Real delivery not proven: {}", ticket.title),
                evidence,
            });
        }
    }
    summary
}

fn summarize_quality(
    input: &StageReportInput,
    runs: &[RunFact],
    end_sha: &str,
    gaps: &mut BTreeSet<EvidenceGap>,
) -> QualitySummary {
    // A rerun replaces the earlier result of the same suite on that platform.
    let tests = by_id(&input.tests, gaps);
    let tests = current(&tests, |t| (t.kind, t.platform, t.suite.clone()), gaps);
    for test in &tests {
        let (kind, platform, suite) = (test.kind, test.platform, test.suite.clone());
        match test.counts {
            None => {
                gaps.insert(EvidenceGap::UnknownTestCounts {
                    kind,
                    platform,
                    suite: suite.clone(),
                });
            }
            Some(counts) if counts.passed == 0 && counts.failed == 0 => {
                gaps.insert(EvidenceGap::ZeroTests {
                    kind,
                    platform,
                    suite: suite.clone(),
                });
            }
            Some(_) => {}
        }
        if test.tested_sha != end_sha {
            gaps.insert(EvidenceGap::StaleTests {
                kind,
                platform,
                suite,
                tested_sha: test.tested_sha.clone(),
            });
        }
    }
    if input.required_tests.is_empty() {
        gaps.insert(EvidenceGap::TestRequirementsNotDeclared);
    }
    for required in &input.required_tests {
        let RequiredTest { kind, platform } = *required;
        if !tests
            .iter()
            .any(|t| t.kind == kind && t.platform == platform)
        {
            gaps.insert(EvidenceGap::MissingPlatformTests { kind, platform });
        }
    }

    let ci_jobs = by_id(&input.ci_jobs, gaps);
    let mut ci_failures = BTreeMap::new();
    for job in &ci_jobs {
        if let CiConclusion::Failure { category } = job.conclusion {
            *ci_failures.entry(category).or_insert(0) += 1;
        }
    }
    // Only CI of the exact end commit proves the stage.
    let at_end: Vec<CiJobFact> = ci_jobs
        .iter()
        .filter(|job| job.sha == end_sha)
        .cloned()
        .collect();
    let at_end = current(&at_end, |job| (job.platform, job.job.clone()), gaps);
    if input.required_ci_platforms.is_empty() {
        gaps.insert(EvidenceGap::CiRequirementsNotDeclared);
    }
    for &platform in &input.required_ci_platforms {
        if !at_end.iter().any(|job| job.platform == platform) {
            gaps.insert(EvidenceGap::MissingCi { platform });
        }
    }
    for job in &at_end {
        if job.conclusion != CiConclusion::Success {
            gaps.insert(EvidenceGap::CiNotGreen {
                platform: job.platform,
                job: job.job.clone(),
            });
        }
    }

    QualitySummary {
        tests_by_kind: test_totals(&tests, |t| (t.kind, None)),
        tests_by_platform: test_totals(&tests, |t| (t.kind, Some(t.platform))),
        rework_runs: count(runs, |run| run.is_rework),
        ci_jobs: ci_jobs.len() as u64,
        ci_failures,
    }
}

fn test_totals(
    tests: &[TestRunFact],
    key: impl Fn(&TestRunFact) -> (TestKind, Option<Platform>),
) -> Vec<TestTotals> {
    let sum = |group: &[&TestRunFact], field: fn(TestCounts) -> u64| {
        Measured::from_samples(group.iter().map(|test| test.counts.map(field)))
    };
    group_by(tests, key)
        .into_iter()
        .map(|((kind, platform), group)| TestTotals {
            kind,
            platform,
            suites: group.len() as u64,
            passed: sum(&group, |counts| counts.passed),
            failed: sum(&group, |counts| counts.failed),
            ignored: sum(&group, |counts| counts.ignored),
        })
        .collect()
}

fn summarize_usage(runs: &[RunFact]) -> UsageSummary {
    let mut runs_by_account = BTreeMap::new();
    for run in runs {
        *runs_by_account.entry(run.account).or_insert(0) += 1;
    }
    UsageSummary {
        by_model: usage_rows(runs, |run| (run.vendor.clone(), Some(run.model.clone()))),
        by_vendor: usage_rows(runs, |run| (run.vendor.clone(), None)),
        runs_by_account,
    }
}

fn usage_rows(
    runs: &[RunFact],
    key: impl Fn(&RunFact) -> (String, Option<String>),
) -> Vec<UsageRow> {
    group_by(runs, key)
        .into_iter()
        .map(|((vendor, model), group)| UsageRow {
            vendor,
            model,
            runs: group.len() as u64,
            reworks: count(&group, |run| run.is_rework),
            failures: count(&group, |run| run.outcome == RunOutcome::Failed),
            unknown_outcomes: count(&group, |run| run.outcome == RunOutcome::Unknown),
            duration_ms: Measured::from_samples(group.iter().map(|run| run.duration_ms)),
            cost_usd_micros: Measured::from_samples(group.iter().map(|run| run.cost_usd_micros)),
        })
        .collect()
}

fn summarize_health(
    input: &StageReportInput,
    cleanup_tickets: &BTreeSet<&str>,
    runs: &[RunFact],
    gaps: &mut BTreeSet<EvidenceGap>,
) -> CodeHealthSummary {
    let cleanup: BTreeSet<&str> = cleanup_commits(input).collect();
    let mut candidates = Vec::new();
    let mut refused = Vec::new();
    for candidate in by_id(&input.health_candidates, gaps) {
        match refusal(&candidate, &cleanup) {
            None => candidates.push(candidate),
            Some(refusal) => refused.push(RefusedCandidate {
                candidate_id: candidate.candidate_id,
                refusal,
            }),
        }
    }
    candidates.sort_by(|a, b| (a.category, &a.candidate_id).cmp(&(b.category, &b.candidate_id)));
    let omitted = candidates.len().saturating_sub(MAX_CLEANUP_CANDIDATES) as u64;
    candidates.truncate(MAX_CLEANUP_CANDIDATES);

    let cleanup_runs = runs.iter().filter(|run| run.account == RunAccount::Cleanup);
    // A cleanup Run proves its ticket was opened even if the ticket is absent.
    let mut used_tickets = cleanup_tickets.clone();
    used_tickets.extend(
        cleanup_runs
            .clone()
            .filter_map(|run| run.ticket_id.as_deref()),
    );
    CodeHealthSummary {
        candidates,
        omitted,
        refused,
        allowance: CleanupAllowance::new(used_tickets.len() as u64, cleanup_runs.count() as u64),
    }
}

fn refusal(
    candidate: &CodeHealthCandidate,
    cleanup_commits: &BTreeSet<&str>,
) -> Option<CandidateRefusal> {
    let missing = [
        ("candidate_id", &candidate.candidate_id),
        ("evidence", &candidate.evidence),
        ("impact", &candidate.impact),
        ("suggestion", &candidate.suggestion),
        ("recovery_cost", &candidate.recovery_cost),
        ("next_review_trigger", &candidate.next_review_trigger),
    ]
    .into_iter()
    .find(|(_, value)| value.trim().is_empty())
    .map(|(field, _)| field)
    .or(candidate
        .source_commits
        .is_empty()
        .then_some("source_commits"));
    if let Some(field) = missing {
        return Some(CandidateRefusal::MissingField {
            field: field.into(),
        });
    }
    // An abbreviated SHA would slip past the recursion check below.
    if !candidate.source_commits.iter().all(|sha| is_full_oid(sha)) {
        return Some(CandidateRefusal::InvalidSourceCommit);
    }
    candidate
        .source_commits
        .iter()
        .all(|sha| cleanup_commits.contains(sha.as_str()))
        .then_some(CandidateRefusal::CleanupCommitOnly)
}

fn group_by<T, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> BTreeMap<K, Vec<&T>> {
    let mut groups: BTreeMap<K, Vec<&T>> = BTreeMap::new();
    for item in items {
        groups.entry(key(item)).or_default().push(item);
    }
    groups
}

fn count<T: std::borrow::Borrow<RunFact>>(runs: &[T], keep: impl Fn(&RunFact) -> bool) -> u64 {
    runs.iter().filter(|run| keep((*run).borrow())).count() as u64
}

// ---------------------------------------------------------------------------
// Live ledger

/// One `pr_gates` row. `merged_at` is when the ledger recorded the merge.
struct GateRow {
    id: String,
    ticket_id: String,
    job_branch: bool,
    branch: String,
    base_branch: Option<String>,
    status: String,
    merged_sha: Option<String>,
    merged_at: Option<String>,
}

struct TicketRow {
    id: String,
    title: String,
    status: String,
    created_at: String,
    updated_at: String,
}

struct RunRow {
    fact: RunFact,
    result_sha: Option<String>,
    base_branch: String,
}

struct LessonRow {
    status: String,
    conflict: bool,
    created_at: String,
}

struct LedgerRows {
    tickets: Vec<TicketRow>,
    runs: Vec<RunRow>,
    /// Oldest first.
    gates: Vec<GateRow>,
    lessons: Vec<LessonRow>,
}

/// Build the stage report from the `tickets`, `runs`, `pr_gates` and
/// `memory_items` of one project.
///
/// Only a merged `job_branch` gate proves a real delivery. A merged `per_run`
/// gate published one Run and counts as partial. The ledger has no stage table,
/// so the stage is bounded by the job merges recorded at `start_sha` and
/// `end_sha`. A boundary without such a merge, and every fact the ledger does
/// not record, is listed as carryover instead of being guessed.
pub fn collect_stage_report_from_store(
    store: &Store,
    repo_cwd: &str,
    stage_id: &str,
    start_sha: &str,
    end_sha: &str,
) -> Result<StageReport> {
    let rows = read_ledger(store, repo_cwd)?
        .ok_or_else(|| Error::Refused("The stage report needs a registered project".into()))?;
    build_stage_report(&ledger_input(rows, stage_id, start_sha, end_sha))
}

/// `None` if the project is not registered.
fn read_ledger(store: &Store, repo_cwd: &str) -> Result<Option<LedgerRows>> {
    let read = store.read(|db| {
        // One transaction, so that all tables show the same moment.
        let db = db.unchecked_transaction()?;
        let known: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE role='hub' AND repo_cwd=?1)",
            [repo_cwd],
            |r| r.get(0),
        )?;
        if !known {
            return Ok(None);
        }
        let tickets = db
            .prepare(
                "SELECT id,title,status,created_at,updated_at FROM tickets
                 WHERE repo_cwd=?1 ORDER BY rowid",
            )?
            .query_map([repo_cwd], |r| {
                Ok(TicketRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    status: r.get(2)?,
                    created_at: r.get(3)?,
                    updated_at: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        // Only Runs whose model started. A turn without a readable end leaves
        // the duration unknown.
        let runs = db
            .prepare(
                "SELECT r.id,r.rowid,r.ticket_id,r.vendor,
                        COALESCE(NULLIF(r.model,''),'unknown'),r.review_only,r.status,
                        r.result_sha,r.base_branch,
                        (SELECT CASE WHEN COUNT(*)=COUNT(julianday(t.ended_at)-julianday(t.started_at))
                             THEN CAST(ROUND(SUM(julianday(t.ended_at)-julianday(t.started_at))*86400000)
                                  AS INTEGER) END
                         FROM turns t WHERE t.run_id=r.id AND t.phase='authorized'
                             AND t.end_reason IS NOT 'never_started'),
                        (SELECT a.status FROM attempts a WHERE a.run_id=r.id
                         ORDER BY a.attempt_no DESC LIMIT 1)
                 FROM runs r
                 WHERE r.repo_cwd=?1 AND EXISTS(SELECT 1 FROM turns t WHERE t.run_id=r.id
                     AND t.phase='authorized' AND t.end_reason IS NOT 'never_started')
                 ORDER BY r.rowid",
            )?
            .query_map([repo_cwd], |r| {
                let status: String = r.get(6)?;
                let attempt: Option<String> = r.get(10)?;
                Ok(RunRow {
                    fact: RunFact {
                        run_id: r.get(0)?,
                        sequence: r.get(1)?,
                        ticket_id: r.get(2)?,
                        vendor: r.get(3)?,
                        model: r.get(4)?,
                        account: if r.get(5)? {
                            RunAccount::Review
                        } else {
                            RunAccount::Worker
                        },
                        is_rework: false,
                        outcome: match (status.as_str(), attempt.as_deref()) {
                            ("done", _) => RunOutcome::Completed,
                            ("failed", _) => RunOutcome::Failed,
                            ("interrupted", Some("cancelled")) => RunOutcome::Cancelled,
                            _ => RunOutcome::Unknown,
                        },
                        duration_ms: r
                            .get::<_, Option<i64>>(9)?
                            .and_then(|ms| u64::try_from(ms).ok()),
                        cost_usd_micros: None,
                    },
                    result_sha: r.get(7)?,
                    base_branch: r.get(8)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        // A local merge happens at its approval; a hosted one is observed later.
        let gates = db
            .prepare(
                "SELECT g.id,g.ticket_id,g.kind='job_branch',COALESCE(g.job_branch,g.branch),
                        g.base_branch,g.status,g.merged_sha,
                        CASE WHEN g.status='merged' THEN
                            CASE WHEN g.pr_number IS NULL THEN COALESCE(g.approved_at,g.updated_at)
                                 ELSE g.updated_at END END
                 FROM pr_gates g JOIN tickets t ON t.id=g.ticket_id
                 WHERE t.repo_cwd=?1 ORDER BY g.rowid",
            )?
            .query_map([repo_cwd], |r| {
                Ok(GateRow {
                    id: r.get(0)?,
                    ticket_id: r.get(1)?,
                    job_branch: r.get(2)?,
                    branch: r.get(3)?,
                    base_branch: r.get(4)?,
                    status: r.get(5)?,
                    merged_sha: r.get(6)?,
                    merged_at: r.get(7)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        let lessons = db
            .prepare(
                "SELECT status,COALESCE(json_extract(evidence_json,'$.curation_state')='conflict',0),
                        created_at
                 FROM memory_items
                 WHERE repo_cwd=?1 AND status IN ('verified','candidate')
                     AND CASE WHEN json_valid(evidence_json)
                         THEN json_extract(evidence_json,'$.source')='stage_retrospective' ELSE 0 END",
            )?
            .query_map([repo_cwd], |r| {
                Ok(LessonRow {
                    status: r.get(0)?,
                    conflict: r.get(1)?,
                    created_at: r.get(2)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        Ok(Some(LedgerRows {
            tickets,
            runs,
            gates,
            lessons,
        }))
    });
    read.map_err(|_| Error::Store)
}

fn ledger_input(
    rows: LedgerRows,
    stage_id: &str,
    start_sha: &str,
    end_sha: &str,
) -> StageReportInput {
    let LedgerRows {
        tickets,
        runs,
        gates,
        lessons,
    } = rows;
    let merge_of = |sha: &str| {
        gates
            .iter()
            .filter(|g| g.job_branch && g.merged_sha.as_deref() == Some(sha))
            .find_map(|g| g.merged_at.clone())
    };
    let (start, end) = (merge_of(start_sha), merge_of(end_sha));
    // Ledger times share one fixed-width UTC format, so text order is time order.
    let before_stage = |at: &str| start.as_deref().is_some_and(|start| at <= start);
    let after_stage = |at: &str| end.as_deref().is_some_and(|end| at > end);

    let mut obligations = vec![obligation(
        "ledger:unrecorded".into(),
        "The ledger does not record Run cost, rework, cleanup tickets or check suggestions; \
         read their zero counts as unknown"
            .into(),
    )];
    for (name, sha, found) in [("start", start_sha, &start), ("end", end_sha, &end)] {
        if found.is_none() {
            obligations.push(obligation(
                format!("stage:{name}"),
                format!("No job merge is recorded at the stage {name} {sha}; work outside the stage may be listed"),
            ));
        }
    }

    let mut facts = Vec::new();
    let mut in_stage = BTreeSet::new();
    let mut blocked = false;
    let mut awaiting_user = false;
    let mut unfinished = false;
    for (index, ticket) in tickets.iter().enumerate() {
        let own: Vec<&GateRow> = gates.iter().filter(|g| g.ticket_id == ticket.id).collect();
        let merged = |job_branch: bool| {
            own.iter().rev().find(|g| {
                g.job_branch == job_branch
                    && g.merged_at.as_deref().is_some_and(|at| !after_stage(at))
            })
        };
        let job_merge = merged(true);
        let settled_at = match job_merge {
            Some(gate) => gate.merged_at.as_deref(),
            None => matches!(ticket.status.as_str(), "done" | "cancelled")
                .then_some(ticket.updated_at.as_str()),
        };
        if settled_at.is_some_and(before_stage) || after_stage(&ticket.created_at) {
            continue;
        }
        in_stage.insert(ticket.id.as_str());
        let withdrawn = matches!(ticket.status.as_str(), "proposed" | "cancelled");
        if withdrawn && job_merge.is_none() {
            continue;
        }

        // A later gate for the same branch replaces an earlier one.
        let mut latest: BTreeMap<(bool, &str), &GateRow> = BTreeMap::new();
        for gate in &own {
            latest.insert((gate.job_branch, gate.branch.as_str()), gate);
        }
        for gate in latest.into_values() {
            if matches!(
                gate.status.as_str(),
                "escalated" | "failed" | "scope_violation"
            ) {
                let kind = if gate.job_branch {
                    "job_branch"
                } else {
                    "per_run"
                };
                blocked = true;
                obligations.push(obligation(
                    format!("gate:{}", gate.id),
                    format!("The {kind} gate of ticket {} is {}", ticket.id, gate.status),
                ));
            }
        }
        awaiting_user |= ticket.status == "blocked_on_user";
        unfinished |= ticket.status == "active";

        let (evidence, gate) = match (job_merge, merged(false)) {
            (Some(gate), _) => (EvidenceClass::Real, Some(gate)),
            (None, Some(gate)) => (EvidenceClass::Partial, Some(gate)),
            (None, None) => (EvidenceClass::Unverified, None),
        };
        facts.push(TicketFact {
            ticket_id: ticket.id.clone(),
            sequence: index as u64,
            title: ticket.title.clone(),
            kind: TicketKind::Feature,
            evidence,
            delivered_sha: gate.and_then(|g| g.merged_sha.clone()),
            commits: runs
                .iter()
                .filter(|r| r.fact.ticket_id.as_deref() == Some(ticket.id.as_str()))
                .filter(|r| r.fact.account == RunAccount::Worker)
                .filter_map(|r| r.result_sha.clone())
                .filter(|sha| is_full_oid(sha))
                .collect(),
        });
    }

    let runs: Vec<RunRow> = runs
        .into_iter()
        .filter(|r| {
            r.fact
                .ticket_id
                .as_deref()
                .is_some_and(|id| in_stage.contains(id))
        })
        .collect();
    let branches: BTreeSet<&str> = gates
        .iter()
        .filter(|g| g.job_branch && in_stage.contains(g.ticket_id.as_str()))
        .filter_map(|g| g.base_branch.as_deref())
        .chain(runs.iter().map(|r| r.base_branch.as_str()))
        .filter(|branch| !branch.trim().is_empty())
        .collect();
    let branch_or_main = if branches.is_empty() {
        "unknown".to_owned()
    } else {
        branches.into_iter().collect::<Vec<_>>().join(", ")
    };

    let lessons: Vec<_> = lessons
        .iter()
        .filter(|l| !before_stage(&l.created_at))
        .collect();
    let lesson_count =
        |keep: fn(&LessonRow) -> bool| lessons.iter().filter(|l| keep(l)).count() as u64;
    let retrospective = (!lessons.is_empty()).then(|| RetrospectiveOutcome {
        promoted: lesson_count(|l| l.status == "verified"),
        candidates: lesson_count(|l| l.status == "candidate" && !l.conflict),
        conflicts: lesson_count(|l| l.status == "candidate" && l.conflict),
        check_suggestions: 0,
    });

    StageReportInput {
        stage: StageIdentity {
            stage_id: stage_id.into(),
            start_sha: start_sha.into(),
            end_sha: end_sha.into(),
            branch_or_main,
            // Only the user completes a stage, and the ledger does not say so.
            status: if blocked {
                StageStatus::Blocked
            } else if awaiting_user || !(unfinished || facts.is_empty()) {
                StageStatus::AwaitingUser
            } else {
                StageStatus::InProgress
            },
        },
        tickets: facts,
        runs: runs.into_iter().map(|r| r.fact).collect(),
        required_tests: Vec::new(),
        tests: Vec::new(),
        required_ci_platforms: Vec::new(),
        ci_jobs: Vec::new(),
        reviews: Vec::new(),
        retrospective,
        obligations,
        health_candidates: Vec::new(),
        prior_cleanup_commits: Vec::new(),
    }
}

fn obligation(obligation_id: String, description: String) -> ObligationFact {
    ObligationFact {
        obligation_id,
        sequence: 0,
        description,
        evidence: EvidenceClass::Unverified,
    }
}

// ---------------------------------------------------------------------------
// Markdown

macro_rules! labels {
    ($type:ty { $($variant:ident => $label:literal),+ $(,)? }) => {
        impl fmt::Display for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self { $(Self::$variant => $label),+ })
            }
        }
    };
}

labels!(StageStatus {
    InProgress => "in progress",
    AwaitingUser => "awaiting user",
    Blocked => "blocked",
    Completed => "completed",
});
labels!(EvidenceClass {
    Real => "real",
    Partial => "partial",
    Fixture => "fixture",
    Unverified => "unverified",
});
labels!(TestKind { Rust => "Rust", Browser => "browser", Platform => "platform" });
labels!(Platform { Macos => "macOS", Windows => "Windows", Linux => "Linux" });
labels!(RunAccount {
    Worker => "worker",
    Review => "review",
    Infrastructure => "infrastructure",
    Cleanup => "cleanup",
});
labels!(CiFailureCategory {
    Build => "build",
    Test => "test",
    Lint => "lint",
    Format => "format",
    GeneratedProtocol => "generated protocol",
    Privacy => "privacy",
    Timeout => "timeout",
    Infrastructure => "infrastructure",
    Unclassified => "unclassified",
});
labels!(ReviewVerdict {
    Approve => "APPROVE",
    ApproveWithNits => "APPROVE WITH NITS",
    Incomplete => "INCOMPLETE",
    RequestChanges => "REQUEST CHANGES",
});
labels!(HealthCategory {
    FixNow => "Fix now",
    SafeCleanup => "Safe cleanup",
    WithFeature => "With feature",
    UserArchitectureDiscussion => "User architecture discussion",
    Observe => "Observe",
});

impl fmt::Display for EvidenceGap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TestRequirementsNotDeclared => f.write_str(
                "No required test platforms were declared, so missing ones cannot be detected",
            ),
            Self::CiRequirementsNotDeclared => f.write_str(
                "No required CI platforms were declared, so missing ones cannot be detected",
            ),
            Self::MissingPlatformTests { kind, platform } => {
                write!(f, "Missing platform: no {kind} test result for {platform}")
            }
            Self::ZeroTests {
                kind,
                platform,
                suite,
            } => write!(
                f,
                "Zero tests: {kind} suite {} ran no tests on {platform}",
                text(suite)
            ),
            Self::UnknownTestCounts {
                kind,
                platform,
                suite,
            } => write!(
                f,
                "Unknown counts: {kind} suite {} on {platform}",
                text(suite)
            ),
            Self::StaleTests {
                kind,
                platform,
                suite,
                tested_sha,
            } => write!(
                f,
                "Not tested at the end commit: {kind} suite {} on {platform} ran at {}",
                text(suite),
                short(tested_sha)
            ),
            Self::MissingCi { platform } => {
                write!(f, "Missing platform: no {platform} CI for the end commit")
            }
            Self::CiNotGreen { platform, job } => write!(
                f,
                "CI job {} on {platform} is not green for the end commit",
                text(job)
            ),
            Self::RealClaimWithoutDelivery { ticket_id } => write!(
                f,
                "Ticket {} claims real delivery without a delivered commit",
                text(ticket_id)
            ),
            Self::StageReviewMissing => f.write_str("No independent stage review is recorded"),
            Self::StageReviewStale { reviewed_sha } => write!(
                f,
                "The stage review covers {}, not the end commit",
                short(reviewed_sha)
            ),
            Self::ApprovedWithBlockingFindings => {
                f.write_str("The stage review approves while P0 or P1 findings are open")
            }
            Self::RetrospectiveMissing => f.write_str("No stage retrospective is recorded"),
            Self::ConflictingFacts { fact, id } => write!(
                f,
                "Contradictory {fact} facts for {}; the least favourable is shown",
                text(id)
            ),
        }
    }
}

/// Render the report as Markdown. The same report always gives the same text.
pub fn render_stage_report_markdown(report: &StageReport) -> String {
    let mut out = String::new();
    // Writing to a String cannot fail.
    let _ = write_markdown(&mut out, report);
    out
}

fn write_markdown(out: &mut String, report: &StageReport) -> fmt::Result {
    let stage = &report.stage;
    writeln!(out, "## Stage report: {}\n", text(&stage.stage_id))?;
    writeln!(
        out,
        "Status: {} · Branch: {} · Commits: {}..{}\n",
        stage.status,
        text(&stage.branch_or_main),
        short(&stage.start_sha),
        short(&stage.end_sha)
    )?;

    writeln!(out, "### Tickets\n")?;
    for (label, tickets) in [
        ("Real", &report.tickets.real),
        ("Partial", &report.tickets.partial),
        ("Fixture (not real delivery)", &report.tickets.fixture),
        ("Unverified", &report.tickets.unverified),
    ] {
        writeln!(out, "**{label}: {}**\n", tickets.len())?;
        for ticket in tickets {
            write!(
                out,
                "- {}: {}",
                text(&ticket.ticket_id),
                text(&ticket.title)
            )?;
            if ticket.kind == TicketKind::Cleanup {
                write!(out, " (cleanup)")?;
            }
            if let Some(sha) = &ticket.delivered_sha {
                write!(out, " @ {}", short(sha))?;
            }
            writeln!(out)?;
        }
        if !tickets.is_empty() {
            writeln!(out)?;
        }
    }

    writeln!(out, "### Evidence gaps\n")?;
    bullets(out, report.evidence_gaps.iter().map(ToString::to_string))?;

    writeln!(out, "### Tests and CI\n")?;
    let quality = &report.quality;
    if quality.tests_by_kind.is_empty() {
        writeln!(out, "No test results are recorded.\n")?;
    } else {
        writeln!(
            out,
            "| Tests | Platform | Suites | Passed | Failed | Ignored |"
        )?;
        writeln!(out, "|---|---|---:|---:|---:|---:|")?;
        for row in quality
            .tests_by_platform
            .iter()
            .chain(&quality.tests_by_kind)
        {
            let platform = row
                .platform
                .map_or_else(|| "all (executions)".into(), |p| p.to_string());
            writeln!(
                out,
                "| {} | {platform} | {} | {} | {} | {} |",
                row.kind,
                row.suites,
                measured(&row.passed, |n| n.to_string()),
                measured(&row.failed, |n| n.to_string()),
                measured(&row.ignored, |n| n.to_string()),
            )?;
        }
        writeln!(out)?;
    }
    writeln!(
        out,
        "Rework Runs: {} · CI jobs: {} · CI failures: {}\n",
        quality.rework_runs,
        quality.ci_jobs,
        tally(&quality.ci_failures)
    )?;

    writeln!(out, "### Models\n")?;
    let usage = &report.usage;
    if usage.by_model.is_empty() {
        writeln!(out, "No Runs are recorded.\n")?;
    } else {
        writeln!(
            out,
            "| Vendor | Model | Runs | Reworks | Failures | Unknown outcome | Duration | Cost |"
        )?;
        writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|")?;
        for row in usage.by_model.iter().chain(&usage.by_vendor) {
            writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} |",
                text(&row.vendor),
                row.model.as_deref().map_or_else(|| "all".into(), text),
                row.runs,
                row.reworks,
                row.failures,
                row.unknown_outcomes,
                measured(&row.duration_ms, seconds),
                measured(&row.cost_usd_micros, dollars),
            )?;
        }
        writeln!(out)?;
    }
    writeln!(out, "Runs by account: {}\n", tally(&usage.runs_by_account))?;

    writeln!(out, "### Stage review and retrospective\n")?;
    match &report.review {
        None => writeln!(out, "- Review: not recorded")?,
        Some(review) => {
            writeln!(
                out,
                "- Review: {} at {} · open P0 {}, P1 {}, P2 {}, P3 {}",
                review.verdict,
                short(&review.reviewed_sha),
                review.open_p0,
                review.open_p1,
                review.open_p2,
                review.open_p3
            )?;
            for gap in &review.evidence_gaps {
                writeln!(out, "- Review evidence gap: {}", text(gap))?;
            }
        }
    }
    match &report.retrospective {
        None => writeln!(out, "- Retrospective: not recorded\n")?,
        Some(retro) => writeln!(
            out,
            "- Retrospective: {} promoted, {} candidates, {} conflicts, {} check suggestions\n",
            retro.promoted, retro.candidates, retro.conflicts, retro.check_suggestions
        )?,
    }

    writeln!(out, "### Carried forward\n")?;
    bullets(
        out,
        report.carryover.iter().map(|item| {
            format!(
                "{} ({}): {}",
                text(&item.id),
                item.evidence,
                text(&item.description)
            )
        }),
    )?;

    writeln!(out, "### Cleanup candidates\n")?;
    let health = &report.code_health;
    if health.candidates.is_empty() {
        writeln!(out, "None.\n")?;
    }
    for (index, candidate) in health.candidates.iter().enumerate() {
        write!(
            out,
            "{}. **{}** {}: {} Impact: {} Suggestion: {} Cost: {} Review again: {}",
            index + 1,
            candidate.category,
            text(&candidate.candidate_id),
            text(&candidate.evidence),
            text(&candidate.impact),
            text(&candidate.suggestion),
            text(&candidate.recovery_cost),
            text(&candidate.next_review_trigger)
        )?;
        let info: Vec<String> = [("lines", candidate.lines), ("churn", candidate.churn)]
            .into_iter()
            .filter_map(|(label, value)| value.map(|value| format!("{label} {value}")))
            .collect();
        if !info.is_empty() {
            write!(out, " (for information: {})", info.join(", "))?;
        }
        writeln!(out)?;
    }
    if !health.candidates.is_empty() {
        writeln!(out)?;
    }
    let allowance = &health.allowance;
    writeln!(
        out,
        "Not listed: {} over the limit of {MAX_CLEANUP_CANDIDATES}, {} refused.",
        health.omitted,
        health.refused.len()
    )?;
    writeln!(
        out,
        "Cleanup allowance used: {} of {} tickets, {} of {} Runs{}. Cleanup needs the user's confirmation.",
        allowance.used_tickets,
        allowance.max_cleanup_tickets,
        allowance.used_runs,
        allowance.max_cleanup_runs,
        if allowance.is_exceeded() {
            " (exceeded)"
        } else {
            ""
        }
    )
}

fn bullets(out: &mut String, items: impl Iterator<Item = String>) -> fmt::Result {
    let mut empty = true;
    for item in items {
        empty = false;
        writeln!(out, "- {item}")?;
    }
    if empty {
        writeln!(out, "None.")?;
    }
    writeln!(out)
}

fn tally<K: fmt::Display>(counts: &BTreeMap<K, u64>) -> String {
    if counts.is_empty() {
        return "none".into();
    }
    let parts: Vec<String> = counts
        .iter()
        .map(|(key, count)| format!("{key} {count}"))
        .collect();
    parts.join(", ")
}

fn measured(value: &Measured, show: impl Fn(u64) -> String) -> String {
    match (value.total, value.known_subtotal) {
        (Some(total), _) => show(total),
        (None, Some(known)) => format!(
            "unknown (known part {}, {} unknown)",
            show(known),
            value.unknown_samples
        ),
        (None, None) => "unknown".into(),
    }
}

fn seconds(ms: u64) -> String {
    format!("{}.{:03} s", ms / 1_000, ms % 1_000)
}

fn dollars(micros: u64) -> String {
    format!("${}.{:06}", micros / 1_000_000, micros % 1_000_000)
}

fn short(sha: &str) -> String {
    text(&sha.chars().take(12).collect::<String>())
}

/// Recorded text on one line, unable to open a table cell, tag, link or code.
fn text(raw: &str) -> String {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(line.len());
    for (index, c) in line.chars().enumerate() {
        if index == MAX_TEXT_CHARS {
            out.push('…');
            break;
        }
        if matches!(c, '\\' | '|' | '<' | '>' | '[' | ']' | '`' | '*') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
