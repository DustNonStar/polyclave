//! Private progress, not a second public gate status or an instruction to merge.
//! The gate row owns this journal; legacy NULL rows grant no replay authority.
use super::*;
use polyclave_proto::{PrGateKind, ScmPolicy};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Delivery {
    LocalJob {
        repo: String,
        target: String,
        job: String,
        old_job: String,
    },
    LocalResult {
        repo: String,
    },
    Hosted {
        repo_slug: String,
        pr: u32,
        merger: Option<String>,
        observed: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum SettlementStep {
    Ticket,
    Notice,
    Cleanup,
    Complete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GateSettlement {
    run: String,
    ticket: String,
    base: String,
    head: String,
    branch: String,
    target: Option<String>,
    policy: Option<ScmPolicy>,
    pub delivery: Delivery,
    pub local_notice_hub: Option<String>,
    pub next: SettlementStep,
}

impl GateSettlement {
    pub fn new(gate: &PrGateDto, delivery: Delivery, local_notice_hub: Option<String>) -> Self {
        Self {
            run: gate.run_id.clone(),
            ticket: gate.ticket_id.clone(),
            base: gate.base_sha.clone(),
            head: gate.head_sha.clone(),
            branch: gate.branch.clone(),
            target: gate.base_branch.clone(),
            policy: gate.scm_policy,
            delivery,
            local_notice_hub,
            next: SettlementStep::Ticket,
        }
    }

    pub(super) fn check(&self, db: &Connection, gate: &PrGateDto) -> Result<()> {
        let local = gate.scm_policy == Some(ScmPolicy::LocalOnly);
        let same_repo = |expected: &str| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND repo_cwd=?2)",
                params![gate.run_id, expected],
                |row| row.get::<_, bool>(0),
            )
        };
        let matches = self.run == gate.run_id
            && self.ticket == gate.ticket_id
            && self.base == gate.base_sha
            && self.head == gate.head_sha
            && self.branch == gate.branch
            && self.target == gate.base_branch
            && self.policy == gate.scm_policy
            && match &self.delivery {
                Delivery::LocalJob {
                    repo, target, job, ..
                } => {
                    local
                        && gate.kind == PrGateKind::JobBranch
                        && same_repo(repo)?
                        && gate.base_branch.as_deref().unwrap_or("main") == target
                        && gate.job_branch.as_ref().unwrap_or(&gate.branch) == job
                }
                Delivery::LocalResult { repo } => {
                    local && gate.kind == PrGateKind::PerRun && same_repo(repo)?
                }
                Delivery::Hosted {
                    repo_slug,
                    pr,
                    merger,
                    ..
                } => {
                    !local
                        && gate.repo_slug == *repo_slug
                        && gate.pr_number == Some(*pr)
                        && gate.merger_login == *merger
                }
            };
        if !matches {
            return Err(Error::ConflictError);
        }
        Ok(())
    }
}

pub(super) fn journal(db: &Connection, id: &str) -> Result<Option<GateSettlement>> {
    let raw: Option<String> = db.query_row(
        "SELECT settlement_json FROM pr_gates WHERE id=?1",
        [id],
        |r| r.get(0),
    )?;
    Ok(raw.map(|text| parse_json(text, 0)).transpose()?)
}

