use crate::{
    lead_http::{
        daemon_request_with_cancel, daemon_request_with_deadline, DaemonError, DEFAULT_HTTP_TIMEOUT,
    },
    lead_mcp::LeadMcpConfig,
};
use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use uuid::Uuid;

const DEFAULT_WAIT_TIMEOUT_SECS: u64 = 15;
const MAX_WAIT_TIMEOUT_SECS: u64 = 3600;
const DEFAULT_POLL_INTERVAL_MS: u64 = 5000;
const MIN_POLL_INTERVAL_MS: u64 = 50;
const MAX_POLL_INTERVAL_MS: u64 = 30_000;
const ALLOWED_VENDORS: &[&str] = &["codex", "claude", "agy", "dsh", "mcode"];
const ALLOWED_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const ALLOWED_DECISIONS: &[&str] = &["accept", "fail", "allow_retry", "confirm_failed"];
const ALLOWED_REVIEW_MODES: &[&str] = &[
    "off",
    "daily_heterogeneous",
    "token_saver_blind",
    "milestone_cross_review",
];
const ALLOWED_GATE_KINDS: &[&str] = &["per_run", "job_branch"];
const ALLOWED_CONTROL_MODES: &[&str] = &["internal_hub", "external_hub"];

pub(crate) fn lead_tool_list() -> Value {
    let mut tools = json!([
        {"name":"register_project","description":"Register a repository.","annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","required":["repo_cwd"],"properties":{"repo_cwd":{"type":"string"},"name":{"type":"string"}},"additionalProperties":false}},
        {"name":"list_projects","description":"List registered projects.","annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","properties":{"include_hidden":{"type":"boolean","default":true}},"additionalProperties":false}},
        {"name":"set_project_hidden","description":"Set project visibility.","annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","required":["repo_cwd","hidden"],"properties":{"repo_cwd":{"type":"string"},"hidden":{"type":"boolean"}},"additionalProperties":false}},
        {"name":"get_review_policy","description":"Get the review policy.","annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"set_review_policy","description":"Set the review policy.","annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","required":["mode","blind_seats"],"properties":{"mode":{"type":"string"},"blind_seats":{"type":"array","items":{"type":"object"}},"scm_policy":{"type":"string"},"auto_gate_on_done":{"type":"boolean"},"max_revise_rounds":{"type":"integer","minimum":0}},"additionalProperties":false}},
        {"name":"get_repo_scm","description":"Get repository SCM settings.","annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","properties":{"repo_slug":{"type":"string"}},"additionalProperties":false}},
        {"name":"list_attention","description":"List items needing attention.","annotations":{"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"set_repo_scm","description":"Set repository SCM settings.","annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":true,"openWorldHint":false},"inputSchema":{"type":"object","required":["repo_slug"],"properties":{"repo_slug":{"type":"string"},"protected_mode":{"type":["string","null"]},"merger_login":{"type":["string","null"]},"merge_mode":{"type":["string","null"]},"extra_sensitive_paths":{"type":"array","items":{"type":"string"}}},"additionalProperties":false}},
    ]);
    let existing = json!([
        {
            "name": "list_sessions",
            "description": "List Polyclave Hub sessions and registered repositories from the local daemon.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "list_tickets",
            "description": "List Tickets from the local Polyclave daemon.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "create_ticket",
            "description": "Create a Ticket on a Hub session by recording a non-dispatching basis message (never interrupting an active Hub turn) and creating the Ticket with explicit allowed_paths.",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": false
            },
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
                    "expandable_paths": {
                        "type": "array",
                        "items": { "type": "string", "minLength": 1 },
                        "description": "Optional path prefixes or globs that are not writable yet. Single files in them can be added later through scope expansion."
                    },
                    "protected_paths": {
                        "type": "array",
                        "items": { "type": "string", "minLength": 1 },
                        "description": "Optional path prefixes or globs that scope expansion never unlocks, in addition to the built-in protected files."
                    },
                    "forbidden_paths": {
                        "type": "array",
                        "items": { "type": "string", "minLength": 1 },
                        "description": "Optional path prefixes or globs that scope expansion always refuses as out of scope."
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
                        "maximum": polyclave_store::MAX_TICKET_RUNS,
                        "description": format!("Maximum Runs for this Ticket (1-{}, default 4).", polyclave_store::MAX_TICKET_RUNS)
                    },
                    "basis_text": {
                        "type": "string",
                        "description": "Lead's summary, not user-authored text (defaults to title)."
                    },
                    "origin_message_id": {
                        "type": "integer", "minimum": 1,
                        "description": "When relaying a Hub input, use the original user message ID in this session. Never use an observation."
                    },
                    "request_id": {
                        "type":"string",
                        "description":"Unique local action ID. Reuse on retry. Defaults to a digest of this scoped action."
                    }
                }
            }
        },
        {
            "name": "extend_ticket",
            "description": "Extend an existing Ticket's max_runs budget.",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": false
            },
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
            "name": "close_ticket",
            "description": "Close an existing Ticket.",
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false },
            "inputSchema": {
                "type": "object",
                "required": ["ticket_id", "status"],
                "properties": {
                    "ticket_id": { "type": "string" },
                    "status": { "type": "string", "enum": ["done", "cancelled"] }
                }
            }
        },
        {
            "name": "dispatch_run",
            "description": "Dispatch a Polyclave Worker Run under an active Ticket.",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["hub_session_id", "ticket_id", "vendor", "repo_cwd", "base_branch", "instructions"],
                "properties": {
                    "hub_session_id": { "type": "string" },
                    "request_id": { "type": "string", "description": "Optional idempotency key (auto-generated UUID if omitted)." },
                    "ticket_id": { "type": "string" },
                    "vendor": { "type": "string", "enum": ["codex", "claude", "agy", "dsh", "mcode"] },
                    "model": { "type": "string" },
                    "reasoning_effort": { "type": "string", "enum": ["low", "medium", "high", "xhigh", "max"] },
                    "repo_cwd": { "type": "string" },
                    "base_branch": { "type": "string" },
                    "instructions": { "type": "string" },
                    "review_only": { "type": "boolean", "description": "Mark this Run review-only so it can submit a report without a commit." }
                }
            }
        },
        {
            "name": "get_run",
            "description": "Fetch a single Run's status, commit summary, and evidence.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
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
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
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
                        "description": "Max seconds to wait (1-3600, default 15)."
                    },
                    "poll_interval_ms": {
                        "type": "integer",
                        "minimum": 50,
                        "maximum": 30000,
                        "description": "Polling interval in milliseconds (50-30000, default 5000)."
                    },
                    "notify": { "type": "boolean", "description": "Enable a desktop notification for attention items." }
                }
            }
        },
        {
            "name": "resolve_run",
            "description": "Resolve a needs_review, interrupted, or failed Run (accept, fail, allow_retry, or confirm_failed).",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["run_id", "decision", "note"],
                "properties": {
                    "run_id": { "type": "string" },
                    "decision": { "type": "string", "enum": ["accept", "fail", "allow_retry", "confirm_failed"] },
                    "note": { "type": "string" },
                    "seen_sha": { "type": "string" }
                }
            }
        },
        {
            "name": "open_pr_gate",
            "description": "Open a PR Gate for a verified Run (host derives branch, title, and risk from the Run; intentionally exposes only review-routing overrides).",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": true
            },
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "additionalProperties": false,
                "properties": {
                    "run_id": { "type": "string" },
                    "hub_session_id": { "type": "string" },
                    "repo_slug": { "type": "string" },
                    "kind": { "type": "string", "enum": ["per_run", "job_branch"] },
                    "branch": { "type": "string" },
                    "job_branch": { "type": "string" },
                    "work_list": { "type": "string" },
                    "review_mode": {
                        "type": "string",
                        "enum": ["off", "daily_heterogeneous", "token_saver_blind", "milestone_cross_review"]
                    },
                    "reviewers": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["vendor", "model"],
                            "additionalProperties": false,
                            "properties": {
                                "vendor": { "type": "string", "enum": ["codex", "claude", "agy", "dsh", "mcode"] },
                                "model": { "type": "string" },
                                "reasoning_effort": { "type": "string", "enum": ["low", "medium", "high", "xhigh", "max"] }
                            }
                        }
                    }
                }
            }
        },
        {
            "name": "get_pr_gate",
            "description": "Fetch a PR Gate's status, reviews, and optionally its bounded diff.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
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
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": true,
                "idempotentHint": false,
                "openWorldHint": true
            },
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
    ]);
    let control_tools = json!([
        {
            "name": "cancel_run",
            "description": "Cancel a running or pending Run via the local Polyclave daemon.",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": true,
                "idempotentHint": false,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["run_id"],
                "additionalProperties": false,
                "properties": {
                    "run_id": { "type": "string" }
                }
            }
        },
        {
            "name": "get_control_mode",
            "description": "Get the project control mode (internal_hub or external_hub) and control epoch for a repository.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["repo_cwd"],
                "additionalProperties": false,
                "properties": {
                    "repo_cwd": { "type": "string" }
                }
            }
        },
        {
            "name": "set_control_mode",
            "description": "Set the project control mode (internal_hub or external_hub) with optional expected_epoch fencing.",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": false,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["repo_cwd", "control_mode"],
                "additionalProperties": false,
                "properties": {
                    "repo_cwd": { "type": "string" },
                    "control_mode": {
                        "type": "string",
                        "enum": ["internal_hub", "external_hub"]
                    },
                    "expected_epoch": {
                        "type": "integer",
                        "minimum": 1
                    },
                    "controller_label": { "type": "string" }
                }
            }
        },
        {
            "name": "preview_delivery",
            "description": "Preview a read-only ticket-owned delivery plan for a local lead/<job> branch and exact lowercase 40-hex commit SHA without modifying refs, contacting remotes, or authorizing publication.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["ticket_id", "lead_branch", "expected_sha"],
                "additionalProperties": false,
                "properties": {
                    "ticket_id": { "type": "string", "description": "Active Ticket ID." },
                    "lead_branch": { "type": "string", "description": "Short local lead/<job> branch name (no refs/heads/ prefix or refspec syntax)." },
                    "expected_sha": { "type": "string", "description": "Expected 40-character lowercase hex candidate commit SHA." }
                }
            }
        },
        {
            "name": "run_privacy_scan",
            "description": "Run the host's trusted read-only privacy scan against an exact local lead/<job> candidate range (expected_base_sha..expected_sha) bound to ticket_id and positive expected_epoch, distinguishing clean, findings, incomplete, and stale (409) without returning paths or matched bytes, modifying refs, contacting remotes, or authorizing push or publication.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            },
            "inputSchema": {
                "type": "object",
                "required": ["ticket_id", "lead_branch", "expected_sha", "expected_base_sha", "expected_epoch"],
                "additionalProperties": false,
                "properties": {
                    "ticket_id": { "type": "string", "description": "Active Ticket ID." },
                    "lead_branch": { "type": "string", "description": "Short local lead/<job> branch name (no refs/heads/ prefix or refspec syntax)." },
                    "expected_sha": { "type": "string", "description": "Expected 40-character lowercase hex candidate head commit SHA." },
                    "expected_base_sha": { "type": "string", "description": "Expected 40-character lowercase hex baseline main commit SHA." },
                    "expected_epoch": { "type": "integer", "minimum": 1, "description": "Expected positive project control epoch." }
                }
            }
        },
        {
            "name": "push_branch",
            "description": "Push a ticket-owned local lead/<job> candidate commit chain (expected_base_sha..expected_sha) bound to ticket_id and positive expected_epoch via the host's controlled native Git transport after re-running the trusted privacy scan and ownership/policy checks. Create-only: never force-pushes, updates existing branches, modifies main, or approves merge. Exact-SHA repeats reconcile or return already_published.",
            "annotations": {
                "readOnlyHint": false,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true
            },
            "inputSchema": {
                "type": "object",
                "required": ["ticket_id", "lead_branch", "expected_sha", "expected_base_sha", "expected_epoch"],
                "additionalProperties": false,
                "properties": {
                    "ticket_id": { "type": "string", "description": "Active Ticket ID." },
                    "lead_branch": { "type": "string", "description": "Short local lead/<job> branch name (no refs/heads/ prefix or refspec syntax)." },
                    "expected_sha": { "type": "string", "description": "Expected 40-character lowercase hex candidate head commit SHA." },
                    "expected_base_sha": { "type": "string", "description": "Expected 40-character lowercase hex baseline main commit SHA." },
                    "expected_epoch": { "type": "integer", "minimum": 1, "description": "Expected positive project control epoch." }
                }
            }
        },
        {
            "name": "get_ci_status",
            "description": "Read-only ticket-bound candidate CI status for a local lead/<job> commit range (expected_base_sha..expected_sha) and positive expected_epoch using the host's configured SCM client and current repository CI policy. Never modifies refs, triggers reruns, downloads logs, accepts caller-provided URLs/paths/tokens/evidence, or confers merge approval or publish authorization. Fails closed as incomplete when SCM is unavailable, truncated, timed out, or stale.",
            "annotations": {
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true
            },
            "inputSchema": {
                "type": "object",
                "required": ["ticket_id", "lead_branch", "expected_sha", "expected_base_sha", "expected_epoch"],
                "additionalProperties": false,
                "properties": {
                    "ticket_id": { "type": "string", "description": "Active Ticket ID." },
                    "lead_branch": { "type": "string", "description": "Short local lead/<job> branch name (no refs/heads/ prefix or refspec syntax)." },
                    "expected_sha": { "type": "string", "description": "Expected 40-character lowercase hex candidate head commit SHA." },
                    "expected_base_sha": { "type": "string", "description": "Expected 40-character lowercase hex baseline main commit SHA." },
                    "expected_epoch": { "type": "integer", "minimum": 1, "description": "Expected positive project control epoch." }
                }
            }
        }
    ]);
    let arr = tools.as_array_mut().expect("tool array");
    arr.extend(existing.as_array().expect("tool array").iter().cloned());
    arr.extend(
        control_tools
            .as_array()
            .expect("tool array")
            .iter()
            .cloned(),
    );
    tools
}

