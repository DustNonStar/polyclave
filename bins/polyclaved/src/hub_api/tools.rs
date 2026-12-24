#[cfg(test)]
use super::host_grants::checked_tool_list;
use super::host_grants::HostRole;
use super::*;
use polyclave_core::mirror::{JobBranchUpdate, MirrorManager};
use polyclave_hub::{
    council::{start_council as run_start_council, CouncilOptions},
    pr_gate::ReviewerSpec,
};
use polyclave_proto::ReasoningEffort;
use polyclave_store::{new_id, remote_dispatch::RemoteOutcome, Error as StoreError};
use rusqlite::OptionalExtension;

fn is_hub_control_write_tool(name: &str) -> bool {
    matches!(
        name,
        "create_or_update_ticket"
            | "dispatch_task"
            | "start_council"
            | "prepare_job_branch"
            | "run_pr_gate"
            | "dispatch_remote"
    )
}

impl Hub {
    fn check_external_hub_write_guard_sync(&self, caller: &ToolScope, name: &str) -> HubResult<()> {
        if caller.role != "hub" || !is_hub_control_write_tool(name) {
            return Ok(());
        }
        let external = self
            .store
            .is_external_hub_mode(&caller.repo)
            .map_err(|_| Error::Store)?;
        if external {
            return Err(Error::Refused(format!(
                "tool '{name}' refused: project is in external_hub control mode"
            )));
        }
        Ok(())
    }

    async fn check_external_hub_write_guard(
        &self,
        caller: &ToolScope,
        name: &str,
    ) -> HubResult<()> {
        if caller.role != "hub" || !is_hub_control_write_tool(name) {
            return Ok(());
        }
        let hub = self.clone();
        let caller = caller.clone();
        let name = name.to_owned();
        blocking(move || hub.check_external_hub_write_guard_sync(&caller, &name)).await
    }

    pub(super) async fn execute_tool(
        &self,
        caller: ToolScope,
        name: String,
        args: Value,
        stop: Stop,
    ) -> HubResult<Value> {
        stop.check()?;
        self.check_external_hub_write_guard(&caller, &name).await?;
        if matches!(
            name.as_str(),
            "start_council"
                | "run_pr_gate"
                | "dispatch_remote"
                | "list_branches"
                | "branch_commits"
                | "read_branch_file"
                | "branch_ci_runs"
        ) {
            let value = tokio::select! {
                biased;
                _ = stop.wait() => return Err(Error::Cancelled),
                res = self.call_tool(&caller, &name, args) => res?,
            };
            stop.check()?;
            return Ok(value);
        }
        let hub = self.clone();
        // Keep ownership of the blocking operation until it actually returns. Cancellation
        // must not release the turn while an admitted dispatch is still taking effect.
        blocking(move || {
            stop.check()?;
            let value = hub.tool(&caller, &name, args)?;
            stop.check()?;
            Ok(value)
        })
        .await
    }

