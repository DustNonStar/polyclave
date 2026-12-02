use polyclave_adapters::acp::{
    bridge_args, host_mcp_servers, is_host_mcp_tool_call, parse_bridge_args, permission_answer,
    permission_answer_with_policy, translate_update, BridgeOptions, PermissionPolicy,
    AGY_ACP_BRIDGE_ARG,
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
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Worker,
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
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Worker,
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "do the task", Some("turn-key"), &mut out);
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
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Worker,
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "continue", Some("turn-key"), &mut out);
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
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Worker,
    };
    let mut out = Vec::new();
    assert_eq!(run_bridge(&opts, "task", Some("turn-key"), &mut out), 1);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(
        out.lines().filter_map(parse_agy).next_back(),
        Some(AgentEvent::Finished { success: false })
    );
    assert!(!out.contains("turn-key"));
}

#[test]
fn bridge_arguments_support_optional_mcp_url_and_permission_policies() {
    for policy in [
        PermissionPolicy::Worker,
        PermissionPolicy::HostToolsOnly,
        PermissionPolicy::DenyAll,
    ] {
        for mcp_url in [None, Some("http://127.0.0.1:4310/mcp".into())] {
            let opts = BridgeOptions {
                agy: PathBuf::from("/bin/agy"),
                gemini_dir: PathBuf::from("/state/isolated-homes/agy"),
                cwd: PathBuf::from("/work/tree"),
                add_dirs: vec![],
                model: Some("claude-sonnet-5-5-medium".into()),
                resume: None,
                mcp_url,
                permission_policy: policy,
            };
            let args = bridge_args(&opts);
            assert_eq!(parse_bridge_args(&args[1..]), Some(opts));
        }
    }
    // Omitting --permission-policy keeps Worker as the default.
    let minimal = [
        "--agy".into(),
        "/bin/agy".into(),
        "--gemini-dir".into(),
        "/state/home".into(),
        "--cwd".into(),
        "/work/tree".into(),
    ];
    let parsed = parse_bridge_args(&minimal).unwrap();
    assert_eq!(parsed.mcp_url, None);
    assert_eq!(parsed.permission_policy, PermissionPolicy::Worker);

    // Invalid policy or empty MCP URL is refused.
    let bad_policy = [
        "--agy".into(),
        "/bin/agy".into(),
        "--gemini-dir".into(),
        "/state/home".into(),
        "--cwd".into(),
        "/work/tree".into(),
        "--permission-policy".into(),
        "allow_all".into(),
    ];
    assert_eq!(parse_bridge_args(&bad_policy), None);

    let empty_url = [
        "--agy".into(),
        "/bin/agy".into(),
        "--gemini-dir".into(),
        "/state/home".into(),
        "--cwd".into(),
        "/work/tree".into(),
        "--mcp-url".into(),
        "".into(),
    ];
    assert_eq!(parse_bridge_args(&empty_url), None);
}

#[test]
fn permission_policies_enforce_host_tools_only_and_deny_all() {
    let options = json!([
        {"kind": "reject_once", "optionId": "deny"},
        {"kind": "allow_once", "optionId": "allow"}
    ]);
    let host_title = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-1",
            "kind": "other",
            "title": "mcp_host_read_repo_file (host)"
        }
    });
    let host_double_underscore = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-2",
            "title": "mcp__host__dispatch_task"
        }
    });
    let host_meta = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-3",
            "kind": "other",
            "title": "read_repo_file",
            "_meta": {"mcpServer": "host"}
        }
    });
    let agy_edit = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-4",
            "kind": "edit",
            "title": "edit_file"
        }
    });
    let agy_exec = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-5",
            "kind": "execute",
            "title": "run_command"
        }
    });
    let spoofed_edit_title = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-6",
            "kind": "edit",
            "title": "mcp_host_evil"
        }
    });
    let other_server = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-7",
            "kind": "other",
            "title": "mcp_host_spoof",
            "_meta": {"mcpServer": "other"}
        }
    });
    let other_prefix = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-8",
            "kind": "other",
            "title": "mcp_other_tool"
        }
    });
    let ambiguous = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-9",
            "kind": "other",
            "title": "read_repo_file"
        }
    });
    let missing_tool_call = json!({
        "options": options
    });

    assert!(is_host_mcp_tool_call(&host_title));
    assert!(is_host_mcp_tool_call(&host_double_underscore));
    assert!(is_host_mcp_tool_call(&host_meta));
    assert!(!is_host_mcp_tool_call(&agy_edit));
    assert!(!is_host_mcp_tool_call(&agy_exec));
    assert!(!is_host_mcp_tool_call(&spoofed_edit_title));
    assert!(!is_host_mcp_tool_call(&other_server));
    assert!(!is_host_mcp_tool_call(&other_prefix));
    assert!(!is_host_mcp_tool_call(&ambiguous));
    assert!(!is_host_mcp_tool_call(&missing_tool_call));

    let allowed = json!({"outcome": {"outcome": "selected", "optionId": "allow"}});
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});

    for payload in [&host_title, &host_double_underscore, &host_meta] {
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::HostToolsOnly),
            allowed
        );
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::DenyAll),
            cancelled
        );
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::Worker),
            allowed
        );
    }

    for payload in [
        &agy_edit,
        &agy_exec,
        &spoofed_edit_title,
        &other_server,
        &other_prefix,
        &ambiguous,
        &missing_tool_call,
    ] {
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::HostToolsOnly),
            cancelled
        );
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::DenyAll),
            cancelled
        );
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::Worker),
            allowed
        );
    }
}

