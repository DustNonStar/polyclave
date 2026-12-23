mod grants;
// The D16 engine lives with the Hub's provider code. The Hub crate depends on
// this one, so it is compiled here and re-exported there.
#[path = "../../polyclave-hub/src/provider/memory_brief.rs"]
pub mod memory_brief;

use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use memory_brief::{build_role_memory_brief_from_store, BriefRequest, BriefRole, TaskTargets};
use polyclave_proto::MemoryKind;
use polyclave_store::{now, CandidateMemory, Error, MemoryFilter, Store};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptScope {
    pub id: i64,
    pub number: u32,
    pub run: String,
    pub repo: String,
    pub branch: String,
    pub mirror: String,
    pub base: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkerMode {
    Start,
    Correction,
    Retry,
    WorkerChat,
    Consult,
}

impl WorkerMode {
    fn from_turn_mode(mode: polyclave_proto::TurnMode) -> Option<Self> {
        match mode {
            polyclave_proto::TurnMode::Start => Some(Self::Start),
            polyclave_proto::TurnMode::Correction => Some(Self::Correction),
            polyclave_proto::TurnMode::Retry => Some(Self::Retry),
            polyclave_proto::TurnMode::WorkerChat => Some(Self::WorkerChat),
            polyclave_proto::TurnMode::Consult => Some(Self::Consult),
            polyclave_proto::TurnMode::Hub | polyclave_proto::TurnMode::Manager => None,
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        polyclave_store::decode_enum::<polyclave_proto::TurnMode>(raw)
            .ok()
            .and_then(Self::from_turn_mode)
    }

    fn is_consult(self) -> bool {
        matches!(self, Self::Consult)
    }

    fn allows_staging(self) -> bool {
        matches!(
            self,
            Self::Start | Self::Correction | Self::Retry | Self::WorkerChat
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveTurn {
    id: i64,
    mode: WorkerMode,
    can_stage: bool,
    review_only: bool,
    attempt: AttemptScope,
}

/// A trusted host implementation checks its own Git mirror; the Worker cannot choose it.
pub trait HostTools: Send + Sync + 'static {
    fn verified_tip(&self, attempt: &AttemptScope, sha: &str) -> Result<bool>;
    fn consult_read_only(&self, attempt: &AttemptScope, question: &str) -> Result<String>;
    fn commit_and_stage(
        &self,
        _attempt: &AttemptScope,
        _turn_id: i64,
        _message: &str,
        _paths: Option<&[String]>,
    ) -> Result<String> {
        Err(Error::Invalid("Host staging is unavailable"))
    }
}

enum ResolvedGrant {
    Static(&'static grants::WorkerGrant),
    #[cfg(test)]
    Dynamic(Arc<grants::WorkerGrant>),
}

impl std::ops::Deref for ResolvedGrant {
    type Target = grants::WorkerGrant;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Static(grant) => grant,
            #[cfg(test)]
            Self::Dynamic(grant) => grant.as_ref(),
        }
    }
}

#[cfg(test)]
type GrantOverride = Arc<
    dyn Fn(grants::WorkerToolRole) -> std::result::Result<grants::WorkerGrant, grants::GrantError>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct Mcp {
    store: Store,
    host_id: Arc<str>,
    tools: Arc<dyn HostTools>,
    #[cfg(test)]
    grant_override: Option<GrantOverride>,
}

impl Mcp {
    pub fn new(store: Store, host_id: impl Into<Arc<str>>, tools: Arc<dyn HostTools>) -> Self {
        Self {
            store,
            host_id: host_id.into(),
            tools,
            #[cfg(test)]
            grant_override: None,
        }
    }

    #[cfg(test)]
    fn with_grant_override(mut self, grant_override: GrantOverride) -> Self {
        self.grant_override = Some(grant_override);
        self
    }

    pub fn router(self) -> Router {
        Router::new().route("/mcp", post(handle)).with_state(self)
    }

    pub async fn listen(
        self,
    ) -> std::io::Result<(
        std::net::SocketAddr,
        tokio::task::JoinHandle<std::io::Result<()>>,
    )> {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let addr = listener.local_addr()?;
        Ok((
            addr,
            tokio::spawn(async move { axum::serve(listener, self.router()).await }),
        ))
    }

    fn auth(&self, token: &str) -> Result<Option<ActiveTurn>> {
        self.store.read(|db| active(db, token, &self.host_id))
    }

    fn resolve_grant(
        &self,
        turn: &ActiveTurn,
    ) -> std::result::Result<ResolvedGrant, grants::GrantError> {
        let role = grants::WorkerToolRole::from_flags(
            turn.mode.is_consult(),
            turn.can_stage,
            turn.review_only,
        )?;
        #[cfg(test)]
        let grant = if let Some(override_fn) = &self.grant_override {
            ResolvedGrant::Dynamic(Arc::new(override_fn(role)?))
        } else {
            ResolvedGrant::Static(grants::checked_worker_grant(
                turn.mode.is_consult(),
                turn.can_stage,
                turn.review_only,
            )?)
        };
        #[cfg(not(test))]
        let grant = ResolvedGrant::Static(grants::checked_worker_grant(
            turn.mode.is_consult(),
            turn.can_stage,
            turn.review_only,
        )?);
        if grant.role() != role {
            return Err(grants::GrantError::InconsistentRole(
                "resolved grant role does not match active turn",
            ));
        }
        Ok(grant)
    }

    fn authorize(&self, token: &str) -> Result<Option<(ActiveTurn, ResolvedGrant)>> {
        let Some(turn) = self.auth(token)? else {
            return Ok(None);
        };
        let grant = self
            .resolve_grant(&turn)
            .map_err(|_| Error::Invalid("worker MCP grant validation failed"))?;
        Ok(Some((turn, grant)))
    }

    fn dispatch(&self, request: Value, token: &str) -> Response {
        let (turn, grant) = match self.authorize(token) {
            Ok(Some(auth)) => auth,
            Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
            Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        };
        if !self
            .store
            .turn_output_allowed(turn.id, &request)
            .unwrap_or(false)
        {
            return rpc_error(Value::Null, -32602, "Invalid arguments");
        }
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        if !(id.is_null()
            || id.is_i64()
            || id.is_u64()
            || id
                .as_str()
                .is_some_and(|v| v.len() <= 128 && !v.contains(token)))
        {
            return rpc_error(Value::Null, -32600, "Invalid request id");
        }
        let method = request["method"].as_str();
        if !request.is_object() || request["jsonrpc"] != "2.0" || method.is_none() {
            return rpc_error(id, -32600, "Invalid request");
        }
        if request.get("id").is_none() {
            return StatusCode::ACCEPTED.into_response();
        }
        let response = match method.unwrap_or_default() {
            "initialize" => {
                let protocol = request["params"]["protocolVersion"]
                    .as_str()
                    .filter(|p| {
                        matches!(
                            *p,
                            "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25"
                        )
                    })
                    .unwrap_or("2025-06-18");
                json!({"protocolVersion":protocol,"capabilities":{"tools":{}},"serverInfo":{"name":"polyclave-host","version":"0.1.0"}})
            }
            "ping" => json!({}),
            "tools/list" => {
                json!({"tools": grant.tools()})
            }
            "tools/call" => {
                let name = request["params"]["name"].as_str().unwrap_or_default();
                if !grant.allows_tool(name) {
                    return rpc_error(id, -32601, "Unknown or unavailable tool");
                }
                let args = request["params"]
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let reply = self.call(name, args, token, turn, &grant);
                return match reply {
                    Ok(v) => Json(json!({"jsonrpc":"2.0","id":id,"result":v})).into_response(),
                    Err(CallError::Expired) => StatusCode::UNAUTHORIZED.into_response(),
                    Err(CallError::Invalid) => rpc_error(id,-32602,"Invalid arguments"),
                    Err(CallError::Conflict) => Json(json!({"jsonrpc":"2.0","id":id,"result":tool_text("Rejected: request conflicts with current state",true)})).into_response(),
                    Err(CallError::Storage) => rpc_error(id,-32603,"Host could not complete the request"),
                };
            }
            _ => return rpc_error(id, -32601, "Method not found"),
        };
        Json(json!({"jsonrpc":"2.0","id":id,"result":response})).into_response()
    }

    fn call(
        &self,
        name: &str,
        args: Value,
        token: &str,
        turn: ActiveTurn,
        grant: &grants::WorkerGrant,
    ) -> std::result::Result<Value, CallError> {
        if !grant.allows_tool(name) {
            return Err(CallError::Invalid);
        }
        let attempt = &turn.attempt;
        match name {
            "commit_and_stage" => {
                let args: StageCommit = decode(args)?;
                let message = safe_text(args.message, token, 4096)?;
                if args.paths.as_ref().is_some_and(|paths| {
                    paths.is_empty()
                        || paths.len() > 100
                        || paths.iter().any(|p| p.len() > 1024 || p.contains(token))
                }) {
                    return Err(CallError::Invalid);
                }
                let staged =
                    self.tools
                        .commit_and_stage(attempt, turn.id, &message, args.paths.as_deref());
                if self.auth(token)? != Some(turn) {
                    return Err(CallError::Expired);
                }
                match staged {
                    Ok(sha) => {
                        let mut reply = tool_text(
                            &format!("Staged {sha}. Use submit_result with this exact SHA."),
                            false,
                        );
                        reply["structuredContent"] = json!({"sha": sha});
                        Ok(reply)
                    }
                    Err(Error::Invalid(detail)) => Ok(tool_text(detail, true)),
                    Err(error) => Err(error.into()),
                }
            }
            "submit_result" => {
                let Ok(data) = decode::<Submit>(args) else {
                    return Ok(tool_text("Rejected: invalid submission", true));
                };
                if data.run_id != attempt.run {
                    return Ok(tool_text(
                        "Rejected: run is not the active task of this session",
                        true,
                    ));
                }
                if data.branch != attempt.branch {
                    return Ok(tool_text(
                        &format!("Rejected: branch must be {}", attempt.branch),
                        true,
                    ));
                }
                let sha = data
                    .sha
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let report = match data.report.as_deref() {
                    None => None,
                    Some(raw) if raw.trim().is_empty() => None,
                    Some(raw) => Some(safe_text(raw.to_owned(), token, 128 * 1024)?),
                };
                if turn.review_only {
                    if sha.is_some() {
                        return Ok(tool_text(
                            "Rejected: review-only Runs cannot submit a commit; omit sha and provide report",
                            true,
                        ));
                    }
                    if report.is_none() {
                        return Ok(tool_text(
                            "Rejected: review-only Runs must submit a non-empty report",
                            true,
                        ));
                    }
                } else {
                    let Some(ref sha_val) = sha else {
                        return Ok(tool_text(
                            "Rejected: commit SHA is required for non-review Runs",
                            true,
                        ));
                    };
                    if sha_val.len() != 40
                        || !sha_val
                            .bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                    {
                        return Ok(tool_text("Rejected: invalid commit id", true));
                    }
                }
                let claim = match claim_notes(&data, token) {
                    Ok(claim) => claim,
                    Err(()) => return Ok(tool_text("Rejected: invalid test summary", true)),
                };
                if let Some(accepted) = self.store.read(|db| receipt(db, attempt.id))? {
                    if self.auth(token)? != Some(turn) {
                        return Err(CallError::Expired);
                    }
                    return Ok(accepted.replay_response(&data));
                }
                if let Some(ref sha_val) = sha {
                    let valid = self.tools.verified_tip(attempt, sha_val);
                    if self.auth(token)? != Some(turn.clone()) {
                        return Err(CallError::Expired);
                    }
                    if !valid? {
                        return Ok(tool_text(
                            "Rejected: commit does not match the verified mirror tip",
                            true,
                        ));
                    }
                }
                // The claim is recorded for the submitted SHA only, labelled as
                // the Worker's own statement.
                let claim_row = sha.as_ref().and_then(|sha_val| {
                    claim.tests.map(|summary| {
                        (
                            data.run_id.clone(),
                            sha_val.clone(),
                            claim.status.unwrap_or(polyclave_proto::TestStatus::Pending),
                            summary,
                        )
                    })
                });
                let verdict = report
                    .as_deref()
                    .and_then(polyclave_store::parse_review_report_verdict)
                    .map(str::to_owned);
                let (id, token, host) = (attempt.id, token.to_owned(), self.host_id.clone());
                let outcome = self.store.write(move |db| {
                    if active(db, &token, &host)? != Some(turn.clone()) {
                        return Ok(None);
                    }
                    if let Some(previous) = receipt(db, id)? {
                        // A concurrent verifier may have won since the first read.
                        return Ok(Some(previous.replay_response(&data)));
                    }
                    db.execute(
                        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES(?1,?2,?3,1,?4,?5)",
                        params![data.run_id, id, turn.id, serde_json::to_string(&data)?, now(db)?],
                    )?;
                    if report.is_some() || verdict.is_some() {
                        db.execute(
                            "UPDATE attempts SET report_text=?2, review_verdict=?3 WHERE id=?1",
                            params![id, report, verdict],
                        )?;
                    }
                    if let Some((run, sha, status, summary)) = claim_row {
                        polyclave_store::record_test_result(
                            db,
                            &polyclave_store::NewTestResult {
                                check_id: String::new(),
                                run_id: run,
                                sha,
                                source: polyclave_proto::TestResultSource::WorkerClaim,
                                name: String::new(),
                                status,
                                summary,
                            },
                        )?;
                    }
                    Ok(Some(tool_text("Accepted and stored by the host.", false)))
                })?;
                outcome.ok_or(CallError::Expired)
            }
            "report_blocked" => {
                let Blocked { reason } = decode(args)?;
                let reason = reason.trim().to_owned();
                if reason.is_empty() || reason.chars().count() > 4000 || reason.contains(token) {
                    return Err(CallError::Invalid);
                }
                let (token, host, id, run) = (
                    token.to_owned(),
                    self.host_id.clone(),
                    attempt.id,
                    attempt.run.clone(),
                );
                let outcome = self.store.write(move |db| {
                    if active(db, &token, &host)? != Some(turn.clone()) { return Ok(None); }
                    let accepted: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM results WHERE attempt_id=?1 AND accepted=1)", [id], |r| r.get(0))?;
                    if accepted { return Ok(Some(2)); }
                    let exists: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM results WHERE turn_id=?1 AND error='blocked')", [turn.id], |r| r.get(0))?;
                    if exists { return Ok(Some(1)); }
                    db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,error,created_at) VALUES(?1,?2,?3,0,?4,'blocked',?5)", params![run,id,turn.id,json!({"reason":reason}).to_string(),now(db)?])?;
                    Ok(Some(0))
                })?;
                match outcome {
                    Some(0) => Ok(tool_text("Blocked report recorded.", false)),
                    Some(1) => Ok(tool_text(
                        "Rejected: blocked report already recorded for this turn",
                        true,
                    )),
                    Some(_) => Ok(tool_text("Rejected: a result was already accepted. Completion status was not updated.", true)),
                    None => Err(CallError::Expired),
                }
            }
            "report_progress" => {
                let Progress { text } = decode(args)?;
                let text = safe_text(text, token, 8192)?;
                let (token, host) = (token.to_owned(), self.host_id.clone());
                let accepted=self.store.write(move |db| {
                    if active(db,&token,&host)? != Some(turn.clone()) {return Ok(false);}
                    db.execute("INSERT INTO events(turn_id,event_kind,payload_json,created_at) VALUES(?1,'progress',?2,?3)",
                        params![turn.id,json!({"text":text}).to_string(),now(db)?])?;
                    Ok(true)
                })?;
                if !accepted {
                    return Err(CallError::Expired);
                }
                Ok(tool_text("Progress recorded.", false))
            }
            "consult" => {
                let Consult { question } = decode(args)?;
                let question = safe_text(question, token, 8192)?;
                let response = self.tools.consult_read_only(attempt, &question)?;
                if self.auth(token)? != Some(turn) {
                    return Err(CallError::Expired);
                }
                Ok(tool_text(&safe_text(response, token, 16_384)?, false))
            }
            "memory_brief" => {
                no_arguments(args)?;
                // The role comes from the authenticated Run, never from the caller.
                // Review grants do not offer this tool today; should one ever do,
                // the blind-review allowlist already applies.
                let role = if turn.review_only {
                    BriefRole::Reviewer
                } else {
                    BriefRole::Worker
                };
                let work = self.store.read(|db| {
                    Ok(db.query_row(
                        "SELECT t.title||char(10)||r.instructions FROM runs r
                         JOIN tickets t ON t.id=r.ticket_id WHERE r.id=?1",
                        [&attempt.run],
                        |r| r.get::<_, String>(0),
                    )?)
                })?;
                let request = BriefRequest {
                    // A review Run is based on the commit under review.
                    candidate_sha: turn.review_only.then(|| attempt.base.clone()),
                    baseline_sha: Some(attempt.base.clone()),
                    ..brief_request(role, &attempt.repo, &attempt.run, &work)
                };
                let text = brief_text(&self.store, &request)?;
                if self.auth(token)? != Some(turn) {
                    return Err(CallError::Expired);
                }
                Ok(tool_text(&safe_text(text, token, MCP_BRIEF_BYTES)?, false))
            }
            "memory_search" => {
                let items = search_memory(&self.store, &attempt.repo, args)?;
                if self.auth(token)? != Some(turn) {
                    return Err(CallError::Expired);
                }
                Ok(tool_text(
                    &safe_text(
                        serde_json::to_string(&items).map_err(Error::from)?,
                        token,
                        96_000,
                    )?,
                    false,
                ))
            }
            "memory_propose" => {
                let Proposal {
                    kind,
                    title,
                    content,
                    tags,
                } = decode(args)?;
                let title = safe_text(title, token, 256)?;
                let content = safe_text(content, token, 16_384)?;
                if tags.len() > 24 {
                    return Err(CallError::Invalid);
                }
                let tags = tags
                    .into_iter()
                    .map(|t| safe_text(t, token, 64))
                    .collect::<std::result::Result<_, _>>()?;
                // Store rechecks that the turn is still running and current inside the write.
                let result = self.store.propose_memory(
                    turn.id,
                    CandidateMemory {
                        kind,
                        title,
                        content,
                        tags,
                    },
                );
                match result {
                    Ok(candidate) => Ok(tool_text(&candidate.id, false)),
                    Err(Error::ConflictError) => Err(CallError::Expired),
                    Err(e) => Err(e.into()),
                }
            }
            _ => Err(CallError::Invalid),
        }
    }
}