    pub(super) async fn call_tool(
        &self,
        caller: &ToolScope,
        name: &str,
        mut args: Value,
    ) -> HubResult<Value> {
        self.lifecycle.shutdown.check()?;
        let grant = self.checked_host_grant(&caller.role)?;
        if !grant.allows_tool(name) {
            return Err(Error::Policy);
        }
        self.check_external_hub_write_guard(caller, name).await?;
        match name {
            "list_branches" | "branch_commits" | "read_branch_file" | "branch_ci_runs" => {
                let hub = self.clone();
                let caller_repo = caller.repo.clone();
                let tool_name = name.to_owned();
                let (scm, slug, args) = match blocking(move || {
                    hub.read_local_branch_data(&caller_repo, &tool_name, args)
                })
                .await?
                {
                    BranchReadStep::Ready(value) => return Ok(value),
                    BranchReadStep::GitHub { scm, slug, args } => (scm, slug, args),
                };
                let mut result =
                    scm.read_branch_data(&slug, name, &args)
                        .await
                        .map_err(|e| match e {
                            ScmError::Http {
                                op: "read-only request",
                                status: 400,
                                message,
                            } => Error::Refused(message),
                            other => Error::Refused(other.to_string()),
                        })?;
                result["source"] = json!("github");
                Ok(result)
            }
            "start_council" => {
                let hub = self.clone();
                let caller_clone = caller.clone();
                let req = blocking(move || {
                    validate_caller_repo_scope(&caller_clone.repo, &mut args)?;
                    let req_input: CouncilOptions =
                        serde_json::from_value(args).map_err(|_| Error::Policy)?;
                    if hub.store.pause_state().map_err(|_| Error::Store)?.paused {
                        return Err(Error::Policy);
                    }
                    req_input.prepare(
                        &hub.store,
                        caller_clone.repo,
                        Some(caller_clone.session),
                        |repo, seats| hub.resolve_policy_council_participants(repo, seats),
                    )
                })
                .await?;
                let council = tokio::select! {
                    biased;
                    _ = self.shutdown_requested() => return Err(Error::Cancelled),
                    result = run_start_council(&self.store, req) => result?,
                };
                serde_json::to_value(council).map_err(|_| Error::Store)
            }
            "run_pr_gate" => {
                let hub = self.clone();
                let caller_clone = caller.clone();
                let (resume_gate_id, req, deps) = blocking(move || {
                    let scope = validate_caller_repo_scope(&caller_clone.repo, &mut args)?;
                    let req_input: RunPrGateTool =
                        serde_json::from_value(args).map_err(|_| Error::Policy)?;
                    let target_id =
                        gate_tool_target(&hub.store, &caller_clone, &scope, &req_input)?;
                    let reviewers = req_input.reviewers.map(|list| {
                        list.into_iter()
                            .map(|r| ReviewerSpec {
                                reasoning_effort: r.reasoning_effort,
                                vendor: r.vendor,
                                model: r.model,
                            })
                            .collect()
                    });
                    let (resume_gate_id, req, deps, run) = hub
                        .prepare_pr_gate_run_with_resume(PrGateRunInputs {
                            target_id,
                            resume_gate_id: req_input.resume_gate_id,
                            ticket_id: req_input.ticket_id,
                            repo_cwd: Some(caller_clone.repo.clone()),
                            hub_session_id: Some(caller_clone.session.clone()),
                            repo_slug: req_input.repo_slug,
                            kind: req_input.kind,
                            branch: req_input.branch,
                            job_branch: req_input.job_branch,
                            head_sha: req_input.head_sha,
                            pr_title: req_input.pr_title,
                            pr_body: req_input.pr_body,
                            is_high_risk: req_input.is_high_risk,
                            reviewers,
                            review_mode: req_input.review_mode,
                            work_list: req_input.work_list,
                        })
                        .map_err(|err| match err {
                            PrGatePrepError::ScmUnconfigured => Error::Credential,
                            PrGatePrepError::Internal => Error::Store,
                            PrGatePrepError::Invalid(msg) => Error::Refused(msg.to_owned()),
                            PrGatePrepError::InvalidDetail(msg) => Error::Refused(msg),
                            PrGatePrepError::Paused => Error::Policy,
                            PrGatePrepError::NotFound => Error::Refused(UNKNOWN_GATE_TARGET.into()),
                        })?;
                    if run.hub_session_id != caller_clone.session
                        || scope.matches_requested(FsPath::new(&run.repo_cwd)).is_err()
                    {
                        return Err(Error::Refused(UNKNOWN_GATE_TARGET.into()));
                    }
                    Ok((resume_gate_id, req, deps))
                })
                .await?;
                let gate = self
                    .start_pr_gate_with_resume_async(resume_gate_id.as_deref(), deps, req)
                    .await?;
                serde_json::to_value(gate).map_err(|_| Error::Store)
            }
            "dispatch_remote" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct DispatchRemoteArgs {
                    node_id: String,
                    action: String,
                    #[serde(default)]
                    instructions: String,
                    #[serde(default)]
                    vendor: Option<String>,
                    #[serde(default)]
                    model: Option<String>,
                    #[serde(default)]
                    base_branch: Option<String>,
                    #[serde(default)]
                    request_id: Option<String>,
                    #[serde(default)]
                    run_id: Option<String>,
                    #[serde(default)]
                    ticket_id: Option<String>,
                }
                let input: DispatchRemoteArgs =
                    serde_json::from_value(args).map_err(|_| Error::Policy)?;
                // worker_run is idempotent only through request_id, so it must come from
                // the Hub's own request (as for dispatch_task), never be made up here: a
                // resend of the same call then reaches the Run already admitted remotely.
                if input.action == "worker_run"
                    && input
                        .request_id
                        .as_deref()
                        .is_none_or(|id| id.trim().is_empty())
                {
                    return Err(Error::Policy);
                }
                // A remote Run is charged to the primary Ticket that dispatches it,
                // under the same rules as dispatch_task.
                let worker_run = input.action == "worker_run";
                if worker_run
                    && input
                        .ticket_id
                        .as_deref()
                        .is_none_or(|id| id.trim().is_empty())
                {
                    return Err(Error::Policy);
                }
                // The ledger key stays the Hub's own request_id; the value on
                // the wire is namespaced with the calling Hub session, because
                // the receiver keys admission on (its per-repository mesh Hub
                // session, request_id) and two Hub sessions would otherwise
                // collide on a name like "fix-1". 200 leaves room for the prefix
                // under the receiver's 256-byte limit.
                let ledger_request_id = input.request_id.clone().unwrap_or_default();
                if ledger_request_id.len() > 200 {
                    return Err(Error::Policy);
                }
                let hub = self.clone();
                let caller_repo = caller.repo.clone();
                let caller_session = caller.session.clone();
                let action = input.action.clone();
                let (endpoint, req) = blocking(move || {
                    if hub.store.pause_state().map_err(|_| Error::Store)?.paused {
                        return Err(Error::Policy);
                    }
                    let snapshot = hub
                        .store
                        .mesh_admission_snapshot(&input.node_id)
                        .map_err(|_| Error::Policy)?;
                    let node = snapshot.node();
                    if !hub.mesh_peer_is_bound(node)
                        || node.status != polyclave_proto::MeshNodeStatus::Online
                        || !node.allowed_repos.iter().any(|r| r == &caller_repo)
                        || !node.allowed_actions.iter().any(|a| a == &action)
                    {
                        return Err(Error::Policy);
                    }
                    let scope = polyclave_mesh::MeshScope {
                        node_id: node.id.clone(),
                        allowed_repos: vec![caller_repo.clone()],
                        allowed_actions: vec![action.clone()],
                        expires_at_epoch: polyclave_mesh::current_epoch_secs() + 120,
                    };
                    let token = hub.mesh_policy().issue(scope).map_err(|_| Error::Policy)?;
                    let mut req = polyclave_mesh::RemoteDispatchRequest::new(
                        caller_repo.clone(),
                        action,
                        input.instructions,
                        token,
                    );
                    req.vendor = input.vendor;
                    req.model = input.model;
                    req.base_branch = input.base_branch;
                    if worker_run {
                        let ticket = input.ticket_id.as_deref().ok_or(Error::Policy)?;
                        let request_id = input.request_id.as_deref().ok_or(Error::Policy)?;
                        // Validate the mandate here, but decide first-vs-replay and
                        // budget only inside the debit transaction. A concurrent
                        // retry must not close a just-exhausted one-run Ticket.
                        let (ticket_repo, wrapped) = hub.triage.remote_ticket(
                            &caller_session,
                            ticket,
                            &caller_repo,
                            &req.instructions,
                            false,
                        )?;
                        if ticket_repo != caller_repo {
                            return Err(Error::Policy);
                        }
                        req.instructions = wrapped;
                        // One BEGIN IMMEDIATE transaction reserves runs_used and
                        // records the (session, request_id) row; a resend is free.
                        match hub.store.charge_bound_remote_dispatch(
                            &caller_session,
                            request_id,
                            ticket,
                            &ticket_repo,
                            polyclave_store::remote_dispatch::RemoteWork {
                                snapshot: &snapshot,
                                vendor: req.vendor_or_default(),
                                model: req.model.as_deref().filter(|s| !s.trim().is_empty()),
                                base_branch: req.base_branch_or_default(),
                                instructions: &req.instructions,
                            },
                        ) {
                            Ok(_) => {}
                            Err(StoreError::BudgetExceededError) => {
                                let _ = hub.store.hub_close_ticket_budget(ticket);
                                return Err(Error::Policy);
                            }
                            Err(_) => return Err(Error::Policy),
                        }
                    }
                    req.request_id = input.request_id.map(|id| format!("{caller_session}/{id}"));
                    req.run_id = input.run_id;
                    Ok((node.endpoint.clone(), req))
                })
                .await?;
                let client = polyclave_mesh::MeshClient::new().map_err(|_| Error::Transport)?;
                self.lifecycle.shutdown.check()?;
                let sent = client.dispatch(&endpoint, &req).await;
                if !worker_run {
                    return sent.map_err(|_| Error::Policy);
                }
                // Record what the receiver answered. The reservation stays in every
                // case: the Hub retries with the same request_id, which is free.
                let (outcome, run_id, detail) = match &sent {
                    Ok(value) => (
                        RemoteOutcome::Admitted,
                        value["run_id"].as_str().map(str::to_owned),
                        None,
                    ),
                    Err(polyclave_mesh::Error::Rejected(429)) => {
                        (RemoteOutcome::AtLimit, None, Some("HTTP 429".to_owned()))
                    }
                    Err(polyclave_mesh::Error::Rejected(code)) => {
                        (RemoteOutcome::Refused, None, Some(format!("HTTP {code}")))
                    }
                    Err(_) => (RemoteOutcome::Unreachable, None, None),
                };
                let hub = self.clone();
                let session = caller.session.clone();
                let _ = blocking(move || {
                    hub.store
                        .record_remote_dispatch_outcome(
                            &session,
                            &ledger_request_id,
                            outcome,
                            run_id,
                            detail,
                        )
                        .map_err(|_| Error::Store)
                })
                .await;
                match sent {
                    Ok(value) => Ok(value),
                    Err(polyclave_mesh::Error::Rejected(429)) => Err(Error::Http {
                        status: 429,
                        detail: "the node is at its concurrency limit; nothing was started. Retry later with the same request_id (not charged again)".into(),
                    }),
                    Err(_) => Err(Error::Policy),
                }
            }
            _ => {
                let hub = self.clone();
                let caller = caller.clone();
                let name = name.to_owned();
                blocking(move || hub.tool(&caller, &name, args)).await
            }
        }
    }
    fn read_local_branch_data(
        &self,
        caller_repo: &str,
        name: &str,
        args: Value,
    ) -> HubResult<BranchReadStep> {
        if name != "list_branches"
            && args.get("branch").and_then(Value::as_str).is_none()
            && self.scm().is_none()
        {
            return Err(Error::Refused("GitHub not connected".into()));
        }
        let scope = RepoScope::from_registered(FsPath::new(caller_repo))?;
        let mut local = None;
        if name != "branch_ci_runs" {
            local = polyclave_hub::local_git::read(scope.root(), name, &args).map_err(|error| {
                if error == "local git read failed" && self.scm().is_none() {
                    Error::Refused(format!("{error}; GitHub not connected"))
                } else {
                    Error::Refused(error)
                }
            })?;
            if name != "list_branches" {
                if let Some(value) = local.take() {
                    return Ok(BranchReadStep::Ready(value));
                }
            }
            let repo = scope.root().to_string_lossy().into_owned();
            let mirrors: Vec<String> = self
                .store
                .read(move |db| {
                    let mut q =
                        db.prepare("SELECT DISTINCT mirror_remote FROM runs WHERE repo_cwd=?1")?;
                    let rows = q.query_map([repo], |r| r.get(0))?;
                    Ok(rows.collect::<Result<Vec<_>, _>>()?)
                })
                .map_err(|_| Error::Store)?;
            for mirror in mirrors {
                let found =
                    polyclave_hub::local_git::read_mirror(FsPath::new(&mirror), name, &args)
                        .map_err(Error::Refused)?;
                if let Some(mut value) = found {
                    if name == "list_branches" {
                        if let Some(current) = local.as_mut() {
                            let target = current["branches"].as_array_mut().ok_or(Error::Store)?;
                            for mut item in
                                value["branches"].as_array().ok_or(Error::Store)?.clone()
                            {
                                if !target.iter().any(|old| old["name"] == item["name"])
                                    && target.len() < 100
                                {
                                    item["source"] = json!("mirror");
                                    target.push(item);
                                } else if target.len() >= 100 {
                                    current["truncated"] = json!(true);
                                    break;
                                }
                            }
                            if value["truncated"] == true {
                                current["truncated"] = json!(true);
                            }
                        }
                    } else {
                        value["source"] = json!("mirror");
                        return Ok(BranchReadStep::Ready(value));
                    }
                }
            }
            if let Some(value) = local.as_ref() {
                if !value["branches"].as_array().is_none_or(Vec::is_empty)
                    || value["truncated"] == true
                {
                    return Ok(BranchReadStep::Ready(value.clone()));
                }
            }
        }
        let snapshot = self.runs.git.origin_snapshot(scope.root());
        let slug = match snapshot.urls.as_slice() {
            [url] => polyclave_hub::publish_origin::github_slug(url),
            _ => None,
        }
        .map(|(owner, repo)| format!("{owner}/{repo}"));
        if slug.is_some() && self.scm().is_none() {
            if let Some(value) = local {
                return Ok(BranchReadStep::Ready(value));
            }
            return Err(Error::Refused("GitHub not connected".into()));
        }
        let (Some(scm), Some(slug)) = (self.scm(), slug) else {
            if name == "branch_ci_runs" {
                let branch = args["branch"].as_str().ok_or(Error::Policy)?;
                if !polyclave_hub::scm::valid_branch_name(branch) || branch.len() > 200 {
                    return Err(Error::Policy);
                }
                let mut result = json!({"source":"local", "message":"no CI for this project; see the host verification of the Run", "runs":[], "truncated":false});
                let reference = polyclave_hub::local_git::read(
                    scope.root(),
                    "list_branches",
                    &json!({"prefix":branch}),
                )
                .map_err(Error::Refused)?
                .and_then(|v| {
                    v["branches"]
                        .as_array()
                        .and_then(|items| items.iter().find(|v| v["name"] == branch).cloned())
                });
                if let Some(reference) = &reference {
                    result["commit_time"] = reference["commit_time"].clone();
                }
                if let Some(run_id) = branch.strip_prefix("polyclave/") {
                    let run_id = run_id.to_owned();
                    let repo = scope.root().to_string_lossy().into_owned();
                    let head = reference.and_then(|r| r["sha"].as_str().map(str::to_owned));
                    let check = self.store.read(move |db| {
                        db.query_row("SELECT t.sha,t.status,t.summary,t.recorded_at FROM runs r JOIN test_results t ON t.run_id=r.id AND t.sha=?3 AND t.source='host_run' WHERE r.id=?1 AND r.repo_cwd=?2 ORDER BY t.recorded_at DESC LIMIT 1", params![run_id,repo,head], |r| Ok(json!({"sha":r.get::<_,String>(0)?,"status":r.get::<_,String>(1)?,"summary":r.get::<_,String>(2)?,"recorded_at":r.get::<_,String>(3)?}))).optional().map_err(Into::into)
                    }).map_err(|_| Error::Store)?;
                    result["host_check"] = json!(check);
                }
                return Ok(BranchReadStep::Ready(result));
            }
            if let Some(value) = local {
                return Ok(BranchReadStep::Ready(value));
            }
            return Err(Error::Refused("GitHub not connected".into()));
        };
        Ok(BranchReadStep::GitHub { scm, slug, args })
    }

    pub(super) fn tool(&self, caller: &ToolScope, name: &str, mut args: Value) -> HubResult<Value> {
        let session = caller.session.as_str();
        let repo = caller.repo.as_str();
        let grant = self.checked_host_grant(&caller.role)?;
        if !grant.allows_tool(name) {
            return Err(Error::Policy);
        }
        self.check_external_hub_write_guard_sync(caller, name)?;
        let scope = validate_caller_repo_scope(repo, &mut args)?;
        let field = |key: &str| args[key].as_str().ok_or(Error::Policy);
        match name {
            "list_repo_files" => Ok(json!(scope.list_repo_files(
                args["dir"].as_str().map(FsPath::new),
                args["glob"].as_str()
            )?)),
            "read_repo_file" => {
                let line = |key: &str| {
                    args.get(key)
                        .map(|v| {
                            v.as_u64()
                                .and_then(|n| usize::try_from(n).ok())
                                .ok_or(Error::Policy)
                        })
                        .transpose()
                };
                Ok(json!(scope.read_repo_file(
                    FsPath::new(field("rel_path")?),
                    line("start_line")?,
                    line("end_line")?
                )?))
            }
            "search_repo" => Ok(json!(
                scope.search_repo(field("pattern")?, args["glob"].as_str())?
            )),
            "get_run_diff" => {
                let run_id = args["run_id"]
                    .as_str()
                    .ok_or_else(|| Error::Refused("run_id is required".into()))?;
                let (files, diff) = scope.get_run_diff(&self.runs, run_id)?;
                let truncated = files.len() == 100 || diff.ends_with("[Diff truncated by host]");
                Ok(json!({"files":files,"diff":diff,"truncated":truncated}))
            }
            "get_run" => {
                let run_id = args["run_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Error::Refused("run_id is required".into()))?;
                #[cfg(test)]
                self.fire_get_run_hook();
                Ok(json!(scope.get_run(
                    &self.runs,
                    session,
                    grant.role().as_str(),
                    run_id
                )?))
            }
            "memory_search" | "memory_brief" => {
                polyclave_adapters::mcp::memory_tool_result(&self.store, name, repo, args)
                    .map_err(|_| Error::Policy)
            }
            "memory_propose" => propose_memory(
                &self.store,
                caller,
                serde_json::from_value(args).map_err(|_| Error::Policy)?,
            ),
            "create_or_update_ticket" => self.ticket_tool(
                caller,
                serde_json::from_value(args).map_err(|_| Error::Policy)?,
            ),
            "dispatch_task" => {
                if self.store.pause_state().map_err(|_| Error::Store)?.paused {
                    return Err(Error::Policy);
                }
                args["repo_cwd"] = json!(repo);
                let preset = self
                    .store
                    .get_role_presets()
                    .map_err(|_| Error::Store)?
                    .into_iter()
                    .find(|p| p.role == AgentRole::Worker);
                if let Some(preset) = preset {
                    if args.get("vendor").is_none_or(Value::is_null) {
                        args["vendor"] = json!(preset.vendor);
                    }
                    let effective_vendor: Option<Vendor> = args
                        .get("vendor")
                        .cloned()
                        .and_then(|v| serde_json::from_value(v).ok());
                    if effective_vendor == Some(preset.vendor) {
                        for (key, value) in [
                            ("model", json!(preset.model)),
                            ("reasoning_effort", json!(preset.reasoning_effort)),
                        ] {
                            if args.get(key).is_none_or(Value::is_null) && !value.is_null() {
                                args[key] = value;
                            }
                        }
                    }
                }
                if args.get("reasoning_effort").is_none_or(Value::is_null)
                    && matches!(
                        args.get("vendor").and_then(Value::as_str),
                        Some("codex" | "claude")
                    )
                {
                    args["reasoning_effort"] = json!(ReasoningEffort::Medium);
                }
                let request: RunRequest =
                    serde_json::from_value(args).map_err(|_| Error::Policy)?;
                if request.hub_session_id != session {
                    return Err(Error::Policy);
                }
                self.runner
                    .check_new_dispatch(&request)
                    .map_err(|e| Error::Refused(e.to_string()))?;
                let (run, new) = self.triage.dispatch(request)?;
                if new {
                    let launch = self
                        .runner
                        .schedule(&run.id, TurnMode::Start, run.instructions.clone())
                        .map_err(|e| Error::Refused(e.to_string()))?;
                    self.track(run.id.clone(), launch);
                }
                let mut out = serde_json::to_value(&run).expect("run json");
                out["created"] = json!(new);
                let warnings = self.runs.dispatch_warnings(&run);
                if !warnings.is_empty() {
                    out["warnings"] = json!(warnings);
                }
                Ok(out)
            }
            "prepare_job_branch" => self.prepare_job_branch(
                caller,
                &scope,
                serde_json::from_value(args).map_err(|_| Error::Policy)?,
            ),
            "memory_commit" | "memory_supersede" | "memory_archive" => {
                let curate =
                    MemoryCurator::for_host(self.store.clone(), repo.to_owned(), Curator::Hub);
                let id = field("id")?;
                Ok(json!(match name {
                    "memory_commit" => curate.memory_commit(id)?,
                    "memory_supersede" => curate.memory_supersede(id, field("prior")?)?,
                    _ => curate.memory_archive(id)?,
                }))
            }
            _ => Err(Error::Policy),
        }
    }

    /// The Run's exact R1-verified commit, if this Hub session may turn it into
    /// a job branch now. Ids that belong to another session, project or Ticket
    /// all read the same, so that a caller cannot probe for them.
    fn job_branch_source(
        &self,
        caller: &ToolScope,
        scope: &RepoScope,
        req: &PrepareJobBranchTool,
    ) -> HubResult<(polyclave_proto::RunDto, String)> {
        self.check_external_hub_write_guard_sync(caller, "prepare_job_branch")?;
        if self.store.pause_state().map_err(|_| Error::Store)?.paused {
            return Err(Error::Refused("the host is paused".into()));
        }
        let unknown = || Error::Refused(UNKNOWN_JOB_SOURCE.into());
        let missing = |err| match err {
            StoreError::NotFound => unknown(),
            _ => Error::Store,
        };
        let (role, session_repo, _) = self.store.hub_scope(&caller.session).map_err(missing)?;
        let (ticket, _) = self
            .store
            .hub_ticket_mandate(&req.ticket_id)
            .map_err(missing)?;
        let run = self.runs.get(&req.run_id).map_err(missing)?;
        if role != "hub"
            || ticket.hub != caller.session
            || run.hub_session_id != caller.session
            || run.ticket_id != ticket.id
            || [&session_repo, &ticket.repo, &run.repo_cwd]
                .into_iter()
                .any(|repo| scope.matches_requested(FsPath::new(repo)).is_err())
        {
            return Err(unknown());
        }
        if ticket.status != "active" {
            return Err(Error::Refused(format!(
                "the ticket is not active (status: {})",
                ticket.status
            )));
        }
        let source = verified_result_sha(&self.runs, &run).map_err(|_| {
            Error::Refused(
                "the run has no R1-verified result: the host must have accepted a receipt for this exact commit (a hand accept is not a receipt)".into(),
            )
        })?;
        Ok((run, source))
    }

    fn prepare_job_branch(
        &self,
        caller: &ToolScope,
        scope: &RepoScope,
        req: PrepareJobBranchTool,
    ) -> HubResult<Value> {
        let refused = |err: polyclave_core::GitError| Error::Refused(err.to_string());
        let (git, repo) = (&self.runs.git, scope.root());
        let (run, source) = self.job_branch_source(caller, scope, &req)?;
        git.validate_job_branch_name(repo, &req.job_branch)
            .map_err(refused)?;
        let base_branch = self
            .resolve_job_branch_base(&run.ticket_id, repo, None)
            .map_err(|_| Error::Refused("could not determine the base branch".into()))?;
        let base = MirrorManager::branch_tip_oid(repo, &base_branch)
            .map_err(refused)?
            .ok_or_else(|| {
                Error::Refused(format!("base branch {base_branch} does not exist locally"))
            })?;

        let mirror = git.mirror_path(repo);
        let scratch = git.job_branch_scratch(repo, &mirror).map_err(refused)?;
        let fork = git
            .job_source_fork_point(&scratch, &base, &source)
            .map_err(refused)?;
        // Everything the Run itself reported, and everything that would land. The
        // second range is longer when the Run started on an unmerged job branch.
        let owned = |from: &str| {
            polyclave_hub::pr_gate::verified_job_branch_commits(
                &self.store,
                &run.ticket_id,
                scratch.path(),
                Some(&mirror),
                from,
                &source,
            )
            .map_err(Error::Refused)
        };
        owned(&run.base_sha)?;
        let commits = owned(&fork)?;
        let replayed = fork != base;
        let head = if replayed {
            git.replay_job_commits(&scratch, &base, &fork, &commits)
                .map_err(refused)?
        } else {
            source.clone()
        };

        // Set when a check under the repository lock refuses, to keep its reason.
        let mut refusal = None;
        let recorded = std::cell::Cell::new(false);
        let mut previous = None;
        let updated = git
            .publish_job_branch(
                repo,
                &scratch,
                JobBranchUpdate {
                    base_branch: &base_branch,
                    base_sha: &base,
                    job_branch: &req.job_branch,
                    head_sha: &head,
                },
                |tip| {
                    previous = tip.map(str::to_owned);
                    self.admit_job_branch(caller, scope, &req, tip, &source, &base, &head)
                        .map(|new| recorded.set(new))
                        .map_err(|err| {
                            refusal = Some(err);
                            polyclave_core::GitError::Invalid("job branch update refused")
                        })
                },
                || {
                    if recorded.get() {
                        // On a dead store the record stays: it only names commits
                        // the host made, and the same request completes it.
                        let _ = self.store.remove_ticket_replay(&run.ticket_id, &head);
                    }
                },
            )
            .map_err(|err| refusal.take().unwrap_or_else(|| refused(err)))?;
        let replay = self
            .store
            .ticket_replays(&run.ticket_id)
            .map_err(|_| Error::Store)?
            .into_iter()
            .find(|record| record.replay_sha == head);
        Ok(json!({
            "ticket_id": run.ticket_id,
            "run_id": run.id,
            "source_run_id": run.id,
            "source_sha": source,
            "base_branch": base_branch,
            "base_sha": base,
            "job_branch": req.job_branch,
            "head_sha": head,
            "previous_sha": previous,
            "replayed": replayed,
            "updated": updated,
            "replay": replay,
        }))
    }

    /// Under the repository lock, right before the branch moves: may this tip be
    /// replaced, and does everything still hold? Registers a replayed head and
    /// returns whether that record is new.
    #[allow(clippy::too_many_arguments)]
    fn admit_job_branch(
        &self,
        caller: &ToolScope,
        scope: &RepoScope,
        req: &PrepareJobBranchTool,
        tip: Option<&str>,
        source: &str,
        base: &str,
        head: &str,
    ) -> HubResult<bool> {
        if self.job_branch_source(caller, scope, req)?.1 != source {
            return Err(Error::Refused("the run's result changed; try again".into()));
        }
        if let Some(tip) = tip.filter(|tip| *tip != source && *tip != head) {
            let ours = self
                .store
                .ticket_replays(&req.ticket_id)
                .map_err(|_| Error::Store)?
                .iter()
                .any(|record| record.replay_sha == tip);
            if !ours {
                return Err(Error::Refused(format!(
                    "{} already points to {tip}, which this ticket did not prepare from this run; choose another branch name",
                    req.job_branch
                )));
            }
        }
        if head == source {
            return Ok(false);
        }
        self.store
            .register_ticket_replay(&req.ticket_id, &req.run_id, source, base, head)
            .map_err(|err| match err {
                StoreError::ConflictError => Error::Refused(
                    "the replayed commits could not be registered for this ticket".into(),
                ),
                _ => Error::Store,
            })
    }

    fn ticket_tool(&self, caller: &ToolScope, req: TicketTool) -> HubResult<Value> {
        if let Some(id) = req.ticket_id {
            let caller = caller.clone();
            return self.store.write(move |db| {
                let (basis, title, mandate, budget, status, current_blocked_reason): (
                    Option<i64>,
                    String,
                    String,
                    u32,
                    String,
                    Option<String>,
                ) = db.query_row(
                    "SELECT basis_msg_id,title,mandate_json,max_runs,status,blocked_reason FROM tickets
                     WHERE id=?1 AND hub_session_id=?2 AND repo_cwd=?3",
                    params![id,caller.session,caller.repo], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?)))
                    .optional()?.ok_or_else(|| StoreError::Missing("ticket not found in this session".into()))?;
                let saved_mandate:Value = serde_json::from_str(&mandate)?;
                if req.message_id.is_some_and(|b| Some(b)!=basis) { return Err(StoreError::Refused("ticket message cannot be changed".into())); }
                if req.max_runs.is_some_and(|v|v>budget) { return Err(StoreError::Refused("ticket budget cannot be increased by this tool".into())); }
                if req.mandate.as_ref().is_some_and(|v|json!(v)!=saved_mandate) { return Err(StoreError::Refused("ticket mandate cannot be changed".into())); }
                let paused_explicitly = req.status.as_deref() == Some("blocked_on_user");
                let next = req.status.unwrap_or_else(|| status.clone());
                let title = req.title.unwrap_or(title);
                if title.trim().is_empty() || title.len()>256 { return Err(StoreError::Refused("ticket title must be non-empty and at most 256 bytes".into())); }
                if status!=next && (status!="active" || !matches!(next.as_str(),"done"|"cancelled"|"blocked_on_user")) {
                    return Err(StoreError::Refused(format!("cannot change ticket status from {status} to {next}")));
                }
                if status != next && matches!(next.as_str(), "done" | "cancelled") {
                    Store::ensure_ticket_close(db, &id, &next)?;
                }
                let blocked_reason: Option<String> = if paused_explicitly {
                    Some("pause".into())
                } else if status != next {
                    None
                } else {
                    current_blocked_reason
                };
                db.execute("UPDATE tickets SET title=?2,status=?3,blocked_reason=?4,updated_at=?5 WHERE id=?1",
                    params![id,title,next,blocked_reason,now(db)?])?;
                let mut value=json!({"id":id,"hub":caller.session,"repo":caller.repo,"title":title,"mandate":saved_mandate,
                    "status":next,"limit":budget,"used":db.query_row("SELECT runs_used FROM tickets WHERE id=?1",[&id],|r|r.get::<_,u32>(0))?});
                if let Some(reason) = blocked_reason {
                    value["blocked_reason"] = json!(reason);
                }
                Store::append_change(db,ChangeTopic::Ticket,&id,&value)?;
                Ok(value)
            }).map_err(|err| match err {
                StoreError::Refused(reason) | StoreError::Missing(reason) => Error::Refused(reason),
                other => Error::Refused(format!("ticket update failed: {other}")),
            });
        }
        if req.status.as_deref().is_some_and(|s| s != "active") {
            return Err(Error::Refused("new tickets must have active status".into()));
        }
        let ticket = self.triage.explicit_with_basis(
            &caller.session,
            polyclave_store::TicketBasis::Turn {
                id: caller.turn,
                repo: caller.repo.clone(),
                message: req.message_id,
            },
            &req.title
                .ok_or_else(|| Error::Refused("title is required".into()))?,
            req.mandate
                .ok_or_else(|| Error::Refused("mandate is required".into()))?,
            req.max_runs.unwrap_or(4),
        )?;
        Ok(json!(ticket))
    }
}