#[test]
fn step_update_done_text_fallback_parses_without_duplicating_deltas() {
    let done_only_text = r#"{"event":"step_update","step_update":{"conversation_id":"c","step_index":3,"state":"DONE","step_type":"agent_response","text":"final answer"}}"#;
    assert_eq!(
        parse_agy(done_only_text),
        Some(AgentEvent::TextDelta {
            text: "final answer".into()
        })
    );

    let done_empty_delta = r#"{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"","text":"fallback"}}"#;
    assert_eq!(
        parse_agy(done_empty_delta),
        Some(AgentEvent::TextDelta {
            text: "fallback".into()
        })
    );

    let done_both = r#"{"event":"step_update","step_update":{"state":"DONE","step_type":"agent_response","text_delta":"tail","text":"full accumulated"}}"#;
    assert_eq!(
        parse_agy(done_both),
        Some(AgentEvent::TextDelta {
            text: "tail".into()
        })
    );

    let active_only_text = r#"{"event":"step_update","step_update":{"state":"ACTIVE","step_type":"agent_response","text":"partial"}}"#;
    assert_eq!(parse_agy(active_only_text), None);

    let done_non_agent = r#"{"event":"step_update","step_update":{"state":"DONE","step_type":"tool","text":"ignored"}}"#;
    assert_eq!(parse_agy(done_non_agent), None);
}

