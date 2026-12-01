use polyclave_adapters::acp::{
    bridge_args, host_mcp_servers, parse_bridge_args, permission_answer, translate_update,
    BridgeOptions, AGY_ACP_BRIDGE_ARG,
};
use polyclave_adapters::parse_agy;
use polyclave_proto::AgentEvent;
use serde_json::json;
use std::path::PathBuf;

fn options() -> BridgeOptions {
    BridgeOptions {
        agy: PathBuf::from("/bin/agy"),
        gemini_dir: PathBuf::from("/state/isolated-homes/agy"),
        cwd: PathBuf::from("/work/tree"),
        add_dirs: vec![PathBuf::from("/work/stage")],
        model: Some("gemini-4-hydrogen-medium".into()),
        resume: Some("session-7".into()),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
    }
}

#[test]
fn bridge_arguments_round_trip_and_never_carry_the_token() {
    let opts = options();
    let args = bridge_args(&opts);
    assert_eq!(args[0], AGY_ACP_BRIDGE_ARG);
    assert_eq!(parse_bridge_args(&args[1..]), Some(opts));
    assert!(args.iter().all(|a| !a.to_string_lossy().contains("Bearer")));
    // Missing required values or an unknown flag are refused.
    assert_eq!(parse_bridge_args(&["--agy".into()]), None);
    assert_eq!(parse_bridge_args(&["--unknown".into(), "x".into()]), None);
}

#[test]
fn only_the_host_mcp_server_is_offered_with_its_bearer_token() {
    let servers = host_mcp_servers("http://127.0.0.1:4310/mcp", "turn-key");
    assert_eq!(
        servers,
        json!([{
            "type": "http",
            "name": "host",
            "url": "http://127.0.0.1:4310/mcp",
            "headers": [{"name": "Authorization", "value": "Bearer turn-key"}],
        }])
    );
}

#[test]
fn session_updates_become_lines_parse_agy_reads() {
    let text = translate_update(
        &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hi"}}),
    )
    .unwrap();
    assert_eq!(
        parse_agy(&text.to_string()),
        Some(AgentEvent::TextDelta { text: "hi".into() })
    );
    let thought = translate_update(
        &json!({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "hm"}}),
    )
    .unwrap();
    assert_eq!(
        parse_agy(&thought.to_string()),
        Some(AgentEvent::ReasoningDelta { text: "hm".into() })
    );
    assert_eq!(
        translate_update(&json!({"sessionUpdate": "tool_call", "toolCallId": "1"})),
        None
    );
    assert_eq!(
        translate_update(&json!({"sessionUpdate": "agent_message_chunk", "content": {"text": ""}})),
        None
    );
}

#[test]
fn permission_requests_are_allowed_once_or_cancelled() {
    let allow = permission_answer(&json!({"options": [
        {"kind": "reject_once", "optionId": "deny"},
        {"kind": "allow_once", "optionId": "allow"},
    ]}));
    assert_eq!(
        allow,
        json!({"outcome": {"outcome": "selected", "optionId": "allow"}})
    );
    assert_eq!(
        permission_answer(&json!({"options": [{"kind": "reject_once", "optionId": "deny"}]})),
        json!({"outcome": {"outcome": "cancelled"}})
    );
    // "Allow always" would persist in the shared isolated home: never chosen.
    assert_eq!(
        permission_answer(&json!({"options": [
            {"kind": "allow_always", "optionId": "always"},
            {"kind": "reject_once", "optionId": "deny"},
        ]})),
        json!({"outcome": {"outcome": "cancelled"}})
    );
}

#[test]
fn print_mode_step_updates_parse_as_text() {
    let line = r#"{"event":"step_update","step_update":{"conversation_id":"c","step_index":2,"state":"ACTIVE","step_type":"agent_response","text_delta":"pong"}}"#;
    assert_eq!(
        parse_agy(line),
        Some(AgentEvent::TextDelta {
            text: "pong".into()
        })
    );
    let tool = r#"{"event":"step_update","step_update":{"step_type":"tool","state":"ACTIVE","text_delta":"x"}}"#;
    assert_eq!(parse_agy(tool), None);
    let done = r#"{"event":"result","result":{"status":"SUCCESS","response":"pong"}}"#;
    assert_eq!(
        parse_agy(done),
        Some(AgentEvent::Finished { success: true })
    );
}

