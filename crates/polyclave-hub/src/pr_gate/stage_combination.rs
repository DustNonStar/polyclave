//! Connects the D08 combination verifier to the gate ledger, and builds the
//! failure receipts that the gate pipeline stores.
//!
//! Verification itself lives in [`crate::stage_delivery`]. The store enforces
//! the binding recorded here in the write that approves a gate, so no approval
//! path can go around it.
use super::*;
use crate::stage_delivery::{
    branch_tip, has_commit, receipt, verify_and_materialize_stage_combination as materialize,
    verify_stage_combination, CombinationGate, DeliveryTarget, StageCombinationResult,
    StageTicketCandidate,
};
use crate::{ReviewErrorClass, ReviewStage};

#[derive(Debug, thiserror::Error)]
pub enum StageCombinationError {
    /// The candidates cannot be delivered as requested. A named gate holds this
    /// receipt, unless the request was only stale. It is escalated only when the
    /// candidates conflict or a target branch left the tip the gate was opened or
    /// bound on; otherwise its status is what it was.
    #[error("{}", .0.summary)]
    Refused(Box<StructuredFailureReceipt>),
    /// The gate could not be used for this request; it was not changed.
    #[error(transparent)]
    Gate(#[from] Error),
}

/// Builds and verifies the exact combined commit of `candidates` on `target`,
/// without moving any branch. The same inputs always give the same SHA.
///
/// With a `gate_id` the result is durable. If the combination needs a full gate,
/// the combined commit is stored for the gate and becomes its candidate, and the
/// gate starts again: only reviews and host checks of `combined_head_sha` can
/// approve it from now on. The caller must keep the gate's pipeline from running
/// meanwhile, and runs it afterwards.
pub async fn verify_and_materialize_stage_combination(
    store: &Store,
    gate_id: Option<&str>,
    repo_dir: &Path,
    target: &DeliveryTarget,
    candidates: &[StageTicketCandidate],
) -> std::result::Result<StageCombinationResult, StageCombinationError> {
    let (repo, wanted, tickets) = (repo_dir.to_owned(), target.clone(), candidates.to_vec());
    let Some(gate_id) = gate_id else {
        return blocking(move || {
            verify_stage_combination(&repo, &wanted, &tickets).map_err(Box::new)
        })
        .await?
        .map_err(StageCombinationError::Refused);
    };
    // An approval holds this lock while it delivers.
    let _guard = auto_merge_locks().lock(gate_id).await;
    let gate = store.pr_gate(gate_id).map_err(map_store_err)?;
    let run = gate_run(store, &gate)?;
    check_gate_target(&gate, &run, repo_dir, target)?;
    store.check_combination_phase(gate_id).map_err(phase_err)?;

    let for_gate = CombinationGate {
        gate_id: gate.id.clone(),
        mirror: run.mirror.clone(),
        base_branch: gate.base_branch.clone().unwrap_or(run.base_branch),
        base_sha: gate.base_sha.clone(),
        is_job_branch: gate.kind == PrGateKind::JobBranch,
        is_bound: store
            .pr_gate_combined_head(gate_id)
            .map_err(map_store_err)?
            .is_some(),
    };
    let known = known_tips(store, &gate, &for_gate)?;
    let (store_for_scope, gate_for_scope) = (store.clone(), gate.clone());
    let verified = blocking(move || {
        let (result, stored) = match materialize(&repo, &wanted, &tickets, &for_gate) {
            Ok(done) => done,
            Err(mut receipt) => {
                let effect = refusal_effect(&repo, &wanted, &known, &mut receipt);
                return Err((Box::new(receipt), effect));
            }
        };
        let scope = stored.then(|| {
            combined_scope(
                &store_for_scope,
                &gate_for_scope,
                &repo,
                &for_gate.mirror,
                &tickets,
            )
        });
        Ok((result, scope))
    })
    .await?;

    match verified {
        Ok((result, scope)) => {
            match scope.transpose()? {
                Some(paths) => store
                    .materialize_verified_combination(&gate, &result.combined_head_sha, &paths)
                    .and_then(|bound| {
                        store.record_pr_gate_tips(gate_id, &bound.head_sha, &owned_tips(target))
                    }),
                None => store.record_verified_combination(&gate, &result.combined_head_sha, false),
            }
            .map_err(phase_err)?;
            Ok(result)
        }
        Err((mut receipt, effect)) => {
            receipt.evidence_refs.push(format!("pr_gate:{gate_id}"));
            match effect {
                RefusalEffect::Escalate => {
                    let escalated = store
                        .escalate_pr_gate_with_receipt(gate_id, Some(&receipt.summary), &receipt)
                        .map_err(map_store_err)?;
                    enqueue_hub_notice(
                        store,
                        gate_owner(store, &gate.run_id).as_deref(),
                        &format!("pr_gate:{}:stage_combination", escalated.id),
                        &format!("PR gate {} escalated: {}", escalated.id, receipt.summary),
                    );
                }
                // A mistyped request or a local fault says nothing about the gate.
                RefusalEffect::Record => store
                    .record_pr_gate_failure_receipt(gate_id, &receipt)
                    .map_err(map_store_err)?,
                RefusalEffect::Nothing => {}
            }
            Err(StageCombinationError::Refused(receipt))
        }
    }
}

/// What a refused combination does to its gate.
enum RefusalEffect {
    /// The candidates or the target can no longer be delivered as they are.
    Escalate,
    /// The gate keeps its status and holds the receipt.
    Record,
    /// The request was out of date and the gate is not: nothing is written, so
    /// an earlier receipt of the gate survives too.
    Nothing,
}

/// The tips the gate stands on, as far as the host knows them.
type KnownTips = Vec<(String, String)>;

fn owned_tips(target: &DeliveryTarget) -> KnownTips {
    target
        .expected_tips()
        .into_iter()
        .map(|(branch, sha)| (branch.to_owned(), sha.to_owned()))
        .collect()
}

/// Remembers where the branches of a new gate are. The gate's head cannot stand
/// in for its job branch: a combination replaces it, and the branch may stay.
pub(super) fn record_opening_tips(
    store: &Store,
    gate: &PrGateDto,
    repo: &Path,
    base_branch: &str,
) -> Result<()> {
    let tips: KnownTips = std::iter::once(base_branch)
        .chain(gate.job_branch.as_deref())
        .filter_map(|branch| Some((branch.to_owned(), branch_tip(repo, branch)?)))
        .collect();
    store
        .record_pr_gate_tips(&gate.id, &gate.head_sha, &tips)
        .map_err(map_store_err)
}

/// The recorded tips. A gate from before the record, or one whose candidate a
/// revision replaced, stands on its base and head instead.
fn known_tips(store: &Store, gate: &PrGateDto, for_gate: &CombinationGate) -> Result<KnownTips> {
    if let Some(tips) = store.pr_gate_tips(&gate.id).map_err(map_store_err)? {
        return Ok(tips);
    }
    let mut tips = vec![(for_gate.base_branch.clone(), gate.base_sha.clone())];
    // The head of a bound gate is the combined commit, which no branch is on.
    if let Some(job_branch) = gate.job_branch.clone().filter(|_| !for_gate.is_bound) {
        tips.push((job_branch, gate.head_sha.clone()));
    }
    Ok(tips)
}

/// Judges a refusal by the live branches, not by what the request expected.
fn refusal_effect(
    repo: &Path,
    target: &DeliveryTarget,
    known: &KnownTips,
    receipt: &mut StructuredFailureReceipt,
) -> RefusalEffect {
    match receipt.category {
        FailureCategory::MergeConflict => return RefusalEffect::Escalate,
        FailureCategory::TargetMoved => {}
        _ => return RefusalEffect::Record,
    }
    let expects_commit = receipt
        .expected_sha
        .as_deref()
        .is_some_and(|sha| has_commit(repo, sha));
    if receipt.observed_sha.is_none() || !expects_commit {
        return RefusalEffect::Record;
    }
    // The request may be stale on one branch while another one really moved.
    for (branch, _) in target.expected_tips() {
        let Some((_, stood_on)) = known.iter().find(|(name, _)| name == branch) else {
            continue;
        };
        if let Some(live) = branch_tip(repo, branch).filter(|live| live != stood_on) {
            receipt.summary = format!("{branch} moved from its expected commit");
            receipt.expected_sha = Some(stood_on.clone());
            receipt.observed_sha = Some(live);
            receipt.evidence_refs = vec![format!("refs/heads/{branch}")];
            return RefusalEffect::Escalate;
        }
    }
    receipt.summary =
        "The request names an outdated target commit; the gate was not changed".into();
    receipt.next_action = "Read the current target tips and send the request again".into();
    RefusalEffect::Nothing
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| Error::Store)
}

