//! Antigravity (`agy`) adapter over the Agent Client Protocol.
//!
//! `agy -p` loads the user's global MCP servers and never the host's, so print
//! mode cannot reach host tools or isolate a read-only reviewer. Workers, Hub
//! sessions, and PR Gate reviewers therefore run `agy acp` behind this bridge:
//!
//! - `--gemini-dir` (plus `GEMINI_HOME` / `AGY_HOME`) points at the isolated
//!   Antigravity home, so the user's global MCP configuration is not loaded;
//! - `session/new` (or `session/load` to continue a thread) passes either the
//!   host MCP server with the turn's bearer token or `mcpServers: []` when no
//!   MCP server is configured;
//! - permission requests follow `--permission-policy`: `worker` allows each tool
//!   call once, `host_tools_only` allows once only for host MCP tool calls and
//!   fails closed otherwise, and `deny_all` cancels every request;
//! - the session's updates are printed as the line format `parse_agy` reads.
//!
//! The bridge runs as `polyclaved __agy-acp-bridge ...` (or in-process via
//! [`run_bridge`] for one-shot reviews). The prompt arrives on stdin and any
//! host token in `POLYCLAVE_MCP_TOKEN`; neither is ever put on a command line.
use serde_json::{json, Value};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
};

/// The first argument that selects the bridge inside `polyclaved`.
pub const AGY_ACP_BRIDGE_ARG: &str = "__agy-acp-bridge";

/// Permission policy for `session/request_permission` requests from `agy acp`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PermissionPolicy {
    /// Allow each tool call once (`allow_once`), or cancel if unavailable.
    #[default]
    Worker,
    /// Allow once only when the request's tool call belongs to the `host` MCP
    /// server; fail closed and cancel everything else.
    HostToolsOnly,
    /// Cancel every permission request.
    DenyAll,
}

impl PermissionPolicy {
    /// CLI flag value representing this policy.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::HostToolsOnly => "host_tools_only",
            Self::DenyAll => "deny_all",
        }
    }

    /// Parses a CLI flag value into a [`PermissionPolicy`].
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "worker" => Some(Self::Worker),
            "host_tools_only" => Some(Self::HostToolsOnly),
            "deny_all" => Some(Self::DenyAll),
            _ => None,
        }
    }
}

/// Options the Worker, Hub, or Reviewer command passes to the bridge.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BridgeOptions {
    pub agy: PathBuf,
    pub gemini_dir: PathBuf,
    pub cwd: PathBuf,
    pub add_dirs: Vec<PathBuf>,
    pub model: Option<String>,
    pub resume: Option<String>,
    pub mcp_url: Option<String>,
    pub permission_policy: PermissionPolicy,
}

/// Parses the bridge arguments that follow [`AGY_ACP_BRIDGE_ARG`].
pub fn parse_bridge_args(args: &[OsString]) -> Option<BridgeOptions> {
    let mut opts = BridgeOptions::default();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let value = it.next()?;
        match flag.to_str()? {
            "--agy" => opts.agy = PathBuf::from(value),
            "--gemini-dir" => opts.gemini_dir = PathBuf::from(value),
            "--cwd" => opts.cwd = PathBuf::from(value),
            "--add-dir" => opts.add_dirs.push(PathBuf::from(value)),
            "--model" => opts.model = Some(value.to_str()?.to_owned()),
            "--resume" => opts.resume = Some(value.to_str()?.to_owned()),
            "--mcp-url" => {
                let url = value.to_str()?;
                if url.is_empty() {
                    return None;
                }
                opts.mcp_url = Some(url.to_owned());
            }
            "--permission-policy" => {
                opts.permission_policy = PermissionPolicy::parse(value.to_str()?)?;
            }
            _ => return None,
        }
    }
    let complete = !opts.agy.as_os_str().is_empty()
        && !opts.gemini_dir.as_os_str().is_empty()
        && !opts.cwd.as_os_str().is_empty();
    complete.then_some(opts)
}

