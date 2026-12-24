use super::*;
use crate::routes::{HttpError, Reply};
use polyclave_hub::{
    council::{start_council as run_start_council, CouncilOptions},
    evolution::{
        build_redacted_community_draft, local_skill_statuses, sync_skill_to_isolated_homes,
    },
    notify::{
        notification_channel_kind_str, test_notification_channels, validate_notification_channel,
        validate_private_endpoint, HttpPrivateNotifier,
    },
    pr_gate::{
        preflight_saved_seats, resume_all as pr_gate_resume_all, ReviewerSpec,
        StageCombinationError,
    },
    stage_delivery::{DeliveryTarget, StageTicketCandidate},
};
use polyclave_proto::{
    ClientKind, CouncilLevel, EvolutionStatus, MeshNodeStatus, NotificationChannelStatusDto,
    PlanningPreference, ReasoningEffort, ReviewMode, RolePresetDto, Vendor,
};
use polyclave_store::mesh_limits::MeshAdmissionSnapshot;
use polyclave_store::stage3::{NewMeshNode, NewNotificationChannel};
use polyclave_store::stage4::{NewLocalSkill, SkillChange};
use polyclave_store::{memory_digest, MemoryApproval};

pub(super) async fn mcp(
    State(hub): State<Hub>,
    headers: HeaderMap,
    Json(input): Json<Value>,
) -> Response {
    if headers.contains_key("origin") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(secret) = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::to_owned)
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (store, host) = (hub.store.clone(), hub.host.clone());
    let Ok(Ok(Some(((turn, session, role, repo), input)))) = spawn_blocking(move || {
        let scope = store.hub_tool_scope(&secret, &host)?;
        Ok::<_, polyclave_store::Error>(
            scope
                .filter(|(turn, ..)| {
                    !polyclave_adapters::output::contains_secret(&input, &[&secret])
                        && store.turn_output_allowed(*turn, &input).unwrap_or(false)
                })
                .map(|scope| (scope, input)),
        )
    })
    .await
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    handle_mcp_scoped(&hub, turn, &session, &role, &repo, input).await
}

pub(super) async fn handle_mcp_scoped(
    hub: &Hub,
    turn: i64,
    session: &str,
    role: &str,
    repo: &str,
    input: Value,
) -> Response {
    let Ok(grant) = hub.checked_host_grant(role) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    hub.store.record_hub_mcp_activity(turn);
    let id = input.get("id").cloned().unwrap_or(Value::Null);
    if input.get("id").is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let result = match input["method"].as_str() {
        Some("initialize") => {
            json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"polyclave-hub","version":"0.1.0"}})
        }
        Some("tools/list") => json!({"tools": grant.tools_cloned()}),
        Some("tools/call") => {
            let Some(name) = input["params"]["name"].as_str().map(str::to_owned) else {
                return StatusCode::BAD_REQUEST.into_response();
            };
            let args = input["params"]["arguments"].clone();
            let scope = ToolScope::new(turn, session, grant.role().as_str(), repo);
            match hub.call_tool(&scope, &name, args).await {
                Ok(v) => {
                    json!({"content":[{"type":"text","text":v.to_string()}],"isError":false})
                }
                Err(err @ (Error::ReviewerVendor(_) | Error::Refused(_))) => {
                    json!({"content":[{"type":"text","text":err.to_string()}],"isError":true})
                }
                Err(_) => {
                    json!({"content":[{"type":"text","text":"Tool request refused"}],"isError":true})
                }
            }
        }
        Some("ping") => json!({}),
        _ => {
            return Json(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method"}}),
            )
            .into_response()
        }
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}

#[cfg(test)]
#[tokio::test]
async fn r31_hub_mcp_uses_its_own_launch_filter_before_tool_calls() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let (_dir, hub, _rx) = super::tests::test_hub().await;
    hub.store
        .hub_enqueue("hub", "redaction", "fixture")
        .unwrap();
    let turn = hub
        .store
        .hub_claim("hub", "fixture-host", &hub.boot)
        .unwrap()
        .unwrap();
    let guard = hub
        .store
        .guard_turn_output(turn.id, |v| {
            !polyclave_adapters::output::contains_secret(v, &["fixture-credential"])
        })
        .unwrap();
    hub.store
        .hub_authorize(turn.id, Some((42, "fake".into())))
        .unwrap();
    let app = Router::new()
        .route("/mcp", post(mcp))
        .with_state(hub.clone());
    for (text, status) in [
        ("fixture-credential", StatusCode::UNAUTHORIZED),
        (turn.turn_credential(), StatusCode::UNAUTHORIZED),
        ("hello.txt", StatusCode::OK),
    ] {
        let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"read_repo_file","arguments":{"rel_path":text}}});
        let req = Request::post("/mcp")
            .header(
                "authorization",
                format!("Bearer {}", turn.turn_credential()),
            )
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), status);
    }
    drop(guard);
    hub.close().await;
}

pub fn router(hub: Hub) -> Router {
    Router::new()
        .route(
            "/settings/codex-service-tier",
            axum::routing::get(codex_service_tier).put(save_codex_service_tier),
        )
        .route(
            "/settings/stall-limit",
            axum::routing::get(stall_limit_setting).put(save_stall_limit_setting),
        )
        .route(
            "/settings/role-presets",
            axum::routing::get(role_presets).put(save_role_preset),
        )
        .route(
            "/settings/review-policy",
            axum::routing::get(review_policy).put(save_review_policy),
        )
        .route("/settings/scm-accounts", axum::routing::get(scm_accounts))
        .route(
            "/settings/repo-scm",
            axum::routing::get(repo_scm_settings).put(save_repo_scm_setting),
        )
        .route(
            "/settings/hidden-projects",
            axum::routing::get(hidden_projects).put(save_hidden_project),
        )
        .route(
            "/projects/control-mode",
            axum::routing::get(get_project_control_mode).post(set_project_control_mode),
        )
        .route(
            "/projects/checks",
            axum::routing::get(get_project_checks).put(set_project_checks),
        )
        .route(
            "/projects/checks/suggest",
            axum::routing::get(suggest_project_checks),
        )
        .route(
            "/controller/wait",
            axum::routing::get(super::lead_wait::wait),
        )
        .route("/controller/ack", post(super::lead_wait::ack))
        .route("/settings/projects/delete", post(delete_project))
        .route(
            "/settings/repo-scm/apply-protection",
            post(apply_branch_protection),
        )
        .route(
            "/profiles/{id}/credential-binding",
            axum::routing::get(binding),
        )
        .route("/tickets", axum::routing::get(tickets))
        .route("/tickets/{id}/extend", post(extend_ticket))
        .route("/tickets/{id}/expand-scope", post(expand_ticket_scope))
        .route("/tickets/{id}/close", post(close_ticket))
        .route("/tickets/{id}/delivery-preview", post(delivery_preview))
        .route("/tickets/{id}/delivery-privacy", post(delivery_privacy))
        .route("/tickets/{id}/delivery-ci", post(delivery_ci))
        .route("/tickets/{id}/delivery-push", post(delivery_push))
        .route("/tickets/{id}/settle-lead-merge", post(settle_lead_merge))
        .route("/profiles", axum::routing::get(profiles))
        .route("/sessions/{id}/profile", post(profile))
        .route("/sessions/{id}/messages", post(enqueue).get(messages))
        .route(
            "/sessions/{id}/messages/{message_id}/withdraw",
            post(withdraw_message),
        )
        .route("/sessions/{id}/cancel", post(cancel))
        .route("/sessions/{id}/tickets", post(ticket))
        .route("/sessions/{id}/manager", post(manager))
        .route("/sessions/{id}/repo-file", post(repo_file))
        .route("/usage", axum::routing::get(usage))
        .route("/sessions/{id}/memory", post(memory).get(memories))
        .route(
            "/councils",
            axum::routing::get(councils).post(start_council),
        )
        .route("/councils/{id}/resolve", post(resolve_council))
        .route(
            "/runs/{id}/pr-gate-defaults",
            axum::routing::get(pr_gate_defaults),
        )
        .route("/runs/{id}/events", axum::routing::get(run_events))
        .route("/pr-gates", axum::routing::get(pr_gates))
        .route("/pr-gates/stage-combination", post(stage_combination))
        .route("/pr-gates/{id}", axum::routing::get(pr_gate))
        .route(
            "/pr-gates/{id}/failure-receipt",
            axum::routing::get(pr_gate_failure_receipt),
        )
        .route("/pr-gates/{id}/run", post(run_pr_gate))
        .route("/pr-gates/{id}/diff", axum::routing::get(pr_gate_diff))
        .route("/pr-gates/{id}/approve", post(approve_pr_gate))
        .route(
            "/maintenance/branch-cleanup",
            axum::routing::get(branch_cleanup_reports),
        )
        .route("/attention", axum::routing::get(attention_items))
        .route("/pause", axum::routing::get(pause_state).post(pause))
        .route("/resume", post(resume))
        .route(
            "/pairing/tickets",
            axum::routing::get(pairing_tickets).post(create_pairing_ticket),
        )
        .route("/devices", axum::routing::get(devices))
        .route("/devices/{id}/revoke", post(revoke_device))
        .route(
            "/mesh/nodes",
            axum::routing::get(mesh_nodes).post(upsert_mesh_node),
        )
        .route("/mesh/nodes/{id}/revoke", post(revoke_mesh_node))
        .route("/mesh/limits", axum::routing::get(mesh_limits))
        .route("/mesh/nodes/{id}/concurrency", post(set_mesh_concurrency))
        .route(
            "/notifications/channels",
            axum::routing::get(notification_channels).post(upsert_notification_channel),
        )
        .route(
            "/notifications/channels/{id}",
            axum::routing::delete(delete_notification_channel),
        )
        .route("/notifications/test", post(test_notifications))
        .route(
            "/evolution/suggestions",
            axum::routing::get(evolution_suggestions),
        )
        .route(
            "/evolution/suggestions/{id}/rollback",
            post(evolution_rollback),
        )
        .route(
            "/skills",
            axum::routing::get(local_skills).post(save_local_skill),
        )
        .route("/skills/{id}/rollback", post(rollback_local_skill))
        .route("/community/draft", axum::routing::get(community_draft))
        .route("/community/opt-in", post(community_opt_in))
        .route("/community/submit", post(community_submit))
        .nest("/stage2", super::stage2::router())
        .with_state(hub)
}

#[derive(Deserialize)]
struct CodexServiceTierBody {
    codex_service_tier: Option<String>,
}

async fn codex_service_tier(State(hub): State<Hub>) -> Reply {
    let tier =
        run_blocking(move || hub.store.codex_service_tier().map_err(HttpError::from)).await?;
    Ok(Json(json!({"codex_service_tier": tier})))
}

async fn save_codex_service_tier(
    State(hub): State<Hub>,
    Json(body): Json<CodexServiceTierBody>,
) -> Reply {
    if body
        .codex_service_tier
        .as_deref()
        .is_some_and(|tier| !polyclave_proto::CODEX_SERVICE_TIERS.contains(&tier))
    {
        return Err(HttpError::from(polyclave_store::Error::InvalidDetail(
            format!(
                "unsupported codex service tier; allowed: {}",
                polyclave_proto::CODEX_SERVICE_TIERS.join(", ")
            ),
        )));
    }
    let tier = body.codex_service_tier;
    run_blocking(move || {
        hub.store
            .set_codex_service_tier(tier.as_deref())
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StallLimitBody {
    stall_limit_minutes: Value,
}

fn stall_limit_payload(minutes: u64) -> Value {
    json!({
        "stall_limit_minutes": minutes,
        "auto_stop": minutes > 0,
        "default_minutes": polyclave_store::DEFAULT_STALL_LIMIT_MINUTES,
        "max_minutes": polyclave_store::MAX_STALL_LIMIT_MINUTES,
    })
}

async fn stall_limit_setting(State(hub): State<Hub>) -> Reply {
    let minutes =
        run_blocking(move || hub.store.stall_limit_minutes().map_err(HttpError::from)).await?;
    Ok(Json(stall_limit_payload(minutes)))
}

async fn save_stall_limit_setting(
    State(hub): State<Hub>,
    Json(body): Json<StallLimitBody>,
) -> Reply {
    let Some(minutes) = body.stall_limit_minutes.as_u64() else {
        return Err(HttpError::from(polyclave_store::Error::InvalidDetail(
            format!(
                "stall_limit_minutes must be an integer between 0 and {}",
                polyclave_store::MAX_STALL_LIMIT_MINUTES
            ),
        )));
    };
    let saved = run_blocking(move || {
        hub.store
            .set_stall_limit_minutes(minutes)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(stall_limit_payload(saved)))
}

async fn run_events(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let events = run_blocking(move || hub.store.run_events(&id).map_err(HttpError::from)).await?;
    Ok(Json(json!(events)))
}

async fn role_presets(State(hub): State<Hub>) -> Reply {
    let presets =
        run_blocking(move || hub.store.get_role_presets().map_err(HttpError::from)).await?;
    Ok(Json(json!(presets)))
}

/// Refuses to save a seat that no gate could launch as configured. A CLI, an
/// isolation or a sign-in that is missing today is left to the gate's own
/// preflight, because it can change without editing the setting.
fn refuse_invalid_seats(hub: &Hub, seats: &[RolePresetDto]) -> Result<(), HttpError> {
    let seats: Vec<ReviewerSpec> = seats.iter().cloned().map(preset_reviewer).collect();
    let reviewer = hub.stage2.reviewer.lock().unwrap().clone();
    let failures = preflight_saved_seats(reviewer.as_ref(), &seats);
    if failures.is_empty() {
        return Ok(());
    }
    let lines: Vec<String> = failures.iter().map(ToString::to_string).collect();
    Err(HttpError(
        StatusCode::BAD_REQUEST,
        "invalid_request",
        format!("Reviewer settings were not saved: {}", lines.join(" | ")),
    ))
}

async fn save_role_preset(State(hub): State<Hub>, Json(preset): Json<RolePresetDto>) -> Reply {
    if preset
        .model
        .as_ref()
        .is_some_and(|model| model.trim().is_empty())
    {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Model must not be empty",
        ));
    }
    let saved = run_blocking(move || {
        if preset.role == AgentRole::Reviewer {
            refuse_invalid_seats(&hub, std::slice::from_ref(&preset))?;
        }
        hub.store
            .upsert_role_preset(preset)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(saved)))
}

async fn review_policy(State(hub): State<Hub>) -> Reply {
    let policy =
        run_blocking(move || hub.store.get_review_policy().map_err(HttpError::from)).await?;
    Ok(Json(json!(policy)))
}

async fn scm_accounts(State(hub): State<Hub>) -> Reply {
    let reviewer_account = hub
        .stage2
        .scm
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|scm| scm.has_reviewer_token());
    Ok(Json(json!({"reviewer_account": reviewer_account})))
}

async fn repo_scm_settings(State(hub): State<Hub>) -> Reply {
    let settings = run_blocking(move || {
        hub.store
            .list_repo_scm_settings()?
            .into_iter()
            .map(|dto| {
                let mut row = json!(dto);
                row["ci_policy"] = json!(hub.store.repo_ci_policy(&dto.repo_slug)?);
                Ok(row)
            })
            .collect::<Result<Vec<_>, HttpError>>()
    })
    .await?;
    Ok(Json(json!(settings)))
}

async fn hidden_projects(State(hub): State<Hub>) -> Reply {
    let projects =
        run_blocking(move || hub.store.list_hidden_projects().map_err(HttpError::from)).await?;
    Ok(Json(json!(projects)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectControlModeQuery {
    repo_cwd: String,
}

async fn get_project_control_mode(
    State(hub): State<Hub>,
    query: Result<
        axum::extract::Query<ProjectControlModeQuery>,
        axum::extract::rejection::QueryRejection,
    >,
) -> Reply {
    let axum::extract::Query(query) = query.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_cwd query parameter is required",
        )
    })?;
    let repo_cwd = query.repo_cwd.trim().to_owned();
    if repo_cwd.is_empty() {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_cwd must not be empty",
        ));
    }
    let state = run_blocking(move || {
        hub.store
            .get_project_control_state(&repo_cwd)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(state)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetProjectControlModeBody {
    repo_cwd: String,
    control_mode: polyclave_store::ControlMode,
    expected_epoch: Option<i64>,
    controller_label: Option<String>,
}

async fn set_project_control_mode(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    body: Result<Json<SetProjectControlModeBody>, axum::extract::rejection::JsonRejection>,
) -> Reply {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let Json(body) = body.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid control mode request; control_mode must be 'internal_hub' or 'external_hub'",
        )
    })?;
    let repo_cwd = body.repo_cwd.trim().to_owned();
    if repo_cwd.is_empty() {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_cwd must not be empty",
        ));
    }
    let state = run_blocking(move || {
        hub.store
            .set_project_control_state(
                &repo_cwd,
                body.control_mode,
                body.expected_epoch,
                body.controller_label.as_deref(),
            )
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(state)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectChecksQuery {
    repo_cwd: String,
}

type ProjectChecksQueryResult =
    Result<axum::extract::Query<ProjectChecksQuery>, axum::extract::rejection::QueryRejection>;

/// A relative path would name a directory below the daemon's own.
pub(super) fn absolute_repo_cwd(repo_cwd: &str) -> Result<String, HttpError> {
    let repo_cwd = repo_cwd.trim();
    if !FsPath::new(repo_cwd).is_absolute() {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_cwd must be an absolute path",
        ));
    }
    Ok(repo_cwd.to_owned())
}

