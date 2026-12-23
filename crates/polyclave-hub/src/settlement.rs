//! Replay only the tail of an observed delivery. No merge, publication, or
//! branch creation operation is reachable here. Callers hold the gate lock.
use crate::{branch_cleanup, pr_gate::close_settled_ticket, Error, Result};
use polyclave_core::mirror::{LocalMerge, MirrorManager};
use polyclave_proto::{PrGateDto, PrGateStatus};
use polyclave_store::{Delivery, GateSettlement, SettlementStep, Store};
use std::{path::Path, sync::Arc};

pub(crate) fn checkpoint_hosted(
    store: &Store,
    gate: &PrGateDto,
    merged_sha: &str,
    merged_by: Option<&str>,
    observed: bool,
) -> Result<(PrGateDto, Option<&'static str>)> {
    let delivery = Delivery::Hosted {
        repo_slug: gate.repo_slug.clone(),
        pr: gate.pr_number.ok_or(Error::Policy)?,
        merger: gate.merger_login.clone(),
        observed,
    };
    store
        .checkpoint_delivery(
            gate,
            GateSettlement::new(gate, delivery, None),
            Some(merged_sha),
            merged_by,
        )
        .map_err(|err| match err {
            polyclave_store::Error::ConflictError | polyclave_store::Error::Invalid(_) => {
                Error::Policy
            }
            _ => Error::Store,
        })
}

fn check_local(git: &MirrorManager, gate: &PrGateDto, progress: &GateSettlement) -> Result<()> {
    match &progress.delivery {
        Delivery::LocalJob {
            repo,
            target,
            job,
            old_job,
        } => {
            let range = LocalMerge {
                base_branch: target,
                job_branch: job,
                expected_base_sha: &gate.base_sha,
                head_sha: &gate.head_sha,
            };
            // Cleanup deletes the job branch before its receipt is stored, so a
            // stop in between leaves none. Only the recorded merge at that step
            // explains the absence; anywhere else it is missing evidence.
            let cleaning = progress.next == SettlementStep::Cleanup
                && gate.status == PrGateStatus::Merged
                && gate.merged_sha.as_ref() == Some(&gate.head_sha);
            if cleaning {
                git.verify_local_job_delivery_after_cleanup(Path::new(repo), range, old_job)
            } else {
                git.verify_local_job_delivery(Path::new(repo), range, old_job)
            }
            .map_err(|_| Error::Policy)
        }
        Delivery::LocalResult { repo } => {
            let branch = format!("polyclave/{}", gate.run_id);
            let current = MirrorManager::branch_tip_oid(Path::new(repo), &branch)
                .map_err(|_| Error::Store)?;
            if current.as_ref() != Some(&gate.head_sha) {
                return Err(Error::Policy);
            }
            Ok(())
        }
        Delivery::Hosted { .. } => Err(Error::Policy),
    }
}

/// On restart the pre-Git job intent alone proves nothing. Reconcile it only
/// against an intact local delivery; never attempt to finish a partial merge.
pub async fn reconcile_local(
    store: &Store,
    git: Arc<MirrorManager>,
    gate: &PrGateDto,
) -> Result<PrGateDto> {
    let progress = store
        .gate_settlement(&gate.id)
        .map_err(|_| Error::Store)?
        .ok_or(Error::Policy)?;
    if progress.next == SettlementStep::Complete && gate.status == PrGateStatus::Merged {
        return Ok(gate.clone());
    }
    let observed = gate.clone();
    let mgr = git.clone();
    let journal = progress.clone();
    tokio::task::spawn_blocking(move || check_local(&mgr, &observed, &journal))
        .await
        .map_err(|_| Error::Store)??;
    let merged = match (&progress.delivery, gate.status) {
        (Delivery::LocalJob { job, target, .. }, PrGateStatus::AwaitingHumanApproval) => {
            let checked = gate
                .host_checks
                .iter()
                .any(|c| c.checked_sha == gate.head_sha && !c.skipped);
            let suffix = if checked {
                ""
            } else {
                " (host checks not run)"
            };
            let detail = format!("merged {job} into {target} at {}{suffix}", gate.head_sha);
            let actor = progress
                .approver
                .clone()
                .unwrap_or(polyclave_store::ApprovalActor::Internal);
            store
                .record_local_job_branch_merged_by(
                    &gate.id,
                    &gate.head_sha,
                    &gate.head_sha,
                    &detail,
                    actor,
                )
                .map_err(|_| Error::Store)?
        }
        (Delivery::LocalJob { .. }, PrGateStatus::Merged)
            if gate.merged_sha.as_ref() == Some(&gate.head_sha) =>
        {
            gate.clone()
        }
        (Delivery::LocalResult { .. }, PrGateStatus::Merged) => gate.clone(),
        _ => return Err(Error::Policy),
    };
    settle(store, &merged, Some(git), || Err(Error::Policy)).await?;
    Ok(merged)
}

