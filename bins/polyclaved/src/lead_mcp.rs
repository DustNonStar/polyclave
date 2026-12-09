use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::OsString,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
};

pub const LEAD_MCP_ARG: &str = "mcp-lead";
const DEFAULT_PORT: u16 = 4310;
const SETUP_USAGE: &str = "usage: polyclaved mcp-setup [--label <label>] [--json]";

pub(crate) struct McpSetupOptions {
    pub label: String,
    pub json_output: bool,
}

pub(crate) fn parse_mcp_setup_args(args: &[OsString]) -> Result<Option<McpSetupOptions>, String> {
    let mut options = McpSetupOptions {
        label: "MCP lead".into(),
        json_output: false,
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.to_str() {
            Some("--label") => {
                options.label = iter
                    .next()
                    .and_then(|v| v.to_str())
                    .ok_or("--label requires a value")?
                    .to_owned()
            }
            Some("--json") => options.json_output = true,
            Some("--help" | "-h") => return Ok(None),
            _ => return Err(SETUP_USAGE.into()),
        }
    }
    Ok(Some(options))
}

pub(crate) fn mcp_setup_config(
    command: &str,
    token: &str,
    port: Option<&str>,
    state_dir: Option<&str>,
) -> Value {
    let mut config =
        json!({"command": command, "args": ["mcp-lead"], "env": {"POLYCLAVE_TOKEN": token}});
    if let Some(port) = port.filter(|p| *p != "4310") {
        config["env"]["POLYCLAVE_PORT"] = json!(port);
    }
    if let Some(state_dir) = state_dir {
        config["env"]["POLYCLAVE_STATE_DIR"] = json!(state_dir);
    }
    config
}

pub fn mcp_setup_main(args: &[OsString]) -> i32 {
    let result = (|| -> Result<(), String> {
        let Some(options) = parse_mcp_setup_args(args)? else {
            println!("{SETUP_USAGE}");
            return Ok(());
        };
        let state = crate::state_dir().map_err(|e| e.to_string())?;
        let store = polyclave_store::Store::open(state.join("polyclave.sqlite"))
            .map_err(|e| e.to_string())?;
        let (_, token) = store
            .issue_local_cli_device_token(&options.label)
            .map_err(|e| e.to_string())?;
        let command = std::env::current_exe().map_err(|e| e.to_string())?;
        let port = std::env::var("POLYCLAVE_PORT").ok();
        let state_dir = std::env::var("POLYCLAVE_STATE_DIR").ok();
        let config = mcp_setup_config(
            &command.to_string_lossy(),
            &token,
            port.as_deref(),
            state_dir.as_deref(),
        );
        if options.json_output {
            println!("{config}");
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?
            );
        }
        Ok(())
    })();
    match result {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("polyclaved mcp-setup: {err}");
            1
        }
    }
}

#[derive(Debug, Clone)]
pub struct LeadMcpConfig {
    pub port: u16,
    pub state_dir: PathBuf,
}

pub fn lead_mcp_main(args: &[OsString]) -> i32 {
    let config = match parse_config(args) {
        Ok(cfg) => cfg,
        Err(msg) => {
            eprintln!("polyclaved {LEAD_MCP_ARG}: {msg}");
            return 2;
        }
    };
    crate::lead_http::set_autostart(
        !args.iter().any(|arg| arg == "--no-autostart")
            && std::env::var("POLYCLAVE_NO_AUTOSTART").as_deref() != Ok("1"),
    );
    let reader = BufReader::new(io::stdin());
    let mut writer = io::stdout();
    if let Err(err) = serve_stdio(&config, reader, &mut writer) {
        eprintln!("polyclaved {LEAD_MCP_ARG}: {err}");
        return 1;
    }
    0
}