pub(crate) fn dispatch_tool_with_cancel(
    config: &LeadMcpConfig,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    match name {
        "register_project" | "list_projects" | "set_project_hidden" | "get_review_policy"
        | "set_review_policy" | "get_repo_scm" | "set_repo_scm" => {
            onboarding_tool(config, name, args, cancel)
        }
        "list_sessions" => {
            require_empty_object(args, "list_sessions")?;
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "GET",
                "/api/sessions",
                None,
                Some(cancel),
            )
        }
        "list_tickets" => {
            require_empty_object(args, "list_tickets")?;
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "GET",
                "/api/tickets",
                None,
                Some(cancel),
            )
        }
        "create_ticket" => tool_create_ticket(config, args, cancel),
        "extend_ticket" => {
            let id = required_id(args, "ticket_id")?;
            let add_runs = args
                .get("add_runs")
                .and_then(Value::as_u64)
                .filter(|&n| n >= 1)
                .ok_or_else(|| "add_runs must be a positive integer".to_owned())?;
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/tickets/{id}/extend"),
                Some(&json!({ "add_runs": add_runs })),
                Some(cancel),
            )
        }
        "close_ticket" => {
            let id = required_id(args, "ticket_id")?;
            let status = required_enum(args, "status", &["done", "cancelled"])?;
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/tickets/{id}/close"),
                Some(&json!({ "status": status })),
                Some(cancel),
            )
        }
        "dispatch_run" => tool_dispatch_run(config, args, cancel),
        "get_run" => {
            let id = required_id(args, "run_id")?;
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "GET",
                &format!("/api/runs/{id}"),
                None,
                Some(cancel),
            )
        }
        "wait_runs" => dispatch_wait_runs(config, args, cancel),
        "list_attention" => {
            require_empty_object(args, "list_attention")?;
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "GET",
                "/api/attention",
                None,
                Some(cancel),
            )
        }
        "resolve_run" => {
            let id = required_id(args, "run_id")?;
            let decision = required_enum(args, "decision", ALLOWED_DECISIONS)?;
            let note = required_str(args, "note")?;
            let mut body = json!({ "decision": decision, "note": note });
            if let Some(sha) = optional_non_empty_str(args, "seen_sha")? {
                body["seen_sha"] = json!(sha);
            }
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/runs/{id}/resolve"),
                Some(&body),
                Some(cancel),
            )
        }
        "open_pr_gate" => tool_open_pr_gate(config, args, cancel),
        "get_pr_gate" => {
            let gate_id = required_id(args, "gate_id")?;
            let include_diff = match args.get("include_diff") {
                None => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err("include_diff must be a boolean".to_owned()),
            };
            let gate = daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "GET",
                &format!("/api/pr-gates/{gate_id}"),
                None,
                Some(cancel),
            )?;
            if include_diff {
                let diff = daemon_request_with_cancel(
                    config.port,
                    &config.state_dir,
                    "GET",
                    &format!("/api/pr-gates/{gate_id}/diff"),
                    None,
                    Some(cancel),
                )?;
                Ok(json!({ "gate": gate, "diff": diff }))
            } else {
                Ok(gate)
            }
        }
        "approve_pr_gate" => {
            let gate_id = required_id(args, "gate_id")?;
            let expected_sha = required_str(args, "expected_sha")?;
            if expected_sha.len() != 40 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("expected_sha must be a 40-character hex commit SHA".to_owned());
            }
            let mut body = json!({ "expected_sha": expected_sha });
            if let Some(sid) = optional_id(args, "hub_session_id")? {
                body["hub_session_id"] = json!(sid);
            }
            daemon_request_with_cancel(
                config.port,
                &config.state_dir,
                "POST",
                &format!("/api/pr-gates/{gate_id}/approve"),
                Some(&body),
                Some(cancel),
            )
        }
        "cancel_run" => tool_cancel_run(config, args, cancel),
        "get_control_mode" => tool_get_control_mode(config, args, cancel),
        "set_control_mode" => tool_set_control_mode(config, args, cancel),
        "preview_delivery" => tool_preview_delivery(config, args, cancel),
        "run_privacy_scan" => tool_run_privacy_scan(config, args, cancel),
        "push_branch" => tool_push_branch(config, args, cancel),
        "get_ci_status" => tool_get_ci_status(config, args, cancel),
        _ => Err(format!("Unknown tool: {name}")),
    }
}

