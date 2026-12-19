//! Host-only replay data. Blind DTOs, including historical ones, never carry
//! this information. A new policy can seed a new meeting, not revise a run.
use super::*;
use polyclave_proto::{AgentRole, RolePresetDto};
use polyclave_store::CouncilCheckpoint;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Mutex,
};

/// The exact provider profile or one-shot vendor CLI resolved for a council seat.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SeatProfile {
    /// Registered `provider_profiles.id` (an `openai_compat` or CLI profile).
    Profile { id: String },
    /// Built-in one-shot CLI fallback for a vendor when no manager session matched.
    OneShotCli { cli: String },
}

impl SeatProfile {
    pub fn describe(&self) -> String {
        match self {
            Self::Profile { id } => format!("profile '{id}'"),
            Self::OneShotCli { cli } => format!("one-shot CLI '{cli}'"),
        }
    }
}

/// Immutable execution binding captured for one council seat when a plan is created.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct FrozenSeat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<SeatProfile>,
    pub vendor: Vendor,
    pub model: String,
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// Resume constraint passed synchronously from [`CouncilOptions::prepare`] to
/// its participant resolver closure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResumeSeatPlan {
    /// Plan recorded frozen seat profiles when it was created.
    Frozen(Vec<FrozenSeat>),
    /// Plan was saved before frozen seat profiles existed.
    Legacy,
}

thread_local! {
    static RESUME_PLAN: RefCell<Option<ResumeSeatPlan>> = const { RefCell::new(None) };
}

struct ResumePlanGuard(Option<ResumeSeatPlan>);

impl ResumePlanGuard {
    fn enter(plan: ResumeSeatPlan) -> Self {
        let prev = RESUME_PLAN.with(|slot| slot.replace(Some(plan)));
        Self(prev)
    }
}

impl Drop for ResumePlanGuard {
    fn drop(&mut self) {
        let prev = self.0.take();
        RESUME_PLAN.with(|slot| {
            slot.replace(prev);
        });
    }
}

/// Returns the active resume seat plan while [`CouncilOptions::prepare`] invokes
/// its participant resolver closure. Returns `None` for new councils and direct
/// resolver calls.
pub fn current_resume_seat_plan() -> Option<ResumeSeatPlan> {
    RESUME_PLAN.with(|slot| slot.borrow().clone())
}

fn pause_reason(err: &Error) -> String {
    match err {
        Error::Refused(msg) => msg.clone(),
        other => format!("Council paused: {other}"),
    }
}

const CROSS_PHASE: &str = "phase:cross_review";
const PROTOCOL: &str = "polyclave-council:v1";

fn ambiguous() -> Error {
    Error::Refused(
        "Cannot verify the original council inputs. History is available; start a new council to change inputs.".into()
    )
}

// No lock spans a provider await. Cancellation drops the reservation and a
// daemon restart starts with no live reservations, not a stale running bit.
static ACTIVE: Mutex<BTreeSet<(PathBuf, String)>> = Mutex::new(BTreeSet::new());

pub(super) struct Reservation((PathBuf, String));

impl Reservation {
    pub(super) fn acquire(store: &Store, id: &str) -> Result<Self> {
        let key = (store.db_path().to_owned(), id.to_owned());
        if !ACTIVE.lock().map_err(|_| Error::Store)?.insert(key.clone()) {
            return Err(Error::Policy);
        }
        Ok(Self(key))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        if let Ok(mut active) = ACTIVE.lock() {
            active.remove(&self.0);
        }
    }
}

fn fingerprint(value: impl Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(&(PROTOCOL, value)).map_err(|_| Error::Store)?;
    Ok(format!("v1:{:x}", Sha256::digest(bytes)))
}

fn effective_seats(participants: &[CouncilParticipant]) -> Vec<RolePresetDto> {
    participants
        .iter()
        .map(|p| RolePresetDto {
            role: AgentRole::CouncilSeat,
            vendor: p.vendor,
            model: Some(p.model.clone()),
            reasoning_effort: p.reasoning_effort,
            updated_at: String::new(),
        })
        .collect()
}