const MCP_BRIEF_BYTES: usize = 6000;

fn no_arguments(args: Value) -> std::result::Result<(), CallError> {
    match decode::<Search>(args)?.query {
        None => Ok(()),
        Some(_) => Err(CallError::Invalid),
    }
}

fn brief_request(role: BriefRole, repo: &str, task: &str, work: &str) -> BriefRequest {
    BriefRequest {
        byte_budget: MCP_BRIEF_BYTES,
        ..BriefRequest::new(role, repo, task, TaskTargets::from_text(work))
    }
}

/// Only the text leaves the host. The other fields say what was withheld.
fn brief_text(store: &Store, request: &BriefRequest) -> std::result::Result<String, CallError> {
    build_role_memory_brief_from_store(store, request)
        .map(|brief| brief.text)
        .map_err(|_| CallError::Invalid)
}

fn search_memory(
    store: &Store,
    repo: &str,
    args: Value,
) -> std::result::Result<Vec<polyclave_proto::MemoryItemDto>, CallError> {
    let Search { query } = decode(args)?;
    if query.as_deref().is_none_or(|q| q.trim().is_empty()) {
        return Err(CallError::Invalid);
    }
    let memory = store.find_memory(MemoryFilter {
        repo: Some(repo),
        query: query.as_deref(),
        limit: Some(20),
        ..Default::default()
    })?;
    let budget = 12_000;
    let mut kept = Vec::new();
    let mut used = 2usize; // "[]"
    for mut item in memory {
        let sep = usize::from(!kept.is_empty());
        let item_json = serde_json::to_string(&item).map_err(Error::from)?;
        if used + sep + item_json.len() <= budget {
            used += sep + item_json.len();
            kept.push(item);
            continue;
        }
        let mut lo = 0usize;
        let mut hi = item.content.len();
        let mut best = None;
        while lo <= hi {
            let mid = item.content.floor_char_boundary(lo + (hi - lo) / 2);
            let mut candidate = item.clone();
            candidate.content.truncate(mid);
            let candidate_json = serde_json::to_string(&candidate).map_err(Error::from)?;
            if used + sep + candidate_json.len() <= budget {
                best = Some((mid, candidate_json.len()));
                if mid == hi {
                    break;
                }
                lo = item.content.ceil_char_boundary(mid + 1);
            } else if mid == 0 {
                break;
            } else {
                hi = mid - 1;
            }
        }
        if let Some((len, _)) = best.filter(|(len, _)| *len > 0) {
            item.content.truncate(len);
            kept.push(item);
        }
        break;
    }
    Ok(kept)
}

