//! Ticket-bound, read-only candidate CI status handler for D35 §5.
//!
//! Reuses `delivery_push` binding, authority, origin, policy, and commit
//! ownership verification without relaxing any protection, reads the current
//! `RepoCiPolicy` and exact-SHA `test_results` from a single SQLite snapshot,
//! calls `read_and_classify_candidate_ci` with the host `ScmClient` without
//! holding any store lock across awaits, and revalidates everything after await.
use super::{
    delivery_push::{
        validate_inputs, verify_delivery_push_binding, AuthorityLease, CallerAuthority,
        DeliveryPushError, PushBinding, VerifiedPushState, VERIFIED_RUN_SQL_EXPR,
    },
    Hub,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use polyclave_hub::{
    pr_gate::delivery_ci::{
        read_and_classify_candidate_ci, DeliveryCiReason, DeliveryCiReasonCode,
        DeliveryCiReasonSeverity, DeliveryCiSummary, DeliveryCiVerdict, DeliveryCiWarning,
        ObservedDisposition,
    },
    scm::{
        CandidateCiRequest, CheckSource, CiEvidenceGap, CiEvidenceScope, CiGapKind, RequiredCheck,
        ScmClient, VerifiedTips,
    },
};
use polyclave_proto::{TestResultDto, TestResultSource, TestStatus};
use polyclave_store::{ControlMode, RepoCiPolicy, Store};
use rusqlite::params;
use serde::Serialize;
use serde_json::json;
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::task::spawn_blocking;

/// Strictly under `lead_http::DEFAULT_HTTP_TIMEOUT` (30s) so daemon responses
/// finish before the MCP HTTP client times out.
const DEFAULT_CI_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_POLICY_NAMES: usize = 200;
const MAX_POLICY_NAME_BYTES: usize = 200;
const MAX_RECORDED_RESULTS: usize = 1000;
const MAX_RESPONSE_REQUIRED: usize = 200;
const MAX_RESPONSE_CHECKS: usize = 500;
const MAX_RESPONSE_WORKFLOW_RUNS: usize = 100;
const MAX_RESPONSE_JOBS_PER_RUN: usize = 100;
const MAX_RESPONSE_TOTAL_JOBS: usize = 500;
const MAX_RESPONSE_JOB_LABELS: usize = 16;
const MAX_RESPONSE_WARNINGS: usize = 200;
const MAX_RESPONSE_REASONS: usize = 100;
const MAX_RESPONSE_GAPS: usize = 64;
const MAX_NAME_BYTES: usize = 200;
const MAX_LEDGER_ID_BYTES: usize = 128;
const MAX_RUNNER_NAME_BYTES: usize = 128;
const MAX_LABEL_BYTES: usize = 100;
const MAX_STATUS_BYTES: usize = 64;
const MAX_TIMESTAMP_BYTES: usize = 40;
const MAX_MESSAGE_BYTES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryCiObservedSources {
    pub required_check_count: usize,
    pub check_run_count: usize,
    pub commit_status_count: usize,
    pub workflow_run_count: usize,
    pub workflow_job_count: usize,
    pub recorded_result_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryCiObservedCheck {
    pub source: CheckSource,
    pub check_id: u64,
    pub ledger_id: String,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub required: bool,
    pub optional_in_policy: bool,
    pub is_latest: bool,
    pub superseded_by_check_id: Option<u64>,
    pub disposition: ObservedDisposition,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryCiObservedWorkflowJob {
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
    pub required: bool,
    pub optional_in_policy: bool,
    pub disposition: ObservedDisposition,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryCiObservedWorkflowRun {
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
    pub is_latest: bool,
    pub superseded_by_run_id: Option<u64>,
    pub jobs_complete: bool,
    pub disposition: ObservedDisposition,
    pub jobs: Vec<DeliveryCiObservedWorkflowJob>,
}

/// Sanitized, bounded, URL- and path-free CI status response.
/// Never grants merge approval or publish authorization.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryCiResponse {
    pub verdict: DeliveryCiVerdict,
    pub ci_satisfied: bool,
    pub read_complete: bool,
    pub response_truncated: bool,
    pub publish_authorized: bool,
    pub merge_approved: bool,
    pub ticket_id: String,
    pub repo_slug: String,
    pub source_branch: String,
    pub source_ref: String,
    pub source_sha: String,
    pub target_branch: String,
    pub target_ref: String,
    pub target_sha: String,
    pub range: String,
    pub commit_count: usize,
    pub control_mode: ControlMode,
    pub control_epoch: i64,
    pub verified_tips: Option<VerifiedTips>,
    pub policy: RepoCiPolicy,
    pub remote_required: Vec<RequiredCheck>,
    pub observed_sources: DeliveryCiObservedSources,
    pub observed_checks: Vec<DeliveryCiObservedCheck>,
    pub observed_workflow_runs: Vec<DeliveryCiObservedWorkflowRun>,
    pub warnings: Vec<DeliveryCiWarning>,
    pub reasons: Vec<DeliveryCiReason>,
    pub gaps: Vec<CiEvidenceGap>,
    pub legacy_ready: bool,
    pub host_run_passed: bool,
}

#[derive(Debug)]
pub enum DeliveryCiError {
    Invalid(&'static str),
    Forbidden {
        reason: &'static str,
        message: &'static str,
    },
    NotFound,
    Stale {
        reason: &'static str,
        message: &'static str,
    },
    ScmUnavailable,
    TimedOut,
    Internal,
}

impl DeliveryCiError {
    fn from_binding(err: DeliveryPushError) -> Self {
        match err {
            DeliveryPushError::Invalid(msg) => Self::Invalid(msg),
            DeliveryPushError::Forbidden { reason, message } => Self::Forbidden { reason, message },
            DeliveryPushError::NotFound => Self::NotFound,
            DeliveryPushError::Stale { reason, message } => {
                let mapped_msg = match reason {
                    "control_mode_changed" => {
                        "delivery CI status requires external_hub control mode"
                    }
                    "baseline_not_main" => "delivery CI status requires main baseline",
                    "local_only_policy" => {
                        "local_only policy does not allow remote candidate CI reads"
                    }
                    "preview_changed" => "candidate state changed during CI status check",
                    "destination_changed" => "derived CI repository destination changed",
                    "policy_changed" => "project SCM policy changed during CI status check",
                    _ => message,
                };
                Self::Stale {
                    reason,
                    message: mapped_msg,
                }
            }
            DeliveryPushError::Privacy { .. }
            | DeliveryPushError::PushFailed { .. }
            | DeliveryPushError::Internal => Self::Internal,
        }
    }

    pub fn into_response(self) -> Response {
        match self {
            Self::Invalid(message) => (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "code": "invalid_request",
                    "reason": "invalid_input",
                    "message": message,
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
            Self::Forbidden { reason, message } => (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "code": reason,
                    "reason": reason,
                    "message": message,
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                Json(json!({
                    "code": "not_found",
                    "reason": "ticket_missing",
                    "message": "Not found",
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
            Self::Stale { reason, message } => (
                StatusCode::CONFLICT,
                Json(json!({
                    "code": "stale",
                    "reason": reason,
                    "message": message,
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
            Self::ScmUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "code": "scm_unavailable",
                    "reason": "scm_unavailable",
                    "message": "host SCM client is unavailable",
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                    "gaps": [{
                        "scope": "candidate_ci",
                        "kind": "transport",
                        "message": "host SCM client is unavailable",
                    }],
                })),
            )
                .into_response(),
            Self::TimedOut => (
                StatusCode::GATEWAY_TIMEOUT,
                Json(json!({
                    "code": "timed_out",
                    "reason": "timed_out",
                    "message": "candidate CI status read timed out",
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                    "gaps": [{
                        "scope": "candidate_ci",
                        "kind": "transport",
                        "message": "candidate CI status read timed out",
                    }],
                })),
            )
                .into_response(),
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "code": "internal",
                    "reason": "internal",
                    "message": "Host operation failed",
                    "verdict": "incomplete",
                    "ci_satisfied": false,
                    "read_complete": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecordedResultKey {
    run_id: String,
    verified: bool,
    sha: String,
    source: TestResultSource,
    status: TestStatus,
    name: String,
    check_id: String,
    summary: String,
    recorded_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CiStateSnapshot {
    policy: RepoCiPolicy,
    raw_results: Vec<RecordedResultKey>,
    recorded_results: Vec<TestResultDto>,
}

fn validate_ci_policy(policy: &RepoCiPolicy) -> Result<(), DeliveryCiError> {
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
        return Err(DeliveryCiError::Stale {
            reason: "policy_invalid",
            message: "repository CI policy is invalid or ambiguous",
        });
    }
    Ok(())
}

/// Reads `RepoCiPolicy` and exact-SHA `test_results` for `ticket_id` from a
/// single consistent SQLite read snapshot. Never holds a lock across awaits.
fn read_atomic_ci_snapshot(
    store: &Store,
    ticket_id: &str,
    repo_slug: &str,
    head_sha: &str,
) -> Result<CiStateSnapshot, DeliveryCiError> {
    let ticket_id = ticket_id.to_owned();
    let repo_slug = repo_slug.to_owned();
    let head_sha = head_sha.to_owned();

    let (policy_rows, raw_results) = store
        .read(move |db| {
            let mut p_stmt = db.prepare(
                "SELECT ci_policy FROM repo_scm_settings WHERE lower(repo_slug)=lower(?1)",
            )?;
            let policy_rows = p_stmt
                .query_map([&repo_slug], |r| r.get::<_, Option<String>>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let run_sql = format!(
                "SELECT r.id, {VERIFIED_RUN_SQL_EXPR} AS verified
                 FROM runs r
                 WHERE r.ticket_id = ?1
                 ORDER BY r.created_at ASC, r.rowid ASC"
            );
            let mut run_stmt = db.prepare(&run_sql)?;
            let runs = run_stmt
                .query_map([&ticket_id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut res_stmt = db.prepare(
                "SELECT sha, source, status, name, check_id, summary, recorded_at
                 FROM test_results
                 WHERE run_id = ?1 AND sha = ?2
                 ORDER BY (source='worker_claim'), name, recorded_at, check_id",
            )?;
            let mut raw = Vec::new();
            let mut overflow = false;
            for (run_id, verified) in runs {
                let rows = res_stmt.query_map(params![run_id, head_sha], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                })?;
                for row in rows {
                    if raw.len() >= MAX_RECORDED_RESULTS {
                        overflow = true;
                        break;
                    }
                    let (sha, source_s, status_s, name, check_id, summary, recorded_at) = row?;
                    raw.push((
                        run_id.clone(),
                        verified,
                        sha,
                        source_s,
                        status_s,
                        name,
                        check_id,
                        summary,
                        recorded_at,
                    ));
                }
                if overflow {
                    break;
                }
            }
            Ok((policy_rows, if overflow { None } else { Some(raw) }))
        })
        .map_err(|_| DeliveryCiError::Internal)?;

    if policy_rows.len() > 1 {
        return Err(DeliveryCiError::Stale {
            reason: "policy_invalid",
            message: "repository CI policy is ambiguous",
        });
    }
    let policy = match policy_rows.into_iter().next().flatten() {
        Some(raw) => {
            serde_json::from_str::<RepoCiPolicy>(&raw).map_err(|_| DeliveryCiError::Stale {
                reason: "policy_invalid",
                message: "repository CI policy is invalid",
            })?
        }
        None => RepoCiPolicy::default(),
    };
    validate_ci_policy(&policy)?;

    let Some(raw_rows) = raw_results else {
        return Err(DeliveryCiError::Stale {
            reason: "recorded_results_limit",
            message: "recorded test results exceeded safety bound",
        });
    };

    let mut parsed_keys = Vec::with_capacity(raw_rows.len());
    let mut recorded_results = Vec::new();
    for (run_id, verified, sha, source_s, status_s, name, check_id, summary, recorded_at) in
        raw_rows
    {
        let source = TestResultSource::parse(&source_s).ok_or(DeliveryCiError::Stale {
            reason: "state_unavailable",
            message: "recorded test result source is invalid",
        })?;
        let status = TestStatus::parse(&status_s).ok_or(DeliveryCiError::Stale {
            reason: "state_unavailable",
            message: "recorded test result status is invalid",
        })?;
        // Include all results from R1-verified runs of this ticket at the exact
        // candidate SHA. For unverified runs on the same ticket, keep only
        // non-passing host/CI rows so failures still block while an unverified
        // run cannot supply a passing host_run for no_remote_ci.
        if verified
            || (status != TestStatus::Passed
                && matches!(source, TestResultSource::HostRun | TestResultSource::Ci))
        {
            recorded_results.push(TestResultDto {
                sha: sha.clone(),
                source,
                status,
                name: name.clone(),
                summary: summary.clone(),
                recorded_at: recorded_at.clone(),
            });
        }
        parsed_keys.push(RecordedResultKey {
            run_id,
            verified,
            sha,
            source,
            status,
            name,
            check_id,
            summary,
            recorded_at,
        });
    }

    Ok(CiStateSnapshot {
        policy,
        raw_results: parsed_keys,
        recorded_results,
    })
}

fn redact_url_spans(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        let next_http = rest.find("http://");
        let next_https = rest.find("https://");
        let start = match (next_http, next_https) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => {
                out.push_str(rest);
                break;
            }
        };
        out.push_str(&rest[..start]);
        out.push_str("[redacted-url]");
        let after = &rest[start..];
        let end = after
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '>' | ',' | ';')
            })
            .unwrap_or(after.len());
        rest = &after[end..];
    }
    out
}

const TOKEN_PREFIXES: &[&str] = &[
    concat!("github", "_", "pat", "_"),
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
];

fn is_token_tail_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_bearer_prev_ok(prev: Option<char>) -> bool {
    prev.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
}

fn is_bearer_token_stop(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '\\' | ')' | ']' | '}' | '>' | ',' | ';' | '`'
        )
}

fn redact_bearer_values(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < input.len() {
        let rest = &input[i..];
        let prev = out.chars().next_back();
        if is_bearer_prev_ok(prev)
            && rest.len() >= 6
            && rest.as_bytes()[..6].eq_ignore_ascii_case(b"bearer")
        {
            let mut j = i + 6;
            // Allow an optional closing quote right after "bearer" only when
            // followed by ':' or '=' (e.g., `{"bearer": "secret"}`).
            let mut quote_then_sep = false;
            if let Some(q @ ('"' | '\'')) = input[j..].chars().next() {
                let after_q = input[j + q.len_utf8()..].trim_start();
                if after_q.starts_with(':') || after_q.starts_with('=') {
                    quote_then_sep = true;
                    j += q.len_utf8();
                }
            }
            let sep_start = j;
            let mut saw_ws = false;
            let mut saw_kv = false;
            let mut k = j;
            while k < input.len() {
                let ch = input[k..].chars().next().expect("valid char boundary");
                if ch.is_whitespace() {
                    saw_ws = true;
                    k += ch.len_utf8();
                } else if !saw_kv && matches!(ch, ':' | '=') {
                    saw_kv = true;
                    k += ch.len_utf8();
                } else {
                    break;
                }
            }
            if (saw_ws || saw_kv) && (!quote_then_sep || saw_kv) && k < input.len() {
                let mut tok_start = k;
                let mut open_quote: Option<char> = None;
                if let Some(q @ ('"' | '\'')) = input[tok_start..].chars().next() {
                    open_quote = Some(q);
                    tok_start += q.len_utf8();
                }
                let tok_end = match open_quote {
                    Some(q) => input[tok_start..]
                        .find(|c: char| c == q || c.is_whitespace())
                        .map_or(input.len(), |off| tok_start + off),
                    None => input[tok_start..]
                        .find(is_bearer_token_stop)
                        .map_or(input.len(), |off| tok_start + off),
                };
                if tok_end > tok_start {
                    out.push_str(&input[i..sep_start]);
                    out.push_str(&input[sep_start..tok_start]);
                    let token = &input[tok_start..tok_end];
                    if token == "[redacted-token]" || token == "[redacted-url]" {
                        out.push_str(token);
                    } else {
                        out.push_str("[redacted-token]");
                    }
                    i = tok_end;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().expect("valid char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn redact_token_prefixes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        let mut matched = false;
        if prev_ok {
            for prefix in TOKEN_PREFIXES {
                if bytes[i..].starts_with(prefix.as_bytes()) {
                    let tail_start = i + prefix.len();
                    let mut tail_end = tail_start;
                    while tail_end < bytes.len() && is_token_tail_byte(bytes[tail_end]) {
                        tail_end += 1;
                    }
                    if tail_end - tail_start >= 8 {
                        out.push_str("[redacted-token]");
                        i = tail_end;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if !matched {
            let ch = input[i..].chars().next().expect("valid char boundary");
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_token_like_words(input: &str) -> String {
    redact_token_prefixes(&redact_bearer_values(input))
}

fn sanitize_text(raw: &str, max_bytes: usize, repo_cwd: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let without_path = if !repo_cwd.is_empty() && cleaned.contains(repo_cwd) {
        cleaned.replace(repo_cwd, "[redacted-path]")
    } else {
        cleaned
    };
    let without_urls = redact_url_spans(&without_path);
    let redacted = redact_token_like_words(&without_urls);
    let trimmed = redacted.trim();
    if trimmed.len() <= max_bytes {
        return trimmed.to_owned();
    }
    let cut = trimmed.floor_char_boundary(max_bytes);
    trimmed[..cut].to_owned()
}

fn sanitize_opt_text(raw: Option<String>, max_bytes: usize, repo_cwd: &str) -> Option<String> {
    raw.map(|s| sanitize_text(&s, max_bytes, repo_cwd))
        .filter(|s| !s.is_empty())
}

fn tips_match_binding(
    summary: &DeliveryCiSummary,
    binding: &PushBinding,
    expected_slug: &str,
) -> bool {
    let Some(tips) = summary.verified_tips.as_ref() else {
        return false;
    };
    summary.repo_slug.eq_ignore_ascii_case(expected_slug)
        && summary.base_branch == "main"
        && summary.expected_base_sha.as_deref() == Some(binding.expected_base_sha.as_str())
        && summary.lead_branch == binding.lead_branch
        && summary.head_sha == binding.expected_sha
        && tips.base_branch == "main"
        && tips.base_sha == binding.expected_base_sha
        && tips.base_sha_matched_expected == Some(true)
        && tips.lead_branch == binding.lead_branch
        && tips.head_sha == binding.expected_sha
}

fn build_response(
    binding: &PushBinding,
    state: &VerifiedPushState,
    ci_snapshot: &CiStateSnapshot,
    summary: DeliveryCiSummary,
) -> DeliveryCiResponse {
    let expected_slug = state.destination.target.repo_slug();
    let repo_cwd = state.repo_cwd.to_string_lossy().into_owned();
    let mut verdict = summary.verdict;
    let mut read_complete = summary.read_complete;
    let mut response_truncated = false;
    let mut tip_mismatch = false;

    if (summary.verified_tips.is_some() || verdict.is_satisfied())
        && !tips_match_binding(&summary, binding, expected_slug)
    {
        tip_mismatch = true;
        read_complete = false;
        if verdict != DeliveryCiVerdict::Blocked {
            verdict = DeliveryCiVerdict::Incomplete;
        }
    }

    let mut remote_required = Vec::new();
    for req in summary.remote_required {
        if remote_required.len() >= MAX_RESPONSE_REQUIRED {
            response_truncated = true;
            break;
        }
        remote_required.push(RequiredCheck {
            context: sanitize_text(&req.context, MAX_NAME_BYTES, &repo_cwd),
            app_id: req.app_id,
        });
    }

    let mut observed_checks = Vec::new();
    let mut check_run_count = 0usize;
    let mut commit_status_count = 0usize;
    for check in summary.observed_checks {
        if observed_checks.len() >= MAX_RESPONSE_CHECKS {
            response_truncated = true;
            break;
        }
        match check.source {
            CheckSource::Run { .. } => check_run_count += 1,
            CheckSource::CommitStatus => commit_status_count += 1,
        }
        observed_checks.push(DeliveryCiObservedCheck {
            source: check.source,
            check_id: check.check_id,
            ledger_id: sanitize_text(&check.ledger_id, MAX_LEDGER_ID_BYTES, &repo_cwd),
            name: sanitize_text(&check.name, MAX_NAME_BYTES, &repo_cwd),
            status: sanitize_text(&check.status, MAX_STATUS_BYTES, &repo_cwd),
            conclusion: sanitize_opt_text(check.conclusion, MAX_STATUS_BYTES, &repo_cwd),
            required: check.required,
            optional_in_policy: check.optional_in_policy,
            is_latest: check.is_latest,
            superseded_by_check_id: check.superseded_by_check_id,
            disposition: check.disposition,
        });
    }

    let mut observed_workflow_runs = Vec::new();
    let mut total_jobs = 0usize;
    for run in summary.observed_workflow_runs {
        if observed_workflow_runs.len() >= MAX_RESPONSE_WORKFLOW_RUNS {
            response_truncated = true;
            break;
        }
        let mut run_jobs_truncated = false;
        let mut jobs = Vec::new();
        for job in run.jobs {
            if jobs.len() >= MAX_RESPONSE_JOBS_PER_RUN || total_jobs >= MAX_RESPONSE_TOTAL_JOBS {
                response_truncated = true;
                run_jobs_truncated = true;
                break;
            }
            if job.labels.len() > MAX_RESPONSE_JOB_LABELS {
                response_truncated = true;
            }
            let labels = job
                .labels
                .into_iter()
                .take(MAX_RESPONSE_JOB_LABELS)
                .map(|l| sanitize_text(&l, MAX_LABEL_BYTES, &repo_cwd))
                .filter(|l| !l.is_empty())
                .collect();
            jobs.push(DeliveryCiObservedWorkflowJob {
                job_id: job.job_id,
                run_id: job.run_id,
                run_attempt: job.run_attempt,
                workflow_name: sanitize_opt_text(job.workflow_name, MAX_NAME_BYTES, &repo_cwd),
                name: sanitize_text(&job.name, MAX_NAME_BYTES, &repo_cwd),
                status: sanitize_text(&job.status, MAX_STATUS_BYTES, &repo_cwd),
                conclusion: sanitize_opt_text(job.conclusion, MAX_STATUS_BYTES, &repo_cwd),
                started_at: sanitize_opt_text(job.started_at, MAX_TIMESTAMP_BYTES, &repo_cwd),
                completed_at: sanitize_opt_text(job.completed_at, MAX_TIMESTAMP_BYTES, &repo_cwd),
                duration_seconds: job.duration_seconds,
                runner_name: sanitize_opt_text(job.runner_name, MAX_RUNNER_NAME_BYTES, &repo_cwd),
                labels,
                required: job.required,
                optional_in_policy: job.optional_in_policy,
                disposition: job.disposition,
            });
            total_jobs += 1;
        }
        observed_workflow_runs.push(DeliveryCiObservedWorkflowRun {
            run_id: run.run_id,
            workflow_id: run.workflow_id,
            run_attempt: run.run_attempt,
            name: sanitize_text(&run.name, MAX_NAME_BYTES, &repo_cwd),
            event: sanitize_text(&run.event, MAX_STATUS_BYTES, &repo_cwd),
            head_branch: sanitize_text(&run.head_branch, MAX_NAME_BYTES, &repo_cwd),
            head_sha: sanitize_text(&run.head_sha, MAX_TIMESTAMP_BYTES, &repo_cwd),
            status: sanitize_text(&run.status, MAX_STATUS_BYTES, &repo_cwd),
            conclusion: sanitize_opt_text(run.conclusion, MAX_STATUS_BYTES, &repo_cwd),
            created_at: sanitize_opt_text(run.created_at, MAX_TIMESTAMP_BYTES, &repo_cwd),
            run_started_at: sanitize_opt_text(run.run_started_at, MAX_TIMESTAMP_BYTES, &repo_cwd),
            updated_at: sanitize_opt_text(run.updated_at, MAX_TIMESTAMP_BYTES, &repo_cwd),
            is_latest: run.is_latest,
            superseded_by_run_id: run.superseded_by_run_id,
            jobs_complete: run.jobs_complete && !run_jobs_truncated,
            disposition: run.disposition,
            jobs,
        });
    }

    let mut warnings = Vec::new();
    for w in summary.warnings {
        if warnings.len() >= MAX_RESPONSE_WARNINGS {
            response_truncated = true;
            break;
        }
        warnings.push(DeliveryCiWarning {
            source: w.source,
            name: sanitize_text(&w.name, MAX_NAME_BYTES, &repo_cwd),
            status: sanitize_text(&w.status, MAX_STATUS_BYTES, &repo_cwd),
            conclusion: sanitize_opt_text(w.conclusion, MAX_STATUS_BYTES, &repo_cwd),
            reason: sanitize_text(&w.reason, MAX_MESSAGE_BYTES, &repo_cwd),
        });
    }

    let mut reasons = Vec::new();
    for r in summary.reasons {
        if reasons.len() >= MAX_RESPONSE_REASONS {
            response_truncated = true;
            break;
        }
        reasons.push(DeliveryCiReason {
            code: r.code,
            severity: r.severity,
            subject: sanitize_opt_text(r.subject, MAX_NAME_BYTES, &repo_cwd),
            message: sanitize_text(&r.message, MAX_MESSAGE_BYTES, &repo_cwd),
        });
    }

    let mut gaps = Vec::new();
    for g in summary.gaps {
        if gaps.len() >= MAX_RESPONSE_GAPS {
            response_truncated = true;
            break;
        }
        gaps.push(CiEvidenceGap {
            scope: g.scope,
            kind: g.kind,
            message: sanitize_text(&g.message, MAX_MESSAGE_BYTES, &repo_cwd),
        });
    }

    if tip_mismatch {
        if reasons.len() >= MAX_RESPONSE_REASONS {
            reasons.pop();
        }
        reasons.push(DeliveryCiReason {
            code: DeliveryCiReasonCode::TipMismatch,
            severity: DeliveryCiReasonSeverity::Incomplete,
            subject: Some(binding.lead_branch.clone()),
            message: "CI evidence did not match the verified ticket binding".to_owned(),
        });
        if gaps.len() >= MAX_RESPONSE_GAPS {
            gaps.pop();
        }
        gaps.push(CiEvidenceGap {
            scope: CiEvidenceScope::CandidateCi,
            kind: CiGapKind::MismatchedTarget,
            message: "CI evidence did not match the verified ticket binding".to_owned(),
        });
    }

    if response_truncated {
        read_complete = false;
        if verdict != DeliveryCiVerdict::Blocked {
            verdict = DeliveryCiVerdict::Incomplete;
        }
        if reasons.len() >= MAX_RESPONSE_REASONS {
            reasons.pop();
        }
        reasons.push(DeliveryCiReason {
            code: DeliveryCiReasonCode::IncompleteEvidence,
            severity: DeliveryCiReasonSeverity::Incomplete,
            subject: Some("response".to_owned()),
            message: "CI status response exceeded host bounds and was truncated".to_owned(),
        });
        if gaps.len() >= MAX_RESPONSE_GAPS {
            gaps.pop();
        }
        gaps.push(CiEvidenceGap {
            scope: CiEvidenceScope::CandidateCi,
            kind: CiGapKind::Truncated,
            message: "CI status response exceeded host bounds and was truncated".to_owned(),
        });
    }

    let verified_tips = summary.verified_tips.map(|t| VerifiedTips {
        base_branch: sanitize_text(&t.base_branch, MAX_NAME_BYTES, &repo_cwd),
        base_sha: sanitize_text(&t.base_sha, MAX_TIMESTAMP_BYTES, &repo_cwd),
        lead_branch: sanitize_text(&t.lead_branch, MAX_NAME_BYTES, &repo_cwd),
        head_sha: sanitize_text(&t.head_sha, MAX_TIMESTAMP_BYTES, &repo_cwd),
        base_sha_matched_expected: t.base_sha_matched_expected,
    });

    let ci_satisfied =
        verdict.is_satisfied() && read_complete && !response_truncated && gaps.is_empty();
    let read_complete = read_complete && !response_truncated && !tip_mismatch && gaps.is_empty();

    DeliveryCiResponse {
        verdict,
        ci_satisfied,
        read_complete,
        response_truncated,
        publish_authorized: false,
        merge_approved: false,
        ticket_id: binding.ticket_id.clone(),
        repo_slug: expected_slug.to_owned(),
        source_branch: binding.lead_branch.clone(),
        source_ref: format!("refs/heads/{}", binding.lead_branch),
        source_sha: binding.expected_sha.clone(),
        target_branch: "main".to_owned(),
        target_ref: "refs/heads/main".to_owned(),
        target_sha: binding.expected_base_sha.clone(),
        range: format!("{}..{}", binding.expected_base_sha, binding.expected_sha),
        commit_count: state.preview.commit_count,
        control_mode: state.preview.control_mode,
        control_epoch: state.preview.control_epoch,
        verified_tips,
        policy: ci_snapshot.policy.clone(),
        observed_sources: DeliveryCiObservedSources {
            required_check_count: remote_required.len(),
            check_run_count,
            commit_status_count,
            workflow_run_count: observed_workflow_runs.len(),
            workflow_job_count: total_jobs,
            recorded_result_count: ci_snapshot.recorded_results.len(),
        },
        remote_required,
        observed_checks,
        observed_workflow_runs,
        warnings,
        reasons,
        gaps,
        legacy_ready: summary.legacy_ready && !response_truncated && !tip_mismatch,
        host_run_passed: summary.host_run_passed,
    }
}

fn ci_timeout_for(hub: &Hub) -> Duration {
    #[cfg(test)]
    if let Some(override_timeout) = *hub
        .stage2
        .delivery_ci_timeout
        .lock()
        .unwrap_or_else(|e| e.into_inner())
    {
        return override_timeout;
    }
    let _ = hub;
    DEFAULT_CI_TIMEOUT
}

fn verify_scm_unchanged(hub: &Hub, original: &Arc<dyn ScmClient>) -> Result<(), DeliveryCiError> {
    match hub.scm() {
        Some(current) if Arc::ptr_eq(original, &current) => Ok(()),
        _ => Err(DeliveryCiError::Stale {
            reason: "scm_changed",
            message: "host SCM client changed during CI status check",
        }),
    }
}

impl Hub {
    pub async fn delivery_ci_status(
        &self,
        authority: CallerAuthority,
        ticket_id: String,
        lead_branch: String,
        expected_sha: String,
        expected_base_sha: String,
        expected_epoch: i64,
    ) -> Result<DeliveryCiResponse, DeliveryCiError> {
        let binding = PushBinding {
            ticket_id,
            lead_branch,
            expected_sha,
            expected_base_sha,
            expected_epoch,
        };
        validate_inputs(&binding).map_err(DeliveryCiError::Invalid)?;

        let timeout = ci_timeout_for(self);
        let hub = self.clone();
        tokio::time::timeout(timeout, async move {
            // Phase 1 (off executor): verify caller authority, ticket/epoch/pause/
            // refs/ownership/origin/SCM policy via delivery_push checks, then read
            // RepoCiPolicy and exact-SHA test_results from one consistent snapshot.
            let hub_pre = hub.clone();
            let binding_pre = binding.clone();
            let (auth_lease, before_state, ci_before) = spawn_blocking(move || {
                let auth_lease = AuthorityLease::capture(&hub_pre, authority)
                    .map_err(DeliveryCiError::from_binding)?;
                let state =
                    verify_delivery_push_binding(&hub_pre, &binding_pre, &auth_lease, None, None)
                        .map_err(DeliveryCiError::from_binding)?;
                let ci_snapshot = read_atomic_ci_snapshot(
                    &hub_pre.store,
                    &binding_pre.ticket_id,
                    state.destination.target.repo_slug(),
                    &binding_pre.expected_sha,
                )?;
                Ok::<_, DeliveryCiError>((auth_lease, state, ci_snapshot))
            })
            .await
            .map_err(|_| DeliveryCiError::Internal)??;

            // Clone SCM client handle and release the mutex before awaiting remote IO.
            let scm = hub.scm().ok_or(DeliveryCiError::ScmUnavailable)?;
            let ci_req = CandidateCiRequest {
                repo_slug: before_state.destination.target.repo_slug().to_owned(),
                lead_branch: binding.lead_branch.clone(),
                base_branch: "main".to_owned(),
                expected_base_sha: Some(binding.expected_base_sha.clone()),
                head_sha: binding.expected_sha.clone(),
            };

            // Phase 2: bounded read-only remote CI read and classification.
            let summary = read_and_classify_candidate_ci(
                scm.as_ref(),
                &ci_req,
                &ci_before.policy,
                &ci_before.recorded_results,
            )
            .await;

            // Phase 3 (off executor): revalidate authority, SCM client identity,
            // ticket/epoch/pause/refs/ownership/origin/SCM policy, RepoCiPolicy,
            // and exact-SHA recorded results after await.
            let hub_post = hub.clone();
            let binding_post = binding.clone();
            let auth_post = auth_lease.clone();
            let expected_state = before_state.clone();
            let expected_ci = ci_before.clone();
            let scm_post = scm.clone();
            let after_state = spawn_blocking(move || {
                verify_scm_unchanged(&hub_post, &scm_post)?;
                let after = verify_delivery_push_binding(
                    &hub_post,
                    &binding_post,
                    &auth_post,
                    Some(&expected_state),
                    None,
                )
                .map_err(DeliveryCiError::from_binding)?;
                let ci_after = read_atomic_ci_snapshot(
                    &hub_post.store,
                    &binding_post.ticket_id,
                    after.destination.target.repo_slug(),
                    &binding_post.expected_sha,
                )?;
                if ci_after.policy != expected_ci.policy {
                    return Err(DeliveryCiError::Stale {
                        reason: "policy_changed",
                        message: "repository CI policy changed during CI status check",
                    });
                }
                if ci_after.raw_results != expected_ci.raw_results {
                    return Err(DeliveryCiError::Stale {
                        reason: "recorded_results_changed",
                        message: "recorded test results changed during CI status check",
                    });
                }
                auth_post
                    .verify(&hub_post.store)
                    .map_err(DeliveryCiError::from_binding)?;
                if hub_post.is_closed() {
                    return Err(DeliveryCiError::Stale {
                        reason: "daemon_shutdown",
                        message: "daemon is shutting down",
                    });
                }
                verify_scm_unchanged(&hub_post, &scm_post)?;
                Ok::<_, DeliveryCiError>(after)
            })
            .await
            .map_err(|_| DeliveryCiError::Internal)??;

            Ok(build_response(&binding, &after_state, &ci_before, summary))
        })
        .await
        .map_err(|_| DeliveryCiError::TimedOut)?
    }
}
