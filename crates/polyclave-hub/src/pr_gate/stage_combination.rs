//! Connects the D08 combination verifier to the gate ledger, and builds the
//! failure receipts that the gate pipeline stores.
//!
//! Verification itself lives in [`crate::stage_delivery`]. The store enforces
//! the binding recorded here in the write that approves a gate, so no approval
//! path can go around it.
use super::*;
use crate::stage_delivery::{
    receipt, verify_stage_combination, DeliveryTarget, StageCombinationResult, StageTicketCandidate,
};

#[derive(Debug, thiserror::Error)]
pub enum StageCombinationError {
    /// The candidates cannot be delivered as requested. A named gate is now
    /// escalated and holds this receipt.
    #[error("{}", .0.summary)]
    Refused(Box<StructuredFailureReceipt>),
    /// The gate could not be used for this request; it was not changed.
    #[error(transparent)]
    Gate(#[from] Error),
}

/// Builds and verifies the exact combined commit of `candidates` on `target`,
/// without moving any ref of `repo_dir`. The combined commit is not stored in
/// that repository; the same inputs always give the same SHA.
///
/// With a `gate_id` the result is durable. If the combination needs a full gate,
/// only reviews and host checks of `combined_head_sha` can approve that gate
/// from now on. If it is refused, the gate is escalated: evidence for a single
/// ticket must not deliver a combination that failed.
pub async fn verify_and_record_stage_combination(
    store: &Store,
    gate_id: Option<&str>,
    repo_dir: &Path,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
) -> std::result::Result<StageCombinationResult, StageCombinationError> {
    let Some(gate_id) = gate_id else {
        return verify(repo_dir, target, candidates)
            .await?
            .map_err(StageCombinationError::Refused);
    };
    // An approval holds this lock while it delivers.
    let _guard = auto_merge_locks().lock(gate_id).await;
    let gate = store.pr_gate(gate_id).map_err(map_store_err)?;
    check_gate_target(store, &gate, repo_dir, target)?;
    store.check_combination_phase(gate_id).map_err(phase_err)?;

    match verify(repo_dir, target, candidates).await? {
        Ok(result) => {
            store
                .record_verified_combination(
                    &gate,
                    &result.combined_head_sha,
                    result.requires_full_gate_on_combined_sha,
                )
                .map_err(phase_err)?;
            Ok(result)
        }
        Err(mut receipt) => {
            receipt.evidence_refs.push(format!("pr_gate:{gate_id}"));
            let escalated = store
                .escalate_pr_gate_with_receipt(gate_id, Some(&receipt.summary), &receipt)
                .map_err(map_store_err)?;
            enqueue_hub_notice(
                store,
                gate_owner(store, &gate.run_id).as_deref(),
                &format!("pr_gate:{}:stage_combination", escalated.id),
                &format!("PR gate {} escalated: {}", escalated.id, receipt.summary),
            );
            Err(StageCombinationError::Refused(receipt))
        }
    }
}

async fn verify(
    repo_dir: &Path,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
) -> Result<std::result::Result<StageCombinationResult, Box<StructuredFailureReceipt>>> {
    let (repo, target, candidates) = (repo_dir.to_owned(), target.clone(), candidates.to_vec());
    tokio::task::spawn_blocking(move || {
        verify_stage_combination(&repo, &target, &candidates).map_err(Box::new)
    })
    .await
    .map_err(|_| Error::Store)
}

fn phase_err(err: polyclave_store::Error) -> Error {
    match err {
        polyclave_store::Error::ConflictError => Error::Http {
            status: 409,
            detail: "the PR gate changed, is closed, or is already approved".into(),
        },
        other => map_store_err(other),
    }
}

/// A request about another project or branch says nothing about this gate.
fn check_gate_target(
    store: &Store,
    gate: &PrGateDto,
    repo_dir: &Path,
    target: &DeliveryTarget,
) -> Result<()> {
    let run_id = gate.run_id.clone();
    let (run_repo, run_base): (String, String) = store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT repo_cwd, base_branch FROM runs WHERE id=?1",
                [&run_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .map_err(map_store_err)?;
    let real = |path: &Path| {
        polyclave_os::canonical_real_path(path).unwrap_or_else(|_| path.to_path_buf())
    };
    // Older per-run gates carry the destination only on their Run.
    let base = gate.base_branch.as_deref().unwrap_or(&run_base);
    let same_target = match target {
        DeliveryTarget::PerTicketMain { main_branch, .. } => base == main_branch,
        DeliveryTarget::StageBranch {
            stage_branch,
            base_main,
            ..
        } => {
            // A ticket's own gate, or the gate of the stage branch itself.
            base == stage_branch
                || (gate.job_branch.as_ref() == Some(stage_branch) && base == base_main)
        }
    };
    if !same_target || real(repo_dir) != real(Path::new(&run_repo)) {
        return Err(Error::Refused(
            "the PR gate belongs to another repository or delivery target".into(),
        ));
    }
    Ok(())
}

pub(super) fn gate_receipt(
    gate_id: &str,
    category: FailureCategory,
    summary: &str,
) -> StructuredFailureReceipt {
    let next_action = match category {
        FailureCategory::TargetMoved => {
            "Read the current target, rebuild the candidate on it and run the gate again"
        }
        FailureCategory::ScopeViolation => {
            "Remove the changes outside the allowed paths, or widen the Ticket's scope"
        }
        FailureCategory::HostCheckFailed => "Fix the failed check, then run the checks again",
        FailureCategory::ReviewBlocked => {
            "Resolve the review problem, then review the current candidate again"
        }
        FailureCategory::Interrupted => "Start the gate again for the same candidate",
        _ => "Correct the refused condition, then run the gate again",
    };
    StructuredFailureReceipt {
        evidence_refs: vec![format!("pr_gate:{gate_id}")],
        ..receipt(category, summary, next_action)
    }
}

/// The receipt for an escalation, from the reason key of its Hub notice.
pub(super) fn escalation_receipt(
    gate_id: &str,
    reason: &str,
    detail: &str,
) -> StructuredFailureReceipt {
    let category = match reason {
        "review_base" | "stale_review_refused" | "push_refused" => FailureCategory::TargetMoved,
        "reviewer_unavailable"
        | "review_coverage"
        | "review_risk"
        | "review_parse"
        | "review_verdict"
        | "diff_too_large"
        | "max_revise"
        | "revise_unverified" => FailureCategory::ReviewBlocked,
        _ => FailureCategory::PolicyRefused,
    };
    gate_receipt(gate_id, category, detail)
}

pub(super) fn scope_receipt(
    gate_id: &str,
    head: &str,
    violations: &[String],
) -> StructuredFailureReceipt {
    StructuredFailureReceipt {
        affected_paths: violations.to_vec(),
        observed_sha: Some(head.to_owned()),
        ..gate_receipt(
            gate_id,
            FailureCategory::ScopeViolation,
            "The candidate changes paths outside the Ticket's scope",
        )
    }
}

/// `None` when the open PR still has the reviewed head and base.
pub(super) fn moved_pr_receipt(
    gate: &PrGateDto,
    state: &PrState,
) -> Option<StructuredFailureReceipt> {
    let observed_base = state.base.as_ref().map(|base| base.sha.as_str());
    let (summary, expected, observed) = if state.head_sha != gate.head_sha {
        (
            "The PR head moved from the reviewed commit",
            &gate.head_sha,
            Some(state.head_sha.as_str()),
        )
    } else if observed_base != Some(gate.base_sha.as_str()) {
        (
            "The PR base moved from the reviewed commit",
            &gate.base_sha,
            observed_base,
        )
    } else {
        return None;
    };
    Some(StructuredFailureReceipt {
        expected_sha: Some(expected.clone()),
        observed_sha: observed.map(str::to_owned),
        ..gate_receipt(&gate.id, FailureCategory::TargetMoved, summary)
    })
}