fn tool_cancel_run(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(args, "cancel_run", &["run_id"])?;
    let id = required_id(args, "run_id")?;
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/runs/{id}/cancel"),
        None,
        Some(cancel),
    )
}

fn tool_get_control_mode(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(args, "get_control_mode", &["repo_cwd"])?;
    let repo_cwd = required_str(args, "repo_cwd")?.trim();
    let encoded = percent_encode_query_component(repo_cwd);
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "GET",
        &format!("/api/projects/control-mode?repo_cwd={encoded}"),
        None,
        Some(cancel),
    )
}

fn tool_set_control_mode(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(
        args,
        "set_control_mode",
        &[
            "repo_cwd",
            "control_mode",
            "expected_epoch",
            "controller_label",
        ],
    )?;
    let repo_cwd = required_str(args, "repo_cwd")?.trim();
    let control_mode = required_enum(args, "control_mode", ALLOWED_CONTROL_MODES)?;
    let expected_epoch = if args.get("expected_epoch").is_some() {
        Some(required_positive_i64(args, "expected_epoch")?)
    } else {
        None
    };
    let controller_label = optional_non_empty_str(args, "controller_label")?.map(str::trim);
    let mut body = json!({
        "repo_cwd": repo_cwd,
        "control_mode": control_mode,
    });
    if let Some(epoch) = expected_epoch {
        body["expected_epoch"] = json!(epoch);
    }
    if let Some(label) = controller_label {
        body["controller_label"] = json!(label);
    }
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        "/api/projects/control-mode",
        Some(&body),
        Some(cancel),
    )
}