fn notify_local(store: &Store, gate: &PrGateDto, progress: &GateSettlement) -> Result<()> {
    let Some(hub) = progress.local_notice_hub.as_deref() else {
        return Ok(());
    };
    let text = match &progress.delivery {
        Delivery::LocalJob { job, target, .. } => {
            format!("{job} merged into {target} at {}", gate.head_sha)
        }
        Delivery::LocalResult { .. } => format!(
            "branch polyclave/{} now points at {}; it is ready to merge by hand",
            gate.run_id, gate.head_sha
        ),
        Delivery::Hosted { .. } => return Err(Error::Policy),
    };
    store
        .hub_enqueue_external(
            hub,
            &format!("pr_gate:{}:local_approved", gate.id),
            &format!("PR gate {} approved locally: {text}", gate.id),
        )
        .map_err(|_| Error::Store)?;
    Ok(())
}

// A saved successful cleanup receipt is authoritative even if a crash
// preceded the progress update. An earlier *unconfirmed* observation is not.
fn cleanup_recorded(store: &Store, gate: &PrGateDto) -> Result<bool> {
    let Some(receipt) = store
        .merge_branch_cleanup_report(&gate.id)
        .map_err(|_| Error::Store)?
    else {
        return Ok(false);
    };
    let report: branch_cleanup::BranchCleanupReport =
        serde_json::from_value(receipt).map_err(|_| Error::Store)?;
    Ok(report.unconfirmed_reason.is_none() && report.errors.is_empty())
}

pub(crate) async fn settle(
    store: &Store,
    gate: &PrGateDto,
    git: Option<Arc<MirrorManager>>,
    mut observed_notice: impl FnMut() -> Result<()>,
) -> Result<()> {
    if gate.status != PrGateStatus::Merged {
        return Err(Error::Policy);
    }
    let mut progress = store
        .gate_settlement(&gate.id)
        .map_err(|_| Error::Store)?
        .ok_or(Error::Policy)?;
    loop {
        match progress.next {
            SettlementStep::Ticket => close_settled_ticket(store, gate)?,
            SettlementStep::Notice => match progress.delivery {
                Delivery::Hosted { observed: true, .. } => observed_notice()?,
                Delivery::Hosted {
                    observed: false, ..
                } => (),
                _ => notify_local(store, gate, &progress)?,
            },
            SettlementStep::Cleanup => {
                if !cleanup_recorded(store, gate)? {
                    let db = store.clone();
                    let observed = gate.clone();
                    let journal = progress.clone();
                    let mgr = git.clone();
                    let saved = tokio::task::spawn_blocking(move || {
                        if let Some(mgr) = mgr {
                            check_local(&mgr, &observed, &journal)?;
                        }
                        branch_cleanup::cleanup_after_confirmed_merge(&db, &observed);
                        cleanup_recorded(&db, &observed)
                    })
                    .await
                    .map_err(|_| Error::Store)??;
                    if !saved {
                        // Cleanup failures never undo a merge. Leave the checkpoint
                        // pending rather than certifying an unsaved/failed report.
                        return Ok(());
                    }
                }
            }
            SettlementStep::Complete => return Ok(()),
        }
        progress = store
            .advance_settlement(&gate.id, &progress)
            .map_err(|_| Error::Store)?;
    }
}
