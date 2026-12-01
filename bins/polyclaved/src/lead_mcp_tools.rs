use crate::{
    lead_http::{daemon_request, daemon_request_with_timeout, DEFAULT_HTTP_TIMEOUT},
    lead_mcp::LeadMcpConfig,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use uuid::Uuid;

const DEFAULT_WAIT_TIMEOUT_SECS: u64 = 300;
const MAX_WAIT_TIMEOUT_SECS: u64 = 3600;
const DEFAULT_POLL_INTERVAL_MS: u64 = 5000;
const MIN_POLL_INTERVAL_MS: u64 = 50;
const MAX_POLL_INTERVAL_MS: u64 = 30_000;

pub(crate) fn lead_tool_list() -> Value {
    json!([
        {
            "name": "list_sessions",
            "description": "List Polyclave Hub sessions and registered repositories from the local daemon.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "list_tickets",
            "description": "List Tickets from the local Polyclave daemon.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "create_ticket",
            "description": "Create a Ticket on a Hub session by recording a non-dispatching basis message (never interrupting an active Hub turn) and creating the Ticket with explicit allowed_paths.",
            "inputSchema": {
                "type": "object",
                "required": ["session_id", "title", "goal", "allowed_paths"],
                "properties": {
                    "session_id": { "type": "string", "description": "Target Hub session ID." },
                    "title": { "type": "string", "description": "Short Ticket title." },
                    "goal": { "type": "string", "description": "Mandate goal." },
                    "allowed_paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "Repository-relative allowed path prefixes or globs."
                    },
                    "forbidden_actions": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional forbidden actions."
                    },
                    "acceptance_criteria": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Optional acceptance criteria."
                    },
                    "max_runs": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 20,
                        "description": "Maximum Runs for this Ticket (1-20, default 4)."
                    },
                    "basis_text": {
                        "type": "string",
                        "description": "Optional basis message text (defaults to title)."
                    }
                }
            }
        },
        {
            "name": "extend_ticket",
            "description": "Extend an existing Ticket's max_runs budget.",
            "inputSchema": {
                "type": "object",
                "required": ["ticket_id", "add_runs"],
                "properties": {
                    "ticket_id": { "type": "string" },
                    "add_runs": { "type": "integer", "minimum": 1 }
                }
            }
        },
        {
            "name": "dispatch_run",
            "description": "Dispatch a Polyclave Worker Run under an active Ticket.",
            "inputSchema": {
                "type": "object",
                "required": ["hub_session_id", "ticket_id", "vendor", "repo_cwd", "base_branch", "instructions"],
                "properties": {
                    "hub_session_id": { "type": "string" },
                    "request_id": { "type": "string", "description": "Optional idempotency key (auto-generated UUID if omitted)." },
                    "ticket_id": { "type": "string" },
                    "vendor": { "type": "string", "enum": ["codex", "claude", "agy", "dsh"] },
                    "model": { "type": "string" },
                    "reasoning_effort": { "type": "string", "enum": ["low", "medium", "high", "max"] },
                    "repo_cwd": { "type": "string" },
                    "base_branch": { "type": "string" },
                    "instructions": { "type": "string" }
                }
            }
        },
        {
            "name": "get_run",
            "description": "Fetch a single Run's status, commit summary, and evidence.",
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "properties": {
                    "run_id": { "type": "string" }
                }
            }
        },
        {
            "name": "wait_runs",
            "description": "Wait until every listed Run leaves pending/running (or timeout_secs elapses).",
            "inputSchema": {
                "type": "object",
                "required": ["run_ids"],
                "properties": {
                    "run_ids": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1
                    },
                    "timeout_secs": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 3600,
                        "description": "Max seconds to wait (1-3600, default 300)."
                    },
                    "poll_interval_ms": {
                        "type": "integer",
                        "minimum": 50,
                        "maximum": 30000,
                        "description": "Polling interval in milliseconds (50-30000, default 5000)."
                    }
                }
            }
        },
        {
            "name": "resolve_run",
            "description": "Resolve a needs_review or interrupted Run (accept, fail, or allow_retry).",
            "inputSchema": {
                "type": "object",
                "required": ["run_id", "decision", "note"],
                "properties": {
                    "run_id": { "type": "string" },
                    "decision": { "type": "string", "enum": ["accept", "fail", "allow_retry"] },
                    "note": { "type": "string" },
                    "seen_sha": { "type": "string" }
                }
            }
        },
        {
            "name": "open_pr_gate",
            "description": "Open a PR Gate for a verified Run (host derives branch, title, and risk from the Run).",
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "properties": {
                    "run_id": { "type": "string" },
                    "hub_session_id": { "type": "string" },
                    "repo_slug": { "type": "string" },
                    "review_mode": { "type": "string" },
                    "reviewers": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["vendor", "model"],
                            "properties": {
                                "vendor": { "type": "string" },
                                "model": { "type": "string" },
                                "reasoning_effort": { "type": "string" }
                            }
                        }
                    }
                }
            }
        },
        {
            "name": "get_pr_gate",
            "description": "Fetch a PR Gate's status, reviews, and optionally its bounded diff.",
            "inputSchema": {
                "type": "object",
                "required": ["gate_id"],
                "properties": {
                    "gate_id": { "type": "string" },
                    "include_diff": { "type": "boolean" }
                }
            }
        },
        {
            "name": "approve_pr_gate",
            "description": "Approve a PR Gate awaiting human approval for an exact 40-hex commit SHA.",
            "inputSchema": {
                "type": "object",
                "required": ["gate_id", "expected_sha"],
                "properties": {
                    "gate_id": { "type": "string" },
                    "expected_sha": { "type": "string" },
                    "hub_session_id": { "type": "string" }
                }
            }
        }
    ])
}