fn tool_preview_delivery(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(
        args,
        "preview_delivery",
        &["ticket_id", "lead_branch", "expected_sha"],
    )?;
    let ticket_id = required_id(args, "ticket_id")?;
    let lead_branch = required_str(args, "lead_branch")?;
    validate_short_lead_branch(lead_branch)?;
    let expected_sha = required_lower_sha1(args, "expected_sha")?;
    let body = json!({
        "lead_branch": lead_branch,
        "expected_sha": expected_sha,
    });
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/tickets/{ticket_id}/delivery-preview"),
        Some(&body),
        Some(cancel),
    )
}

fn tool_run_privacy_scan(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(
        args,
        "run_privacy_scan",
        &[
            "ticket_id",
            "lead_branch",
            "expected_sha",
            "expected_base_sha",
            "expected_epoch",
        ],
    )?;
    let ticket_id = required_id(args, "ticket_id")?;
    let lead_branch = required_str(args, "lead_branch")?;
    validate_short_lead_branch(lead_branch)?;
    let expected_sha = required_lower_sha1(args, "expected_sha")?;
    let expected_base_sha = required_lower_sha1(args, "expected_base_sha")?;
    let expected_epoch = required_positive_i64(args, "expected_epoch")?;
    let body = json!({
        "lead_branch": lead_branch,
        "expected_sha": expected_sha,
        "expected_base_sha": expected_base_sha,
        "expected_epoch": expected_epoch,
    });
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/tickets/{ticket_id}/delivery-privacy"),
        Some(&body),
        Some(cancel),
    )
}

fn tool_push_branch(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(
        args,
        "push_branch",
        &[
            "ticket_id",
            "lead_branch",
            "expected_sha",
            "expected_base_sha",
            "expected_epoch",
        ],
    )?;
    let ticket_id = required_id(args, "ticket_id")?;
    let lead_branch = required_str(args, "lead_branch")?;
    polyclave_hub::pr_gate::candidate_push::validate_lead_branch(lead_branch)
        .map_err(str::to_owned)?;
    let expected_sha = required_lower_sha1(args, "expected_sha")?;
    let expected_base_sha = required_lower_sha1(args, "expected_base_sha")?;
    if expected_sha == expected_base_sha {
        return Err("expected_sha must differ from expected_base_sha (empty range)".to_owned());
    }
    let expected_epoch = required_positive_i64(args, "expected_epoch")?;
    let body = json!({
        "lead_branch": lead_branch,
        "expected_sha": expected_sha,
        "expected_base_sha": expected_base_sha,
        "expected_epoch": expected_epoch,
    });
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/tickets/{ticket_id}/delivery-push"),
        Some(&body),
        Some(cancel),
    )
}

fn tool_get_ci_status(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    require_allowed_args(
        args,
        "get_ci_status",
        &[
            "ticket_id",
            "lead_branch",
            "expected_sha",
            "expected_base_sha",
            "expected_epoch",
        ],
    )?;
    let ticket_id = required_id(args, "ticket_id")?;
    let lead_branch = required_str(args, "lead_branch")?;
    polyclave_hub::pr_gate::candidate_push::validate_lead_branch(lead_branch)
        .map_err(str::to_owned)?;
    let expected_sha = required_lower_sha1(args, "expected_sha")?;
    let expected_base_sha = required_lower_sha1(args, "expected_base_sha")?;
    if expected_sha == expected_base_sha {
        return Err("expected_sha must differ from expected_base_sha (empty range)".to_owned());
    }
    let expected_epoch = required_positive_i64(args, "expected_epoch")?;
    let body = json!({
        "lead_branch": lead_branch,
        "expected_sha": expected_sha,
        "expected_base_sha": expected_base_sha,
        "expected_epoch": expected_epoch,
    });
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/tickets/{ticket_id}/delivery-ci"),
        Some(&body),
        Some(cancel),
    )
}

fn required_lower_sha1<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    let sha = required_str(args, key)?;
    if sha.len() != 40
        || !sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(format!(
            "{key} must be a 40-character lowercase hex commit SHA"
        ));
    }
    Ok(sha)
}

fn required_positive_i64(args: &Value, key: &str) -> Result<i64, String> {
    args.get(key)
        .and_then(Value::as_i64)
        .filter(|&n| n >= 1)
        .ok_or_else(|| format!("{key} must be a positive integer"))
}

fn validate_short_lead_branch(branch: &str) -> Result<(), String> {
    if branch != branch.trim() {
        return Err("lead_branch must not have leading or trailing whitespace".to_owned());
    }
    if branch.starts_with("refs/") {
        return Err("lead_branch must be a short lead/<job> name without refs/heads/".to_owned());
    }
    let Some(suffix) = branch.strip_prefix("lead/") else {
        return Err("lead_branch must start with lead/".to_owned());
    };
    if suffix.is_empty() || branch.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("lead_branch must have lead/<job> form".to_owned());
    }
    if branch.contains(':') || branch.contains("..") || branch.contains("@{") {
        return Err("lead_branch must not contain refspec or revision syntax".to_owned());
    }
    Ok(())
}

fn require_allowed_args(args: &Value, tool: &str, allowed: &[&str]) -> Result<(), String> {
    let obj = args
        .as_object()
        .ok_or_else(|| format!("{tool} arguments must be an object"))?;
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("unknown argument for {tool}: {key}"));
        }
    }
    Ok(())
}