/// Builds the bridge arguments, the inverse of [`parse_bridge_args`].
pub fn bridge_args(opts: &BridgeOptions) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![AGY_ACP_BRIDGE_ARG.into()];
    let mut push = |flag: &str, value: OsString| {
        args.push(flag.into());
        args.push(value);
    };
    push("--agy", opts.agy.clone().into_os_string());
    push("--gemini-dir", opts.gemini_dir.clone().into_os_string());
    push("--cwd", opts.cwd.clone().into_os_string());
    for dir in &opts.add_dirs {
        push("--add-dir", dir.clone().into_os_string());
    }
    if let Some(model) = &opts.model {
        push("--model", model.into());
    }
    if let Some(resume) = &opts.resume {
        push("--resume", resume.into());
    }
    if let Some(mcp_url) = &opts.mcp_url {
        push("--mcp-url", mcp_url.into());
    }
    push(
        "--permission-policy",
        opts.permission_policy.as_str().into(),
    );
    args
}

/// The `session/new` / `session/load` MCP list: the host server only.
pub fn host_mcp_servers(url: &str, token: &str) -> Value {
    json!([{
        "type": "http",
        "name": "host",
        "url": url,
        "headers": [{"name": "Authorization", "value": format!("Bearer {token}")}],
    }])
}

/// Translates one ACP `session/update` into the line `parse_agy` reads, if any.
pub fn translate_update(update: &Value) -> Option<Value> {
    let text = update["content"]["text"].as_str().filter(|t| !t.is_empty());
    match update["sessionUpdate"].as_str()? {
        "agent_message_chunk" => Some(json!({"event": "text", "text": text?})),
        "agent_thought_chunk" => Some(json!({"event": "thought", "text": text?})),
        _ => None,
    }
}

/// Checks whether a `session/request_permission` payload unambiguously identifies
/// a tool belonging to the `host` MCP server. Fails closed on missing or
/// ambiguous payloads, or when `toolCall.kind` indicates a built-in tool.
pub fn is_host_mcp_tool_call(params: &Value) -> bool {
    let Some(tool_call) = params.get("toolCall").and_then(Value::as_object) else {
        return false;
    };
    if let Some(kind) = tool_call.get("kind").and_then(Value::as_str) {
        if kind != "other" {
            return false;
        }
    }
    let meta = tool_call.get("_meta").and_then(Value::as_object);
    let server_candidates = [
        meta.and_then(|m| m.get("mcpServer")),
        meta.and_then(|m| m.get("serverName")),
        meta.and_then(|m| m.get("server")),
        meta.and_then(|m| m.get("mcp"))
            .and_then(|v| v.get("server")),
        meta.and_then(|m| m.get("mcp"))
            .and_then(|v| v.get("serverName")),
        tool_call.get("mcpServer"),
        tool_call.get("serverName"),
        params.get("_meta").and_then(|v| v.get("mcpServer")),
        params.get("_meta").and_then(|v| v.get("serverName")),
    ];
    for candidate in server_candidates.into_iter().flatten() {
        if let Some(server) = candidate.as_str() {
            return server == "host";
        }
    }
    let tool_name_candidates = [
        tool_call.get("toolName"),
        tool_call.get("name"),
        meta.and_then(|m| m.get("toolName")),
        meta.and_then(|m| m.get("name")),
        meta.and_then(|m| m.get("claudeCode"))
            .and_then(|v| v.get("toolName")),
    ];
    for candidate in tool_name_candidates.into_iter().flatten() {
        if let Some(name) = candidate.as_str() {
            return is_host_mcp_tool_name(name);
        }
    }
    tool_call
        .get("title")
        .and_then(Value::as_str)
        .and_then(|title| title.trim().split([' ', '(', ':']).next())
        .is_some_and(is_host_mcp_tool_name)
}

