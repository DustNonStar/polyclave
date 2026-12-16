//! Shared floor for a new hosted merge/arm and for recovery. A failed
//! evidence read is not permission to continue, even after a human click.
use super::*;
use crate::scm::{CandidateCi, CheckSource};
use crate::scm_observer::check_status;
use polyclave_proto::{TestResultSource, TestStatus};
use polyclave_store::{CiMode, RepoCiPolicy};

pub(super) fn optional(policy: &RepoCiPolicy, name: &str) -> bool {
    policy.mode == CiMode::Required && policy.optional.iter().any(|n| n.eq_ignore_ascii_case(name))
}

fn ready(
    policy: &RepoCiPolicy,
    snapshot: &CandidateCi,
    rows: &[polyclave_proto::TestResultDto],
) -> Option<Vec<String>> {
    let remote_required = |name: &str| {
        snapshot
            .required
            .iter()
            .any(|r| r.context.eq_ignore_ascii_case(name))
    };
    let may_warn = |name: &str| optional(policy, name) && !remote_required(name);
    for req in &snapshot.required {
        if !snapshot.checks.iter().any(|check| {
            let matches_source = match req.app_id {
                None | Some(-1) => true,
                Some(id) => matches!(check.source, CheckSource::Run { app_id: Some(app) } if id > 0 && app == id as u64),
            };
            matches_source && check.name.eq_ignore_ascii_case(&req.context)
        }) {
            return None;
        }
    }
    for req in &policy.required {
        if !snapshot
            .checks
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(req))
        {
            return None;
        }
    }
    // The latest poll must not upgrade a partial/failing recorded result
    // to success by omitting the corresponding row.
    if rows.iter().any(|row| {
        row.status != TestStatus::Passed
            && match row.source {
                TestResultSource::WorkerClaim => false,
                TestResultSource::HostRun => true,
                TestResultSource::Ci => {
                    row.name == crate::scm_observer::INCOMPLETE_CHECKS_NAME
                        || !may_warn(&row.name)
                        || !snapshot
                            .checks
                            .iter()
                            .any(|c| c.name.eq_ignore_ascii_case(&row.name))
                }
            }
    }) {
        return None;
    }
    if snapshot.checks.is_empty() && !policy.no_remote_ci {
        return None;
    }
    if policy.no_remote_ci
        && !rows
            .iter()
            .any(|row| row.source == TestResultSource::HostRun && row.status == TestStatus::Passed)
    {
        return None;
    }
    let mut warnings = Vec::new();
    for check in &snapshot.checks {
        match check_status(check) {
            TestStatus::Passed => continue,
            TestStatus::Pending
                if !matches!(
                    check.status.as_str(),
                    "queued" | "pending" | "requested" | "waiting" | "in_progress"
                ) || check.conclusion.is_some() =>
            {
                return None
            }
            _ if !may_warn(&check.name) => return None,
            _ => warnings.push(format!(
                "{}: {}",
                check.name,
                check.conclusion.as_deref().unwrap_or(&check.status)
            )),
        }
    }
    Some(warnings)
}

pub(super) async fn check(
    store: &Store,
    scm: &dyn ScmClient,
    gate: &PrGateDto,
) -> Result<Option<(RepoCiPolicy, Vec<String>)>> {
    let Some(run) = store
        .run_cleanup_info(&gate.run_id)
        .map_err(map_store_err)?
    else {
        return Ok(None);
    };
    let Ok(snapshot) = scm
        .candidate_ci(&gate.repo_slug, &run.base_branch, &gate.head_sha)
        .await
    else {
        return Ok(None);
    };
    let policy = store
        .repo_ci_policy(&gate.repo_slug)
        .map_err(map_store_err)?;
    let rows = store
        .test_results_for_sha(&gate.run_id, &gate.head_sha)
        .map_err(map_store_err)?;
    Ok(ready(&policy, &snapshot, &rows).map(|warnings| (policy, warnings)))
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
