//! Read-only, SHA- and branch-bound GitHub CI evidence collection for Task 1 of
//! D35 `get_ci_status`. Reuses `candidate_ci` for branch requirements, check
//! runs, and traditional commit statuses, and adds bounded Actions `push`
//! workflow run and per-attempt job evidence without classifying pass/fail.
use super::{
    duration_seconds, encode_component, parse_repo_slug, truncate_string, valid_branch_name,
    CandidateCi, CheckRunInfo, CheckSource, GitHubScmClient, RequiredCheck, ScmClient, ScmError,
};
use crate::pr_gate::is_full_oid;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub(super) const MAX_BRANCH_NAME_LEN: usize = 200;
pub(super) const MAX_EVIDENCE_CHECKS: usize = 500;
pub(super) const MAX_EVIDENCE_REQUIRED: usize = 200;
pub(super) const MAX_WORKFLOW_RUN_PAGES: u32 = 10;
pub(super) const MAX_WORKFLOW_RUNS: usize = 100;
pub(super) const MAX_JOB_FETCH_RUNS: usize = 50;
pub(super) const MAX_JOB_PAGES_PER_RUN: u32 = 5;
pub(super) const MAX_JOBS_PER_RUN: usize = 100;
pub(super) const MAX_TOTAL_JOBS: usize = 500;
pub(super) const MAX_JOB_LABELS: usize = 16;
pub(super) const MAX_NAME_BYTES: usize = 200;
pub(super) const MAX_RUNNER_NAME_BYTES: usize = 128;
pub(super) const MAX_LABEL_BYTES: usize = 100;
pub(super) const MAX_STATUS_BYTES: usize = 64;
pub(super) const MAX_TIMESTAMP_BYTES: usize = 40;
pub(super) const MAX_URL_BYTES: usize = 512;
pub(super) const MAX_MESSAGE_BYTES: usize = 256;
pub(super) const MAX_GAPS: usize = 64;

/// Strictly validated request for exact candidate CI evidence.
/// Contains no URLs, refspecs, credentials, or caller paths.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CandidateCiRequest {
    pub repo_slug: String,
    pub lead_branch: String,
    pub base_branch: String,
    pub expected_base_sha: Option<String>,
    pub head_sha: String,
}

/// Branch tips verified both before and after reading CI evidence.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VerifiedTips {
    pub base_branch: String,
    pub base_sha: String,
    pub lead_branch: String,
    pub head_sha: String,
    /// `Some(true)` when `expected_base_sha` was provided and matched both reads;
    /// `None` when no expected base SHA was supplied (stability was still verified).
    pub base_sha_matched_expected: Option<bool>,
}

/// Normalized, sanitized check run or legacy commit status with explicit source
/// identity and a check ID distinct from workflow and job IDs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CheckEvidence {
    pub source: CheckSource,
    pub check_id: u64,
    pub ledger_id: String,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub html_url: Option<String>,
}

impl CheckEvidence {
    pub fn to_check_run_info(&self) -> CheckRunInfo {
        CheckRunInfo {
            source: self.source.clone(),
            id: self.check_id,
            name: self.name.clone(),
            status: self.status.clone(),
            conclusion: self.conclusion.clone(),
            html_url: self.html_url.clone(),
        }
    }
}

/// Output of `candidate_ci` after sanitization and output bounding.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CandidateChecksEvidence {
    pub required: Vec<RequiredCheck>,
    pub checks: Vec<CheckEvidence>,
    pub checks_truncated: bool,
    pub required_truncated: bool,
}

impl CandidateChecksEvidence {
    /// Convert back to `CandidateCi` for reuse by existing PR gate predicates.
    pub fn as_candidate_ci(&self) -> CandidateCi {
        CandidateCi {
            required: self.required.clone(),
            checks: self
                .checks
                .iter()
                .map(CheckEvidence::to_check_run_info)
                .collect(),
        }
    }
}

/// Evidence for a single Actions job within a pinned `(run_id, run_attempt)`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkflowJobEvidence {
    pub job_id: u64,
    pub run_id: u64,
    pub run_attempt: u64,
    pub workflow_name: Option<String>,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub created_at: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub duration_seconds: Option<i64>,
    pub runner_name: Option<String>,
    pub labels: Vec<String>,
    pub html_url: Option<String>,
}