pub(crate) fn percent_encode_query_component(input: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

fn tool_open_pr_gate(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let obj = args
        .as_object()
        .ok_or_else(|| "open_pr_gate arguments must be an object".to_owned())?;
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "run_id"
                | "hub_session_id"
                | "repo_slug"
                | "kind"
                | "branch"
                | "job_branch"
                | "work_list"
                | "review_mode"
                | "reviewers"
        ) {
            return Err(format!("unknown argument for open_pr_gate: {key}"));
        }
    }
    let run_id = required_id(args, "run_id")?;
    let mut body = serde_json::Map::new();
    if let Some(sid) = optional_id(args, "hub_session_id")? {
        body.insert("hub_session_id".to_owned(), json!(sid));
    }
    if let Some(slug) = optional_non_empty_str(args, "repo_slug")? {
        body.insert("repo_slug".to_owned(), json!(slug));
    }
    if let Some(kind) = optional_enum(args, "kind", ALLOWED_GATE_KINDS)? {
        body.insert("kind".to_owned(), json!(kind));
    }
    if let Some(branch) = optional_non_empty_str(args, "branch")? {
        body.insert("branch".to_owned(), json!(branch));
    }
    if let Some(job_branch) = optional_non_empty_str(args, "job_branch")? {
        body.insert("job_branch".to_owned(), json!(job_branch));
    }
    if let Some(work_list) = optional_non_empty_str(args, "work_list")? {
        body.insert("work_list".to_owned(), json!(work_list));
    }
    if let Some(mode) = optional_enum(args, "review_mode", ALLOWED_REVIEW_MODES)? {
        body.insert("review_mode".to_owned(), json!(mode));
    }
    if let Some(val) = args.get("reviewers") {
        let arr = val
            .as_array()
            .ok_or_else(|| "reviewers must be an array of reviewer objects".to_owned())?;
        let mut normalized = Vec::with_capacity(arr.len());
        for (i, item) in arr.iter().enumerate() {
            let Some(rev_obj) = item.as_object() else {
                return Err(format!("reviewers[{i}] must be an object"));
            };
            for key in rev_obj.keys() {
                if !matches!(key.as_str(), "vendor" | "model" | "reasoning_effort") {
                    return Err(format!("unknown argument for reviewers[{i}]: {key}"));
                }
            }
            let vendor = required_enum(item, "vendor", ALLOWED_VENDORS)
                .map_err(|e| format!("reviewers[{i}].{e}"))?;
            let model = required_str(item, "model").map_err(|e| format!("reviewers[{i}].{e}"))?;
            let mut rev = json!({ "vendor": vendor, "model": model });
            if let Some(effort) = optional_enum(item, "reasoning_effort", ALLOWED_EFFORTS)
                .map_err(|e| format!("reviewers[{i}].{e}"))?
            {
                rev["reasoning_effort"] = json!(effort);
            }
            normalized.push(rev);
        }
        body.insert("reviewers".to_owned(), Value::Array(normalized));
    }
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/pr-gates/{run_id}/run"),
        Some(&Value::Object(body)),
        Some(cancel),
    )
}

pub(crate) fn ticket_mandate(args: &Value) -> Result<Value, String> {
    let mut mandate = json!({
        "goal": required_str(args, "goal")?,
        "allowed_paths": parse_string_array(args, "allowed_paths", true)?,
        "forbidden_actions": parse_optional_string_array(args, "forbidden_actions")?,
        "acceptance_criteria": parse_optional_string_array(args, "acceptance_criteria")?
    });
    // Leave absent rules out: they would change the digest of the action.
    for key in ["expandable_paths", "protected_paths", "forbidden_paths"] {
        let rules = parse_optional_string_array(args, key)?;
        if !rules.is_empty() {
            mandate[key] = json!(rules);
        }
    }
    Ok(mandate)
}

fn tool_create_ticket(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let session_id = required_id(args, "session_id")?;
    let title = required_str(args, "title")?;
    let mandate = ticket_mandate(args)?;
    let max_runs = match args.get("max_runs") {
        None => None,
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format!(
                    "max_runs must be an integer between 1 and {}",
                    polyclave_store::MAX_TICKET_RUNS
                )
            })?;
            if !(1..=u64::from(polyclave_store::MAX_TICKET_RUNS)).contains(&n) {
                return Err(format!(
                    "max_runs must be between 1 and {}",
                    polyclave_store::MAX_TICKET_RUNS
                ));
            }
            Some(n)
        }
    };
    let basis_text = optional_non_empty_str(args, "basis_text")?.unwrap_or(title);

    let origin = args
        .get("origin_message_id")
        .map(|v| {
            v.as_i64()
                .filter(|id| *id > 0)
                .ok_or("invalid origin_message_id")
        })
        .transpose()?;
    let scope = json!({"title":title,"mandate":mandate,"max_runs":max_runs.unwrap_or(4)});
    let msg_req_id = optional_non_empty_str(args, "request_id")?
        .map(str::to_owned)
        .unwrap_or_else(|| polyclave_hub::triage::lead_action_key(&scope, basis_text, origin));
    let msg = daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/sessions/{session_id}/messages"),
        Some(&json!({
            "request_id": msg_req_id,
            "text": basis_text,
            "basis_only": true,
            "origin_message_id": origin,
            "ticket_scope": scope
        })),
        Some(cancel),
    )?;
    let message_id = msg
        .get("id")
        .and_then(Value::as_i64)
        .ok_or_else(|| "daemon did not return a numeric basis message id".to_owned())?;
    let mut ticket_body = json!({
        "message_id": message_id,
        "title": title,
        "mandate": mandate
    });
    if let Some(n) = max_runs {
        ticket_body["max_runs"] = json!(n);
    }
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        &format!("/api/sessions/{session_id}/tickets"),
        Some(&ticket_body),
        Some(cancel),
    )
}