fn parse_config(args: &[OsString]) -> Result<LeadMcpConfig, String> {
    let mut port = std::env::var("POLYCLAVE_PORT")
        .ok()
        .map(|s| {
            s.parse::<u16>()
                .map_err(|_| "POLYCLAVE_PORT must be a valid u16".to_owned())
        })
        .transpose()?
        .unwrap_or(DEFAULT_PORT);
    if let Ok(url) = std::env::var("POLYCLAVE_DAEMON_URL") {
        port = parse_loopback_port(&url)?;
    }
    let mut state_dir = std::env::var_os("POLYCLAVE_STATE_DIR").map(PathBuf::from);
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].to_string_lossy();
        match arg.as_ref() {
            "--no-autostart" => {}
            "--daemon-url" => {
                idx += 1;
                let Some(val) = args.get(idx) else {
                    return Err("--daemon-url requires a value".into());
                };
                port = parse_loopback_port(&val.to_string_lossy())?;
            }
            "--port" => {
                idx += 1;
                let Some(val) = args.get(idx) else {
                    return Err("--port requires a value".into());
                };
                port = val
                    .to_string_lossy()
                    .parse::<u16>()
                    .map_err(|_| "--port must be a valid u16".to_owned())?;
            }
            "--state-dir" => {
                idx += 1;
                let Some(val) = args.get(idx) else {
                    return Err("--state-dir requires a value".into());
                };
                state_dir = Some(PathBuf::from(val));
            }
            "--help" | "-h" => {
                return Err(
                    "usage: polyclaved mcp-lead [--port 4310] [--daemon-url <loopback>] [--state-dir <dir>] [--no-autostart]"
                        .into(),
                );
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        idx += 1;
    }
    if port == 0 {
        return Err("port must be non-zero".into());
    }
    let state_dir = match state_dir {
        Some(dir) => dir,
        None => crate::state_dir().map_err(|err| format!("state dir error: {err}"))?,
    };
    Ok(LeadMcpConfig { port, state_dir })
}

pub(crate) fn parse_loopback_port(raw: &str) -> Result<u16, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    let rest = trimmed
        .strip_prefix("http://")
        .ok_or_else(|| "daemon_url must use http:// on loopback".to_owned())?;
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
        || rest.chars().any(char::is_whitespace)
    {
        return Err("daemon_url must be a bare loopback host:port authority".to_owned());
    }
    let (host, port_str) = rest
        .rsplit_once(':')
        .ok_or_else(|| "daemon_url must include :port".to_owned())?;
    let port: u16 = port_str
        .parse()
        .map_err(|_| "daemon_url port must be a valid u16".to_owned())?;
    if port == 0 {
        return Err("daemon_url port must be non-zero".to_owned());
    }
    let lower = host.to_ascii_lowercase();
    if lower != "127.0.0.1" && lower != "localhost" {
        return Err("daemon_url host must be loopback (127.0.0.1 or localhost)".into());
    }
    Ok(port)
}

fn write_reply<W: Write>(writer: &Mutex<&mut W>, payload: &Value) -> io::Result<()> {
    let mut guard = writer
        .lock()
        .map_err(|_| io::Error::other("stdout lock poisoned"))?;
    serde_json::to_writer(&mut **guard, payload)?;
    guard.write_all(b"\n")?;
    guard.flush()
}

enum DispatchAction {
    Reply(Value),
    None,
    SpawnTool {
        id: Value,
        name: String,
        args: Value,
    },
    SpawnWait {
        id: Value,
        args: Value,
    },
}

enum LoopEvent {
    Line(String),
    Eof,
    ReadErr(io::Error),
    OutputFailed,
}

fn trigger_shutdown(
    shutdown: &AtomicBool,
    active_cancels: &Mutex<HashMap<String, Arc<AtomicBool>>>,
) {
    shutdown.store(true, Ordering::SeqCst);
    if let Ok(map) = active_cancels.lock() {
        for flag in map.values() {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

fn record_write_err(slot: &Mutex<Option<io::Error>>, err: io::Error) {
    if let Ok(mut guard) = slot.lock() {
        if guard.is_none() {
            *guard = Some(err);
        }
    }
}

fn tool_outcome_reply(id: Value, outcome: Result<Value, String>, cancel: &AtomicBool) -> Value {
    match outcome {
        Ok(val) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "content": [{ "type": "text", "text": val.to_string() }],
                "isError": false
            }
        }),
        Err(msg) => {
            if cancel.load(Ordering::SeqCst) {
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32800, "message": msg }
                })
            } else {
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    }
                })
            }
        }
    }
}