/// Evidence for a single Actions `push` workflow run bound to the exact repo,
/// lead branch, and candidate SHA.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkflowRunEvidence {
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
    pub jobs: Vec<WorkflowJobEvidence>,
    pub jobs_complete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiEvidenceScope {
    CandidateCi,
    BranchRequirements,
    CheckRuns,
    CommitStatuses,
    WorkflowRuns,
    WorkflowJobs { run_id: u64, run_attempt: u64 },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiGapKind {
    AccessDenied { status: u16 },
    NotFound,
    HttpError { status: u16 },
    Transport,
    IncompletePagination,
    ChangingData,
    DuplicateOrConflict,
    MismatchedTarget,
    InvalidOrMismatchedData,
    Truncated,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CiEvidenceGap {
    pub scope: CiEvidenceScope,
    pub kind: CiGapKind,
    pub message: String,
}

/// Complete read-only snapshot of candidate CI evidence for an exact repo,
/// baseline tip, lead branch, and candidate SHA. Contains no policy verdict.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CandidateCiEvidence {
    pub repo_slug: String,
    pub tips: VerifiedTips,
    /// `Some` only when `candidate_ci` completed across branch protection,
    /// rulesets, check runs, and legacy commit statuses.
    pub checks: Option<CandidateChecksEvidence>,
    /// Actions `push` workflow runs matching the exact repo, lead branch, and
    /// candidate SHA, sorted by `(run_id, run_attempt)`.
    pub workflow_runs: Vec<WorkflowRunEvidence>,
    /// `true` only when all workflow-run pages and per-attempt job pages were
    /// read without errors, truncation, duplicates, conflicts, or mismatches.
    pub workflow_runs_complete: bool,
    /// Explicit collection or integrity gaps. Non-empty gaps mean evidence is
    /// incomplete and cannot establish CI success.
    pub gaps: Vec<CiEvidenceGap>,
}

impl CandidateCiEvidence {
    /// Whether every evidence source was read completely without gaps,
    /// truncation, duplicates, or mismatches. This does NOT mean CI passed.
    pub fn read_complete(&self) -> bool {
        self.checks.is_some() && self.workflow_runs_complete && self.gaps.is_empty()
    }
}

#[derive(Deserialize)]
struct BranchTipPayload {
    name: String,
    commit: BranchTipCommit,
}

#[derive(Deserialize)]
struct BranchTipCommit {
    sha: String,
}

#[derive(Deserialize)]
struct RepoRef {
    full_name: Option<String>,
}

#[derive(Deserialize)]
struct WorkflowRunsPage {
    total_count: Option<u64>,
    workflow_runs: Vec<RawWorkflowRun>,
}

#[derive(Deserialize)]
struct RawWorkflowRun {
    id: Option<u64>,
    workflow_id: Option<u64>,
    run_attempt: Option<u64>,
    name: Option<String>,
    event: Option<String>,
    head_branch: Option<String>,
    head_sha: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    created_at: Option<String>,
    run_started_at: Option<String>,
    updated_at: Option<String>,
    html_url: Option<String>,
    repository: Option<RepoRef>,
    #[serde(default, deserialize_with = "present_opt_repo")]
    head_repository: Option<Option<RepoRef>>,
}

#[derive(Deserialize)]
struct WorkflowJobsPage {
    total_count: Option<u64>,
    jobs: Vec<RawWorkflowJob>,
}

#[derive(Deserialize)]
struct RawWorkflowJob {
    id: Option<u64>,
    run_id: Option<u64>,
    run_attempt: Option<u64>,
    head_sha: Option<String>,
    workflow_name: Option<String>,
    name: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    created_at: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
    runner_name: Option<String>,
    labels: Option<Vec<String>>,
    html_url: Option<String>,
}

fn present_opt_repo<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<Option<RepoRef>>, D::Error> {
    Option::<RepoRef>::deserialize(de).map(Some)
}

pub(super) struct SanitizedText {
    pub(super) value: String,
    pub(super) altered: bool,
    pub(super) truncated: bool,
}

pub(super) struct GapList {
    items: Vec<CiEvidenceGap>,
    capped: bool,
}

impl GapList {
    pub(super) fn new() -> Self {
        Self {
            items: Vec::new(),
            capped: false,
        }
    }

    pub(super) fn push(&mut self, scope: CiEvidenceScope, kind: CiGapKind, message: String) {
        if self.items.len() + 1 < MAX_GAPS {
            self.items.push(CiEvidenceGap {
                scope,
                kind,
                message,
            });
        } else if !self.capped {
            self.capped = true;
            self.items.push(CiEvidenceGap {
                scope,
                kind: CiGapKind::Truncated,
                message: "additional CI evidence gaps were omitted".into(),
            });
        }
    }

    pub(super) fn into_vec(self) -> Vec<CiEvidenceGap> {
        self.items
    }
}

fn valid_evidence_branch(name: &str) -> bool {
    name.len() <= MAX_BRANCH_NAME_LEN && !name.starts_with("refs/") && valid_branch_name(name)
}

fn validate_request(req: &CandidateCiRequest) -> Result<(), ScmError> {
    parse_repo_slug(&req.repo_slug)?;
    if !valid_evidence_branch(&req.lead_branch)
        || !valid_evidence_branch(&req.base_branch)
        || req.lead_branch == req.base_branch
    {
        return Err(ScmError::InvalidBranchName);
    }
    if !is_full_oid(&req.head_sha) {
        return Err(ScmError::InvalidResponse { op: "ci_sha" });
    }
    if let Some(base_sha) = req.expected_base_sha.as_deref() {
        if !is_full_oid(base_sha) {
            return Err(ScmError::InvalidResponse { op: "ci_base_sha" });
        }
    }
    Ok(())
}

fn is_unsafe_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
    )
}

fn is_token_boundary(prev: Option<char>) -> bool {
    prev.is_none_or(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '"' | '\'' | '`' | '=' | ':' | '(' | '[' | '<' | ',' | '?' | '&' | ';'
            )
    })
}

fn is_secret_stop(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | '=' | ':' | '(' | '[' | '<' | ',' | ';' | ')' | ']' | '>'
        )
}