fn tool_dispatch_run(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let hub_session_id = required_id(args, "hub_session_id")?;
    let ticket_id = required_id(args, "ticket_id")?;
    let vendor = required_enum(args, "vendor", ALLOWED_VENDORS)?;
    let repo_cwd = required_str(args, "repo_cwd")?;
    let base_branch = required_str(args, "base_branch")?;
    let instructions = required_str(args, "instructions")?;
    let request_id = match optional_non_empty_str(args, "request_id")? {
        None => format!("lead-run-{}", Uuid::new_v4().simple()),
        Some(v) => v.to_owned(),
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
    if let Some(model) = optional_non_empty_str(args, "model")? {
        body["model"] = json!(model);
    }
    if let Some(effort) = optional_enum(args, "reasoning_effort", ALLOWED_EFFORTS)? {
        body["reasoning_effort"] = json!(effort);
    }
    if let Some(v) = args.get("review_only") {
        let b = v
            .as_bool()
            .ok_or_else(|| "review_only must be a boolean".to_owned())?;
        body["review_only"] = json!(b);
    }
    daemon_request_with_cancel(
        config.port,
        &config.state_dir,
        "POST",
        "/api/runs",
        Some(&body),
        Some(cancel),
    )
}

pub(crate) struct WaitRunsArgs {
    pub(crate) ids: Vec<String>,
    pub(crate) timeout_secs: u64,
    pub(crate) poll_ms: u64,
}

pub(crate) fn validate_wait_runs_args(args: &Value) -> Result<WaitRunsArgs, String> {
    if args.get("notify").is_some_and(|v| !v.is_boolean()) {
        return Err("notify must be a boolean".into());
    }
    let ids = parse_string_array(args, "run_ids", true)?;
    for id in &ids {
        validate_id_segment("run_id", id)?;
    }
    let timeout_secs = match args.get("timeout_secs") {
        None => DEFAULT_WAIT_TIMEOUT_SECS,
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
        None => DEFAULT_POLL_INTERVAL_MS,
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
    Ok(WaitRunsArgs {
        ids,
        timeout_secs,
        poll_ms,
    })
}

pub(crate) fn dispatch_wait_runs(
    config: &LeadMcpConfig,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let parsed = validate_wait_runs_args(args)?;
    let mut result = match wait_runs_long_poll(config, &parsed, cancel)? {
        Some(result) => result,
        None => wait_runs_with_poll_timeout(config, &parsed, cancel, DEFAULT_HTTP_TIMEOUT)?,
    };
    let gates = daemon_request_with_deadline(
        config.port,
        &config.state_dir,
        "GET",
        "/api/pr-gates",
        None,
        Instant::now() + Duration::from_secs(2),
        Some(cancel),
    )
    .ok()
    .and_then(|v| v.as_array().cloned())
    .unwrap_or_default();
    if cancel.load(Ordering::SeqCst) {
        return Err("wait_runs cancelled".into());
    }
    let completed = result["completed"].as_bool().unwrap_or(false);
    let runs = result["runs"].as_array_mut().expect("wait result runs");
    let attention = build_attention(runs, &gates, completed, parsed.timeout_secs);
    for run in runs {
        if let Some(obj) = run.as_object_mut() {
            obj.remove("resolution");
        }
    }
    let enabled = args.get("notify").and_then(Value::as_bool).unwrap_or(false)
        || std::env::var("POLYCLAVE_CLI_NOTIFY").is_ok_and(|v| v == "1");
    if let Some(notified) = notify_attention(enabled, &attention, os_notify) {
        result["notified"] = json!(notified);
    }
    result["attention"] = json!(attention);
    Ok(result)
}

pub(crate) fn build_attention(
    runs: &[Value],
    gates: &[Value],
    completed: bool,
    timeout_secs: u64,
) -> Vec<Value> {
    let mut items = Vec::new();
    for run in runs {
        let id = run["id"].as_str().unwrap_or("");
        let status = run["status"].as_str().unwrap_or("");
        let summary = match status {
            "needs_review" => "Review and resolve this Run".to_owned(),
            "failed" if run["resolution"].is_null() => "Resolve this failed Run".to_owned(),
            "interrupted" => "Resolve this interrupted Run".to_owned(),
            "pending" | "running" if !completed => {
                format!("Wait elapsed after {timeout_secs} seconds; check this Run")
            }
            _ => continue,
        };
        items.push(json!({"kind":"run","id":id,"run_id":id,"status":status,"summary":summary}));
    }
    for gate in gates {
        let run_id = gate["run_id"].as_str().unwrap_or("");
        if !runs.iter().any(|run| run["id"] == run_id) {
            continue;
        }
        let status = gate["status"].as_str().unwrap_or("");
        let summary = match status {
            "awaiting_human_approval" => "Review and approve this PR gate",
            "scope_violation" => "Review this PR gate scope violation",
            "escalated" => "Review this escalated PR gate",
            "failed" if gate["resolution"].is_null() => "Review this failed PR gate",
            _ => continue,
        };
        items.push(json!({"kind":"pr_gate","id":gate["id"],"run_id":run_id,"status":status,"summary":summary}));
    }
    items
}

pub(crate) fn notify_attention(
    enabled: bool,
    attention: &[Value],
    notifier: impl FnOnce(&str) -> Result<(), ()>,
) -> Option<bool> {
    if !enabled {
        return None;
    }
    if attention.is_empty() {
        return Some(false);
    }
    Some(
        notifier(&format!(
            "{} Polyclave items need attention",
            attention.len()
        ))
        .is_ok(),
    )
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn os_notify(message: &str) -> Result<(), ()> {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("osascript").args(["-e", "on run argv\ndisplay notification (item 2 of argv) with title (item 1 of argv)\nend run", "Polyclave", message]).status();
    #[cfg(target_os = "linux")]
    let status = std::process::Command::new("notify-send")
        .args(["Polyclave", message])
        .status();
    status
        .map_err(|_| ())
        .and_then(|s| if s.success() { Ok(()) } else { Err(()) })
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn os_notify(_message: &str) -> Result<(), ()> {
    Err(())
}

fn wait_runs_long_poll(
    config: &LeadMcpConfig,
    parsed: &WaitRunsArgs,
    cancel: &AtomicBool,
) -> Result<Option<Value>, String> {
    let deadline = Instant::now() + Duration::from_secs(parsed.timeout_secs);
    let mut latest: Vec<Option<Value>> = vec![None; parsed.ids.len()];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("wait_runs cancelled".into());
        }
        let active: Vec<_> = parsed
            .ids
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                latest[*i]
                    .as_ref()
                    .is_none_or(|r| matches!(r["status"].as_str(), Some("pending" | "running")))
            })
            .collect();
        if active.is_empty() || Instant::now() >= deadline {
            let completed = active.is_empty();
            let runs: Vec<_> = parsed.ids.iter().enumerate().map(|(i, id)| latest[i].clone().unwrap_or_else(|| json!({"id":id,"status":"unknown","result_sha":null,"observed_sha":null,"detail":"deadline exceeded before poll"}))).collect();
            return Ok(Some(json!({"completed": completed, "runs": runs})));
        }
        let mut batch = Vec::new();
        for (_, id) in &active {
            if !batch.contains(&id.as_str()) && batch.len() < 64 {
                batch.push(id.as_str());
            }
        }
        let ids = batch.join(",");
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_secs()
            .clamp(1, 300);
        let path = format!("/api/runs/wait?ids={ids}&timeout={remaining}");
        let response = match daemon_request_with_deadline(
            config.port,
            &config.state_dir,
            "GET",
            &path,
            None,
            Instant::now() + Duration::from_secs(remaining + 2),
            Some(cancel),
        ) {
            Ok(value) => value,
            Err(DaemonError::Cancelled) => return Err("wait_runs cancelled".into()),
            Err(DaemonError::TimedOut(_)) => continue,
            Err(DaemonError::Other(msg)) if msg.starts_with("HTTP 404:") => return Ok(None),
            Err(DaemonError::Other(msg)) => return Err(msg),
        };
        let missing = response
            .get("missing_ids")
            .and_then(Value::as_array)
            .ok_or("invalid runs wait response")?;
        if !missing.is_empty() {
            return Err(format!("Runs not found: {missing:?}"));
        }
        let runs = response
            .get("runs")
            .and_then(Value::as_array)
            .ok_or("invalid runs wait response")?;
        for run in runs {
            let id = run
                .get("id")
                .and_then(Value::as_str)
                .ok_or("invalid run in wait response")?;
            let status = run
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            for (index, candidate) in parsed.ids.iter().enumerate() {
                if candidate == id {
                    latest[index] = Some(
                        json!({"id": id, "status": status, "result_sha": run.get("result_sha").cloned().unwrap_or(Value::Null), "observed_sha": run.get("observed_sha").cloned().unwrap_or(Value::Null), "detail": run.get("detail").cloned().unwrap_or(Value::Null), "resolution": run.get("resolution").cloned().unwrap_or(Value::Null)}),
                    );
                }
            }
        }
    }
}