/// A fake `agy acp` that checks what the bridge sends and records it.
#[cfg(unix)]
#[test]
fn the_bridge_drives_an_acp_session_with_only_the_host_mcp() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log.jsonl");
    let fake = dir.path().join("agy");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, os, sys
log = open({log:?}, "a")
log.write(json.dumps({{"argv": sys.argv[1:], "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ, "cwd": os.getcwd()}}) + "\n")
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    log.write(json.dumps(m) + "\n"); log.flush()
    method = m.get("method")
    if method == "initialize":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"protocolVersion": 1}}}})
    elif method == "session/load":
        send({{"jsonrpc": "2.0", "id": m["id"], "error": {{"code": -32000, "message": "unknown session"}}}})
    elif method == "session/new":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"sessionId": "fresh-1"}}}})
    elif method == "session/set_model":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{}}}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({{"jsonrpc": "2.0", "method": "session/update", "params": {{"sessionId": "fresh-1", "update": {{"sessionUpdate": "agent_message_chunk", "content": {{"type": "text", "text": "working"}}}}}}}})
        send({{"jsonrpc": "2.0", "id": 900, "method": "session/request_permission", "params": {{"options": [{{"kind": "reject_once", "optionId": "deny"}}, {{"kind": "allow_once", "optionId": "allow"}}]}}}})
    elif m.get("id") == 900:
        send({{"jsonrpc": "2.0", "id": prompt_id, "result": {{"stopReason": "end_turn"}}}})