fn redact_extra_secrets(input: &str) -> String {
    const PREFIXES: &[&str] = &["ghu_", "ghs_", "ghr_", concat!("xox", "a-")];
    const KV_KEYS: &[&str] = &["password=", "api_key=", "access_token="];
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        let prev = out.chars().next_back();
        let rest_lower = &lower[i..];
        let matched_kv = if is_token_boundary(prev) {
            KV_KEYS.iter().find(|k| rest_lower.starts_with(*k))
        } else {
            None
        };
        if let Some(key) = matched_kv {
            let value_start = i + key.len();
            out.push_str(&input[i..value_start]);
            out.push_str("[redacted]");
            let value_len = input[value_start..]
                .find(|c: char| is_secret_stop(c) || c == '&')
                .unwrap_or(input.len() - value_start);
            i = value_start + value_len;
            continue;
        }
        let matched_prefix = if is_token_boundary(prev) {
            PREFIXES.iter().find(|p| rest_lower.starts_with(*p))
        } else {
            None
        };
        if matched_prefix.is_some() {
            out.push_str("[redacted]");
            let token_len = input[i..].find(is_secret_stop).unwrap_or(input.len() - i);
            i += token_len;
            continue;
        }
        let ch = input[i..].chars().next().expect("valid char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(super) fn sanitize_provider_text(
    raw: &str,
    max_bytes: usize,
    client: &GitHubScmClient,
) -> SanitizedText {
    let mut cleaned = String::with_capacity(raw.len());
    let mut altered = false;
    for ch in raw.chars() {
        if is_unsafe_format_char(ch) {
            altered = true;
        } else if ch.is_control() {
            altered = true;
            cleaned.push(' ');
        } else {
            cleaned.push(ch);
        }
    }
    let trimmed = cleaned.trim();
    let tok_redacted = client.redact_tokens(trimmed);
    let run_redacted = crate::repo_tools::redact_run_text(&tok_redacted, &[]);
    let extra_redacted = redact_extra_secrets(&run_redacted);
    if extra_redacted != trimmed {
        altered = true;
    }
    let truncated = extra_redacted.len() > max_bytes;
    let value = if truncated {
        truncate_string(&extra_redacted, max_bytes)
    } else {
        extra_redacted
    };
    SanitizedText {
        value,
        altered,
        truncated,
    }
}

pub(super) fn sanitize_status_token(raw: &str, client: &GitHubScmClient) -> Option<String> {
    if raw.is_empty()
        || raw.len() > MAX_STATUS_BYTES
        || !raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
        || client.redact_tokens(raw) != raw
    {
        return None;
    }
    Some(raw.to_owned())
}

pub(super) fn sanitize_url(raw: &str, client: &GitHubScmClient) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_URL_BYTES {
        return None;
    }
    if raw
        .chars()
        .any(|c| c.is_control() || is_unsafe_format_char(c))
    {
        return None;
    }
    let sanitized = sanitize_provider_text(raw, MAX_URL_BYTES, client);
    if sanitized.altered || sanitized.truncated || sanitized.value != raw {
        return None;
    }
    let url = reqwest::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
    {
        return None;
    }
    Some(raw.to_owned())
}

pub(super) fn sanitize_timestamp(raw: Option<&str>) -> Result<Option<String>, ()> {
    let Some(value) = raw else {
        return Ok(None);
    };
    if !value.is_ascii() || value.len() > MAX_TIMESTAMP_BYTES || value.len() < 20 {
        return Err(());
    }
    let n = |a: usize, b: usize| value.get(a..b)?.parse::<i64>().ok();
    let month = n(5, 7).ok_or(())?;
    let day = n(8, 10).ok_or(())?;
    let hour = n(11, 13).ok_or(())?;
    let minute = n(14, 16).ok_or(())?;
    let second = n(17, 19).ok_or(())?;
    let _year = n(0, 4).ok_or(())?;
    if &value[4..5] != "-"
        || &value[7..8] != "-"
        || &value[10..11] != "T"
        || &value[13..14] != ":"
        || &value[16..17] != ":"
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return Err(());
    }
    let suffix = &value[19..];
    let valid_suffix = suffix == "Z"
        || suffix
            .strip_prefix('.')
            .and_then(|s| s.strip_suffix('Z'))
            .is_some_and(|frac| {
                (1..=9).contains(&frac.len()) && frac.bytes().all(|b| b.is_ascii_digit())
            });
    if !valid_suffix {
        return Err(());
    }
    Ok(Some(value.to_owned()))
}

pub(super) fn timestamp_whole_seconds(ts: Option<&str>) -> Option<String> {
    let value = ts?;
    (value.len() >= 20).then(|| format!("{}Z", &value[..19]))
}

fn scope_from_op(op: &str, fallback: CiEvidenceScope) -> CiEvidenceScope {
    match op {
        "ci_protection" | "ci_branch" | "ci_rules" => CiEvidenceScope::BranchRequirements,
        "list_check_runs" => CiEvidenceScope::CheckRuns,
        "list_commit_statuses" => CiEvidenceScope::CommitStatuses,
        "candidate_ci_workflow_runs" => CiEvidenceScope::WorkflowRuns,
        _ => fallback,
    }
}