pub(crate) fn wait_runs_with_poll_timeout(
    config: &LeadMcpConfig,
    parsed: &WaitRunsArgs,
    cancel: &AtomicBool,
    per_poll_timeout: Duration,
) -> Result<Value, String> {
    let deadline = Instant::now() + Duration::from_secs(parsed.timeout_secs);
    let mut latest: Vec<Option<Value>> = vec![None; parsed.ids.len()];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("wait_runs cancelled".to_owned());
        }
        let mut all_settled = true;
        let mut overall_expired = false;
        for (idx, id) in parsed.ids.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                return Err("wait_runs cancelled".to_owned());
            }
            let now = Instant::now();
            if now >= deadline {
                all_settled = false;
                overall_expired = true;
                break;
            }
            let req_deadline = (now + per_poll_timeout).min(deadline);
            let detail = match daemon_request_with_deadline(
                config.port,
                &config.state_dir,
                "GET",
                &format!("/api/runs/{id}"),
                None,
                req_deadline,
                Some(cancel),
            ) {
                Ok(v) => v,
                Err(DaemonError::Cancelled) => return Err("wait_runs cancelled".to_owned()),
                Err(DaemonError::TimedOut(_)) => {
                    all_settled = false;
                    if Instant::now() >= deadline {
                        overall_expired = true;
                        break;
                    }
                    // Only this individual poll timed out; overall wait budget remains.
                    continue;
                }
                Err(DaemonError::Other(msg)) => return Err(msg),
            };
            if cancel.load(Ordering::SeqCst) {
                return Err("wait_runs cancelled".to_owned());
            }
            let run = detail.get("run").unwrap_or(&detail);
            let status = run
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if matches!(status, "pending" | "running") {
                all_settled = false;
            }
            latest[idx] = Some(json!({
                "id": id,
                "status": status,
                "result_sha": run.get("result_sha").cloned().unwrap_or(Value::Null),
                "observed_sha": run.get("observed_sha").cloned().unwrap_or(Value::Null),
                "detail": run.get("detail").cloned().unwrap_or(Value::Null),
                "resolution": run.get("resolution").cloned().unwrap_or(Value::Null)
            }));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("wait_runs cancelled".to_owned());
        }
        if all_settled || overall_expired || Instant::now() >= deadline {
            let runs: Vec<Value> = parsed
                .ids
                .iter()
                .enumerate()
                .map(|(idx, id)| {
                    latest[idx].clone().unwrap_or_else(|| {
                        json!({
                            "id": id,
                            "status": "unknown",
                            "result_sha": Value::Null,
                            "observed_sha": Value::Null,
                            "detail": "deadline exceeded before poll"
                        })
                    })
                })
                .collect();
            return Ok(json!({
                "completed": all_settled,
                "runs": runs
            }));
        }
        let sleep_until = (Instant::now() + Duration::from_millis(parsed.poll_ms)).min(deadline);
        while Instant::now() < sleep_until {
            if cancel.load(Ordering::SeqCst) {
                return Err("wait_runs cancelled".to_owned());
            }
            let slice = sleep_until
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(50));
            if slice.is_zero() {
                break;
            }
            std::thread::sleep(slice);
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyInput {
    mode: polyclave_proto::ReviewMode,
    blind_seats: Vec<polyclave_proto::RolePresetDto>,
    #[serde(default)]
    scm_policy: polyclave_proto::ScmPolicy,
    auto_gate_on_done: Option<bool>,
    max_revise_rounds: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ScmInput {
    repo_slug: String,
    protected_mode: Option<polyclave_proto::ProtectedMode>,
    merger_login: Option<String>,
    merge_mode: Option<Option<String>>,
    extra_sensitive_paths: Option<Vec<String>>,
}

fn onboarding_tool(
    config: &LeadMcpConfig,
    name: &str,
    args: &Value,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let obj = args.as_object().ok_or("arguments must be an object")?;
    let allowed: &[&str] = match name {
        "register_project" => &["repo_cwd", "name"],
        "list_projects" => &["include_hidden"],
        "set_project_hidden" => &["repo_cwd", "hidden"],
        "get_review_policy" => &[],
        "set_review_policy" => &[
            "mode",
            "blind_seats",
            "scm_policy",
            "auto_gate_on_done",
            "max_revise_rounds",
        ],
        "get_repo_scm" => &["repo_slug"],
        "set_repo_scm" => &[
            "repo_slug",
            "protected_mode",
            "merger_login",
            "merge_mode",
            "extra_sensitive_paths",
        ],
        _ => unreachable!(),
    };
    if obj.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err("unknown argument".into());
    }
    let request = |method, path, body: Option<&Value>| {
        daemon_request_with_cancel(
            config.port,
            &config.state_dir,
            method,
            path,
            body,
            Some(cancel),
        )
    };
    match name {
        "register_project" => {
            let repo = required_str(args, "repo_cwd")?;
            let default_name = std::path::Path::new(repo)
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("Hub");
            let project_name = optional_non_empty_str(args, "name")?.unwrap_or(default_name);
            if project_name.len() > 256 {
                return Err("invalid session name".into());
            }
            request(
                "POST",
                "/api/sessions",
                Some(&json!({"repo_cwd":repo,"name":project_name})),
            )
        }
        "list_projects" => {
            let include_hidden = match args.get("include_hidden") {
                None => true,
                Some(Value::Bool(b)) => *b,
                _ => return Err("include_hidden must be a boolean".into()),
            };
            let sessions = request("GET", "/api/sessions", None)?;
            let hidden = request("GET", "/api/settings/hidden-projects", None)?;
            let sessions = sessions.as_array().ok_or("invalid sessions response")?;
            let hidden = hidden
                .as_array()
                .ok_or("invalid hidden projects response")?;
            let mut projects = std::collections::BTreeMap::<String, (Option<String>, usize)>::new();
            for session in sessions {
                let repo = session["repo_cwd"]
                    .as_str()
                    .ok_or("invalid session repo_cwd")?;
                let entry = projects.entry(repo.to_owned()).or_default();
                entry.1 += 1;
                if session["role"] == "hub" {
                    entry.0 = Some(
                        session["id"]
                            .as_str()
                            .ok_or("invalid hub session id")?
                            .to_owned(),
                    );
                }
            }
            Ok(Value::Array(projects.into_iter().filter_map(|(repo, (hub, count))| {
                let is_hidden = hidden.iter().any(|v| v.as_str() == Some(repo.as_str()));
                (include_hidden || !is_hidden).then(|| json!({"repo_cwd":repo,"hub_session_id":hub,"hidden":is_hidden,"session_count":count}))
            }).collect()))
        }
        "set_project_hidden" => {
            let repo = required_str(args, "repo_cwd")?.trim();
            if !std::path::Path::new(repo).is_absolute() {
                return Err("repo_cwd must be an absolute path".into());
            }
            let hidden = args
                .get("hidden")
                .and_then(Value::as_bool)
                .ok_or("hidden must be a boolean")?;
            request(
                "PUT",
                "/api/settings/hidden-projects",
                Some(&json!({"repo_cwd":repo,"hidden":hidden})),
            )
        }
        "get_review_policy" => request("GET", "/api/settings/review-policy", None),
        "set_review_policy" => {
            let policy: PolicyInput =
                serde_json::from_value(args.clone()).map_err(|_| "invalid review policy")?;
            if policy.scm_policy == polyclave_proto::ScmPolicy::DesignatedMerger
                || policy
                    .blind_seats
                    .iter()
                    .any(|seat| seat.model.as_ref().is_some_and(|m| m.trim().is_empty()))
            {
                return Err("invalid review policy".into());
            }
            let _ = (
                policy.mode,
                policy.auto_gate_on_done,
                policy.max_revise_rounds,
            );
            request("PUT", "/api/settings/review-policy", Some(args))
        }
        "get_repo_scm" => {
            let slug = optional_non_empty_str(args, "repo_slug")?;
            if slug.is_some_and(|s| !valid_onboarding_slug(s)) {
                return Err("repo_slug must be owner/repo".into());
            }
            let result = request("GET", "/api/settings/repo-scm", None)?;
            if let Some(slug) = slug {
                let items = result.as_array().ok_or("invalid repo scm response")?;
                Ok(Value::Array(
                    items
                        .iter()
                        .filter(|v| v["repo_slug"] == slug)
                        .cloned()
                        .collect(),
                ))
            } else {
                Ok(result)
            }
        }
        "set_repo_scm" => {
            let scm: ScmInput =
                serde_json::from_value(args.clone()).map_err(|_| "invalid repo scm setting")?;
            if !valid_onboarding_slug(&scm.repo_slug) {
                return Err("repo_slug must be owner/repo".into());
            }
            let designated =
                scm.protected_mode == Some(polyclave_proto::ProtectedMode::DesignatedMerger);
            if designated {
                let valid = scm.merger_login.as_deref().is_some_and(|s| {
                    !s.is_empty()
                        && s.len() <= 39
                        && !s.starts_with('-')
                        && !s.ends_with('-')
                        && !s.contains("--")
                        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                });
                if !valid {
                    return Err("a designated merger needs a GitHub login".into());
                }
            } else if scm.merger_login.is_some() {
                return Err("merger_login is only for a designated merger".into());
            }
            if scm
                .merge_mode
                .flatten()
                .is_some_and(|s| !["human", "direct", "by_risk"].contains(&s.as_str()))
            {
                return Err("invalid merge_mode".into());
            }
            if args.get("extra_sensitive_paths") == Some(&Value::Null)
                || scm.extra_sensitive_paths.is_some_and(|paths| {
                    paths.iter().any(|p| {
                        p.is_empty()
                            || p.starts_with('/')
                            || p.contains("..")
                            || p.contains('\\')
                            || p.chars().any(char::is_control)
                            || p.as_bytes().get(1) == Some(&b':')
                    })
                })
            {
                return Err("invalid extra_sensitive_paths".into());
            }
            request("PUT", "/api/settings/repo-scm", Some(args))
        }
        _ => unreachable!(),
    }
}