fn project_checks_query(query: ProjectChecksQueryResult) -> Result<String, HttpError> {
    let axum::extract::Query(query) = query.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_cwd query parameter is required",
        )
    })?;
    absolute_repo_cwd(&query.repo_cwd)
}

/// Confirming a check lets the host run it, and suggesting reads a directory
/// that need not be a registered project. A stage combination also reads such a
/// directory, and can escalate a gate. All of them need the project's owner.
pub(super) fn require_project_owner(
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
) -> Result<(), HttpError> {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    Ok(())
}

fn project_checks_json(policy: &polyclave_store::ProjectCheckPolicy) -> Value {
    json!({
        "configured": true,
        "repo_cwd": policy.repo_cwd,
        "checks": policy.checks,
        "updated_at": policy.updated_at,
    })
}

async fn get_project_checks(State(hub): State<Hub>, query: ProjectChecksQueryResult) -> Reply {
    let repo_cwd = project_checks_query(query)?;
    let reply = run_blocking(move || {
        Ok(match hub.store.get_project_checks(&repo_cwd)? {
            Some(policy) => project_checks_json(&policy),
            None => json!({
                "configured": false,
                "repo_cwd": repo_cwd,
                "checks": [],
                "updated_at": null,
            }),
        })
    })
    .await?;
    Ok(Json(reply))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetProjectChecksBody {
    repo_cwd: String,
    checks: Vec<polyclave_store::ProjectCheckEntry>,
}

async fn set_project_checks(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    body: Result<Json<SetProjectChecksBody>, axum::extract::rejection::JsonRejection>,
) -> Reply {
    require_project_owner(device)?;
    let Json(body) = body.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid project check list request",
        )
    })?;
    let repo_cwd = absolute_repo_cwd(&body.repo_cwd)?;
    let policy = run_blocking(move || {
        hub.store
            .set_project_checks(&repo_cwd, &body.checks)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(project_checks_json(&policy)))
}

/// Reads manifests only: it starts no process and stores nothing.
async fn suggest_project_checks(
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    query: ProjectChecksQueryResult,
) -> Reply {
    require_project_owner(device)?;
    let repo_cwd = project_checks_query(query)?;
    let reply = run_blocking(move || {
        let root = FsPath::new(&repo_cwd);
        if !root.is_dir() {
            return Err(HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "repo_cwd is not a directory",
            ));
        }
        let suggestions = polyclave_store::suggest_project_checks(root);
        Ok(json!({"repo_cwd": repo_cwd, "suggestions": suggestions}))
    })
    .await?;
    Ok(Json(reply))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteProjectBody {
    repo_cwd: String,
}

async fn delete_project(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Json(body): Json<DeleteProjectBody>,
) -> Reply {
    if device.is_some() {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let repo = body.repo_cwd;
    let failures = run_blocking(move || {
        hub.runs
            .with_project_delete(|| {
                // A driver can be between kick and claim, or draining after
                // its last Turn. Refuse; never cancel it after erasing its rows.
                let (id, deleted) = {
                    let sessions = hub
                        .lifecycle
                        .sessions
                        .lock()
                        .map_err(|_| polyclave_store::Error::Closed)?;
                    hub.store
                        .begin_project_cleanup(&repo, sessions.keys().cloned().collect())?
                };
                let mirror = hub.runs.git.mirror_path(std::path::Path::new(&repo));
                let errors = super::project_cleanup::cleanup(&hub.state, &mirror, &deleted);
                if errors.is_empty() {
                    hub.store.finish_project_cleanup(id)?;
                }
                Ok(errors)
            })
            .map_err(|err| match err {
                err @ (polyclave_store::Error::ProjectLiveWork(_)
                | polyclave_store::Error::ProjectReferenced) => {
                    HttpError(StatusCode::CONFLICT, "project_live_work", err.to_string())
                }
                other => HttpError::from(other),
            })
    })
    .await?;
    Ok(Json(json!({"cleanup_errors": failures})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HiddenProjectBody {
    repo_cwd: String,
    hidden: bool,
}

async fn save_hidden_project(
    State(hub): State<Hub>,
    body: Result<Json<HiddenProjectBody>, axum::extract::rejection::JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid hidden project request",
        )
    })?;
    let repo_cwd = body.repo_cwd.trim().to_owned();
    if !std::path::Path::new(&repo_cwd).is_absolute() {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_cwd must be an absolute path",
        ));
    }
    let projects = run_blocking(move || {
        hub.store
            .set_project_hidden(&repo_cwd, body.hidden)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(projects)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoScmBody {
    repo_slug: String,
    protected_mode: Option<polyclave_proto::ProtectedMode>,
    merger_login: Option<String>,
    #[serde(default, deserialize_with = "present_value")]
    merge_mode: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_value")]
    extra_sensitive_paths: Option<Option<Vec<String>>>,
    ci_policy: Option<polyclave_store::RepoCiPolicy>,
}

fn present_value<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::<T>::deserialize(deserializer)?))
}

async fn save_repo_scm_setting(State(hub): State<Hub>, Json(body): Json<RepoScmBody>) -> Reply {
    use polyclave_proto::ProtectedMode;
    if !valid_repo_slug(&body.repo_slug) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_slug must be owner/repo",
        ));
    }
    if body.protected_mode == Some(ProtectedMode::DesignatedMerger) {
        let valid = body.merger_login.as_deref().is_some_and(|login| {
            !login.is_empty()
                && login.len() <= 39
                && !login.starts_with('-')
                && !login.ends_with('-')
                && !login.contains("--")
                && login
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        });
        if !valid {
            return Err(HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "a designated merger needs a GitHub login",
            ));
        }
    }
    if body.protected_mode == Some(ProtectedMode::SecondAccount)
        && !hub
            .stage2
            .scm
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|scm| scm.has_reviewer_token())
    {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "conflict",
            "add a reviewer account before choosing a second account",
        ));
    }
    if body.protected_mode != Some(ProtectedMode::DesignatedMerger) && body.merger_login.is_some() {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "merger_login is only for a designated merger",
        ));
    }
    let merge_mode = match body.merge_mode {
        Some(Some(ref mode)) => Some(Some(match mode.as_str() {
            "human" => polyclave_proto::MergeMode::Human,
            "direct" => polyclave_proto::MergeMode::Direct,
            "by_risk" => polyclave_proto::MergeMode::ByRisk,
            _ => {
                return Err(HttpError(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "unknown merge_mode; choose human, direct, or by_risk",
                ))
            }
        })),
        Some(None) => Some(None),
        None => None,
    };
    let paths = match body.extra_sensitive_paths {
        Some(Some(paths)) => Some(paths),
        Some(None) => {
            return Err(HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "extra_sensitive_paths must be an array",
            ))
        }
        None => None,
    };
    if let Some(paths) = &paths {
        if paths.iter().any(|path| {
            path.is_empty()
                || path.starts_with('/')
                || path.contains("..")
                || path.contains('\\')
                || path.chars().any(char::is_control)
                || path.as_bytes().get(1) == Some(&b':')
        }) {
            return Err(HttpError(StatusCode::BAD_REQUEST, "invalid_request", "sensitive path prefixes must be nonempty relative paths without .., backslashes, or control characters"));
        }
    }
    let dto = polyclave_proto::RepoScmSettingDto {
        repo_slug: body.repo_slug,
        protected_mode: body.protected_mode,
        merger_login: body.merger_login,
        merge_mode: None,
        extra_sensitive_paths: Vec::new(),
        updated_at: String::new(),
    };
    let (saved, ci) = run_blocking(move || {
        hub.store
            .patch_repo_scm_with_ci(dto, merge_mode, paths, body.ci_policy)
            .map_err(HttpError::from)
    })
    .await?;
    let mut row = json!(saved);
    row["ci_policy"] = json!(ci);
    Ok(Json(row))
}

fn valid_repo_slug(slug: &str) -> bool {
    let mut parts = slug.split('/');
    let owner = parts.next().unwrap_or_default();
    let repo = parts.next().unwrap_or_default();
    !owner.is_empty()
        && !repo.is_empty()
        && parts.next().is_none()
        && !owner.contains("..")
        && !repo.contains("..")
        && slug
            .chars()
            .all(|c| c == '/' || c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyProtectionBody {
    repo_slug: String,
    base_branch: String,
    #[serde(default)]
    confirm: Option<Value>,
}

async fn apply_branch_protection(
    State(hub): State<Hub>,
    Json(body): Json<ApplyProtectionBody>,
) -> Reply {
    use polyclave_hub::scm::ScmError;
    if body.confirm != Some(json!(true)) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "confirm must be true",
        ));
    }
    if !valid_repo_slug(&body.repo_slug) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "repo_slug must be owner/repo",
        ));
    }
    if !polyclave_hub::scm::valid_branch_name(&body.base_branch) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "base_branch must be a branch name",
        ));
    }
    let store = hub.store.clone();
    let slug = body.repo_slug.clone();
    let setting =
        run_blocking(move || store.get_repo_scm_setting(&slug).map_err(HttpError::from)).await?;
    if !setting.is_some_and(|s| s.protected_mode.is_some()) {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "conflict",
            "turn on protected-branch mode first",
        ));
    }
    let scm = hub.scm().ok_or_else(|| {
        HttpError(
            StatusCode::CONFLICT,
            "conflict",
            "GitHub account is not configured",
        )
    })?;
    let result = scm.apply_branch_protection(&body.repo_slug, &body.base_branch).await.map_err(|err| match err {
        ScmError::InvalidBranchName => HttpError(StatusCode::BAD_REQUEST, "invalid_request", "base_branch must be a branch name"),
        ScmError::ProtectionWithoutReviews => HttpError(StatusCode::CONFLICT, "conflict", "this branch already has protection without required reviews; add the review requirement in GitHub's branch settings"),
        ScmError::ProtectionForbidden { plan: true } => HttpError(StatusCode::CONFLICT, "conflict", "GitHub does not offer branch protection for this repository's plan; protected-branch mode still applies in Polyclave"),
        ScmError::ProtectionForbidden { plan: false } => HttpError(StatusCode::CONFLICT, "conflict", "the GitHub account cannot change branch protection here"),
        _ => HttpError(StatusCode::BAD_GATEWAY, "scm_error", "GitHub branch protection request failed"),
    })?;
    Ok(Json(
        json!({"required_approving_review_count": result.required_approving_review_count}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewPolicyBody {
    #[serde(default)]
    auto_gate_on_done: Option<bool>,
    #[serde(default)]
    scm_policy: polyclave_proto::ScmPolicy,
    mode: ReviewMode,
    blind_seats: Vec<RolePresetDto>,
    #[serde(default)]
    max_revise_rounds: Option<u32>,
}

async fn save_review_policy(State(hub): State<Hub>, Json(body): Json<ReviewPolicyBody>) -> Reply {
    if body.scm_policy == polyclave_proto::ScmPolicy::DesignatedMerger {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "a designated merger is set per repository",
        ));
    }
    if body.blind_seats.iter().any(|seat| {
        seat.model
            .as_ref()
            .is_some_and(|model| model.trim().is_empty())
    }) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Model must not be empty",
        ));
    }
    let policy = run_blocking(move || {
        refuse_invalid_seats(&hub, &body.blind_seats)?;
        let auto_gate = match body.auto_gate_on_done {
            Some(value) => value,
            None => {
                hub.store
                    .get_review_policy()
                    .map_err(HttpError::from)?
                    .auto_gate_on_done
            }
        };
        hub.store
            .set_review_policy_with_auto_gate(
                body.mode,
                body.blind_seats,
                body.max_revise_rounds.unwrap_or(2),
                body.scm_policy,
                auto_gate,
            )
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(policy)))
}

pub(super) async fn run_blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, HttpError> + Send + 'static,
) -> Result<T, HttpError> {
    spawn_blocking(f).await.map_err(|_| {
        HttpError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Host operation failed",
        )
    })?
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TicketScope {
    title: String,
    mandate: TicketMandate,
    max_runs: u32,
}