fn is_host_mcp_tool_name(name: &str) -> bool {
    let Some(tool) = name
        .strip_prefix("mcp_host_")
        .or_else(|| name.strip_prefix("mcp__host__"))
    else {
        return false;
    };
    !tool.is_empty()
        && tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

fn allow_once_or_cancel(params: &Value) -> Value {
    let options = params["options"].as_array().cloned().unwrap_or_default();
    // Never "allow always": that would persist in the isolated home, which
    // every later Run shares.
    let chosen = options.iter().find(|o| o["kind"] == "allow_once");
    match chosen.and_then(|o| o["optionId"].as_str()) {
        Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

/// The answer to a `session/request_permission` request under `policy`.
pub fn permission_answer_with_policy(params: &Value, policy: PermissionPolicy) -> Value {
    match policy {
        PermissionPolicy::DenyAll => json!({"outcome": {"outcome": "cancelled"}}),
        PermissionPolicy::HostToolsOnly => {
            if is_host_mcp_tool_call(params) {
                allow_once_or_cancel(params)
            } else {
                json!({"outcome": {"outcome": "cancelled"}})
            }
        }
        PermissionPolicy::Worker => allow_once_or_cancel(params),
    }
}

/// The answer to a `session/request_permission` request: allow this call once,
/// or cancel when the agent offers no one-time allow.
pub fn permission_answer(params: &Value) -> Value {
    permission_answer_with_policy(params, PermissionPolicy::Worker)
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
    permission_policy: PermissionPolicy,
}

impl Session {
    fn send(&mut self, message: &Value) -> Result<(), String> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "agy acp closed its input".to_owned())
    }

    /// Sends a request and serves the agent's own requests and updates until
    /// the matching response arrives.
    fn call(&mut self, method: &str, params: Value, out: &mut impl Write) -> Result<Value, String> {
        self.call_with(method, params, out, true)
    }

    /// `session/load` replays the whole conversation as updates before it
    /// answers; those are history, not this turn's output, so they are not
    /// printed (`print_updates == false`).
    fn call_with(
        &mut self,
        method: &str,
        params: Value,
        out: &mut impl Write,
        print_updates: bool,
    ) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let line = self
                .lines
                .recv()
                .map_err(|_| format!("agy acp exited during {method}"))?;
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            match (message.get("id"), message["method"].as_str()) {
                (Some(got), None) if got.as_u64() == Some(id) => {
                    if let Some(error) = message.get("error") {
                        let text = error["message"].as_str().unwrap_or("request failed");
                        return Err(format!("{method}: {text}"));
                    }
                    return Ok(message["result"].clone());
                }
                (Some(request_id), Some(request)) => {
                    let reply = if request == "session/request_permission" {
                        json!({"jsonrpc": "2.0", "id": request_id, "result": permission_answer_with_policy(&message["params"], self.permission_policy)})
                    } else {
                        json!({"jsonrpc": "2.0", "id": request_id, "error": {"code": -32601, "message": "not supported by the Polyclave host"}})
                    };
                    self.send(&reply)?;
                }
                (None, Some("session/update")) if print_updates => {
                    if let Some(event) = translate_update(&message["params"]["update"]) {
                        emit(out, &event);
                    }
                }
                _ => {}
            }
        }
    }
}

fn emit(out: &mut impl Write, event: &Value) {
    let _ = writeln!(out, "{event}");
    let _ = out.flush();
}

fn finish(out: &mut impl Write, error: Option<&str>) -> i32 {
    let result = match error {
        None => json!({"status": "SUCCESS"}),
        Some(message) => json!({"status": "ERROR", "error": message}),
    };
    emit(out, &json!({"event": "result", "result": result}));
    i32::from(error.is_some())
}