/// The Hub's and Managers' own memory tools. What they are working on is read
/// from the ledger: the messages their running turns were claimed for.
fn host_brief(store: &Store, repo: &str, args: Value) -> std::result::Result<String, CallError> {
    no_arguments(args)?;
    let work = store.read(|db| {
        let mut query = db.prepare(
            "SELECT m.text FROM messages m JOIN turns t ON t.id=m.turn_id
             JOIN sessions s ON s.id=t.session_id
             WHERE s.repo_cwd=?1 AND s.role IN ('hub','manager')
               AND t.status='running' AND m.source!='agent' ORDER BY m.id",
        )?;
        let texts = query
            .query_map([repo], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(texts.join("\n"))
    })?;
    brief_text(
        store,
        &brief_request(BriefRole::Hub, repo, "session", &work),
    )
}

pub fn memory_tool_result(
    store: &Store,
    name: &str,
    repo: &str,
    args: Value,
) -> std::result::Result<Value, Error> {
    let result = match name {
        "memory_brief" => host_brief(store, repo, args).map(Value::String),
        "memory_search" => search_memory(store, repo, args)
            .and_then(|items| serde_json::to_value(items).map_err(|e| Error::from(e).into())),
        _ => Err(CallError::Invalid),
    };
    result.map_err(|e| match e {
        CallError::Invalid => Error::Invalid("invalid memory tool arguments"),
        CallError::Expired | CallError::Conflict => Error::ConflictError,
        CallError::Storage => Error::Closed,
    })
}

fn active(db: &Connection, token: &str, host: &str) -> Result<Option<ActiveTurn>> {
    let row = db
        .query_row(
            "SELECT t.id,t.mode,a.id,r.id,r.repo_cwd,a.branch,r.mirror_remote,r.base_sha,a.attempt_no,r.vendor,COALESCE(r.review_only,0)
             FROM turns t
             JOIN runs r ON r.id=t.run_id
             JOIN attempts a ON a.id=t.attempt_id AND a.run_id=r.id
             JOIN sessions s ON s.id=t.session_id
             WHERE t.mcp_token=?1 AND t.host_instance_id=?2 AND t.status='running' AND t.phase='authorized' AND t.mcp_revoked=0
               AND t.mode IN ('start','correction','retry','worker_chat','consult')
               AND (t.mode!='consult' OR t.parent_turn_id IS NOT NULL)
               AND t.session_id=r.worker_session_id AND s.role='worker'
               AND a.attempt_no=r.current_attempt AND a.status NOT IN ('superseded','cancelled')
               AND r.status NOT IN ('done','failed')",
            [token, host],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, u32>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, i64>(10)?,
                ))
            },
        )
        .optional()?;
    let Some((
        id,
        mode_raw,
        attempt_id,
        run,
        repo,
        branch,
        mirror,
        base,
        number,
        vendor,
        review_raw,
    )) = row
    else {
        return Ok(None);
    };
    let Some(mode) = WorkerMode::parse(&mode_raw) else {
        return Ok(None);
    };
    let review_only = match review_raw {
        0 => false,
        1 => true,
        _ => return Ok(None),
    };
    let can_stage = !review_only
        && mode.allows_staging()
        && polyclave_store::decode_enum::<polyclave_proto::Vendor>(&vendor)
            .ok()
            .is_some_and(|v| crate::vendor_capabilities(v).uses_host_staging);
    grants::WorkerToolRole::from_flags(mode.is_consult(), can_stage, review_only)
        .map_err(|_| Error::Invalid("inconsistent worker MCP role capabilities"))?;
    Ok(Some(ActiveTurn {
        id,
        mode,
        can_stage,
        review_only,
        attempt: AttemptScope {
            id: attempt_id,
            number,
            run,
            repo,
            branch,
            mirror,
            base,
        },
    }))
}