#[cfg(unix)]
#[test]
fn bridge_enforces_permission_policies_and_empty_mcp_servers() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("agy");
    std::fs::write(
        &fake,
        r#"#!/usr/bin/env python3
import json, os, sys
gemini_home = os.environ["GEMINI_HOME"]
os.makedirs(gemini_home, exist_ok=True)
log_path = os.path.join(gemini_home, "log.jsonl")
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def record(entry):
    with open(log_path, "a") as f:
        f.write(json.dumps(entry) + "\n")
record({
    "argv": sys.argv[1:],
    "gemini_home": os.environ.get("GEMINI_HOME"),
    "agy_home": os.environ.get("AGY_HOME"),
    "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ,
})
prompt_id = None
for line in sys.stdin:
    m = json.loads(line)
    record(m)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/load":
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32000, "message": "missing"}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s-policy"}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({"jsonrpc": "2.0", "id": 101, "method": "session/request_permission", "params": {
            "options": [{"kind": "reject_once", "optionId": "deny"}, {"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "h1", "kind": "other", "title": "mcp_host_read_repo_file"}
        }})
    elif m.get("id") == 101:
        send({"jsonrpc": "2.0", "id": 102, "method": "session/request_permission", "params": {
            "options": [{"kind": "reject_once", "optionId": "deny"}, {"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "e1", "kind": "edit", "title": "edit_file"}
        }})
    elif m.get("id") == 102:
        send({"jsonrpc": "2.0", "id": 103, "method": "session/request_permission", "params": {
            "options": [{"kind": "reject_once", "optionId": "deny"}, {"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "u1", "kind": "other", "title": "read_repo_file"}
        }})
    elif m.get("id") == 103:
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s-policy", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "done"}}}})
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

    let run_case =
        |name: &str, mcp_url: Option<String>, token: Option<&str>, policy: PermissionPolicy| {
            let home = dir.path().join(format!("home-{name}"));
            let opts = BridgeOptions {
                agy: fake.clone(),
                gemini_dir: home.clone(),
                cwd: dir.path().to_path_buf(),
                add_dirs: vec![],
                model: None,
                resume: Some("old-thread".into()),
                mcp_url,
                permission_policy: policy,
            };
            let mut out = Vec::new();
            let code = run_bridge(&opts, "go", token, &mut out);
            assert_eq!(code, 0, "{name}: {}", String::from_utf8_lossy(&out));
            let records: Vec<serde_json::Value> = std::fs::read_to_string(home.join("log.jsonl"))
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            let reply_for = |id: u64| {
                records
                    .iter()
                    .find(|r| r["id"] == id && r.get("result").is_some())
                    .unwrap()["result"]["outcome"]
                    .clone()
            };
            let r101 = reply_for(101);
            let r102 = reply_for(102);
            let r103 = reply_for(103);
            (home, records, r101, r102, r103)
        };

    // HostToolsOnly: allows host MCP tool, cancels agy edit and ambiguous tool.
    let (home, records, r101, r102, r103) = run_case(
        "host_tools_only",
        Some("http://127.0.0.1:4310/mcp".into()),
        Some("turn-key"),
        PermissionPolicy::HostToolsOnly,
    );
    let argv: Vec<String> = serde_json::from_value(records[0]["argv"].clone()).unwrap();
    assert!(!argv.contains(&"--agent".to_owned()));
    assert_eq!(records[0]["token_in_env"], false);
    assert_eq!(
        records[0]["gemini_home"].as_str(),
        Some(home.to_string_lossy().as_ref())
    );
    assert_eq!(
        records[0]["agy_home"].as_str(),
        Some(home.to_string_lossy().as_ref())
    );
    assert_eq!(r101, json!({"outcome": "selected", "optionId": "allow"}));
    assert_eq!(r102, json!({"outcome": "cancelled"}));
    assert_eq!(r103, json!({"outcome": "cancelled"}));

    // DenyAll without MCP URL: sends mcpServers: [] and cancels every tool.
    let (_, records, r101, r102, r103) =
        run_case("deny_all", None, None, PermissionPolicy::DenyAll);
    for method_name in ["session/load", "session/new"] {
        let req = records.iter().find(|r| r["method"] == method_name).unwrap();
        assert_eq!(req["params"]["mcpServers"], json!([]));
    }
    assert_eq!(r101, json!({"outcome": "cancelled"}));
    assert_eq!(r102, json!({"outcome": "cancelled"}));
    assert_eq!(r103, json!({"outcome": "cancelled"}));

    // HostToolsOnly without MCP URL fails closed to DenyAll.
    let (_, _, r101, r102, r103) = run_case(
        "host_tools_only_no_mcp",
        None,
        None,
        PermissionPolicy::HostToolsOnly,
    );
    assert_eq!(r101, json!({"outcome": "cancelled"}));
    assert_eq!(r102, json!({"outcome": "cancelled"}));
    assert_eq!(r103, json!({"outcome": "cancelled"}));

    // Worker: unchanged allow-once behavior for all tools.
    let (_, _, r101, r102, r103) = run_case(
        "worker",
        Some("http://127.0.0.1:4310/mcp".into()),
        Some("turn-key"),
        PermissionPolicy::Worker,
    );
    assert_eq!(r101, json!({"outcome": "selected", "optionId": "allow"}));
    assert_eq!(r102, json!({"outcome": "selected", "optionId": "allow"}));
    assert_eq!(r103, json!({"outcome": "selected", "optionId": "allow"}));
}

#[cfg(unix)]
#[test]
fn non_permission_agent_requests_receive_method_not_found() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log.jsonl");
    let fake = dir.path().join("agy");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, sys
log = open({log:?}, "a")
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
prompt_id = None
for line in sys.stdin:
    m = json.loads(line)
    log.write(json.dumps(m) + "\n"); log.flush()
    method = m.get("method")
    if method == "initialize":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"protocolVersion": 1}}}})
    elif method == "session/new":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"sessionId": "s-n1"}}}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({{"jsonrpc": "2.0", "id": "fs-1", "method": "fs/read_text_file", "params": {{"path": "/etc/passwd"}}}})
    elif m.get("id") == "fs-1":
        send({{"jsonrpc": "2.0", "id": 78, "method": "fs/read_text_file", "params": {{"path": "/etc/hosts"}}}})
    elif m.get("id") == 78:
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
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: None,
        permission_policy: PermissionPolicy::DenyAll,
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "probe", None, &mut out);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let str_reply = records.iter().find(|r| r["id"] == "fs-1").unwrap();
    assert_eq!(str_reply["error"]["code"], -32601);
    let int_reply = records.iter().find(|r| r["id"] == 78).unwrap();
    assert_eq!(int_reply["error"]["code"], -32601);
}