impl Store {
    /// A single scan per recovery pass; no extra per-historical-gate loads.
    pub fn pending_gate_settlements(&self) -> Result<std::collections::HashSet<String>> {
        self.read(|db| {
            Ok(ids(db, "SELECT id FROM pr_gates WHERE settlement_json IS NOT NULL
                AND CASE WHEN json_valid(settlement_json) THEN json_extract(settlement_json,'$.next') != 'Complete' ELSE 0 END")?
                .into_iter().collect())
        })
    }

    pub fn gate_settlement(&self, gate_id: &str) -> Result<Option<GateSettlement>> {
        let id = gate_id.to_owned();
        self.read(move |db| {
            let progress = journal(db, &id)?;
            if let Some(row) = &progress {
                row.check(db, &load_pr_gate(db, &id)?)?;
            }
            Ok(progress)
        })
    }

    /// Persist before changing either job or target. An interrupted attempt
    /// cannot be overwritten by an approval for a different set of refs.
    pub fn begin_local_job_merge(&self, gate: &PrGateDto, progress: GateSettlement) -> Result<()> {
        let snapshot = gate.clone();
        self.write(move |db| {
            let current = load_pr_gate(db, &snapshot.id)?;
            progress.check(db, &current)?;
            if current != snapshot
                || current.status != PrGateStatus::AwaitingHumanApproval
                || !matches!(progress.delivery, Delivery::LocalJob { .. })
                || progress.next != SettlementStep::Ticket
                || journal(db, &snapshot.id)?.is_some_and(|old| old != progress)
            {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET settlement_json=?2 WHERE id=?1",
                params![snapshot.id, serde_json::to_string(&progress)?],
            )?;
            Ok(())
        })
    }

    /// Atomic checkpoint for a confirmed hosted merge or local *publication*.
    /// Job branches have their own pre-Git intent and merged_sha writer.
    pub fn checkpoint_delivery(
        &self,
        gate: &PrGateDto,
        progress: GateSettlement,
    ) -> Result<PrGateDto> {
        let snapshot = gate.clone();
        self.write(move |db| {
            let current = load_pr_gate(db, &snapshot.id)?;
            progress.check(db, &current)?;
            if current.status != snapshot.status
                || current.status == PrGateStatus::Merged
                || matches!(progress.delivery, Delivery::LocalJob { .. })
                || (matches!(progress.delivery, Delivery::LocalResult { .. })
                    && current.status != PrGateStatus::AwaitingHumanApproval)
                || progress.next != SettlementStep::Ticket
                || journal(db, &snapshot.id)?.is_some()
            {
                return Err(Error::ConflictError);
            }
            let result_published = matches!(progress.delivery, Delivery::LocalResult { .. })
                .then_some(current.head_sha.as_str());
            db.execute(
                "UPDATE pr_gates SET status='merged', status_detail=NULL, auto_merge_armed=0,
                        result_published_sha=COALESCE(?3, result_published_sha),
                        settlement_json=?2 WHERE id=?1",
                params![
                    snapshot.id,
                    serde_json::to_string(&progress)?,
                    result_published
                ],
            )?;
            publish_pr_gate(db, &snapshot.id)
        })
    }

    /// Attach a settlement journal to an already-recorded `Merged` gate without
    /// overwriting `merged_sha`, `result_published_sha`, `status_detail`, or
    /// `approval_history_json`. Refuses gates held by `merger_anomaly`.
    pub fn attach_settlement(
        &self,
        gate: &PrGateDto,
        progress: GateSettlement,
    ) -> Result<PrGateDto> {
        let snapshot = gate.clone();
        self.write(move |db| {
            let current = load_pr_gate(db, &snapshot.id)?;
            progress.check(db, &current)?;
            let anomaly: Option<String> = db.query_row(
                "SELECT merger_anomaly FROM pr_gates WHERE id=?1",
                [&snapshot.id],
                |r| r.get(0),
            )?;
            if current.status != PrGateStatus::Merged
                || anomaly.is_some()
                || matches!(progress.delivery, Delivery::LocalJob { .. })
                || progress.next != SettlementStep::Ticket
                || journal(db, &snapshot.id)?.is_some()
            {
                return Err(Error::ConflictError);
            }
            db.execute(
                "UPDATE pr_gates SET settlement_json=?2 WHERE id=?1",
                params![snapshot.id, serde_json::to_string(&progress)?],
            )?;
            publish_pr_gate(db, &snapshot.id)
        })
    }

    pub fn advance_settlement(
        &self,
        gate_id: &str,
        expected: &GateSettlement,
    ) -> Result<GateSettlement> {
        let id = gate_id.to_owned();
        let mut row = expected.clone();
        self.write(move |db| {
            let gate = load_pr_gate(db, &id)?;
            row.check(db, &gate)?;
            if gate.status != PrGateStatus::Merged || journal(db, &id)?.as_ref() != Some(&row) {
                return Err(Error::ConflictError);
            }
            row.next = match row.next {
                SettlementStep::Ticket => SettlementStep::Notice,
                SettlementStep::Notice if !matches!(row.delivery, Delivery::LocalResult { .. }) => {
                    SettlementStep::Cleanup
                }
                _ => SettlementStep::Complete,
            };
            db.execute(
                "UPDATE pr_gates SET settlement_json=?2 WHERE id=?1",
                params![id, serde_json::to_string(&row)?],
            )?;
            Ok(row)
        })
    }
}