fn receipt(db: &Connection, id: i64) -> Result<Option<Submit>> {
    let s = db
        .query_row(
            "SELECT payload_json FROM results WHERE attempt_id=?1 AND accepted=1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    Ok(s.map(|s| serde_json::from_str(&s)).transpose()?)
}

#[derive(Debug)]
enum CallError {
    Expired,
    Invalid,
    Conflict,
    Storage,
}
impl From<Error> for CallError {
    fn from(e: Error) -> Self {
        match e {
            Error::ConflictError | Error::BusyError => Self::Conflict,
            Error::Invalid(_) => Self::Invalid,
            _ => Self::Storage,
        }
    }
}
fn decode<T: serde::de::DeserializeOwned>(v: Value) -> std::result::Result<T, CallError> {
    serde_json::from_value(v).map_err(|_| CallError::Invalid)
}
fn safe_text(text: String, token: &str, max: usize) -> std::result::Result<String, CallError> {
    if text.len() > max || text.trim().is_empty() || text.contains(token) {
        Err(CallError::Invalid)
    } else {
        Ok(text)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StageCommit {
    message: String,
    paths: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Blocked {
    reason: String,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    run_id: String,
    branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sha: Option<String>,
    /// The Worker's own test summary. Never a host check; stored labelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tests: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tests_status: Option<String>,
    /// What the Worker did not finish or could not verify.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    not_done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    complete: Option<bool>,
    /// Final report text (required for review-only submissions with no commit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    report: Option<String>,
}

impl Submit {
    // A commit resend may omit its existing report. A review-only submission
    // is identified by the report itself and cannot change or omit it.
    fn same_delivery(&self, other: &Self) -> bool {
        fn norm_sha(s: Option<&str>) -> Option<&str> {
            s.map(str::trim).filter(|v| !v.is_empty())
        }
        fn norm_report(s: Option<&str>) -> Option<&str> {
            s.filter(|v| !v.trim().is_empty())
        }
        let a_sha = norm_sha(self.sha.as_deref());
        let b_sha = norm_sha(other.sha.as_deref());
        let a_report = norm_report(self.report.as_deref());
        let b_report = norm_report(other.report.as_deref());
        self.run_id == other.run_id
            && self.branch == other.branch
            && a_sha == b_sha
            && if a_sha.is_some() {
                b_report.is_none_or(|incoming| a_report == Some(incoming))
            } else {
                a_report == b_report
            }
    }

    /// Both the optimistic read and the serialized writer use this comparison.
    /// A receipt is final for its Attempt, including a declaration of partial work.
    fn replay_response(&self, next: &Self) -> Value {
        let complete = self.complete.unwrap_or(true);
        let (outcome, text, rejected) = if !self.same_delivery(next) {
            (
                "different_result",
                "Rejected: a different result was already accepted for this Attempt.",
                true,
            )
        } else if complete != next.complete.unwrap_or(true) {
            (
                "completion_changed",
                "Rejected: the first receipt has a different completion status.",
                true,
            )
        } else if self.tests != next.tests
            || self.tests_status != next.tests_status
            || self.not_done != next.not_done
        {
            (
                "notes_changed",
                "Already accepted. Changed notes were not saved.",
                false,
            )
        } else if self.report != next.report
            || self.complete != next.complete
            || self.sha != next.sha
        {
            // Optional fields normalized or omitted on a compatible resend.
            ("unchanged", "Already accepted.", false)
        } else {
            ("duplicate", "Already accepted.", false)
        };
        let hint = if rejected {
            " You may continue discussing the work. A new delivery requires a separately authorized Attempt within budget."
        } else {
            ""
        };
        json!({
            "isError":rejected,
            "content":[
                {"type":"text", "text":text},
                {"type":"text", "text":format!("Completion status was not updated. The first receipt remains complete={complete}.{hint}")}
            ],
            "structuredContent":{
                "outcome":outcome, "completion_updated":false, "accepted_complete":complete
            }
        })
    }
}
/// The Worker's optional notes, validated. `None` means "not sent".
#[derive(Default)]
struct ClaimNotes {
    tests: Option<String>,
    status: Option<polyclave_proto::TestStatus>,
}

/// Rejects a note that is too long or carries the turn token, and a claimed
/// status that is not one the approval card knows. A blank note counts as not
/// sent.
fn claim_notes(data: &Submit, token: &str) -> std::result::Result<ClaimNotes, ()> {
    let note = |v: Option<&str>, max: usize| -> std::result::Result<Option<String>, ()> {
        match v.map(str::trim) {
            None | Some("") => Ok(None),
            Some(v) => safe_text(v.to_owned(), token, max)
                .map(Some)
                .map_err(|_| ()),
        }
    };
    let tests = note(data.tests.as_deref(), 2000)?;
    // `not_done` needs no storage of its own: the whole receipt is kept.
    let _ = note(data.not_done.as_deref(), 4000)?;
    let status = match data.tests_status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => Some(polyclave_proto::TestStatus::parse(raw).ok_or(())?),
    };
    if status.is_some() && tests.is_none() {
        return Err(());
    }
    Ok(ClaimNotes { tests, status })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    text: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Consult {
    question: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    query: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    kind: MemoryKind,
    title: String,
    content: String,
    #[serde(default)]
    tags: Vec<String>,
}

pub fn worker_tool_definitions(read_only: bool, can_stage: bool, review_only: bool) -> Vec<Value> {
    grants::checked_worker_grant(read_only, can_stage, review_only)
        .map(grants::WorkerGrant::tools_cloned)
        .unwrap_or_default()
}
fn tool_text(text: &str, is_error: bool) -> Value {
    json!({"content":[{"type":"text","text":text}],"isError":is_error})
}
fn rpc_error(id: Value, code: i32, message: &str) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})).into_response()
}