pub(super) fn classify_scm_error(
    err: ScmError,
    fallback_scope: CiEvidenceScope,
    client: &GitHubScmClient,
) -> (CiEvidenceScope, CiGapKind, String) {
    match err {
        ScmError::Http {
            op,
            status: status @ (401 | 403),
            message,
        } => {
            let scope = scope_from_op(op, fallback_scope);
            let clean = sanitize_provider_text(&message, MAX_MESSAGE_BYTES, client).value;
            (
                scope,
                CiGapKind::AccessDenied { status },
                if clean.is_empty() {
                    format!("GitHub returned HTTP {status}")
                } else {
                    clean
                },
            )
        }
        ScmError::Http {
            op,
            status: 404,
            message,
        } => {
            let scope = scope_from_op(op, fallback_scope);
            let clean = sanitize_provider_text(&message, MAX_MESSAGE_BYTES, client).value;
            (
                scope,
                CiGapKind::NotFound,
                if clean.is_empty() {
                    "GitHub resource not found".into()
                } else {
                    clean
                },
            )
        }
        ScmError::Http {
            op,
            status,
            message,
        } => {
            let clean = sanitize_provider_text(&message, MAX_MESSAGE_BYTES, client).value;
            if status == 400
                && op == "read-only request"
                && clean.contains("exceeded the size limit")
            {
                (fallback_scope, CiGapKind::Truncated, clean)
            } else {
                let scope = scope_from_op(op, fallback_scope);
                (
                    scope,
                    CiGapKind::HttpError { status },
                    if clean.is_empty() {
                        format!("GitHub returned HTTP {status}")
                    } else {
                        clean
                    },
                )
            }
        }
        ScmError::Transport { op } => {
            let scope = scope_from_op(op, fallback_scope);
            (
                scope,
                CiGapKind::Transport,
                format!("GitHub transport error during {op}"),
            )
        }
        ScmError::InvalidResponse { op } => {
            let scope = scope_from_op(op, fallback_scope);
            (
                scope,
                CiGapKind::InvalidOrMismatchedData,
                format!("GitHub returned incomplete, conflicting, or invalid data during {op}"),
            )
        }
        other => {
            let clean = sanitize_provider_text(&other.to_string(), MAX_MESSAGE_BYTES, client).value;
            (fallback_scope, CiGapKind::InvalidOrMismatchedData, clean)
        }
    }
}

fn repo_matches(actual: Option<&str>, expected: &str) -> bool {
    actual.is_some_and(|slug| slug.eq_ignore_ascii_case(expected))
}

fn check_source_order(source: &CheckSource) -> (u8, Option<u64>) {
    match source {
        CheckSource::Run { app_id } => (0, *app_id),
        CheckSource::CommitStatus => (1, None),
    }
}

impl GitHubScmClient {
    async fn read_branch_tip(
        &self,
        repo: &str,
        branch: &str,
        op: &'static str,
    ) -> Result<String, ScmError> {
        let path = format!("/repos/{repo}/branches/{}", encode_component(branch));
        let value = self.readonly_json(&path, op).await?;
        let parsed: BranchTipPayload =
            serde_json::from_value(value).map_err(|_| ScmError::InvalidResponse { op })?;
        if parsed.name != branch || !is_full_oid(&parsed.commit.sha) {
            return Err(ScmError::InvalidResponse { op });
        }
        Ok(parsed.commit.sha)
    }

    pub(super) fn sanitize_candidate_ci(
        &self,
        raw: CandidateCi,
        gaps: &mut GapList,
    ) -> CandidateChecksEvidence {
        let mut required_truncated = false;
        let mut required = Vec::with_capacity(raw.required.len().min(MAX_EVIDENCE_REQUIRED));
        for entry in raw.required {
            if required.len() >= MAX_EVIDENCE_REQUIRED {
                required_truncated = true;
                gaps.push(
                    CiEvidenceScope::BranchRequirements,
                    CiGapKind::Truncated,
                    "required check list exceeded evidence output bound".into(),
                );
                break;
            }
            let context = sanitize_provider_text(&entry.context, MAX_NAME_BYTES, self);
            if context.altered || context.truncated || context.value.is_empty() {
                gaps.push(
                    CiEvidenceScope::BranchRequirements,
                    if context.truncated {
                        CiGapKind::Truncated
                    } else {
                        CiGapKind::InvalidOrMismatchedData
                    },
                    "required check context required sanitization or truncation".into(),
                );
            }
            if !context.value.is_empty() {
                required.push(RequiredCheck {
                    context: context.value,
                    app_id: entry.app_id,
                });
            }
        }
        required.sort_by(|a, b| {
            a.context
                .cmp(&b.context)
                .then_with(|| a.app_id.cmp(&b.app_id))
        });

        let mut checks_truncated = false;
        let mut checks = Vec::with_capacity(raw.checks.len().min(MAX_EVIDENCE_CHECKS));
        for entry in raw.checks {
            if checks.len() >= MAX_EVIDENCE_CHECKS {
                checks_truncated = true;
                gaps.push(
                    CiEvidenceScope::CandidateCi,
                    CiGapKind::Truncated,
                    "check list exceeded evidence output bound".into(),
                );
                break;
            }
            let scope = match entry.source {
                CheckSource::Run { .. } => CiEvidenceScope::CheckRuns,
                CheckSource::CommitStatus => CiEvidenceScope::CommitStatuses,
            };
            if entry.id == 0 {
                gaps.push(
                    scope.clone(),
                    CiGapKind::InvalidOrMismatchedData,
                    "check entry reported invalid id 0".into(),
                );
                continue;
            }
            let ledger_id = entry.ledger_id();
            let name = sanitize_provider_text(&entry.name, MAX_NAME_BYTES, self);
            if name.altered || name.truncated || name.value.is_empty() {
                gaps.push(
                    scope.clone(),
                    if name.truncated {
                        CiGapKind::Truncated
                    } else {
                        CiGapKind::InvalidOrMismatchedData
                    },
                    "check name required sanitization or truncation".into(),
                );
            }
            let Some(status) = sanitize_status_token(&entry.status, self) else {
                gaps.push(
                    scope,
                    CiGapKind::InvalidOrMismatchedData,
                    "check status contained invalid characters".into(),
                );
                continue;
            };
            let conclusion = match entry.conclusion.as_deref() {
                Some(raw_conc) => match sanitize_status_token(raw_conc, self) {
                    Some(conc) => Some(conc),
                    None => {
                        gaps.push(
                            scope,
                            CiGapKind::InvalidOrMismatchedData,
                            "check conclusion contained invalid characters".into(),
                        );
                        continue;
                    }
                },
                None => None,
            };
            let html_url = entry
                .html_url
                .as_deref()
                .and_then(|u| sanitize_url(u, self));
            if !name.value.is_empty() {
                checks.push(CheckEvidence {
                    source: entry.source,
                    check_id: entry.id,
                    ledger_id,
                    name: name.value,
                    status,
                    conclusion,
                    html_url,
                });
            }
        }
        checks.sort_by(|a, b| {
            check_source_order(&a.source)
                .cmp(&check_source_order(&b.source))
                .then_with(|| a.check_id.cmp(&b.check_id))
                .then_with(|| a.name.cmp(&b.name))
        });

        CandidateChecksEvidence {
            required,
            checks,
            checks_truncated,
            required_truncated,
        }
    }