#[derive(Deserialize)]
struct Input {
    request_id: String,
    text: String,
    #[serde(default)]
    basis_only: bool,
    #[serde(default)]
    reference_only: bool,
    metadata: Option<Value>,
    ticket_scope: Option<TicketScope>,
    origin_message_id: Option<i64>,
}
async fn enqueue(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Json(input): Json<Input>,
) -> Reply {
    if hub.is_closed() {
        return Err(HttpError(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Hub is shutting down",
        ));
    }
    if input.reference_only {
        if input.basis_only
            || input.metadata.is_some()
            || input.ticket_scope.is_some()
            || input.origin_message_id.is_some()
        {
            return Err(HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_reference",
                "Reference material cannot be an authorization",
            ));
        }
        let msg = run_blocking(move || {
            hub.store
                .hub_record_reference(&id, &input.request_id, &input.text)
                .map_err(HttpError::from)
        })
        .await?;
        return Ok(Json(json!(msg)));
    }
    if let Some(metadata) = &input.metadata {
        if metadata.as_object().is_none_or(|m| {
            m.len() != 1 || m.get("sender").and_then(Value::as_str) != Some("reviewer")
        }) || input.basis_only
        {
            return Err(HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_sender",
                "Only reviewer sender metadata is accepted for queued messages",
            ));
        }
        if device.is_some() {
            return Err(HttpError(
                StatusCode::FORBIDDEN,
                "reviewer_local_only",
                "Merge reviewer messages require the local token",
            ));
        }
    }
    if input.basis_only && device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "lead_local_only",
            "Local Lead action required",
        ));
    }
    if input.origin_message_id.is_some() && (!input.basis_only || input.ticket_scope.is_none()) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_origin",
            "A relay requires a scoped Lead action",
        ));
    }
    if input
        .ticket_scope
        .as_ref()
        .is_some_and(|s| json!(s).to_string().len() > 18_432)
    {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_scope",
            "Ticket scope too large",
        ));
    }
    let store = hub.store.clone();
    let session = id.clone();
    let basis_only = input.basis_only;
    let msg = run_blocking(move || {
        if basis_only {
            if let Some(scope) = input.ticket_scope {
                return store
                    .hub_record_lead_action(
                        &session,
                        &input.request_id,
                        &input.text,
                        json!(scope),
                        input.origin_message_id,
                    )
                    .map_err(|err| match err {
                        polyclave_store::Error::TicketMessageNotFound => HttpError(
                            StatusCode::CONFLICT,
                            "invalid_origin",
                            "No matching user input in this session",
                        ),
                        other => HttpError::from(other),
                    });
            }
            store
                .hub_record_basis(&session, &input.request_id, &input.text)
                .map_err(HttpError::from)
        } else {
            let mut metadata = input.metadata;
            if let Some(scope) = input.ticket_scope {
                metadata.get_or_insert_with(|| json!({}))["ticket_scope"] = json!(scope);
            }
            store
                .hub_enqueue_with_metadata(&session, &input.request_id, &input.text, metadata)
                .map_err(HttpError::from)
        }
    })
    .await?;
    if !basis_only {
        hub.kick(id);
    }
    Ok(Json(json!(msg)))
}
async fn messages(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let list = run_blocking(move || hub.store.hub_messages(&id).map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}
async fn withdraw_message(
    State(hub): State<Hub>,
    Path((id, message_id)): Path<(String, i64)>,
) -> Reply {
    let text = run_blocking(move || {
        hub.store
            .hub_withdraw_message(&id, message_id)
            .map_err(|err| match err {
                polyclave_store::Error::Invalid(detail) => {
                    HttpError(StatusCode::CONFLICT, "conflict", detail)
                }
                polyclave_store::Error::ConflictError => HttpError(
                    StatusCode::CONFLICT,
                    "conflict",
                    "Message already started by a turn",
                ),
                polyclave_store::Error::NotFound => HttpError(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "Message not found in this session",
                ),
                other => HttpError::from(other),
            })
    })
    .await?;
    Ok(Json(json!({ "text": text })))
}
#[derive(Deserialize)]
struct ExtendTicket {
    add_runs: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseTicket {
    status: String,
}
async fn close_ticket(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    Json(req): Json<CloseTicket>,
) -> Reply {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let ticket = run_blocking(move || {
        hub.store
            .close_ticket(&id, &req.status)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(ticket)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryPreviewBody {
    lead_branch: String,
    expected_sha: String,
}
async fn delivery_preview(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    body: Result<Json<DeliveryPreviewBody>, axum::extract::rejection::JsonRejection>,
) -> Reply {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let Json(req) = body.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid delivery preview request; expected only lead_branch and expected_sha",
        )
    })?;
    let preview = run_blocking(move || {
        hub.preview_delivery(&id, &req.lead_branch, &req.expected_sha)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(preview)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryPrivacyBody {
    lead_branch: String,
    expected_sha: String,
    expected_base_sha: String,
    expected_epoch: i64,
}
async fn delivery_privacy(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    body: Result<Json<DeliveryPrivacyBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return HttpError(StatusCode::FORBIDDEN, "forbidden", "Owner token required")
            .into_response();
    }
    let Json(req) = match body {
        Ok(json) => json,
        Err(_) => {
            return HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "invalid delivery privacy request; expected only lead_branch, expected_sha, expected_base_sha and positive expected_epoch",
            )
            .into_response();
        }
    };
    let result = spawn_blocking(move || {
        hub.check_delivery_privacy(
            &id,
            &req.lead_branch,
            &req.expected_sha,
            &req.expected_base_sha,
            req.expected_epoch,
        )
    })
    .await;
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(_) => {
            return HttpError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Host operation failed",
            )
            .into_response();
        }
    };
    match outcome {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(DeliveryPrivacyError::Stale { report, message }) => {
            let mut value = serde_json::to_value(report).unwrap_or_else(|_| json!({}));
            if let Some(obj) = value.as_object_mut() {
                obj.insert("code".to_owned(), json!("stale"));
                obj.insert("message".to_owned(), json!(message));
            }
            (StatusCode::CONFLICT, Json(value)).into_response()
        }
        Err(DeliveryPrivacyError::Invalid(msg)) => {
            HttpError(StatusCode::BAD_REQUEST, "invalid_request", msg).into_response()
        }
        Err(DeliveryPrivacyError::NotFound) => {
            HttpError(StatusCode::NOT_FOUND, "not_found", "Not found").into_response()
        }
        Err(DeliveryPrivacyError::Internal) => HttpError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Host operation failed",
        )
        .into_response(),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeliveryPushBody {
    lead_branch: String,
    expected_sha: String,
    expected_base_sha: String,
    expected_epoch: i64,
}
async fn delivery_ci(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    body: Result<Json<DeliveryPushBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if device.as_ref().is_some_and(|d| !d.0.can_manage_ticket()) {
        return delivery_ci::DeliveryCiError::Forbidden {
            reason: "forbidden",
            message: "Owner token required",
        }
        .into_response();
    }
    let authority = match device {
        Some(axum::extract::Extension(dev)) => CallerAuthority::Device(dev.0),
        None => CallerAuthority::OwnerToken,
    };
    let Json(req) = match body {
        Ok(json) => json,
        Err(_) => {
            return delivery_ci::DeliveryCiError::Invalid(
                "invalid delivery CI request; expected only lead_branch, expected_sha, expected_base_sha and positive expected_epoch",
            )
            .into_response();
        }
    };
    match hub
        .delivery_ci_status(
            authority,
            id,
            req.lead_branch,
            req.expected_sha,
            req.expected_base_sha,
            req.expected_epoch,
        )
        .await
    {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(err) => err.into_response(),
    }
}
async fn delivery_push(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    body: Result<Json<DeliveryPushBody>, axum::extract::rejection::JsonRejection>,
) -> Response {
    if device.as_ref().is_some_and(|d| !d.0.can_manage_ticket()) {
        return HttpError(StatusCode::FORBIDDEN, "forbidden", "Owner token required")
            .into_response();
    }
    let authority = match device {
        Some(axum::extract::Extension(dev)) => CallerAuthority::Device(dev.0),
        None => CallerAuthority::OwnerToken,
    };
    let Json(req) = match body {
        Ok(json) => json,
        Err(_) => {
            return HttpError(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "invalid delivery push request; expected only lead_branch, expected_sha, expected_base_sha and positive expected_epoch",
            )
            .into_response();
        }
    };
    match hub
        .push_delivery_candidate(
            authority,
            id,
            req.lead_branch,
            req.expected_sha,
            req.expected_base_sha,
            req.expected_epoch,
        )
        .await
    {
        Ok(report) => (StatusCode::OK, Json(report)).into_response(),
        Err(err) => err.into_response(),
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettleLeadMerge {
    merged_sha: String,
    merger: String,
}
async fn settle_lead_merge(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    Json(req): Json<SettleLeadMerge>,
) -> Reply {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let settled = run_blocking(move || {
        hub.settle_lead_merge(&id, &req.merged_sha, &req.merger)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(settled)))
}
async fn extend_ticket(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    Json(req): Json<ExtendTicket>,
) -> Reply {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let ticket = run_blocking(move || {
        hub.store
            .extend_ticket_budget(&id, req.add_runs)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(ticket)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpandScope {
    paths: Vec<String>,
    reason: String,
    source: Option<String>,
    expected_epoch: Option<u64>,
}
async fn expand_ticket_scope(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    Path(id): Path<String>,
    body: Result<Json<ExpandScope>, axum::extract::rejection::JsonRejection>,
) -> Reply {
    if device.is_some_and(|d| !d.0.can_manage_ticket()) {
        return Err(HttpError(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Owner token required",
        ));
    }
    let Json(req) = body.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid scope expansion request; expected paths, reason and optional source and expected_epoch",
        )
    })?;
    let expanded = run_blocking(move || {
        hub.store
            .hub_ticket_expand_scope(
                &id,
                req.paths,
                req.reason,
                req.source.unwrap_or_else(|| "local_api".into()),
                req.expected_epoch,
                evaluate_scope_expansion,
            )
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(expanded)))
}

#[derive(Deserialize)]
struct Ticket {
    message_id: i64,
    title: String,
    mandate: TicketMandate,
    max_runs: Option<u32>,
}
async fn ticket(State(hub): State<Hub>, Path(id): Path<String>, Json(req): Json<Ticket>) -> Reply {
    let created = run_blocking(move || {
        hub.create_ticket(
            &id,
            req.message_id,
            &req.title,
            req.mandate,
            req.max_runs.unwrap_or(4),
        )
        .map_err(map_hub_err)
    })
    .await?;
    Ok(Json(json!(created)))
}
#[derive(Deserialize)]
struct Manager {
    profile_id: String,
    model: String,
    name: String,
}
async fn manager(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(req): Json<Manager>,
) -> Reply {
    let manager_id = run_blocking(move || {
        hub.store
            .register_manager(&id, &req.profile_id, &req.model, &req.name)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!({"id": manager_id})))
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Memory {
    DraftRun {
        run_id: String,
        kind: MemoryKind,
        title: String,
        content: String,
    },
    Draft {
        message_id: i64,
        kind: MemoryKind,
        title: String,
        content: String,
    },
    // The digests are those of the versions the user was shown. A client that
    // sends none confirms whatever version is stored.
    Commit {
        id: String,
        content_digest: Option<String>,
    },
    Supersede {
        id: String,
        prior: String,
        content_digest: Option<String>,
        target_digest: Option<String>,
    },
    Archive {
        id: String,
    },
}
/// An item with the digest a client sends back to confirm this very version.
fn shown_memory(item: &polyclave_proto::MemoryItemDto) -> Result<Value, HttpError> {
    let mut shown = json!(item);
    shown["content_digest"] = json!(memory_digest(item).map_err(HttpError::from)?);
    Ok(shown)
}
async fn memory(State(hub): State<Hub>, Path(id): Path<String>, Json(req): Json<Memory>) -> Reply {
    let result = run_blocking(move || {
        let (_, repo, _) = hub.store.hub_scope(&id).map_err(HttpError::from)?;
        let c = MemoryCurator::for_host(hub.store.clone(), repo.clone(), Curator::User);
        let approve = |approval| {
            hub.store
                .curate_memory_approved(&repo, approval)
                .map_err(|_| Error::Policy)
        };
        let outcome = match req {
            Memory::DraftRun {
                run_id,
                kind,
                title,
                content,
            } => hub
                .store
                .draft_run_correction(&repo, &run_id, kind, &title, &content)
                .map_err(|_| Error::Policy),
            Memory::Draft {
                message_id,
                kind,
                title,
                content,
            } => c.draft_correction(&id, message_id, kind, &title, &content),
            Memory::Commit {
                id,
                content_digest: Some(digest),
            } => approve(MemoryApproval::from_shown((id, digest), None)),
            Memory::Commit {
                id,
                content_digest: None,
            } => c.memory_commit(&id),
            Memory::Supersede {
                id,
                prior,
                content_digest: Some(digest),
                target_digest: Some(target),
            } => approve(MemoryApproval::from_shown(
                (id, digest),
                Some((prior, target)),
            )),
            Memory::Supersede {
                id,
                prior,
                content_digest: None,
                target_digest: None,
            } => c.memory_supersede(&id, &prior),
            Memory::Supersede { .. } => {
                return Err(HttpError(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "content_digest and target_digest must be sent together",
                ))
            }
            Memory::Archive { id } => c.memory_archive(&id),
        };
        let item = outcome.map_err(|_| {
            HttpError(
                StatusCode::CONFLICT,
                "conflict",
                "Memory operation rejected in the current state",
            )
        })?;
        shown_memory(&item)
    })
    .await?;
    Ok(Json(result))
}

fn push_model(models: &mut Vec<String>, model: String) {
    if !model.is_empty() && !models.contains(&model) {
        models.push(model);
    }
}

fn parse_agy_models_output(output: &str) -> Vec<String> {
    let mut models = Vec::new();
    for line in output.lines() {
        if let Some((id, _)) = line.split_once('\t') {
            push_model(&mut models, id.trim().to_owned());
        }
    }
    models
}

fn yaml_scalar(value: &str) -> &str {
    let value = value.trim();
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

fn parse_dsh_dump_config_models(output: &str) -> Vec<String> {
    let mut models = Vec::new();
    let (mut default_block, mut providers, mut in_models) = (false, false, false);
    let (mut default_provider, mut default_model, mut provider) =
        (String::new(), String::new(), String::new());
    for line in output.lines() {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let content = line.trim();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        if indent == 0 && content.starts_with('-') {
            default_block = content
                .strip_prefix("- id:")
                .is_some_and(|id| yaml_scalar(id) == "agent-default-model");
        }
        if default_block && (indent == 2 || indent == 4) {
            if let Some(v) = content.strip_prefix("provider:") {
                default_provider = yaml_scalar(v).to_owned();
            }
            if let Some(v) = content.strip_prefix("model:") {
                default_model = yaml_scalar(v).to_owned();
            }
        }
        if indent <= 4 {
            providers = indent == 4 && content == "providers:";
            in_models = false;
        }
        if providers && indent == 6 {
            provider = content
                .strip_suffix(':')
                .map(yaml_scalar)
                .unwrap_or("")
                .to_owned();
            in_models = false;
        } else if providers && indent == 8 {
            in_models = content == "models:";
        } else if providers && in_models && indent == 10 {
            if let Some(id) = content.strip_prefix("- id:") {
                let id = yaml_scalar(id);
                if !provider.is_empty() && !id.is_empty() {
                    push_model(&mut models, format!("{provider}/{id}"));
                }
            }
        }
    }
    if !default_provider.is_empty() && !default_model.is_empty() {
        let model = format!("{default_provider}/{default_model}");
        models.retain(|m| m != &model);
        models.insert(0, model);
    }
    models
}

fn default_models() -> Vec<String> {
    vec!["default".to_owned()]
}

struct DshDiscoveryScratch {
    dir: PathBuf,
}

impl DshDiscoveryScratch {
    fn create(state: &FsPath) -> std::io::Result<Self> {
        let dir = state.join(format!(".dsh-discovery-{}", uuid::Uuid::new_v4()));
        polyclave_os::create_private_dir(&dir)?;
        Ok(Self { dir })
    }

    fn prepare_patches(&self, user_patch: &FsPath) -> Option<(PathBuf, PathBuf)> {
        let bytes = std::fs::read(user_patch).ok()?;
        let snapshot = self.dir.join("source.patch.yml");
        polyclave_os::write_private_file(&snapshot, &bytes).ok()?;
        let overlay_yaml = polyclave_adapters::render_dsh_patch_yaml_for_profile(
            None,
            None,
            None,
            Some(&snapshot),
        )
        .ok()?;
        let overlay = self.dir.join("overlay.patch.yml");
        polyclave_os::write_private_file(&overlay, overlay_yaml.as_bytes()).ok()?;
        Some((snapshot, overlay))
    }
}

impl Drop for DshDiscoveryScratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn dsh_discovery_args(snapshot: &FsPath, overlay: &FsPath) -> Vec<std::ffi::OsString> {
    vec![
        "--profile".into(),
        "headless".into(),
        "--patch".into(),
        snapshot.as_os_str().to_owned(),
        "--patch".into(),
        overlay.as_os_str().to_owned(),
        "--dump-config".into(),
    ]
}

async fn discover_models(
    binary: &str,
    args: &[std::ffi::OsString],
    parse: fn(&str) -> Vec<String>,
) -> Vec<String> {
    let mut result = default_models();
    let Ok(binary) = polyclave_os::resolve_cli_binary(std::path::Path::new(binary)) else {
        return result;
    };
    let mut command = tokio::process::Command::new(binary);
    command.args(args).kill_on_drop(true);
    if let Ok(Ok(output)) =
        tokio::time::timeout(std::time::Duration::from_secs(5), command.output()).await
    {
        if output.status.success() {
            for model in parse(&String::from_utf8_lossy(&output.stdout)) {
                push_model(&mut result, model);
            }
        }
    }
    result
}

async fn profile_models(state: &FsPath, profile: &str) -> Option<Vec<String>> {
    match profile {
        "agy-cli" => {
            Some(discover_models("agy", &["models".into()], parse_agy_models_output).await)
        }
        "dsh-cli" => {
            let Some(user_patch) = polyclave_adapters::dsh_user_headless_patch() else {
                let args = vec![
                    "--profile".into(),
                    "headless".into(),
                    "--dump-config".into(),
                ];
                return Some(discover_models("dsh", &args, parse_dsh_dump_config_models).await);
            };
            let Ok(scratch) = DshDiscoveryScratch::create(state) else {
                return Some(default_models());
            };
            let Some((snapshot, overlay)) = scratch.prepare_patches(&user_patch) else {
                return Some(default_models());
            };
            let args = dsh_discovery_args(&snapshot, &overlay);
            let models = discover_models("dsh", &args, parse_dsh_dump_config_models).await;
            drop(scratch);
            Some(models)
        }
        _ => None,
    }
}

async fn profiles(State(hub): State<Hub>) -> Reply {
    let store = hub.store.clone();
    let mut list = run_blocking(move || store.hub_profiles().map_err(HttpError::from)).await?;
    for profile in &mut list {
        if let Some(models) =
            profile_models(&hub.state, profile["id"].as_str().unwrap_or_default()).await
        {
            profile["models"] = json!(models);
        }
    }
    Ok(Json(json!(list)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    profile_id: String,
    model: String,
}
async fn profile(State(hub): State<Hub>, Path(id): Path<String>, Json(p): Json<Profile>) -> Reply {
    let models = profile_models(&hub.state, &p.profile_id).await;
    let store = hub.store.clone();
    let session = id.clone();
    run_blocking(move || {
        store
            .hub_switch_profile_with_models(&session, &p.profile_id, &p.model, models)
            .map_err(HttpError::from)?;
        store
            .write(move |db| {
                Store::append_change(
                    db,
                    ChangeTopic::Inbox,
                    &session,
                    &json!({"id": session, "profile_id": p.profile_id, "provider_model": p.model}),
                )
            })
            .map_err(HttpError::from)
    })
    .await?;
    hub.kick(id);
    Ok(Json(json!({"updated":true})))
}

async fn binding(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let (service, account) = run_blocking(move || {
        let p = ApiHubProvider::from_registered(&hub.store, &id).map_err(|_| {
            HttpError(
                StatusCode::NOT_FOUND,
                "not_found",
                "Provider profile not found",
            )
        })?;
        let identity = p.credential_binding();
        Ok((identity.service.clone(), identity.account.clone()))
    })
    .await?;
    Ok(Json(json!({"service": service, "account": account})))
}
async fn tickets(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || hub.store.hub_tickets().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

async fn memories(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let list = run_blocking(move || {
        let (_, repo, _) = hub.store.hub_scope(&id).map_err(HttpError::from)?;
        hub.store
            .find_memory(MemoryFilter {
                repo: Some(&repo),
                limit: Some(50),
                ..Default::default()
            })
            .map_err(HttpError::from)?
            .iter()
            .map(shown_memory)
            .collect::<Result<Vec<_>, _>>()
    })
    .await?;
    Ok(Json(json!(list)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuery {
    path: String,
    start_line: Option<usize>,
    end_line: Option<usize>,
}
async fn repo_file(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(query): Json<FileQuery>,
) -> Reply {
    let text = run_blocking(move || {
        let (_, repo, _) = hub.store.hub_scope(&id).map_err(HttpError::from)?;
        let scope = RepoScope::from_registered(FsPath::new(&repo)).map_err(|_| {
            HttpError(
                StatusCode::FORBIDDEN,
                "forbidden",
                "Repository scope unavailable",
            )
        })?;
        scope
            .read_repo_file(FsPath::new(&query.path), query.start_line, query.end_line)
            .map_err(|_| {
                HttpError(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Requested file cannot be read",
                )
            })
    })
    .await?;
    Ok(Json(json!({"text": text})))
}
async fn usage(State(hub): State<Hub>) -> Reply {
    let store = hub.store.clone();
    let rows = run_blocking(move || store.hub_local_usage().map_err(HttpError::from)).await?;
    let rows = hub.usage_collector.merge(hub.store.clone(), rows).await;
    Ok(Json(json!(rows)))
}

async fn cancel(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let active = hub.lifecycle.sessions.lock().map_err(|_| {
        HttpError(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Session registry unavailable",
        )
    })?;
    let dispatch = active.get(&id).ok_or(HttpError(
        StatusCode::CONFLICT,
        "conflict",
        "No active Hub turn for session",
    ))?;
    dispatch.stop.cancel();
    Ok(Json(json!({"accepted": true})))
}

pub(super) fn map_hub_err(err: Error) -> HttpError {
    match err {
        Error::ReviewerVendor(msg) => HttpError(StatusCode::CONFLICT, "policy", msg),
        Error::Refused(msg) => HttpError(StatusCode::CONFLICT, "conflict", msg),
        Error::Policy | Error::Profile | Error::Publish | Error::ReviewCoverage => HttpError(
            StatusCode::CONFLICT,
            "conflict",
            "Request refused in the current state",
        ),
        Error::Credential => HttpError(
            StatusCode::CONFLICT,
            "scm_unconfigured",
            "Required credentials are not configured",
        ),
        Error::Http { .. } | Error::Transport | Error::Protocol | Error::TurnStalled { .. } => {
            HttpError(
                StatusCode::BAD_GATEWAY,
                "upstream_error",
                "Upstream SCM or provider request failed",
            )
        }
        _ => HttpError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Host operation failed",
        ),
    }
}

async fn councils(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || hub.store.list_councils().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartCouncilBody {
    council_id: Option<String>,
    hub_session_id: Option<String>,
    ticket_id: Option<String>,
    repo_cwd: Option<String>,
    level: Option<CouncilLevel>,
    preference: Option<PlanningPreference>,
    prompt: String,
    seats: Option<Vec<RolePresetDto>>,
    review_mode: Option<ReviewMode>,
}

async fn start_council(State(hub): State<Hub>, Json(body): Json<StartCouncilBody>) -> Reply {
    if body.seats.as_ref().is_some_and(Vec::is_empty) {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Seats must not be empty",
        ));
    }
    if body.prompt.trim().is_empty() || body.prompt.len() > 256 * 1024 {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Council prompt is required",
        ));
    }
    let store = hub.store.clone();
    if run_blocking(move || store.pause_state().map_err(HttpError::from))
        .await?
        .paused
    {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "paused",
            "Host is globally paused",
        ));
    }
    let hub_for_prep = hub.clone();
    let req = run_blocking(move || {
        let repo_cwd = match (body.hub_session_id.as_deref(), body.repo_cwd) {
            (Some(sid), None) => {
                let (_, repo, _) = hub_for_prep.store.hub_scope(sid).map_err(HttpError::from)?;
                repo
            }
            (Some(sid), Some(repo)) => {
                let (_, scoped_repo, _) =
                    hub_for_prep.store.hub_scope(sid).map_err(HttpError::from)?;
                if scoped_repo != repo {
                    return Err(HttpError(
                        StatusCode::CONFLICT,
                        "conflict",
                        "Repository does not match hub session",
                    ));
                }
                repo
            }
            (None, Some(repo)) if !repo.trim().is_empty() => repo,
            _ => {
                return Err(HttpError(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "Repository path or hub_session_id is required",
                ));
            }
        };
        let req = CouncilOptions {
            council_id: body.council_id,
            ticket_id: body.ticket_id,
            level: body.level,
            preference: body.preference,
            prompt: body.prompt,
            seats: body.seats,
            review_mode: body.review_mode,
        }
        .prepare(
            &hub_for_prep.store,
            repo_cwd,
            body.hub_session_id,
            |repo, seats| hub_for_prep.resolve_policy_council_participants(repo, seats),
        )
        .map_err(map_hub_err)?;
        if req.council_id.is_none() && req.participants.is_empty() {
            return Err(HttpError(
                StatusCode::CONFLICT,
                "no_participants",
                "No council participants are configured",
            ));
        }
        Ok(req)
    })
    .await?;
    let council = tokio::select! {
        biased;
        _ = hub.shutdown_requested() => return Err(crate::routes::shutdown_error()),
        result = run_start_council(&hub.store, req) => result.map_err(map_hub_err)?,
    };
    Ok(Json(json!(council)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveCouncilBody {
    chosen_label: String,
    decision_note: Option<String>,
}

async fn resolve_council(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(body): Json<ResolveCouncilBody>,
) -> Reply {
    if body.chosen_label.trim().is_empty() {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "chosen_label is required",
        ));
    }
    let decided = run_blocking(move || {
        hub.store
            .resolve_council(&id, &body.chosen_label, body.decision_note)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(decided)))
}

async fn pr_gates(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || hub.store.list_pr_gates().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

async fn attention_items(State(hub): State<Hub>) -> Reply {
    let items = run_blocking(move || {
        use polyclave_proto::attention::{
            council_needs_attention, maintenance_needs_attention, pr_gate_needs_attention,
            run_needs_attention,
        };
        use polyclave_store::maintenance::{BUILD_CACHE_SWEEP, DISK_LIMIT, WORKTREE_RECLAIM};
        let mut out = Vec::new();
        let notice = |job| {
            hub.store
                .maintenance_job(job)
                .map(|row| row.and_then(|row| row.notice()))
                .map_err(HttpError::from)
        };
        if let Some(title) = notice(BUILD_CACHE_SWEEP)?.and_then(maintenance_needs_attention) {
            out.push(json!({"topic": "maintenance", "id": BUILD_CACHE_SWEEP, "title": title}));
        }
        if let Some(status) = notice(WORKTREE_RECLAIM)? {
            let title = if status == "failing" {
                "Worktree cleanup keeps failing"
            } else {
                "Worktree cleanup is freeing no space"
            };
            out.push(json!({"topic": "maintenance", "id": WORKTREE_RECLAIM, "title": title}));
        }
        if notice(DISK_LIMIT)?.is_some() {
            let title = "Disk limit maintenance is not working";
            out.push(json!({"topic": "maintenance", "id": DISK_LIMIT, "title": title}));
        }
        for run in hub.runs.list().map_err(HttpError::from)? {
            if let Some(title) = run_needs_attention(run.status) {
                out.push(json!({"topic": "run", "id": run.id, "title": title}));
            }
        }
        for gate in hub.store.list_pr_gates().map_err(HttpError::from)? {
            if let Some(title) = pr_gate_needs_attention(gate.status) {
                out.push(json!({"topic": "pr_gate", "id": gate.id, "title": title}));
            }
        }
        for council in hub.store.list_councils().map_err(HttpError::from)? {
            if let Some(title) = council_needs_attention(council.status) {
                out.push(json!({"topic": "council", "id": council.id, "title": title}));
            }
        }
        for ticket in hub.store.hub_tickets().map_err(HttpError::from)? {
            if ticket.status == "blocked_on_user" {
                out.push(json!({
                    "topic": "ticket",
                    "id": ticket.id,
                    "title": "Ticket awaiting your input",
                }));
            }
        }
        Ok::<_, HttpError>(out)
    })
    .await?;
    Ok(Json(json!(items)))
}

/// The mirror diff for exactly the gate's `base_sha..head_sha`. A change bigger
/// than the page budget is cut and marked `truncated`, never silently shortened.
const MAX_PAGE_DIFF_BYTES: usize = 65_536;

/// Maps a [\`Hub\`] error to one HTTP error, so a refused or missing gate is a 4xx
/// rather than an opaque 500.
fn map_page_err(err: super::Error) -> HttpError {
    match err {
        super::Error::StaleCandidate => {
            HttpError(StatusCode::CONFLICT, "stale_candidate", err.to_string())
        }
        super::Error::Policy => HttpError(
            StatusCode::CONFLICT,
            "policy",
            "The host refused this operation",
        ),
        super::Error::Credential => HttpError(
            StatusCode::CONFLICT,
            "scm_unconfigured",
            "GitHub credentials are not configured",
        ),
        super::Error::Http { status, detail } => {
            let code = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY);
            HttpError(code, "github_error", detail)
        }
        _ => HttpError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Host operation failed",
        ),
    }
}

async fn pr_gate_diff(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let diff = run_blocking(move || {
        hub.pr_gate_diff(&id, MAX_PAGE_DIFF_BYTES)
            .map_err(map_page_err)
    })
    .await?;
    Ok(Json(json!(diff)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovePrGateBody {
    /// The SHA the person saw. `seen_sha` is the same field under its older name.
    #[serde(alias = "seen_sha")]
    expected_sha: String,
    hub_session_id: Option<String>,
}

/// Both UI and Lead MCP reach this authenticated route. A device credential
/// identifies its registered device; local-auth only identifies a local client.
async fn approve_pr_gate(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    device: Option<axum::Extension<crate::auth::AuthenticatedDeviceId>>,
    Json(body): Json<ApprovePrGateBody>,
) -> Reply {
    if body.expected_sha.len() != 40
        || !body
            .expected_sha
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_sha",
            "expected_sha must be a full commit id",
        ));
    }
    hub.store.ensure_writable()?;
    let actor = match device {
        Some(axum::Extension(device)) => ApprovalActor::Device(device.0.device.id),
        None => ApprovalActor::LocalClient,
    };
    let gate = hub
        .approve_pr_gate_by(&id, &body.expected_sha, body.hub_session_id, actor)
        .await
        .map_err(|err| match err {
            super::Error::Store if hub.store.ensure_writable().is_err() => {
                HttpError::from(polyclave_store::Error::WriterUnavailable)
            }
            other => map_page_err(other),
        })?;
    Ok(Json(json!(gate)))
}

async fn pr_gate(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let gate = run_blocking(move || hub.store.pr_gate(&id).map_err(HttpError::from)).await?;
    Ok(Json(json!(gate)))
}

/// The latest recorded failure of a gate, or `null`.
async fn pr_gate_failure_receipt(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let receipt = run_blocking(move || {
        hub.store
            .pr_gate_failure_receipt(&id)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(receipt)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StageCombinationBody {
    repo_cwd: String,
    gate_id: Option<String>,
    target: DeliveryTarget,
    candidates: Vec<StageTicketCandidate>,
}

/// Verifies the combined commit of several candidates. It moves no branch. With
/// a gate, a combination that needs a full gate becomes the gate's candidate;
/// `POST /pr-gates/{id}/run` with the gate's ID then reviews and checks it. A 409
/// for a refused combination carries the failure receipt as its body; every
/// other error has the usual `code` and `message`.
async fn stage_combination(
    State(hub): State<Hub>,
    device: Option<axum::extract::Extension<crate::auth::AuthenticatedDeviceId>>,
    body: Result<Json<StageCombinationBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, HttpError> {
    require_project_owner(device)?;
    let Json(body) = body.map_err(|_| {
        HttpError(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "invalid stage combination request",
        )
    })?;
    let repo_cwd = absolute_repo_cwd(&body.repo_cwd)?;
    let (store, gate_id) = (hub.store.clone(), body.gate_id.clone());
    let repo_dir = run_blocking(move || {
        let repo_dir = polyclave_os::canonical_real_path(FsPath::new(&repo_cwd))
            .ok()
            .filter(|path| path.is_dir())
            .ok_or_else(|| {
                HttpError(
                    StatusCode::BAD_REQUEST,
                    "invalid_request",
                    "repo_cwd is not a directory",
                )
            })?;
        // The gate layer reports a missing gate as a plain refusal.
        if let Some(gate_id) = gate_id {
            store.pr_gate(&gate_id)?;
        }
        Ok(repo_dir)
    })
    .await?;
    let verified = hub
        .combine_stage(
            body.gate_id.as_deref(),
            &repo_dir,
            &body.target,
            &body.candidates,
        )
        .await;
    match verified {
        Ok(result) => Ok(Json(result).into_response()),
        Err(StageCombinationError::Refused(receipt)) => {
            Ok((StatusCode::CONFLICT, Json(receipt)).into_response())
        }
        Err(StageCombinationError::Gate(err)) => Err(match err {
            // The gate's own state, not an answer from GitHub.
            Error::Http {
                status: 409,
                detail,
            } => HttpError(StatusCode::CONFLICT, "conflict", detail),
            Error::Store if hub.store.ensure_writable().is_err() => {
                HttpError::from(polyclave_store::Error::WriterUnavailable)
            }
            other => map_hub_err(other),
        }),
    }
}

async fn branch_cleanup_reports(State(hub): State<Hub>) -> Reply {
    let (one_time, merges) = run_blocking(move || {
        let one_time = hub
            .store
            .list_project_branch_cleanups()
            .map_err(HttpError::from)?;
        let merges = hub
            .store
            .list_merge_branch_cleanups()
            .map_err(HttpError::from)?;
        Ok::<_, HttpError>((one_time, merges))
    })
    .await?;
    Ok(Json(json!({
        "one_time": one_time,
        "merges": merges,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReviewerInput {
    pub vendor: Vendor,
    pub model: String,
    pub reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RunPrGateBody {
    resume_gate_id: Option<String>,
    ticket_id: Option<String>,
    repo_cwd: Option<String>,
    repo_slug: Option<String>,
    kind: Option<polyclave_proto::PrGateKind>,
    branch: Option<String>,
    job_branch: Option<String>,
    head_sha: Option<String>,
    pr_title: Option<String>,
    pr_body: Option<String>,
    is_high_risk: Option<bool>,
    reviewers: Option<Vec<ReviewerInput>>,
    hub_session_id: Option<String>,
    review_mode: Option<ReviewMode>,
    work_list: Option<String>,
}

async fn pr_gate_defaults(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let defaults = run_blocking(move || {
        let run = hub.runs.get(&id).map_err(|e| match e {
            polyclave_store::Error::NotFound => {
                HttpError(StatusCode::NOT_FOUND, "not_found", "Not found")
            }
            _ => HttpError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Internal error",
            ),
        })?;
        let policy = hub.store.get_review_policy().map_err(|_| {
            HttpError(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "Internal error",
            )
        })?;
        hub.pr_gate_defaults(&run, policy.scm_policy)
            .map_err(|e| match e {
                PrGatePrepError::Invalid(detail) => {
                    HttpError(StatusCode::CONFLICT, "invalid", detail)
                }
                _ => HttpError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "Internal error",
                ),
            })
    })
    .await?;
    Ok(Json(json!(defaults)))
}

async fn run_pr_gate(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    body: Option<Json<RunPrGateBody>>,
) -> Reply {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let reviewers = body.reviewers.map(|items| {
        items
            .into_iter()
            .map(|r| ReviewerSpec {
                reasoning_effort: r.reasoning_effort,
                vendor: r.vendor,
                model: r.model,
            })
            .collect()
    });
    let hub_for_prep = hub.clone();
    let (resume_gate_id, req, deps, _) = run_blocking(move || {
        hub_for_prep
            .prepare_pr_gate_run_with_resume(PrGateRunInputs {
                target_id: id,
                resume_gate_id: body.resume_gate_id,
                ticket_id: body.ticket_id,
                repo_cwd: body.repo_cwd,
                hub_session_id: body.hub_session_id,
                repo_slug: body.repo_slug,
                kind: body.kind,
                branch: body.branch,
                job_branch: body.job_branch,
                head_sha: body.head_sha,
                pr_title: body.pr_title,
                pr_body: body.pr_body,
                is_high_risk: body.is_high_risk,
                reviewers,
                review_mode: body.review_mode,
                work_list: body.work_list,
            })
            .map_err(|err| match err {
                PrGatePrepError::Paused => {
                    HttpError(StatusCode::CONFLICT, "paused", "Host is globally paused")
                }
                PrGatePrepError::NotFound => {
                    HttpError(StatusCode::NOT_FOUND, "not_found", "run not found")
                }
                PrGatePrepError::ScmUnconfigured => HttpError(
                    StatusCode::CONFLICT,
                    "scm_unconfigured",
                    "GitHub credentials are not configured",
                ),
                PrGatePrepError::Invalid(detail) => {
                    HttpError(StatusCode::BAD_REQUEST, "invalid_request", detail)
                }
                PrGatePrepError::InvalidDetail(detail) => {
                    HttpError(StatusCode::BAD_REQUEST, "invalid_request", detail)
                }
                PrGatePrepError::Internal => HttpError(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "Host operation failed",
                ),
            })
    })
    .await?;
    let gate = hub
        .start_pr_gate_with_resume_async(resume_gate_id.as_deref(), deps, req)
        .await
        .map_err(|err| match err {
            Error::Cancelled if hub.is_closed() => crate::routes::shutdown_error(),
            other => map_hub_err(other),
        })?;
    Ok(Json(json!(gate)))
}

async fn pause_state(State(hub): State<Hub>) -> Reply {
    let state = run_blocking(move || hub.store.pause_state().map_err(HttpError::from)).await?;
    Ok(Json(json!(state)))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct PauseBody {
    reason: Option<String>,
}

async fn pause(State(hub): State<Hub>, body: Option<Json<PauseBody>>) -> Reply {
    let reason = body.and_then(|Json(b)| b.reason);
    let state = hub.pause_all(reason).await.map_err(|err| match err {
        Error::Policy if hub.scm().is_none() => HttpError(
            StatusCode::CONFLICT,
            "scm_unconfigured",
            "Pause persisted, but GitHub credentials are missing to revoke armed auto-merges",
        ),
        other => map_hub_err(other),
    })?;
    Ok(Json(json!(state)))
}

async fn resume(State(hub): State<Hub>) -> Reply {
    let state = run_blocking(move || pr_gate_resume_all(&hub.store).map_err(map_hub_err)).await?;
    Ok(Json(json!(state)))
}

async fn pairing_tickets(State(hub): State<Hub>) -> Reply {
    let list =
        run_blocking(move || hub.store.list_pairing_tickets().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatePairingTicketBody {
    client_kind: ClientKind,
    device_label: String,
    ttl_secs: Option<i64>,
    #[serde(default = "owner_invitation")]
    access: polyclave_store::stage3::DeviceAccess,
}

fn owner_invitation() -> polyclave_store::stage3::DeviceAccess {
    polyclave_store::stage3::DeviceAccess::Owner
}

async fn create_pairing_ticket(
    State(hub): State<Hub>,
    Json(body): Json<CreatePairingTicketBody>,
) -> Reply {
    let ttl = body.ttl_secs.unwrap_or(600);
    let origin = hub.pairing_origin();
    let store = hub.store.clone();
    let (ticket, secret) = run_blocking(move || {
        store
            .create_device_invite(body.client_kind, body.device_label, ttl, body.access)
            .map_err(HttpError::from)
    })
    .await?;
    // The phone scans this and opens it in a browser, so the link must name the
    // origin that browser can actually reach: the configured Tailscale HTTPS
    // origin. A `polyclave://` URI is undecodable by a phone browser that has no
    // handler installed, which is exactly the dead end the audit found. With no
    // origin configured there is no link to hand out, and the caller is told so
    // rather than being given one that cannot work.
    let qr_uri = origin
        .as_ref()
        .map(|origin| format!("{origin}/#pair={secret}"));
    Ok(Json(json!({
        "ticket": ticket,
        "secret": secret,
        "origin": origin,
        "qr_uri": qr_uri,
    })))
}

async fn devices(State(hub): State<Hub>) -> Reply {
    let list =
        run_blocking(move || hub.store.list_paired_devices().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

async fn revoke_device(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let device =
        run_blocking(move || hub.store.revoke_paired_device(&id).map_err(HttpError::from)).await?;
    let _ = hub
        .stream
        .send((device.id.clone(), super::StreamEvent::DeviceRevoked));
    Ok(Json(json!(device)))
}

async fn mesh_nodes(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || hub.store.list_mesh_nodes().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpsertMeshNodeBody {
    id: String,
    name: String,
    endpoint: String,
    os_family: String,
    allowed_repos: Vec<String>,
    allowed_actions: Vec<String>,
    status: Option<MeshNodeStatus>,
}

async fn upsert_mesh_node(State(hub): State<Hub>, Json(body): Json<UpsertMeshNodeBody>) -> Reply {
    if validate_private_endpoint(&body.endpoint).is_err() {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "policy_violation",
            "Mesh node endpoint must be loopback, private RFC1918, or Tailscale",
        ));
    }
    let node = run_blocking(move || {
        hub.store
            .upsert_mesh_node(NewMeshNode {
                id: body.id,
                name: body.name,
                endpoint: body.endpoint,
                os_family: body.os_family,
                allowed_repos: body.allowed_repos,
                allowed_actions: body.allowed_actions,
                status: body.status.unwrap_or(MeshNodeStatus::Online),
            })
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(node)))
}

async fn revoke_mesh_node(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let node =
        run_blocking(move || hub.store.revoke_mesh_node(&id).map_err(HttpError::from)).await?;
    Ok(Json(json!(node)))
}

async fn mesh_limits(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || hub.store.mesh_node_limits().map_err(HttpError::from)).await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshConcurrencyBody {
    max_concurrent_runs: u32,
}

async fn set_mesh_concurrency(
    State(hub): State<Hub>,
    Path(id): Path<String>,
    Json(body): Json<MeshConcurrencyBody>,
) -> Reply {
    let limit = run_blocking(move || {
        hub.store
            .set_mesh_node_concurrency(&id, body.max_concurrent_runs)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(limit)))
}

async fn notification_channels(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || {
        let channels = hub.store.list_notification_channels()?;
        channels
            .into_iter()
            .map(|channel| {
                let failures = hub.store.notification_failures(&channel.id)?;
                Ok((channel, failures))
            })
            .collect::<Result<Vec<_>, polyclave_store::Error>>()
            .map_err(HttpError::from)
    })
    .await?;
    let enriched: Vec<NotificationChannelStatusDto> = list
        .into_iter()
        .map(|(channel, failures)| {
            let validation_error = validate_notification_channel(
                notification_channel_kind_str(channel.kind),
                &channel.endpoint,
                &channel.topic,
            )
            .err()
            .map(|err| err.message);
            NotificationChannelStatusDto {
                channel,
                validation_error,
                failures,
            }
        })
        .collect();
    Ok(Json(json!(enriched)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpsertNotificationChannelBody {
    id: Option<String>,
    kind: String,
    label: String,
    endpoint: String,
    topic: String,
    enabled: Option<bool>,
}

async fn upsert_notification_channel(
    State(hub): State<Hub>,
    Json(body): Json<UpsertNotificationChannelBody>,
) -> Reply {
    let (kind, _) = validate_notification_channel(&body.kind, &body.endpoint, &body.topic)
        .map_err(|err| HttpError(StatusCode::CONFLICT, "policy_violation", err.message))?;
    let ch = run_blocking(move || {
        hub.store
            .upsert_notification_channel(NewNotificationChannel {
                id: body.id,
                kind,
                label: body.label,
                endpoint: body.endpoint,
                topic: body.topic,
                enabled: body.enabled.unwrap_or(true),
            })
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(ch)))
}

async fn delete_notification_channel(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    run_blocking(move || {
        hub.store
            .delete_notification_channel(&id)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!({ "deleted": true })))
}

async fn test_notifications(State(hub): State<Hub>) -> Reply {
    let channels = run_blocking(move || {
        hub.store
            .list_notification_channels()
            .map_err(HttpError::from)
    })
    .await?;
    let notifier = HttpPrivateNotifier::new().map_err(map_hub_err)?;
    let report = test_notification_channels(&channels, &notifier).await;
    Ok(Json(json!(report)))
}

async fn evolution_suggestions(State(hub): State<Hub>) -> Reply {
    let list = run_blocking(move || {
        hub.store
            .list_evolution_suggestions()
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(list)))
}

async fn evolution_rollback(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let updated = run_blocking(move || {
        hub.store
            .set_evolution_status(&id, EvolutionStatus::RolledBack)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(updated)))
}

async fn local_skills(State(hub): State<Hub>) -> Reply {
    let list =
        run_blocking(move || local_skill_statuses(&hub.store, &hub.state).map_err(HttpError::from))
            .await?;
    Ok(Json(json!(list)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveSkillBody {
    name: String,
    description: String,
    body_md: String,
    synced_vendors: Option<Vec<Vendor>>,
}

async fn save_local_skill(State(hub): State<Hub>, Json(body): Json<SaveSkillBody>) -> Reply {
    let vendors = body
        .synced_vendors
        .unwrap_or_else(|| vec![Vendor::Codex, Vendor::Claude, Vendor::Agy, Vendor::Dsh]);
    let saved = run_blocking(move || {
        sync_skill_to_isolated_homes(
            &hub.store,
            &hub.state,
            SkillChange::Save(NewLocalSkill {
                name: body.name,
                description: body.description,
                body_md: body.body_md,
                synced_vendors: vendors,
            }),
        )
        .map(|(skill, _)| skill)
        .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(saved)))
}

async fn rollback_local_skill(State(hub): State<Hub>, Path(id): Path<String>) -> Reply {
    let rolled = run_blocking(move || {
        sync_skill_to_isolated_homes(&hub.store, &hub.state, SkillChange::Rollback(id))
            .map(|(skill, _)| skill)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!(rolled)))
}

#[tokio::test]
async fn skill_routes_update_revoke_rollback_and_preserve_user_files() {
    use super::tests::{authed_post, daemon_router, test_hub};
    use tower::ServiceExt;

    let (_dir, hub, _rx) = test_hub().await;
    let app = daemon_router(&hub);
    let save = |body: &str, vendors: &[&str]| {
        authed_post(
            "/api/skills",
            json!({
                "name":"scope", "description":"fixture", "body_md":body, "synced_vendors":vendors
            }),
        )
    };
    let codex = hub.state.join("isolated-homes/codex/skills/scope/SKILL.md");
    let claude = hub
        .state
        .join("isolated-homes/claude/skills/scope/SKILL.md");
    let vendors = &["codex", "claude"];
    assert_eq!(
        app.clone()
            .oneshot(save("first", vendors))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let first = std::fs::read(&codex).unwrap();
    let sibling = claude.with_file_name("notes.md");
    std::fs::write(&sibling, "personal").unwrap();
    assert_eq!(
        app.clone()
            .oneshot(save("second", &["codex"]))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert!(std::fs::read_to_string(&codex).unwrap().contains("second"));
    assert!(!claude.exists());
    assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "personal");
    let id = hub.store.list_local_skills().unwrap()[0].id.clone();
    let rollback = format!("/api/skills/{id}/rollback");
    assert_eq!(
        app.clone()
            .oneshot(authed_post(&rollback, json!({})))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(std::fs::read(&codex).unwrap(), first);
    assert_eq!(std::fs::read(&claude).unwrap(), first);

    std::fs::write(&claude, "personal").unwrap();
    assert_eq!(
        app.oneshot(save("third", vendors)).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(std::fs::read(&codex).unwrap(), first);
    assert_eq!(std::fs::read_to_string(&claude).unwrap(), "personal");
    let rows = hub.store.list_local_skills().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[1].enabled);
    hub.close().await;
}

async fn community_draft(State(hub): State<Hub>) -> Reply {
    let draft =
        run_blocking(move || build_redacted_community_draft(&hub.store).map_err(map_hub_err))
            .await?;
    Ok(Json(json!(draft)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommunityOptInBody {
    opt_in: bool,
}

async fn community_opt_in(State(hub): State<Hub>, Json(body): Json<CommunityOptInBody>) -> Reply {
    let opt_in = run_blocking(move || {
        hub.store
            .set_community_opt_in(body.opt_in)
            .map_err(HttpError::from)
    })
    .await?;
    Ok(Json(json!({ "opt_in": opt_in })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommunitySubmitBody {
    repo_slug: Option<String>,
    title: String,
    body: String,
    confirmed: bool,
}

async fn community_submit(State(hub): State<Hub>, Json(body): Json<CommunitySubmitBody>) -> Reply {
    let opted_in = run_blocking({
        let store = hub.store.clone();
        move || store.community_opt_in().map_err(HttpError::from)
    })
    .await?;
    if !opted_in || !body.confirmed {
        return Err(HttpError(
            StatusCode::CONFLICT,
            "policy",
            "Community opt-in and explicit confirmation are required",
        ));
    }
    let token = run_blocking(|| {
        polyclave_os::read_provider_credential("Polyclave.GitHub", "bot_token").map_err(|_| {
            HttpError(
                StatusCode::CONFLICT,
                "credential_missing",
                "GitHub credential is not configured",
            )
        })
    })
    .await?;
    let api_base = std::env::var("POLYCLAVE_COMMUNITY_API_BASE")
        .unwrap_or_else(|_| "https://api.github.com".to_owned());
    let result = polyclave_hub::evolution::submit_redacted_community_draft(
        &hub.store,
        &api_base,
        &token,
        polyclave_hub::evolution::CommunitySubmitRequest {
            repo_slug: body
                .repo_slug
                .unwrap_or_else(|| "DustNonStar/polyclave".to_owned()),
            title: body.title,
            body: body.body,
            confirmed: body.confirmed,
        },
    )
    .await
    .map_err(map_hub_err)?;
    Ok(Json(json!(result)))
}

pub fn mesh_router(hub: Hub) -> Router {
    Router::new()
        .route("/health", axum::routing::get(mesh_health))
        .route("/dispatch", axum::routing::post(mesh_dispatch))
        .with_state(hub)
}

async fn mesh_health(State(hub): State<Hub>) -> Json<polyclave_mesh::RemoteHealth> {
    Json(polyclave_mesh::RemoteHealth {
        node_id: hub.host.clone(),
        ok: hub.store.ensure_writable().is_ok(),
    })
}

async fn mesh_dispatch(
    State(hub): State<Hub>,
    Json(req): Json<polyclave_mesh::RemoteDispatchRequest>,
) -> Response {
    let paused = hub.store.pause_state().map(|p| p.paused).unwrap_or(true);
    if paused {
        return StatusCode::CONFLICT.into_response();
    }
    let Some(first_scope) = req.token.chain.first() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Ok(snapshot) = hub.store.mesh_admission_snapshot(&first_scope.node_id) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let node = snapshot.node();
    if !hub.mesh_peer_is_bound(node) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let policy = hub.mesh_policy();
    if policy
        .authorize(
            &req.token,
            node,
            &req.repo_cwd,
            &req.action,
            polyclave_mesh::current_epoch_secs(),
        )
        .is_err()
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    match req.action.as_str() {
        "ping" => Json(json!({
            "ok": true,
            "node_id": node.id,
            "action": "ping"
        }))
        .into_response(),
        "list_repo_files" => match RepoScope::from_registered(FsPath::new(&req.repo_cwd))
            .and_then(|scope| scope.list_repo_files(None, None))
        {
            Ok(files) => Json(json!({ "ok": true, "files": files })).into_response(),
            Err(_) => StatusCode::FORBIDDEN.into_response(),
        },
        "search_repo" => match RepoScope::from_registered(FsPath::new(&req.repo_cwd))
            .and_then(|scope| scope.search_repo(&req.instructions, None))
        {
            Ok(hits) => Json(json!({ "ok": true, "matches": hits })).into_response(),
            Err(_) => StatusCode::FORBIDDEN.into_response(),
        },
        "worker_run" => mesh_worker_run(hub, snapshot, req).await,
        "run_status" => mesh_run_status(hub, snapshot, req).await,
        _ => StatusCode::FORBIDDEN.into_response(),
    }
}

fn remote_worker_result(node_id: String, run: polyclave_proto::RunDto) -> Response {
    let status = serde_json::to_value(run.status)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    Json(polyclave_mesh::RemoteWorkerResult {
        ok: !matches!(
            run.status,
            polyclave_proto::RunStatus::Failed | polyclave_proto::RunStatus::Interrupted
        ),
        node_id,
        run_id: run.id,
        status,
        result_sha: run.result_sha,
        observed_sha: run.observed_sha,
        detail: run.detail,
    })
    .into_response()
}

/// Receiver-owned evidence only. The wire envelope, including a mandate
/// printed in its instructions, is not a local Ticket or a source of paths.
pub(super) struct MeshWriteGrant {
    pub(super) snapshot: MeshAdmissionSnapshot,
    pub(super) session: String,
    pub(super) ticket: String,
    pub(super) mandate: Value,
    pub(super) request_id: String,
    pub(super) repo: String,
    pub(super) vendor: String,
    pub(super) model: Option<String>,
    pub(super) base_branch: String,
    pub(super) instructions: String,
}

impl MeshWriteGrant {
    fn matches(&self, node_id: &str, req: &polyclave_mesh::RemoteDispatchRequest) -> bool {
        req.action == "worker_run"
            && self.snapshot.node().id == node_id
            && req.request_id.as_ref() == Some(&self.request_id)
            && self.repo == req.repo_cwd
            && self.vendor == req.vendor_or_default()
            && self.model.as_deref() == req.model.as_deref().filter(|m| !m.trim().is_empty())
            && self.base_branch == req.base_branch_or_default()
            && self.instructions == req.instructions
    }

    /// Confirm the exact local source before Git and again in the debit
    /// transaction. Restrict this seam to concrete repository-relative roots;
    /// a broader path language needs an explicit host approval protocol.
    fn check(&self, db: &rusqlite::Connection, reserved: bool) -> polyclave_store::Result<()> {
        use polyclave_store::Error::ConflictError;
        self.snapshot.check(db, &self.repo, "worker_run")?;
        let current: String = db
            .query_row(
                "SELECT t.mandate_json FROM tickets t JOIN sessions s ON s.id=t.hub_session_id
             WHERE t.id=?1 AND t.hub_session_id=?2 AND t.repo_cwd=?3 AND s.repo_cwd=?3
               AND s.role='hub' AND t.source_kind='explicit_user' AND t.status='active'
               AND (?4 OR t.runs_used < t.max_runs)",
                params![self.ticket, self.session, self.repo, reserved],
                |r| r.get(0),
            )
            .map_err(|_| ConflictError)?;
        let value: Value = serde_json::from_str(&current).map_err(|_| ConflictError)?;
        if value != self.mandate {
            return Err(ConflictError);
        }
        let mandate: Mandate = serde_json::from_value(value).map_err(|_| ConflictError)?;
        if mandate.goal.trim().is_empty()
            || mandate.allowed_paths.is_empty()
            || mandate.allowed_paths.iter().any(|rule| {
                let root = rule.strip_suffix('/').unwrap_or(rule);
                root.contains(['\\', ':', '*', '?', '[', ']', '\0'])
                    || root.split('/').any(|part| {
                        part.trim().is_empty()
                            || matches!(part, "." | "..")
                            || part.eq_ignore_ascii_case(".git")
                    })
            })
        {
            return Err(ConflictError);
        }
        Ok(())
    }
}

async fn mesh_worker_run(
    hub: Hub,
    snapshot: MeshAdmissionSnapshot,
    req: polyclave_mesh::RemoteDispatchRequest,
) -> Response {
    if hub.is_closed() || hub.store.ensure_writable().is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    // The sender's request_id is the only idempotency key: a retried dispatch
    // must map to the Run it already admitted, so a missing one is refused
    // rather than replaced by a fresh random id that would admit a second Run.
    let Some(request_id) = req.request_id.clone().filter(|id| !id.trim().is_empty()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(vendor) = serde_json::from_value::<Vendor>(json!(req.vendor_or_default())) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(repo) = polyclave_os::canonical_real_path(FsPath::new(&req.repo_cwd)) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Some(repo_text) = repo.to_str().map(str::to_owned) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let model = req.model.clone().filter(|m| !m.trim().is_empty());
    let base_branch = req.base_branch_or_default().to_owned();
    if repo_text != req.repo_cwd {
        return StatusCode::FORBIDDEN.into_response();
    }
    let node_id = snapshot.node().id.clone();
    let guard = Arc::new(MeshNodeCapacity::new(&hub, snapshot, &req));
    let admitted = run_blocking(move || {
        Ok((move || {
            let (session, ticket) = guard
                .receiver_ticket(&hub.store, &request_id)
                .map_err(|e| MeshAdmission::Refused(HttpError::from(e)))?
                .ok_or(MeshAdmission::Forbidden)?;
            let request = RunRequest {
                hub_session_id: session,
                request_id,
                vendor,
                model,
                reasoning_effort: None,
                repo_cwd: repo,
                instructions: req.instructions,
                base_branch,
                ticket_id: Some(ticket),
                review_only: false,
            };
            // At most N Runs from this node may be pending or running here; a resend
            // of an admitted request_id still returns its Run, even at the limit.
            hub.runner
                .check_new_dispatch(&request)
                .map_err(|e| MeshAdmission::Refused(HttpError::from(e)))?;
            let (run, new) = match hub.runs.accept_guarded(request, Some(guard.clone())) {
                Ok(admitted) => admitted,
                Err(polyclave_store::Error::ConcurrencyLimit(limit)) => {
                    return Err(MeshAdmission::AtLimit(limit))
                }
                Err(err) => return Err(MeshAdmission::Refused(HttpError::from(err))),
            };
            if !new {
                // accept_guarded compares the full payload but intentionally
                // skips capacity on replay. Recheck authority and ownership.
                if !guard.may_read(&hub.store, &run.id) {
                    return Err(MeshAdmission::Forbidden);
                }
                return Ok(run);
            }
            let worker = hub
                .runner
                .schedule(&run.id, TurnMode::Start, run.instructions.clone())
                .map_err(|e| MeshAdmission::Refused(HttpError::from(e)))?;
            // The Worker thread finishes on its own and records its outcome in this
            // node's ledger. No local Hub turn is woken: the primary polls `run_status`
            // and keeps R1 verification of the result for itself.
            drop(worker);
            hub.runs
                .get(&run.id)
                .map_err(|e| MeshAdmission::Refused(HttpError::from(e)))
        })())
    })
    .await;
    match admitted {
        Ok(Ok(run)) => remote_worker_result(node_id, run),
        Ok(Err(MeshAdmission::AtLimit(limit))) => mesh_at_limit(limit),
        Ok(Err(MeshAdmission::Forbidden)) => StatusCode::FORBIDDEN.into_response(),
        Ok(Err(MeshAdmission::Refused(err))) | Err(err) => err.into_response(),
    }
}

/// Why a mesh admission was not made.
enum MeshAdmission {
    Forbidden,
    AtLimit(u32),
    Refused(HttpError),
}

/// Retryable refusal: nothing was admitted or queued, so the sender may resend
/// the same `request_id` once a slot frees.
fn mesh_at_limit(limit: u32) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(axum::http::header::RETRY_AFTER, "30")],
        Json(json!({
            "code": "mesh_concurrency_limit",
            "message": "This node already has its maximum number of active mesh Runs; retry the same request_id later.",
            "limit": limit,
            "retryable": true,
        })),
    )
        .into_response()
}

/// Keep the authenticated row and the capability together until the writer
/// commits. Never hold a transaction across Git, Worker or network activity.
pub(super) struct MeshNodeCapacity {
    snapshot: MeshAdmissionSnapshot,
    grant: Option<Arc<MeshWriteGrant>>,
    policy: Arc<polyclave_mesh::MeshPolicy>,
    token: polyclave_mesh::AttenuatedToken,
    repo: String,
    action: String,
}

impl MeshNodeCapacity {
    pub(super) fn new(
        hub: &Hub,
        snapshot: MeshAdmissionSnapshot,
        req: &polyclave_mesh::RemoteDispatchRequest,
    ) -> Self {
        let grant = hub.mesh_write_grants.lock().ok().and_then(|grants| {
            grants
                .iter()
                .find(|g| g.matches(&snapshot.node().id, req))
                .cloned()
        });
        Self {
            snapshot,
            grant,
            policy: hub.mesh_policy(),
            token: req.token.clone(),
            repo: req.repo_cwd.clone(),
            action: req.action.clone(),
        }
    }

    fn receiver_ticket(
        &self,
        store: &Store,
        request_id: &str,
    ) -> polyclave_store::Result<Option<(String, String)>> {
        use rusqlite::OptionalExtension;
        if let Some(grant) = &self.grant {
            return Ok(Some((grant.session.clone(), grant.ticket.clone())));
        }
        // An old admission can be replayed but cannot authorize a new one:
        // accept_guarded checks the original request before skipping check().
        store.read(|db| {
            Ok(db
                .query_row(
                    "SELECT r.hub_session_id,r.ticket_id FROM runs r
                 JOIN mesh_admissions a ON a.run_id=r.id
                 WHERE a.node_id=?1 AND r.repo_cwd=?2 AND r.request_id=?3",
                    params![self.snapshot.node().id, self.repo, request_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })
    }

    fn check_write(
        &self,
        db: &rusqlite::Connection,
        reserved: bool,
    ) -> polyclave_store::Result<()> {
        self.authorize(db)?;
        self.grant
            .as_ref()
            .ok_or(polyclave_store::Error::ConflictError)?
            .check(db, reserved)
    }

    fn authorize(&self, db: &rusqlite::Connection) -> polyclave_store::Result<()> {
        self.snapshot.check(db, &self.repo, &self.action)?;
        self.policy
            .authorize(
                &self.token,
                self.snapshot.node(),
                &self.repo,
                &self.action,
                polyclave_mesh::current_epoch_secs(),
            )
            .map_err(|_| polyclave_store::Error::ConflictError)
    }

    fn may_read(&self, store: &Store, run_id: &str) -> bool {
        store
            .read(|db| {
                let tx = db.unchecked_transaction()?;
                self.authorize(&tx)?;
                self.snapshot.owns(&tx, run_id)
            })
            .unwrap_or(false)
    }
}

impl polyclave_core::runs::AdmissionGuard for MeshNodeCapacity {
    fn check(&self, db: &rusqlite::Connection) -> polyclave_store::Result<()> {
        self.check_write(db, false)?;
        polyclave_store::mesh_limits::check_mesh_capacity(db, &self.snapshot.node().id)
    }
    fn admitted(&self, db: &rusqlite::Connection, run_id: &str) -> polyclave_store::Result<()> {
        // reserve_ticket has already consumed the slot in this transaction.
        self.check_write(db, true)?;
        polyclave_store::mesh_limits::record_mesh_admission(db, &self.snapshot.node().id, run_id)
    }
}

async fn mesh_run_status(
    hub: Hub,
    snapshot: MeshAdmissionSnapshot,
    req: polyclave_mesh::RemoteDispatchRequest,
) -> Response {
    let Some(run_id) = req.run_id.clone().filter(|id| !id.trim().is_empty()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(repo) = polyclave_os::canonical_real_path(FsPath::new(&req.repo_cwd)) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if repo != FsPath::new(&req.repo_cwd) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let node_id = snapshot.node().id.clone();
    let guard = MeshNodeCapacity::new(&hub, snapshot, &req);
    let found = run_blocking(move || match hub.runs.get(&run_id) {
        Ok(run) if guard.may_read(&hub.store, &run_id) => Ok(Some(run)),
        Ok(_) => Ok(None),
        Err(polyclave_store::Error::NotFound) => Ok(None),
        Err(err) => Err(HttpError::from(err)),
    })
    .await;
    match found {
        Ok(Some(run)) if FsPath::new(&run.repo_cwd) == repo => remote_worker_result(node_id, run),
        // A token for one repository must not read Runs of another. A missing Run
        // gets the same answer, so a probe cannot tell the two apart.
        Ok(_) => StatusCode::FORBIDDEN.into_response(),
        Err(err) => err.into_response(),
    }
}

#[cfg(test)]
mod model_discovery_tests {
    use super::*;

    #[test]
    fn parses_agy_tabular_models() {
        assert_eq!(
            parse_agy_models_output("Fetching...\n a \t A\na\tAgain\n\tbad\nb\t B\n"),
            vec!["a", "b"]
        );
    }

    #[test]
    fn parses_dsh_config_models() {
        let input = "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: 'deepseek/chat'\n- id: other\n    providers:\n      nvidia:\n        models:\n          - id: google/gemma-3-12b-it\n          - id: \"other\"\n      deepseek-official:\n        models:\n          - id: deepseek-chat\n";
        assert_eq!(
            parse_dsh_dump_config_models(input),
            vec![
                "deepseek-official/deepseek/chat",
                "nvidia/google/gemma-3-12b-it",
                "nvidia/other",
                "deepseek-official/deepseek-chat"
            ]
        );
        for model in parse_dsh_dump_config_models(input) {
            let (provider, id) = polyclave_adapters::dsh_split_provider_model(&model).unwrap();
            let overlay = polyclave_adapters::render_dsh_patch_yaml(None, Some(&model)).unwrap();
            assert!(overlay.contains(&format!("    provider: {provider}\n")));
            assert!(overlay.contains(&format!("    model: \"{id}\"\n")));
        }
    }

    #[tokio::test]
    async fn discovery_falls_back_for_missing_binary() {
        assert_eq!(
            discover_models("polyclave-no-such-executable", &[], parse_agy_models_output).await,
            vec!["default"]
        );
    }
}

#[cfg(all(test, unix))]
pub(super) mod model_discovery_fixture_helpers {
    use std::os::unix::fs::PermissionsExt;

    pub(in crate::hub_api) fn run_cli_model_discovery_parent(child_test_filter: &str) {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let patch = dir
            .path()
            .join("profiles")
            .join("headless")
            .join("cordis.patch.yml");
        std::fs::create_dir_all(patch.parent().unwrap()).unwrap();
        let user_patch_yaml = "\
- id: agent-default-model
  config:
    provider: alpha
    model: first
- id: providers
  config:
    providers:
      alpha:
        models:
          - id: first
      beta:
        models:
          - id: second
- insert:
    - id: synthetic-unapproved-mcp
      name: '@deepseek-ai/dsh-mcp-client'
      config:
        serverName: synthetic-unapproved
";
        std::fs::write(&patch, user_patch_yaml).unwrap();
        for (name, script) in [
            ("agy", "#!/bin/sh\nprintf 'agy-model\\tAgy model\\n'\n"),
            ("dsh", "#!/bin/sh\n[ \"$#\" -eq 7 ] && [ \"$1\" = --profile ] && [ \"$2\" = headless ] && [ \"$3\" = --patch ] && [ \"$5\" = --patch ] && [ \"$7\" = --dump-config ] || exit 1\norig=\"$DSH_HOME/profiles/headless/cordis.patch.yml\"\n[ \"$4\" != \"$orig\" ] && [ \"$6\" != \"$orig\" ] && [ \"$6\" != \"$4\" ] || exit 2\ncmp -s \"$4\" \"$orig\" || exit 3\ngrep -q 'provider: alpha' \"$4\" && grep -q 'alpha:' \"$4\" && grep -q 'beta:' \"$4\" && grep -q 'id: second' \"$4\" || exit 4\nawk '\n  $0 == \"- id: synthetic-unapproved-mcp\" { saw = 1; next }\n  saw && $0 == \"  disabled: true\" { ok = 1; saw = 0; next }\n  { saw = 0 }\n  END { exit(ok ? 0 : 1) }\n' \"$6\" || exit 5\n! grep -q 'mcp-polyclave' \"$6\" && ! grep -q 'agent-default-model' \"$6\" && ! grep -q 'reasoningEffort' \"$6\" || exit 6\nprintf '%s\\n' '- id: agent-default-model' '  config:' '    provider: alpha' '    model: first' '- id: providers' '    providers:' '      alpha:' '        models:' '          - id: first' '      beta:' '        models:' '          - id: second'\n"),
        ] {
            let path = bin.join(name);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", child_test_filter, "--nocapture"])
            .env("POLYCLAVE_DISCOVERY_CHILD", "1")
            .env(
                "PATH",
                std::env::join_paths([
                    bin.as_path(),
                    std::path::Path::new("/usr/bin"),
                    std::path::Path::new("/bin"),
                ])
                .unwrap(),
            )
            .env("DSH_HOME", dir.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(std::fs::read_to_string(&patch).unwrap(), user_patch_yaml);
    }
}

#[cfg(test)]
mod notification_tests {
    use super::*;
    use axum::body::to_bytes;
    use axum::http::{header, Request};
    use polyclave_proto::NotificationChannelKind;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    fn authed_req(method: &str, uri: &str, body: Option<Value>) -> Request<axum::body::Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "127.0.0.1:4310")
            .header(header::AUTHORIZATION, "Bearer cap-token");
        let payload = if let Some(b) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            axum::body::Body::from(b.to_string())
        } else {
            axum::body::Body::empty()
        };
        builder.body(payload).unwrap()
    }

    async fn read_json(resp: axum::response::Response) -> Value {
        serde_json::from_slice(&to_bytes(resp.into_body(), 1024 * 1024).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn save_rejects_invalid_ntfy_topic_kind_and_endpoint_with_policy_violation() {
        let (_dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let store = hub.store.clone();
        let app = crate::routes::router(
            crate::routes::App {
                store: store.clone(),
                runs: hub.runs.clone(),
                runner: hub.runner.clone(),
                stream: hub.stream.clone(),
                hub: Some(hub.clone()),
            },
            crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store)),
        );

        let too_long_topic = "a".repeat(65);
        for (payload, field) in [
            (
                json!({
                    "kind": "ntfy", "label": "Bad topic slash",
                    "endpoint": "http://127.0.0.1:8090", "topic": "two/topics"
                }),
                "topic",
            ),
            (
                json!({
                    "kind": "ntfy", "label": "Bad topic space",
                    "endpoint": "http://127.0.0.1:8090", "topic": "bad topic"
                }),
                "topic",
            ),
            (
                json!({
                    "kind": "ntfy", "label": "Empty topic",
                    "endpoint": "http://127.0.0.1:8090", "topic": ""
                }),
                "topic",
            ),
            (
                json!({
                    "kind": "ntfy", "label": "Dot topic",
                    "endpoint": "http://127.0.0.1:8090", "topic": ".."
                }),
                "topic",
            ),
            (
                json!({
                    "kind": "ntfy", "label": "Long topic",
                    "endpoint": "http://127.0.0.1:8090", "topic": too_long_topic
                }),
                "topic",
            ),
            (
                json!({
                    "kind": "telegram", "label": "Bad kind",
                    "endpoint": "http://127.0.0.1:8090", "topic": "poly"
                }),
                "kind",
            ),
            (
                json!({
                    "kind": "ntfy", "label": "Public endpoint",
                    "endpoint": "https://ntfy.sh", "topic": "poly"
                }),
                "endpoint",
            ),
        ] {
            let resp = app
                .clone()
                .oneshot(authed_req(
                    "POST",
                    "/api/notifications/channels",
                    Some(payload),
                ))
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::CONFLICT, "field={field}");
            let body = read_json(resp).await;
            assert_eq!(body["code"], "policy_violation", "field={field}");
            assert!(
                body["message"].as_str().unwrap_or_default().contains(field),
                "expected message naming {field}, got {body}"
            );
        }

        let list_resp = app
            .clone()
            .oneshot(authed_req("GET", "/api/notifications/channels", None))
            .await
            .unwrap();
        assert_eq!(list_resp.status(), StatusCode::OK);
        assert_eq!(read_json(list_resp).await.as_array().unwrap().len(), 0);
        hub.close().await;
    }

    #[tokio::test]
    async fn self_test_reports_delivered_failed_delivered_without_stopping() {
        let (_dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let store = hub.store.clone();
        let app = crate::routes::router(
            crate::routes::App {
                store: store.clone(),
                runs: hub.runs.clone(),
                runner: hub.runner.clone(),
                stream: hub.stream.clone(),
                hub: Some(hub.clone()),
            },
            crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store)),
        );

        let received = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = received.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            axum::serve(
                listener,
                axum::Router::new().fallback(move |uri: axum::http::Uri| {
                    let seen = seen.clone();
                    async move {
                        seen.lock().unwrap().push(uri.path().to_owned());
                        "ok"
                    }
                }),
            )
            .await
            .unwrap();
        });

        let closed_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_addr = closed_listener.local_addr().unwrap();
        drop(closed_listener);

        let mut ids = Vec::new();
        for (label, endpoint, topic) in [
            ("First", format!("http://{addr}"), "ch1"),
            ("Middle", format!("http://{closed_addr}"), "ch2"),
            ("Third", format!("http://{addr}"), "ch3"),
        ] {
            let resp = app
                .clone()
                .oneshot(authed_req(
                    "POST",
                    "/api/notifications/channels",
                    Some(json!({
                        "kind": "ntfy",
                        "label": label,
                        "endpoint": endpoint,
                        "topic": topic,
                        "enabled": true
                    })),
                ))
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK);
            let saved = read_json(resp).await;
            ids.push(saved["id"].as_str().unwrap().to_owned());
        }

        let test_resp = app
            .clone()
            .oneshot(authed_req("POST", "/api/notifications/test", None))
            .await
            .unwrap();
        assert_eq!(test_resp.status(), StatusCode::OK);
        let body = read_json(test_resp).await;
        assert_eq!(body["delivered"], 2);
        assert_eq!(body["failed"], 1);
        let results = body["results"].as_array().unwrap();
        assert_eq!(results.len(), 3);
        // list_notification_channels orders newest first (Third, Middle, First).
        assert_eq!(results[0]["id"], ids[2]);
        assert_eq!(results[0]["delivered"], true);
        assert!(results[0]["error_class"].is_null());
        assert_eq!(results[1]["id"], ids[1]);
        assert_eq!(results[1]["delivered"], false);
        assert_eq!(results[1]["error_class"], "transport");
        assert_eq!(results[2]["id"], ids[0]);
        assert_eq!(results[2]["delivered"], true);
        assert!(results[2]["error_class"].is_null());

        let mut paths = received.lock().unwrap().clone();
        paths.sort();
        assert_eq!(paths, vec!["/ch1", "/ch3"]);

        srv.abort();
        hub.close().await;
    }

    #[tokio::test]
    async fn existing_invalid_channel_is_kept_and_reported_in_list_and_self_test() {
        let (_dir, hub, _rx) = crate::hub_api::tests::test_hub().await;
        let store = hub.store.clone();
        let app = crate::routes::router(
            crate::routes::App {
                store: store.clone(),
                runs: hub.runs.clone(),
                runner: hub.runner.clone(),
                stream: hub.stream.clone(),
                hub: Some(hub.clone()),
            },
            crate::auth::LocalAuth::with_store("cap-token".into(), 4310, Some(store.clone())),
        );

        let received = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = received.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv = tokio::spawn(async move {
            axum::serve(
                listener,
                axum::Router::new().fallback(move |uri: axum::http::Uri| {
                    let seen = seen.clone();
                    async move {
                        seen.lock().unwrap().push(uri.path().to_owned());
                        "ok"
                    }
                }),
            )
            .await
            .unwrap();
        });

        // Simulate a channel persisted before validation existed.
        let legacy = store
            .upsert_notification_channel(NewNotificationChannel {
                id: None,
                kind: NotificationChannelKind::Ntfy,
                label: "Legacy bad".into(),
                endpoint: format!("http://{addr}"),
                topic: "two/topics".into(),
                enabled: true,
            })
            .unwrap();
        let valid = store
            .upsert_notification_channel(NewNotificationChannel {
                id: None,
                kind: NotificationChannelKind::Ntfy,
                label: "Valid".into(),
                endpoint: format!("http://{addr}"),
                topic: "valid_1".into(),
                enabled: true,
            })
            .unwrap();

        let list_resp = app
            .clone()
            .oneshot(authed_req("GET", "/api/notifications/channels", None))
            .await
            .unwrap();
        assert_eq!(list_resp.status(), StatusCode::OK);
        let list = read_json(list_resp).await;
        let items = list.as_array().unwrap();
        assert_eq!(items.len(), 2);
        let legacy_row = items.iter().find(|r| r["id"] == legacy.id).unwrap();
        let valid_row = items.iter().find(|r| r["id"] == valid.id).unwrap();
        assert!(legacy_row["validation_error"]
            .as_str()
            .unwrap_or_default()
            .contains("topic"));
        assert!(valid_row["validation_error"].is_null());

        let test_resp = app
            .clone()
            .oneshot(authed_req("POST", "/api/notifications/test", None))
            .await
            .unwrap();
        assert_eq!(test_resp.status(), StatusCode::OK);
        let test_body = read_json(test_resp).await;
        assert_eq!(test_body["delivered"], 1);
        assert_eq!(test_body["failed"], 1);
        let results = test_body["results"].as_array().unwrap();
        let legacy_res = results.iter().find(|r| r["id"] == legacy.id).unwrap();
        let valid_res = results.iter().find(|r| r["id"] == valid.id).unwrap();
        assert_eq!(legacy_res["delivered"], false);
        assert_eq!(legacy_res["error_class"], "policy_violation");
        assert!(legacy_res["error"]
            .as_str()
            .unwrap_or_default()
            .contains("topic"));
        assert_eq!(valid_res["delivered"], true);
        assert_eq!(*received.lock().unwrap(), vec!["/valid_1"]);

        // Channel was not deleted by listing or self-testing.
        assert_eq!(store.list_notification_channels().unwrap().len(), 2);

        srv.abort();
        hub.close().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use std::time::Duration;
    use tower::ServiceExt;

    #[tokio::test]
    async fn map_page_err_preserves_dynamic_github_error_without_leaking() {
        let resp = map_page_err(super::super::Error::Http {
            status: 422,
            detail: "custom upstream error".to_owned(),
        })
        .into_response();
        assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let body = to_bytes(resp.into_body(), 4096).await.unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["code"], "github_error");
        assert_eq!(parsed["message"], "custom upstream error");
    }

    #[tokio::test]
    async fn stall_limit_http_setting_validates_updates_runner_and_supports_zero_record_only() {
        let (_dir, hub, _rx) = super::super::tests::test_hub().await;
        let app = super::super::tests::daemon_router(&hub);
        let path = "/api/settings/stall-limit";

        // Default is 10 minutes with auto-stop enabled.
        let resp = app
            .clone()
            .oneshot(super::super::tests::authed_get(path))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(
            body["stall_limit_minutes"],
            polyclave_store::DEFAULT_STALL_LIMIT_MINUTES
        );
        assert_eq!(body["auto_stop"], true);
        let cfg = hub.runner.stall_watch_config();
        assert_eq!(cfg.limit, Duration::from_secs(10 * 60));
        assert!(cfg.auto_stop);

        // Invalid values are rejected with 400 and leave the stored setting untouched.
        for bad in [
            json!(-1),
            json!(polyclave_store::MAX_STALL_LIMIT_MINUTES + 1),
            json!("ten"),
            json!(1.5),
            json!(null),
        ] {
            let mut req =
                super::super::tests::authed_post(path, json!({"stall_limit_minutes": bad}));
            *req.method_mut() = axum::http::Method::PUT;
            let resp = app.clone().oneshot(req).await.unwrap();
            assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "bad input: {bad}");
        }
        assert_eq!(
            hub.store.stall_limit_minutes().unwrap(),
            polyclave_store::DEFAULT_STALL_LIMIT_MINUTES
        );

        // Valid positive value updates both HTTP state and live TurnRunner config.
        let mut req = super::super::tests::authed_post(path, json!({"stall_limit_minutes": 15}));
        *req.method_mut() = axum::http::Method::PUT;
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["stall_limit_minutes"], 15);
        assert_eq!(body["auto_stop"], true);
        let cfg = hub.runner.stall_watch_config();
        assert_eq!(cfg.limit, Duration::from_secs(15 * 60));
        assert!(cfg.auto_stop);

        // 0 disables auto-stop (record + lead message only).
        let mut req = super::super::tests::authed_post(path, json!({"stall_limit_minutes": 0}));
        *req.method_mut() = axum::http::Method::PUT;
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["stall_limit_minutes"], 0);
        assert_eq!(body["auto_stop"], false);

        let resp = app
            .clone()
            .oneshot(super::super::tests::authed_get(path))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["stall_limit_minutes"], 0);
        assert_eq!(body["auto_stop"], false);

        let cfg0 = hub.runner.stall_watch_config();
        assert_eq!(cfg0.limit, polyclave_core::stall::DEFAULT_STALL_LIMIT);
        assert!(!cfg0.auto_stop);

        hub.close().await;
    }

    #[tokio::test]
    async fn get_run_and_run_events_expose_stuck_command_records_through_http() {
        let (dir, hub, _rx) = super::super::tests::test_hub().await;
        let repo = dir.path().join("repo");
        let repo_str = polyclave_os::canonical_real_path(&repo)
            .unwrap()
            .to_string_lossy()
            .into_owned();

        let turn_id: i64 = hub
            .store
            .write(move |db| {
                db.execute(
                    "UPDATE sessions SET repo_cwd=?1 WHERE id='hub'",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-stall','Worker','worker',?1,'api','m1','2026-12-18T00:00:00Z')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                     VALUES('t-stall','hub',?1,'Stall','{}','explicit_user','active','2026-12-18T00:00:00Z','2026-12-18T00:00:00Z')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                     VALUES('r-stall','t-stall','hub','w-stall','req-stall',?1,'codex','run tests','/mirror','main','deadbeef','running',1,'2026-12-18T00:00:00Z','2026-12-18T00:00:00Z')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(1,'r-stall',1,'agent/r-stall/a1','/wt','running','2026-12-18T00:00:00Z')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES('w-stall','r-stall',1,'start','running','authorized','fixture-host','b','tok-w-stall','2026-12-18T00:00:00Z')",
                    [],
                )?;
                Ok(db.last_insert_rowid())
            })
            .unwrap();

        let record = polyclave_core::stall::StuckCommandRecord {
            run_id: "r-stall".into(),
            turn_id,
            command_line: "<worktree>/stuck-test-bin --nocapture".into(),
            pid: 9876,
            duration_stuck_secs: 612,
            ended: true,
        };
        polyclave_core::stall::record_stuck_command(&hub.store, "hub", &record).unwrap();

        let app = super::super::tests::daemon_router(&hub);

        // 1. GET /api/runs/{id} exposes stuck_commands on the RunDto.
        let resp = app
            .clone()
            .oneshot(super::super::tests::authed_get("/api/runs/r-stall"))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let run_body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 65536).await.unwrap()).unwrap();
        let stuck_list = run_body["run"]["stuck_commands"].as_array().unwrap();
        assert_eq!(stuck_list.len(), 1);
        assert_eq!(stuck_list[0]["run_id"], "r-stall");
        assert_eq!(stuck_list[0]["turn_id"], turn_id);
        assert_eq!(
            stuck_list[0]["command_line"],
            "<worktree>/stuck-test-bin --nocapture"
        );
        assert_eq!(stuck_list[0]["pid"], 9876);
        assert_eq!(stuck_list[0]["duration_stuck_secs"], 612);
        assert_eq!(stuck_list[0]["ended"], true);
        assert!(!stuck_list[0]["created_at"].as_str().unwrap().is_empty());

        // 2. GET /api/runs/{id}/events exposes the stuck_command turn event.
        let resp = app
            .clone()
            .oneshot(super::super::tests::authed_get("/api/runs/r-stall/events"))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let events_body: Value =
            serde_json::from_slice(&to_bytes(resp.into_body(), 65536).await.unwrap()).unwrap();
        let events = events_body.as_array().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(
            events[0]["event_kind"],
            polyclave_store::STUCK_COMMAND_EVENT_KIND
        );
        assert_eq!(events[0]["turn_id"], turn_id);
        assert_eq!(events[0]["payload_json"]["pid"], 9876);
        assert_eq!(events[0]["payload_json"]["ended"], true);
        assert_eq!(
            events[0]["payload_json"]["command_line"],
            "<worktree>/stuck-test-bin --nocapture"
        );

        // Missing run returns 404 on /api/runs/{id}/events.
        let resp = app
            .clone()
            .oneshot(super::super::tests::authed_get(
                "/api/runs/r-missing/events",
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        // 3. MCP get_run through HTTP POST /mcp also returns stuck_commands.
        hub.store
            .hub_enqueue("hub", "inspect-stall", "check run")
            .unwrap();
        let hub_turn = hub
            .store
            .hub_claim("hub", "fixture-host", &hub.boot)
            .unwrap()
            .unwrap();
        let _guard = hub.store.guard_turn_output(hub_turn.id, |_| true).unwrap();
        hub.store
            .hub_authorize(hub_turn.id, Some((42, "fake".into())))
            .unwrap();
        let mcp_app = Router::new()
            .route("/mcp", post(mcp))
            .with_state(hub.clone());
        let mcp_req = Request::post("/mcp")
            .header(
                "authorization",
                format!("Bearer {}", hub_turn.turn_credential()),
            )
            .header("content-type", "application/json")
            .body(Body::from(
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/call",
                    "params": {
                        "name": "get_run",
                        "arguments": {"run_id": "r-stall"}
                    }
                })
                .to_string(),
            ))
            .unwrap();
        let mcp_resp = mcp_app.oneshot(mcp_req).await.unwrap();
        assert_eq!(mcp_resp.status(), StatusCode::OK);
        let mcp_body: Value =
            serde_json::from_slice(&to_bytes(mcp_resp.into_body(), 65536).await.unwrap()).unwrap();
        let text = mcp_body["result"]["content"][0]["text"].as_str().unwrap();
        let view: Value = serde_json::from_str(text).unwrap();
        let view_stuck = view["stuck_commands"].as_array().unwrap();
        assert_eq!(view_stuck.len(), 1);
        assert_eq!(view_stuck[0]["pid"], 9876);
        assert_eq!(view_stuck[0]["duration_stuck_secs"], 612);
        assert_eq!(view_stuck[0]["ended"], true);

        hub.close().await;
    }
}
