#[cfg(test)]
use super::delivery_privacy::ScanRuntime;
use super::{
    delivery_privacy::{DeliveryPrivacyError, DeliveryPrivacyReport, DeliveryPrivacyStatus},
    is_strict_lower_sha1, DeliveryPreview, Hub, Lifecycle,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use polyclave_hub::{
    pr_gate::candidate_push::{
        self, BeforeSendCheck, CandidatePushError, CandidatePushErrorKind, CandidatePushOutcome,
        CandidatePushRequest, CandidatePushStatus, CandidateRemoteTips,
    },
    publish_origin::{resolve_publish_target, OriginRejection, PublishTarget},
};
use polyclave_proto::{ProtectedMode, ScmPolicy};
use polyclave_store::{
    stage3::{DeviceAccess, DeviceAuthorization, DeviceStream},
    ControlMode, OriginSnapshot, Store,
};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::json;
use std::{
    path::{Path as FsPath, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::task::spawn_blocking;

#[derive(Clone, Debug)]
pub enum CallerAuthority {
    OwnerToken,
    Device(DeviceAuthorization),
}

#[derive(Clone)]
pub(super) enum AuthorityLease {
    OwnerToken,
    Device {
        auth: DeviceAuthorization,
        stream: Arc<DeviceStream>,
    },
}

impl AuthorityLease {
    pub(super) fn capture(
        hub: &Hub,
        authority: CallerAuthority,
    ) -> Result<Self, DeliveryPushError> {
        if hub.is_closed() {
            return Err(DeliveryPushError::stale(
                "daemon_shutdown",
                "daemon is shutting down",
            ));
        }
        match authority {
            CallerAuthority::OwnerToken => Ok(Self::OwnerToken),
            CallerAuthority::Device(auth) => {
                if !matches!(auth.access, DeviceAccess::Owner | DeviceAccess::LocalCli) {
                    return Err(DeliveryPushError::Forbidden {
                        reason: "forbidden",
                        message: "Owner token required",
                    });
                }
                let stream = hub
                    .store
                    .subscribe_device_stream(auth.clone())
                    .map_err(|_| DeliveryPushError::Internal)?
                    .ok_or(DeliveryPushError::Forbidden {
                        reason: "revoked_authority",
                        message: "caller authority has been revoked or changed",
                    })?;
                Ok(Self::Device {
                    auth,
                    stream: Arc::new(stream),
                })
            }
        }
    }

    pub(super) fn verify(&self, store: &Store) -> Result<(), DeliveryPushError> {
        match self {
            Self::OwnerToken => Ok(()),
            Self::Device { auth, stream } => {
                if !stream.current()
                    || !matches!(auth.access, DeviceAccess::Owner | DeviceAccess::LocalCli)
                {
                    return Err(DeliveryPushError::Forbidden {
                        reason: "revoked_authority",
                        message: "caller authority has been revoked or changed",
                    });
                }
                let active = store
                    .subscribe_device_stream(auth.clone())
                    .map_err(|_| DeliveryPushError::Internal)?;
                if active.is_none() {
                    return Err(DeliveryPushError::Forbidden {
                        reason: "revoked_authority",
                        message: "caller authority has been revoked or changed",
                    });
                }
                Ok(())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryPushStatus {
    Pushed,
    AlreadyPublished,
    Reconciled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryPushPrivacySummary {
    pub status: DeliveryPrivacyStatus,
    pub passed: bool,
    pub scanner_version: String,
    pub finding_count: usize,
    pub finding_rules: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

impl From<&DeliveryPrivacyReport> for DeliveryPushPrivacySummary {
    fn from(report: &DeliveryPrivacyReport) -> Self {
        Self {
            status: report.status,
            passed: report.passed,
            scanner_version: report.scanner_version.clone(),
            finding_count: report.finding_count,
            finding_rules: report.finding_rules.clone(),
            reason: report.reason,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryPushRemoteConfirmation {
    pub repo_slug: String,
    pub candidate_ref: String,
    pub main_sha: String,
    pub candidate_sha: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DeliveryPushResponse {
    pub status: DeliveryPushStatus,
    pub pushed: bool,
    pub push_attempted: bool,
    pub remote_confirmed: bool,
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
    pub privacy: DeliveryPushPrivacySummary,
    pub remote: DeliveryPushRemoteConfirmation,
}

#[derive(Debug)]
pub enum DeliveryPushError {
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
    Privacy {
        code: &'static str,
        reason: &'static str,
        message: &'static str,
        summary: Box<DeliveryPushPrivacySummary>,
    },
    PushFailed {
        status: StatusCode,
        code: &'static str,
        reason: &'static str,
        message: &'static str,
        push_attempted: bool,
        observed_tips: Option<CandidateRemoteTips>,
    },
    Internal,
}

impl DeliveryPushError {
    fn stale(reason: &'static str, message: &'static str) -> Self {
        Self::Stale { reason, message }
    }

    fn from_candidate_push(err: CandidatePushError) -> Self {
        let (status, code, reason) = match err.kind {
            CandidatePushErrorKind::InvalidInput => {
                (StatusCode::BAD_REQUEST, "invalid_request", "invalid_input")
            }
            CandidatePushErrorKind::CredentialUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "credential_unavailable",
                "credential_unavailable",
            ),
            CandidatePushErrorKind::LocalCommitMissing => (
                StatusCode::CONFLICT,
                "local_commit_missing",
                "local_commit_missing",
            ),
            CandidatePushErrorKind::LocalAncestryInvalid => (
                StatusCode::CONFLICT,
                "local_ancestry_invalid",
                "local_ancestry_invalid",
            ),
            CandidatePushErrorKind::BaselineMissing => {
                (StatusCode::CONFLICT, "baseline_missing", "baseline_missing")
            }
            CandidatePushErrorKind::BaselineMismatch => (
                StatusCode::CONFLICT,
                "baseline_mismatch",
                "baseline_mismatch",
            ),
            CandidatePushErrorKind::CandidateConflict => (
                StatusCode::CONFLICT,
                "candidate_conflict",
                "candidate_conflict",
            ),
            CandidatePushErrorKind::PushRejected => {
                (StatusCode::CONFLICT, "push_rejected", "push_rejected")
            }
            CandidatePushErrorKind::PostPushMismatch => (
                StatusCode::CONFLICT,
                "post_push_mismatch",
                "post_push_mismatch",
            ),
            CandidatePushErrorKind::AmbiguousTransport => (
                StatusCode::BAD_GATEWAY,
                "ambiguous_transport",
                "ambiguous_transport",
            ),
            CandidatePushErrorKind::TransportUnavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "transport_unavailable",
                "transport_unavailable",
            ),
            CandidatePushErrorKind::ProtocolError => {
                (StatusCode::BAD_GATEWAY, "protocol_error", "protocol_error")
            }
            CandidatePushErrorKind::TimedOut => {
                (StatusCode::GATEWAY_TIMEOUT, "timed_out", "timed_out")
            }
            CandidatePushErrorKind::OutputLimitExceeded => (
                StatusCode::BAD_GATEWAY,
                "output_limit_exceeded",
                "output_limit_exceeded",
            ),
        };
        Self::PushFailed {
            status,
            code,
            reason,
            message: err.reason,
            push_attempted: err.push_attempted,
            observed_tips: err.observed_tips,
        }
    }

    fn protocol_mismatch(push_attempted: bool) -> Self {
        Self::PushFailed {
            status: StatusCode::BAD_GATEWAY,
            code: "protocol_error",
            reason: "protocol_mismatch",
            message: "transport returned unconfirmed or mismatched remote state",
            push_attempted,
            observed_tips: None,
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
                    "push_attempted": false,
                    "remote_confirmed": false,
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
                    "push_attempted": false,
                    "remote_confirmed": false,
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
                    "push_attempted": false,
                    "remote_confirmed": false,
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
                    "push_attempted": false,
                    "remote_confirmed": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
            Self::Privacy {
                code,
                reason,
                message,
                summary,
            } => (
                StatusCode::CONFLICT,
                Json(json!({
                    "code": code,
                    "reason": reason,
                    "message": message,
                    "push_attempted": false,
                    "remote_confirmed": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                    "privacy": summary,
                })),
            )
                .into_response(),
            Self::PushFailed {
                status,
                code,
                reason,
                message,
                push_attempted,
                observed_tips,
            } => {
                let mut body = json!({
                    "code": code,
                    "reason": reason,
                    "message": message,
                    "push_attempted": push_attempted,
                    "remote_confirmed": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                });
                if let (Some(tips), Some(obj)) = (observed_tips, body.as_object_mut()) {
                    if let Some(main_sha) =
                        tips.main_sha.as_deref().filter(|s| is_strict_lower_sha1(s))
                    {
                        obj.insert("observed_main_sha".to_owned(), json!(main_sha));
                    }
                    if let Some(cand_sha) = tips
                        .candidate_sha
                        .as_deref()
                        .filter(|s| is_strict_lower_sha1(s))
                    {
                        obj.insert("observed_candidate_sha".to_owned(), json!(cand_sha));
                    }
                }
                (status, Json(body)).into_response()
            }
            Self::Internal => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "code": "internal",
                    "reason": "internal",
                    "message": "Host operation failed",
                    "push_attempted": false,
                    "remote_confirmed": false,
                    "publish_authorized": false,
                    "merge_approved": false,
                })),
            )
                .into_response(),
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct TestHooks {
    pub(super) python_program: Option<PathBuf>,
    pub(super) after_scan: Option<Arc<dyn Fn() + Send + Sync>>,
}

struct DeliveryPushLockGuard {
    lifecycle: Arc<Lifecycle>,
    key: String,
    lock: Arc<tokio::sync::Mutex<()>>,
    permit: Option<tokio::sync::OwnedMutexGuard<()>>,
}

impl Drop for DeliveryPushLockGuard {
    fn drop(&mut self) {
        // Release the mutex permit first so strong_count reflects only the map
        // entry and `self.lock`.
        drop(self.permit.take());
        self.lifecycle
            .release_delivery_push_lock(&self.key, &self.lock);
    }
}

#[derive(Clone)]
pub(super) struct PushBinding {
    pub(super) ticket_id: String,
    pub(super) lead_branch: String,
    pub(super) expected_sha: String,
    pub(super) expected_base_sha: String,
    pub(super) expected_epoch: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct VerifiedDestination {
    pub(super) target: PublishTarget,
    pub(super) effective_policy: ScmPolicy,
}

#[derive(Clone)]
pub(super) struct VerifiedPushState {
    pub(super) repo_cwd: PathBuf,
    pub(super) commit_shas: Vec<String>,
    pub(super) destination: VerifiedDestination,
    pub(super) preview: DeliveryPreview,
}

pub(super) const VERIFIED_RUN_SQL_EXPR: &str = "CASE WHEN r.accepted_attempt_id IS NOT NULL
      AND r.status = 'done'
      AND r.result_source = 'agent'
      AND r.detail IS NULL
      AND r.result_sha IS NOT NULL
      AND TRIM(r.result_sha) != ''
      AND EXISTS (
          SELECT 1 FROM attempts a
          JOIN results res ON res.attempt_id = a.id AND res.accepted = 1
          WHERE a.id = r.accepted_attempt_id
            AND json_extract(res.payload_json, '$.sha') = r.result_sha
      )
     THEN 1 ELSE 0 END";

struct RunOriginRow {
    repo_cwd: String,
    verified: bool,
    origin: Option<(String, String)>,
}

struct GateRow {
    repo_slug: String,
    scm_policy: Option<String>,
}

pub(super) fn validate_inputs(binding: &PushBinding) -> Result<(), &'static str> {
    if binding.ticket_id.is_empty() || binding.ticket_id != binding.ticket_id.trim() {
        return Err("ticket_id must be non-empty without surrounding whitespace");
    }
    candidate_push::validate_lead_branch(&binding.lead_branch)?;
    if !is_strict_lower_sha1(&binding.expected_sha) {
        return Err("expected_sha must be a 40-character lowercase hex commit SHA");
    }
    if !is_strict_lower_sha1(&binding.expected_base_sha) {
        return Err("expected_base_sha must be a 40-character lowercase hex commit SHA");
    }
    if binding.expected_epoch <= 0 {
        return Err("expected_epoch must be a positive integer");
    }
    if binding.expected_sha == binding.expected_base_sha {
        return Err("candidate commit matches baseline commit (empty range)");
    }
    Ok(())
}

fn classify_preview_refusal(detail: &str) -> (&'static str, &'static str) {
    if detail.contains("is not active") {
        ("ticket_inactive", "ticket is not active")
    } else if detail.contains("external_hub") {
        (
            "control_mode_changed",
            "delivery push requires external_hub control mode",
        )
    } else if detail.contains("main baseline") {
        ("baseline_not_main", "delivery push requires main baseline")
    } else if detail.contains("does not belong to ticket") {
        (
            "foreign_commit",
            "candidate contains commits not owned by this ticket",
        )
    } else if detail.contains("lead branch ") && detail.contains(" points to ") {
        ("head_sha_mismatch", "candidate head commit does not match")
    } else if detail.contains("no commits ahead") {
        ("empty_range", "candidate range is empty")
    } else if detail.contains("symbolic")
        || detail.contains("symlink")
        || detail.contains("does not exist")
        || detail.contains("commit object")
        || detail.contains("ambiguously")
        || detail.contains("resolved unexpectedly")
        || detail.contains("exact local commit")
    {
        ("invalid_ref", "candidate or baseline ref is invalid")
    } else if detail.contains("repository") {
        ("repo_unavailable", "ticket repository is unavailable")
    } else {
        ("range_unverified", "candidate range could not be verified")
    }
}

fn parse_snake_enum<T: serde::de::DeserializeOwned>(raw: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(raw.to_owned())).ok()
}

fn extract_origin_slug(snapshot: &OriginSnapshot) -> Result<String, (&'static str, &'static str)> {
    match resolve_publish_target(Some(snapshot), "local/repo") {
        Ok(target) => Ok(target.repo_slug().to_owned()),
        Err(OriginRejection::SlugMismatch { origin_slug }) => Ok(origin_slug),
        Err(OriginRejection::NoSnapshot | OriginRejection::Missing) => Err((
            "origin_missing",
            "ticket run has no verified origin snapshot",
        )),
        Err(OriginRejection::SeveralUrls | OriginRejection::SeparatePushUrl) => Err((
            "origin_ambiguous",
            "ticket run origin snapshot is ambiguous",
        )),
        Err(OriginRejection::NotGitHub | OriginRejection::InvalidRepoSlug) => Err((
            "origin_untrusted",
            "ticket run origin is not a trusted GitHub repository",
        )),
    }
}

fn decode_snapshot(
    urls_json: &str,
    push_urls_json: &str,
) -> Result<OriginSnapshot, DeliveryPushError> {
    let urls: Vec<String> = serde_json::from_str(urls_json).map_err(|_| {
        DeliveryPushError::stale("origin_untrusted", "ticket origin snapshot is invalid")
    })?;
    let push_urls: Vec<String> = serde_json::from_str(push_urls_json).map_err(|_| {
        DeliveryPushError::stale("origin_untrusted", "ticket origin snapshot is invalid")
    })?;
    Ok(OriginSnapshot { urls, push_urls })
}

fn repo_cwd_lookup_variants(repo_cwd: &str) -> [String; 3] {
    let trimmed = repo_cwd.trim();
    let raw = trimmed.to_owned();
    let canonical_raw = std::fs::canonicalize(trimmed)
        .ok()
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| raw.clone());
    let canonical_clean = if let Some(unc) = canonical_raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(stripped) = canonical_raw.strip_prefix(r"\\?\") {
        stripped.to_owned()
    } else {
        canonical_raw.clone()
    };
    [canonical_clean, canonical_raw, raw]
}

fn validate_canonical_repo_dir(path: &str) -> Result<PathBuf, DeliveryPushError> {
    if path.trim().is_empty() || !FsPath::new(path).is_absolute() {
        return Err(DeliveryPushError::stale(
            "repo_unavailable",
            "ticket repository is unavailable",
        ));
    }
    let canon = polyclave_os::canonical_real_path(FsPath::new(path)).map_err(|_| {
        DeliveryPushError::stale("repo_unavailable", "ticket repository is unavailable")
    })?;
    if !canon.is_dir() {
        return Err(DeliveryPushError::stale(
            "repo_unavailable",
            "ticket repository is unavailable",
        ));
    }
    Ok(canon)
}

fn verify_policy_and_destination(
    hub: &Hub,
    binding: &PushBinding,
    is_recheck: bool,
) -> Result<(PathBuf, VerifiedDestination), DeliveryPushError> {
    let ticket_id = binding.ticket_id.clone();
    let snapshot = hub
        .store
        .read(move |db| {
            let paused: bool = db
                .query_row(
                    "SELECT paused FROM host_pause_state WHERE singleton = 1",
                    [],
                    |r| r.get::<_, i64>(0).map(|v| v != 0),
                )
                .optional()?
                .unwrap_or(false);

            let ticket_row: Option<(String, String, String)> = db
                .query_row(
                    "SELECT status, repo_cwd, hub_session_id FROM tickets WHERE id = ?1",
                    [&ticket_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((ticket_status, ticket_repo, hub_session_id)) = ticket_row else {
                return Ok(None);
            };

            let hub_repo: Option<String> = db
                .query_row(
                    "SELECT repo_cwd FROM sessions WHERE id = ?1",
                    [&hub_session_id],
                    |r| r.get(0),
                )
                .optional()?;

            let [v1, v2, v3] = repo_cwd_lookup_variants(&ticket_repo);
            let control_row: Option<(String, i64)> = db
                .query_row(
                    "SELECT control_mode, control_epoch
                     FROM project_control_state
                     WHERE repo_cwd=?1 OR repo_cwd=?2 OR repo_cwd=?3
                     ORDER BY CASE
                         WHEN repo_cwd=?1 THEN 0
                         WHEN repo_cwd=?2 THEN 1
                         ELSE 2
                     END
                     LIMIT 1",
                    params![v1, v2, v3],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;

            let review_scm_raw: Option<String> = db
                .query_row(
                    "SELECT scm_policy FROM review_policy WHERE id = 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();

            let run_sql = format!(
                "SELECT r.repo_cwd,
                        {VERIFIED_RUN_SQL_EXPR} AS verified,
                        po.urls_json, po.push_urls_json
                 FROM runs r
                 LEFT JOIN run_publish_origins po ON po.run_id = r.id
                 WHERE r.ticket_id = ?1
                 ORDER BY r.created_at ASC, r.rowid ASC"
            );
            let mut run_stmt = db.prepare(&run_sql)?;
            let runs = run_stmt
                .query_map([&ticket_id], |r| {
                    let urls: Option<String> = r.get(2)?;
                    let push_urls: Option<String> = r.get(3)?;
                    Ok(RunOriginRow {
                        repo_cwd: r.get(0)?,
                        verified: r.get::<_, i64>(1)? != 0,
                        origin: urls.zip(push_urls),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut gate_stmt =
                db.prepare("SELECT repo_slug, scm_policy FROM pr_gates WHERE ticket_id = ?1")?;
            let gates = gate_stmt
                .query_map([&ticket_id], |r| {
                    Ok(GateRow {
                        repo_slug: r.get(0)?,
                        scm_policy: r.get(1)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            // Load repo_scm_settings inside the same read snapshot so slug
            // casing and protection policy cannot skew from ticket origins.
            let mut scm_stmt = db
                .prepare("SELECT repo_slug, protected_mode, merger_login FROM repo_scm_settings")?;
            let scm_rows = scm_stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            Ok(Some((
                paused,
                ticket_status,
                ticket_repo,
                hub_repo,
                control_row,
                review_scm_raw,
                runs,
                gates,
                scm_rows,
            )))
        })
        .map_err(|_| DeliveryPushError::Internal)?;

    let Some((
        paused,
        ticket_status,
        ticket_repo,
        hub_repo,
        control_row,
        review_scm_raw,
        runs,
        gates,
        scm_rows,
    )) = snapshot
    else {
        return if is_recheck {
            Err(DeliveryPushError::stale(
                "ticket_missing",
                "ticket is no longer available",
            ))
        } else {
            Err(DeliveryPushError::NotFound)
        };
    };

    if paused {
        return Err(DeliveryPushError::stale(
            "daemon_paused",
            "daemon is paused",
        ));
    }
    if ticket_status != "active" {
        return Err(DeliveryPushError::stale(
            "ticket_inactive",
            "ticket is not active",
        ));
    }

    let (control_mode, control_epoch) = match control_row {
        Some((mode_raw, epoch)) => {
            let mode = parse_snake_enum::<ControlMode>(&mode_raw).ok_or_else(|| {
                DeliveryPushError::stale("state_unavailable", "project control mode is invalid")
            })?;
            (mode, epoch)
        }
        None => (ControlMode::InternalHub, 1),
    };
    if control_mode != ControlMode::ExternalHub {
        return Err(DeliveryPushError::stale(
            "control_mode_changed",
            "delivery push requires external_hub control mode",
        ));
    }
    if control_epoch != binding.expected_epoch {
        return Err(DeliveryPushError::stale(
            "control_epoch_changed",
            "project control epoch does not match expected_epoch",
        ));
    }

    let ticket_repo_canon = validate_canonical_repo_dir(&ticket_repo)?;
    let Some(hub_repo) = hub_repo else {
        return Err(DeliveryPushError::stale(
            "repo_mismatch",
            "ticket hub session repository is unavailable",
        ));
    };
    let hub_repo_canon = validate_canonical_repo_dir(&hub_repo).map_err(|_| {
        DeliveryPushError::stale(
            "repo_mismatch",
            "ticket hub session repository does not match ticket repository",
        )
    })?;
    if hub_repo_canon != ticket_repo_canon {
        return Err(DeliveryPushError::stale(
            "repo_mismatch",
            "ticket hub session repository does not match ticket repository",
        ));
    }

    let global_policy = match review_scm_raw.as_deref() {
        Some(raw) => parse_snake_enum::<ScmPolicy>(raw).ok_or_else(|| {
            DeliveryPushError::stale("policy_invalid", "review SCM policy is invalid")
        })?,
        None => ScmPolicy::default(),
    };
    if global_policy == ScmPolicy::LocalOnly {
        return Err(DeliveryPushError::stale(
            "local_only_policy",
            "local_only policy does not allow remote candidate pushes",
        ));
    }

    let mut verified_count = 0usize;
    let mut snapshots = Vec::new();
    let mut first_slug: Option<String> = None;
    for row in runs {
        let Some((urls_json, push_urls_json)) = row.origin else {
            if row.verified {
                return Err(DeliveryPushError::stale(
                    "origin_missing",
                    "verified ticket run has no recorded origin snapshot",
                ));
            }
            continue;
        };
        let run_repo_canon = validate_canonical_repo_dir(&row.repo_cwd).map_err(|_| {
            DeliveryPushError::stale(
                "repo_mismatch",
                "ticket run repository does not match ticket repository",
            )
        })?;
        if run_repo_canon != ticket_repo_canon {
            return Err(DeliveryPushError::stale(
                "repo_mismatch",
                "ticket run repository does not match ticket repository",
            ));
        }
        let snap = decode_snapshot(&urls_json, &push_urls_json)?;
        let slug = extract_origin_slug(&snap)
            .map_err(|(reason, msg)| DeliveryPushError::stale(reason, msg))?;
        if let Some(ref existing) = first_slug {
            if !existing.eq_ignore_ascii_case(&slug) {
                return Err(DeliveryPushError::stale(
                    "origin_mismatch",
                    "ticket runs do not share a single verified GitHub origin",
                ));
            }
        } else {
            first_slug = Some(slug);
        }
        if row.verified {
            verified_count += 1;
        }
        snapshots.push(snap);
    }

    if verified_count == 0 {
        return Err(DeliveryPushError::stale(
            "missing_verified_runs",
            "ticket has no R1-verified runs with recorded origin snapshots",
        ));
    }
    let Some(first_slug) = first_slug else {
        return Err(DeliveryPushError::stale(
            "origin_missing",
            "ticket has no verified GitHub origin snapshot",
        ));
    };

    for gate in gates {
        if gate.scm_policy.as_deref() == Some("local_only") {
            return Err(DeliveryPushError::stale(
                "local_only_policy",
                "ticket has a local_only PR gate policy",
            ));
        }
        if !gate.repo_slug.eq_ignore_ascii_case(&first_slug) {
            return Err(DeliveryPushError::stale(
                "destination_mismatch",
                "ticket PR gate destination does not match verified ticket origin",
            ));
        }
    }

    let matched_scm = scm_rows
        .into_iter()
        .find(|(slug, _, _)| slug.eq_ignore_ascii_case(&first_slug));
    let (canonical_slug, effective_policy) = match matched_scm {
        Some((slug, mode_raw, merger_login)) => {
            let protected_mode = match mode_raw.as_deref() {
                Some(raw) => Some(parse_snake_enum::<ProtectedMode>(raw).ok_or_else(|| {
                    DeliveryPushError::stale("policy_invalid", "project SCM policy is invalid")
                })?),
                None => None,
            };
            let policy = match protected_mode {
                Some(ProtectedMode::SecondAccount) => ScmPolicy::Strict,
                Some(ProtectedMode::DesignatedMerger) => {
                    if !merger_login
                        .as_deref()
                        .is_some_and(|l| !l.trim().is_empty())
                    {
                        return Err(DeliveryPushError::stale(
                            "policy_invalid",
                            "designated merger policy is missing merger login",
                        ));
                    }
                    ScmPolicy::DesignatedMerger
                }
                None => global_policy,
            };
            (slug, policy)
        }
        None => (first_slug, global_policy),
    };
    if effective_policy == ScmPolicy::LocalOnly {
        return Err(DeliveryPushError::stale(
            "local_only_policy",
            "project policy does not allow remote candidate pushes",
        ));
    }

    let mut target: Option<PublishTarget> = None;
    for snap in &snapshots {
        let resolved =
            resolve_publish_target(Some(snap), &canonical_slug).map_err(|err| match err {
                OriginRejection::SlugMismatch { .. } => DeliveryPushError::stale(
                    "origin_mismatch",
                    "ticket run origin does not match derived destination",
                ),
                OriginRejection::SeveralUrls | OriginRejection::SeparatePushUrl => {
                    DeliveryPushError::stale(
                        "origin_ambiguous",
                        "ticket run origin snapshot is ambiguous",
                    )
                }
                OriginRejection::NoSnapshot | OriginRejection::Missing => DeliveryPushError::stale(
                    "origin_missing",
                    "ticket run has no verified origin snapshot",
                ),
                OriginRejection::NotGitHub | OriginRejection::InvalidRepoSlug => {
                    DeliveryPushError::stale(
                        "origin_untrusted",
                        "ticket run origin is not a trusted GitHub repository",
                    )
                }
            })?;
        candidate_push::validate_publish_target(&resolved).map_err(|_| {
            DeliveryPushError::stale(
                "destination_mismatch",
                "derived GitHub destination failed validation",
            )
        })?;
        target = Some(resolved);
    }
    let Some(target) = target else {
        return Err(DeliveryPushError::stale(
            "origin_missing",
            "ticket has no verified GitHub origin snapshot",
        ));
    };

    Ok((
        ticket_repo_canon,
        VerifiedDestination {
            target,
            effective_policy,
        },
    ))
}

pub(super) fn verify_delivery_push_binding(
    hub: &Hub,
    binding: &PushBinding,
    auth: &AuthorityLease,
    expected: Option<&VerifiedPushState>,
    expected_dest_key: Option<&str>,
) -> Result<VerifiedPushState, DeliveryPushError> {
    let is_recheck = expected.is_some() || expected_dest_key.is_some();
    if hub.is_closed() {
        return Err(DeliveryPushError::stale(
            "daemon_shutdown",
            "daemon is shutting down",
        ));
    }
    auth.verify(&hub.store)?;

    let preview = match hub.preview_delivery(
        &binding.ticket_id,
        &binding.lead_branch,
        &binding.expected_sha,
    ) {
        Ok(preview) => preview,
        Err(polyclave_store::Error::NotFound) if !is_recheck => {
            return Err(DeliveryPushError::NotFound);
        }
        Err(polyclave_store::Error::NotFound) => {
            return Err(DeliveryPushError::stale(
                "ticket_missing",
                "ticket is no longer available",
            ));
        }
        Err(polyclave_store::Error::Invalid(msg)) => {
            return Err(DeliveryPushError::Invalid(msg));
        }
        Err(polyclave_store::Error::Refused(detail)) => {
            let (reason, message) = classify_preview_refusal(&detail);
            return Err(DeliveryPushError::stale(reason, message));
        }
        Err(_) => {
            return Err(DeliveryPushError::stale(
                "state_unavailable",
                "delivery binding state could not be verified",
            ));
        }
    };

    if preview.missing_gates.iter().any(|g| g == "daemon_paused") {
        return Err(DeliveryPushError::stale(
            "daemon_paused",
            "daemon is paused",
        ));
    }
    if preview.ticket_id != binding.ticket_id || preview.ticket_status != "active" {
        return Err(DeliveryPushError::stale(
            "ticket_inactive",
            "ticket is not active",
        ));
    }
    if preview.control_mode != ControlMode::ExternalHub {
        return Err(DeliveryPushError::stale(
            "control_mode_changed",
            "delivery push requires external_hub control mode",
        ));
    }
    if preview.control_epoch != binding.expected_epoch {
        return Err(DeliveryPushError::stale(
            "control_epoch_changed",
            "project control epoch does not match expected_epoch",
        ));
    }
    if preview.target_branch != "main"
        || preview.target_ref != "refs/heads/main"
        || preview.target_sha != binding.expected_base_sha
    {
        return Err(DeliveryPushError::stale(
            "base_sha_mismatch",
            "baseline main commit does not match expected_base_sha",
        ));
    }
    if preview.source_branch != binding.lead_branch
        || preview.source_ref != format!("refs/heads/{}", binding.lead_branch)
        || preview.source_sha != binding.expected_sha
    {
        return Err(DeliveryPushError::stale(
            "head_sha_mismatch",
            "candidate head commit does not match expected_sha",
        ));
    }
    if preview.range != format!("{}..{}", binding.expected_base_sha, binding.expected_sha) {
        return Err(DeliveryPushError::stale(
            "preview_changed",
            "candidate range does not match expected commits",
        ));
    }

    // Re-check shutdown, caller authority, pause, ticket/epoch, policy and
    // origins from a single consistent SQLite snapshot after local Git reads.
    if hub.is_closed() {
        return Err(DeliveryPushError::stale(
            "daemon_shutdown",
            "daemon is shutting down",
        ));
    }
    auth.verify(&hub.store)?;
    let (repo_cwd, destination) = verify_policy_and_destination(hub, binding, is_recheck)?;

    if let Some(dest_key) = expected_dest_key {
        if destination.target.repo_slug().to_ascii_lowercase() != dest_key {
            return Err(DeliveryPushError::stale(
                "destination_changed",
                "derived push destination changed while waiting for lock",
            ));
        }
    }
    if let Some(prev) = expected {
        if repo_cwd != prev.repo_cwd
            || preview.commit_shas != prev.commit_shas
            || preview.range != prev.preview.range
            || preview.source_sha != prev.preview.source_sha
            || preview.target_sha != prev.preview.target_sha
            || preview.control_mode != prev.preview.control_mode
            || preview.control_epoch != prev.preview.control_epoch
            || preview.ticket_status != prev.preview.ticket_status
        {
            return Err(DeliveryPushError::stale(
                "preview_changed",
                "candidate state changed before push",
            ));
        }
        if destination.target != prev.destination.target {
            return Err(DeliveryPushError::stale(
                "destination_changed",
                "derived push destination changed before push",
            ));
        }
        if destination.effective_policy != prev.destination.effective_policy {
            return Err(DeliveryPushError::stale(
                "policy_changed",
                "project SCM policy changed before push",
            ));
        }
    }

    Ok(VerifiedPushState {
        commit_shas: preview.commit_shas.clone(),
        repo_cwd,
        destination,
        preview,
    })
}

fn verify_privacy_clean(
    report: &DeliveryPrivacyReport,
    binding: &PushBinding,
) -> Result<(), DeliveryPushError> {
    let summary = DeliveryPushPrivacySummary::from(report);
    match report.status {
        DeliveryPrivacyStatus::Clean
            if report.passed
                && report.finding_count == 0
                && report.ticket_id == binding.ticket_id
                && report.source_branch == binding.lead_branch
                && report.source_ref == format!("refs/heads/{}", binding.lead_branch)
                && report.source_sha == binding.expected_sha
                && report.target_branch == "main"
                && report.target_ref == "refs/heads/main"
                && report.target_sha == binding.expected_base_sha
                && report.control_epoch == binding.expected_epoch
                && report.control_mode == Some(ControlMode::ExternalHub) =>
        {
            Ok(())
        }
        DeliveryPrivacyStatus::Findings => Err(DeliveryPushError::Privacy {
            code: "privacy_findings",
            reason: report.reason.unwrap_or("privacy_findings"),
            message: "trusted privacy scan reported findings; push refused",
            summary: Box::new(summary),
        }),
        DeliveryPrivacyStatus::Incomplete => Err(DeliveryPushError::Privacy {
            code: "privacy_incomplete",
            reason: report.reason.unwrap_or("incomplete_scan"),
            message: "trusted privacy scan did not complete cleanly; push refused",
            summary: Box::new(summary),
        }),
        _ => Err(DeliveryPushError::Privacy {
            code: "stale",
            reason: report.reason.unwrap_or("preview_changed"),
            message: "trusted privacy scan evidence did not match current candidate",
            summary: Box::new(summary),
        }),
    }
}

fn map_privacy_error(err: DeliveryPrivacyError) -> DeliveryPushError {
    match err {
        DeliveryPrivacyError::Invalid(msg) => DeliveryPushError::Invalid(msg),
        DeliveryPrivacyError::NotFound => {
            DeliveryPushError::stale("ticket_missing", "ticket is no longer available")
        }
        DeliveryPrivacyError::Stale { report, message } => DeliveryPushError::Privacy {
            code: "stale",
            reason: report.reason.unwrap_or("preview_changed"),
            message,
            summary: Box::new(DeliveryPushPrivacySummary::from(report.as_ref())),
        },
        DeliveryPrivacyError::Internal => DeliveryPushError::Internal,
    }
}

fn run_trusted_privacy_scan(
    hub: &Hub,
    binding: &PushBinding,
) -> Result<DeliveryPrivacyReport, DeliveryPushError> {
    #[cfg(test)]
    {
        let (python_override, after_scan) = {
            let guard = hub
                .stage2
                .delivery_push_test_hooks
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            (
                guard.as_ref().and_then(|h| h.python_program.clone()),
                guard.as_ref().and_then(|h| h.after_scan.clone()),
            )
        };
        let mut runtime = ScanRuntime::default();
        if let Some(ref py) = python_override {
            runtime.python_program = Some(py.as_path());
        }
        let report = hub
            .check_delivery_privacy_with_runtime(
                &binding.ticket_id,
                &binding.lead_branch,
                &binding.expected_sha,
                &binding.expected_base_sha,
                binding.expected_epoch,
                runtime,
                move || {
                    if let Some(cb) = after_scan {
                        cb();
                    }
                },
            )
            .map_err(map_privacy_error)?;
        verify_privacy_clean(&report, binding)?;
        Ok(report)
    }

    #[cfg(not(test))]
    {
        let report = hub
            .check_delivery_privacy(
                &binding.ticket_id,
                &binding.lead_branch,
                &binding.expected_sha,
                &binding.expected_base_sha,
                binding.expected_epoch,
            )
            .map_err(map_privacy_error)?;
        verify_privacy_clean(&report, binding)?;
        Ok(report)
    }
}

fn build_verified_response(
    binding: &PushBinding,
    state: &VerifiedPushState,
    privacy: &DeliveryPrivacyReport,
    outcome: CandidatePushOutcome,
) -> Result<DeliveryPushResponse, DeliveryPushError> {
    let expected_slug = state.destination.target.repo_slug();
    let expected_ref = format!("refs/heads/{}", binding.lead_branch);
    let consistent_attempt = match outcome.status {
        CandidatePushStatus::AlreadyPublished => !outcome.push_attempted,
        CandidatePushStatus::Pushed | CandidatePushStatus::Reconciled => outcome.push_attempted,
    };
    if outcome.repo_slug != expected_slug
        || outcome.lead_branch != binding.lead_branch
        || outcome.candidate_ref != expected_ref
        || outcome.remote_main_sha != binding.expected_base_sha
        || outcome.remote_candidate_sha != binding.expected_sha
        || !consistent_attempt
    {
        return Err(DeliveryPushError::protocol_mismatch(outcome.push_attempted));
    }
    let (status, pushed) = match outcome.status {
        CandidatePushStatus::Pushed => (DeliveryPushStatus::Pushed, true),
        CandidatePushStatus::AlreadyPublished => (DeliveryPushStatus::AlreadyPublished, false),
        CandidatePushStatus::Reconciled => (DeliveryPushStatus::Reconciled, false),
    };
    Ok(DeliveryPushResponse {
        status,
        pushed,
        push_attempted: outcome.push_attempted,
        remote_confirmed: true,
        publish_authorized: false,
        merge_approved: false,
        ticket_id: binding.ticket_id.clone(),
        repo_slug: expected_slug.to_owned(),
        source_branch: binding.lead_branch.clone(),
        source_ref: expected_ref.clone(),
        source_sha: binding.expected_sha.clone(),
        target_branch: "main".to_owned(),
        target_ref: "refs/heads/main".to_owned(),
        target_sha: binding.expected_base_sha.clone(),
        range: format!("{}..{}", binding.expected_base_sha, binding.expected_sha),
        commit_count: state.preview.commit_count,
        control_mode: state.preview.control_mode,
        control_epoch: state.preview.control_epoch,
        privacy: DeliveryPushPrivacySummary::from(privacy),
        remote: DeliveryPushRemoteConfirmation {
            repo_slug: outcome.repo_slug,
            candidate_ref: outcome.candidate_ref,
            main_sha: outcome.remote_main_sha,
            candidate_sha: outcome.remote_candidate_sha,
        },
    })
}

impl Hub {
    pub async fn push_delivery_candidate(
        &self,
        authority: CallerAuthority,
        ticket_id: String,
        lead_branch: String,
        expected_sha: String,
        expected_base_sha: String,
        expected_epoch: i64,
    ) -> Result<DeliveryPushResponse, DeliveryPushError> {
        let binding = PushBinding {
            ticket_id,
            lead_branch,
            expected_sha,
            expected_base_sha,
            expected_epoch,
        };
        validate_inputs(&binding).map_err(DeliveryPushError::Invalid)?;

        // Phase 1 (off executor): verify caller authority, ticket/epoch/pause/refs/ownership,
        // and derive destination from verified ticket origins and project policy.
        let hub_pre = self.clone();
        let binding_pre = binding.clone();
        let (auth_lease, dest_key) = spawn_blocking(move || {
            let auth_lease = AuthorityLease::capture(&hub_pre, authority)?;
            let pre_state =
                verify_delivery_push_binding(&hub_pre, &binding_pre, &auth_lease, None, None)?;
            let dest_key = pre_state
                .destination
                .target
                .repo_slug()
                .to_ascii_lowercase();
            Ok::<_, DeliveryPushError>((auth_lease, dest_key))
        })
        .await
        .map_err(|_| DeliveryPushError::Internal)??;

        // Serialize competing requests targeting the same GitHub destination.
        let dest_lock = self.lifecycle.delivery_push_lock(&dest_key);
        let permit = dest_lock.clone().lock_owned().await;
        let guard = DeliveryPushLockGuard {
            lifecycle: self.lifecycle.clone(),
            key: dest_key.clone(),
            lock: dest_lock,
            permit: Some(permit),
        };

        let pusher = self
            .stage2
            .candidate_pusher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let hub = self.clone();

        // Keep the destination lock held until scan, revalidation, and transport
        // finish even if the HTTP caller disconnects mid-request.
        tokio::spawn(async move {
            let _guard = guard;

            let hub_scan = hub.clone();
            let binding_scan = binding.clone();
            let auth_scan = auth_lease.clone();
            let dest_key_scan = dest_key.clone();
            let (verified_state, privacy_report) = spawn_blocking(move || {
                let before = verify_delivery_push_binding(
                    &hub_scan,
                    &binding_scan,
                    &auth_scan,
                    None,
                    Some(&dest_key_scan),
                )?;
                let report = run_trusted_privacy_scan(&hub_scan, &binding_scan)?;
                let after = verify_delivery_push_binding(
                    &hub_scan,
                    &binding_scan,
                    &auth_scan,
                    Some(&before),
                    Some(&dest_key_scan),
                )?;
                Ok::<_, DeliveryPushError>((after, report))
            })
            .await
            .map_err(|_| DeliveryPushError::Internal)??;

            let push_req = CandidatePushRequest {
                target: verified_state.destination.target.clone(),
                repo_path: verified_state.repo_cwd.clone(),
                lead_branch: binding.lead_branch.clone(),
                expected_sha: binding.expected_sha.clone(),
                expected_base_sha: binding.expected_base_sha.clone(),
            };
            let before_send_err: Arc<Mutex<Option<DeliveryPushError>>> = Arc::new(Mutex::new(None));
            let err_slot = before_send_err.clone();
            let hub_send = hub.clone();
            let binding_send = binding.clone();
            let auth_send = auth_lease.clone();
            let expected_send = verified_state.clone();
            let dest_key_send = dest_key.clone();
            let before_send: BeforeSendCheck = Arc::new(move || {
                if let Err(err) = verify_delivery_push_binding(
                    &hub_send,
                    &binding_send,
                    &auth_send,
                    Some(&expected_send),
                    Some(&dest_key_send),
                ) {
                    let mut slot = err_slot.lock().unwrap_or_else(|e| e.into_inner());
                    if slot.is_none() {
                        *slot = Some(err);
                    }
                    return Err(CandidatePushError {
                        kind: CandidatePushErrorKind::InvalidInput,
                        reason: "pre-send revalidation refused",
                        push_attempted: false,
                        observed_tips: None,
                    });
                }
                Ok(())
            });

            match pusher.push_candidate_guarded(push_req, before_send).await {
                Ok(outcome) => {
                    build_verified_response(&binding, &verified_state, &privacy_report, outcome)
                }
                Err(push_err) => {
                    if !push_err.push_attempted {
                        if let Some(exact) = before_send_err
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .take()
                        {
                            return Err(exact);
                        }
                    }
                    Err(DeliveryPushError::from_candidate_push(push_err))
                }
            }
        })
        .await
        .map_err(|_| DeliveryPushError::Internal)?
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::super::{run_clean_git, run_read_only_git};
    use polyclave_hub::{
        pr_gate::candidate_push::{
            BeforeSendCheck, CandidatePushError, CandidatePushErrorKind, CandidatePushOutcome,
            CandidatePushRequest, CandidatePushStatus, CandidatePusher, CandidateRemoteTips,
        },
        publish_origin::PublishTarget,
        scm::BoxFuture,
    };
    use std::{
        collections::HashMap,
        path::{Path as FsPath, PathBuf},
        sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering},
            Arc, Mutex,
        },
    };
    use tokio::sync::Notify;

    pub(crate) struct PreflightBarrier {
        pub(crate) entered: Arc<Notify>,
        pub(crate) release: Arc<Notify>,
        armed: AtomicBool,
    }

    impl PreflightBarrier {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(Self {
                entered: Arc::new(Notify::new()),
                release: Arc::new(Notify::new()),
                armed: AtomicBool::new(true),
            })
        }
    }

    #[derive(Default)]
    pub(crate) struct IsolatedBareRemotePusher {
        remotes: Mutex<HashMap<String, PathBuf>>,
        barriers: Mutex<HashMap<String, Arc<PreflightBarrier>>>,
        pub(crate) ls_remote_calls: AtomicUsize,
        pub(crate) push_calls: AtomicUsize,
        pub(crate) before_send_calls: AtomicUsize,
        pub(crate) active_calls: AtomicUsize,
        pub(crate) max_active_calls: AtomicUsize,
        pub(crate) lost_ack: AtomicBool,
        pub(crate) forced_error: Mutex<Option<CandidatePushError>>,
        pub(crate) forced_outcome: Mutex<Option<CandidatePushOutcome>>,
    }

    impl IsolatedBareRemotePusher {
        pub(crate) fn register_remote(&self, slug: &str, bare_path: PathBuf) {
            self.remotes
                .lock()
                .unwrap()
                .insert(slug.to_ascii_lowercase(), bare_path);
        }

        pub(crate) fn set_barrier(&self, slug: &str, barrier: Arc<PreflightBarrier>) {
            self.barriers
                .lock()
                .unwrap()
                .insert(slug.to_ascii_lowercase(), barrier);
        }

        fn remote_path(&self, target: &PublishTarget) -> PathBuf {
            self.remotes
                .lock()
                .unwrap()
                .get(&target.repo_slug().to_ascii_lowercase())
                .cloned()
                .expect("test bare remote registered")
        }

        fn bump_active(&self) -> ActiveCallGuard<'_> {
            let cur = self.active_calls.fetch_add(1, Ordering::SeqCst) + 1;
            let mut max = self.max_active_calls.load(Ordering::SeqCst);
            while cur > max {
                match self.max_active_calls.compare_exchange_weak(
                    max,
                    cur,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break,
                    Err(seen) => max = seen,
                }
            }
            ActiveCallGuard(&self.active_calls)
        }

        fn read_tips_sync(
            &self,
            remote: &FsPath,
            dest_ref: &str,
        ) -> Result<CandidateRemoteTips, CandidatePushError> {
            self.ls_remote_calls.fetch_add(1, Ordering::SeqCst);
            let out = run_read_only_git(
                remote,
                &[
                    "ls-remote",
                    "--refs",
                    "--",
                    remote.to_str().unwrap(),
                    "refs/heads/main",
                    dest_ref,
                ],
            )
            .map_err(|_| CandidatePushError {
                kind: CandidatePushErrorKind::TransportUnavailable,
                reason: "could not read remote refs",
                push_attempted: false,
                observed_tips: None,
            })?;
            if !out.status.success() {
                return Err(CandidatePushError {
                    kind: CandidatePushErrorKind::TransportUnavailable,
                    reason: "could not read remote refs",
                    push_attempted: false,
                    observed_tips: None,
                });
            }
            let text = String::from_utf8_lossy(&out.stdout);
            let mut main_sha = None;
            let mut candidate_sha = None;
            for line in text.lines() {
                if let Some((oid, name)) = line.split_once('\t') {
                    if name == "refs/heads/main" {
                        main_sha = Some(oid.to_owned());
                    } else if name == dest_ref {
                        candidate_sha = Some(oid.to_owned());
                    }
                }
            }
            Ok(CandidateRemoteTips {
                main_sha,
                candidate_sha,
            })
        }
    }

    struct ActiveCallGuard<'a>(&'a AtomicUsize);
    impl Drop for ActiveCallGuard<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl CandidatePusher for IsolatedBareRemotePusher {
        fn read_remote_tips<'a>(
            &'a self,
            target: &'a PublishTarget,
            _repo_path: &'a FsPath,
            lead_branch: &'a str,
        ) -> BoxFuture<'a, Result<CandidateRemoteTips, CandidatePushError>> {
            let remote = self.remote_path(target);
            let dest_ref = format!("refs/heads/{lead_branch}");
            Box::pin(async move { self.read_tips_sync(&remote, &dest_ref) })
        }

        fn push_candidate<'a>(
            &'a self,
            req: CandidatePushRequest,
        ) -> BoxFuture<'a, Result<CandidatePushOutcome, CandidatePushError>> {
            self.push_candidate_guarded(req, Arc::new(|| Ok(())))
        }

        fn push_candidate_guarded<'a>(
            &'a self,
            req: CandidatePushRequest,
            before_send: BeforeSendCheck,
        ) -> BoxFuture<'a, Result<CandidatePushOutcome, CandidatePushError>> {
            Box::pin(async move {
                let _active = self.bump_active();
                if let Some(err) = self.forced_error.lock().unwrap().take() {
                    return Err(err);
                }
                if let Some(outcome) = self.forced_outcome.lock().unwrap().take() {
                    return Ok(outcome);
                }

                let remote = self.remote_path(&req.target);
                let dest_ref = format!("refs/heads/{}", req.lead_branch);
                let preflight = self.read_tips_sync(&remote, &dest_ref)?;
                match preflight.main_sha.as_deref() {
                    None => {
                        return Err(CandidatePushError {
                            kind: CandidatePushErrorKind::BaselineMissing,
                            reason: "remote main branch does not exist",
                            push_attempted: false,
                            observed_tips: Some(preflight),
                        });
                    }
                    Some(m) if m != req.expected_base_sha => {
                        return Err(CandidatePushError {
                            kind: CandidatePushErrorKind::BaselineMismatch,
                            reason: "remote main branch does not match expected baseline",
                            push_attempted: false,
                            observed_tips: Some(preflight),
                        });
                    }
                    Some(_) => {}
                }
                if let Some(existing) = preflight.candidate_sha.as_deref() {
                    if existing != req.expected_sha {
                        return Err(CandidatePushError {
                            kind: CandidatePushErrorKind::CandidateConflict,
                            reason: "remote candidate branch already exists at a different commit",
                            push_attempted: false,
                            observed_tips: Some(preflight),
                        });
                    }
                }

                // Deterministic slow-preflight pause point (after ls-remote, before
                // AlreadyPublished return or git push).
                let barrier = self
                    .barriers
                    .lock()
                    .unwrap()
                    .get(&req.target.repo_slug().to_ascii_lowercase())
                    .cloned();
                if let Some(barrier) = barrier {
                    if barrier.armed.swap(false, Ordering::SeqCst) {
                        let wait_release = barrier.release.notified();
                        barrier.entered.notify_waiters();
                        wait_release.await;
                    }
                }

                self.before_send_calls.fetch_add(1, Ordering::SeqCst);
                before_send().map_err(|mut err| {
                    err.push_attempted = false;
                    err
                })?;

                if preflight.candidate_sha.as_deref() == Some(req.expected_sha.as_str()) {
                    return Ok(CandidatePushOutcome {
                        status: CandidatePushStatus::AlreadyPublished,
                        repo_slug: req.target.repo_slug().to_owned(),
                        lead_branch: req.lead_branch,
                        candidate_ref: dest_ref,
                        remote_main_sha: req.expected_base_sha,
                        remote_candidate_sha: req.expected_sha,
                        push_attempted: false,
                    });
                }

                self.push_calls.fetch_add(1, Ordering::SeqCst);
                let refspec = format!("{}:{dest_ref}", req.expected_sha);
                let out = run_clean_git(
                    &req.repo_path,
                    &[
                        "push",
                        "--porcelain",
                        "--no-follow-tags",
                        "--recurse-submodules=no",
                        "--",
                        remote.to_str().unwrap(),
                        &refspec,
                    ],
                )
                .map_err(|_| CandidatePushError {
                    kind: CandidatePushErrorKind::AmbiguousTransport,
                    reason: "push command failed",
                    push_attempted: true,
                    observed_tips: None,
                })?;
                let lost_ack = self.lost_ack.swap(false, Ordering::SeqCst);
                let observed = self.read_tips_sync(&remote, &dest_ref)?;
                if observed.main_sha.as_deref() == Some(req.expected_base_sha.as_str())
                    && observed.candidate_sha.as_deref() == Some(req.expected_sha.as_str())
                {
                    let status = if out.status.success() && !lost_ack {
                        CandidatePushStatus::Pushed
                    } else {
                        CandidatePushStatus::Reconciled
                    };
                    return Ok(CandidatePushOutcome {
                        status,
                        repo_slug: req.target.repo_slug().to_owned(),
                        lead_branch: req.lead_branch,
                        candidate_ref: dest_ref,
                        remote_main_sha: req.expected_base_sha,
                        remote_candidate_sha: req.expected_sha,
                        push_attempted: true,
                    });
                }
                Err(CandidatePushError {
                    kind: CandidatePushErrorKind::PostPushMismatch,
                    reason: "remote read-back did not confirm pushed candidate",
                    push_attempted: true,
                    observed_tips: Some(observed),
                })
            })
        }
    }

    pub(crate) fn init_bare_remote(
        base_dir: &FsPath,
        name: &str,
        repo: &FsPath,
        base_sha: &str,
    ) -> PathBuf {
        let bare = base_dir.join(name);
        std::fs::create_dir_all(&bare).unwrap();
        let init = run_clean_git(&bare, &["init", "--bare", "--initial-branch=main"]).unwrap();
        assert!(
            init.status.success(),
            "git init --bare failed in {}: {}",
            bare.display(),
            String::from_utf8_lossy(&init.stderr)
        );
        let push = run_clean_git(
            repo,
            &[
                "push",
                bare.to_str().unwrap(),
                &format!("{base_sha}:refs/heads/main"),
            ],
        )
        .unwrap();
        assert!(
            push.status.success(),
            "git push main to bare remote failed: {}",
            String::from_utf8_lossy(&push.stderr)
        );
        bare
    }

    pub(crate) fn remote_tip(bare: &FsPath, full_ref: &str) -> Option<String> {
        let out = run_read_only_git(bare, &["show-ref", "--verify", full_ref]).unwrap();
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .map(str::to_owned)
    }
}