fn valid_onboarding_slug(slug: &str) -> bool {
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

fn require_empty_object(args: &Value, tool: &str) -> Result<(), String> {
    let obj = args
        .as_object()
        .ok_or_else(|| format!("{tool} arguments must be an object"))?;
    if !obj.is_empty() {
        return Err(format!("{tool} does not accept any arguments"));
    }
    Ok(())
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
        None => Ok(Vec::new()),
        Some(_) => parse_string_array(args, key, false),
    }
}

fn required_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{key} is required and must be a non-empty string"))
}

fn optional_non_empty_str<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(Some)
            .ok_or_else(|| format!("{key} must be a non-empty string")),
    }
}

fn required_enum<'a>(args: &'a Value, key: &str, allowed: &[&str]) -> Result<&'a str, String> {
    let val = required_str(args, key)?;
    if !allowed.contains(&val) {
        return Err(format!("{key} must be one of: {}", allowed.join(", ")));
    }
    Ok(val)
}

fn optional_enum<'a>(
    args: &'a Value,
    key: &str,
    allowed: &[&str],
) -> Result<Option<&'a str>, String> {
    match optional_non_empty_str(args, key)? {
        None => Ok(None),
        Some(val) => {
            if !allowed.contains(&val) {
                return Err(format!("{key} must be one of: {}", allowed.join(", ")));
            }
            Ok(Some(val))
        }
    }
}

fn required_id<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    let val = required_str(args, key)?;
    validate_id_segment(key, val)?;
    Ok(val)
}

fn optional_id<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match optional_non_empty_str(args, key)? {
        None => Ok(None),
        Some(val) => {
            validate_id_segment(key, val)?;
            Ok(Some(val))
        }
    }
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