async fn handle(State(mcp): State<Mcp>, req: Request<Body>) -> Response {
    if req.headers().contains_key(header::ORIGIN) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .filter(|s| !s.is_empty() && s.len() <= 256);
    let Some(token) = token.map(str::to_owned) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let bytes = match to_bytes(req.into_body(), 65536).await {
        Ok(b) => b,
        Err(_) => return StatusCode::PAYLOAD_TOO_LARGE.into_response(),
    };
    let request = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => {
            return match tokio::task::spawn_blocking(move || mcp.authorize(&token)).await {
                Ok(Ok(Some(_))) => rpc_error(Value::Null, -32700, "Parse error"),
                Ok(Ok(None)) => StatusCode::UNAUTHORIZED.into_response(),
                _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            }
        }
    };
    match tokio::task::spawn_blocking(move || mcp.dispatch(request, &token)).await {
        Ok(response) => response,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    const WORKER: &str = "fixture-active";

    struct DummyHost;
    impl HostTools for DummyHost {
        fn verified_tip(&self, _attempt: &AttemptScope, sha: &str) -> Result<bool> {
            Ok(sha == "a".repeat(40))
        }
        fn consult_read_only(&self, attempt: &AttemptScope, q: &str) -> Result<String> {
            Ok(format!("{}: {q}", attempt.run))
        }
    }

    fn fixture() -> (tempfile::TempDir, Store, Router) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("temp.sqlite")).unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "
                    INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                        VALUES('p','Test','codex_cli','[]','now');
                    INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                        VALUES('s','Hub','hub','repo','p','test','now'), ('w','Worker','worker','repo','p','test','now');
                    INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                        VALUES('t','s','repo','Test','{}','explicit_user','active','now','now');
                    INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                        mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                        VALUES('run','t','s','w','request','repo','codex','test','host-mirror','main','base','running',1,'now','now');
                    INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
                        VALUES('run',1,'agent/run/a1','worktree','running','now');
                    INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                        VALUES(1,'w','run',1,'start','running','authorized','host','boot','fixture-active','now');
                    ",
                )?;
                Ok(())
            })
            .unwrap();
        let app = Mcp::new(store.clone(), "host", Arc::new(DummyHost)).router();
        (dir, store, app)
    }

    async fn rpc(app: Router, token: &str, method: &str, args: Value) -> (StatusCode, Value) {
        let request = Request::post("/mcp")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(
                json!({"jsonrpc":"2.0","id":1,"method":method,"params":args}).to_string(),
            ))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        (
            response.status(),
            serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap())
                .unwrap_or(Value::Null),
        )
    }

    async fn call(app: Router, token: &str, name: &str, args: Value) -> (StatusCode, Value) {
        rpc(
            app,
            token,
            "tools/call",
            json!({"name":name,"arguments":args}),
        )
        .await
    }

    fn accepted(store: &Store) -> i64 {
        store
            .read(|db| {
                Ok(
                    db.query_row("SELECT count(*) FROM results WHERE accepted=1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap()
    }

    #[tokio::test]
    async fn non_review_run_without_commit_is_still_refused() {
        let (_dir, store, app) = fixture();
        for missing_sha in [
            json!({"run_id":"run","branch":"agent/run/a1","complete":true,"report":"VERDICT: APPROVE"}),
            json!({"run_id":"run","branch":"agent/run/a1","sha":"","complete":true,"report":"VERDICT: APPROVE"}),
        ] {
            let (status, body) = call(app.clone(), WORKER, "submit_result", missing_sha).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["result"]["isError"], true, "{body}");
            assert!(
                body["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("commit SHA is required"),
                "{body}"
            );
        }
        assert_eq!(accepted(&store), 0);
    }

    #[tokio::test]
    async fn review_only_run_accepts_report_without_commit_and_stores_verdict() {
        let (_dir, store, app) = fixture();
        store
            .write(|db| {
                db.execute("UPDATE runs SET review_only=1 WHERE id='run'", [])?;
                Ok(())
            })
            .unwrap();

        let (status, listed) = rpc(app.clone(), WORKER, "tools/list", json!({})).await;
        assert_eq!(status, StatusCode::OK);
        let tools = listed["result"]["tools"].as_array().unwrap();
        assert!(!tools.iter().any(|t| t["name"] == "commit_and_stage"));
        let submit_tool = tools.iter().find(|t| t["name"] == "submit_result").unwrap();
        let required: Vec<&str> = submit_tool["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert_eq!(required, vec!["run_id", "branch", "report"]);

        // Submitting a commit SHA or empty report on a review-only Run is refused.
        let (_, with_sha) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","sha":"a".repeat(40),"report":"VERDICT: APPROVE"}),
        )
        .await;
        assert_eq!(with_sha["result"]["isError"], true, "{with_sha}");

        let (_, empty_report) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","report":"   "}),
        )
        .await;
        assert_eq!(empty_report["result"]["isError"], true, "{empty_report}");

        let (_, leaked_token) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","report":format!("leak {WORKER}\nVERDICT: APPROVE")}),
        )
        .await;
        assert_eq!(leaked_token["error"]["code"], -32602, "{leaked_token}");
        assert_eq!(accepted(&store), 0);

        // Submitting a valid report without a commit succeeds and stores report + parsed verdict.
        let report = "Checked callers and frequency.\nVERDICT: APPROVE WITH NITS";
        let (status, ok_body) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","complete":true,"report":report}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ok_body["result"]["isError"], false, "{ok_body}");
        assert_eq!(accepted(&store), 1);

        let (stored_report, stored_verdict): (Option<String>, Option<String>) = store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT report_text, review_verdict FROM attempts WHERE id=1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
        assert_eq!(stored_report.as_deref(), Some(report));
        assert_eq!(stored_verdict.as_deref(), Some("APPROVE WITH NITS"));

        // Idempotent resend with identical report succeeds; conflicting report is rejected.
        let (_, resend) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","complete":true,"report":report}),
        )
        .await;
        assert_eq!(resend["result"]["content"][0]["text"], "Already accepted.");
        let (_, conflict) = call(
            app,
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","complete":true,"report":"Different\nVERDICT: REQUEST CHANGES"}),
        )
        .await;
        assert_eq!(conflict["result"]["isError"], true, "{conflict}");
    }

    #[tokio::test]
    async fn review_only_submit_result_parses_last_verdict_before_findings() {
        let (_dir, store, app) = fixture();
        store
            .write(|db| {
                db.execute("UPDATE runs SET review_only=1 WHERE id='run'", [])?;
                Ok(())
            })
            .unwrap();

        let report = "VERDICT: APPROVE\nSummary\nVERDICT: REQUEST CHANGES\n\n1. Missing caller check\n2. Fix edge case";
        let (status, ok_body) = call(
            app,
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","complete":true,"report":report}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ok_body["result"]["isError"], false, "{ok_body}");

        let stored_verdict: Option<String> = store
            .read(|db| {
                Ok(
                    db.query_row("SELECT review_verdict FROM attempts WHERE id=1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(stored_verdict.as_deref(), Some("REQUEST CHANGES"));
    }

    #[tokio::test]
    async fn commit_resend_with_same_or_absent_report_is_accepted_and_different_report_refused() {
        let (_dir, store, app) = fixture();
        let sha = "a".repeat(40);
        let stored_report = "Checked callers and frequency.\nVERDICT: APPROVE";

        let (status, first) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"report":stored_report}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(first["result"]["isError"], false, "{first}");
        assert_eq!(accepted(&store), 1);

        // Resend with absent (omitted or blank) report or identical report returns "Already accepted."
        // without dropping or replacing the stored report.
        for resend_args in [
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha}),
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"report":"   "}),
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"report":stored_report}),
        ] {
            let (status, resend) = call(app.clone(), WORKER, "submit_result", resend_args).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(resend["result"]["isError"], false, "{resend}");
            assert_eq!(resend["result"]["content"][0]["text"], "Already accepted.");
        }

        // Resend with the same SHA but a different non-empty report is refused.
        let (status, conflict) = call(
            app,
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"report":"Changed report"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(conflict["result"]["isError"], true, "{conflict}");
        assert!(
            conflict["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("a different result was already accepted"),
            "{conflict}"
        );
        assert_eq!(accepted(&store), 1);

        let kept_report: Option<String> = store
            .read(|db| {
                Ok(
                    db.query_row("SELECT report_text FROM attempts WHERE id=1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(kept_report.as_deref(), Some(stored_report));
    }

    #[tokio::test]
    async fn commit_resend_adding_non_empty_report_when_none_stored_is_refused() {
        let (_dir, store, app) = fixture();
        let sha = "a".repeat(40);

        let (status, first) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(first["result"]["isError"], false, "{first}");

        // Same SHA and still absent report -> Already accepted.
        let (_, resend_empty) = call(
            app.clone(),
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha}),
        )
        .await;
        assert_eq!(
            resend_empty["result"]["content"][0]["text"],
            "Already accepted."
        );

        // Same SHA with a newly added non-empty report must be refused, not silently dropped.
        let (_, conflict) = call(
            app,
            WORKER,
            "submit_result",
            json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"report":"Late report"}),
        )
        .await;
        assert_eq!(conflict["result"]["isError"], true, "{conflict}");
        assert!(
            conflict["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("a different result was already accepted"),
            "{conflict}"
        );
        let stored_report: Option<String> = store
            .read(|db| {
                Ok(
                    db.query_row("SELECT report_text FROM attempts WHERE id=1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(stored_report, None);
    }

    #[tokio::test]
    async fn drifted_catalog_fails_closed_at_router_without_host_or_ledger_effects() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingHost(Arc<AtomicUsize>);
        impl HostTools for CountingHost {
            fn verified_tip(&self, _attempt: &AttemptScope, _sha: &str) -> Result<bool> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(true)
            }
            fn consult_read_only(&self, _attempt: &AttemptScope, _q: &str) -> Result<String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok("unexpected".into())
            }
            fn commit_and_stage(
                &self,
                _attempt: &AttemptScope,
                _turn_id: i64,
                _message: &str,
                _paths: Option<&[String]>,
            ) -> Result<String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok("a".repeat(40))
            }
        }

        let (_dir, store, _unused_app) = fixture();
        let host_calls = Arc::new(AtomicUsize::new(0));
        let mcp = Mcp::new(store.clone(), "host", Arc::new(CountingHost(host_calls.clone())))
            .with_grant_override(Arc::new(|role| {
                let mut drifted = grants::checked_worker_grant(
                    matches!(
                        role,
                        grants::WorkerToolRole::Consult | grants::WorkerToolRole::ReviewConsult
                    ),
                    role == grants::WorkerToolRole::StagingCapable,
                    matches!(
                        role,
                        grants::WorkerToolRole::ReviewOnly | grants::WorkerToolRole::ReviewConsult
                    ),
                )?
                .tools_cloned();
                drifted.push(json!({
                    "name": "unexpected_extra",
                    "description": "must fail closed",
                    "inputSchema": {"type": "object", "properties": {}, "required": [], "additionalProperties": false}
                }));
                grants::validate_worker_catalog(role, &drifted)
            }));
        let app = mcp.router();

        for (method, params) in [
            ("initialize", json!({"protocolVersion":"2025-06-18"})),
            ("ping", json!({})),
            ("tools/list", json!({})),
            (
                "tools/call",
                json!({"name":"submit_result","arguments":{"run_id":"run","branch":"agent/run/a1","sha":"a".repeat(40)}}),
            ),
            (
                "tools/call",
                json!({"name":"report_progress","arguments":{"text":"should not write"}}),
            ),
            (
                "tools/call",
                json!({"name":"commit_and_stage","arguments":{"message":"should not stage"}}),
            ),
            (
                "tools/call",
                json!({"name":"consult","arguments":{"question":"should not consult"}}),
            ),
        ] {
            let (status, _) = rpc(app.clone(), WORKER, method, params).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{method}");
        }
        let bad_json = Request::post("/mcp")
            .header("authorization", format!("Bearer {WORKER}"))
            .body(Body::from("{broken"))
            .unwrap();
        assert_eq!(
            app.oneshot(bad_json).await.unwrap().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(host_calls.load(Ordering::SeqCst), 0);
        assert_eq!(accepted(&store), 0);
        let events: i64 = store
            .read(|db| Ok(db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(events, 0);

        // Defense-in-depth: direct call() also rejects tools outside the grant.
        let (turn, _) = Mcp::new(store.clone(), "host", Arc::new(DummyHost))
            .authorize(WORKER)
            .unwrap()
            .unwrap();
        let review_grant = grants::checked_worker_grant(false, false, true).unwrap();
        let err = Mcp::new(store, "host", Arc::new(DummyHost))
            .call(
                "commit_and_stage",
                json!({"message":"blocked"}),
                WORKER,
                turn,
                review_grant,
            )
            .unwrap_err();
        assert!(matches!(err, CallError::Invalid));
    }

    /// The review grant refuses `memory_brief` before this code runs, so the
    /// handler is called directly. The turn is the one authentication returns.
    #[test]
    fn memory_brief_on_a_review_only_turn_applies_the_blind_allowlist() {
        let (_dir, store, _app) = fixture();
        store
            .write(|db| {
                let mut add = db.prepare(
                    "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,evidence_json,status,created_by,source_run_id,created_at,updated_at)
                     VALUES(?1,'project','repo','decision','Title',?2,?3,?4,'verified',?5,?6,'2026','2026')",
                )?;
                for (id, content, tag, evidence, by, run) in [
                    ("rule", "Never delete rows", "[]", None, "user", None),
                    ("claim", "claim-text", "[\"self_claim\"]", None, "user", None),
                    ("own", "own-text", "[]", None, "codex", Some("run")),
                    ("verdict", "verdict-text", "[\"review_verdict\"]", None, "user", None),
                    ("score", "score-text", "[]", Some("{\"score\":9}"), "user", None),
                    ("note", "note-text", "[\"private_note\"]", None, "user", None),
                    ("mixed", "mixed-text. Verdict: APPROVE", "[]", None, "user", None),
                ] {
                    add.execute(params![id, content, tag, evidence, by, run])?;
                }
                Ok(())
            })
            .unwrap();
        let mcp = Mcp::new(store.clone(), "host", Arc::new(DummyHost));
        let brief = || {
            let turn = mcp.auth(WORKER).unwrap().unwrap();
            let grant = grants::checked_worker_grant(false, false, false).unwrap();
            let reply = mcp
                .call("memory_brief", json!({}), WORKER, turn, grant)
                .unwrap();
            reply["content"][0]["text"].as_str().unwrap().to_owned()
        };
        let hidden = [
            "claim-text",
            "own-text",
            "verdict-text",
            "score-text",
            "mixed-text",
        ];

        let worker = brief();
        for text in hidden {
            assert!(worker.contains(text), "{text}: {worker}");
        }
        assert!(!worker.contains("note-text"), "{worker}");

        store
            .write(|db| {
                db.execute("UPDATE runs SET review_only=1", [])?;
                Ok(())
            })
            .unwrap();
        let reviewer = brief();
        assert!(reviewer.contains("role=\"reviewer\""), "{reviewer}");
        assert!(reviewer.contains("Never delete rows"), "{reviewer}");
        for text in hidden.iter().chain(&["note-text"]) {
            assert!(!reviewer.contains(text), "{text}: {reviewer}");
        }
        // Withheld, without saying why: the reason would describe an earlier round.
        assert!(reviewer.contains("- withheld:"), "{reviewer}");
        for reason in ["self_claim", "prior_review", "private"] {
            assert!(!reviewer.contains(reason), "{reason}: {reviewer}");
        }
    }
}
