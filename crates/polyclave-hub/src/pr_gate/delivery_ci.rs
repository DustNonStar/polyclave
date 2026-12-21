//! Read-only host-facing CI evidence classification under [`RepoCiPolicy`].
//!
//! Reuses the PR gate CI predicates in [`super::ci`] and the exact-candidate
//! evidence snapshot from [`ScmClient::candidate_ci_evidence`] without writing
//! state, approving merges, polling in the background, or triggering reruns.
use super::{ci, is_full_oid};
use crate::scm::{
    valid_branch_name, CandidateCiEvidence, CandidateCiRequest, CheckEvidence, CheckRunInfo,
    CheckSource, CiEvidenceGap, CiEvidenceScope, CiGapKind, RequiredCheck, ScmClient, ScmError,
    VerifiedTips, WorkflowRunEvidence,
};
use polyclave_proto::{TestResultDto, TestStatus};
use polyclave_store::{CiMode, RepoCiPolicy};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

const MAX_BRANCH_NAME_LEN: usize = 200;
const MAX_POLICY_NAME_BYTES: usize = 200;
const MAX_POLICY_NAMES: usize = 200;
const MAX_MESSAGE_BYTES: usize = 256;
const GITHUB_ACTIONS_APP_ID: u64 = 15368;
const OPTIONAL_WARNING_REASON: &str =
    "explicit optional check does not block required-only CI (mode A)";
const DERIVED_WORKFLOW_WARNING_REASON: &str =
    "workflow failure derived solely from explicit optional job(s) in required-only CI (mode A)";

/// Read-only CI gate classification for one exact candidate snapshot.
///
/// Only [`Self::Passed`] and [`Self::PassedWithWarnings`] satisfy the CI floor.
/// Neither grants merge approval or bypasses pause, review, or authorization gates.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryCiVerdict {
    Passed,
    PassedWithWarnings,
    Pending,
    Blocked,
    Incomplete,
}