fn effective_frozen_seats(participants: &[CouncilParticipant]) -> Vec<FrozenSeat> {
    participants
        .iter()
        .map(|p| FrozenSeat {
            profile: p.profile.clone(),
            vendor: p.vendor,
            model: p.model.clone(),
            reasoning_effort: p.reasoning_effort,
        })
        .collect()
}

#[derive(Serialize, Deserialize)]
pub(super) struct Plan {
    seats: Vec<RolePresetDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frozen_seats: Option<Vec<FrozenSeat>>,
    review_mode: Option<ReviewMode>,
    pub(super) preference: PlanningPreference,
    digest: String,
}

impl Plan {
    #[cfg(test)]
    pub(super) fn legacy_for_test(
        seats: Vec<RolePresetDto>,
        preference: PlanningPreference,
        repo: &str,
        ticket: Option<&str>,
        prompt: &str,
        level: CouncilLevel,
    ) -> Result<Self> {
        let mut plan = Self {
            seats,
            frozen_seats: None,
            review_mode: None,
            preference,
            digest: String::new(),
        };
        plan.digest = plan.digest(repo, ticket, prompt, level)?;
        Ok(plan)
    }

    fn digest(
        &self,
        repo: &str,
        ticket: Option<&str>,
        prompt: &str,
        level: CouncilLevel,
    ) -> Result<String> {
        if let Some(frozen_seats) = &self.frozen_seats {
            fingerprint((
                "plan",
                repo,
                ticket,
                prompt,
                level,
                self.preference,
                self.review_mode,
                &self.seats,
                frozen_seats,
                system_prompt(),
                MAX_SCHEMA_RETRIES,
            ))
        } else {
            // Preserve verification for legacy plans saved without frozen_seats.
            fingerprint((
                "plan",
                repo,
                ticket,
                prompt,
                level,
                self.preference,
                self.review_mode,
                &self.seats,
                system_prompt(),
                MAX_SCHEMA_RETRIES,
            ))
        }
    }

    pub(super) fn create(store: &Store, req: &StartCouncilRequest) -> Result<(CouncilDto, Self)> {
        if req.participants.is_empty() {
            return Err(Error::Policy);
        }
        let level = req.level.unwrap_or(CouncilLevel::Direction);
        let mut plan = Self {
            seats: effective_seats(&req.participants),
            frozen_seats: Some(effective_frozen_seats(&req.participants)),
            review_mode: req.review_mode,
            preference: req.preference,
            digest: String::new(),
        };
        plan.digest = plan.digest(&req.repo_cwd, req.ticket_id.as_deref(), &req.prompt, level)?;
        let council = store
            .create_council_for_hub(
                NewCouncil {
                    ticket_id: req.ticket_id.clone(),
                    repo_cwd: req.repo_cwd.clone(),
                    level,
                    preference: req.preference,
                    prompt: req.prompt.clone(),
                },
                req.hub_session_id.clone(),
                Some(serde_json::to_string(&plan).map_err(|_| Error::Store)?),
            )
            .map_err(map_store_err)?;
        Ok((council, plan))
    }

    pub(super) fn load(
        store: &Store,
        id: &str,
        repo: &str,
        hub: Option<&str>,
        ticket: Option<&str>,
    ) -> Result<(CouncilDto, Option<Self>)> {
        let (council, preference, raw) = store
            .council_in_scope(id, repo, hub, ticket)
            .map_err(map_store_err)?;
        if council.status != CouncilStatus::Running {
            return Ok((council, None));
        }
        let plan: Self =
            serde_json::from_str(&raw.ok_or_else(ambiguous)?).map_err(|_| ambiguous())?;
        if plan.seats.is_empty()
            || plan.preference != preference
            || plan
                .frozen_seats
                .as_ref()
                .is_some_and(|fs| fs.len() != plan.seats.len())
            || plan.digest != plan.digest(repo, ticket, &council.prompt, council.level)?
        {
            return Err(ambiguous());
        }
        Ok((council, Some(plan)))
    }

    pub(super) fn verify(&self, council: &CouncilDto, req: &StartCouncilRequest) -> Result<()> {
        if req.prompt != council.prompt
            || req.level.is_some_and(|l| l != council.level)
            || req.review_mode != self.review_mode
            || req.preference != self.preference
            || effective_seats(&req.participants) != self.seats
            || self
                .frozen_seats
                .as_ref()
                .is_some_and(|fs| effective_frozen_seats(&req.participants) != *fs)
        {
            return Err(ambiguous());
        }
        Ok(())
    }
}