pub fn serve_stdio<R: BufRead + Send + 'static, W: Write + Send>(
    config: &LeadMcpConfig,
    mut reader: R,
    writer: &mut W,
) -> io::Result<()> {
    let writer = Mutex::new(writer);
    let active_cancels: Mutex<HashMap<String, Arc<AtomicBool>>> = Mutex::new(HashMap::new());
    let shutdown = AtomicBool::new(false);
    let write_err: Mutex<Option<io::Error>> = Mutex::new(None);
    let mut read_err: Option<io::Error> = None;

    // Read stdin on a detached thread so a broken stdout pipe can immediately wake
    // and terminate the event loop even while stdin remains open.
    let (event_tx, event_rx) = mpsc::channel::<LoopEvent>();
    let reader_tx = event_tx.clone();
    let _reader_thread = std::thread::spawn(move || {
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    let _ = reader_tx.send(LoopEvent::Eof);
                    break;
                }
                Ok(_) => {
                    if reader_tx
                        .send(LoopEvent::Line(std::mem::take(&mut line)))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(err) => {
                    let _ = reader_tx.send(LoopEvent::ReadErr(err));
                    break;
                }
            }
        }
    });

    std::thread::scope(|scope| {
        // Dedicated FIFO worker keeps non-wait tool calls ordered while ensuring the
        // event loop never blocks on HTTP and remains immediately responsive to cancellation.
        let (tool_tx, tool_rx) = mpsc::channel::<(Value, String, Value, String, Arc<AtomicBool>)>();
        let writer_ref = &writer;
        let active_ref = &active_cancels;
        let shutdown_ref = &shutdown;
        let write_err_ref = &write_err;
        let worker_event_tx = event_tx.clone();
        scope.spawn(move || {
            while let Ok((id, name, args, key, cancel)) = tool_rx.recv() {
                if shutdown_ref.load(Ordering::SeqCst) {
                    if let Ok(mut map) = active_ref.lock() {
                        map.remove(&key);
                    }
                    break;
                }
                let outcome = if cancel.load(Ordering::SeqCst) {
                    Err("request cancelled".to_owned())
                } else {
                    crate::lead_mcp_tools::dispatch_tool_with_cancel(config, &name, &args, &cancel)
                };
                if let Ok(mut map) = active_ref.lock() {
                    map.remove(&key);
                }
                if shutdown_ref.load(Ordering::SeqCst) {
                    break;
                }
                let reply = tool_outcome_reply(id, outcome, &cancel);
                if let Err(err) = write_reply(writer_ref, &reply) {
                    record_write_err(write_err_ref, err);
                    trigger_shutdown(shutdown_ref, active_ref);
                    let _ = worker_event_tx.send(LoopEvent::OutputFailed);
                    break;
                }
            }
        });

        let register_cancel = |id: &Value| -> (String, Arc<AtomicBool>) {
            let cancel = Arc::new(AtomicBool::new(false));
            let key = id.to_string();
            if let Ok(mut map) = active_cancels.lock() {
                if shutdown.load(Ordering::SeqCst) {
                    cancel.store(true, Ordering::SeqCst);
                }
                map.insert(key.clone(), cancel.clone());
            } else if shutdown.load(Ordering::SeqCst) {
                cancel.store(true, Ordering::SeqCst);
            }
            (key, cancel)
        };

        while let Ok(ev) = event_rx.recv() {
            if shutdown.load(Ordering::SeqCst) {
                break;
            }
            let line = match ev {
                LoopEvent::Line(l) => l,
                LoopEvent::Eof | LoopEvent::OutputFailed => break,
                LoopEvent::ReadErr(err) => {
                    read_err = Some(err);
                    break;
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match handle_json_rpc_line(trimmed, &active_cancels) {
                DispatchAction::None => {}
                DispatchAction::Reply(payload) => {
                    if let Err(err) = write_reply(&writer, &payload) {
                        record_write_err(&write_err, err);
                        trigger_shutdown(&shutdown, &active_cancels);
                        break;
                    }
                }
                DispatchAction::SpawnTool { id, name, args } => {
                    let (key, cancel) = register_cancel(&id);
                    let _ = tool_tx.send((id, name, args, key, cancel));
                }
                DispatchAction::SpawnWait { id, args } => {
                    let (key, cancel) = register_cancel(&id);
                    let writer_ref = &writer;
                    let active_ref = &active_cancels;
                    let shutdown_ref = &shutdown;
                    let write_err_ref = &write_err;
                    let wait_event_tx = event_tx.clone();
                    scope.spawn(move || {
                        let outcome =
                            crate::lead_mcp_tools::dispatch_wait_runs(config, &args, &cancel);
                        if let Ok(mut map) = active_ref.lock() {
                            map.remove(&key);
                        }
                        if shutdown_ref.load(Ordering::SeqCst) {
                            return;
                        }
                        let reply = tool_outcome_reply(id, outcome, &cancel);
                        if let Err(err) = write_reply(writer_ref, &reply) {
                            record_write_err(write_err_ref, err);
                            trigger_shutdown(shutdown_ref, active_ref);
                            let _ = wait_event_tx.send(LoopEvent::OutputFailed);
                        }
                    });
                }
            }
        }

        // Client closed stdin, stream errored, or stdout write failed: cancel all in-flight
        // waits and queued tool calls so the process exits promptly.
        drop(tool_tx);
        trigger_shutdown(&shutdown, &active_cancels);
    });

    if let Ok(mut guard) = write_err.lock() {
        if let Some(err) = guard.take() {
            return Err(err);
        }
    }
    if let Some(err) = read_err {
        return Err(err);
    }
    Ok(())
}

fn invalid_request(id: Value, message: &str) -> DispatchAction {
    DispatchAction::Reply(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": -32600, "message": message }
    }))
}