impl DeliveryCiVerdict {
    pub fn is_satisfied(&self) -> bool {
        matches!(self, Self::Passed | Self::PassedWithWarnings)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryCiReasonSeverity {
    Blocking,
    Pending,
    Incomplete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryCiReasonCode {
    InvalidRequest,
    MissingExpectedBaseSha,
    TipMismatch,
    EvidenceReadFailed,
    IncompleteEvidence,
    InvalidPolicy,
    DuplicateOrConflictingEvidence,
    AmbiguousWorkflowOrdering,
    MissingRequiredCheck,
    RequiredCheckUnsuccessful,
    CheckFailed,
    CheckPending,
    CheckSkippedOrNeutral,
    CheckUnknownState,
    OverlappingSourceConflict,
    MissingPushWorkflowRun,
    WorkflowRunFailed,
    WorkflowRunPending,
    WorkflowRunSkippedOrNeutral,
    WorkflowRunUnknownState,
    WorkflowJobsIncompleteOrEmpty,
    WorkflowJobFailed,
    WorkflowJobPending,
    WorkflowJobSkippedOrNeutral,
    WorkflowJobUnknownState,
    RecordedResultMismatch,
    RecordedResultBlocks,
    EmptyEvidence,
    AwaitingHostRun,
    NoRemoteCiConflict,
    LegacyPredicateNotReady,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeliveryCiReason {
    pub code: DeliveryCiReasonCode,
    pub severity: DeliveryCiReasonSeverity,
    pub subject: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum DeliveryCiSource {
    CheckRun {
        app_id: Option<u64>,
    },
    CommitStatus,
    WorkflowRun {
        run_id: u64,
        workflow_id: Option<u64>,
        run_attempt: u64,
    },
    WorkflowJob {
        run_id: u64,
        run_attempt: u64,
        job_id: u64,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeliveryCiWarning {
    pub source: DeliveryCiSource,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservedDisposition {
    Passed,
    OptionalWarning,
    Pending,
    SkippedOrNeutral,
    Failed,
    Unknown,
    Superseded,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ObservedCheck {
    pub source: CheckSource,
    pub check_id: u64,
    pub ledger_id: String,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub html_url: Option<String>,
    pub required: bool,
    pub optional_in_policy: bool,
    pub is_latest: bool,
    pub superseded_by_check_id: Option<u64>,
    pub disposition: ObservedDisposition,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ObservedWorkflowJob {
    pub job_id: u64,
    pub run_id: u64,
    pub run_attempt: u64,
    pub workflow_name: Option<String>,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub duration_seconds: Option<i64>,
    pub runner_name: Option<String>,
    pub labels: Vec<String>,
    pub html_url: Option<String>,
    pub required: bool,
    pub optional_in_policy: bool,
    pub disposition: ObservedDisposition,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ObservedWorkflowRun {
    pub run_id: u64,
    pub workflow_id: Option<u64>,
    pub run_attempt: u64,
    pub name: String,
    pub event: String,
    pub head_branch: String,
    pub head_sha: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub created_at: Option<String>,
    pub run_started_at: Option<String>,
    pub updated_at: Option<String>,
    pub html_url: Option<String>,
    pub is_latest: bool,
    pub superseded_by_run_id: Option<u64>,
    pub jobs_complete: bool,
    pub disposition: ObservedDisposition,
    pub jobs: Vec<ObservedWorkflowJob>,
}

/// Host-facing read-only CI summary for a pinned candidate, baseline, and policy.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeliveryCiSummary {
    pub repo_slug: String,
    pub base_branch: String,
    pub expected_base_sha: Option<String>,
    pub lead_branch: String,
    pub head_sha: String,
    pub verified_tips: Option<VerifiedTips>,
    pub policy: RepoCiPolicy,
    pub verdict: DeliveryCiVerdict,
    pub read_complete: bool,
    pub remote_required: Vec<RequiredCheck>,
    pub observed_checks: Vec<ObservedCheck>,
    pub observed_workflow_runs: Vec<ObservedWorkflowRun>,
    pub warnings: Vec<DeliveryCiWarning>,
    pub reasons: Vec<DeliveryCiReason>,
    pub gaps: Vec<CiEvidenceGap>,
    pub legacy_ready: bool,
    pub host_run_passed: bool,
}

#[derive(Hash, Eq, PartialEq)]
enum SourceCheckKey {
    Run { app_id: Option<u64>, name: String },
    Status(String),
}

#[derive(Hash, Eq, PartialEq)]
enum SourceIdKey {
    Run { app_id: Option<u64>, id: u64 },
    Status(u64),
}

#[derive(Hash, Eq, PartialEq)]
enum WorkflowGroupKey {
    Id(u64),
    Name(String),
}

struct Classifier {
    summary: DeliveryCiSummary,
    has_blocking: bool,
    has_pending: bool,
    has_incomplete: bool,
}

impl Classifier {
    fn new(req: &CandidateCiRequest, policy: &RepoCiPolicy) -> Self {
        Self {
            summary: DeliveryCiSummary {
                repo_slug: req.repo_slug.clone(),
                base_branch: req.base_branch.clone(),
                expected_base_sha: req.expected_base_sha.clone(),
                lead_branch: req.lead_branch.clone(),
                head_sha: req.head_sha.clone(),
                verified_tips: None,
                policy: policy.clone(),
                verdict: DeliveryCiVerdict::Incomplete,
                read_complete: false,
                remote_required: Vec::new(),
                observed_checks: Vec::new(),
                observed_workflow_runs: Vec::new(),
                warnings: Vec::new(),
                reasons: Vec::new(),
                gaps: Vec::new(),
                legacy_ready: false,
                host_run_passed: false,
            },
            has_blocking: false,
            has_pending: false,
            has_incomplete: false,
        }
    }

    fn push_reason(
        &mut self,
        code: DeliveryCiReasonCode,
        severity: DeliveryCiReasonSeverity,
        subject: Option<String>,
        message: impl Into<String>,
    ) {
        match severity {
            DeliveryCiReasonSeverity::Blocking => self.has_blocking = true,
            DeliveryCiReasonSeverity::Pending => self.has_pending = true,
            DeliveryCiReasonSeverity::Incomplete => self.has_incomplete = true,
        }
        self.summary.reasons.push(DeliveryCiReason {
            code,
            severity,
            subject,
            message: bound_message(&message.into(), MAX_MESSAGE_BYTES),
        });
    }

    fn finish(mut self) -> DeliveryCiSummary {
        // Confirmed blocking failures stay visible even if another source was
        // incomplete; gaps remain populated alongside the verdict.
        self.summary.verdict = if self.has_blocking {
            DeliveryCiVerdict::Blocked
        } else if self.has_incomplete {
            DeliveryCiVerdict::Incomplete
        } else if self.has_pending {
            DeliveryCiVerdict::Pending
        } else if !self.summary.warnings.is_empty() {
            DeliveryCiVerdict::PassedWithWarnings
        } else {
            DeliveryCiVerdict::Passed
        };
        self.summary
    }
}

fn bound_message(raw: &str, max_bytes: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let cut = trimmed.floor_char_boundary(max_bytes);
    trimmed[..cut].to_owned()
}

fn valid_repo_slug(slug: &str) -> bool {
    let Some((owner, repo)) = slug.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && !repo.contains('/')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        && repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && repo != "."
        && repo != ".."
}

fn valid_evidence_branch(name: &str) -> bool {
    name.len() <= MAX_BRANCH_NAME_LEN && !name.starts_with("refs/") && valid_branch_name(name)
}

fn validate_request(req: &CandidateCiRequest, out: &mut Classifier) -> Option<String> {
    if !valid_repo_slug(&req.repo_slug) {
        out.push_reason(
            DeliveryCiReasonCode::InvalidRequest,
            DeliveryCiReasonSeverity::Incomplete,
            Some("repo_slug".into()),
            "repository slug must be a valid owner/repo identifier",
        );
    }
    if !valid_evidence_branch(&req.base_branch)
        || !valid_evidence_branch(&req.lead_branch)
        || req.base_branch == req.lead_branch
    {
        out.push_reason(
            DeliveryCiReasonCode::InvalidRequest,
            DeliveryCiReasonSeverity::Incomplete,
            Some("branch".into()),
            "base_branch and lead_branch must be distinct valid short branch names",
        );
    }
    if !is_full_oid(&req.head_sha) {
        out.push_reason(
            DeliveryCiReasonCode::InvalidRequest,
            DeliveryCiReasonSeverity::Incomplete,
            Some("head_sha".into()),
            "head_sha must be a full lowercase 40-hex commit SHA",
        );
    }
    match req.expected_base_sha.as_deref() {
        None => {
            out.push_reason(
                DeliveryCiReasonCode::MissingExpectedBaseSha,
                DeliveryCiReasonSeverity::Incomplete,
                Some("expected_base_sha".into()),
                "expected_base_sha is required to verify the baseline branch tip",
            );
            None
        }
        Some(sha) if !is_full_oid(sha) => {
            out.push_reason(
                DeliveryCiReasonCode::InvalidRequest,
                DeliveryCiReasonSeverity::Incomplete,
                Some("expected_base_sha".into()),
                "expected_base_sha must be a full lowercase 40-hex commit SHA",
            );
            None
        }
        Some(sha) => Some(sha.to_owned()),
    }
}

fn validate_policy(policy: &RepoCiPolicy, out: &mut Classifier) -> bool {
    let mut seen = HashSet::new();
    let invalid = (policy.no_remote_ci
        && (!policy.required.is_empty() || !policy.optional.is_empty()))
        || policy.required.len() + policy.optional.len() > MAX_POLICY_NAMES
        || policy.required.iter().chain(&policy.optional).any(|name| {
            name.is_empty()
                || name.len() > MAX_POLICY_NAME_BYTES
                || name.trim() != name
                || name.chars().any(char::is_control)
                || !seen.insert(name.to_ascii_lowercase())
        });
    if invalid {
        out.push_reason(
            DeliveryCiReasonCode::InvalidPolicy,
            DeliveryCiReasonSeverity::Incomplete,
            Some("ci_policy".into()),
            "repository CI policy is invalid or ambiguous",
        );
        return false;
    }
    true
}

fn is_policy_required(policy: &RepoCiPolicy, name: &str) -> bool {
    policy.required.iter().any(|r| r.eq_ignore_ascii_case(name))
}

fn is_skipped_or_neutral(status: &str, conclusion: Option<&str>) -> bool {
    status == "completed" && matches!(conclusion, Some("skipped" | "neutral"))
}

fn classify_outcome(status: &str, conclusion: Option<&str>, may_warn: bool) -> ObservedDisposition {
    match ci::check_fields_status(status, conclusion) {
        TestStatus::Passed => ObservedDisposition::Passed,
        TestStatus::Failed => {
            if may_warn {
                ObservedDisposition::OptionalWarning
            } else {
                ObservedDisposition::Failed
            }
        }
        TestStatus::Pending => {
            if is_waiting_or_pending(status, conclusion) {
                if may_warn {
                    ObservedDisposition::OptionalWarning
                } else {
                    ObservedDisposition::Pending
                }
            } else if is_skipped_or_neutral(status, conclusion) {
                ObservedDisposition::SkippedOrNeutral
            } else {
                ObservedDisposition::Unknown
            }
        }
    }
}

fn is_waiting_or_pending(status: &str, conclusion: Option<&str>) -> bool {
    ci::is_waiting_pending(status, conclusion)
}

fn status_label<'a>(status: &'a str, conclusion: Option<&'a str>) -> &'a str {
    conclusion.unwrap_or(status)
}

fn check_source_key(check: &CheckEvidence) -> SourceCheckKey {
    let name = check.name.to_ascii_lowercase();
    match check.source {
        CheckSource::Run { app_id } => SourceCheckKey::Run { app_id, name },
        CheckSource::CommitStatus => SourceCheckKey::Status(name),
    }
}

fn check_source_id_key(check: &CheckEvidence) -> SourceIdKey {
    match check.source {
        CheckSource::Run { app_id } => SourceIdKey::Run {
            app_id,
            id: check.check_id,
        },
        CheckSource::CommitStatus => SourceIdKey::Status(check.check_id),
    }
}

fn delivery_source_for_check(source: &CheckSource) -> DeliveryCiSource {
    match source {
        CheckSource::Run { app_id } => DeliveryCiSource::CheckRun { app_id: *app_id },
        CheckSource::CommitStatus => DeliveryCiSource::CommitStatus,
    }
}

fn parse_utc_nanos(raw: Option<&str>) -> Option<i128> {
    let value = raw?;
    if !value.is_ascii() || value.len() < 20 {
        return None;
    }
    let n = |a: usize, b: usize| value.get(a..b)?.parse::<i64>().ok();
    if value.get(4..5) != Some("-")
        || value.get(7..8) != Some("-")
        || value.get(10..11) != Some("T")
        || value.get(13..14) != Some(":")
        || value.get(16..17) != Some(":")
    {
        return None;
    }
    let year = n(0, 4)?;
    let month = n(5, 7)?;
    let day = n(8, 10)?;
    let hour = n(11, 13)?;
    let minute = n(14, 16)?;
    let second = n(17, 19)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if day > max_day {
        return None;
    }
    let suffix = value.get(19..)?;
    let nanos: i128 = if suffix == "Z" {
        0
    } else {
        let frac = suffix.strip_prefix('.')?.strip_suffix('Z')?;
        if frac.is_empty() || frac.len() > 9 || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut val = frac.parse::<i128>().ok()?;
        for _ in frac.len()..9 {
            val *= 10;
        }
        val
    };
    // Howard Hinnant's civil-from/to-days conversion (proleptic Gregorian).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = i128::from(days) * 86_400
        + i128::from(hour) * 3_600
        + i128::from(minute) * 60
        + i128::from(second);
    Some(secs * 1_000_000_000 + nanos)
}

fn compare_run_freshness(a: &WorkflowRunEvidence, b: &WorkflowRunEvidence) -> Option<Ordering> {
    let a_start = parse_utc_nanos(a.run_started_at.as_deref())?;
    let b_start = parse_utc_nanos(b.run_started_at.as_deref())?;
    let a_upd = parse_utc_nanos(a.updated_at.as_deref())?;
    let b_upd = parse_utc_nanos(b.updated_at.as_deref())?;
    match (a_start.cmp(&b_start), a_upd.cmp(&b_upd)) {
        (Ordering::Greater, Ordering::Greater | Ordering::Equal)
        | (Ordering::Equal, Ordering::Greater) => Some(Ordering::Greater),
        (Ordering::Less, Ordering::Less | Ordering::Equal) | (Ordering::Equal, Ordering::Less) => {
            Some(Ordering::Less)
        }
        // Equal timestamps or inverted start/update ordering cannot prove which
        // run supersedes the other.
        _ => None,
    }
}

fn workflow_group_key(run: &WorkflowRunEvidence) -> WorkflowGroupKey {
    match run.workflow_id {
        Some(id) => WorkflowGroupKey::Id(id),
        None => WorkflowGroupKey::Name(run.name.to_ascii_lowercase()),
    }
}

fn verify_tips(
    req: &CandidateCiRequest,
    expected_base: &str,
    evidence: &CandidateCiEvidence,
    out: &mut Classifier,
) {
    out.summary.verified_tips = Some(evidence.tips.clone());
    if !evidence.repo_slug.eq_ignore_ascii_case(&req.repo_slug) {
        out.push_reason(
            DeliveryCiReasonCode::TipMismatch,
            DeliveryCiReasonSeverity::Incomplete,
            Some("repo_slug".into()),
            "evidence repository slug does not match the requested repository",
        );
    }
    if evidence.tips.base_branch != req.base_branch
        || evidence.tips.base_sha != expected_base
        || evidence.tips.base_sha_matched_expected != Some(true)
    {
        out.push_reason(
            DeliveryCiReasonCode::TipMismatch,
            DeliveryCiReasonSeverity::Incomplete,
            Some(req.base_branch.clone()),
            "evidence baseline tip was not verified against expected_base_sha",
        );
    }
    if evidence.tips.lead_branch != req.lead_branch || evidence.tips.head_sha != req.head_sha {
        out.push_reason(
            DeliveryCiReasonCode::TipMismatch,
            DeliveryCiReasonSeverity::Incomplete,
            Some(req.lead_branch.clone()),
            "evidence lead branch or candidate head SHA does not match the request",
        );
    }
}

fn evaluate_checks(
    policy: &RepoCiPolicy,
    required: &[RequiredCheck],
    checks: &[CheckEvidence],
    out: &mut Classifier,
) -> Vec<CheckRunInfo> {
    let mut seen_source_ids = HashSet::new();
    let mut seen_ledger_ids = HashSet::new();
    let mut latest_slot_by_key: HashMap<SourceCheckKey, usize> = HashMap::new();
    let mut superseded_by: HashMap<usize, u64> = HashMap::new();

    for (idx, check) in checks.iter().enumerate() {
        if check.check_id == 0 {
            out.push_reason(
                DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(check.name.clone()),
                "check entry has invalid id 0",
            );
        }
        if !seen_source_ids.insert(check_source_id_key(check)) {
            out.push_reason(
                DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(check.name.clone()),
                format!("duplicate check id {} for the same source", check.check_id),
            );
        }
        if !seen_ledger_ids.insert(check.ledger_id.as_str()) {
            out.push_reason(
                DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(check.name.clone()),
                "duplicate check ledger identity encountered",
            );
        }
        let key = check_source_key(check);
        if let Some(&prev_idx) = latest_slot_by_key.get(&key) {
            if check.check_id > checks[prev_idx].check_id {
                superseded_by.insert(prev_idx, check.check_id);
                latest_slot_by_key.insert(key, idx);
            } else if check.check_id < checks[prev_idx].check_id {
                superseded_by.insert(idx, checks[prev_idx].check_id);
            } else {
                out.push_reason(
                    DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                    DeliveryCiReasonSeverity::Incomplete,
                    Some(check.name.clone()),
                    "conflicting check entries share the same source and check id",
                );
            }
        } else {
            latest_slot_by_key.insert(key, idx);
        }
    }

    let raw_check_infos: Vec<CheckRunInfo> = checks
        .iter()
        .map(CheckEvidence::to_check_run_info)
        .collect();
    let latest_infos = ci::latest_checks_per_name(&raw_check_infos);

    // Group latest checks by lowercased name to detect overlapping sources with
    // conflicting outcomes.
    let mut dispositions_by_name: HashMap<String, Vec<ObservedDisposition>> = HashMap::new();
    for (idx, check) in checks.iter().enumerate() {
        let is_latest = !superseded_by.contains_key(&idx);
        let remote_req = ci::is_remote_required(required, &check.name);
        let policy_req = is_policy_required(policy, &check.name);
        let optional_in_policy = ci::optional(policy, &check.name);
        let may_warn = ci::may_warn(policy, required, &check.name);
        let disposition = if is_latest {
            classify_outcome(&check.status, check.conclusion.as_deref(), may_warn)
        } else {
            ObservedDisposition::Superseded
        };
        if is_latest {
            dispositions_by_name
                .entry(check.name.to_ascii_lowercase())
                .or_default()
                .push(disposition);
        }
        out.summary.observed_checks.push(ObservedCheck {
            source: check.source.clone(),
            check_id: check.check_id,
            ledger_id: check.ledger_id.clone(),
            name: check.name.clone(),
            status: check.status.clone(),
            conclusion: check.conclusion.clone(),
            html_url: check.html_url.clone(),
            required: remote_req || policy_req,
            optional_in_policy,
            is_latest,
            superseded_by_check_id: superseded_by.get(&idx).copied(),
            disposition,
        });
    }

    let overlapping_names: HashSet<String> = dispositions_by_name
        .iter()
        .filter(|(_, disps)| disps.len() > 1)
        .map(|(name, _)| name.clone())
        .collect();

    let mut pending_warnings = Vec::new();
    let mut pending_reasons = Vec::new();
    for obs in &out.summary.observed_checks {
        if !obs.is_latest {
            continue;
        }
        let lower = obs.name.to_ascii_lowercase();
        let label = status_label(&obs.status, obs.conclusion.as_deref());
        let overlaps = overlapping_names.contains(&lower);
        match obs.disposition {
            ObservedDisposition::Passed | ObservedDisposition::Superseded => {}
            ObservedDisposition::OptionalWarning => {
                let reason = if overlaps {
                    format!("{OPTIONAL_WARNING_REASON}; another source also reports '{lower}'")
                } else {
                    OPTIONAL_WARNING_REASON.to_owned()
                };
                pending_warnings.push(DeliveryCiWarning {
                    source: delivery_source_for_check(&obs.source),
                    name: obs.name.clone(),
                    status: obs.status.clone(),
                    conclusion: obs.conclusion.clone(),
                    reason,
                });
            }
            ObservedDisposition::Failed => pending_reasons.push((
                DeliveryCiReasonCode::CheckFailed,
                DeliveryCiReasonSeverity::Blocking,
                Some(obs.name.clone()),
                format!("check '{}' reported {label}", obs.name),
            )),
            ObservedDisposition::Pending => pending_reasons.push((
                DeliveryCiReasonCode::CheckPending,
                DeliveryCiReasonSeverity::Pending,
                Some(obs.name.clone()),
                format!("check '{}' is still {label}", obs.name),
            )),
            ObservedDisposition::SkippedOrNeutral => pending_reasons.push((
                DeliveryCiReasonCode::CheckSkippedOrNeutral,
                DeliveryCiReasonSeverity::Pending,
                Some(obs.name.clone()),
                format!(
                    "check '{}' ended as {label} without an explicit applicable exemption",
                    obs.name
                ),
            )),
            ObservedDisposition::Unknown => pending_reasons.push((
                DeliveryCiReasonCode::CheckUnknownState,
                DeliveryCiReasonSeverity::Incomplete,
                Some(obs.name.clone()),
                format!(
                    "check '{}' has unknown or inconsistent status '{label}'",
                    obs.name
                ),
            )),
        }
    }
    out.summary.warnings.extend(pending_warnings);
    for (code, severity, subject, message) in pending_reasons {
        out.push_reason(code, severity, subject, message);
    }

    for (lower_name, disps) in &dispositions_by_name {
        if disps.len() <= 1 {
            continue;
        }
        let distinct: HashSet<u8> = disps
            .iter()
            .map(|d| match d {
                ObservedDisposition::Passed => 0,
                ObservedDisposition::OptionalWarning => 1,
                ObservedDisposition::Pending => 2,
                ObservedDisposition::SkippedOrNeutral => 3,
                ObservedDisposition::Failed => 4,
                ObservedDisposition::Unknown => 5,
                ObservedDisposition::Superseded => 6,
            })
            .collect();
        if distinct.len() <= 1 {
            continue;
        }
        let may_warn = ci::may_warn(policy, required, lower_name);
        if may_warn
            && disps.iter().all(|d| {
                matches!(
                    d,
                    ObservedDisposition::Passed | ObservedDisposition::OptionalWarning
                )
            })
        {
            continue;
        }
        let severity = if disps.contains(&ObservedDisposition::Failed) {
            DeliveryCiReasonSeverity::Blocking
        } else if disps.contains(&ObservedDisposition::Unknown) {
            DeliveryCiReasonSeverity::Incomplete
        } else {
            DeliveryCiReasonSeverity::Pending
        };
        out.push_reason(
            DeliveryCiReasonCode::OverlappingSourceConflict,
            severity,
            Some(lower_name.clone()),
            format!("multiple CI sources report conflicting outcomes for '{lower_name}'"),
        );
    }

    for req in required {
        let matching: Vec<&CheckRunInfo> = latest_infos
            .iter()
            .copied()
            .filter(|c| ci::required_check_matches(req, c))
            .collect();
        if matching.is_empty() {
            out.push_reason(
                DeliveryCiReasonCode::MissingRequiredCheck,
                DeliveryCiReasonSeverity::Blocking,
                Some(req.context.clone()),
                format!("required remote check '{}' is missing", req.context),
            );
            continue;
        }
        for check in matching {
            let disp = classify_outcome(&check.status, check.conclusion.as_deref(), false);
            if disp != ObservedDisposition::Passed {
                let sev = match disp {
                    ObservedDisposition::Failed => DeliveryCiReasonSeverity::Blocking,
                    ObservedDisposition::Unknown => DeliveryCiReasonSeverity::Incomplete,
                    _ => DeliveryCiReasonSeverity::Pending,
                };
                out.push_reason(
                    DeliveryCiReasonCode::RequiredCheckUnsuccessful,
                    sev,
                    Some(req.context.clone()),
                    format!(
                        "required remote check '{}' is {}",
                        req.context,
                        status_label(&check.status, check.conclusion.as_deref())
                    ),
                );
            }
        }
    }

    for req_name in &policy.required {
        let matching: Vec<&CheckRunInfo> = latest_infos
            .iter()
            .copied()
            .filter(|c| c.name.eq_ignore_ascii_case(req_name))
            .collect();
        if matching.is_empty() {
            out.push_reason(
                DeliveryCiReasonCode::MissingRequiredCheck,
                DeliveryCiReasonSeverity::Blocking,
                Some(req_name.clone()),
                format!("policy-required check '{req_name}' is missing"),
            );
            continue;
        }
        for check in matching {
            let disp = classify_outcome(&check.status, check.conclusion.as_deref(), false);
            if disp != ObservedDisposition::Passed {
                let sev = match disp {
                    ObservedDisposition::Failed => DeliveryCiReasonSeverity::Blocking,
                    ObservedDisposition::Unknown => DeliveryCiReasonSeverity::Incomplete,
                    _ => DeliveryCiReasonSeverity::Pending,
                };
                out.push_reason(
                    DeliveryCiReasonCode::RequiredCheckUnsuccessful,
                    sev,
                    Some(req_name.clone()),
                    format!(
                        "policy-required check '{req_name}' is {}",
                        status_label(&check.status, check.conclusion.as_deref())
                    ),
                );
            }
        }
    }

    raw_check_infos
}

fn evaluate_workflow_runs(
    req: &CandidateCiRequest,
    policy: &RepoCiPolicy,
    required: &[RequiredCheck],
    runs: &[WorkflowRunEvidence],
    out: &mut Classifier,
) {
    let mut seen_run_attempts: HashSet<(u64, u64)> = HashSet::new();
    let mut latest_attempt_by_run: HashMap<u64, usize> = HashMap::new();
    let mut superseded_by: HashMap<usize, u64> = HashMap::new();
    let mut named_workflow_ids: HashSet<String> = HashSet::new();

    for (idx, run) in runs.iter().enumerate() {
        if run.run_id == 0 || run.run_attempt == 0 || run.workflow_id == Some(0) {
            out.push_reason(
                DeliveryCiReasonCode::IncompleteEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(run.name.clone()),
                format!("workflow run {} has invalid identifiers", run.run_id),
            );
        }
        if run.event != "push" || run.head_branch != req.lead_branch || run.head_sha != req.head_sha
        {
            out.push_reason(
                DeliveryCiReasonCode::TipMismatch,
                DeliveryCiReasonSeverity::Incomplete,
                Some(format!("run:{}", run.run_id)),
                format!(
                    "workflow run {} does not match requested push branch and SHA",
                    run.run_id
                ),
            );
        }
        if !seen_run_attempts.insert((run.run_id, run.run_attempt)) {
            out.push_reason(
                DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(format!("run:{}", run.run_id)),
                format!(
                    "duplicate workflow run {} attempt {}",
                    run.run_id, run.run_attempt
                ),
            );
        }
        if run.workflow_id.is_some() {
            named_workflow_ids.insert(run.name.to_ascii_lowercase());
        }
        if let Some(&prev_idx) = latest_attempt_by_run.get(&run.run_id) {
            let prev = &runs[prev_idx];
            if run.run_attempt > prev.run_attempt {
                if matches!(compare_run_freshness(run, prev), Some(Ordering::Less)) {
                    out.push_reason(
                        DeliveryCiReasonCode::AmbiguousWorkflowOrdering,
                        DeliveryCiReasonSeverity::Incomplete,
                        Some(format!("run:{}", run.run_id)),
                        format!(
                            "workflow run {} attempt {} has older timestamps than attempt {}",
                            run.run_id, run.run_attempt, prev.run_attempt
                        ),
                    );
                }
                superseded_by.insert(prev_idx, run.run_id);
                latest_attempt_by_run.insert(run.run_id, idx);
            } else if run.run_attempt < prev.run_attempt {
                if matches!(compare_run_freshness(prev, run), Some(Ordering::Less)) {
                    out.push_reason(
                        DeliveryCiReasonCode::AmbiguousWorkflowOrdering,
                        DeliveryCiReasonSeverity::Incomplete,
                        Some(format!("run:{}", run.run_id)),
                        format!(
                            "workflow run {} attempt {} has older timestamps than attempt {}",
                            run.run_id, prev.run_attempt, run.run_attempt
                        ),
                    );
                }
                superseded_by.insert(idx, prev.run_id);
            }
        } else {
            latest_attempt_by_run.insert(run.run_id, idx);
        }
    }

    let mut groups: HashMap<WorkflowGroupKey, Vec<usize>> = HashMap::new();
    for &idx in latest_attempt_by_run.values() {
        let run = &runs[idx];
        if run.workflow_id.is_none() && named_workflow_ids.contains(&run.name.to_ascii_lowercase())
        {
            out.push_reason(
                DeliveryCiReasonCode::AmbiguousWorkflowOrdering,
                DeliveryCiReasonSeverity::Incomplete,
                Some(format!("run:{}", run.run_id)),
                format!(
                    "workflow run {} omits workflow_id while sharing name '{}'",
                    run.run_id, run.name
                ),
            );
        }
        groups.entry(workflow_group_key(run)).or_default().push(idx);
    }

    for members in groups.values() {
        if members.len() <= 1 {
            continue;
        }
        for &i in members {
            for &j in members {
                if i == j {
                    continue;
                }
                match compare_run_freshness(&runs[j], &runs[i]) {
                    Some(Ordering::Greater) => {
                        superseded_by.insert(i, runs[j].run_id);
                    }
                    None if i < j => {
                        out.push_reason(
                            DeliveryCiReasonCode::AmbiguousWorkflowOrdering,
                            DeliveryCiReasonSeverity::Incomplete,
                            Some(runs[i].name.clone()),
                            format!(
                                "cannot order workflow runs {} and {} for '{}'",
                                runs[i].run_id, runs[j].run_id, runs[i].name
                            ),
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    for (idx, run) in runs.iter().enumerate() {
        let is_latest = !superseded_by.contains_key(&idx);
        let observed_jobs = evaluate_workflow_jobs(run, policy, required, is_latest, out);
        let run_label = status_label(&run.status, run.conclusion.as_deref());
        let run_may_warn = ci::may_warn(policy, required, &run.name);
        let run_required =
            ci::is_remote_required(required, &run.name) || is_policy_required(policy, &run.name);
        let all_jobs_passed_or_optional_warning = run.jobs_complete
            && !observed_jobs.is_empty()
            && observed_jobs.iter().all(|j| {
                matches!(
                    j.disposition,
                    ObservedDisposition::Passed | ObservedDisposition::OptionalWarning
                )
            });
        let has_optional_warning_job = observed_jobs
            .iter()
            .any(|j| j.disposition == ObservedDisposition::OptionalWarning);

        let disposition = if !is_latest {
            ObservedDisposition::Superseded
        } else {
            let derived_optional_failure = policy.mode == CiMode::Required
                && !run_required
                && run.status == "completed"
                && ci::check_fields_status(&run.status, run.conclusion.as_deref())
                    == TestStatus::Failed
                && all_jobs_passed_or_optional_warning
                && has_optional_warning_job;
            let derived_optional_pending = run_may_warn
                && all_jobs_passed_or_optional_warning
                && is_waiting_or_pending(&run.status, run.conclusion.as_deref());
            if derived_optional_failure || derived_optional_pending {
                ObservedDisposition::OptionalWarning
            } else {
                classify_outcome(&run.status, run.conclusion.as_deref(), false)
            }
        };

        if !run.jobs_complete {
            out.push_reason(
                DeliveryCiReasonCode::WorkflowJobsIncompleteOrEmpty,
                DeliveryCiReasonSeverity::Incomplete,
                Some(format!("run:{}", run.run_id)),
                format!(
                    "workflow run {} ({}) has incomplete job evidence",
                    run.run_id, run.name
                ),
            );
        }
        if is_latest {
            if run.jobs.is_empty() {
                out.push_reason(
                    DeliveryCiReasonCode::WorkflowJobsIncompleteOrEmpty,
                    DeliveryCiReasonSeverity::Incomplete,
                    Some(format!("run:{}", run.run_id)),
                    format!(
                        "workflow run {} ({}) has empty job evidence",
                        run.run_id, run.name
                    ),
                );
            }
            match disposition {
                ObservedDisposition::Passed | ObservedDisposition::Superseded => {}
                ObservedDisposition::OptionalWarning => {
                    let reason = if run_may_warn {
                        OPTIONAL_WARNING_REASON
                    } else {
                        DERIVED_WORKFLOW_WARNING_REASON
                    };
                    out.summary.warnings.push(DeliveryCiWarning {
                        source: DeliveryCiSource::WorkflowRun {
                            run_id: run.run_id,
                            workflow_id: run.workflow_id,
                            run_attempt: run.run_attempt,
                        },
                        name: run.name.clone(),
                        status: run.status.clone(),
                        conclusion: run.conclusion.clone(),
                        reason: reason.to_owned(),
                    });
                }
                ObservedDisposition::Failed => out.push_reason(
                    DeliveryCiReasonCode::WorkflowRunFailed,
                    DeliveryCiReasonSeverity::Blocking,
                    Some(format!("run:{}", run.run_id)),
                    format!(
                        "workflow run {} ({}) attempt {} reported {run_label}",
                        run.run_id, run.name, run.run_attempt
                    ),
                ),
                ObservedDisposition::Pending => out.push_reason(
                    DeliveryCiReasonCode::WorkflowRunPending,
                    DeliveryCiReasonSeverity::Pending,
                    Some(format!("run:{}", run.run_id)),
                    format!(
                        "workflow run {} ({}) attempt {} is still {run_label}",
                        run.run_id, run.name, run.run_attempt
                    ),
                ),
                ObservedDisposition::SkippedOrNeutral => out.push_reason(
                    DeliveryCiReasonCode::WorkflowRunSkippedOrNeutral,
                    DeliveryCiReasonSeverity::Pending,
                    Some(format!("run:{}", run.run_id)),
                    format!(
                        "workflow run {} ({}) ended as {run_label} without an explicit applicable exemption",
                        run.run_id, run.name
                    ),
                ),
                ObservedDisposition::Unknown => out.push_reason(
                    DeliveryCiReasonCode::WorkflowRunUnknownState,
                    DeliveryCiReasonSeverity::Incomplete,
                    Some(format!("run:{}", run.run_id)),
                    format!(
                        "workflow run {} ({}) has unknown or inconsistent status '{run_label}'",
                        run.run_id, run.name
                    ),
                ),
            }
        }

        out.summary
            .observed_workflow_runs
            .push(ObservedWorkflowRun {
                run_id: run.run_id,
                workflow_id: run.workflow_id,
                run_attempt: run.run_attempt,
                name: run.name.clone(),
                event: run.event.clone(),
                head_branch: run.head_branch.clone(),
                head_sha: run.head_sha.clone(),
                status: run.status.clone(),
                conclusion: run.conclusion.clone(),
                created_at: run.created_at.clone(),
                run_started_at: run.run_started_at.clone(),
                updated_at: run.updated_at.clone(),
                html_url: run.html_url.clone(),
                is_latest,
                superseded_by_run_id: superseded_by.get(&idx).copied(),
                jobs_complete: run.jobs_complete,
                disposition,
                jobs: observed_jobs,
            });
    }
}

fn evaluate_workflow_jobs(
    run: &WorkflowRunEvidence,
    policy: &RepoCiPolicy,
    required: &[RequiredCheck],
    run_is_latest: bool,
    out: &mut Classifier,
) -> Vec<ObservedWorkflowJob> {
    let mut seen_job_ids = HashSet::new();
    let mut seen_job_names = HashSet::new();
    let mut observed = Vec::with_capacity(run.jobs.len());

    for job in &run.jobs {
        if job.job_id == 0 || job.run_id != run.run_id || job.run_attempt != run.run_attempt {
            out.push_reason(
                DeliveryCiReasonCode::IncompleteEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(format!("job:{}", job.job_id)),
                format!(
                    "job {} does not match workflow run {} attempt {}",
                    job.job_id, run.run_id, run.run_attempt
                ),
            );
        }
        if !seen_job_ids.insert(job.job_id) {
            out.push_reason(
                DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(format!("job:{}", job.job_id)),
                format!("duplicate job id {} in run {}", job.job_id, run.run_id),
            );
        }
        if !seen_job_names.insert(job.name.to_ascii_lowercase()) {
            out.push_reason(
                DeliveryCiReasonCode::DuplicateOrConflictingEvidence,
                DeliveryCiReasonSeverity::Incomplete,
                Some(job.name.clone()),
                format!(
                    "duplicate job name '{}' in run {} attempt {}",
                    job.name, run.run_id, run.run_attempt
                ),
            );
        }
        let remote_req = ci::is_remote_required(required, &job.name);
        let policy_req = is_policy_required(policy, &job.name);
        let optional_in_policy = ci::optional(policy, &job.name);
        let may_warn = ci::may_warn(policy, required, &job.name);
        let disposition = if run_is_latest {
            classify_outcome(&job.status, job.conclusion.as_deref(), may_warn)
        } else {
            ObservedDisposition::Superseded
        };
        if run_is_latest {
            let label = status_label(&job.status, job.conclusion.as_deref());
            match disposition {
                ObservedDisposition::Passed | ObservedDisposition::Superseded => {}
                ObservedDisposition::OptionalWarning => {
                    out.summary.warnings.push(DeliveryCiWarning {
                        source: DeliveryCiSource::WorkflowJob {
                            run_id: job.run_id,
                            run_attempt: job.run_attempt,
                            job_id: job.job_id,
                        },
                        name: job.name.clone(),
                        status: job.status.clone(),
                        conclusion: job.conclusion.clone(),
                        reason: OPTIONAL_WARNING_REASON.to_owned(),
                    });
                }
                ObservedDisposition::Failed => out.push_reason(
                    DeliveryCiReasonCode::WorkflowJobFailed,
                    DeliveryCiReasonSeverity::Blocking,
                    Some(job.name.clone()),
                    format!("workflow job '{}' reported {label}", job.name),
                ),
                ObservedDisposition::Pending => out.push_reason(
                    DeliveryCiReasonCode::WorkflowJobPending,
                    DeliveryCiReasonSeverity::Pending,
                    Some(job.name.clone()),
                    format!("workflow job '{}' is still {label}", job.name),
                ),
                ObservedDisposition::SkippedOrNeutral => out.push_reason(
                    DeliveryCiReasonCode::WorkflowJobSkippedOrNeutral,
                    DeliveryCiReasonSeverity::Pending,
                    Some(job.name.clone()),
                    format!(
                        "workflow job '{}' ended as {label} without an explicit applicable exemption",
                        job.name
                    ),
                ),
                ObservedDisposition::Unknown => out.push_reason(
                    DeliveryCiReasonCode::WorkflowJobUnknownState,
                    DeliveryCiReasonSeverity::Incomplete,
                    Some(job.name.clone()),
                    format!(
                        "workflow job '{}' has unknown or inconsistent status '{label}'",
                        job.name
                    ),
                ),
            }
        }
        observed.push(ObservedWorkflowJob {
            job_id: job.job_id,
            run_id: job.run_id,
            run_attempt: job.run_attempt,
            workflow_name: job.workflow_name.clone(),
            name: job.name.clone(),
            status: job.status.clone(),
            conclusion: job.conclusion.clone(),
            started_at: job.started_at.clone(),
            completed_at: job.completed_at.clone(),
            duration_seconds: job.duration_seconds,
            runner_name: job.runner_name.clone(),
            labels: job.labels.clone(),
            html_url: job.html_url.clone(),
            required: remote_req || policy_req,
            optional_in_policy,
            disposition,
        });
    }
    observed
}

fn map_scm_error(err: ScmError) -> (CiEvidenceScope, CiGapKind, DeliveryCiReasonCode, String) {
    match err {
        ScmError::Http {
            op:
                "candidate_ci_base_stale"
                | "candidate_ci_base_moved"
                | "candidate_ci_lead_stale"
                | "candidate_ci_lead_moved",
            status: 409,
            message,
        } => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::ChangingData,
            DeliveryCiReasonCode::TipMismatch,
            bound_message(&message, MAX_MESSAGE_BYTES),
        ),
        ScmError::Http {
            status: status @ (401 | 403),
            message,
            ..
        } => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::AccessDenied { status },
            DeliveryCiReasonCode::EvidenceReadFailed,
            bound_message(&message, MAX_MESSAGE_BYTES),
        ),
        ScmError::Http {
            status: 404,
            message,
            ..
        } => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::NotFound,
            DeliveryCiReasonCode::EvidenceReadFailed,
            bound_message(&message, MAX_MESSAGE_BYTES),
        ),
        ScmError::Http {
            status, message, ..
        } => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::HttpError { status },
            DeliveryCiReasonCode::EvidenceReadFailed,
            bound_message(&message, MAX_MESSAGE_BYTES),
        ),
        ScmError::Transport { op } => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::Transport,
            DeliveryCiReasonCode::EvidenceReadFailed,
            format!("GitHub transport error during {op}"),
        ),
        ScmError::InvalidResponse { op } => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::InvalidOrMismatchedData,
            DeliveryCiReasonCode::EvidenceReadFailed,
            format!("GitHub returned invalid or incomplete data during {op}"),
        ),
        other => (
            CiEvidenceScope::CandidateCi,
            CiGapKind::InvalidOrMismatchedData,
            DeliveryCiReasonCode::EvidenceReadFailed,
            bound_message(&other.to_string(), MAX_MESSAGE_BYTES),
        ),
    }
}

/// Pure, read-only classification of an already-fetched [`CandidateCiEvidence`]
/// snapshot against a [`CandidateCiRequest`], [`RepoCiPolicy`], and recorded
/// SHA-bound test rows.
pub fn classify_candidate_ci(
    req: &CandidateCiRequest,
    policy: &RepoCiPolicy,
    evidence: &CandidateCiEvidence,
    recorded_results: &[TestResultDto],
) -> DeliveryCiSummary {
    let mut out = Classifier::new(req, policy);
    out.summary.gaps = evidence.gaps.clone();
    out.summary.read_complete = evidence.read_complete();

    let expected_base = validate_request(req, &mut out);
    let _policy_valid = validate_policy(policy, &mut out);
    if let Some(expected_base) = expected_base.as_deref() {
        verify_tips(req, expected_base, evidence, &mut out);
    }

    if !evidence.gaps.is_empty() {
        out.push_reason(
            DeliveryCiReasonCode::IncompleteEvidence,
            DeliveryCiReasonSeverity::Incomplete,
            None,
            format!(
                "CI evidence contains {} collection or integrity gap(s)",
                evidence.gaps.len()
            ),
        );
    }
    if !evidence.workflow_runs_complete {
        out.push_reason(
            DeliveryCiReasonCode::IncompleteEvidence,
            DeliveryCiReasonSeverity::Incomplete,
            Some("workflow_runs".into()),
            "workflow run or job evidence is incomplete",
        );
    }

    let mut matching_rows = Vec::with_capacity(recorded_results.len());
    for row in recorded_results {
        if row.sha != req.head_sha {
            out.push_reason(
                DeliveryCiReasonCode::RecordedResultMismatch,
                DeliveryCiReasonSeverity::Incomplete,
                Some(row.name.clone()),
                "recorded test result SHA does not match the requested candidate SHA",
            );
        } else {
            matching_rows.push(row.clone());
        }
    }
    out.summary.host_run_passed = ci::has_passed_host_run(&matching_rows);

    let Some(checks_ev) = evidence.checks.as_ref() else {
        out.push_reason(
            DeliveryCiReasonCode::IncompleteEvidence,
            DeliveryCiReasonSeverity::Incomplete,
            Some("checks".into()),
            "candidate check runs, commit statuses, or branch requirements could not be read",
        );
        // Preserve observed workflow run/job failures even when checks failed to load.
        evaluate_workflow_runs(req, policy, &[], &evidence.workflow_runs, &mut out);
        return out.finish();
    };

    if checks_ev.checks_truncated || checks_ev.required_truncated {
        out.summary.read_complete = false;
        out.push_reason(
            DeliveryCiReasonCode::IncompleteEvidence,
            DeliveryCiReasonSeverity::Incomplete,
            Some("checks".into()),
            "check runs or required checks were truncated by evidence bounds",
        );
    }

    out.summary.remote_required = checks_ev.required.clone();
    let raw_check_infos = evaluate_checks(policy, &checks_ev.required, &checks_ev.checks, &mut out);
    let latest_infos = ci::latest_checks_per_name(&raw_check_infos);

    for row in &matching_rows {
        if ci::recorded_row_blocks(row, &latest_infos) {
            let severity = if row.status == TestStatus::Failed {
                DeliveryCiReasonSeverity::Blocking
            } else {
                DeliveryCiReasonSeverity::Pending
            };
            out.push_reason(
                DeliveryCiReasonCode::RecordedResultBlocks,
                severity,
                (!row.name.is_empty()).then(|| row.name.clone()),
                format!(
                    "recorded {:?} result '{}' is {:?}",
                    row.source, row.name, row.status
                ),
            );
        }
    }

    evaluate_workflow_runs(
        req,
        policy,
        &checks_ev.required,
        &evidence.workflow_runs,
        &mut out,
    );

    if evidence.workflow_runs.is_empty()
        && latest_infos.iter().any(|c| {
            matches!(
                c.source,
                CheckSource::Run {
                    app_id: Some(GITHUB_ACTIONS_APP_ID)
                }
            )
        })
    {
        out.push_reason(
            DeliveryCiReasonCode::MissingPushWorkflowRun,
            DeliveryCiReasonSeverity::Pending,
            Some("workflow_runs".into()),
            "GitHub Actions check run has no matching push workflow run on the requested lead branch and SHA",
        );
    }

    let remote_empty = checks_ev.checks.is_empty() && evidence.workflow_runs.is_empty();
    if policy.no_remote_ci {
        if !checks_ev.required.is_empty() {
            out.push_reason(
                DeliveryCiReasonCode::NoRemoteCiConflict,
                DeliveryCiReasonSeverity::Blocking,
                Some("ci_policy".into()),
                "GitHub requires remote status checks even though no_remote_ci is enabled",
            );
        } else if !remote_empty {
            out.push_reason(
                DeliveryCiReasonCode::NoRemoteCiConflict,
                DeliveryCiReasonSeverity::Incomplete,
                Some("ci_policy".into()),
                "remote checks or workflow runs exist even though no_remote_ci is enabled",
            );
        } else if !out.summary.host_run_passed {
            out.push_reason(
                DeliveryCiReasonCode::AwaitingHostRun,
                DeliveryCiReasonSeverity::Pending,
                Some("host_run".into()),
                "no_remote_ci requires a passing host_run result for the candidate SHA",
            );
        }
    } else if remote_empty {
        out.push_reason(
            DeliveryCiReasonCode::EmptyEvidence,
            DeliveryCiReasonSeverity::Pending,
            None,
            "no remote checks or workflow runs were reported and no applicable exemption exists",
        );
    } else if checks_ev.checks.is_empty() {
        out.push_reason(
            DeliveryCiReasonCode::IncompleteEvidence,
            DeliveryCiReasonSeverity::Pending,
            Some("checks".into()),
            "workflow runs exist but check runs and commit statuses have not been reported yet",
        );
    }

    let snapshot = checks_ev.as_candidate_ci();
    let legacy_ready = ci::ready(policy, &snapshot, &matching_rows).is_some();
    out.summary.legacy_ready = legacy_ready;
    if !legacy_ready && !out.has_blocking && !out.has_incomplete && !out.has_pending {
        out.push_reason(
            DeliveryCiReasonCode::LegacyPredicateNotReady,
            DeliveryCiReasonSeverity::Pending,
            None,
            "existing PR gate CI predicate did not accept this snapshot",
        );
    }

    out.finish()
}

/// Reads exact candidate evidence via `scm` and classifies it under `policy`.
/// Performs strictly read-only calls; never writes, approves, polls, or reruns.
pub async fn read_and_classify_candidate_ci(
    scm: &dyn ScmClient,
    req: &CandidateCiRequest,
    policy: &RepoCiPolicy,
    recorded_results: &[TestResultDto],
) -> DeliveryCiSummary {
    let mut out = Classifier::new(req, policy);
    let _expected_base = validate_request(req, &mut out);
    let _policy_valid = validate_policy(policy, &mut out);
    if out.has_incomplete {
        return out.finish();
    }
    match scm.candidate_ci_evidence(req).await {
        Ok(evidence) => classify_candidate_ci(req, policy, &evidence, recorded_results),
        Err(err) => {
            let (scope, kind, code, message) = map_scm_error(err);
            out.summary.gaps.push(CiEvidenceGap {
                scope,
                kind,
                message: message.clone(),
            });
            out.push_reason(code, DeliveryCiReasonSeverity::Incomplete, None, message);
            out.finish()
        }
    }
}

#[cfg(test)]
#[path = "delivery_ci_tests.rs"]
mod tests;