    async fn read_workflow_runs(
        &self,
        req: &CandidateCiRequest,
        gaps: &mut GapList,
    ) -> (Vec<WorkflowRunEvidence>, bool) {
        let mut runs = Vec::new();
        let mut seen_run_ids = HashSet::new();
        let mut expected_total: Option<u64> = None;
        let mut processed: u64 = 0;
        let mut complete = true;
        let encoded_branch = encode_component(&req.lead_branch);

        for page in 1..=MAX_WORKFLOW_RUN_PAGES {
            let path = format!(
                "/repos/{}/actions/runs?branch={encoded_branch}&event=push&head_sha={}&per_page=100&page={page}",
                req.repo_slug, req.head_sha
            );
            let value = match self
                .readonly_json(&path, "candidate_ci_workflow_runs")
                .await
            {
                Ok(v) => v,
                Err(err) => {
                    let (scope, kind, msg) =
                        classify_scm_error(err, CiEvidenceScope::WorkflowRuns, self);
                    gaps.push(scope, kind, msg);
                    complete = false;
                    break;
                }
            };
            let parsed: WorkflowRunsPage = match serde_json::from_value(value) {
                Ok(p) => p,
                Err(_) => {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::InvalidOrMismatchedData,
                        "GitHub returned an invalid workflow runs payload".into(),
                    );
                    complete = false;
                    break;
                }
            };
            let Some(total) = parsed.total_count else {
                gaps.push(
                    CiEvidenceScope::WorkflowRuns,
                    CiGapKind::IncompletePagination,
                    "workflow runs response omitted total_count".into(),
                );
                complete = false;
                break;
            };
            if let Some(prev_total) = expected_total {
                if prev_total != total {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::ChangingData,
                        "workflow runs total_count changed during pagination".into(),
                    );
                    complete = false;
                    break;
                }
            } else {
                expected_total = Some(total);
            }
            let received = parsed.workflow_runs.len();
            if received == 0 && processed < total {
                gaps.push(
                    CiEvidenceScope::WorkflowRuns,
                    CiGapKind::IncompletePagination,
                    "workflow runs pagination ended before total_count".into(),
                );
                complete = false;
                break;
            }
            let mut hit_bound = false;
            for raw in parsed.workflow_runs {
                processed = processed.saturating_add(1);
                if runs.len() >= MAX_WORKFLOW_RUNS {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::Truncated,
                        "workflow run list exceeded evidence output bound".into(),
                    );
                    complete = false;
                    hit_bound = true;
                    break;
                }
                let Some(run_id) = raw.id.filter(|&id| id > 0) else {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::InvalidOrMismatchedData,
                        "workflow run omitted or returned invalid id".into(),
                    );
                    complete = false;
                    continue;
                };
                if !seen_run_ids.insert(run_id) {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::DuplicateOrConflict,
                        format!("duplicate workflow run id {run_id} encountered"),
                    );
                    complete = false;
                    continue;
                }
                let Some(run_attempt) = raw.run_attempt.filter(|&a| a >= 1) else {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::InvalidOrMismatchedData,
                        format!("workflow run {run_id} omitted or returned invalid run_attempt"),
                    );
                    complete = false;
                    continue;
                };
                if raw.workflow_id == Some(0) {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::InvalidOrMismatchedData,
                        format!("workflow run {run_id} reported invalid workflow_id 0"),
                    );
                    complete = false;
                    continue;
                }
                let head_repo_ok = match &raw.head_repository {
                    None | Some(None) => true,
                    Some(Some(head_repo)) => {
                        repo_matches(head_repo.full_name.as_deref(), &req.repo_slug)
                    }
                };
                if !repo_matches(
                    raw.repository.as_ref().and_then(|r| r.full_name.as_deref()),
                    &req.repo_slug,
                ) || !head_repo_ok
                    || raw.event.as_deref() != Some("push")
                    || raw.head_branch.as_deref() != Some(req.lead_branch.as_str())
                    || raw.head_sha.as_deref() != Some(req.head_sha.as_str())
                {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::MismatchedTarget,
                        format!(
                            "workflow run {run_id} did not match requested repo, branch, event, or SHA"
                        ),
                    );
                    complete = false;
                    continue;
                }
                let name =
                    sanitize_provider_text(raw.name.as_deref().unwrap_or(""), MAX_NAME_BYTES, self);
                if name.altered || name.truncated || name.value.is_empty() {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        if name.truncated {
                            CiGapKind::Truncated
                        } else {
                            CiGapKind::InvalidOrMismatchedData
                        },
                        format!("workflow run {run_id} name required sanitization or truncation"),
                    );
                    complete = false;
                }
                let Some(status) = raw
                    .status
                    .as_deref()
                    .and_then(|s| sanitize_status_token(s, self))
                else {
                    gaps.push(
                        CiEvidenceScope::WorkflowRuns,
                        CiGapKind::InvalidOrMismatchedData,
                        format!("workflow run {run_id} returned invalid status"),
                    );
                    complete = false;
                    continue;
                };
                let conclusion = match raw.conclusion.as_deref() {
                    Some(raw_conc) => match sanitize_status_token(raw_conc, self) {
                        Some(conc) => Some(conc),
                        None => {
                            gaps.push(
                                CiEvidenceScope::WorkflowRuns,
                                CiGapKind::InvalidOrMismatchedData,
                                format!("workflow run {run_id} returned invalid conclusion"),
                            );
                            complete = false;
                            continue;
                        }
                    },
                    None => None,
                };
                let created_at = match sanitize_timestamp(raw.created_at.as_deref()) {
                    Ok(ts) => ts,
                    Err(()) => {
                        gaps.push(
                            CiEvidenceScope::WorkflowRuns,
                            CiGapKind::InvalidOrMismatchedData,
                            format!("workflow run {run_id} returned invalid created_at"),
                        );
                        complete = false;
                        None
                    }
                };
                let run_started_at = match sanitize_timestamp(raw.run_started_at.as_deref()) {
                    Ok(ts) => ts,
                    Err(()) => {
                        gaps.push(
                            CiEvidenceScope::WorkflowRuns,
                            CiGapKind::InvalidOrMismatchedData,
                            format!("workflow run {run_id} returned invalid run_started_at"),
                        );
                        complete = false;
                        None
                    }
                };
                let updated_at = match sanitize_timestamp(raw.updated_at.as_deref()) {
                    Ok(ts) => ts,
                    Err(()) => {
                        gaps.push(
                            CiEvidenceScope::WorkflowRuns,
                            CiGapKind::InvalidOrMismatchedData,
                            format!("workflow run {run_id} returned invalid updated_at"),
                        );
                        complete = false;
                        None
                    }
                };
                let html_url = raw.html_url.as_deref().and_then(|u| sanitize_url(u, self));
                runs.push(WorkflowRunEvidence {
                    run_id,
                    workflow_id: raw.workflow_id,
                    run_attempt,
                    name: name.value,
                    event: "push".into(),
                    head_branch: req.lead_branch.clone(),
                    head_sha: req.head_sha.clone(),
                    status,
                    conclusion,
                    created_at,
                    run_started_at,
                    updated_at,
                    html_url,
                    jobs: Vec::new(),
                    jobs_complete: false,
                });
            }
            if hit_bound {
                break;
            }
            if processed > total {
                gaps.push(
                    CiEvidenceScope::WorkflowRuns,
                    CiGapKind::ChangingData,
                    "workflow runs pagination exceeded reported total_count".into(),
                );
                complete = false;
                break;
            }
            if processed == total {
                break;
            }
            if page == MAX_WORKFLOW_RUN_PAGES {
                gaps.push(
                    CiEvidenceScope::WorkflowRuns,
                    CiGapKind::Truncated,
                    "workflow runs pagination exceeded the page bound".into(),
                );
                complete = false;
            }
        }

        runs.sort_by_key(|run| (run.run_id, run.run_attempt));

        let mut total_jobs_collected = 0usize;
        for (idx, run) in runs.iter_mut().enumerate() {
            if idx >= MAX_JOB_FETCH_RUNS {
                gaps.push(
                    CiEvidenceScope::WorkflowJobs {
                        run_id: run.run_id,
                        run_attempt: run.run_attempt,
                    },
                    CiGapKind::Truncated,
                    "workflow run job fetch exceeded the per-request run bound".into(),
                );
                complete = false;
                continue;
            }
            let (jobs, jobs_ok) = self
                .read_workflow_run_jobs(
                    &req.repo_slug,
                    &req.head_sha,
                    run.run_id,
                    run.run_attempt,
                    &mut total_jobs_collected,
                    gaps,
                )
                .await;
            run.jobs = jobs;
            run.jobs_complete = jobs_ok;
            if !jobs_ok {
                complete = false;
            }
        }

        (runs, complete)
    }

    async fn read_workflow_run_jobs(
        &self,
        repo: &str,
        head_sha: &str,
        run_id: u64,
        run_attempt: u64,
        total_jobs_collected: &mut usize,
        gaps: &mut GapList,
    ) -> (Vec<WorkflowJobEvidence>, bool) {
        let scope = CiEvidenceScope::WorkflowJobs {
            run_id,
            run_attempt,
        };
        let mut jobs = Vec::new();
        let mut seen_job_ids = HashSet::new();
        let mut seen_job_names = HashSet::new();
        let mut expected_total: Option<u64> = None;
        let mut processed: u64 = 0;
        let mut complete = true;

        for page in 1..=MAX_JOB_PAGES_PER_RUN {
            let path = format!(
                "/repos/{repo}/actions/runs/{run_id}/attempts/{run_attempt}/jobs?per_page=100&page={page}"
            );
            let value = match self
                .readonly_json(&path, "candidate_ci_workflow_jobs")
                .await
            {
                Ok(v) => v,
                Err(err) => {
                    let (_, kind, msg) = classify_scm_error(err, scope.clone(), self);
                    gaps.push(scope, kind, msg);
                    return (jobs, false);
                }
            };
            let parsed: WorkflowJobsPage = match serde_json::from_value(value) {
                Ok(p) => p,
                Err(_) => {
                    gaps.push(
                        scope,
                        CiGapKind::InvalidOrMismatchedData,
                        format!("GitHub returned an invalid jobs payload for run {run_id}"),
                    );
                    return (jobs, false);
                }
            };
            let Some(total) = parsed.total_count else {
                gaps.push(
                    scope,
                    CiGapKind::IncompletePagination,
                    format!("jobs response omitted total_count for run {run_id}"),
                );
                return (jobs, false);
            };
            if let Some(prev_total) = expected_total {
                if prev_total != total {
                    gaps.push(
                        scope,
                        CiGapKind::ChangingData,
                        format!("jobs total_count changed during pagination for run {run_id}"),
                    );
                    return (jobs, false);
                }
            } else {
                expected_total = Some(total);
            }
            let received = parsed.jobs.len();
            if received == 0 && processed < total {
                gaps.push(
                    scope,
                    CiGapKind::IncompletePagination,
                    format!("jobs pagination ended before total_count for run {run_id}"),
                );
                return (jobs, false);
            }
            let mut hit_bound = false;
            for raw in parsed.jobs {
                processed = processed.saturating_add(1);
                if jobs.len() >= MAX_JOBS_PER_RUN || *total_jobs_collected >= MAX_TOTAL_JOBS {
                    gaps.push(
                        scope.clone(),
                        CiGapKind::Truncated,
                        format!("jobs list exceeded evidence output bound for run {run_id}"),
                    );
                    complete = false;
                    hit_bound = true;
                    break;
                }
                let Some(job_id) = raw.id.filter(|&id| id > 0) else {
                    gaps.push(
                        scope.clone(),
                        CiGapKind::InvalidOrMismatchedData,
                        format!("job in run {run_id} omitted or returned invalid id"),
                    );
                    complete = false;
                    continue;
                };
                if !seen_job_ids.insert(job_id) {
                    gaps.push(
                        scope.clone(),
                        CiGapKind::DuplicateOrConflict,
                        format!("duplicate job id {job_id} in run {run_id}"),
                    );
                    complete = false;
                    continue;
                }
                if raw.run_id != Some(run_id)
                    || raw.run_attempt != Some(run_attempt)
                    || raw.head_sha.as_deref() != Some(head_sha)
                {
                    gaps.push(
                        scope.clone(),
                        CiGapKind::MismatchedTarget,
                        format!(
                            "job {job_id} did not match run {run_id} attempt {run_attempt} and SHA"
                        ),
                    );
                    complete = false;
                    continue;
                }
                let name =
                    sanitize_provider_text(raw.name.as_deref().unwrap_or(""), MAX_NAME_BYTES, self);
                if name.altered || name.truncated || name.value.is_empty() {
                    gaps.push(
                        scope.clone(),
                        if name.truncated {
                            CiGapKind::Truncated
                        } else {
                            CiGapKind::InvalidOrMismatchedData
                        },
                        format!("job {job_id} name required sanitization or truncation"),
                    );
                    complete = false;
                }
                if !name.value.is_empty() && !seen_job_names.insert(name.value.to_ascii_lowercase())
                {
                    gaps.push(
                        scope.clone(),
                        CiGapKind::DuplicateOrConflict,
                        format!("duplicate job name in run {run_id} attempt {run_attempt}"),
                    );
                    complete = false;
                }
                let workflow_name = raw.workflow_name.as_deref().and_then(|wn| {
                    let s = sanitize_provider_text(wn, MAX_NAME_BYTES, self);
                    if s.altered || s.truncated {
                        gaps.push(
                            scope.clone(),
                            if s.truncated {
                                CiGapKind::Truncated
                            } else {
                                CiGapKind::InvalidOrMismatchedData
                            },
                            format!(
                                "job {job_id} workflow_name required sanitization or truncation"
                            ),
                        );
                        complete = false;
                    }
                    (!s.value.is_empty()).then_some(s.value)
                });
                let Some(status) = raw
                    .status
                    .as_deref()
                    .and_then(|s| sanitize_status_token(s, self))
                else {
                    gaps.push(
                        scope.clone(),
                        CiGapKind::InvalidOrMismatchedData,
                        format!("job {job_id} returned invalid status"),
                    );
                    complete = false;
                    continue;
                };
                let conclusion = match raw.conclusion.as_deref() {
                    Some(raw_conc) => match sanitize_status_token(raw_conc, self) {
                        Some(conc) => Some(conc),
                        None => {
                            gaps.push(
                                scope.clone(),
                                CiGapKind::InvalidOrMismatchedData,
                                format!("job {job_id} returned invalid conclusion"),
                            );
                            complete = false;
                            continue;
                        }
                    },
                    None => None,
                };
                let created_at = match sanitize_timestamp(raw.created_at.as_deref()) {
                    Ok(ts) => ts,
                    Err(()) => {
                        gaps.push(
                            scope.clone(),
                            CiGapKind::InvalidOrMismatchedData,
                            format!("job {job_id} returned invalid created_at"),
                        );
                        complete = false;
                        None
                    }
                };
                let started_at = match sanitize_timestamp(raw.started_at.as_deref()) {
                    Ok(ts) => ts,
                    Err(()) => {
                        gaps.push(
                            scope.clone(),
                            CiGapKind::InvalidOrMismatchedData,
                            format!("job {job_id} returned invalid started_at"),
                        );
                        complete = false;
                        None
                    }
                };
                let completed_at = match sanitize_timestamp(raw.completed_at.as_deref()) {
                    Ok(ts) => ts,
                    Err(()) => {
                        gaps.push(
                            scope.clone(),
                            CiGapKind::InvalidOrMismatchedData,
                            format!("job {job_id} returned invalid completed_at"),
                        );
                        complete = false;
                        None
                    }
                };
                let started_whole = timestamp_whole_seconds(started_at.as_deref());
                let completed_whole = timestamp_whole_seconds(completed_at.as_deref());
                let duration_seconds =
                    duration_seconds(started_whole.as_deref(), completed_whole.as_deref());
                let runner_name = raw.runner_name.as_deref().and_then(|rn| {
                    let s = sanitize_provider_text(rn, MAX_RUNNER_NAME_BYTES, self);
                    if s.altered || s.truncated {
                        gaps.push(
                            scope.clone(),
                            if s.truncated {
                                CiGapKind::Truncated
                            } else {
                                CiGapKind::InvalidOrMismatchedData
                            },
                            format!("job {job_id} runner_name required sanitization or truncation"),
                        );
                        complete = false;
                    }
                    (!s.value.is_empty()).then_some(s.value)
                });
                let mut labels = Vec::new();
                if let Some(raw_labels) = raw.labels {
                    for raw_label in raw_labels {
                        if labels.len() >= MAX_JOB_LABELS {
                            gaps.push(
                                scope.clone(),
                                CiGapKind::Truncated,
                                format!("job {job_id} labels exceeded output bound"),
                            );
                            complete = false;
                            break;
                        }
                        let s = sanitize_provider_text(&raw_label, MAX_LABEL_BYTES, self);
                        if s.altered || s.truncated {
                            gaps.push(
                                scope.clone(),
                                if s.truncated {
                                    CiGapKind::Truncated
                                } else {
                                    CiGapKind::InvalidOrMismatchedData
                                },
                                format!("job {job_id} label required sanitization or truncation"),
                            );
                            complete = false;
                        }
                        if !s.value.is_empty() {
                            labels.push(s.value);
                        }
                    }
                }
                let html_url = raw.html_url.as_deref().and_then(|u| sanitize_url(u, self));
                *total_jobs_collected = total_jobs_collected.saturating_add(1);
                jobs.push(WorkflowJobEvidence {
                    job_id,
                    run_id,
                    run_attempt,
                    workflow_name,
                    name: name.value,
                    status,
                    conclusion,
                    created_at,
                    started_at,
                    completed_at,
                    duration_seconds,
                    runner_name,
                    labels,
                    html_url,
                });
            }
            if hit_bound {
                break;
            }
            if processed > total {
                gaps.push(
                    scope,
                    CiGapKind::ChangingData,
                    format!("jobs pagination exceeded reported total_count for run {run_id}"),
                );
                return (jobs, false);
            }
            if processed == total {
                break;
            }
            if page == MAX_JOB_PAGES_PER_RUN {
                gaps.push(
                    scope.clone(),
                    CiGapKind::Truncated,
                    format!("jobs pagination exceeded the page bound for run {run_id}"),
                );
                complete = false;
            }
        }

        jobs.sort_by_key(|job| job.job_id);
        (jobs, complete)
    }

    pub(super) async fn read_candidate_ci_evidence(
        &self,
        req: &CandidateCiRequest,
    ) -> Result<CandidateCiEvidence, ScmError> {
        validate_request(req)?;

        let base_before = self
            .read_branch_tip(&req.repo_slug, &req.base_branch, "candidate_ci_base_tip")
            .await?;
        if let Some(expected_base) = req.expected_base_sha.as_deref() {
            if base_before != expected_base {
                return Err(ScmError::Http {
                    op: "candidate_ci_base_stale",
                    status: 409,
                    message: "base branch tip does not match expected SHA".into(),
                });
            }
        }
        let lead_before = self
            .read_branch_tip(&req.repo_slug, &req.lead_branch, "candidate_ci_lead_tip")
            .await?;
        if lead_before != req.head_sha {
            return Err(ScmError::Http {
                op: "candidate_ci_lead_stale",
                status: 409,
                message: "lead branch tip does not match requested candidate SHA".into(),
            });
        }

        let mut gaps = GapList::new();
        let checks = match self
            .candidate_ci(&req.repo_slug, &req.base_branch, &req.head_sha)
            .await
        {
            Ok(raw_ci) => Some(self.sanitize_candidate_ci(raw_ci, &mut gaps)),
            Err(err) => {
                let (scope, kind, msg) =
                    classify_scm_error(err, CiEvidenceScope::CandidateCi, self);
                gaps.push(scope, kind, msg);
                None
            }
        };
        let (workflow_runs, workflow_runs_complete) = self.read_workflow_runs(req, &mut gaps).await;

        let base_after = self
            .read_branch_tip(&req.repo_slug, &req.base_branch, "candidate_ci_base_tip")
            .await?;
        if base_after != base_before {
            return Err(ScmError::Http {
                op: "candidate_ci_base_moved",
                status: 409,
                message: "base branch moved while reading CI evidence".into(),
            });
        }
        let lead_after = self
            .read_branch_tip(&req.repo_slug, &req.lead_branch, "candidate_ci_lead_tip")
            .await?;
        if lead_after != req.head_sha {
            return Err(ScmError::Http {
                op: "candidate_ci_lead_moved",
                status: 409,
                message: "lead branch moved while reading CI evidence".into(),
            });
        }

        Ok(CandidateCiEvidence {
            repo_slug: req.repo_slug.clone(),
            tips: VerifiedTips {
                base_branch: req.base_branch.clone(),
                base_sha: base_after,
                lead_branch: req.lead_branch.clone(),
                head_sha: lead_after,
                base_sha_matched_expected: req.expected_base_sha.as_ref().map(|_| true),
            },
            checks,
            workflow_runs,
            workflow_runs_complete,
            gaps: gaps.into_vec(),
        })
    }
}
