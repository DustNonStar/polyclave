//! Antigravity (`agy`) Worker over the Agent Client Protocol.
//!
//! `agy -p` loads the user's global MCP servers and never the host's, so a
//! print-mode Worker cannot reach `commit_and_stage` or `submit_result`, and it
//! would see the user's private MCP servers. The Worker therefore runs
//! `agy acp` behind this bridge:
//!
//! - `--gemini-dir` points at the isolated Antigravity home, so the user's
//!   global MCP configuration is not loaded (sign-in still works);
//! - `session/new` (or `session/load` to continue a thread) passes exactly one
//!   MCP server: the host, with the turn's bearer token;
//! - permission requests are answered by the bridge, which allows each tool call
//!   once, the same trust the other Workers get inside their own sandbox;
//! - the session's updates are printed as the line format `parse_agy` reads.
//!
//! The bridge runs as `polyclaved __agy-acp-bridge ...` under the Worker
//! supervisor, so cancelling the turn kills the bridge and `agy` together. The
//! prompt arrives on stdin and the token in `POLYCLAVE_MCP_TOKEN`; neither is
//! ever put on a command line.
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

/// Options the Worker command passes to the bridge.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct BridgeOptions {
    pub agy: PathBuf,
    pub gemini_dir: PathBuf,
    pub cwd: PathBuf,
    pub add_dirs: Vec<PathBuf>,
    pub model: Option<String>,
    pub resume: Option<String>,
    pub mcp_url: String,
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
            "--mcp-url" => opts.mcp_url = value.to_str()?.to_owned(),
            _ => return None,
        }
    }
    let complete = !opts.agy.as_os_str().is_empty()
        && !opts.gemini_dir.as_os_str().is_empty()
        && !opts.cwd.as_os_str().is_empty()
        && !opts.mcp_url.is_empty();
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
    push("--mcp-url", opts.mcp_url.clone().into());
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

/// The answer to a `session/request_permission` request: allow this call once,
/// or cancel when the agent offers no one-time allow.
pub fn permission_answer(params: &Value) -> Value {
    let options = params["options"].as_array().cloned().unwrap_or_default();
    // Never "allow always": that would persist in the isolated home, which
    // every later Run shares.
    let chosen = options.iter().find(|o| o["kind"] == "allow_once");
    match chosen.and_then(|o| o["optionId"].as_str()) {
        Some(id) => json!({"outcome": {"outcome": "selected", "optionId": id}}),
        None => json!({"outcome": {"outcome": "cancelled"}}),
    }
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    next_id: u64,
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
                        json!({"jsonrpc": "2.0", "id": request_id, "result": permission_answer(&message["params"])})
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
    Ok(Session {
        child,
        stdin,
        lines,
        next_id: 0,
    })
}

fn drive(
    opts: &BridgeOptions,
    prompt: &str,
    token: &str,
    out: &mut impl Write,
) -> Result<(), String> {
    let mut session = spawn(opts)?;
    let result = (|| {
        session.call(
            "initialize",
            json!({"protocolVersion": 1, "clientCapabilities": {}}),
            out,
        )?;
        let cwd = opts.cwd.to_string_lossy().into_owned();
        let mcp = host_mcp_servers(&opts.mcp_url, token);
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
    let Ok(token) = std::env::var("POLYCLAVE_MCP_TOKEN") else {
        return finish(&mut out, Some("the host MCP token is missing"));
    };
    let mut prompt = String::new();
    if std::io::stdin().read_to_string(&mut prompt).is_err() || prompt.trim().is_empty() {
        return finish(&mut out, Some("the prompt is missing"));
    }
    run_bridge(&opts, &prompt, &token, &mut out)
}

/// Runs one Worker turn through `agy acp` and prints `parse_agy` lines to `out`,
/// ending with a `result` line; returns the exit code.
pub fn run_bridge(opts: &BridgeOptions, prompt: &str, token: &str, out: &mut impl Write) -> i32 {
    match drive(opts, prompt, token, out) {
        Ok(()) => finish(out, None),
        // An agent error message could echo the request that carried the token.
        Err(message) => finish(out, Some(&message.replace(token, "[REDACTED]"))),
    }
}