fn handle_json_rpc_line(
    trimmed: &str,
    active_cancels: &Mutex<HashMap<String, Arc<AtomicBool>>>,
) -> DispatchAction {
    let input: Value = match serde_json::from_str(trimmed) {
        Ok(v) => v,
        Err(_) => {
            return DispatchAction::Reply(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Parse error" }
            }));
        }
    };
    let Some(obj) = input.as_object() else {
        return invalid_request(Value::Null, "Invalid Request: expected JSON object");
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let id = obj
            .get("id")
            .filter(|v| v.is_string() || v.is_number() || v.is_null())
            .cloned()
            .unwrap_or(Value::Null);
        return invalid_request(id, "Invalid Request: jsonrpc must be \"2.0\"");
    }
    if let Some(id_val) = obj.get("id") {
        if !(id_val.is_string() || id_val.is_number() || id_val.is_null()) {
            return invalid_request(
                Value::Null,
                "Invalid Request: id must be a string, number, or null",
            );
        }
    }
    let Some(method) = obj
        .get("method")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
    else {
        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        return invalid_request(id, "Invalid Request: method must be a non-empty string");
    };
    if let Some(params_val) = obj.get("params") {
        if !(params_val.is_object() || params_val.is_array()) {
            let id = obj.get("id").cloned().unwrap_or(Value::Null);
            return invalid_request(id, "Invalid Request: params must be an object or array");
        }
    }

    // Valid JSON-RPC 2.0 notification (no id): handle cancellation and emit no reply.
    let Some(id) = obj.get("id").cloned() else {
        if method == "notifications/cancelled" {
            if let Some(req_id) = obj
                .get("params")
                .and_then(Value::as_object)
                .and_then(|p| p.get("requestId"))
            {
                let key = req_id.to_string();
                if let Ok(map) = active_cancels.lock() {
                    if let Some(flag) = map.get(&key) {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
            }
        }
        return DispatchAction::None;
    };

    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2025-06-18",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "polyclave-lead-mcp", "version": "0.1.0" }
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": crate::lead_mcp_tools::lead_tool_list() }),
        "tools/call" => {
            let Some(params) = obj.get("params").and_then(Value::as_object) else {
                return DispatchAction::Reply(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "params must be an object" }
                }));
            };
            let Some(name) = params
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return DispatchAction::Reply(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": "Missing tool name" }
                }));
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v) if v.is_object() => v.clone(),
                Some(_) => {
                    return DispatchAction::Reply(json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": "arguments must be an object" }
                    }));
                }
            };
            if name == "wait_runs" {
                if let Err(msg) = crate::lead_mcp_tools::validate_wait_runs_args(&args) {
                    json!({
                        "content": [{ "type": "text", "text": msg }],
                        "isError": true
                    })
                } else {
                    return DispatchAction::SpawnWait { id, args };
                }
            } else {
                return DispatchAction::SpawnTool {
                    id,
                    name: name.to_owned(),
                    args,
                };
            }
        }
        _ => {
            return DispatchAction::Reply(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "Unknown method" }
            }));
        }
    };
    DispatchAction::Reply(json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    }))
}