enum BranchReadStep {
    Ready(Value),
    GitHub {
        scm: Arc<dyn ScmClient>,
        slug: String,
        args: Value,
    },
}

fn validate_caller_repo_scope(repo: &str, args: &mut Value) -> HubResult<RepoScope> {
    let scope = RepoScope::from_registered(FsPath::new(repo))?;
    if let Some(path) = args
        .as_object_mut()
        .ok_or(Error::Policy)?
        .remove("repo_cwd")
    {
        scope.matches_requested(FsPath::new(path.as_str().ok_or(Error::Policy)?))?;
    }
    Ok(scope)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunPrGateTool {
    run_id: String,
    resume_gate_id: Option<String>,
    ticket_id: Option<String>,
    repo_slug: Option<String>,
    kind: Option<polyclave_proto::PrGateKind>,
    branch: Option<String>,
    job_branch: Option<String>,
    head_sha: Option<String>,
    pr_title: Option<String>,
    pr_body: Option<String>,
    is_high_risk: Option<bool>,
    reviewers: Option<Vec<super::http::ReviewerInput>>,
    review_mode: Option<ReviewMode>,
    work_list: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrepareJobBranchTool {
    ticket_id: String,
    run_id: String,
    job_branch: String,
}

const UNKNOWN_JOB_SOURCE: &str = "unknown run or ticket for this session and repo_cwd";
const UNKNOWN_GATE_TARGET: &str = "unknown run, ticket or gate for this session and repo_cwd";

/// Resolve only ownership metadata before preparation can produce detailed
/// project diagnostics. Match gate / run / ticket precedence, pinning a ticket
/// alias to the exact run checked here rather than resolving the latest twice.
fn gate_tool_target(
    store: &Store,
    caller: &ToolScope,
    scope: &RepoScope,
    input: &RunPrGateTool,
) -> HubResult<String> {
    let resolve = |id: &str, resume_only: bool| -> HubResult<(String, String)> {
        let unknown = || {
            Error::Refused(if resume_only {
                "unknown resume_gate_id for this session and repo_cwd".into()
            } else {
                UNKNOWN_GATE_TARGET.into()
            })
        };
        let (session_repo, ticket_repo, run_repo, ticket, target) = store
            .read(|db| {
                db.query_row(
                    "WITH target(priority,gate_id,run_id,ticket_id) AS (
                         SELECT 1 AS priority,id,run_id,ticket_id FROM pr_gates WHERE id=?1
                         UNION ALL SELECT 2,NULL,id,ticket_id FROM runs WHERE id=?1 AND NOT ?2
                         UNION ALL SELECT 3,NULL,(
                             SELECT id FROM runs WHERE ticket_id=?1 AND status='done'
                             AND result_sha IS NOT NULL ORDER BY created_at DESC,rowid DESC LIMIT 1
                         ),id FROM tickets WHERE id=?1 AND NOT ?2
                         ORDER BY priority LIMIT 1
                     )
                     SELECT s.repo_cwd,t.repo_cwd,r.repo_cwd,t.id,COALESCE(x.gate_id,r.id)
                     FROM target x JOIN tickets t ON t.id=x.ticket_id
                     JOIN sessions s ON s.id=t.hub_session_id AND s.role='hub'
                     LEFT JOIN runs r ON r.id=x.run_id
                     WHERE s.id=?3 AND (x.run_id IS NULL OR
                         (r.hub_session_id=s.id AND r.ticket_id=t.id))",
                    params![id, resume_only, caller.session],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, Option<String>>(4)?,
                        ))
                    },
                )
                .optional()
                .map_err(Into::into)
            })
            .map_err(|_| Error::Store)?
            .ok_or_else(unknown)?;
        for repo in [Some(session_repo), Some(ticket_repo), run_repo]
            .into_iter()
            .flatten()
        {
            scope
                .matches_requested(FsPath::new(&repo))
                .map_err(|_| unknown())?;
        }
        let target = target
            .ok_or_else(|| Error::Refused("ticket has no R1-verified done run to gate".into()))?;
        Ok((target, ticket))
    };
    let (id, ticket) = resolve(&input.run_id, false)?;
    if let Some(resume) = &input.resume_gate_id {
        resolve(resume, true)?;
    }
    if input.ticket_id.as_ref().is_some_and(|v| v != &ticket) {
        return Err(Error::Refused(
            "ticket does not match this gate target".into(),
        ));
    }
    Ok(id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketTool {
    ticket_id: Option<String>,
    #[serde(alias = "basis_msg_id")]
    message_id: Option<i64>,
    title: Option<String>,
    mandate: Option<Mandate>,
    max_runs: Option<u32>,
    status: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    title: String,
    content: String,
    kind: MemoryKind,
    #[serde(default)]
    tags: Vec<String>,
}
fn propose_memory(store: &Store, caller: &ToolScope, proposal: Proposal) -> HubResult<Value> {
    let Proposal {
        title,
        content,
        kind,
        tags,
    } = proposal;
    if title.trim().is_empty()
        || title.len() > 256
        || content.trim().is_empty()
        || content.len() > 16_384
        || tags.len() > 24
        || tags
            .iter()
            .any(|tag| tag.trim().is_empty() || tag.len() > 64)
    {
        return Err(Error::Policy);
    }
    let turn = caller.turn;
    store.write(move |db| {
        let id=new_id('m');
        let changed=db.execute("INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,status,created_by,source_turn_id,created_at,updated_at)
            SELECT ?2,'project',s.repo_cwd,?3,?4,?5,?6,'candidate',s.role,t.id,?7,?7 FROM turns t JOIN sessions s ON s.id=t.session_id
            WHERE t.id=?1 AND t.phase='authorized' AND t.status='running' AND t.mcp_revoked=0 AND t.mode=s.role AND s.role IN ('hub','manager')",
            params![turn,id,serde_json::to_value(kind)?.as_str(),title,content,json!(tags).to_string(),now(db)?])?;
        if changed!=1 { return Err(StoreError::ConflictError); }
        let value=json!({"id":id,"status":"candidate","source_turn_id":turn});
        Store::append_change(db,ChangeTopic::Memory,&id,&value)?;
        Ok(value)
    }).map_err(|_|Error::Policy)
}

#[cfg(test)]
pub(super) fn tool_list(hub: bool) -> Vec<Value> {
    checked_tool_list(hub)
}

pub(super) fn raw_tool_declarations(role: HostRole) -> Vec<Value> {
    let hub = matches!(role, HostRole::Hub);
    let string = json!({"type":"string"});
    let strings = json!({"type":"array","items":string});
    let line = json!({"type":"integer","minimum":1});
    fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
    }
    let mut tools = vec![
        tool(
            "list_repo_files",
            "List safe project files",
            json!({"dir":string,"glob":string}),
            &[],
        ),
        tool(
            "read_repo_file",
            "Read safe text by inclusive line range",
            json!({"rel_path":string,"start_line":line,"end_line":line}),
            &["rel_path"],
        ),
        tool(
            "search_repo",
            "Search project text",
            json!({"pattern":string,"glob":string}),
            &["pattern"],
        ),
        tool(
            "get_run_diff",
            "Read verified mirror evidence",
            json!({"run_id":string}),
            &["run_id"],
        ),
        tool(
            "get_run",
            "Read a Run's status, current Attempt status, `end_reason` (`null` while the current Attempt is running or prepared), report (`report_present` indicates whether a report exists), parsed `verdict`, `missing_sections` (empty when no report is present or on normal Runs), and `valid_review` (boolean for `review_only` Runs; `null` for normal Runs, which are not review claims)",
            json!({"run_id":string}),
            &["run_id"],
        ),
        tool(
            "list_branches",
            "List GitHub branches by prefix",
            json!({"prefix":string}),
            &[],
        ),
        tool(
            "branch_commits",
            "Compare a GitHub branch with its base",
            json!({"branch":string,"base":string}),
            &["branch"],
        ),
        tool(
            "read_branch_file",
            "Read a text file from a GitHub branch",
            json!({"branch":string,"path":string}),
            &["branch", "path"],
        ),
        tool(
            "branch_ci_runs",
            "Read CI runs and jobs for a GitHub branch",
            json!({"branch":string}),
            &["branch"],
        ),
        tool("memory_brief", "Read verified memory", json!({}), &[]),
        tool(
            "memory_search",
            "Search verified memory",
            json!({"query":string}),
            &["query"],
        ),
        tool(
            "memory_propose",
            "Propose a candidate project memory",
            json!({"title":string,"content":string,"kind":string,"tags":strings}),
            &["kind", "title", "content"],
        ),
    ];
    if hub {
        let mandate = json!({"type":"object","properties":{"goal":string,"allowed_paths":strings,"forbidden_actions":strings,"acceptance_criteria":strings},
            "required":["goal","allowed_paths","forbidden_actions","acceptance_criteria"],"additionalProperties":false});
        tools.extend([
            tool("create_or_update_ticket","Create a ticket only from this turn's explicit user request. For batched inputs provide message_id and the exact user-approved ticket scope; otherwise ask for confirmation. Supply ticket_id to update its title or close it within its original budget.",
                json!({"ticket_id":string,"message_id":line,"title":string,"mandate":mandate,"max_runs":{"type":"integer","minimum":1,"maximum":polyclave_store::MAX_TICKET_RUNS},
                    "status":{"enum":["active","blocked_on_user","done","cancelled"]}}),&[]),
            tool("dispatch_task","Dispatch only under an approved Ticket",json!({"ticket_id":string,"hub_session_id":string,"request_id":string,"vendor":string,
                "model":string,"reasoning_effort":{"enum":["low","medium","high","xhigh","max"]},"repo_cwd":string,"base_branch":string,"instructions":string,"review_only":{"type":"boolean"}}),&["ticket_id","hub_session_id","request_id","repo_cwd","base_branch","instructions"]),
            tool("memory_commit","Promote an eligible candidate",json!({"id":string}),&["id"]),
            tool("memory_supersede","Version a verified project rule",json!({"id":string,"prior":string}),&["id","prior"]),
            tool("memory_archive","Archive an eligible rule",json!({"id":string}),&["id"]),
            tool(
                "start_council",
                "Run a blind multi-model architecture council. Direction-level councils always wait for explicit user choice and never auto-start dev.",
                json!({
                    "council_id": string,
                    "ticket_id": string,
                    "level": {"enum": ["direction", "detail"]},
                    "preference": {"enum": ["thorough", "balanced", "conservative"]},
                    "review_mode": {"enum": ["daily_heterogeneous", "token_saver_blind", "milestone_cross_review"]},
                    "seats": {"type":"array", "items":{"type":"object", "properties":{"role":string,"vendor":string,"model":string,"reasoning_effort":string,"updated_at":string},"required":["role","vendor","updated_at"],"additionalProperties":false}},
                    "prompt": string,
                    "repo_cwd": string
                }),
                &["prompt"],
            ),
            tool(
                "prepare_job_branch",
                "Create or update the local lead/<job> branch of a Ticket from the R1-verified result of one of its completed Runs, ready for run_pr_gate with kind job_branch. The host reads the commit from the Run's receipt. If the base branch moved on, the host replays only this Ticket's verified commits onto it and records the new commits; a conflict or a commit of another Ticket refuses the call and changes nothing. It never changes the base branch, pushes, reviews or merges.",
                json!({
                    "ticket_id": string,
                    "run_id": string,
                    "job_branch": string,
                    "repo_cwd": string
                }),
                &["ticket_id", "run_id", "job_branch"],
            ),
            tool(
                "run_pr_gate",
                "Run preflight, 3-layer touched_paths check, PR creation, and heterogeneous disposable worktree review for a completed run. The host fills the repository, branch, title and reviewer when omitted. The reviewed base and the authorized path scope come from the persisted Run and its Ticket mandate; a caller cannot override them.",
                json!({
                    "run_id": string,
                    "resume_gate_id": string,
                    "ticket_id": string,
                    "repo_slug": string,
                    "kind": { "type": "string", "enum": ["per_run", "job_branch"] },
                    "branch": string,
                    "job_branch": string,
                    "head_sha": string,
                    "pr_title": string,
                    "pr_body": string,
                    "is_high_risk": {"type": "boolean"},
                    "review_mode": {"enum": ["daily_heterogeneous", "token_saver_blind", "milestone_cross_review"]},
                    "reviewers": {"type": "array", "items": {"type": "object", "properties": {"vendor": string, "model": string, "reasoning_effort":string}, "required": ["vendor", "model"], "additionalProperties": false}},
                    "work_list": string,
                    "repo_cwd": string
                }),
                &["run_id"],
            ),
            tool(
                "dispatch_remote",
                "Dispatch an allowlisted action to an online federated mesh node using an attenuated capability token. Use action worker_run (with instructions, the approved ticket_id it is charged to, a required request_id that you reuse unchanged when retrying the same dispatch, and optional vendor, model, base_branch) to start a Worker Run on that node; each new request_id uses one run of the Ticket's budget, and a retry with the same request_id, also after a restart, is not charged again. Use run_status (with run_id) to read its result.",
                json!({
                    "node_id": string,
                    "action": string,
                    "instructions": string,
                    "vendor": string,
                    "model": string,
                    "base_branch": string,
                    "request_id": string,
                    "run_id": string,
                    "ticket_id": string
                }),
                &["node_id", "action"],
            ),
        ]);
    }
    tools
}