/// Unresolved options shared by HTTP and MCP. Keep omission distinct from an
/// explicit change until the original scope and definition have been checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CouncilOptions {
    pub council_id: Option<String>,
    pub ticket_id: Option<String>,
    pub level: Option<CouncilLevel>,
    pub preference: Option<PlanningPreference>,
    pub prompt: String,
    pub seats: Option<Vec<RolePresetDto>>,
    pub review_mode: Option<ReviewMode>,
}

impl CouncilOptions {
    pub fn prepare(
        self,
        store: &Store,
        repo: String,
        hub: Option<String>,
        resolve: impl FnOnce(&str, Vec<RolePresetDto>) -> Result<Vec<CouncilParticipant>>,
    ) -> Result<StartCouncilRequest> {
        if self.seats.as_ref().is_some_and(Vec::is_empty) {
            return Err(Error::Policy);
        }
        let mut req = StartCouncilRequest {
            review_mode: self.review_mode,
            council_id: self.council_id,
            hub_session_id: hub,
            ticket_id: self.ticket_id,
            repo_cwd: repo,
            level: self.level,
            preference: self.preference.unwrap_or(PlanningPreference::Balanced),
            prompt: self.prompt,
            participants: Vec::new(),
        };
        let (seats, resume_plan) = if let Some(id) = &req.council_id {
            let (council, plan) = Plan::load(
                store,
                id,
                &req.repo_cwd,
                req.hub_session_id.as_deref(),
                req.ticket_id.as_deref(),
            )?;
            let Some(plan) = plan else {
                // A history read needs neither the current policy nor a provider.
                return Ok(req);
            };
            if req.prompt != council.prompt
                || req.level.is_some_and(|l| l != council.level)
                || self.preference.is_some_and(|p| p != plan.preference)
                || self
                    .review_mode
                    .is_some_and(|m| Some(m) != plan.review_mode)
            {
                return Err(ambiguous());
            }
            if let Some(mut asserted) = self.seats {
                for seat in &mut asserted {
                    // A preset's last edit time and UI role are not runtime inputs.
                    seat.updated_at.clear();
                    seat.role = AgentRole::CouncilSeat;
                    seat.model.get_or_insert_with(|| "default".into());
                }
                if asserted != plan.seats {
                    return Err(ambiguous());
                }
            }
            req.level = Some(council.level);
            req.preference = plan.preference;
            req.review_mode = plan.review_mode;
            let resume_plan = match plan.frozen_seats {
                Some(frozen) => ResumeSeatPlan::Frozen(frozen),
                None => ResumeSeatPlan::Legacy,
            };
            (plan.seats, Some(resume_plan))
        } else {
            store
                .check_council_scope(
                    &req.repo_cwd,
                    req.hub_session_id.as_deref(),
                    req.ticket_id.as_deref(),
                )
                .map_err(map_store_err)?;
            let policy = store.get_review_policy().map_err(map_store_err)?;
            req.review_mode = Some(self.review_mode.unwrap_or(policy.mode));
            (self.seats.unwrap_or(policy.blind_seats), None)
        };
        let is_resume = resume_plan.is_some();
        let resolved = match resume_plan {
            Some(rp) => {
                let _guard = ResumePlanGuard::enter(rp);
                resolve(&req.repo_cwd, seats)
            }
            None => resolve(&req.repo_cwd, seats),
        };
        req.participants = match resolved {
            Ok(participants) => participants,
            Err(err) if is_resume => {
                let id = req.council_id.as_deref().unwrap();
                let reason = pause_reason(&err);
                // Do not pause a council that another task is actively running.
                let _reservation = Reservation::acquire(store, id)?;
                let current = store.council(id).map_err(map_store_err)?;
                if current.status == CouncilStatus::Running {
                    match store.update_council_status(
                        id,
                        CouncilStatus::AwaitingUser,
                        Some(vec![reason.clone()]),
                    ) {
                        Ok(_) | Err(polyclave_store::Error::ConflictError) => {}
                        Err(store_err) => return Err(map_store_err(store_err)),
                    }
                }
                return Err(Error::Refused(reason));
            }
            Err(err) => return Err(err),
        };
        Ok(req)
    }
}