pub(crate) fn dispatch_tool(
    config: &LeadMcpConfig,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "list_sessions" => {
            daemon_request(config.port, &config.state_dir, "GET", "/api/sessions", None)
        }
        "list_tickets" => {
            daemon_request(config.port, &config.state_dir, "GET", "/api/tickets", None)
        }
        "create_ticket" => tool_create_ticket(config, args),
        "extend_ticket" => {
            let id = required_id(args, "ticket_id")?;
            let add_runs = args
                .get("add_runs")
                .and_then(Value::as_u64)
                .filter(|&n| n >= 1)
                .ok_or_else(|| "add_runs must be a positive integer".to_owned())?;
            daemon_request(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/tickets/{id}/extend"),
                Some(&json!({ "add_runs": add_runs })),
            )
        }
        "dispatch_run" => tool_dispatch_run(config, args),
        "get_run" => {
            let id = required_id(args, "run_id")?;
            daemon_request(
                config.port,
                &config.state_dir,
                "GET",
                &format!("/api/runs/{id}"),
                None,
            )
        }
        "wait_runs" => tool_wait_runs(config, args),
        "resolve_run" => {
            let id = required_id(args, "run_id")?;
            let decision = required_str(args, "decision")?;
            let note = required_str(args, "note")?;
            let mut body = json!({ "decision": decision, "note": note });
            if let Some(sha_val) = args.get("seen_sha") {
                if !sha_val.is_null() {
                    let sha = sha_val
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| "seen_sha must be a non-empty string".to_owned())?;
                    body["seen_sha"] = json!(sha);
                }
            }
            daemon_request(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/runs/{id}/resolve"),
                Some(&body),
            )
        }
        "open_pr_gate" => {
            let run_id = required_id(args, "run_id")?;
            let mut body = serde_json::Map::new();
            for key in ["hub_session_id", "repo_slug", "review_mode", "reviewers"] {
                if let Some(val) = args.get(key) {
                    if !val.is_null() {
                        body.insert(key.to_owned(), val.clone());
                    }
                }
            }
            daemon_request(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/pr-gates/{run_id}/run"),
                Some(&Value::Object(body)),
            )
        }
        "get_pr_gate" => {
            let gate_id = required_id(args, "gate_id")?;
            let include_diff = match args.get("include_diff") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err("include_diff must be a boolean".to_owned()),
            };
            let gate = daemon_request(
                config.port,
                &config.state_dir,
                "GET",
                &format!("/api/pr-gates/{gate_id}"),
                None,
            )?;
            if include_diff {
                let diff = daemon_request(
                    config.port,
                    &config.state_dir,
                    "GET",
                    &format!("/api/pr-gates/{gate_id}/diff"),
                    None,
                )?;
                Ok(json!({ "gate": gate, "diff": diff }))
            } else {
                Ok(gate)
            }
        }
        "approve_pr_gate" => {
            let gate_id = required_id(args, "gate_id")?;
            let expected_sha = required_str(args, "expected_sha")?;
            let mut body = json!({ "expected_sha": expected_sha });
            if let Some(sid_val) = args.get("hub_session_id") {
                if !sid_val.is_null() {
                    let sid = sid_val
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| "hub_session_id must be a non-empty string".to_owned())?;
                    body["hub_session_id"] = json!(sid);
                }
            }
            daemon_request(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/pr-gates/{gate_id}/approve"),
                Some(&body),
            )
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn tool_create_ticket(config: &LeadMcpConfig, args: &Value) -> Result<Value, String> {
    let session_id = required_id(args, "session_id")?;
    let title = required_str(args, "title")?;
    let goal = required_str(args, "goal")?;
    let allowed_paths = parse_string_array(args, "allowed_paths", true)?;
    let forbidden_actions = parse_optional_string_array(args, "forbidden_actions")?;
    let acceptance_criteria = parse_optional_string_array(args, "acceptance_criteria")?;
    let max_runs = match args.get("max_runs") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| "max_runs must be an integer between 1 and 20".to_owned())?;
            if !(1..=20).contains(&n) {
                return Err("max_runs must be between 1 and 20".to_owned());
            }
            Some(n)
        }
    };
    let basis_text = match args.get("basis_text") {
        None | Some(Value::Null) => title,
        Some(v) => v
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "basis_text must be a non-empty string".to_owned())?,
    };

    let msg_req_id = format!("lead-ticket-{}", Uuid::new_v4().simple());
    let msg = daemon_request(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/sessions/{session_id}/messages"),
        Some(&json!({
            "request_id": msg_req_id,
            "text": basis_text,
            "basis_only": true
        })),
    )?;
    let message_id = msg
        .get("id")
        .and_then(Value::as_i64)
        .ok_or_else(|| "daemon did not return a numeric basis message id".to_owned())?;
    let mandate = json!({
        "goal": goal,
        "allowed_paths": allowed_paths,
        "forbidden_actions": forbidden_actions,
        "acceptance_criteria": acceptance_criteria
    });
    let mut ticket_body = json!({
        "message_id": message_id,
        "title": title,
        "mandate": mandate
    });
    if let Some(n) = max_runs {
        ticket_body["max_runs"] = json!(n);
    }
    daemon_request(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/sessions/{session_id}/tickets"),
        Some(&ticket_body),
    )
}