/// Whether the gate's candidate is the combined commit that the host verified
/// for it. Its commits were named by the project owner and can belong to several
/// Tickets, so the one-Ticket ownership rule does not apply to them.
pub fn is_combined_candidate(store: &Store, gate: &PrGateDto) -> Result<bool> {
    Ok(store
        .pr_gate_combined_head(&gate.id)
        .map_err(map_store_err)?
        .is_some_and(|combined| combined == gate.head_sha))
}

/// The paths the combined commit may touch: the gate's own, and those of every
/// other Ticket whose candidate the host can prove. A candidate that is not made
/// of that Ticket's verified commits, or that left its own scope, adds nothing,
/// so the gate reports its paths as violations.
fn combined_scope(
    store: &Store,
    gate: &PrGateDto,
    repo: &Path,
    mirror: &Path,
    candidates: &[StageTicketCandidate],
) -> Result<Vec<String>> {
    let mut scope = store
        .pr_gate_touched_paths(&gate.id)
        .map_err(map_store_err)?;
    for ticket in candidates.iter().filter(|c| c.ticket_id != gate.ticket_id) {
        let allowed: Vec<String> = store
            .hub_ticket_mandate(&ticket.ticket_id)
            .ok()
            .and_then(|(_, mandate)| {
                serde_json::from_value(mandate.get("allowed_paths")?.clone()).ok()
            })
            .unwrap_or_default();
        let (base, head) = (&ticket.base_sha, &ticket.head_sha);
        let proven = verify_job_branch_ticket_ownership(
            store,
            &ticket.ticket_id,
            repo,
            Some(mirror),
            base,
            head,
        )
        .is_ok()
            && check_touched_paths(repo, base, head, &allowed).is_ok_and(|scope| scope.allowed);
        if proven {
            for path in allowed {
                if !scope.contains(&path) {
                    scope.push(path);
                }
            }
        }
    }
    Ok(scope)
}

