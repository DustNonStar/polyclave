//! A gate whose candidate is the combined commit of several Tickets: how the
//! daemon creates that candidate, and how it reads it back for a gate run.
use super::{Hub, HubResult, PrGatePrepError};
use polyclave_core::mirror::MirrorManager;
use polyclave_hub::{
    pr_gate::{
        is_combined_candidate, verify_and_materialize_stage_combination, StageCombinationError,
    },
    stage_delivery::{DeliveryTarget, StageCombinationResult, StageTicketCandidate},
    Error,
};
use polyclave_proto::{PrGateDto, PrGateKind};
use std::path::Path;

/// The verified combined commit of a gate, still deliverable.
pub(super) struct CombinedCandidate {
    /// Every commit from the gate's base to the combined commit.
    pub commits: Vec<String>,
    scope: Vec<String>,
}

impl CombinedCandidate {
    /// The gate's Ticket and the other Tickets whose candidates were proved.
    pub fn scope(&self, mut ticket: Vec<String>) -> Vec<String> {
        for path in &self.scope {
            if !ticket.contains(path) {
                ticket.push(path.clone());
            }
        }
        ticket
    }
}

impl Hub {
    /// Verifies a combination. With a gate it is refused while the gate's
    /// pipeline runs: that pipeline still works on the previous candidate, and
    /// would fail the gate when its results no longer fit.
    pub(super) async fn combine_stage(
        &self,
        gate_id: Option<&str>,
        repo_dir: &Path,
        target: &DeliveryTarget,
        candidates: &[StageTicketCandidate],
    ) -> Result<StageCombinationResult, StageCombinationError> {
        let Some(gate_id) = gate_id else {
            return verify_and_materialize_stage_combination(
                &self.store,
                None,
                repo_dir,
                target,
                candidates,
            )
            .await;
        };
        let key = self.gate_lock_key(gate_id)?;
        let lock = self.lifecycle.gate_lock(&key);
        let guard = lock.lock().await;
        let running = self
            .lifecycle
            .pr_gate_tasks
            .lock()
            .await
            .get(gate_id)
            .is_some_and(|task| !task.is_finished());
        let result = if running {
            Err(StageCombinationError::Gate(Error::Http {
                status: 409,
                detail: "the PR gate is running; combine again when it has stopped".into(),
            }))
        } else {
            verify_and_materialize_stage_combination(
                &self.store,
                Some(gate_id),
                repo_dir,
                target,
                candidates,
            )
            .await
        };
        drop(guard);
        self.lifecycle.release_gate_lock(&key, &lock);
        result
    }

    /// The key under which the pipeline of this gate is started.
    fn gate_lock_key(&self, gate_id: &str) -> HubResult<String> {
        let gate = self.store.pr_gate(gate_id).map_err(|_| Error::Store)?;
        if gate.kind != PrGateKind::JobBranch {
            return Ok(gate.run_id);
        }
        let run = self.runs.get(&gate.run_id).map_err(|_| Error::Store)?;
        Ok(Self::job_gate_key(
            &run.repo_cwd,
            gate.job_branch.as_deref().unwrap_or(&gate.branch),
        ))
    }

    /// `None` when the gate's candidate is an ordinary job branch head. The job
    /// branch itself does not move before the approval, so the candidate is the
    /// stored commit; it must still contain both branches it will advance.
    pub(super) fn combined_candidate(
        &self,
        gate: &PrGateDto,
        repo: &str,
        mirror: &str,
        base_branch: &str,
    ) -> Result<Option<CombinedCandidate>, PrGatePrepError> {
        const MOVED: PrGatePrepError = PrGatePrepError::Invalid(
            "the job branch or its base moved since the combination was verified; verify a new combination",
        );
        if !is_combined_candidate(&self.store, gate).map_err(|_| PrGatePrepError::Internal)? {
            return Ok(None);
        }
        let tip = |branch: &str| {
            MirrorManager::branch_tip_oid(Path::new(repo), branch)
                .map_err(|_| PrGatePrepError::Internal)
        };
        let job_tip = tip(gate.job_branch.as_deref().unwrap_or(&gate.branch))?.ok_or(MOVED)?;
        let mirror = Path::new(mirror);
        if tip(base_branch)?.as_ref() != Some(&gate.base_sha)
            || MirrorManager::commit_range_hashes_in_dir(mirror, &job_tip, &gate.head_sha).is_err()
        {
            return Err(MOVED);
        }
        let commits =
            MirrorManager::commit_range_hashes_in_dir(mirror, &gate.base_sha, &gate.head_sha)
                .map_err(|_| PrGatePrepError::Internal)?;
        let scope = self
            .store
            .pr_gate_touched_paths(&gate.id)
            .map_err(|_| PrGatePrepError::Internal)?;
        Ok(Some(CombinedCandidate { commits, scope }))
    }
}