struct Step {
    key: String,
    hash: String,
    payload: Option<ProposalPayload>,
}

impl Plan {
    // A stale or malformed checkpoint pauses the entire step *before* any
    // sibling can incur an additional provider call.
    fn prepare_steps(
        &self,
        council: &CouncilDto,
        labels: &[String],
        phase: &str,
        prompt: &str,
        checkpoints: &mut BTreeMap<String, CouncilCheckpoint>,
    ) -> Result<Vec<Step>> {
        self.seats
            .iter()
            .zip(labels)
            .enumerate()
            .map(|(i, (seat, label))| {
                let key = format!(
                    "{phase}:{i}:{}:{}",
                    vendor_slug(seat.vendor),
                    seat.model.as_deref().ok_or_else(ambiguous)?
                );
                let hash = fingerprint((&self.digest, &council.id, &key, label, prompt))?;
                let payload = if let Some(cp) = checkpoints.remove(&key) {
                    if cp.input_hash != hash {
                        return Err(ambiguous());
                    }
                    Some(checked_payload(cp.output)?)
                } else {
                    None
                };
                Ok(Step { key, hash, payload })
            })
            .collect()
    }

    pub(super) async fn collect(
        &self,
        store: &Store,
        mut council: CouncilDto,
        participants: &[CouncilParticipant],
    ) -> Result<(CouncilDto, Vec<String>)> {
        let labels = assign_blind_labels(&council.id, participants.len());
        let mut checkpoints = store.council_steps(&council.id).map_err(map_store_err)?;
        let mut proposals = self.prepare_steps(
            &council,
            &labels,
            "proposal",
            &council.prompt,
            &mut checkpoints,
        )?;
        let marker = checkpoints.remove(CROSS_PHASE);
        let cross = self.review_mode == Some(ReviewMode::MilestoneCrossReview);
        let mut failures = Vec::new();
        if marker.is_none() {
            if !checkpoints.is_empty() {
                return Err(ambiguous());
            }
            verify_projection(&council, &labels, &proposals, None)?;
            complete_missing(
                store,
                &council,
                participants,
                &mut proposals,
                &council.prompt,
                &mut failures,
            )
            .await?;
            for ((label, participant), step) in labels.iter().zip(participants).zip(&proposals) {
                if let Some(payload) = &step.payload {
                    council = store
                        .add_council_proposal(
                            &council.id,
                            NewProposal {
                                label: label.clone(),
                                vendor: participant.vendor,
                                model: participant.model.clone(),
                                payload: payload.clone(),
                                input_hash: step.hash.clone(),
                            },
                        )
                        .map_err(map_store_err)?;
                }
            }
            if council.proposals.is_empty() || !cross {
                return Ok((council, failures));
            }
        } else if !cross || council.proposals.is_empty() {
            return Err(ambiguous());
        }

        // Cross-review may already have updated the public projection. Rebuild
        // the anonymized input from the original, immutable proposal receipts,
        // never from a previous critique. Failed seats stay failed in round 1.
        let originals: Vec<_> = labels
            .iter()
            .zip(&proposals)
            .filter_map(|(label, s)| s.payload.as_ref().map(|payload| (label, payload)))
            .collect();
        let prompt = cross_prompt(&council.prompt, &originals, participants)?;
        if let Some(cp) = &marker {
            failures = serde_json::from_value(cp.output.clone()).map_err(|_| ambiguous())?;
        }
        if originals.len() + failures.len() != labels.len()
            || originals.len() != council.proposals.len()
        {
            return Err(ambiguous());
        }
        let phase_hash = fingerprint((
            &self.digest,
            &council.id,
            CROSS_PHASE,
            &originals,
            &prompt,
            &failures,
        ))?;
        if let Some(cp) = marker {
            if cp.input_hash != phase_hash {
                return Err(ambiguous());
            }
        } else {
            store
                .record_council_checkpoint(
                    &council.id,
                    CROSS_PHASE,
                    &phase_hash,
                    serde_json::to_value(&failures).map_err(|_| Error::Store)?,
                )
                .map_err(map_store_err)?;
        }
        let mut reviews =
            self.prepare_steps(&council, &labels, "cross_review", &prompt, &mut checkpoints)?;
        if !checkpoints.is_empty() {
            return Err(ambiguous());
        }
        verify_projection(&council, &labels, &proposals, Some(&reviews))?;
        complete_missing(
            store,
            &council,
            participants,
            &mut reviews,
            &prompt,
            &mut failures,
        )
        .await?;
        let critiques: Vec<_> = labels
            .into_iter()
            .zip(reviews)
            .filter_map(|(label, step)| {
                step.payload.map(|payload| CouncilProposalDto {
                    label,
                    payload,
                    vendor: None,
                    model: None,
                })
            })
            .collect();
        failures.extend(
            evaluate_escalations(council.level, &critiques)
                .into_iter()
                .map(|r| format!("cross-review: {r}")),
        );
        if !critiques.is_empty() {
            let updates = critiques
                .into_iter()
                .map(|c| {
                    Ok((
                        c.label,
                        serde_json::to_string(&c.payload).map_err(|_| Error::Store)?,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            store
                .update_council_proposal_payloads(&council.id, updates)
                .map_err(map_store_err)?;
            council = store.council(&council.id).map_err(map_store_err)?;
        }
        Ok((council, failures))
    }
}

fn checked_payload(value: Value) -> Result<ProposalPayload> {
    let p: ProposalPayload = serde_json::from_value(value).map_err(|_| ambiguous())?;
    if p.summary.trim().is_empty() || p.approach.trim().is_empty() {
        return Err(ambiguous());
    }
    Ok(p)
}

fn verify_projection(
    council: &CouncilDto,
    labels: &[String],
    proposals: &[Step],
    reviews: Option<&[Step]>,
) -> Result<()> {
    for proposal in &council.proposals {
        let i = labels
            .iter()
            .position(|s| *s == proposal.label)
            .ok_or_else(ambiguous)?;
        let original = proposals[i].payload.as_ref().ok_or_else(ambiguous)?;
        if original != &proposal.payload
            && reviews.and_then(|r| r[i].payload.as_ref()) != Some(&proposal.payload)
        {
            return Err(ambiguous());
        }
    }
    Ok(())
}

async fn complete_missing(
    store: &Store,
    council: &CouncilDto,
    participants: &[CouncilParticipant],
    steps: &mut [Step],
    prompt: &str,
    failures: &mut Vec<String>,
) -> Result<()> {
    let results = join_all(
        steps
            .iter_mut()
            .zip(participants)
            .map(|(step, seat)| async move {
                if step.payload.is_some() {
                    return Ok(None);
                }
                let payload =
                    match run_isolated_participant(seat, &council.repo_cwd, council.level, prompt)
                        .await
                    {
                        Ok(payload) => payload,
                        Err(err) => return Ok(Some(err)),
                    };
                let stored = store
                    .record_council_checkpoint(
                        &council.id,
                        &step.key,
                        &step.hash,
                        serde_json::to_value(payload).map_err(|_| Error::Store)?,
                    )
                    .map_err(map_store_err)?;
                step.payload = Some(checked_payload(stored)?);
                Ok::<_, Error>(None)
            }),
    )
    .await;
    for result in results {
        failures.extend(result?);
    }
    Ok(())
}

fn cross_prompt(
    prompt: &str,
    originals: &[(&String, &ProposalPayload)],
    participants: &[CouncilParticipant],
) -> Result<String> {
    let mut summary = originals
        .iter()
        .map(|(label, payload)| {
            let json = serde_json::to_string(payload).map_err(|_| Error::Store)?;
            Ok(format!("{label}: {json}"))
        })
        .collect::<Result<Vec<_>>>()?
        .join("\n");
    for participant in participants {
        for name in [vendor_slug(participant.vendor), participant.model.as_str()] {
            if !name.is_empty() {
                summary = crate::pr_gate::redact_case_insensitive(&summary, name);
            }
        }
    }
    Ok(format!(
        "Original task:\n{prompt}\n\nCross-critique these anonymized proposals and return your revised proposal.\n{summary}"
    ))
}