struct GateRun {
    repo: PathBuf,
    mirror: PathBuf,
    base_branch: String,
}

fn gate_run(store: &Store, gate: &PrGateDto) -> Result<GateRun> {
    let run_id = gate.run_id.clone();
    store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT repo_cwd, mirror_remote, base_branch FROM runs WHERE id=?1",
                [&run_id],
                |r| {
                    Ok(GateRun {
                        repo: PathBuf::from(r.get::<_, String>(0)?),
                        mirror: PathBuf::from(r.get::<_, String>(1)?),
                        base_branch: r.get(2)?,
                    })
                },
            )?)
        })
        .map_err(map_store_err)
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
    gate: &PrGateDto,
    run: &GateRun,
    repo_dir: &Path,
    target: &DeliveryTarget,
) -> Result<()> {
    let real = |path: &Path| {
        polyclave_os::canonical_real_path(path).unwrap_or_else(|_| path.to_path_buf())
    };
    // Older per-run gates carry the destination only on their Run.
    let base = gate.base_branch.as_deref().unwrap_or(&run.base_branch);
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
    if !same_target || real(repo_dir) != real(&run.repo) {
        return Err(Error::Refused(
            "the PR gate belongs to another repository or delivery target".into(),
        ));
    }
    Ok(())
}

pub(crate) fn gate_receipt(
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
        | "review_failure"
        | "diff_too_large"
        | "max_revise"
        | "revise_unverified" => FailureCategory::ReviewBlocked,
        _ => FailureCategory::PolicyRefused,
    };
    gate_receipt(gate_id, category, detail)
}