fn spawn(opts: &BridgeOptions) -> Result<Session, String> {
    let mut command = Command::new(&opts.agy);
    command
        .arg("acp")
        .arg("--gemini-dir")
        .arg(&opts.gemini_dir)
        .arg("--sandbox");
    for dir in &opts.add_dirs {
        command.arg("--add-dir").arg(dir);
    }
    let mut child = command
        .current_dir(&opts.cwd)
        .env("GEMINI_HOME", &opts.gemini_dir)
        .env("AGY_HOME", &opts.gemini_dir)
        .env_remove("POLYCLAVE_MCP_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|_| "could not start agy acp".to_owned())?;
    let stdin = child.stdin.take().ok_or("agy acp has no input")?;
    let stdout = child.stdout.take().ok_or("agy acp has no output")?;
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let effective_policy =
        if opts.mcp_url.is_none() && opts.permission_policy == PermissionPolicy::HostToolsOnly {
            PermissionPolicy::DenyAll
        } else {
            opts.permission_policy
        };
    Ok(Session {
        child,
        stdin,
        lines,
        next_id: 0,
        permission_policy: effective_policy,
    })
}

fn drive(
    opts: &BridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
) -> Result<(), String> {
    let mcp = match (opts.mcp_url.as_deref(), token.filter(|t| !t.is_empty())) {
        (Some(url), Some(tok)) => host_mcp_servers(url, tok),
        (Some(_), None) => return Err("the host MCP token is missing".to_owned()),
        (None, _) => json!([]),
    };
    let mut session = spawn(opts)?;
    let result = (|| {
        session.call(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
            out,
        )?;
        let cwd = opts.cwd.to_string_lossy().into_owned();
        let loaded = match &opts.resume {
            Some(id) => session
                .call_with(
                    "session/load",
                    json!({"sessionId": id, "cwd": cwd, "mcpServers": mcp}),
                    out,
                    false,
                )
                .ok()
                .map(|_| id.clone()),
            None => None,
        };
        let id = match loaded {
            Some(id) => id,
            None => session.call("session/new", json!({"cwd": cwd, "mcpServers": mcp}), out)?
                ["sessionId"]
                .as_str()
                .ok_or("session/new returned no session id")?
                .to_owned(),
        };
        emit(out, &json!({"event": "init", "conversation_id": id}));
        if let Some(model) = &opts.model {
            session.call(
                "session/set_model",
                json!({"sessionId": id, "modelId": model}),
                out,
            )?;
        }
        let done = session.call(
            "session/prompt",
            json!({"sessionId": id, "prompt": [{"type": "text", "text": prompt}]}),
            out,
        )?;
        match done["stopReason"].as_str() {
            Some("end_turn") => Ok(()),
            Some(other) => Err(format!("agy stopped: {other}")),
            None => Err("agy returned no stop reason".to_owned()),
        }
    })();
    let _ = session.child.kill();
    let _ = session.child.wait();
    result
}

/// Entry point for `polyclaved __agy-acp-bridge ...`; returns the exit code.
pub fn agy_acp_bridge_main(args: &[OsString]) -> i32 {
    let mut out = std::io::stdout();
    let Some(opts) = parse_bridge_args(args) else {
        return finish(&mut out, Some("invalid agy bridge arguments"));
    };
    let token = if opts.mcp_url.is_some() {
        match std::env::var("POLYCLAVE_MCP_TOKEN") {
            Ok(t) if !t.is_empty() => Some(t),
            _ => return finish(&mut out, Some("the host MCP token is missing")),
        }
    } else {
        None
    };
    let mut prompt = String::new();
    if std::io::stdin().read_to_string(&mut prompt).is_err() || prompt.trim().is_empty() {
        return finish(&mut out, Some("the prompt is missing"));
    }
    run_bridge(&opts, &prompt, token.as_deref(), &mut out)
}

/// Runs one turn through `agy acp` and prints `parse_agy` lines to `out`,
/// ending with a `result` line; returns the exit code.
pub fn run_bridge(
    opts: &BridgeOptions,
    prompt: &str,
    token: Option<&str>,
    out: &mut impl Write,
) -> i32 {
    match drive(opts, prompt, token, out) {
        Ok(()) => finish(out, None),
        // An agent error message could echo the request that carried the token.
        Err(message) => {
            let sanitized = match token.filter(|t| !t.is_empty()) {
                Some(tok) => message.replace(tok, "[REDACTED]"),
                None => message,
            };
            finish(out, Some(&sanitized))
        }
    }
}
