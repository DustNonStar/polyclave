//! HTTP entry points of the Stage 2 engines. Every route needs the project's
//! owner.
//!
//! The retrospective writes to the memory ledger, and the `/stage/*` routes write
//! the stage authorization that every Run admission reads. Nothing else writes:
//! the budget guard, the notepad and the outbox travel in the request and the
//! changed copy in the reply, and the caller keeps them. No route starts a Run, a
//! model or a notification.
use super::{
    http::{absolute_repo_cwd, map_hub_err, require_project_owner, run_blocking},
    Hub,
};
use crate::routes::{HttpError, Reply};
use axum::{
    extract::{rejection::JsonRejection, Extension, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use polyclave_hub::{
    notify::{
        manager_acceptance::{
            AcceptanceEnv, AcceptanceError, AcceptanceEvidenceKind, AcceptancePlan,
            AcceptanceSession, ApprovedDecision, AvailableEnvironments, CriterionStatus,
            EvidenceResult, NotificationOutbox, NotificationPriority, Observation,
            VerificationRefusal,
        },
        NotificationMetadata,
    },
    provider::memory_brief::{
        build_role_memory_brief_from_store, BriefRequest, BriefRole, TaskTargets,
        DEFAULT_BRIEF_BYTES, DEFAULT_MAX_SUPPLEMENTS,
    },
    stage_report::{build_stage_report, render_stage_report_markdown, StageReportInput},
    stage_review::{
        plan_stage_review, select_stage_reviewer, MilestoneReview, ReviewerCandidate, StageHub,
        StageMaterial, StageParticipation, StageReviewError,
    },
    triage::workflows::{
        rebuild_threadless_brief, select_workflow, HubDeltaEvent, HubNotepad, WakeCoalescer,
        WakeEvent, WorkflowRequest,
    },
    usage::stage_budget::{Admission, DispatchGuard, DispatchRequest, StageBudgetError},
};
use polyclave_proto::{MemoryKind, MemoryScope};
use polyclave_store::{
    memory_digest, StageDispatchState, StageRetroCandidate, StageRetroCategory, StageRetroIntake,
    StageRetroOutcome, StageRetroReview, Store,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Device = Option<Extension<crate::auth::AuthenticatedDeviceId>>;
type Body<T> = Result<Json<T>, JsonRejection>;

pub(super) fn router() -> Router<Hub> {
    Router::new()
        .route("/retrospective", post(retrospective))
        .route("/stage-review/plan", post(plan_review))
        .route("/budget/admit", post(admit_budget))
        .route("/memory-brief", post(memory_brief))
        .route("/stage-report", post(stage_report))
        .route("/workflow-select", post(workflow_select))
        .route("/notepad/recover", post(recover_notepad))
        .route("/manager-acceptance/verify", post(verify_acceptance))
        .route("/stage/authorize", post(authorize_stage))
        .route("/stage/state", post(stage_state))
        .route("/stage/endpoint", post(reach_stage_endpoint))
        .route("/stage/pause", post(pause_stage))
        .route("/stage/resume", post(resume_stage))
        .route("/stage/revoke", post(revoke_stage))
        .route("/stage/correct", post(correct_stage_outcome))
}

fn invalid(message: impl Into<String>) -> HttpError {
    HttpError(StatusCode::BAD_REQUEST, "invalid_request", message.into())
}

fn conflict(code: &'static str, message: impl ToString) -> HttpError {
    HttpError(StatusCode::CONFLICT, code, message.to_string())
}

/// The owner check comes first, so nobody else learns whether a body is valid.
fn owner_body<T>(device: Device, body: Body<T>) -> Result<T, HttpError> {
    require_project_owner(device)?;
    body.map(|Json(body)| body)
        .map_err(|rejection| invalid(rejection.body_text()))
}

/// A refusal with the usual `code` and `message`, plus the facts behind it.
fn refusal(code: &'static str, message: &str, mut facts: Value) -> Response {
    facts["code"] = json!(code);
    facts["message"] = json!(message);
    (StatusCode::CONFLICT, Json(facts)).into_response()
}

// ---------------------------------------------------------------------------
// D15 retrospective

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RetroCategory {
    Engineering,
    Review,
    Scheduling,
    Direction,
    Permission,
    MandatoryGate,
}

impl From<RetroCategory> for StageRetroCategory {
    fn from(category: RetroCategory) -> Self {
        match category {
            RetroCategory::Engineering => Self::Engineering,
            RetroCategory::Review => Self::Review,
            RetroCategory::Scheduling => Self::Scheduling,
            RetroCategory::Direction => Self::Direction,
            RetroCategory::Permission => Self::Permission,
            RetroCategory::MandatoryGate => Self::MandatoryGate,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetroReviewBody {
    /// Session of the stored `review_only` Run that approved the lesson.
    reviewer_session_id: String,
    content_digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetrospectiveBody {
    repo_cwd: String,
    source_event_key: String,
    source_run_id: Option<String>,
    author_session_id: String,
    scope: MemoryScope,
    kind: MemoryKind,
    category: RetroCategory,
    #[serde(default)]
    protected: bool,
    topic_key: String,
    applies_when: Option<String>,
    title: String,
    content: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    evidence_refs: Vec<String>,
    review: Option<RetroReviewBody>,
}

/// Files one lesson. A lesson that contradicts another one is kept as a
/// candidate and answered with 409 and the decision.
///
/// The identities in the body prove nothing. A replay promotes the lesson only if
/// the ledger holds an accepted `review_only` Run by another session whose report
/// approves and has the line `LESSON-DIGEST: <content_digest>`, `source_run_id`
/// names a Run the author took part in, and every evidence reference resolves
/// (`run:<id>`, `run:<id>/check:<check id>` or `report:<run id>`).
async fn retrospective(
    State(hub): State<Hub>,
    device: Device,
    body: Body<RetrospectiveBody>,
) -> Result<Response, HttpError> {
    let body = owner_body(device, body)?;
    let repo_cwd = absolute_repo_cwd(&body.repo_cwd)?;
    let candidate = StageRetroCandidate {
        source_event_key: body.source_event_key,
        source_run_id: body.source_run_id,
        author_session_id: body.author_session_id,
        scope: body.scope,
        kind: body.kind,
        category: body.category.into(),
        protected: body.protected,
        topic_key: body.topic_key,
        applies_when: body.applies_when,
        title: body.title,
        content: body.content,
        tags: body.tags,
        evidence_refs: body.evidence_refs,
        review: body.review.map(|review| StageRetroReview {
            reviewer_session_id: review.reviewer_session_id,
            content_digest: review.content_digest,
        }),
    };
    let (decision, digest) = run_blocking(move || {
        let decision = hub.store.curate_stage_retrospective(&repo_cwd, candidate)?;
        let digest = memory_digest(&decision.item)?;
        Ok((decision, digest))
    })
    .await?;
    let intake = match decision.intake {
        StageRetroIntake::Created => "created",
        StageRetroIntake::Replayed => "replayed",
        StageRetroIntake::Merged => "merged",
    };
    let (outcome, conflicts_with) = match decision.outcome {
        StageRetroOutcome::Promoted => ("promoted", None),
        StageRetroOutcome::NeedsReview => ("needs_review", None),
        StageRetroOutcome::AwaitingUser => ("awaiting_user", None),
        StageRetroOutcome::Conflict { with } => ("conflict", Some(with)),
        StageRetroOutcome::AlreadyDecided => ("already_decided", None),
    };
    let reply = json!({
        "item": decision.item,
        "intake": intake,
        "outcome": outcome,
        "conflicts_with": conflicts_with,
        "content_digest": digest,
    });
    Ok(if conflicts_with.is_some() {
        refusal(
            "memory_conflict",
            "The lesson contradicts another one on this topic; it stays a candidate",
            reply,
        )
    } else {
        Json(reply).into_response()
    })
}

// ---------------------------------------------------------------------------
// D28 §8 stage review

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanReviewBody {
    hub: StageHub,
    requested_model: String,
    roster: Vec<ReviewerCandidate>,
    participation: Vec<StageParticipation>,
    material: StageMaterial,
    milestone: Option<MilestoneReview>,
}

fn review_error(err: StageReviewError) -> HttpError {
    match err {
        StageReviewError::InvalidInput(_) | StageReviewError::UnknownModelIdentity(_) => {
            invalid(err.to_string())
        }
        StageReviewError::RequestedModelUnavailable { .. } => conflict("model_unavailable", err),
        _ => conflict("conflict", err),
    }
}

/// `milestone` holds other opinions: the host must not show it to the reviewer
/// before the verdicts on `blind_initial` are saved.
async fn plan_review(device: Device, body: Body<PlanReviewBody>) -> Reply {
    let body = owner_body(device, body)?;
    let seat = select_stage_reviewer(
        &body.hub,
        &body.requested_model,
        &body.roster,
        &body.participation,
    )
    .map_err(review_error)?;
    let checklist = body.material.checklist.clone();
    let plan = plan_stage_review(body.material, body.milestone.as_ref()).map_err(review_error)?;
    let blind_items: Vec<_> = checklist
        .into_iter()
        .filter(|item| plan.scheduled_items().contains(&item.id))
        .collect();
    Ok(Json(json!({
        "seat": seat,
        "needs_stage_reviewer": plan.needs_stage_reviewer(),
        "blind_initial": {
            "required": plan.needs_stage_reviewer(),
            "checklist": blind_items,
        },
        "milestone": {
            "scope_mismatch": plan.milestone_scope_mismatch(),
            "covered_reviews": plan.covered_reviews(),
        },
    })))
}

// ---------------------------------------------------------------------------
// D19 / D50 budget

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdmitBody {
    guard: DispatchGuard,
    dispatch: DispatchRequest,
}

fn budget_error(err: StageBudgetError) -> HttpError {
    use StageBudgetError as E;
    let code = match err {
        E::Blank(_) | E::InvalidBucket { .. } => return invalid(err.to_string()),
        E::Paused(_) => "paused",
        E::Revoked => "revoked",
        E::StageEndpointReached => "stage_endpoint_reached",
        E::EpochMismatch { .. } => "stale_epoch",
        E::BudgetExhausted { .. } => "budget_exhausted",
        _ => "conflict",
    };
    conflict(code, err)
}

/// Checks a dispatch against the guard the caller holds. This reserves nothing
/// in the daemon: the caller must save the returned guard before it launches.
async fn admit_budget(device: Device, body: Body<AdmitBody>) -> Reply {
    let AdmitBody {
        mut guard,
        dispatch,
    } = owner_body(device, body)?;
    if guard.ledger().stage_id() != guard.authorization().stage_id() {
        return Err(invalid(
            "the guard's ledger and authorization name different stages",
        ));
    }
    let admission = match guard.admit_dispatch(dispatch).map_err(budget_error)? {
        Admission::Admitted => "admitted",
        Admission::Replayed => "replayed",
    };
    Ok(Json(json!({
        "admission": admission,
        "pause_state": guard.pause_state(),
        "guard": guard,
    })))
}

// ---------------------------------------------------------------------------
// D50 stage control: the state in SQLite that `RunManager` admits Runs under

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorizeStageBody {
    repo_cwd: String,
    stage_id: String,
    auth_epoch: u64,
    planned_tasks: u32,
    tickets: Vec<String>,
    cleanup_ticket: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StageStateBody {
    repo_cwd: String,
}

/// The stage and epoch the caller saw. Any other one in force is a 409.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReachEndpointBody {
    repo_cwd: String,
    stage_id: String,
    auth_epoch: u64,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PauseKind {
    User,
    Fault,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PauseStageBody {
    repo_cwd: String,
    stage_id: String,
    auth_epoch: u64,
    kind: PauseKind,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResumeStageBody {
    repo_cwd: String,
    stage_id: String,
    auth_epoch: u64,
    kind: PauseKind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeStageBody {
    repo_cwd: String,
    stage_id: String,
    auth_epoch: u64,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CorrectStageBody {
    /// Repeating an ID with the same facts changes nothing.
    correction_id: String,
    run_id: String,
    attempt_no: u32,
    new_outcome: String,
    reason: String,
}

/// Who the audit names. Only authentication knows it, so no body can claim it.
fn stage_actor(device: &Device) -> String {
    match device {
        Some(Extension(device)) => format!("device:{}", device.0.device.id),
        None => "local_client".into(),
    }
}

fn required(name: &str, value: &str) -> Result<(), HttpError> {
    if value.trim().is_empty() {
        return Err(invalid(format!("{name} must not be blank")));
    }
    Ok(())
}

/// Runs one write on the project's stage and replies with the persisted state.
async fn change_stage(
    hub: Hub,
    repo_cwd: &str,
    stage_id: &str,
    write: impl FnOnce(&Store, &str) -> polyclave_store::Result<StageDispatchState> + Send + 'static,
) -> Reply {
    let repo_cwd = absolute_repo_cwd(repo_cwd)?;
    required("stage_id", stage_id)?;
    let state = run_blocking(move || Ok(write(&hub.store, &repo_cwd)?)).await?;
    Ok(Json(json!(state)))
}

/// Puts the project in stage mode, or renews its stage under a newer epoch.
async fn authorize_stage(
    State(hub): State<Hub>,
    device: Device,
    body: Body<AuthorizeStageBody>,
) -> Reply {
    let actor = stage_actor(&device);
    let body = owner_body(device, body)?;
    // Either would persist an authorization that can never admit planned work.
    if body.planned_tasks == 0 {
        return Err(invalid("planned_tasks must be at least 1"));
    }
    if body.tickets.is_empty() {
        return Err(invalid("tickets must name at least one ticket"));
    }
    let (repo_cwd, stage_id) = (body.repo_cwd.clone(), body.stage_id.clone());
    change_stage(hub, &repo_cwd, &stage_id, move |store, repo| {
        store.authorize_stage(
            repo,
            &body.stage_id,
            body.auth_epoch,
            body.planned_tasks,
            &body.tickets,
            body.cleanup_ticket.as_deref(),
            &actor,
        )
    })
    .await
}

/// `null` when the project is not in stage mode.
async fn stage_state(State(hub): State<Hub>, device: Device, body: Body<StageStateBody>) -> Reply {
    let body = owner_body(device, body)?;
    let repo_cwd = absolute_repo_cwd(&body.repo_cwd)?;
    let state = run_blocking(move || Ok(hub.store.stage_dispatch_state(&repo_cwd)?)).await?;
    Ok(Json(json!(state)))
}

async fn reach_stage_endpoint(
    State(hub): State<Hub>,
    device: Device,
    body: Body<ReachEndpointBody>,
) -> Reply {
    let actor = stage_actor(&device);
    let body = owner_body(device, body)?;
    let (repo_cwd, stage_id) = (body.repo_cwd.clone(), body.stage_id.clone());
    change_stage(hub, &repo_cwd, &stage_id, move |store, repo| {
        store.reach_stage_endpoint(repo, &body.stage_id, body.auth_epoch, &actor)
    })
    .await
}

async fn pause_stage(State(hub): State<Hub>, device: Device, body: Body<PauseStageBody>) -> Reply {
    let actor = stage_actor(&device);
    let body = owner_body(device, body)?;
    required("reason", &body.reason)?;
    let (repo_cwd, stage_id) = (body.repo_cwd.clone(), body.stage_id.clone());
    change_stage(hub, &repo_cwd, &stage_id, move |store, repo| {
        let (stage, epoch) = (&body.stage_id, body.auth_epoch);
        match body.kind {
            PauseKind::User => store.pause_stage_for_user(repo, stage, epoch, &body.reason, &actor),
            PauseKind::Fault => {
                store.pause_stage_for_fault(repo, stage, epoch, &body.reason, &actor)
            }
        }
    })
    .await
}

/// Lifts one kind of pause. The other kind stays.
async fn resume_stage(
    State(hub): State<Hub>,
    device: Device,
    body: Body<ResumeStageBody>,
) -> Reply {
    let actor = stage_actor(&device);
    let body = owner_body(device, body)?;
    let (repo_cwd, stage_id) = (body.repo_cwd.clone(), body.stage_id.clone());
    change_stage(hub, &repo_cwd, &stage_id, move |store, repo| {
        let (stage, epoch) = (&body.stage_id, body.auth_epoch);
        match body.kind {
            PauseKind::User => store.resume_stage_user(repo, stage, epoch, &actor),
            PauseKind::Fault => store.resume_stage_fault(repo, stage, epoch, &actor),
        }
    })
    .await
}

async fn revoke_stage(
    State(hub): State<Hub>,
    device: Device,
    body: Body<RevokeStageBody>,
) -> Reply {
    let actor = stage_actor(&device);
    let body = owner_body(device, body)?;
    required("reason", &body.reason)?;
    let (repo_cwd, stage_id) = (body.repo_cwd.clone(), body.stage_id.clone());
    change_stage(hub, &repo_cwd, &stage_id, move |store, repo| {
        store.revoke_stage(repo, &body.stage_id, body.auth_epoch, &body.reason, &actor)
    })
    .await
}

/// Moves the charge of a Run without a result to the infrastructure account. The
/// reply is the state of the Run's project, which this may have paused.
async fn correct_stage_outcome(
    State(hub): State<Hub>,
    device: Device,
    body: Body<CorrectStageBody>,
) -> Reply {
    let actor = stage_actor(&device);
    let body = owner_body(device, body)?;
    required("run_id", &body.run_id)?;
    let state = run_blocking(move || {
        let run = hub.runs.get(&body.run_id)?;
        hub.store.correct_stage_outcome(
            &body.correction_id,
            &body.run_id,
            body.attempt_no,
            &body.new_outcome,
            &body.reason,
            &actor,
        )?;
        Ok(hub.store.stage_dispatch_state(&run.repo_cwd)?)
    })
    .await?;
    Ok(Json(json!(state)))
}

// ---------------------------------------------------------------------------
// D16 memory brief

fn default_brief_bytes() -> usize {
    DEFAULT_BRIEF_BYTES
}

fn default_max_supplements() -> usize {
    DEFAULT_MAX_SUPPLEMENTS
}

/// Interfaces of other repositories and private notes need an authorization the
/// daemon does not record yet, so a request cannot name them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemoryBriefBody {
    repo_cwd: String,
    role: BriefRole,
    task_id: String,
    #[serde(default)]
    targets: TaskTargets,
    #[serde(default)]
    subject_run_ids: Vec<String>,
    candidate_sha: Option<String>,
    baseline_sha: Option<String>,
    #[serde(default = "default_brief_bytes")]
    byte_budget: usize,
    #[serde(default = "default_max_supplements")]
    max_supplements: usize,
}

/// The path under which the project is registered. An unknown project must not
/// look like one without conventions.
fn registered_project(store: &Store, repo_cwd: String) -> Result<String, HttpError> {
    let canonical = polyclave_os::canonical_real_path(Path::new(&repo_cwd))
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned));
    for path in std::iter::once(repo_cwd).chain(canonical) {
        let known = store.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE role='hub' AND repo_cwd=?1)",
                [&path],
                |row| row.get::<_, bool>(0),
            )?)
        })?;
        if known {
            return Ok(path);
        }
    }
    Err(HttpError(
        StatusCode::NOT_FOUND,
        "not_found",
        "repo_cwd is not a registered project",
    ))
}

/// Only `text` may reach the model. The other fields are the host's accounts,
/// and for a blind reviewer even the exclusions say too much.
async fn memory_brief(
    State(hub): State<Hub>,
    device: Device,
    body: Body<MemoryBriefBody>,
) -> Reply {
    let body = owner_body(device, body)?;
    let repo_cwd = absolute_repo_cwd(&body.repo_cwd)?;
    if body.task_id.trim().is_empty() {
        return Err(invalid("task_id must not be empty"));
    }
    let brief = run_blocking(move || {
        let repo_cwd = registered_project(&hub.store, repo_cwd)?;
        let request = BriefRequest {
            subject_run_ids: body.subject_run_ids,
            candidate_sha: body.candidate_sha,
            baseline_sha: body.baseline_sha,
            byte_budget: body.byte_budget,
            max_supplements: body.max_supplements,
            ..BriefRequest::new(body.role, repo_cwd, body.task_id, body.targets)
        };
        build_role_memory_brief_from_store(&hub.store, &request).map_err(|err| match err {
            polyclave_hub::Error::Limit => invalid("byte_budget is too small"),
            other => map_hub_err(other),
        })
    })
    .await?;
    Ok(Json(json!(brief)))
}

// ---------------------------------------------------------------------------
// M14 stage report

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StageReportBody {
    input: StageReportInput,
}

async fn stage_report(device: Device, body: Body<StageReportBody>) -> Reply {
    let body = owner_body(device, body)?;
    let report = build_stage_report(&body.input).map_err(map_hub_err)?;
    let markdown = render_stage_report_markdown(&report);
    Ok(Json(json!({"report": report, "markdown": markdown})))
}

// ---------------------------------------------------------------------------
// D39 workflows

/// Never refuses: a workflow that is too light is upgraded, and a waived gate
/// stays mandatory and is listed.
async fn workflow_select(device: Device, body: Body<WorkflowRequest>) -> Reply {
    let request = owner_body(device, body)?;
    let selection = select_workflow(&request);
    Ok(Json(json!({
        "requires_design_review": selection.requires_design_review(),
        "mandatory_gates": selection.risk().mandatory_gates(),
        "selection": selection,
    })))
}

// ---------------------------------------------------------------------------
// D46 notepad recovery

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoverNotepadBody {
    project_brief: String,
    notepad: HubNotepad,
    max_bytes: usize,
    #[serde(default)]
    events: Vec<HubDeltaEvent>,
    /// Wakes that were not acknowledged before the thread was lost.
    #[serde(default)]
    wake_events: Vec<WakeEvent>,
}

/// A stored notepad skips the checks of [`HubNotepad::record`]. Repeat them, so
/// that two versions of one decision are never both recovered as confirmed.
fn check_notepad(notepad: &HubNotepad) -> Result<(), HttpError> {
    let mut replay = HubNotepad::default();
    for entry in notepad.entries() {
        replay.record(entry.clone()).map_err(map_hub_err)?;
    }
    if replay.entries().len() != notepad.entries().len() {
        return Err(conflict("conflict", "the notepad repeats an entry"));
    }
    Ok(())
}

async fn recover_notepad(device: Device, body: Body<RecoverNotepadBody>) -> Reply {
    let RecoverNotepadBody {
        project_brief,
        mut notepad,
        max_bytes,
        events,
        wake_events,
    } = owner_body(device, body)?;
    check_notepad(&notepad)?;
    let compaction = notepad.compact_notepad(max_bytes);
    let brief = rebuild_threadless_brief(&project_brief, &notepad, &events);

    // Recovery waits for nothing: flush at once what a window would hold back.
    let now = Instant::now();
    let mut coalescer = WakeCoalescer::new(Duration::ZERO);
    let immediate: Vec<_> = wake_events
        .into_iter()
        .filter_map(|event| coalescer.offer(event, now))
        .collect();
    Ok(Json(json!({
        "notepad": notepad,
        "compaction": compaction,
        "brief": brief,
        "wakes": {"immediate": immediate, "coalesced": coalescer.flush_all()},
    })))
}

// ---------------------------------------------------------------------------
// D34 / M12 Manager acceptance

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadyEnvironment {
    environment: AcceptanceEnv,
    devices: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservationBody {
    criterion_id: String,
    kind: AcceptanceEvidenceKind,
    observed_candidate_sha: String,
    result: EvidenceResult,
    evidence_ref: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyAcceptanceBody {
    session_id: String,
    plan: AcceptancePlan,
    decision: ApprovedDecision,
    current_candidate_sha: String,
    available_environments: Vec<ReadyEnvironment>,
    observations: Vec<ObservationBody>,
    /// When given, the reply holds it with the result queued exactly once.
    outbox: Option<NotificationOutbox>,
}

fn acceptance_error(err: AcceptanceError) -> HttpError {
    use VerificationRefusal as R;
    let code = match &err {
        AcceptanceError::Invalid(_) => return invalid(err.to_string()),
        AcceptanceError::Environment(_) => "environment_unavailable",
        AcceptanceError::Refused(R::StaleCandidate { .. }) => "stale_candidate",
        AcceptanceError::Refused(R::SupersededDecision { .. } | R::DecisionMismatch { .. }) => {
            "stale_decision"
        }
        AcceptanceError::Refused(_) | AcceptanceError::Ended(_) => "conflict",
    };
    conflict(code, err)
}

/// Judges reported observations. The daemon did not make them itself, and a
/// satisfied result still leaves independent review and CI to pass. Anything
/// short of satisfied is a 409 that carries the coverage.
async fn verify_acceptance(
    device: Device,
    body: Body<VerifyAcceptanceBody>,
) -> Result<Response, HttpError> {
    let body = owner_body(device, body)?;
    let mut available = AvailableEnvironments::new();
    for ready in body.available_environments {
        available
            .entry(ready.environment)
            .or_default()
            .extend(ready.devices);
    }
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    // The session lives within this request and grants no permission. It binds
    // each observation to the plan, and `complete` runs `verify_against_decision`.
    let mut session = AcceptanceSession::start(
        body.session_id,
        body.plan,
        &body.decision,
        &body.current_candidate_sha,
        &available,
        now_ms,
        now_ms + 1,
    )
    .map_err(acceptance_error)?;
    for observation in body.observations {
        let observation = Observation {
            criterion_id: observation.criterion_id,
            kind: observation.kind,
            observed_candidate_sha: observation.observed_candidate_sha,
            result: observation.result,
            evidence_ref: observation.evidence_ref,
        };
        session
            .record_evidence(observation, now_ms)
            .map_err(acceptance_error)?;
    }
    let verification = session
        .complete(&body.decision, &body.current_candidate_sha, now_ms)
        .map_err(acceptance_error)?;
    if !verification.satisfied {
        let synthetic_only = verification
            .coverage
            .iter()
            .filter(|c| c.required && !matches!(c.status, CriterionStatus::Satisfied { .. }))
            .all(|c| matches!(c.status, CriterionStatus::SyntheticOnly { .. }));
        let (code, message) = if synthetic_only {
            (
                "synthetic_only_evidence",
                "A required criterion has only simulated evidence",
            )
        } else {
            (
                "acceptance_unsatisfied",
                "A required criterion is not satisfied",
            )
        };
        let facts = json!({"verification": verification});
        return Ok(refusal(code, message, facts));
    }

    let mut outbox = body.outbox;
    if let Some(outbox) = &mut outbox {
        let key = format!(
            "manager_acceptance:{}:{}:{}",
            verification.decision_id, verification.decision_version, verification.candidate_sha
        );
        let metadata = NotificationMetadata::sanitized(
            "manager_acceptance",
            verification.decision_id.as_str(),
            "Manager acceptance satisfied",
            1,
        );
        outbox
            .enqueue(key, NotificationPriority::Normal, metadata)
            .map_err(|err| conflict("conflict", err))?;
    }
    let pending = outbox
        .as_ref()
        .map(NotificationOutbox::pending_for_redelivery);
    Ok(Json(json!({
        "verification": verification,
        "environment": session.environment(),
        "revocation": session.revocation(),
        "pending_notifications": pending,
        "outbox": outbox,
    }))
    .into_response())
}