/// One failed attempt at one review chunk, as stored in the failure receipt.
///
/// Free text cannot enter it: `summary`, `deadline_source` and the class and
/// stage names are fixed, and the other fields are the gate's own settings.
#[derive(Clone, Debug, serde::Serialize)]
pub struct ReviewFailureDiagnostic {
    pub gate_id: String,
    /// Zero-based. The gate sets it; an executor does not know its seat.
    pub seat_index: usize,
    pub vendor: Vendor,
    pub model: String,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub chunk_index: usize,
    pub chunk_count: usize,
    /// One-based provider call within the chunk, whatever caused a retry.
    pub attempt: u32,
    /// The last stage the host observed.
    pub stage: ReviewStage,
    pub elapsed_ms: u64,
    pub timeout_ms: Option<u64>,
    pub deadline_source: &'static str,
    /// From the start of the attempt to its last text, tool or finish event.
    pub last_activity_ms: Option<u64>,
    pub error_class: ReviewErrorClass,
    pub exit_code: Option<i32>,
    pub summary: &'static str,
}

/// Why a review chunk failed for good.
#[derive(Clone, Debug)]
pub struct ReviewFailure {
    /// The escalation reason: `review_parse`, `review_coverage` and
    /// `publication_refused` keep their own; any other is `review_failure`.
    pub reason: &'static str,
    /// Earlier failed attempts of the same chunk, oldest first.
    pub earlier: Vec<ReviewFailureDiagnostic>,
    pub last: ReviewFailureDiagnostic,
}

impl ReviewFailure {
    /// The fixed description of a class, for [`ReviewFailureDiagnostic::summary`].
    pub fn summary(class: ReviewErrorClass) -> &'static str {
        match class {
            ReviewErrorClass::Timeout => "the reviewer did not finish before its deadline",
            ReviewErrorClass::Transport => "the connection to the reviewer failed",
            ReviewErrorClass::Authentication => {
                "the reviewer credential is missing or was rejected"
            }
            ReviewErrorClass::Quota => "the provider reported a quota or billing limit",
            ReviewErrorClass::RateLimit => "the provider reported a rate limit",
            ReviewErrorClass::Permission => "the provider denied permission",
            ReviewErrorClass::Protocol => "the provider stream was invalid or incomplete",
            ReviewErrorClass::Parse => "the reviewer reply failed the host's checks",
            ReviewErrorClass::Cancelled => "the review call was cancelled",
            ReviewErrorClass::ProcessExit => "the reviewer process exited before completing",
            ReviewErrorClass::Unknown => "the review call failed without a recognized cause",
        }
    }

    /// Adds one `review_failure:<json>` evidence reference per failed attempt,
    /// oldest first. Each is a [`ReviewFailureDiagnostic`] object.
    pub(super) fn add_evidence(
        self,
        seat: usize,
        receipt: &mut StructuredFailureReceipt,
    ) -> Result<()> {
        for mut attempt in self.earlier.into_iter().chain([self.last]) {
            attempt.seat_index = seat;
            let record = serde_json::to_string(&attempt).map_err(|_| Error::Protocol)?;
            receipt
                .evidence_refs
                .push(format!("review_failure:{record}"));
        }
        Ok(())
    }
}

/// The status detail of a structured review failure. The details of the reasons
/// that existed before the diagnostics are unchanged.
pub(super) fn review_failure_detail(
    failure: &ReviewFailure,
    seat: usize,
    spec: &ReviewerSpec,
) -> String {
    let (last, vendor, model) = (&failure.last, vendor_slug(spec.vendor), &spec.model);
    let index = last.chunk_index;
    match failure.reason {
        "publication_refused" => PUBLICATION_WITHHELD.to_owned(),
        "review_coverage" => {
            format!("Coverage verification failed for chunk {index} (reviewer {vendor} {model})")
        }
        "review_parse" => format!(
            "Reviewer {vendor} ({model}) reply could not be parsed after retry (chunk {index})"
        ),
        _ => format!(
            "Review call failed: {} at stage {} (seat {seat}, reviewer {vendor} {model}, chunk {index} of {}, attempt {})",
            last.error_class.as_str(),
            last.stage.as_str(),
            last.chunk_count,
            last.attempt
        ),
    }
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
