//! Shared floor for a new hosted merge/arm and for recovery. A failed
//! evidence read is not permission to continue, even after a human click.
use super::*;
use crate::scm::{CandidateCi, CheckRunInfo, CheckSource, RequiredCheck};
use crate::scm_observer::check_status;
use polyclave_proto::{TestResultSource, TestStatus};
use polyclave_store::{CiMode, RepoCiPolicy};
use std::collections::HashMap;

pub(crate) enum CiCheckOutcome {
    Ready(RepoCiPolicy, Vec<String>),
    NotReady,
    ReadFailed,
}

#[derive(Hash, Eq, PartialEq)]
enum CheckKey {
    Run { app_id: Option<u64>, name: String },
    Status(String),
}

pub(super) fn latest_checks_per_name(checks: &[CheckRunInfo]) -> Vec<&CheckRunInfo> {
    let mut out: Vec<&CheckRunInfo> = Vec::with_capacity(checks.len());
    let mut index: HashMap<CheckKey, usize> = HashMap::with_capacity(checks.len());
    for check in checks {
        let name = check.name.to_ascii_lowercase();
        let key = match check.source {
            CheckSource::Run { app_id } => CheckKey::Run { app_id, name },
            CheckSource::CommitStatus => CheckKey::Status(name),
        };
        if let Some(&slot) = index.get(&key) {
            if check.id >= out[slot].id {
                out[slot] = check;
            }
        } else {
            index.insert(key, out.len());
            out.push(check);
        }
    }
    out
}

pub(super) fn optional(policy: &RepoCiPolicy, name: &str) -> bool {
    policy.mode == CiMode::Required && policy.optional.iter().any(|n| n.eq_ignore_ascii_case(name))
}

pub(super) fn is_remote_required(required: &[RequiredCheck], name: &str) -> bool {
    required
        .iter()
        .any(|r| r.context.eq_ignore_ascii_case(name))
}

pub(super) fn may_warn(policy: &RepoCiPolicy, required: &[RequiredCheck], name: &str) -> bool {
    optional(policy, name) && !is_remote_required(required, name)
}

pub(super) fn required_check_matches(req: &RequiredCheck, check: &CheckRunInfo) -> bool {
    let matches_source = match req.app_id {
        None | Some(-1) => true,
        Some(id) => matches!(
            check.source,
            CheckSource::Run { app_id: Some(app) } if id > 0 && app == id as u64
        ),
    };
    matches_source && check.name.eq_ignore_ascii_case(&req.context)
}

pub(super) fn is_waiting_pending(status: &str, conclusion: Option<&str>) -> bool {
    matches!(
        status,
        "queued" | "pending" | "requested" | "waiting" | "in_progress"
    ) && conclusion.is_none()
}

pub(super) fn check_fields_status(status: &str, conclusion: Option<&str>) -> TestStatus {
    check_status(&CheckRunInfo {
        source: CheckSource::CommitStatus,
        id: 0,
        name: String::new(),
        status: status.to_owned(),
        conclusion: conclusion.map(str::to_owned),
        html_url: None,
    })
}

pub(super) fn recorded_row_blocks(
    row: &polyclave_proto::TestResultDto,
    checks: &[&CheckRunInfo],
) -> bool {
    row.status != TestStatus::Passed
        && match row.source {
            TestResultSource::WorkerClaim => false,
            TestResultSource::HostRun => true,
            TestResultSource::Ci => {
                row.name == crate::scm_observer::INCOMPLETE_CHECKS_NAME
                    || !checks
                        .iter()
                        .any(|c| c.name.eq_ignore_ascii_case(&row.name))
            }
        }
}

pub(super) fn has_passed_host_run(rows: &[polyclave_proto::TestResultDto]) -> bool {
    rows.iter()
        .any(|row| row.source == TestResultSource::HostRun && row.status == TestStatus::Passed)
}

pub(super) fn ready(
    policy: &RepoCiPolicy,
    snapshot: &CandidateCi,
    rows: &[polyclave_proto::TestResultDto],
) -> Option<Vec<String>> {
    let checks = latest_checks_per_name(&snapshot.checks);
    for req in &snapshot.required {
        if !checks
            .iter()
            .any(|check| required_check_matches(req, check))
        {
            return None;
        }
    }
    for req in &policy.required {
        if !checks.iter().any(|c| c.name.eq_ignore_ascii_case(req)) {
            return None;
        }
    }
    // The latest poll must not upgrade a partial/failing recorded result
    // to success by omitting the corresponding row.
    if rows.iter().any(|row| recorded_row_blocks(row, &checks)) {
        return None;
    }
    if checks.is_empty() && !policy.no_remote_ci {
        return None;
    }
    if policy.no_remote_ci && !has_passed_host_run(rows) {
        return None;
    }
    let mut warnings = Vec::new();
    for check in checks {
        match check_status(check) {
            TestStatus::Passed => continue,
            TestStatus::Pending
                if !is_waiting_pending(&check.status, check.conclusion.as_deref()) =>
            {
                return None
            }
            _ if !may_warn(policy, &snapshot.required, &check.name) => return None,
            _ => warnings.push(format!(
                "{}: {}",
                check.name,
                check.conclusion.as_deref().unwrap_or(&check.status)
            )),
        }
    }
    Some(warnings)
}

pub(crate) async fn check(
    store: &Store,
    scm: &dyn ScmClient,
    gate: &PrGateDto,
) -> Result<CiCheckOutcome> {
    let Some(run) = store
        .run_cleanup_info(&gate.run_id)
        .map_err(map_store_err)?
    else {
        return Ok(CiCheckOutcome::ReadFailed);
    };
    // The PR's target decides what is required. A Run of a job may itself be
    // based on the job branch, which has no protection rules.
    let base = gate.base_branch.as_deref().unwrap_or(&run.base_branch);
    let Ok(snapshot) = scm
        .candidate_ci(&gate.repo_slug, base, &gate.head_sha)
        .await
    else {
        return Ok(CiCheckOutcome::ReadFailed);
    };
    let policy = store
        .repo_ci_policy(&gate.repo_slug)
        .map_err(map_store_err)?;
    let rows = store
        .test_results_for_sha(&gate.run_id, &gate.head_sha)
        .map_err(map_store_err)?;
    Ok(match ready(&policy, &snapshot, &rows) {
        Some(warnings) => CiCheckOutcome::Ready(policy, warnings),
        None => CiCheckOutcome::NotReady,
    })
}

pub(super) fn record_warnings(store: &Store, gate: &PrGateDto, warnings: &[String]) -> Result<()> {
    if warnings.is_empty() {
        return Ok(());
    }
    let id = gate.id.clone();
    let event = serde_json::json!({"kind":"ci_warning","head_sha":gate.head_sha,"checks":warnings,"reason":"explicit optional checks do not block required-only CI"});
    store
        .write(move |db| {
            Store::append_change(db, polyclave_proto::ChangeTopic::PrGate, &id, &event)?;
            Ok(())
        })
        .map_err(map_store_err)
}