fn tool_dispatch_run(config: &LeadMcpConfig, args: &Value) -> Result<Value, String> {
    let hub_session_id = required_id(args, "hub_session_id")?;
    let ticket_id = required_id(args, "ticket_id")?;
    let vendor = required_str(args, "vendor")?;
    let repo_cwd = required_str(args, "repo_cwd")?;
    let base_branch = required_str(args, "base_branch")?;
    let instructions = required_str(args, "instructions")?;
    let request_id = match args.get("request_id") {
        None | Some(Value::Null) => format!("lead-run-{}", Uuid::new_v4().simple()),
        Some(v) => v
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "request_id must be a non-empty string".to_owned())?,
    };
    let mut body = json!({
        "hub_session_id": hub_session_id,
        "request_id": request_id,
        "ticket_id": ticket_id,
        "vendor": vendor,
        "repo_cwd": repo_cwd,
        "base_branch": base_branch,
        "instructions": instructions
    });
    if let Some(model_val) = args.get("model") {
        if !model_val.is_null() {
            let model = model_val
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "model must be a non-empty string".to_owned())?;
            body["model"] = json!(model);
        }
    }
    if let Some(effort_val) = args.get("reasoning_effort") {
        if !effort_val.is_null() {
            let effort = effort_val
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| "reasoning_effort must be a non-empty string".to_owned())?;
            body["reasoning_effort"] = json!(effort);
        }
    }
    daemon_request(
        config.port,
        &config.state_dir,
        "POST",
        "/api/runs",
        Some(&body),
    )
}