"#
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let opts = BridgeOptions {
        agy: fake,
        gemini_dir: dir.path().join("home"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![dir.path().join("stage")],
        model: Some("gemini-4-hydrogen-medium".into()),
        resume: Some("stale-session".into()),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "do the task", "turn-key", &mut out);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{out}");
    let events: Vec<_> = out.lines().filter_map(parse_agy).collect();
    assert_eq!(
        events,
        vec![
            AgentEvent::Session {
                id: "fresh-1".into()
            },
            AgentEvent::TextDelta {
                text: "working".into()
            },
            AgentEvent::Finished { success: true },
        ]
    );
    let records: Vec<serde_json::Value> = std::fs::read_to_string(dir.path().join("log.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let argv: Vec<String> = serde_json::from_value(records[0]["argv"].clone()).unwrap();
    assert_eq!(&argv[..2], ["acp", "--gemini-dir"]);
    assert!(argv.contains(&"--sandbox".to_owned()));
    assert!(argv
        .windows(2)
        .any(|w| w[0] == "--add-dir" && w[1].ends_with("stage")));
    assert_eq!(records[0]["token_in_env"], false);
    let method = |name: &str| {
        records
            .iter()
            .find(|r| r["method"] == name)
            .unwrap_or_else(|| panic!("{name} not sent"))
            .clone()
    };
    let host = host_mcp_servers("http://127.0.0.1:4310/mcp", "turn-key");
    // The stale thread was tried first, then a fresh session; both offer only the host.
    assert_eq!(
        method("session/load")["params"]["sessionId"],
        "stale-session"
    );
    assert_eq!(method("session/load")["params"]["mcpServers"], host);
    assert_eq!(method("session/new")["params"]["mcpServers"], host);
    assert_eq!(
        method("session/set_model")["params"],
        json!({"sessionId": "fresh-1", "modelId": "gemini-4-hydrogen-medium"})
    );
    assert_eq!(
        method("session/prompt")["params"]["prompt"],
        json!([{"type": "text", "text": "do the task"}])
    );
    let answer = records.iter().find(|r| r["id"] == 900).unwrap();
    assert_eq!(answer["result"]["outcome"]["optionId"], "allow");
    assert!(!out.contains("turn-key"));
}

/// Resuming a thread: `session/load` replays history as updates, which must not
/// be printed as this turn's output.
#[cfg(unix)]
#[test]
fn a_resumed_session_does_not_reprint_its_history() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("agy");
    std::fs::write(
        &fake,
        r#"#!/usr/bin/env python3
import json, sys
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def chunk(text):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "live", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/load":
        chunk("old answer")
        send({"jsonrpc": "2.0", "id": m["id"], "result": {}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({"jsonrpc": "2.0", "id": 77, "method": "fs/read_text_file", "params": {"path": "/etc/hosts"}})
    elif m.get("id") == 77:
        ok = "error" in m and m["error"]["code"] == -32601
        chunk("new answer" if ok else "fs request was served")
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let opts = BridgeOptions {
        agy: fake,
        gemini_dir: dir.path().join("home"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![],
        model: None,
        resume: Some("live".into()),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "continue", "turn-key", &mut out);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
    let events: Vec<_> = String::from_utf8(out)
        .unwrap()
        .lines()
        .filter_map(parse_agy)
        .collect();
    assert_eq!(
        events,
        vec![
            AgentEvent::Session { id: "live".into() },
            AgentEvent::TextDelta {
                text: "new answer".into()
            },
            AgentEvent::Finished { success: true },
        ]
    );
}

#[test]
fn the_acp_worker_command_runs_the_bridge_without_a_token_on_disk_or_argv() {
    use polyclave_adapters::{agy_acp_worker, WorkerContext};
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let work = dir.path().join("work");
    let stage = dir.path().join("stage");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for path in [&state, &work, &stage, &primary, &mirror] {
        std::fs::create_dir_all(path).unwrap();
    }
    let agy = dir
        .path()
        .join(if cfg!(windows) { "agy.cmd" } else { "agy" });
    std::fs::write(&agy, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let ctx = WorkerContext {
        executable: &agy,
        state_dir: &state,
        worktree: &work,
        staging: &stage,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 5,
        token: "fixture-turn-key",
        model: Some("gemini-4-hydrogen-medium"),
        reasoning_effort: None,
        thread: Some("thread-1"),
    };
    let bridge = dir.path().join("polyclaved");
    let cmd = agy_acp_worker(&ctx, &bridge).unwrap();
    assert_eq!(cmd.executable, bridge);
    assert_eq!(cmd.args[0], AGY_ACP_BRIDGE_ARG);
    let opts = parse_bridge_args(&cmd.args[1..]).unwrap();
    assert!(opts.gemini_dir.ends_with("isolated-homes/agy"));
    assert_eq!(opts.model.as_deref(), Some("gemini-4-hydrogen-medium"));
    assert_eq!(opts.resume.as_deref(), Some("thread-1"));
    assert!(cmd
        .args
        .iter()
        .all(|a| !a.to_string_lossy().contains("fixture-turn-key")));
    for key in ["GEMINI_HOME", "AGY_HOME"] {
        assert!(cmd
            .env
            .iter()
            .any(|(k, v)| k == key && std::path::Path::new(v) == opts.gemini_dir));
    }
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "fixture-turn-key"));
    assert!(!opts.gemini_dir.join("mcp_config.json").exists());
}

#[cfg(unix)]
#[test]
fn a_failed_turn_ends_with_an_error_result() {
    use polyclave_adapters::acp::run_bridge;
    let dir = tempfile::tempdir().unwrap();
    let opts = BridgeOptions {
        agy: dir.path().join("missing-agy"),
        gemini_dir: dir.path().join("home"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
    };
    let mut out = Vec::new();
    assert_eq!(run_bridge(&opts, "task", "turn-key", &mut out), 1);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(
        out.lines().filter_map(parse_agy).next_back(),
        Some(AgentEvent::Finished { success: false })
    );
    assert!(!out.contains("turn-key"));
}