fn tool_wait_runs(config: &LeadMcpConfig, args: &Value) -> Result<Value, String> {
    let ids = parse_string_array(args, "run_ids", true)?;
    for id in &ids {
        validate_id_segment("run_id", id)?;
    }
    let timeout_secs = match args.get("timeout_secs") {
        None | Some(Value::Null) => DEFAULT_WAIT_TIMEOUT_SECS,
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| "timeout_secs must be an integer between 1 and 3600".to_owned())?;
            if !(1..=MAX_WAIT_TIMEOUT_SECS).contains(&n) {
                return Err(format!(
                    "timeout_secs must be between 1 and {MAX_WAIT_TIMEOUT_SECS}"
                ));
            }
            n
        }
    };
    let poll_ms = match args.get("poll_interval_ms") {
        None | Some(Value::Null) => DEFAULT_POLL_INTERVAL_MS,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format!(
                    "poll_interval_ms must be an integer between {MIN_POLL_INTERVAL_MS} and {MAX_POLL_INTERVAL_MS}"
                )
            })?;
            if !(MIN_POLL_INTERVAL_MS..=MAX_POLL_INTERVAL_MS).contains(&n) {
                return Err(format!(
                    "poll_interval_ms must be between {MIN_POLL_INTERVAL_MS} and {MAX_POLL_INTERVAL_MS}"
                ));
            }
            n
        }
    };

    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut last_results: Vec<Value> = Vec::new();
    loop {
        let mut results = Vec::with_capacity(ids.len());
        let mut all_settled = true;
        let mut timed_out_mid_sweep = false;
        for id in &ids {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                timed_out_mid_sweep = true;
                all_settled = false;
                break;
            }
            let req_timeout = remaining.min(DEFAULT_HTTP_TIMEOUT);
            let detail = daemon_request_with_timeout(
                config.port,
                &config.state_dir,
                "GET",
                &format!("/api/runs/{id}"),
                None,
                req_timeout,
            )?;
            let run = detail.get("run").unwrap_or(&detail);
            let status = run
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if matches!(status, "pending" | "running") {
                all_settled = false;
            }
            results.push(json!({
                "id": id,
                "status": status,
                "result_sha": run.get("result_sha").cloned().unwrap_or(Value::Null),
                "observed_sha": run.get("observed_sha").cloned().unwrap_or(Value::Null),
                "detail": run.get("detail").cloned().unwrap_or(Value::Null)
            }));
        }
        if !timed_out_mid_sweep {
            last_results = results;
        }
        if all_settled || Instant::now() >= deadline {
            return Ok(json!({
                "completed": all_settled,
                "runs": last_results
            }));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining.min(Duration::from_millis(poll_ms)));
    }
}

fn parse_string_array(args: &Value, key: &str, non_empty: bool) -> Result<Vec<String>, String> {
    let arr = args
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{key} must be an array of strings"))?;
    if non_empty && arr.is_empty() {
        return Err(format!("{key} must not be empty"));
    }
    arr.iter()
        .map(|v| {
            v.as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("each item in {key} must be a non-empty string"))
        })
        .collect()
}

fn parse_optional_string_array(args: &Value, key: &str) -> Result<Vec<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(_) => parse_string_array(args, key, false),
    }
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{key} is required and must be a non-empty string"))
}

fn required_id<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    let val = required_str(args, key)?;
    validate_id_segment(key, val)?;
    Ok(val)
}

pub(crate) fn validate_id_segment(key: &str, val: &str) -> Result<(), String> {
    if val.is_empty()
        || !val
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "{key} must contain only ASCII letters, digits, '-' or '_'"
        ));
    }
    Ok(())
}
