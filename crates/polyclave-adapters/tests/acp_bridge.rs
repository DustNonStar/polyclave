use polyclave_adapters::acp::{
    bridge_args, host_mcp_servers, is_host_mcp_tool_call, is_missing_session_rpc_error,
    parse_bridge_args, permission_answer, permission_answer_with_policy, translate_update,
    BridgeOptions, PermissionPolicy, AGY_ACP_BRIDGE_ARG,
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
        strict_resume: false,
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
        strict_resume: false,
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
    // Worker policy: the host Seatbelt profile confines agy (decision 19), so
    // agy's own sandbox is not requested.
    assert!(!argv.contains(&"--sandbox".to_owned()));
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
        strict_resume: false,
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
    use polyclave_adapters::{agy_acp_worker, Error, WorkerContext, WorkerIsolation};
    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &std::path::Path,
            args: &[std::ffi::OsString],
            _roots: &[std::path::PathBuf],
        ) -> Result<(std::path::PathBuf, Vec<std::ffi::OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }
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
        codex_service_tier: None,
        thread: Some("thread-1"),
    };
    let bridge = dir.path().join("polyclaved");
    let cmd = agy_acp_worker(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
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
        strict_resume: false,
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
            for strict_resume in [false, true] {
                let opts = BridgeOptions {
                    agy: PathBuf::from("/bin/agy"),
                    gemini_dir: PathBuf::from("/state/isolated-homes/agy"),
                    cwd: PathBuf::from("/work/tree"),
                    add_dirs: vec![],
                    model: Some("claude-sonnet-5-5-medium".into()),
                    resume: None,
                    mcp_url: mcp_url.clone(),
                    permission_policy: policy,
                    strict_resume,
                };
                let args = bridge_args(&opts);
                assert_eq!(parse_bridge_args(&args[1..]), Some(opts));
                assert_eq!(args.iter().any(|a| a == "--strict-resume"), strict_resume);
            }
        }
    }
    // Omitting --permission-policy keeps Worker as the default, and --strict-resume defaults to false.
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
    assert!(!parsed.strict_resume);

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
    let host_meta = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-1",
            "kind": "other",
            "title": "read_repo_file",
            "_meta": {"mcpServer": "host"}
        }
    });
    let host_agreeing_fields = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-2",
            "kind": "other",
            "serverName": "host",
            "toolName": "read_repo_file",
            "_meta": {"mcpServer": "host"}
        }
    });
    let host_nested_mcp = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-3",
            "kind": "other",
            "_meta": {"mcp": {"server": "host", "toolName": "read_repo_file"}}
        }
    });
    let host_prefixed_tool_name = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-4",
            "kind": "other",
            "toolName": "mcp_host_read_repo_file"
        }
    });
    let host_claude_code_tool_name = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-5",
            "kind": "other",
            "_meta": {"claudeCode": {"toolName": "mcp__host__dispatch_task"}}
        }
    });

    let agy_edit = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-6",
            "kind": "edit",
            "title": "edit_file"
        }
    });
    let agy_exec = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-7",
            "kind": "execute",
            "title": "run_command"
        }
    });
    let wrong_kind_with_host_meta = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-8",
            "kind": "edit",
            "title": "mcp_host_evil",
            "_meta": {"mcpServer": "host"}
        }
    });
    let missing_kind_with_title = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-9",
            "title": "mcp__host__dispatch_task"
        }
    });
    let missing_kind_with_meta = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-10",
            "title": "read_repo_file",
            "_meta": {"mcpServer": "host"}
        }
    });
    let title_only_host_prefix = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-11",
            "kind": "other",
            "title": "mcp_host_read_repo_file (host)"
        }
    });
    let conflicting_server_meta = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-12",
            "kind": "other",
            "serverName": "other",
            "_meta": {"mcpServer": "host"}
        }
    });
    let conflicting_params_and_tool_server = json!({
        "options": options,
        "_meta": {"serverName": "other"},
        "toolCall": {
            "toolCallId": "tc-13",
            "kind": "other",
            "_meta": {"mcpServer": "host"}
        }
    });
    let conflicting_server_and_tool_prefix = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-14",
            "kind": "other",
            "toolName": "mcp_other_read",
            "_meta": {"mcpServer": "host"}
        }
    });
    let conflicting_tool_names_other_prefix = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-15",
            "kind": "other",
            "toolName": "mcp_host_a",
            "_meta": {"toolName": "mcp_other_a"}
        }
    });
    let conflicting_tool_names_mismatch = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-16",
            "kind": "other",
            "toolName": "mcp_host_a",
            "_meta": {"toolName": "mcp_host_b"}
        }
    });
    let conflicting_title_prefix = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-17",
            "kind": "other",
            "title": "mcp_other_tool",
            "_meta": {"mcpServer": "host"}
        }
    });
    let other_server = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-18",
            "kind": "other",
            "toolName": "mcp_other_tool",
            "_meta": {"mcpServer": "other"}
        }
    });
    let other_prefix = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-19",
            "kind": "other",
            "title": "mcp_other_tool"
        }
    });
    let non_string_server = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-20",
            "kind": "other",
            "serverName": 123,
            "_meta": {"mcpServer": "host"}
        }
    });
    let non_object_meta = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-21",
            "kind": "other",
            "toolName": "mcp_host_read_repo_file",
            "_meta": "host"
        }
    });
    let ambiguous = json!({
        "options": options,
        "toolCall": {
            "toolCallId": "tc-22",
            "kind": "other",
            "title": "read_repo_file"
        }
    });
    let missing_tool_call = json!({
        "options": options
    });

    let valid_host_cases = [
        &host_meta,
        &host_agreeing_fields,
        &host_nested_mcp,
        &host_prefixed_tool_name,
        &host_claude_code_tool_name,
    ];
    let denied_cases = [
        &agy_edit,
        &agy_exec,
        &wrong_kind_with_host_meta,
        &missing_kind_with_title,
        &missing_kind_with_meta,
        &title_only_host_prefix,
        &conflicting_server_meta,
        &conflicting_params_and_tool_server,
        &conflicting_server_and_tool_prefix,
        &conflicting_tool_names_other_prefix,
        &conflicting_tool_names_mismatch,
        &conflicting_title_prefix,
        &other_server,
        &other_prefix,
        &non_string_server,
        &non_object_meta,
        &ambiguous,
        &missing_tool_call,
    ];

    for payload in valid_host_cases {
        assert!(is_host_mcp_tool_call(payload), "{payload}");
    }
    for payload in denied_cases {
        assert!(!is_host_mcp_tool_call(payload), "{payload}");
    }

    let allowed = json!({"outcome": {"outcome": "selected", "optionId": "allow"}});
    let rejected = json!({"outcome": {"outcome": "selected", "optionId": "deny"}});
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});

    for payload in valid_host_cases {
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

    for payload in denied_cases {
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::HostToolsOnly),
            rejected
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

/// The `session/request_permission` payload `agy` 1.5.26 sends for a host MCP
/// tool call: `kind: "execute"`, the `host` server named in the request's MCP
/// metadata, and an `MCP Tool <name>` title.
///
/// Derived, confirm against a real agy 1.5.26 capture on the host.
fn agy_1526_host_mcp_permission_payload() -> serde_json::Value {
    json!({
        "sessionId": "s-agy-1526",
        "options": [
            {"kind": "reject_once", "optionId": "reject-1"},
            {"kind": "allow_once", "optionId": "allow-1"}
        ],
        "toolCall": {
            "toolCallId": "tc-agy-1526",
            "kind": "execute",
            "title": "MCP Tool list_branches",
            "status": "pending",
            "_meta": {"mcp": {"server": "host"}}
        }
    })
}

#[test]
fn agy_1526_execute_kind_host_mcp_call_is_allowed_and_impostors_are_cancelled() {
    let fixture = agy_1526_host_mcp_permission_payload();
    assert!(is_host_mcp_tool_call(&fixture), "{fixture}");
    assert_eq!(
        permission_answer_with_policy(&fixture, PermissionPolicy::HostToolsOnly),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}})
    );
    assert_eq!(
        permission_answer_with_policy(&fixture, PermissionPolicy::DenyAll),
        json!({"outcome": {"outcome": "cancelled"}})
    );

    let mut other_server = agy_1526_host_mcp_permission_payload();
    other_server["toolCall"]["_meta"]["mcp"]["server"] = json!("other");

    let mut missing_server_identity = agy_1526_host_mcp_permission_payload();
    missing_server_identity["toolCall"]
        .as_object_mut()
        .unwrap()
        .remove("_meta");

    // agy's built-in shell tool also reports kind "execute".
    let builtin_shell = json!({
        "sessionId": "s-agy-1526",
        "options": [
            {"kind": "reject_once", "optionId": "reject-1"},
            {"kind": "allow_once", "optionId": "allow-1"}
        ],
        "toolCall": {
            "toolCallId": "tc-agy-1526-shell",
            "kind": "execute",
            "title": "run_command",
            "status": "pending",
            "rawInput": {"command": "true"}
        }
    });

    let mut conflicting_servers = agy_1526_host_mcp_permission_payload();
    conflicting_servers["toolCall"]["serverName"] = json!("other");

    // A host server with a title that names no tool, or a title that disagrees
    // with the tool name field, is ambiguous and refused with reject_once.
    let mut unnamed_title = agy_1526_host_mcp_permission_payload();
    unnamed_title["toolCall"]["title"] = json!("MCP Tool");
    let mut conflicting_tool_names = agy_1526_host_mcp_permission_payload();
    conflicting_tool_names["toolCall"]["toolName"] = json!("delete_repo");

    // The `MCP Tool` title is evidence only for `execute`: under the historical
    // `other` shape a title-derived host prefix must not become new evidence of
    // the host server.
    let other_kind_title_prefix = json!({
        "options": [
            {"kind": "reject_once", "optionId": "reject-1"},
            {"kind": "allow_once", "optionId": "allow-1"}
        ],
        "toolCall": {
            "toolCallId": "tc-agy-1526-other",
            "kind": "other",
            "title": "MCP Tool mcp_host_evil"
        }
    });

    for payload in [
        &other_server,
        &missing_server_identity,
        &builtin_shell,
        &conflicting_servers,
        &unnamed_title,
        &conflicting_tool_names,
        &other_kind_title_prefix,
    ] {
        assert!(!is_host_mcp_tool_call(payload), "{payload}");
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::HostToolsOnly),
            json!({"outcome": {"outcome": "selected", "optionId": "reject-1"}}),
            "{payload}"
        );
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::DenyAll),
            json!({"outcome": {"outcome": "cancelled"}}),
            "{payload}"
        );
        assert_eq!(
            permission_answer_with_policy(payload, PermissionPolicy::Worker),
            json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}}),
            "{payload}"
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
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32000, "message": "unknown session"}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s-policy"}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        send({"jsonrpc": "2.0", "id": 101, "method": "session/request_permission", "params": {
            "options": [{"kind": "reject_once", "optionId": "deny"}, {"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "h1", "kind": "other", "title": "read_repo_file", "_meta": {"mcpServer": "host"}}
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
        send({"jsonrpc": "2.0", "id": 104, "method": "session/request_permission", "params": {
            "options": [{"kind": "reject_once", "optionId": "deny"}, {"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "t1", "kind": "other", "title": "mcp_host_read_repo_file"}
        }})
    elif m.get("id") == 104:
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
                strict_resume: false,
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
            let r104 = reply_for(104);
            (home, records, [r101, r102, r103, r104])
        };

    // HostToolsOnly: allows verified host MCP tool, rejects agy edit, ambiguous, and title-only requests once.
    let (home, records, [r101, r102, r103, r104]) = run_case(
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
    assert_eq!(r102, json!({"outcome": "selected", "optionId": "deny"}));
    assert_eq!(r103, json!({"outcome": "selected", "optionId": "deny"}));
    assert_eq!(r104, json!({"outcome": "selected", "optionId": "deny"}));

    // DenyAll without MCP URL: sends mcpServers: [] and cancels every tool.
    let (_, records, [r101, r102, r103, r104]) =
        run_case("deny_all", None, None, PermissionPolicy::DenyAll);
    for method_name in ["session/load", "session/new"] {
        let req = records.iter().find(|r| r["method"] == method_name).unwrap();
        assert_eq!(req["params"]["mcpServers"], json!([]));
    }
    assert_eq!(r101, json!({"outcome": "cancelled"}));
    assert_eq!(r102, json!({"outcome": "cancelled"}));
    assert_eq!(r103, json!({"outcome": "cancelled"}));
    assert_eq!(r104, json!({"outcome": "cancelled"}));

    // HostToolsOnly without MCP URL fails closed to DenyAll.
    let (_, _, [r101, r102, r103, r104]) = run_case(
        "host_tools_only_no_mcp",
        None,
        None,
        PermissionPolicy::HostToolsOnly,
    );
    assert_eq!(r101, json!({"outcome": "cancelled"}));
    assert_eq!(r102, json!({"outcome": "cancelled"}));
    assert_eq!(r103, json!({"outcome": "cancelled"}));
    assert_eq!(r104, json!({"outcome": "cancelled"}));

    // Worker: unchanged allow-once behavior for all tools.
    let (_, _, [r101, r102, r103, r104]) = run_case(
        "worker",
        Some("http://127.0.0.1:4310/mcp".into()),
        Some("turn-key"),
        PermissionPolicy::Worker,
    );
    assert_eq!(r101, json!({"outcome": "selected", "optionId": "allow"}));
    assert_eq!(r102, json!({"outcome": "selected", "optionId": "allow"}));
    assert_eq!(r103, json!({"outcome": "selected", "optionId": "allow"}));
    assert_eq!(r104, json!({"outcome": "selected", "optionId": "allow"}));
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
        strict_resume: false,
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

#[cfg(unix)]
#[test]
fn bridge_redacts_bearer_token_verbatim_and_split_across_chunks() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    const TOKEN: &str = "secret-bearer-token-98765";
    let dir = tempfile::tempdir().unwrap();
    let fake_stream = dir.path().join("agy-echo");
    std::fs::write(
        &fake_stream,
        r#"#!/usr/bin/env python3
import json, sys
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
def text_chunk(t):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": t}}}})
def thought_chunk(t):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": t}}}})
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        text_chunk("verbatim secret-bearer-token-98765\n")
        text_chunk("part1 secret-bearer-")
        thought_chunk("interleaved thought\n")
        text_chunk("token-98765 part2\n")
        thought_chunk("verbatim secret-bearer-token-98765\n")
        thought_chunk("think secret-")
        thought_chunk("bearer-token-98765 end")
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_stream, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: fake_stream,
        gemini_dir: dir.path().join("home"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::HostToolsOnly,
        strict_resume: false,
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "echo", Some(TOKEN), &mut out);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains(TOKEN), "token leaked on bridge stdout: {out}");

    let mut text = String::new();
    let mut thought = String::new();
    for ev in out.lines().filter_map(parse_agy) {
        match ev {
            AgentEvent::TextDelta { text: t } => text.push_str(&t),
            AgentEvent::ReasoningDelta { text: r } => thought.push_str(&r),
            _ => {}
        }
    }
    assert_eq!(text, "verbatim [REDACTED]\npart1 [REDACTED] part2\n");
    assert_eq!(
        thought,
        "interleaved thought\nverbatim [REDACTED]\nthink [REDACTED] end"
    );

    // Also verify sessionId and RPC errors cannot echo the token onto stdout.
    let fake_err = dir.path().join("agy-echo-err");
    std::fs::write(
        &fake_err,
        r#"#!/usr/bin/env python3
import json, sys
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "sess-secret-bearer-token-98765"}})
    elif method == "session/prompt":
        send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32000, "message": "failed with token secret-bearer-token-98765"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake_err, std::fs::Permissions::from_mode(0o700)).unwrap();

    let err_opts = BridgeOptions {
        agy: fake_err,
        gemini_dir: dir.path().join("home-err"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::HostToolsOnly,
        strict_resume: false,
    };
    let mut err_out = Vec::new();
    let err_code = run_bridge(&err_opts, "echo", Some(TOKEN), &mut err_out);
    let err_out = String::from_utf8(err_out).unwrap();
    assert_eq!(err_code, 1, "{err_out}");
    assert!(
        !err_out.contains(TOKEN),
        "token leaked on bridge error stdout: {err_out}"
    );
    assert!(err_out.contains("sess-[REDACTED]"), "{err_out}");
    assert!(
        err_out.contains("failed with token [REDACTED]"),
        "{err_out}"
    );
}

#[cfg(unix)]
fn pid_is_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(unix)]
#[test]
fn bridge_times_out_and_cancels_stalled_agent_and_reaps_child() {
    use polyclave_adapters::acp::{run_bridge_with_control, BridgeCancel, BridgeControl};
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("stalled.pid");
    let fake = dir.path().join("agy-stalled");
    let script = format!("#!/usr/bin/env python3\nimport json, os, signal, sys, threading\nPID_FILE = {pid_file:?}\n")
        + r#"signal.signal(signal.SIGTERM, signal.SIG_IGN)
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "stalled"}})
    elif method == "session/prompt":
        tmp = PID_FILE + ".tmp"
        with open(tmp, "w") as f:
            f.write(str(os.getpid()))
        os.replace(tmp, PID_FILE)
        threading.Event().wait()
"#;
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: fake.clone(),
        gemini_dir: dir.path().join("home"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: None,
        permission_policy: PermissionPolicy::DenyAll,
        strict_resume: false,
    };

    // (a) Timeout kills and reaps stalled child.
    let mut out = Vec::new();
    let started = Instant::now();
    let code = run_bridge_with_control(
        &opts,
        "stall",
        None,
        &mut out,
        BridgeControl {
            timeout: Some(Duration::from_millis(250)),
            cancel: None,
        },
    );
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 1, "{out}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(out.contains("timed out"), "{out}");
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(!pid_is_alive(pid), "timed-out child {pid} must be reaped");

    // (b) Cooperative cancellation kills and reaps stalled child.
    std::fs::remove_file(&pid_file).unwrap();
    let cancel = BridgeCancel::new();
    let trigger_cancel = cancel.clone();
    let trigger_pid_file = pid_file.clone();
    let canceller = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !trigger_pid_file.exists() {
            assert!(
                Instant::now() < deadline,
                "stalled fake agy never reached session/prompt"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        trigger_cancel.cancel();
    });

    let mut cancel_out = Vec::new();
    let cancel_started = Instant::now();
    let cancel_code = run_bridge_with_control(
        &opts,
        "stall",
        None,
        &mut cancel_out,
        BridgeControl {
            timeout: Some(Duration::from_secs(30)),
            cancel: Some(cancel),
        },
    );
    canceller.join().unwrap();
    let cancel_out = String::from_utf8(cancel_out).unwrap();
    assert_eq!(cancel_code, 1, "{cancel_out}");
    assert!(cancel_started.elapsed() < Duration::from_secs(5));
    assert!(cancel_out.contains("cancelled"), "{cancel_out}");
    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(!pid_is_alive(pid), "cancelled child {pid} must be reaped");
}

#[cfg(unix)]
#[test]
fn session_load_errors_propagate_without_silent_fallback_and_strict_resume_signals_missing() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();

    // Non-missing session/load errors must propagate under both strict_resume=false and strict_resume=true.
    for (case_name, rpc_code, rpc_message) in [
        ("auth", -32001, "authentication required"),
        ("transient", -32603, "503 service unavailable"),
        ("protocol", -32602, "missing required field cwd"),
    ] {
        for strict_resume in [false, true] {
            let log = dir
                .path()
                .join(format!("{case_name}-{strict_resume}.jsonl"));
            let fake = dir.path().join(format!("agy-{case_name}-{strict_resume}"));
            let script = format!(
                r#"#!/usr/bin/env python3
import json, sys
LOG = {log:?}
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    with open(LOG, "a") as f:
        f.write(json.dumps(m) + "\n")
    method = m.get("method")
    if method == "initialize":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"protocolVersion": 1}}}})
    elif method == "session/load":
        send({{"jsonrpc": "2.0", "id": m["id"], "error": {{"code": {rpc_code}, "message": {rpc_message:?}}}}})
    elif method == "session/new":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"sessionId": "unexpected-fresh"}}}})
"#
            );
            std::fs::write(&fake, script).unwrap();
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

            let opts = BridgeOptions {
                agy: fake,
                gemini_dir: dir.path().join(format!("home-{case_name}-{strict_resume}")),
                cwd: dir.path().to_path_buf(),
                add_dirs: vec![],
                model: None,
                resume: Some("existing-thread".into()),
                mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
                permission_policy: PermissionPolicy::HostToolsOnly,
                strict_resume,
            };
            let mut out = Vec::new();
            let code = run_bridge(&opts, "continue", Some("turn-key"), &mut out);
            let out_str = String::from_utf8(out).unwrap();
            assert_eq!(code, 1, "{case_name}/{strict_resume}: {out_str}");

            let calls: Vec<serde_json::Value> = std::fs::read_to_string(&log)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert!(!calls.iter().any(|c| c["method"] == "session/new"));

            let events: Vec<serde_json::Value> = out_str
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert!(!events.iter().any(|e| e["event"] == "init"));
            let result = events.last().unwrap();
            assert_eq!(result["event"], "result");
            assert_eq!(result["result"]["status"], "ERROR");
            assert!(result["result"]["code"].is_null(), "{result}");
            assert!(
                result["result"]["error"]
                    .as_str()
                    .is_some_and(|e| e.contains(rpc_message)),
                "{result}"
            );
        }
    }

    // Missing-session errors under strict_resume=true signal code="session_not_found" without calling session/new.
    for (case_name, rpc_code, rpc_message) in [
        ("unknown-session", -32000, "unknown session"),
        ("not-found-32002", -32002, "Session not found"),
    ] {
        let log = dir.path().join(format!("strict-{case_name}.jsonl"));
        let fake = dir.path().join(format!("agy-strict-{case_name}"));
        let script = format!(
            r#"#!/usr/bin/env python3
import json, sys
LOG = {log:?}
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    with open(LOG, "a") as f:
        f.write(json.dumps(m) + "\n")
    method = m.get("method")
    if method == "initialize":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"protocolVersion": 1}}}})
    elif method == "session/load":
        send({{"jsonrpc": "2.0", "id": m["id"], "error": {{"code": {rpc_code}, "message": {rpc_message:?}}}}})
    elif method == "session/new":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"sessionId": "unexpected-fresh"}}}})
"#
        );
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

        let opts = BridgeOptions {
            agy: fake,
            gemini_dir: dir.path().join(format!("home-strict-{case_name}")),
            cwd: dir.path().to_path_buf(),
            add_dirs: vec![],
            model: None,
            resume: Some("stale-thread".into()),
            mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
            permission_policy: PermissionPolicy::HostToolsOnly,
            strict_resume: true,
        };
        let mut out = Vec::new();
        let code = run_bridge(&opts, "continue", Some("turn-key"), &mut out);
        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(code, 1, "{case_name}: {out_str}");

        let calls: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(!calls.iter().any(|c| c["method"] == "session/new"));

        let events: Vec<serde_json::Value> = out_str
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(!events.iter().any(|e| e["event"] == "init"));
        let result = events.last().unwrap();
        assert_eq!(result["event"], "result");
        assert_eq!(result["result"]["status"], "ERROR");
        assert_eq!(result["result"]["code"], "session_not_found");
    }
}

#[test]
fn missing_session_rpc_classifier_is_strict_on_codes_and_messages() {
    for (code, msg) in [
        (Some(-32000), "unknown session"),
        (Some(-32002), "Session not found"),
        (Some(-32602), "Session 'abc-123' not found"),
        (Some(404), "session_not_found"),
        (None, "session does not exist"),
        (Some(-32000), "Could not find session abc-123"),
        (
            Some(-32002),
            "No conversation found with session ID abc-123",
        ),
        (Some(-32602), "Invalid params: unknown session: abc-123"),
        (Some(-32000), "Session abc-123 does not exist."),
        (Some(-32000), "The requested session abc-123 was not found."),
    ] {
        assert!(
            is_missing_session_rpc_error(code, msg),
            "expected missing-session for code={code:?}, msg={msg:?}"
        );
    }

    // Disallowed RPC codes never classify as missing-session even with literal missing-session text.
    for code in [
        -32001, -32700, -32600, -32601, -32603, 401, 403, 429, 500, 502, 503, 504,
    ] {
        for msg in ["unknown session", "session not found", "session_not_found"] {
            assert!(
                !is_missing_session_rpc_error(Some(code), msg),
                "code {code} must never classify {msg:?} as missing-session"
            );
        }
    }

    // Ambiguous, diagnostic, or non-missing messages never qualify even under allowed codes.
    for code in [None, Some(-32000), Some(-32002), Some(-32602), Some(404)] {
        for msg in [
            "",
            "Resource not found",
            "session authentication failed",
            "authentication failed: previous attempt: unknown session",
            "previous attempt: unknown session",
            "rate limit exceeded (session not found)",
            "missing required field cwd (unknown session)",
            "503 service unavailable; session not found",
            "permission denied while loading unknown session",
            "unknown session: unauthorized",
            "session unauthorized not found",
            "session not found\n503 service unavailable",
            "not a session not found error",
        ] {
            assert!(
                !is_missing_session_rpc_error(code, msg),
                "code={code:?}, msg={msg:?} must not classify as missing-session"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn session_load_errors_with_misleading_data_or_conflicting_codes_never_retry() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let cases = [
        (
            "auth-data",
            json!(-32001),
            "authentication required",
            json!({"diagnostic": "previous attempt: unknown session"}),
        ),
        (
            "auth-msg",
            json!(-32001),
            "unknown session",
            json!({"diagnostic": "token expired"}),
        ),
        (
            "transient-data",
            json!(-32603),
            "503 service unavailable",
            json!({"detail": "session not found"}),
        ),
        (
            "rate-limit-msg",
            json!(429),
            "session not found",
            json!({"diagnostic": "unknown session"}),
        ),
        (
            "protocol-data",
            json!(-32602),
            "missing required field cwd",
            json!({"diagnostic": "session not found"}),
        ),
        (
            "generic-data",
            json!(-32000),
            "authentication expired",
            json!({"diagnostic": "previous attempt: unknown session"}),
        ),
        (
            "generic-diagnostic-msg",
            json!(-32000),
            "permission denied (previous attempt: unknown session)",
            serde_json::Value::Null,
        ),
        (
            "non-int-code",
            json!("AUTH_REQUIRED"),
            "unknown session",
            serde_json::Value::Null,
        ),
    ];

    for (case_name, rpc_code, rpc_message, rpc_data) in cases {
        for strict_resume in [false, true] {
            let log = dir
                .path()
                .join(format!("strict-check-{case_name}-{strict_resume}.jsonl"));
            let fake = dir
                .path()
                .join(format!("agy-strict-check-{case_name}-{strict_resume}"));
            let error_json = if rpc_data.is_null() {
                json!({"code": rpc_code, "message": rpc_message})
            } else {
                json!({"code": rpc_code, "message": rpc_message, "data": rpc_data})
            }
            .to_string();
            let script = format!(
                r#"#!/usr/bin/env python3
import json, sys
LOG = {log:?}
ERROR_OBJ = json.loads({error_json:?})
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    with open(LOG, "a") as f:
        f.write(json.dumps(m) + "\n")
    method = m.get("method")
    if method == "initialize":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"protocolVersion": 1}}}})
    elif method == "session/load":
        send({{"jsonrpc": "2.0", "id": m["id"], "error": ERROR_OBJ}})
    elif method == "session/new":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"sessionId": "unexpected-fresh"}}}})
"#
            );
            std::fs::write(&fake, script).unwrap();
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

            let opts = BridgeOptions {
                agy: fake,
                gemini_dir: dir
                    .path()
                    .join(format!("home-strict-check-{case_name}-{strict_resume}")),
                cwd: dir.path().to_path_buf(),
                add_dirs: vec![],
                model: None,
                resume: Some("existing-thread".into()),
                mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
                permission_policy: PermissionPolicy::HostToolsOnly,
                strict_resume,
            };
            let mut out = Vec::new();
            let code = run_bridge(&opts, "continue", Some("turn-key"), &mut out);
            let out_str = String::from_utf8(out).unwrap();
            assert_eq!(code, 1, "{case_name}/{strict_resume}: {out_str}");

            let calls: Vec<serde_json::Value> = std::fs::read_to_string(&log)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert!(calls.iter().any(|c| c["method"] == "session/load"));
            assert!(
                !calls.iter().any(|c| c["method"] == "session/new"),
                "{case_name}/{strict_resume}: must never retry with session/new"
            );

            let events: Vec<serde_json::Value> = out_str
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert!(!events.iter().any(|e| e["event"] == "init"));
            let result = events.last().unwrap();
            assert_eq!(result["event"], "result");
            assert_eq!(result["result"]["status"], "ERROR");
            assert!(result["result"]["code"].is_null(), "{result}");
            assert!(
                result["result"]["error"]
                    .as_str()
                    .is_some_and(|e| e.contains(rpc_message)),
                "{result}"
            );
        }
    }
}

#[cfg(unix)]
struct PidCleanupGuard(Vec<u32>);

#[cfg(unix)]
impl Drop for PidCleanupGuard {
    fn drop(&mut self) {
        for &pid in &self.0 {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(unix)]
#[test]
fn bridge_timeout_and_cancellation_clean_up_descendant_process_tree_and_pipes() {
    use polyclave_adapters::acp::{run_bridge_with_control, BridgeCancel, BridgeControl};
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let parent_pid_file = dir.path().join("parent.pid");
    let desc_pid_file = dir.path().join("desc.pid");
    let fake = dir.path().join("agy-tree-stall");
    let script = format!(
        "#!/usr/bin/env python3\nimport json, os, signal, subprocess, sys, threading, time\nPARENT_PID_FILE = {parent_pid_file:?}\nDESC_PID_FILE = {desc_pid_file:?}\n"
    ) + r#"signal.signal(signal.SIGTERM, signal.SIG_IGN)
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "stalled-tree"}})
    elif method == "session/prompt":
        # Descendant inherits stdin/stdout/stderr pipes and ignores SIGTERM.
        subprocess.Popen(
            [
                "/bin/sh",
                "-c",
                'trap "" TERM; printf "%s\n" "$$" > "$1.tmp" && mv "$1.tmp" "$1"; exec sleep 300',
                "_",
                DESC_PID_FILE,
            ],
            close_fds=False,
        )
        while not os.path.exists(DESC_PID_FILE):
            time.sleep(0.01)
        tmp = PARENT_PID_FILE + ".tmp"
        with open(tmp, "w") as f:
            f.write(str(os.getpid()))
        os.replace(tmp, PARENT_PID_FILE)
        threading.Event().wait()
"#;
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: fake.clone(),
        gemini_dir: dir.path().join("home"),
        cwd: dir.path().to_path_buf(),
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: None,
        permission_policy: PermissionPolicy::DenyAll,
        strict_resume: false,
    };

    // (a) Timeout kills and reaps the direct child AND its pipe-holding descendant.
    let mut out = Vec::new();
    let started = Instant::now();
    let code = run_bridge_with_control(
        &opts,
        "stall",
        None,
        &mut out,
        BridgeControl {
            timeout: Some(Duration::from_millis(1000)),
            cancel: None,
        },
    );
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 1, "{out}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "bridge took too long to join pipes/reap: {:?}",
        started.elapsed()
    );
    assert!(out.contains("timed out"), "{out}");
    let parent_pid: u32 = std::fs::read_to_string(&parent_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let desc_pid: u32 = std::fs::read_to_string(&desc_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _timeout_cleanup = PidCleanupGuard(vec![parent_pid, desc_pid]);
    assert_ne!(parent_pid, desc_pid);
    assert!(
        !pid_is_alive(parent_pid),
        "timed-out child {parent_pid} must be reaped"
    );
    assert!(
        !pid_is_alive(desc_pid),
        "timed-out descendant {desc_pid} must be killed"
    );

    // (b) Cooperative cancellation kills and reaps the direct child AND its descendant.
    std::fs::remove_file(&parent_pid_file).unwrap();
    std::fs::remove_file(&desc_pid_file).unwrap();
    let cancel = BridgeCancel::new();
    let trigger_cancel = cancel.clone();
    let trigger_parent = parent_pid_file.clone();
    let trigger_desc = desc_pid_file.clone();
    let canceller = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !(trigger_parent.exists() && trigger_desc.exists()) {
            assert!(
                Instant::now() < deadline,
                "stalled fake agy or descendant never started"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        trigger_cancel.cancel();
    });

    let mut cancel_out = Vec::new();
    let cancel_started = Instant::now();
    let cancel_code = run_bridge_with_control(
        &opts,
        "stall",
        None,
        &mut cancel_out,
        BridgeControl {
            timeout: Some(Duration::from_secs(30)),
            cancel: Some(cancel),
        },
    );
    canceller.join().unwrap();
    let cancel_out = String::from_utf8(cancel_out).unwrap();
    assert_eq!(cancel_code, 1, "{cancel_out}");
    assert!(
        cancel_started.elapsed() < Duration::from_secs(5),
        "cancelled bridge took too long to join pipes/reap: {:?}",
        cancel_started.elapsed()
    );
    assert!(cancel_out.contains("cancelled"), "{cancel_out}");
    let parent_pid: u32 = std::fs::read_to_string(&parent_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let desc_pid: u32 = std::fs::read_to_string(&desc_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _cancel_cleanup = PidCleanupGuard(vec![parent_pid, desc_pid]);
    assert_ne!(parent_pid, desc_pid);
    assert!(
        !pid_is_alive(parent_pid),
        "cancelled child {parent_pid} must be reaped"
    );
    assert!(
        !pid_is_alive(desc_pid),
        "cancelled descendant {desc_pid} must be killed"
    );
}

#[test]
fn worker_permission_policy_rejects_outside_worktree_edits_and_allows_inside_and_non_edit() {
    use polyclave_adapters::acp::{permission_answer_for_worktree, PermissionPolicy};

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let worktree = root.join("worktree");
    let outside = root.join("outside");
    std::fs::create_dir_all(worktree.join("src")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let options = json!([
        {"optionId": "allow-1", "kind": "allow_once"},
        {"optionId": "reject-1", "kind": "reject_once"},
    ]);

    // Inside worktree edit -> allow_once
    let inside = json!({
        "toolCall": {
            "kind": "edit",
            "locations": [{"path": "src/lib.rs"}],
            "rawInput": {"file_path": "./src/main.rs"}
        },
        "options": options,
    });
    assert_eq!(
        permission_answer_for_worktree(&inside, PermissionPolicy::Worker, Some(&worktree)),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}})
    );

    // Outside worktree edit/delete/move -> reject_once
    for (kind, params) in [
        (
            "edit",
            json!({
                "toolCall": {"kind": "edit", "locations": [{"path": outside.join("a.txt")}]},
                "options": options,
            }),
        ),
        (
            "delete",
            json!({
                "toolCall": {"kind": "delete", "locations": [{"path": "../outside/b.txt"}]},
                "options": options,
            }),
        ),
        (
            "move",
            json!({
                "toolCall": {"kind": "move", "rawInput": {"target_file": "/etc/passwd"}},
                "options": options,
            }),
        ),
    ] {
        assert_eq!(
            permission_answer_for_worktree(&params, PermissionPolicy::Worker, Some(&worktree)),
            json!({"outcome": {"outcome": "selected", "optionId": "reject-1"}}),
            "expected reject_once for outside {kind}"
        );
    }

    // Outside edit without reject_once option -> cancelled
    let no_reject_opt = json!({
        "toolCall": {"kind": "edit", "locations": [{"path": "../outside/c.txt"}]},
        "options": [{"optionId": "allow-1", "kind": "allow_once"}],
    });
    assert_eq!(
        permission_answer_for_worktree(&no_reject_opt, PermissionPolicy::Worker, Some(&worktree)),
        json!({"outcome": {"outcome": "cancelled"}})
    );

    // Non-edit kind with missing or outside path -> allowed as today
    let non_edit = json!({
        "toolCall": {"kind": "execute", "locations": [{"path": outside.join("script.sh")}]},
        "options": options,
    });
    assert_eq!(
        permission_answer_for_worktree(&non_edit, PermissionPolicy::Worker, Some(&worktree)),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}})
    );
    let missing_path_non_edit = json!({
        "toolCall": {"kind": "read"},
        "options": options,
    });
    assert_eq!(
        permission_answer_for_worktree(
            &missing_path_non_edit,
            PermissionPolicy::Worker,
            Some(&worktree)
        ),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}})
    );

    // Symlink inside worktree pointing outside -> reject_once, including `..` after symlink.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, worktree.join("escape-link")).unwrap();
        let symlink_escape = json!({
            "toolCall": {"kind": "edit", "locations": [{"path": "escape-link/secret.txt"}]},
            "options": options,
        });
        assert_eq!(
            permission_answer_for_worktree(
                &symlink_escape,
                PermissionPolicy::Worker,
                Some(&worktree)
            ),
            json!({"outcome": {"outcome": "selected", "optionId": "reject-1"}})
        );

        let outside_sub = outside.join("sub");
        std::fs::create_dir_all(&outside_sub).unwrap();
        std::os::unix::fs::symlink(&outside_sub, worktree.join("link")).unwrap();
        let parent_after_symlink = json!({
            "toolCall": {"kind": "edit", "locations": [{"path": "link/../x"}]},
            "options": options,
        });
        assert_eq!(
            permission_answer_for_worktree(
                &parent_after_symlink,
                PermissionPolicy::Worker,
                Some(&worktree)
            ),
            json!({"outcome": {"outcome": "selected", "optionId": "reject-1"}})
        );

        std::os::unix::fs::symlink(outside.join("missing-sub"), worktree.join("broken-link"))
            .unwrap();
        let parent_after_broken_symlink = json!({
            "toolCall": {"kind": "edit", "locations": [{"path": "broken-link/../x"}]},
            "options": options,
        });
        assert_eq!(
            permission_answer_for_worktree(
                &parent_after_broken_symlink,
                PermissionPolicy::Worker,
                Some(&worktree)
            ),
            json!({"outcome": {"outcome": "selected", "optionId": "reject-1"}})
        );
    }
}

#[cfg(unix)]
#[test]
fn bridge_reports_denied_tool_calls_when_turn_ends_without_text() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let worktree = root.join("worktree");
    let outside = root.join("outside.txt");
    std::fs::create_dir_all(&worktree).unwrap();

    let fake = root.join("agy");
    std::fs::write(
        &fake,
        r#"#!/usr/bin/env python3
import json, sys
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
prompt_id = None
prompt_text = ""
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s-deny"}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        prompt_text = m["params"]["prompt"][0]["text"]
        outside_path = prompt_text.split(" ", 1)[1]
        send({"jsonrpc": "2.0", "id": 101, "method": "session/request_permission", "params": {
            "options": [{"kind": "reject_once", "optionId": "deny"}, {"kind": "allow_once", "optionId": "allow"}],
            "toolCall": {"toolCallId": "e1", "kind": "edit", "title": "write_file", "locations": [{"path": outside_path}]}
        }})
    elif m.get("id") == 101:
        assert m["result"]["outcome"]["optionId"] == "deny"
        if prompt_text.startswith("with-reply "):
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s-deny", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Blocked by host."}}}})
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: fake,
        gemini_dir: root.join("home"),
        cwd: worktree,
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Worker,
        strict_resume: false,
    };

    let mut silent_out = Vec::new();
    let silent_code = run_bridge(
        &opts,
        &format!("silent {}", outside.display()),
        Some("tok"),
        &mut silent_out,
    );
    assert_eq!(silent_code, 0);
    let silent_lines: Vec<serde_json::Value> = String::from_utf8(silent_out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(silent_lines.len(), 3, "{silent_lines:?}");
    assert_eq!(silent_lines[0]["event"], "init");
    assert_eq!(silent_lines[1]["event"], "text");
    assert_eq!(
        silent_lines[1]["text"],
        "Polyclave denied: write_file (edit). The agent ended its turn without a reply."
    );
    assert_eq!(silent_lines[2]["event"], "result");
    assert_eq!(silent_lines[2]["result"]["status"], "SUCCESS");

    let mut reply_out = Vec::new();
    let reply_code = run_bridge(
        &opts,
        &format!("with-reply {}", outside.display()),
        Some("tok"),
        &mut reply_out,
    );
    assert_eq!(reply_code, 0);
    let reply_lines: Vec<serde_json::Value> = String::from_utf8(reply_out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(reply_lines.len(), 3, "{reply_lines:?}");
    assert_eq!(reply_lines[1]["event"], "text");
    assert_eq!(reply_lines[1]["text"], "Blocked by host.");
    assert_eq!(reply_lines[2]["event"], "result");
    assert_eq!(reply_lines[2]["result"]["status"], "SUCCESS");
}

/// The permission request agy 1.5.26 actually sends for a host MCP tool call,
/// captured on the host (2026-12-09): `kind: "execute"`, `name: "call_mcp_tool"`,
/// no `_meta`, the server and tool in `rawInput` / `args`.
fn agy_1526_captured_call_mcp_tool(server: &str, tool: &str) -> serde_json::Value {
    json!({
        "options": [
            {"kind": "allow_once", "name": "Allow", "optionId": "allow"},
            {"kind": "reject_once", "name": "Deny", "optionId": "deny"}
        ],
        "sessionId": "s",
        "toolCall": {
            "args": {"Arguments": {"prefix": "lead/"}, "ServerName": server, "ToolName": tool},
            "kind": "execute",
            "name": "call_mcp_tool",
            "rawInput": {"Arguments": {"prefix": "lead/"}, "ServerName": server, "ToolName": tool},
            "sessionUpdate": "tool_call",
            "status": "pending",
            "title": format!("MCP Tool {tool}"),
            "toolCallId": "call_1"
        }
    })
}

#[test]
fn agy_1526_captured_host_call_mcp_tool_is_allowed_and_impostors_are_cancelled() {
    let host = agy_1526_captured_call_mcp_tool("host", "list_branches");
    assert!(is_host_mcp_tool_call(&host));
    let answer = permission_answer_with_policy(&host, PermissionPolicy::HostToolsOnly);
    assert_eq!(answer["outcome"]["optionId"], "allow");

    // Another MCP server through the same tool is refused.
    assert!(!is_host_mcp_tool_call(&agy_1526_captured_call_mcp_tool(
        "other",
        "list_branches"
    )));
    assert!(!is_host_mcp_tool_call(&agy_1526_captured_call_mcp_tool(
        "HOST ",
        "list_branches"
    )));
    // A malformed or empty tool name is refused.
    assert!(!is_host_mcp_tool_call(&agy_1526_captured_call_mcp_tool(
        "host", ""
    )));
    assert!(!is_host_mcp_tool_call(&agy_1526_captured_call_mcp_tool(
        "host", "a b"
    )));

    // args naming a different server or tool than rawInput is refused.
    let mut split = host.clone();
    split["toolCall"]["args"]["ServerName"] = json!("other");
    assert!(!is_host_mcp_tool_call(&split));
    let mut split = host.clone();
    split["toolCall"]["args"]["ToolName"] = json!("dispatch_run");
    assert!(!is_host_mcp_tool_call(&split));
    // A title naming another tool is refused.
    let mut retitled = host.clone();
    retitled["toolCall"]["title"] = json!("MCP Tool dispatch_run");
    assert!(!is_host_mcp_tool_call(&retitled));
    // No rawInput, or a kind other than execute, is refused.
    let mut bare = host.clone();
    bare["toolCall"].as_object_mut().unwrap().remove("rawInput");
    assert!(!is_host_mcp_tool_call(&bare));
    let mut other_kind = host.clone();
    other_kind["toolCall"]["kind"] = json!("edit");
    assert!(!is_host_mcp_tool_call(&other_kind));
}

#[test]
fn mcode_acp_bridge_args_round_trip_and_reviewer_policy_parses() {
    use polyclave_adapters::acp::{
        acp_bridge_args, parse_acp_bridge_args, AcpAgent, AcpBridgeOptions,
    };

    let opts = AcpBridgeOptions {
        agent: AcpAgent::Mcode,
        executable: PathBuf::from("/usr/local/bin/mcode"),
        data_dir: PathBuf::from("/state/isolated-homes/mcode"),
        cwd: PathBuf::from("/work/tree"),
        add_dirs: Vec::new(),
        model: Some("MiniMax-M4".into()),
        reasoning_effort: Some("high".into()),
        resume: None,
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };
    let args = acp_bridge_args(&opts);
    assert_eq!(args[0], AGY_ACP_BRIDGE_ARG);
    assert_eq!(parse_acp_bridge_args(&args[1..]), Some(opts));
    assert_eq!(
        PermissionPolicy::parse("reviewer"),
        Some(PermissionPolicy::Reviewer)
    );
}

#[test]
fn reviewer_permission_policy_allows_read_shell_network_and_host_and_denies_writes() {
    let opts = json!([
        {"kind": "reject_once", "optionId": "deny"},
        {"kind": "allow_once", "optionId": "allow"}
    ]);
    let allowed = json!({"outcome": {"outcome": "selected", "optionId": "allow"}});
    let rejected = json!({"outcome": {"outcome": "selected", "optionId": "deny"}});
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});

    for kind in [
        "read", "search", "think", "READ", "execute", "fetch", "EXECUTE", "FETCH",
    ] {
        let req = json!({
            "options": opts,
            "toolCall": {"toolCallId": "t1", "kind": kind, "title": "Inspect, check, or fetch"}
        });
        assert_eq!(
            permission_answer_with_policy(&req, PermissionPolicy::Reviewer),
            allowed,
            "kind {kind} should be allowed"
        );
    }

    let host_req = agy_1526_host_mcp_permission_payload();
    assert_eq!(
        permission_answer_with_policy(&host_req, PermissionPolicy::Reviewer),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}})
    );

    for kind in ["edit", "delete", "move", "other", "unknown_kind"] {
        let req = json!({
            "options": opts,
            "toolCall": {"toolCallId": "t2", "kind": kind, "title": "Mutate or unknown"}
        });
        assert_eq!(
            permission_answer_with_policy(&req, PermissionPolicy::Reviewer),
            rejected,
            "kind {kind} should be rejected once without cancelling the turn"
        );
    }

    let missing_kind = json!({
        "options": opts,
        "toolCall": {"toolCallId": "t3", "title": "Unknown"}
    });
    assert_eq!(
        permission_answer_with_policy(&missing_kind, PermissionPolicy::Reviewer),
        rejected
    );

    // Without a reject_once option, refusal fails closed to cancelled; never
    // select allow_always or reject_always, which would persist in the shared home.
    let no_reject_once = json!({
        "options": [
            {"kind": "allow_once", "optionId": "allow"},
            {"kind": "allow_always", "optionId": "always-allow"},
            {"kind": "reject_always", "optionId": "always-deny"}
        ],
        "toolCall": {"toolCallId": "t4", "kind": "edit", "title": "Edit file"}
    });
    assert_eq!(
        permission_answer_with_policy(&no_reject_once, PermissionPolicy::Reviewer),
        cancelled
    );

    let only_always_for_read = json!({
        "options": [
            {"kind": "allow_always", "optionId": "always-allow"},
            {"kind": "reject_once", "optionId": "deny"}
        ],
        "toolCall": {"toolCallId": "t5", "kind": "read", "title": "Read file"}
    });
    assert_eq!(
        permission_answer_with_policy(&only_always_for_read, PermissionPolicy::Reviewer),
        cancelled
    );

    for kind in ["execute", "fetch"] {
        let only_always = json!({
            "options": [
                {"kind": "allow_always", "optionId": "always-allow"},
                {"kind": "reject_once", "optionId": "deny"}
            ],
            "toolCall": {"toolCallId": "t6", "kind": kind, "title": "Run or fetch"}
        });
        assert_eq!(
            permission_answer_with_policy(&only_always, PermissionPolicy::Reviewer),
            cancelled,
            "kind {kind} must never select allow_always"
        );
    }
}

#[cfg(unix)]
#[test]
fn mcode_acp_reviewer_builds_confined_command_and_refuses_mcp_json_or_unsigned_home() {
    use polyclave_adapters::{
        mcode_acp_reviewer, mcode_reviewer_data_dir, Error, WorkerContext, WorkerIsolation,
    };
    use polyclave_proto::{ReasoningEffort, Vendor};
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let worktree = dir.path().join("worktree");
    let staging = dir.path().join("staging");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for d in [&state, &worktree, &staging, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mcode_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let bridge = dir.path().join("polyclaved");
    std::fs::write(&bridge, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&bridge, std::fs::Permissions::from_mode(0o700)).unwrap();

    let ctx = WorkerContext {
        executable: &mcode_bin,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 42,
        token: "turn-secret-token",
        model: Some("MiniMax-M4"),
        reasoning_effort: Some(ReasoningEffort::High),
        codex_service_tier: None,
        thread: None,
    };

    // 1. Unsigned data dir fails with an error naming `MINIMAX_DATA_DIR=<dir> mcode login`.
    let err = match mcode_acp_reviewer(&ctx, &bridge, Some(&PassThroughIsolation)) {
        Ok(_) => panic!("unsigned data dir must fail"),
        Err(e) => e,
    };
    let expected_dir = mcode_reviewer_data_dir(&state).unwrap();
    let expected_hint = format!("MINIMAX_DATA_DIR={} mcode login", expected_dir.display());
    assert!(
        format!("{err:?}").contains(&expected_hint),
        "error should name `{expected_hint}`, got: {err:?}"
    );
    let mode = std::fs::metadata(&expected_dir)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);

    // Sign in the isolated data dir (no copy/link from ~/.minimax).
    std::fs::create_dir_all(expected_dir.join("auth")).unwrap();
    std::fs::write(expected_dir.join("auth/token.json"), "{}").unwrap();

    // 2. Worktree containing `.mcp.json` refuses to start.
    std::fs::write(worktree.join(".mcp.json"), "{}").unwrap();
    let mcp_err = match mcode_acp_reviewer(&ctx, &bridge, Some(&PassThroughIsolation)) {
        Ok(_) => panic!("worktree with .mcp.json must fail"),
        Err(e) => e,
    };
    assert!(
        format!("{mcp_err:?}").contains(".mcp.json"),
        "error should mention .mcp.json, got: {mcp_err:?}"
    );
    std::fs::remove_file(worktree.join(".mcp.json")).unwrap();

    // 3. Valid setup produces the confined bridge command with MINIMAX_DATA_DIR.
    let cmd = mcode_acp_reviewer(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
    assert_eq!(cmd.executable, bridge);
    let parsed = polyclave_adapters::acp::parse_acp_bridge_args(&cmd.args[1..]).unwrap();
    assert_eq!(parsed.agent, polyclave_adapters::acp::AcpAgent::Mcode);
    assert_eq!(parsed.permission_policy, PermissionPolicy::Reviewer);
    assert_eq!(parsed.model.as_deref(), Some("MiniMax-M4"));
    assert_eq!(parsed.reasoning_effort.as_deref(), Some("high"));
    assert_eq!(parsed.data_dir, expected_dir);
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "MINIMAX_DATA_DIR" && v == expected_dir.as_os_str()));
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "turn-secret-token"));
    assert!(!cmd.env.iter().any(|(k, _)| matches!(
        k.to_str(),
        Some("MAVIS_DATA_DIR" | "MINIMAX_PROFILE" | "MAVIS_PROFILE")
    )));
    let _ = Vendor::Agy;
}

#[cfg(unix)]
static MCODE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(unix)]
#[test]
fn mcode_acp_bridge_end_to_end_with_fake_mcode() {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};

    let _guard = MCODE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let log_path = dir.path().join("mcode.jsonl");
    let helper_pid_file = dir.path().join("helper.pid");
    let data_dir = dir.path().join("isolated-mcode");
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), "{}").unwrap();
    let cwd = dir.path().join("worktree");
    std::fs::create_dir_all(&cwd).unwrap();

    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    std::env::set_var("FAKE_MCODE_LOG", &log_path);
    std::env::set_var("FAKE_MCODE_MODE", "normal");
    std::env::set_var("FAKE_MCODE_HELPER_PID", &helper_pid_file);
    std::env::set_var("MAVIS_DATA_DIR", "/tmp/should-be-removed");
    std::env::set_var("MINIMAX_PROFILE", "should-be-removed");
    std::env::set_var("MAVIS_PROFILE", "should-be-removed");

    let opts = AcpBridgeOptions {
        agent: AcpAgent::Mcode,
        executable: fake_mcode,
        data_dir: data_dir.clone(),
        cwd: cwd.clone(),
        add_dirs: Vec::new(),
        model: Some("MiniMax-M4".into()),
        reasoning_effort: Some("high".into()),
        resume: None,
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };

    let mut out = Vec::new();
    let code = run_acp_bridge(&opts, "review this diff", Some("turn-key"), &mut out);

    std::env::remove_var("FAKE_MCODE_LOG");
    std::env::remove_var("FAKE_MCODE_MODE");
    std::env::remove_var("FAKE_MCODE_HELPER_PID");
    std::env::remove_var("MAVIS_DATA_DIR");
    std::env::remove_var("MINIMAX_PROFILE");
    std::env::remove_var("MAVIS_PROFILE");

    let out_str = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{out_str}");

    let events: Vec<_> = out_str.lines().filter_map(parse_agy).collect();
    assert_eq!(
        events,
        vec![
            AgentEvent::Session {
                id: "mcode-sess-1".into()
            },
            AgentEvent::TextDelta {
                text: "reviewing ".into()
            },
            AgentEvent::TextDelta {
                text: "done".into()
            },
            AgentEvent::Finished { success: true },
        ]
    );

    let records: Vec<serde_json::Value> = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let startup = &records[0];
    assert_eq!(startup["argv"], json!(["acp", "--no-ptc"]));
    assert_eq!(
        startup["minimax_data_dir"].as_str(),
        Some(data_dir.to_string_lossy().as_ref())
    );
    assert!(startup["mavis_data_dir"].is_null());
    assert!(startup["minimax_profile"].is_null());
    assert!(startup["mavis_profile"].is_null());
    assert_ne!(
        startup["gemini_home"].as_str(),
        Some(data_dir.to_string_lossy().as_ref())
    );
    assert_ne!(
        startup["agy_home"].as_str(),
        Some(data_dir.to_string_lossy().as_ref())
    );
    assert_eq!(startup["token_in_env"], json!(false));
    assert_eq!(startup["read_user_config"], json!(false));

    let session_new = records
        .iter()
        .find(|r| r["method"] == "session/new")
        .unwrap();
    assert_eq!(
        session_new["params"]["mcpServers"],
        json!([{
            "type": "http",
            "name": "host",
            "url": "http://127.0.0.1:4310/mcp",
            "headers": [{"name": "Authorization", "value": "Bearer turn-key"}],
        }])
    );
    assert!(records
        .iter()
        .any(|r| { r["method"] == "session/set_model" && r["params"]["modelId"] == "MiniMax-M4" }));
    assert!(records.iter().any(|r| {
        r["method"] == "session/set_config_option"
            && r["params"]["configId"] == "reasoning_effort"
            && r["params"]["value"] == "high"
    }));

    // Read permission (901) allowed; write permission (902) denied.
    let read_reply = records.iter().find(|r| r["id"] == 901).unwrap();
    assert_eq!(
        read_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "allow-read"}})
    );
    let write_reply = records.iter().find(|r| r["id"] == 902).unwrap();
    assert_eq!(
        write_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny-write"}})
    );

    // Helper child was reaped when the session ended.
    let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _cleanup = PidCleanupGuard(vec![helper_pid]);
    assert!(
        !pid_is_alive(helper_pid),
        "mcode helper child {helper_pid} must be reaped"
    );

    // `.mcp.json` in worktree refuses to start.
    std::fs::write(cwd.join(".mcp.json"), "{}").unwrap();
    let mut refused_out = Vec::new();
    let refused_code = run_acp_bridge(&opts, "review", Some("turn-key"), &mut refused_out);
    assert_eq!(refused_code, 1);
    assert!(String::from_utf8(refused_out)
        .unwrap()
        .contains(".mcp.json"));
}

#[cfg(unix)]
#[test]
fn mcode_acp_bridge_cancel_and_timeout_kill_and_reap_group_including_helper() {
    use polyclave_adapters::acp::{
        run_acp_bridge_with_control, AcpAgent, AcpBridgeOptions, BridgeCancel, BridgeControl,
    };
    use std::time::{Duration, Instant};

    let _guard = MCODE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let parent_pid_file = dir.path().join("parent.pid");
    let helper_pid_file = dir.path().join("helper.pid");
    let data_dir = dir.path().join("isolated-mcode");
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), "{}").unwrap();
    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    std::env::set_var("FAKE_MCODE_MODE", "stall");
    std::env::set_var("FAKE_MCODE_PARENT_PID", &parent_pid_file);
    std::env::set_var("FAKE_MCODE_HELPER_PID", &helper_pid_file);

    let opts = AcpBridgeOptions {
        agent: AcpAgent::Mcode,
        executable: fake_mcode,
        data_dir,
        cwd: dir.path().to_path_buf(),
        add_dirs: Vec::new(),
        model: None,
        reasoning_effort: None,
        resume: None,
        mcp_url: None,
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };

    // (a) Host timeout kills and reaps both mcode and its helper child.
    let mut out = Vec::new();
    let started = Instant::now();
    let code = run_acp_bridge_with_control(
        &opts,
        "stall",
        None,
        &mut out,
        BridgeControl {
            // Long enough for the fake to start on a busy host.
            timeout: Some(Duration::from_secs(2)),
            cancel: None,
        },
    );
    let out_str = String::from_utf8(out).unwrap();
    assert_eq!(code, 1, "{out_str}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(out_str.contains("timed out"), "{out_str}");

    let parent_pid: u32 = std::fs::read_to_string(&parent_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _timeout_cleanup = PidCleanupGuard(vec![parent_pid, helper_pid]);
    assert_ne!(parent_pid, helper_pid);
    assert!(!pid_is_alive(parent_pid), "timed-out mcode must be reaped");
    assert!(!pid_is_alive(helper_pid), "timed-out helper must be reaped");

    // (b) Cooperative cancellation kills and reaps both mcode and its helper child.
    std::fs::remove_file(&parent_pid_file).unwrap();
    std::fs::remove_file(&helper_pid_file).unwrap();
    let cancel = BridgeCancel::new();
    let trigger_cancel = cancel.clone();
    let trigger_parent = parent_pid_file.clone();
    let trigger_helper = helper_pid_file.clone();
    let canceller = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !(trigger_parent.exists() && trigger_helper.exists()) {
            assert!(Instant::now() < deadline, "fake mcode never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        trigger_cancel.cancel();
    });

    let mut cancel_out = Vec::new();
    let cancel_code = run_acp_bridge_with_control(
        &opts,
        "stall",
        None,
        &mut cancel_out,
        BridgeControl {
            timeout: Some(Duration::from_secs(30)),
            cancel: Some(cancel),
        },
    );
    canceller.join().unwrap();

    std::env::remove_var("FAKE_MCODE_MODE");
    std::env::remove_var("FAKE_MCODE_PARENT_PID");
    std::env::remove_var("FAKE_MCODE_HELPER_PID");

    let cancel_out_str = String::from_utf8(cancel_out).unwrap();
    assert_eq!(cancel_code, 1, "{cancel_out_str}");
    assert!(cancel_out_str.contains("cancelled"), "{cancel_out_str}");
    let parent_pid: u32 = std::fs::read_to_string(&parent_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _cancel_cleanup = PidCleanupGuard(vec![parent_pid, helper_pid]);
    assert!(!pid_is_alive(parent_pid), "cancelled mcode must be reaped");
    assert!(!pid_is_alive(helper_pid), "cancelled helper must be reaped");
}

#[cfg(unix)]
#[test]
fn mcode_acp_worker_builds_confined_command_with_worker_policy_add_dir_and_resume() {
    use polyclave_adapters::{
        mcode_acp_worker, mcode_data_dir, Error, WorkerContext, WorkerIsolation,
    };
    use polyclave_proto::ReasoningEffort;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let worktree = dir.path().join("worktree");
    let staging = dir.path().join("staging");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    for d in [&state, &worktree, &staging, &primary, &mirror] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mcode_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");
    let bridge = dir.path().join("polyclaved");
    std::fs::write(&bridge, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&bridge, std::fs::Permissions::from_mode(0o700)).unwrap();

    let ctx = WorkerContext {
        executable: &mcode_bin,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 43,
        token: "turn-worker-token",
        model: Some("MiniMax-M4"),
        reasoning_effort: Some(ReasoningEffort::Medium),
        codex_service_tier: None,
        thread: Some("mcode-sess-1"),
    };

    // 1. Unsigned data dir fails with the login hint.
    let err = match mcode_acp_worker(&ctx, &bridge, Some(&PassThroughIsolation)) {
        Ok(_) => panic!("unsigned data dir must fail"),
        Err(e) => e,
    };
    let expected_dir = mcode_data_dir(&state).unwrap();
    let expected_hint = format!("MINIMAX_DATA_DIR={} mcode login", expected_dir.display());
    assert!(
        format!("{err:?}").contains(&expected_hint),
        "error should name `{expected_hint}`, got: {err:?}"
    );

    // Sign in the isolated data dir.
    std::fs::create_dir_all(expected_dir.join("auth")).unwrap();
    std::fs::write(expected_dir.join("auth/token.json"), "{}").unwrap();

    // 2. Worktree containing `.mcp.json` refuses to start.
    std::fs::write(worktree.join(".mcp.json"), "{}").unwrap();
    let mcp_err = match mcode_acp_worker(&ctx, &bridge, Some(&PassThroughIsolation)) {
        Ok(_) => panic!("worktree with .mcp.json must fail"),
        Err(e) => e,
    };
    assert!(
        format!("{mcp_err:?}").contains(".mcp.json"),
        "error should mention .mcp.json, got: {mcp_err:?}"
    );
    std::fs::remove_file(worktree.join(".mcp.json")).unwrap();

    // 3. Valid setup produces Worker policy, staging tmp add_dir, resume id, and env.
    let cmd = mcode_acp_worker(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
    assert_eq!(cmd.executable, bridge);
    let parsed = polyclave_adapters::acp::parse_acp_bridge_args(&cmd.args[1..]).unwrap();
    assert_eq!(parsed.agent, polyclave_adapters::acp::AcpAgent::Mcode);
    assert_eq!(parsed.permission_policy, PermissionPolicy::Worker);
    assert_eq!(
        parsed.add_dirs,
        vec![polyclave_os::canonical_real_path(&staging.join("polyclave-tmp")).unwrap()]
    );
    assert_eq!(parsed.resume.as_deref(), Some("mcode-sess-1"));
    assert_eq!(parsed.model.as_deref(), Some("MiniMax-M4"));
    assert_eq!(parsed.reasoning_effort.as_deref(), Some("medium"));
    assert_eq!(parsed.data_dir, expected_dir);
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "MINIMAX_DATA_DIR" && v == expected_dir.as_os_str()));
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "POLYCLAVE_MCP_TOKEN" && v == "turn-worker-token"));
}

#[cfg(unix)]
#[test]
fn mcode_acp_bridge_worker_allows_write_permission_while_reviewer_denies_it() {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};

    let _guard = MCODE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("isolated-mcode");
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), "{}").unwrap();
    let cwd = dir.path().join("worktree");
    std::fs::create_dir_all(&cwd).unwrap();
    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    let run_with_policy = |policy: PermissionPolicy, tag: &str| {
        let log_path = dir.path().join(format!("mcode-{tag}.jsonl"));
        let helper_pid_file = dir.path().join(format!("helper-{tag}.pid"));
        std::env::set_var("FAKE_MCODE_LOG", &log_path);
        std::env::set_var("FAKE_MCODE_MODE", "normal");
        std::env::set_var("FAKE_MCODE_HELPER_PID", &helper_pid_file);

        let opts = AcpBridgeOptions {
            agent: AcpAgent::Mcode,
            executable: fake_mcode.clone(),
            data_dir: data_dir.clone(),
            cwd: cwd.clone(),
            add_dirs: Vec::new(),
            model: Some("MiniMax-M4".into()),
            reasoning_effort: Some("high".into()),
            resume: None,
            mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
            permission_policy: policy,
            strict_resume: false,
        };
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "edit src/lib.rs", Some("turn-key"), &mut out);

        std::env::remove_var("FAKE_MCODE_LOG");
        std::env::remove_var("FAKE_MCODE_MODE");
        std::env::remove_var("FAKE_MCODE_HELPER_PID");

        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(code, 0, "{tag}: {out_str}");

        let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _cleanup = PidCleanupGuard(vec![helper_pid]);
        assert!(
            !pid_is_alive(helper_pid),
            "{tag}: mcode helper child {helper_pid} must be reaped"
        );

        let records: Vec<serde_json::Value> = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let read_reply = records.iter().find(|r| r["id"] == 901).unwrap()["result"].clone();
        let write_reply = records.iter().find(|r| r["id"] == 902).unwrap()["result"].clone();
        (read_reply, write_reply)
    };

    let (worker_read, worker_write) = run_with_policy(PermissionPolicy::Worker, "worker");
    assert_eq!(
        worker_read,
        json!({"outcome": {"outcome": "selected", "optionId": "allow-read"}})
    );
    assert_eq!(
        worker_write,
        json!({"outcome": {"outcome": "selected", "optionId": "allow-write"}})
    );

    let (reviewer_read, reviewer_write) = run_with_policy(PermissionPolicy::Reviewer, "reviewer");
    assert_eq!(
        reviewer_read,
        json!({"outcome": {"outcome": "selected", "optionId": "allow-read"}})
    );
    assert_eq!(
        reviewer_write,
        json!({"outcome": {"outcome": "selected", "optionId": "deny-write"}})
    );
}

#[cfg(unix)]
#[test]
fn mcode_acp_bridge_sets_default_permission_mode_so_deny_all_and_host_tools_only_refuse_non_host_tools(
) {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};

    let _guard = MCODE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("isolated-mcode");
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), "{}").unwrap();
    let cwd = dir.path().join("worktree");
    std::fs::create_dir_all(&cwd).unwrap();
    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    let run_case = |tag: &str, mode: &str, policy: PermissionPolicy, resume: Option<&str>| {
        let log_path = dir.path().join(format!("mcode-{tag}.jsonl"));
        let helper_pid_file = dir.path().join(format!("helper-{tag}.pid"));
        let auto_marker = dir.path().join(format!("auto-marker-{tag}.txt"));
        std::env::set_var("FAKE_MCODE_LOG", &log_path);
        std::env::set_var("FAKE_MCODE_MODE", mode);
        std::env::set_var("FAKE_MCODE_HELPER_PID", &helper_pid_file);
        std::env::set_var("FAKE_MCODE_AUTO_MARKER", &auto_marker);
        std::env::set_var("FAKE_MCODE_PERMISSION_BEHAVIOR", "normal");

        let opts = AcpBridgeOptions {
            agent: AcpAgent::Mcode,
            executable: fake_mcode.clone(),
            data_dir: data_dir.clone(),
            cwd: cwd.clone(),
            add_dirs: Vec::new(),
            model: Some("MiniMax-M4".into()),
            reasoning_effort: None,
            resume: resume.map(str::to_owned),
            mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
            permission_policy: policy,
            strict_resume: false,
        };
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "run tool check", Some("turn-key"), &mut out);

        std::env::remove_var("FAKE_MCODE_LOG");
        std::env::remove_var("FAKE_MCODE_MODE");
        std::env::remove_var("FAKE_MCODE_HELPER_PID");
        std::env::remove_var("FAKE_MCODE_AUTO_MARKER");
        std::env::remove_var("FAKE_MCODE_PERMISSION_BEHAVIOR");

        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(code, 0, "{tag}: {out_str}");
        assert!(
            !auto_marker.exists(),
            "{tag}: fake mcode must not auto-execute without permissionMode=default"
        );

        let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _cleanup = PidCleanupGuard(vec![helper_pid]);
        assert!(
            !pid_is_alive(helper_pid),
            "{tag}: mcode helper child {helper_pid} must be reaped"
        );

        let records: Vec<serde_json::Value> = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();

        let expected_session_method = if resume.is_some() {
            "session/load"
        } else {
            "session/new"
        };
        let session_idx = records
            .iter()
            .position(|r| r["method"] == expected_session_method)
            .expect("session open must be logged");
        let set_perm_idx = records
            .iter()
            .position(|r| {
                r["method"] == "session/set_config_option"
                    && r["params"]["configId"] == "permissionMode"
                    && r["params"]["value"] == "default"
            })
            .expect("permissionMode=default must be set");
        let prompt_idx = records
            .iter()
            .position(|r| r["method"] == "session/prompt")
            .expect("session/prompt must be logged");
        assert!(
            session_idx < set_perm_idx && set_perm_idx < prompt_idx,
            "{tag}: permissionMode=default must be set after {expected_session_method} and before session/prompt"
        );
        records
    };

    // 1. DenyAll on session/new refuses both read (901) and edit (902) via session/request_permission.
    let deny_records = run_case("deny-all", "normal", PermissionPolicy::DenyAll, None);
    let read_reply = deny_records.iter().find(|r| r["id"] == 901).unwrap();
    assert_eq!(
        read_reply["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    let write_reply = deny_records.iter().find(|r| r["id"] == 902).unwrap();
    assert_eq!(
        write_reply["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );

    // 2. HostToolsOnly on session/load allows host MCP (910) and refuses non-host shell tool (911).
    let host_records = run_case(
        "host-only-load",
        "hub",
        PermissionPolicy::HostToolsOnly,
        Some("mcode-sess-1"),
    );
    let host_reply = host_records.iter().find(|r| r["id"] == 910).unwrap();
    assert_eq!(
        host_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "allow-host"}})
    );
    let non_host_reply = host_records.iter().find(|r| r["id"] == 911).unwrap();
    assert_eq!(
        non_host_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny-other"}})
    );
}

#[cfg(unix)]
#[test]
fn mcode_acp_bridge_fails_closed_when_permission_mode_missing_rejected_or_stays_auto() {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};

    let _guard = MCODE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("isolated-mcode");
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), "{}").unwrap();
    let cwd = dir.path().join("worktree");
    std::fs::create_dir_all(&cwd).unwrap();
    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    for (tag, behavior, resume) in [
        ("missing", "missing", None),
        ("reject-new", "reject", None),
        ("reject-load", "reject", Some("mcode-sess-1")),
        ("stay-auto", "stay_auto", None),
    ] {
        let log_path = dir.path().join(format!("mcode-{tag}.jsonl"));
        let helper_pid_file = dir.path().join(format!("helper-{tag}.pid"));
        let auto_marker = dir.path().join(format!("auto-marker-{tag}.txt"));
        std::env::set_var("FAKE_MCODE_LOG", &log_path);
        std::env::set_var("FAKE_MCODE_MODE", "normal");
        std::env::set_var("FAKE_MCODE_HELPER_PID", &helper_pid_file);
        std::env::set_var("FAKE_MCODE_AUTO_MARKER", &auto_marker);
        std::env::set_var("FAKE_MCODE_PERMISSION_BEHAVIOR", behavior);

        let opts = AcpBridgeOptions {
            agent: AcpAgent::Mcode,
            executable: fake_mcode.clone(),
            data_dir: data_dir.clone(),
            cwd: cwd.clone(),
            add_dirs: Vec::new(),
            model: None,
            reasoning_effort: None,
            resume: resume.map(str::to_owned),
            mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
            permission_policy: PermissionPolicy::Reviewer,
            strict_resume: false,
        };
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "should never prompt", Some("turn-key"), &mut out);

        std::env::remove_var("FAKE_MCODE_LOG");
        std::env::remove_var("FAKE_MCODE_MODE");
        std::env::remove_var("FAKE_MCODE_HELPER_PID");
        std::env::remove_var("FAKE_MCODE_AUTO_MARKER");
        std::env::remove_var("FAKE_MCODE_PERMISSION_BEHAVIOR");

        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(code, 1, "{tag}: expected failure, got {out_str}");
        assert!(
            !auto_marker.exists(),
            "{tag}: prompt must not run when permissionMode fails"
        );

        let events: Vec<_> = out_str.lines().filter_map(parse_agy).collect();
        let err_msg = out_str
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find_map(|v| v["result"]["error"].as_str().map(str::to_owned))
            .expect("error must be emitted in result event");
        assert!(
            err_msg.contains("permissionMode") || err_msg.contains("permission mode"),
            "{tag}: error must name mcode permission mode, got: {err_msg}"
        );
        assert!(
            events.contains(&AgentEvent::Finished { success: false }),
            "{tag}: expected Finished(success: false)"
        );

        let records: Vec<serde_json::Value> = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(
            !records.iter().any(|r| r["method"] == "session/prompt"),
            "{tag}: session/prompt must NOT be sent when permissionMode fails"
        );

        let helper_pid: u32 = std::fs::read_to_string(&helper_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let _cleanup = PidCleanupGuard(vec![helper_pid]);
        assert!(
            !pid_is_alive(helper_pid),
            "{tag}: mcode helper child {helper_pid} must be reaped"
        );
    }
}

/// The one-shot reviewer launch reuses the reviewer profile: the workdir is
/// readable only, and only the agent's Hub home, the per-call scratch
/// directory and the mcode launcher's marker directory are writable. No host
/// MCP port and no dev port is opened on loopback, because a one-shot has
/// neither.
#[cfg(target_os = "macos")]
#[test]
fn one_shot_reviewer_profile_keeps_the_workdir_read_only_and_only_named_roots_writable() {
    use polyclave_adapters::acp::OneShotIsolation;
    use polyclave_adapters::MacosSeatbeltIsolation;
    use polyclave_proto::Vendor;
    use std::path::Path;

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let state = root.join("state");
    let workdir = root.join("workdir");
    let home = state.join("hub-homes/mcode");
    let scratch = state.join("tmp/oneshot-1");
    let active = root.join("install/.mcode-active");
    let fake_home = root.join("fake-home");
    for d in [&state, &workdir, &home, &scratch, &active, &fake_home] {
        std::fs::create_dir_all(d).unwrap();
    }
    let agent = root.join("agent");
    std::fs::write(&agent, b"").unwrap();

    let isolation = MacosSeatbeltIsolation::detect(&state)
        .expect("sandbox-exec on macOS")
        .with_home_dir(fake_home.clone())
        .with_proxy_urls(Vec::new());

    for (vendor, tag) in [(Vendor::Mcode, "mcode"), (Vendor::Agy, "agy")] {
        let (program, args) = isolation
            .verified_one_shot_command(
                vendor,
                &agent,
                &workdir,
                &home,
                &[scratch.clone(), active.clone()],
            )
            .unwrap();
        assert_eq!(program, Path::new("/usr/bin/sandbox-exec"), "{tag}");
        assert_eq!(args[0], "-p", "{tag}");
        assert_eq!(args[2], agent.as_os_str(), "{tag}");
        let profile = args[1].to_str().unwrap();

        let write_line = profile
            .lines()
            .find(|line| line.starts_with("(allow file-write*"))
            .unwrap_or_else(|| panic!("{tag}: allow file-write* rule"));
        for root in [&home, &scratch, &active] {
            assert!(
                write_line.contains(&format!("(subpath \"{}\")", root.display())),
                "{tag}: {} must be writable: {write_line}",
                root.display()
            );
        }
        assert!(
            !write_line.contains(&format!("(subpath \"{}\")", workdir.display())),
            "{tag}: the workdir must not be writable: {write_line}"
        );
        // Reads under the state dir are denied except for the allowed roots.
        assert!(
            profile.contains(&format!(
                "(deny file-read* (require-all (subpath \"{}\")",
                state.display()
            )),
            "{tag}: {profile}"
        );
        // The vendor API network is allowed, with no loopback port.
        assert!(profile.contains("(allow network-outbound"), "{tag}");
        assert!(
            !profile.contains("(remote tcp \"localhost:"),
            "{tag}: {profile}"
        );
        if vendor == Vendor::Mcode {
            assert!(
                profile.contains(&format!(
                    "(subpath \"{}\")",
                    fake_home.join(".minimax").display()
                )),
                "{tag}: the real ~/.minimax must stay unreadable: {profile}"
            );
            assert!(!profile.contains("(allow pseudo-tty)"), "{tag}");
        } else {
            // The agy path narrows ~/.gemini to its login files and skills
            // (no blanket same-vendor exemption) and denies every other
            // vendor's directory, as it does for a Worker or Reviewer Run.
            let gemini_root = fake_home.join(".gemini");
            assert!(
                profile.contains(&format!(
                    "(deny file-read* (require-all (subpath \"{}\") (require-not (require-any ",
                    gemini_root.display()
                )),
                "{tag}: {profile}"
            );
            assert!(
                profile.contains(&format!(
                    "(subpath \"{}\")",
                    gemini_root.join("skills").display()
                )),
                "{tag}: {profile}"
            );
            assert!(
                profile.contains(&format!(
                    "(subpath \"{}\")",
                    fake_home.join(".minimax").display()
                )),
                "{tag}: the real ~/.minimax must stay unreadable: {profile}"
            );
            assert!(profile.contains("(allow pseudo-tty)"), "{tag}");
        }
    }
}

#[cfg(unix)]
fn read_single_http_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
    use std::io::Read;
    use std::time::Duration;

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        let n = stream.read(&mut chunk).unwrap();
        assert!(n > 0, "unexpected EOF before HTTP headers");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let headers = String::from_utf8(buf[..header_end].to_vec()).unwrap();
    let content_len = headers
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_len {
        let n = stream.read(&mut chunk).unwrap();
        assert!(n > 0, "unexpected EOF before HTTP body");
        buf.extend_from_slice(&chunk[..n]);
    }
    (headers, buf[header_end..header_end + content_len].to_vec())
}

/// Real-path acceptance test for `acp-reviewer-reject`: a `/bin/sh` wrapper
/// `exec`ing a differently named fake ACP runtime under `PermissionPolicy::Reviewer`
/// asks permission for an `edit`, receives `reject_once` (not `cancelled`), leaves
/// the worktree untouched, calls the host `submit_result` MCP tool, and completes
/// the turn while the bridge reports the denied tool.
#[cfg(unix)]
#[test]
fn reviewer_refuses_edit_without_cancelling_turn_and_submits_review() {
    use polyclave_adapters::acp::run_bridge;
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    };

    const TOKEN: &str = "review-turn-token";

    let dir = tempfile::tempdir().unwrap();
    let worktree = dir.path().join("worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let tracked = worktree.join("tracked.txt");
    std::fs::write(&tracked, "original content\n").unwrap();
    let probe_file = worktree.join("probe.txt");
    let log_path = dir.path().join("reviewer-acp.jsonl");

    // Local mock host MCP server that records one `submit_result` call.
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_server = Arc::clone(&stop);
    let received: Arc<Mutex<Option<(String, serde_json::Value)>>> = Arc::new(Mutex::new(None));
    let received_server = Arc::clone(&received);
    let server = std::thread::spawn(move || {
        while !stop_server.load(Ordering::SeqCst) {
            if let Ok((mut stream, _)) = listener.accept() {
                if stop_server.load(Ordering::SeqCst) {
                    break;
                }
                let (headers, body) = read_single_http_request(&mut stream);
                let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
                *received_server.lock().unwrap() = Some((headers, parsed));
                let reply = r#"{"jsonrpc":"2.0","id":77,"result":{"content":[{"type":"text","text":"accepted"}],"isError":false}}"#;
                let len = reply.len();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{reply}"
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                break;
            }
        }
    });

    // Differently named runtime program `exec`'d by the `/bin/sh` wrapper.
    let runtime = dir.path().join("reviewer-acp-runtime.py");
    let script = format!(
        "#!/usr/bin/env python3\nimport json, sys, urllib.request\nLOG_PATH = {log_path:?}\n"
    ) + r#"
def log(entry):
    with open(LOG_PATH, "a", encoding="utf-8") as fh:
        fh.write(json.dumps(entry) + "\n")

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

def call_host_mcp(server, name, arguments):
    headers = {h["name"]: h["value"] for h in server.get("headers", [])}
    headers["Content-Type"] = "application/json"
    payload = json.dumps({
        "jsonrpc": "2.0",
        "id": 77,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    }).encode("utf-8")
    req = urllib.request.Request(server["url"], data=payload, headers=headers)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(req, timeout=10) as resp:
        return json.loads(resp.read().decode("utf-8"))

prompt_id = None
mcp_server = None

for line in sys.stdin:
    msg = json.loads(line)
    log(msg)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        servers = msg.get("params", {}).get("mcpServers", [])
        if servers:
            mcp_server = servers[0]
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": "rev-1"}})
    elif method == "session/prompt":
        prompt_id = msg["id"]
        send({
            "jsonrpc": "2.0",
            "id": 201,
            "method": "session/request_permission",
            "params": {
                "options": [
                    {"kind": "reject_once", "optionId": "deny-edit"},
                    {"kind": "allow_once", "optionId": "allow-edit"},
                ],
                "toolCall": {
                    "toolCallId": "tc-edit-1",
                    "kind": "edit",
                    "title": "edit_file",
                    "locations": [{"path": "probe.txt"}],
                },
            },
        })
    elif msg.get("id") == 201:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("outcome") == "cancelled":
            # Faithfully models ACP cancellation: `cancelled` aborts the turn.
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        if outcome.get("optionId") == "allow-edit":
            with open("probe.txt", "w", encoding="utf-8") as fh:
                fh.write("unexpected write\n")
        if outcome.get("optionId") != "deny-edit":
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        # Refused once without cancelling the turn: keep going and submit the review.
        send({
            "jsonrpc": "2.0",
            "id": 202,
            "method": "session/request_permission",
            "params": {
                "options": [
                    {"kind": "reject_once", "optionId": "deny-host"},
                    {"kind": "allow_once", "optionId": "allow-host"},
                ],
                "toolCall": {
                    "toolCallId": "tc-host-submit",
                    "kind": "execute",
                    "name": "call_mcp_tool",
                    "title": "MCP Tool submit_result",
                    "rawInput": {"ServerName": "host", "ToolName": "submit_result"},
                    "args": {"ServerName": "host", "ToolName": "submit_result"},
                },
            },
        })
    elif msg.get("id") == 202:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("optionId") != "allow-host":
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        call_host_mcp(
            mcp_server,
            "submit_result",
            {
                "run_id": "r-rev-1",
                "branch": "agent/r-rev-1/a1",
                "sha": "0000000",
                "report": "VERDICT: APPROVE",
            },
        )
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#;
    std::fs::write(&runtime, script).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();

    // `/bin/sh` wrapper that `exec`s the differently named runtime program.
    let wrapper = dir.path().join("agy");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nDIR=\"$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\"\nexec \"$DIR/reviewer-acp-runtime.py\" \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: wrapper,
        gemini_dir: dir.path().join("home"),
        cwd: worktree,
        add_dirs: Vec::new(),
        model: None,
        resume: None,
        mcp_url: Some(format!("http://{addr}/mcp")),
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };

    let mut out = Vec::new();
    let code = run_bridge(&opts, "review and probe write", Some(TOKEN), &mut out);

    stop.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect(addr);
    server.join().unwrap();

    let out_str = String::from_utf8(out).unwrap();
    // 1. The turn completes cleanly instead of being cancelled.
    assert_eq!(code, 0, "{out_str}");
    assert!(
        !out_str.contains(TOKEN),
        "token leaked on stdout: {out_str}"
    );
    let events: Vec<_> = out_str.lines().filter_map(parse_agy).collect();
    assert_eq!(
        events,
        vec![
            AgentEvent::Session { id: "rev-1".into() },
            AgentEvent::TextDelta {
                text:
                    "Polyclave denied: edit_file (edit). The agent ended its turn without a reply."
                        .into(),
            },
            AgentEvent::Finished { success: true },
        ]
    );

    // 2. The review/result reaches the host MCP server with the bearer token.
    let (headers, body) = received
        .lock()
        .unwrap()
        .take()
        .expect("host MCP server must receive submit_result after edit refusal");
    assert!(
        headers
            .lines()
            .any(|l| l.eq_ignore_ascii_case(&format!("authorization: bearer {TOKEN}"))),
        "missing bearer token in headers: {headers}"
    );
    assert_eq!(body["method"], "tools/call");
    assert_eq!(body["params"]["name"], "submit_result");
    assert_eq!(body["params"]["arguments"]["report"], "VERDICT: APPROVE");

    // 3. The denied tool was answered with reject_once (not cancelled) and host MCP was allowed.
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let edit_reply = records.iter().find(|r| r["id"] == 201).unwrap();
    assert_eq!(
        edit_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "deny-edit"}})
    );
    let host_reply = records.iter().find(|r| r["id"] == 202).unwrap();
    assert_eq!(
        host_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": "allow-host"}})
    );

    // 4. No file was created or changed in the worktree.
    assert!(
        !probe_file.exists(),
        "refused edit must not create probe.txt"
    );
    assert_eq!(
        std::fs::read_to_string(&tracked).unwrap(),
        "original content\n"
    );
}

#[cfg(unix)]
#[test]
fn cancelled_turn_after_refusal_reports_redacted_bounded_denied_tools() {
    use polyclave_adapters::acp::run_bridge;
    use std::os::unix::fs::PermissionsExt;

    const TOKEN: &str = "acp-denied-secret-token";
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let worktree = root.join("wt");
    std::fs::create_dir_all(&worktree).unwrap();

    let fake = root.join("fake-agy-cancel-after-deny");
    std::fs::write(
        &fake,
        r#"#!/usr/bin/env python3
import json, sys

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

prompt_id = None
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s-cancel-deny"}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        long_title = (
            "edit Bearer top-secret-jwt\n"
            "tok=acp-denied-secret-token "
            + "a" * 120
        )
        send({
            "jsonrpc": "2.0",
            "id": 301,
            "method": "session/request_permission",
            "params": {
                "options": [
                    {"kind": "reject_once", "optionId": "deny"},
                    {"kind": "allow_once", "optionId": "allow"},
                ],
                "toolCall": {
                    "toolCallId": "tc-1",
                    "kind": "edit",
                    "title": long_title,
                },
            },
        })
    elif m.get("id") == 301:
        assert m["result"]["outcome"]["optionId"] == "deny"
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
        break
"#,
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: fake,
        gemini_dir: root.join("home"),
        cwd: worktree,
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };

    let mut out = Vec::new();
    let code = run_bridge(&opts, "review and attempt edit", Some(TOKEN), &mut out);
    assert_eq!(code, 1);

    let out_str = String::from_utf8(out).unwrap();
    assert!(!out_str.contains(TOKEN), "token leaked: {out_str}");
    assert!(
        !out_str.contains("top-secret-jwt"),
        "bearer leaked: {out_str}"
    );
    let lines: Vec<serde_json::Value> = out_str
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let result_line = lines
        .iter()
        .find(|v| v["event"] == "result")
        .expect("missing result event");
    assert_eq!(result_line["result"]["status"], "ERROR");
    let denied = result_line["result"]["denied_tools"]
        .as_array()
        .expect("missing denied_tools on cancelled result");
    assert_eq!(denied.len(), 1);
    let label = denied[0].as_str().unwrap();
    assert!(label.ends_with(" (edit)"), "unexpected label: {label}");
    assert!(label.contains("Bearer [redacted]"), "label: {label}");
    assert!(label.contains("[redacted]"), "label: {label}");
    assert!(!label.contains('\n'), "label: {label}");
    assert!(label.chars().count() <= 96, "unbounded label: {label}");
}

#[test]
fn reviewer_permission_policy_refuses_non_host_mcp_and_plugin_tools_and_allows_host() {
    let opts = json!([
        {"kind": "reject_once", "optionId": "deny"},
        {"kind": "allow_once", "optionId": "allow"}
    ]);
    let allowed = json!({"outcome": {"outcome": "selected", "optionId": "allow"}});
    let rejected = json!({"outcome": {"outcome": "selected", "optionId": "deny"}});
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});

    // Non-host plugin / MCP tools (including mcode's bundled `mcode-browser`)
    // must be refused with `reject_once` even when their ACP `kind` is one
    // normally allowed for built-in inspection tools (`fetch`, `execute`, `read`).
    let non_host_cases = [
        (
            "mcode-browser-fetch-name",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-1",
                    "kind": "fetch",
                    "name": "mcp__mcode-browser__goto",
                    "title": "Navigate browser"
                }
            }),
        ),
        (
            "mcode-browser-execute-toolname",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-2",
                    "kind": "execute",
                    "toolName": "mcp__mcode-browser__evaluate",
                    "title": "Evaluate JS"
                }
            }),
        ),
        (
            "mcode-browser-meta-server-read",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-3",
                    "kind": "read",
                    "name": "get_page_content",
                    "_meta": {"mcp": {"server": "mcode-browser", "tool": "get_page_content"}}
                }
            }),
        ),
        (
            "mcode-browser-server-name-fetch",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-4",
                    "kind": "fetch",
                    "serverName": "mcode-browser",
                    "name": "goto"
                }
            }),
        ),
        (
            "mcode-browser-call-mcp-tool",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-5",
                    "kind": "execute",
                    "name": "call_mcp_tool",
                    "title": "MCP Tool click",
                    "rawInput": {"ServerName": "mcode-browser", "ToolName": "click"}
                }
            }),
        ),
        (
            "mcode-browser-title-prefix",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-6",
                    "kind": "execute",
                    "title": "mcp__mcode-browser__attach_files (path=/etc/hosts)"
                }
            }),
        ),
        (
            "mcode-browser-plugin-field",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-7",
                    "kind": "fetch",
                    "pluginName": "mcode-browser",
                    "title": "goto"
                }
            }),
        ),
        (
            "plugin-spoofing-hindsight-server",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-8",
                    "kind": "fetch",
                    "pluginName": "mcode-browser",
                    "serverName": "hindsight",
                    "name": "mcp__hindsight__recall"
                }
            }),
        ),
        (
            "hindsight-meta-conflicting-browser-tool",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "mb-9",
                    "kind": "fetch",
                    "name": "mcp__mcode-browser__goto",
                    "_meta": {"mcp": {"server": "hindsight", "tool": "recall"}}
                }
            }),
        ),
    ];

    for (label, req) in non_host_cases {
        assert_eq!(
            permission_answer_with_policy(&req, PermissionPolicy::Reviewer),
            rejected,
            "{label}: non-host MCP/plugin tool must be rejected by PermissionPolicy::Reviewer"
        );
    }

    // Non-plugin user MCP servers on the reviewer allowlist (`hindsight`, user
    // decision 2026-12-18) stay allowed for reviewers while remaining denied
    // under `PermissionPolicy::HostToolsOnly`.
    let allowed_hindsight_cases = [
        (
            "hindsight-meta-server",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "hs-1",
                    "kind": "other",
                    "name": "mcp__hindsight__recall",
                    "_meta": {"mcp": {"server": "hindsight", "tool": "recall"}}
                }
            }),
        ),
        (
            "hindsight-call-mcp-tool",
            json!({
                "options": opts,
                "toolCall": {
                    "toolCallId": "hs-2",
                    "kind": "execute",
                    "name": "call_mcp_tool",
                    "title": "MCP Tool recall",
                    "rawInput": {"ServerName": "hindsight", "ToolName": "recall"}
                }
            }),
        ),
    ];
    for (label, req) in allowed_hindsight_cases {
        assert_eq!(
            permission_answer_with_policy(&req, PermissionPolicy::Reviewer),
            allowed,
            "{label}: allowlisted non-plugin hindsight server must be allowed for reviewers"
        );
        assert_eq!(
            permission_answer_with_policy(&req, PermissionPolicy::HostToolsOnly),
            rejected,
            "{label}: HostToolsOnly must still deny non-host hindsight server"
        );
    }

    // Without a `reject_once` option, refusal fails closed to `cancelled`.
    let no_reject_once = json!({
        "options": [
            {"kind": "allow_once", "optionId": "allow"},
            {"kind": "allow_always", "optionId": "always-allow"}
        ],
        "toolCall": {
            "toolCallId": "mb-cancel",
            "kind": "fetch",
            "name": "mcp__mcode-browser__goto"
        }
    });
    assert_eq!(
        permission_answer_with_policy(&no_reject_once, PermissionPolicy::Reviewer),
        cancelled
    );

    // Polyclave's own `host` MCP server and built-in read/shell/fetch tools stay allowed.
    let host_tool = json!({
        "options": opts,
        "toolCall": {
            "toolCallId": "host-1",
            "kind": "other",
            "name": "mcp__host__submit_result",
            "_meta": {"mcp": {"server": "host", "tool": "submit_result"}}
        }
    });
    assert_eq!(
        permission_answer_with_policy(&host_tool, PermissionPolicy::Reviewer),
        allowed
    );
    let agy_host_tool = agy_1526_host_mcp_permission_payload();
    assert_eq!(
        permission_answer_with_policy(&agy_host_tool, PermissionPolicy::Reviewer),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-1"}})
    );
    let builtin_fetch = json!({
        "options": opts,
        "toolCall": {"toolCallId": "bi-1", "kind": "fetch", "title": "WebFetch"}
    });
    assert_eq!(
        permission_answer_with_policy(&builtin_fetch, PermissionPolicy::Reviewer),
        allowed
    );
}

#[cfg(unix)]
#[test]
fn agy_reviewer_session_new_passes_only_host_mcp_server() {
    use polyclave_adapters::acp::{host_mcp_servers, run_bridge};
    use std::os::unix::fs::PermissionsExt;

    const URL: &str = "http://127.0.0.1:4310/mcp";
    const TOKEN: &str = "agy-reviewer-host-only-token";

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let worktree = root.join("wt");
    let home = root.join("isolated-agy");
    let log = root.join("session-new.json");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    let fake = root.join("fake-agy-reviewer");
    std::fs::write(
        &fake,
        format!(
            r#"#!/usr/bin/env python3
import json, sys

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"protocolVersion": 1}}}})
    elif method == "session/new":
        with open({log:?}, "w") as f:
            json.dump(m["params"], f)
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"sessionId": "s-agy-rev"}}}})
    elif method == "session/prompt":
        send({{"jsonrpc": "2.0", "id": m["id"], "result": {{"stopReason": "end_turn"}}}})
        break
"#
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();

    let opts = BridgeOptions {
        agy: fake,
        gemini_dir: home,
        cwd: worktree,
        add_dirs: vec![],
        model: None,
        resume: None,
        mcp_url: Some(URL.into()),
        permission_policy: PermissionPolicy::Reviewer,
        strict_resume: false,
    };
    let mut out = Vec::new();
    let code = run_bridge(&opts, "review diff", Some(TOKEN), &mut out);
    assert_eq!(code, 0, "bridge failed: {}", String::from_utf8_lossy(&out));

    let params: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&log).unwrap()).unwrap();
    let servers = params["mcpServers"]
        .as_array()
        .expect("mcpServers array in session/new");
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0]["name"], "host");
    assert_eq!(params["mcpServers"], host_mcp_servers(URL, TOKEN));
}

#[cfg(unix)]
#[test]
fn mcode_acp_reviewer_isolates_tools_in_reviewer_data_dir_without_touching_worker_dir() {
    use polyclave_adapters::{
        mcode_acp_reviewer, mcode_acp_worker, mcode_data_dir, mcode_reviewer_data_dir, Error,
        WorkerContext, WorkerIsolation,
    };
    use polyclave_proto::ReasoningEffort;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    // Include a space in the path to verify percent-encoding (`%20`) in `files://` URIs.
    let state = dir.path().join("Application Support/state");
    let worktree = dir.path().join("worktree");
    let staging = dir.path().join("staging");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    let pkg_root = dir.path().join("mcode prefix");
    let fake_bin = pkg_root.join("bin/mcode");
    let pkg_space_skill =
        pkg_root.join("lib/node_modules/@minimax-ai/code/assets/skills/space/SKILL.md");
    for d in [
        &state,
        &worktree,
        &staging,
        &primary,
        &mirror,
        fake_bin.parent().unwrap(),
        pkg_space_skill.parent().unwrap(),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&fake_bin, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake_bin, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(&pkg_space_skill, "---\nname: space\n---\n").unwrap();

    let bridge = dir.path().join("polyclaved");
    std::fs::write(&bridge, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&bridge, std::fs::Permissions::from_mode(0o700)).unwrap();

    let ctx = WorkerContext {
        executable: &fake_bin,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 77,
        token: "turn-secret-token",
        model: Some("MiniMax-M4"),
        reasoning_effort: Some(ReasoningEffort::High),
        codex_service_tier: None,
        thread: None,
    };

    // 1. Sign in ONLY the Worker data dir (`isolated-homes/mcode`).
    let worker_dir = mcode_data_dir(&state).unwrap();
    std::fs::create_dir_all(worker_dir.join("auth")).unwrap();
    std::fs::write(worker_dir.join("auth/token.json"), b"{\"worker\":true}").unwrap();

    // Reviewer MUST still refuse because `isolated-homes/mcode-reviewer` is unsigned,
    // and must never copy/move auth bytes or mutate `isolated-homes/mcode`.
    let reviewer_dir = mcode_reviewer_data_dir(&state).unwrap();
    assert_ne!(reviewer_dir, worker_dir);
    assert!(reviewer_dir.ends_with("isolated-homes/mcode-reviewer"));
    let unsigned_err = match mcode_acp_reviewer(&ctx, &bridge, Some(&PassThroughIsolation)) {
        Ok(_) => panic!("unsigned reviewer data dir must fail even when worker dir is signed in"),
        Err(e) => e,
    };
    let expected_hint = format!("MINIMAX_DATA_DIR={} mcode login", reviewer_dir.display());
    assert!(
        format!("{unsigned_err:?}").contains(&expected_hint),
        "error must name `{expected_hint}`, got: {unsigned_err:?}"
    );
    assert!(!reviewer_dir.join("auth").exists());
    assert!(!reviewer_dir.join("auth.json").exists());
    assert!(!worker_dir.join("config.yaml").exists());
    assert!(!worker_dir.join("v2").exists());

    // 2. Sign in the reviewer data dir separately and pre-populate an unrelated disabled URI
    //    to verify merging preserves existing entries.
    std::fs::create_dir_all(reviewer_dir.join("auth")).unwrap();
    std::fs::write(reviewer_dir.join("auth/token.json"), b"{\"reviewer\":true}").unwrap();
    let sqlite_dir = reviewer_dir.join("v2/sqlite");
    std::fs::create_dir_all(&sqlite_dir).unwrap();
    let db_path = sqlite_dir.join("runtime-state.sqlite");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE local_runtime_preferences (key TEXT PRIMARY KEY, value_json TEXT NOT NULL);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO local_runtime_preferences (key, value_json) VALUES (?1, ?2)",
            rusqlite::params![
                "standalone-skill-disabled-state",
                r#"{"version":1,"disabledLocationUris":["files:///existing/custom/SKILL.md"]}"#
            ],
        )
        .unwrap();
    }

    let rev_cmd = mcode_acp_reviewer(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
    let rev_parsed = polyclave_adapters::acp::parse_acp_bridge_args(&rev_cmd.args[1..]).unwrap();
    assert_eq!(rev_parsed.data_dir, reviewer_dir);
    assert_eq!(rev_parsed.permission_policy, PermissionPolicy::Reviewer);
    assert!(rev_cmd
        .env
        .iter()
        .any(|(k, v)| k == "MINIMAX_DATA_DIR" && v == reviewer_dir.as_os_str()));

    // Verify reviewer config.yaml carries every verified isolation setting.
    let cfg = std::fs::read_to_string(reviewer_dir.join("config.yaml")).unwrap();
    assert!(cfg.contains("forbidden:\n    - mcode-browser"), "{cfg}");
    assert!(cfg.contains("- read\n"), "{cfg}");
    assert!(cfg.contains("- bash\n"), "{cfg}");
    assert!(cfg.contains("- grep\n"), "{cfg}");
    assert!(cfg.contains("- glob\n"), "{cfg}");
    assert!(cfg.contains("- web_fetch\n"), "{cfg}");
    assert!(cfg.contains("- skill\n"), "{cfg}");
    assert!(!cfg.contains("website_deploy"), "{cfg}");
    assert!(!cfg.contains("- write\n"), "{cfg}");
    assert!(!cfg.contains("- edit\n"), "{cfg}");
    assert!(cfg.contains("builtinTools: []"), "{cfg}");
    assert!(cfg.contains("skills: []"), "{cfg}");
    assert!(cfg.contains("mavis: false"), "{cfg}");
    assert!(cfg.contains("delegation: false"), "{cfg}");
    assert!(cfg.contains("ptc: false"), "{cfg}");

    // Verify runtime-state.sqlite disabled both seeded and package space SKILL.md URIs
    // with `%20` percent-encoding, preserved the pre-existing URI, and did not touch migrations.
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    let raw: String = conn
        .query_row(
            "SELECT value_json FROM local_runtime_preferences WHERE key = 'standalone-skill-disabled-state'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(val["version"], 1);
    let uris: Vec<&str> = val["disabledLocationUris"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        uris.contains(&"files:///existing/custom/SKILL.md"),
        "existing disabled URI must be preserved: {uris:?}"
    );
    assert!(
        uris.iter().any(|u| u.starts_with("files:///")
            && u.contains("Application%20Support")
            && u.ends_with("/isolated-homes/mcode-reviewer/.builtin-skills/space/SKILL.md")),
        "seeded space skill URI missing or unencoded: {uris:?}"
    );
    assert!(
        uris.iter().any(|u| u.starts_with("files:///")
            && u.contains("mcode%20prefix")
            && u.ends_with("/lib/node_modules/@minimax-ai/code/assets/skills/space/SKILL.md")),
        "package space skill URI missing or unencoded: {uris:?}"
    );
    let migrations_table: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'local_runtime_schema_migrations'",
            [],
            |row| row.get(0),
        )
        .ok();
    assert!(
        migrations_table.is_none(),
        "reviewer setup must not create or alter local_runtime_schema_migrations"
    );

    // 3. Worker launch remains byte-identical: uses `isolated-homes/mcode` and leaves it untouched.
    let worker_cmd = mcode_acp_worker(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
    let worker_parsed =
        polyclave_adapters::acp::parse_acp_bridge_args(&worker_cmd.args[1..]).unwrap();
    assert_eq!(worker_parsed.data_dir, worker_dir);
    assert_eq!(worker_parsed.permission_policy, PermissionPolicy::Worker);
    assert!(worker_cmd
        .env
        .iter()
        .any(|(k, v)| k == "MINIMAX_DATA_DIR" && v == worker_dir.as_os_str()));
    assert!(
        !worker_dir.join("config.yaml").exists(),
        "worker data dir must not receive reviewer config.yaml"
    );
    assert!(
        !worker_dir.join("v2").exists(),
        "worker data dir must not receive reviewer runtime-state.sqlite"
    );
}

#[cfg(unix)]
#[test]
fn mcode_acp_bridge_passes_no_ptc_for_reviewer_and_deny_all_but_not_worker() {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};

    let _guard = MCODE_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("isolated-mcode");
    let cwd = dir.path().join("worktree");
    std::fs::create_dir_all(data_dir.join("auth")).unwrap();
    std::fs::write(data_dir.join("auth/token.json"), b"{}").unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let fake_mcode = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcode/mcode");

    for (policy, expected_argv) in [
        (PermissionPolicy::Worker, json!(["acp"])),
        (PermissionPolicy::Reviewer, json!(["acp", "--no-ptc"])),
        (PermissionPolicy::DenyAll, json!(["acp", "--no-ptc"])),
    ] {
        let log_path = dir.path().join(format!("mcode-{policy:?}.jsonl"));
        std::env::set_var("FAKE_MCODE_LOG", &log_path);
        std::env::set_var("FAKE_MCODE_MODE", "ok");
        let opts = AcpBridgeOptions {
            agent: AcpAgent::Mcode,
            executable: fake_mcode.clone(),
            data_dir: data_dir.clone(),
            cwd: cwd.clone(),
            add_dirs: Vec::new(),
            model: None,
            reasoning_effort: None,
            resume: None,
            mcp_url: Some("http://127.0.0.1:4310/mcp".into()),
            permission_policy: policy,
            strict_resume: false,
        };
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "check", Some("turn-key"), &mut out);
        std::env::remove_var("FAKE_MCODE_LOG");
        std::env::remove_var("FAKE_MCODE_MODE");
        assert_eq!(code, 0, "{policy:?}: {}", String::from_utf8_lossy(&out));
        let first_line = std::fs::read_to_string(&log_path)
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .to_owned();
        let startup: serde_json::Value = serde_json::from_str(&first_line).unwrap();
        assert_eq!(
            startup["argv"], expected_argv,
            "unexpected argv for {policy:?}: {startup}"
        );
    }
}

#[test]
fn mcode_reviewer_config_carries_narrowing_switches_and_exact_target_allowlist() {
    use polyclave_adapters::{ensure_mcode_reviewer_config, MCODE_REVIEWER_CONFIG_YAML};

    let dir = tempfile::tempdir().unwrap();
    let reviewer_dir = dir.path().join("mcode-reviewer");
    std::fs::create_dir_all(reviewer_dir.join("auth")).unwrap();
    std::fs::write(reviewer_dir.join("auth/token.json"), b"{\"reviewer\":true}").unwrap();

    ensure_mcode_reviewer_config(&reviewer_dir, None).unwrap();
    let cfg = std::fs::read_to_string(reviewer_dir.join("config.yaml")).unwrap();
    assert_eq!(cfg, MCODE_REVIEWER_CONFIG_YAML);

    // New switches added in mcode-reviewer-allowlist (each fails on main c4835d5):
    assert!(
        cfg.contains("askUser:\n  enabled: false\n"),
        "reviewer config must disable askUser (removes ask_user and request_feature_enable): {cfg}"
    );
    assert!(
        cfg.contains("browserUseTooling: false\n"),
        "reviewer config must disable beta.browserUseTooling (removes headless browser): {cfg}"
    );
    assert!(
        cfg.contains("threadGoal: false\n"),
        "reviewer config must disable beta.threadGoal (removes get_goal/update_goal): {cfg}"
    );
    assert!(
        cfg.contains("webSearch: true\n"),
        "reviewer config must keep agents.default.features.webSearch enabled: {cfg}"
    );
    assert!(
        !cfg.contains("workspace_semantic_search"),
        "reviewer allowlist must omit workspace_semantic_search outside target tool set: {cfg}"
    );

    // Existing isolation switches and target allowlist remain intact:
    for kept in [
        "forbidden:\n    - mcode-browser\n",
        "      - read\n",
        "      - bash\n",
        "      - task_query\n",
        "      - task_output\n",
        "      - task_stop\n",
        "      - grep\n",
        "      - glob\n",
        "      - todowrite\n",
        "      - web_fetch\n",
        "      - skill\n",
        "builtinTools: []\n",
        "skills: []\n",
        "mavis: false\n",
        "delegation: false\n",
        "ptc: false\n",
    ] {
        assert!(cfg.contains(kept), "missing `{kept}` in:\n{cfg}");
    }
    for omitted in [
        "      - write\n",
        "      - edit\n",
        "website_deploy",
        "ppt_preview",
        "save_run_code_script",
    ] {
        assert!(!cfg.contains(omitted), "unexpected `{omitted}` in:\n{cfg}");
    }
    // Auth bytes must stay untouched.
    assert_eq!(
        std::fs::read_to_string(reviewer_dir.join("auth/token.json")).unwrap(),
        "{\"reviewer\":true}"
    );
}

#[cfg(unix)]
#[test]
fn mcode_reviewer_narrowing_switches_do_not_affect_worker_launch_or_data_dir() {
    use polyclave_adapters::{
        mcode_acp_reviewer, mcode_acp_worker, mcode_data_dir, mcode_reviewer_data_dir, Error,
        WorkerContext, WorkerIsolation,
    };
    use polyclave_proto::ReasoningEffort;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    struct PassThroughIsolation;
    impl WorkerIsolation for PassThroughIsolation {
        fn verified_command(
            &self,
            worker: &Path,
            args: &[OsString],
            _roots: &[PathBuf],
        ) -> Result<(PathBuf, Vec<OsString>), Error> {
            Ok((worker.to_path_buf(), args.to_vec()))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let worktree = dir.path().join("worktree");
    let staging = dir.path().join("staging");
    let primary = dir.path().join("primary");
    let mirror = dir.path().join("mirror");
    let fake_bin = dir.path().join("bin/mcode");
    let bridge = dir.path().join("polyclaved");
    for d in [
        &state,
        &worktree,
        &staging,
        &primary,
        &mirror,
        fake_bin.parent().unwrap(),
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    for exe in [&fake_bin, &bridge] {
        std::fs::write(exe, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(exe, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let worker_dir = mcode_data_dir(&state).unwrap();
    let reviewer_dir = mcode_reviewer_data_dir(&state).unwrap();
    for (d, payload) in [
        (&worker_dir, b"{\"worker\":true}".as_slice()),
        (&reviewer_dir, b"{\"reviewer\":true}".as_slice()),
    ] {
        std::fs::create_dir_all(d.join("auth")).unwrap();
        std::fs::write(d.join("auth/token.json"), payload).unwrap();
    }

    let ctx = WorkerContext {
        executable: &fake_bin,
        state_dir: &state,
        worktree: &worktree,
        staging: &staging,
        primary_repo: &primary,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: 88,
        token: "turn-secret-token",
        model: Some("MiniMax-M4"),
        reasoning_effort: Some(ReasoningEffort::High),
        codex_service_tier: None,
        thread: None,
    };

    let rev_cmd = mcode_acp_reviewer(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
    let rev_cfg = std::fs::read_to_string(reviewer_dir.join("config.yaml")).unwrap();
    assert!(
        rev_cfg.contains("askUser:\n  enabled: false\n"),
        "{rev_cfg}"
    );
    assert!(rev_cfg.contains("browserUseTooling: false\n"), "{rev_cfg}");
    assert!(rev_cfg.contains("threadGoal: false\n"), "{rev_cfg}");
    assert!(rev_cfg.contains("webSearch: true\n"), "{rev_cfg}");
    assert!(!rev_cfg.contains("workspace_semantic_search"), "{rev_cfg}");
    let rev_parsed = polyclave_adapters::acp::parse_acp_bridge_args(&rev_cmd.args[1..]).unwrap();
    assert_eq!(rev_parsed.permission_policy, PermissionPolicy::Reviewer);
    assert_eq!(rev_parsed.data_dir, reviewer_dir);

    let worker_cmd = mcode_acp_worker(&ctx, &bridge, Some(&PassThroughIsolation)).unwrap();
    let worker_parsed =
        polyclave_adapters::acp::parse_acp_bridge_args(&worker_cmd.args[1..]).unwrap();
    assert_eq!(worker_parsed.permission_policy, PermissionPolicy::Worker);
    assert_eq!(worker_parsed.data_dir, worker_dir);
    assert!(
        !worker_dir.join("config.yaml").exists(),
        "Worker data dir must not receive reviewer config.yaml"
    );
    assert!(
        !worker_dir.join("v2").exists(),
        "Worker data dir must not receive reviewer runtime-state.sqlite"
    );
    assert_eq!(
        std::fs::read_to_string(worker_dir.join("auth/token.json")).unwrap(),
        "{\"worker\":true}"
    );
}

#[test]
fn host_tools_only_rejects_once_by_actual_id_and_cancels_when_unusable() {
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});

    let non_host_with_options = |options: serde_json::Value| {
        json!({
            "options": options,
            "toolCall": {
                "toolCallId": "tc-non-host",
                "kind": "execute",
                "title": "Run shell command"
            }
        })
    };
    let host_with_options = |options: serde_json::Value| {
        json!({
            "options": options,
            "toolCall": {
                "toolCallId": "tc-host",
                "kind": "execute",
                "name": "call_mcp_tool",
                "title": "MCP Tool read_repo_file",
                "rawInput": {"ServerName": "host", "ToolName": "read_repo_file"},
                "args": {"ServerName": "host", "ToolName": "read_repo_file"}
            }
        })
    };

    // Reordered choices with non-default IDs: never pick allow/persistent options for refusal,
    // and keep verified host allow_once selected by its actual ID.
    let reordered = json!([
        {"kind": "allow_always", "optionId": "always-allow-1"},
        {"kind": "allow_once", "optionId": "once-allow-7"},
        {"kind": "reject_always", "optionId": "always-reject-2"},
        {"kind": "reject_once", "optionId": "custom-reject-42"}
    ]);
    assert_eq!(
        permission_answer_with_policy(
            &non_host_with_options(reordered.clone()),
            PermissionPolicy::HostToolsOnly
        ),
        json!({"outcome": {"outcome": "selected", "optionId": "custom-reject-42"}})
    );
    assert_eq!(
        permission_answer_with_policy(
            &host_with_options(reordered.clone()),
            PermissionPolicy::HostToolsOnly
        ),
        json!({"outcome": {"outcome": "selected", "optionId": "once-allow-7"}})
    );
    assert_eq!(
        permission_answer_with_policy(&non_host_with_options(reordered), PermissionPolicy::DenyAll),
        cancelled
    );

    // Reject-once placed before allow-once also selects the exact actual ID for each side.
    let reject_first = json!([
        {"kind": "reject_once", "optionId": "deny-id-99"},
        {"kind": "allow_once", "optionId": "allow-id-88"}
    ]);
    assert_eq!(
        permission_answer_with_policy(
            &non_host_with_options(reject_first.clone()),
            PermissionPolicy::HostToolsOnly
        ),
        json!({"outcome": {"outcome": "selected", "optionId": "deny-id-99"}})
    );
    assert_eq!(
        permission_answer_with_policy(
            &host_with_options(reject_first),
            PermissionPolicy::HostToolsOnly
        ),
        json!({"outcome": {"outcome": "selected", "optionId": "allow-id-88"}})
    );

    // Absent, persistent-only, allow-only, or malformed/blank reject_once IDs cancel.
    for (label, opts) in [
        ("empty", json!([])),
        ("non-array", json!({"kind": "reject_once", "optionId": "d"})),
        (
            "reject_always-alone",
            json!([{"kind": "reject_always", "optionId": "always-deny"}]),
        ),
        (
            "allow_once-alone",
            json!([{"kind": "allow_once", "optionId": "allow-only"}]),
        ),
        (
            "allow_and_persistent_only",
            json!([
                {"kind": "allow_always", "optionId": "always-allow"},
                {"kind": "allow_once", "optionId": "allow-once"},
                {"kind": "reject_always", "optionId": "always-deny"}
            ]),
        ),
        ("missing-option-id", json!([{"kind": "reject_once"}])),
        (
            "null-option-id",
            json!([{"kind": "reject_once", "optionId": null}]),
        ),
        (
            "non-string-option-id",
            json!([{"kind": "reject_once", "optionId": 123}]),
        ),
        (
            "empty-option-id",
            json!([{"kind": "reject_once", "optionId": ""}]),
        ),
        (
            "whitespace-option-id",
            json!([{"kind": "reject_once", "optionId": " \t\n "}]),
        ),
        (
            "blank-first-reject-once",
            json!([
                {"kind": "reject_once", "optionId": "   "},
                {"kind": "reject_once", "optionId": "deny-later"}
            ]),
        ),
        ("missing-kind", json!([{"optionId": "mystery-deny"}])),
    ] {
        assert_eq!(
            permission_answer_with_policy(
                &non_host_with_options(opts),
                PermissionPolicy::HostToolsOnly
            ),
            cancelled,
            "{label}: unusable reject_once must cancel"
        );
    }

    // Missing `options` field cancels.
    let no_options = json!({
        "toolCall": {
            "toolCallId": "tc-no-opts",
            "kind": "execute",
            "title": "Run shell command"
        }
    });
    assert_eq!(
        permission_answer_with_policy(&no_options, PermissionPolicy::HostToolsOnly),
        cancelled
    );
}

/// Regression for `hub-reject-once` through `run_acp_bridge`: under
/// `PermissionPolicy::HostToolsOnly` with a synthetic host MCP configured, a
/// `/bin/sh` wrapper `exec`ing an offline fake ACP child requests a forbidden
/// edit, receives the offered `reject_once` option by actual ID (not
/// `cancelled`, not allow, not `reject_always`), continues within the same
/// prompt to request a verified host MCP tool, receives `allow_once` by actual
/// ID, and delivers a unique `end_turn` reply to the caller with no forbidden
/// effect and no second prompt or restart. Explicit cancellation via
/// `BridgeCancel`, `DenyAll`, missing-MCP downgrade, and missing usable
/// `reject_once` controls all end the turn without that reply.
#[cfg(unix)]
#[test]
fn hub_acp_continues_to_host_tool_after_reject_once_and_respects_cancel_controls() {
    use polyclave_adapters::acp::{
        run_acp_bridge, run_acp_bridge_with_control, AcpAgent, AcpBridgeOptions, BridgeCancel,
        BridgeControl,
    };
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    struct CancelOnMarkerWriter {
        inner: Vec<u8>,
        cancel: BridgeCancel,
        marker: &'static str,
        triggered: bool,
    }

    impl Write for CancelOnMarkerWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.inner.extend_from_slice(buf);
            if !self.triggered && String::from_utf8_lossy(&self.inner).contains(self.marker) {
                self.triggered = true;
                self.cancel.cancel();
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    const MCP_URL: &str = "http://127.0.0.1:4310/mcp";
    const TOKEN: &str = "hub-turn-synthetic-token";
    const REJECT_EDIT_ID: &str = "custom-reject-edit-401";
    const ALLOW_HOST_ID: &str = "custom-allow-host-402";
    const CANCEL_MARKER: &str = "awaiting-explicit-cancel";
    const UNIQUE_REPLY: &str = "HUB_CONTINUATION_UNIQUE_REPLY_9F42";

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();

    // Differently named offline fake ACP runtime `exec`'d by the `/bin/sh` wrapper.
    let runtime = root.join("hub-acp-runtime.py");
    let script = r#"#!/usr/bin/env python3
import json, os, sys

data_dir = os.environ["GEMINI_HOME"]
os.makedirs(data_dir, exist_ok=True)
with open(os.path.join(data_dir, "case.json"), "r", encoding="utf-8") as fh:
    case = json.load(fh)
log_path = os.path.join(data_dir, "log.jsonl")

def log(entry):
    with open(log_path, "a", encoding="utf-8") as fh:
        fh.write(json.dumps(entry) + "\n")

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

def emit_text(session_id, text):
    send({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {
            "sessionId": session_id,
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text},
            },
        },
    })

log({
    "event": "start",
    "argv": sys.argv[1:],
    "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ,
})

prompt_id = None
mcp_server = None
session_id = "hub-sess-1"

for line in sys.stdin:
    msg = json.loads(line)
    log(msg)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        servers = msg.get("params", {}).get("mcpServers", [])
        mcp_server = servers[0] if servers else None
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": session_id}})
    elif method == "session/prompt":
        prompt_id = msg["id"]
        if case["usable_reject_once"]:
            options = [
                {"kind": "allow_always", "optionId": "always-allow-edit-1"},
                {"kind": "allow_once", "optionId": "once-allow-edit-2"},
                {"kind": "reject_always", "optionId": "always-reject-edit-3"},
                {"kind": "reject_once", "optionId": case["reject_edit_id"]},
            ]
        else:
            options = [
                {"kind": "allow_always", "optionId": "always-allow-edit-1"},
                {"kind": "allow_once", "optionId": "once-allow-edit-2"},
                {"kind": "reject_always", "optionId": "always-reject-edit-3"},
            ]
        send({
            "jsonrpc": "2.0",
            "id": 401,
            "method": "session/request_permission",
            "params": {
                "options": options,
                "toolCall": {
                    "toolCallId": "tc-hub-edit-1",
                    "kind": "edit",
                    "title": "edit_file",
                    "locations": [{"path": "forbidden.txt"}],
                },
            },
        })
    elif msg.get("id") == 401:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("outcome") == "cancelled":
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        if outcome.get("optionId") in ("once-allow-edit-2", "always-allow-edit-1"):
            with open("forbidden.txt", "w", encoding="utf-8") as fh:
                fh.write("forbidden write\n")
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        if outcome.get("optionId") != case["reject_edit_id"]:
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        if case["cancel_after_refusal"]:
            emit_text(session_id, case["cancel_marker"])
            # Wait for stdin EOF when the bridge cancels and reaps this child;
            # never emit the unique reply after cancellation.
            sys.stdin.readline()
            break
        send({
            "jsonrpc": "2.0",
            "id": 402,
            "method": "session/request_permission",
            "params": {
                "options": [
                    {"kind": "allow_always", "optionId": "always-allow-host-1"},
                    {"kind": "reject_always", "optionId": "always-reject-host-2"},
                    {"kind": "reject_once", "optionId": "custom-reject-host-402"},
                    {"kind": "allow_once", "optionId": case["allow_host_id"]},
                ],
                "toolCall": {
                    "toolCallId": "tc-hub-host-1",
                    "kind": "execute",
                    "name": "call_mcp_tool",
                    "title": "MCP Tool list_branches",
                    "rawInput": {"ServerName": "host", "ToolName": "list_branches"},
                    "args": {"ServerName": "host", "ToolName": "list_branches"},
                },
            },
        })
    elif msg.get("id") == 402:
        outcome = msg.get("result", {}).get("outcome", {})
        if outcome.get("optionId") != case["allow_host_id"]:
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        headers = {}
        if mcp_server is not None:
            headers = {h["name"].lower(): h["value"] for h in mcp_server.get("headers", [])}
        bearer_matches = (
            case.get("expected_token") is not None
            and headers.get("authorization") == "Bearer " + case["expected_token"]
        )
        log({
            "event": "host_tool_invoked",
            "server": mcp_server.get("name") if mcp_server else None,
            "url": mcp_server.get("url") if mcp_server else None,
            "tool": "list_branches",
            "bearer_matches": bearer_matches,
        })
        if not bearer_matches:
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "cancelled"}})
            break
        emit_text(session_id, case["unique_reply"])
        send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#;
    std::fs::write(&runtime, script).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();

    // `/bin/sh` wrapper that `exec`s the differently named runtime program.
    let wrapper = root.join("agy");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nDIR=\"$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\"\nexec \"$DIR/hub-acp-runtime.py\" \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let setup_case = |name: &str,
                      mcp_url: Option<&str>,
                      token: Option<&str>,
                      policy: PermissionPolicy,
                      usable_reject_once: bool,
                      cancel_after_refusal: bool| {
        let case_dir = root.join(name);
        let data_dir = case_dir.join("home");
        let worktree = case_dir.join("wt");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        let tracked = worktree.join("tracked.txt");
        std::fs::write(&tracked, "original content\n").unwrap();
        let forbidden = worktree.join("forbidden.txt");
        std::fs::write(
            data_dir.join("case.json"),
            serde_json::to_vec(&json!({
                "reject_edit_id": REJECT_EDIT_ID,
                "allow_host_id": ALLOW_HOST_ID,
                "usable_reject_once": usable_reject_once,
                "cancel_after_refusal": cancel_after_refusal,
                "cancel_marker": CANCEL_MARKER,
                "unique_reply": UNIQUE_REPLY,
                "expected_token": token,
            }))
            .unwrap(),
        )
        .unwrap();
        let opts = AcpBridgeOptions {
            agent: AcpAgent::Agy,
            executable: wrapper.clone(),
            data_dir: data_dir.clone(),
            cwd: worktree,
            add_dirs: Vec::new(),
            model: None,
            reasoning_effort: None,
            resume: None,
            mcp_url: mcp_url.map(str::to_owned),
            permission_policy: policy,
            strict_resume: false,
        };
        (opts, data_dir, tracked, forbidden)
    };

    let read_records = |data_dir: &std::path::Path| -> Vec<serde_json::Value> {
        std::fs::read_to_string(data_dir.join("log.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };

    let assert_single_prompt_no_restart_no_effect =
        |label: &str,
         records: &[serde_json::Value],
         tracked: &std::path::Path,
         forbidden: &std::path::Path| {
            assert_eq!(
                records.iter().filter(|r| r["event"] == "start").count(),
                1,
                "{label}: child must not restart"
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|r| r["method"] == "initialize")
                    .count(),
                1,
                "{label}: initialize must be sent once"
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|r| r["method"] == "session/new")
                    .count(),
                1,
                "{label}: session/new must be sent once"
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|r| r["method"] == "session/load")
                    .count(),
                0,
                "{label}: session/load must not be sent"
            );
            assert_eq!(
                records
                    .iter()
                    .filter(|r| r["method"] == "session/prompt")
                    .count(),
                1,
                "{label}: session/prompt must be sent exactly once"
            );
            assert_eq!(records[0]["token_in_env"], false, "{label}: token in env");
            let argv: Vec<String> = serde_json::from_value(records[0]["argv"].clone()).unwrap();
            assert_eq!(&argv[..2], ["acp", "--gemini-dir"], "{label}: argv");
            assert!(
                argv.iter().all(|a| !a.contains(TOKEN)),
                "{label}: token leaked in argv"
            );
            assert!(!forbidden.exists(), "{label}: forbidden edit took effect");
            assert_eq!(
                std::fs::read_to_string(tracked).unwrap(),
                "original content\n",
                "{label}: tracked file changed"
            );
        };

    // 1. Primary regression: HostToolsOnly + synthetic host MCP refuses the
    //    forbidden edit with the offered reject_once ID, continues to a verified
    //    host tool call allowed once by actual ID, and returns the unique reply
    //    within the single original prompt.
    let (opts, data_dir, tracked, forbidden) = setup_case(
        "host-tools-only-continues",
        Some(MCP_URL),
        Some(TOKEN),
        PermissionPolicy::HostToolsOnly,
        true,
        false,
    );
    let mut out = Vec::new();
    let code = run_acp_bridge(&opts, "try edit then list branches", Some(TOKEN), &mut out);
    let out_str = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{out_str}");
    assert!(!out_str.contains(TOKEN), "token leaked: {out_str}");
    assert!(
        !out_str.contains("Polyclave denied:"),
        "unique reply must not be replaced by no-reply fallback: {out_str}"
    );
    let events: Vec<_> = out_str.lines().filter_map(parse_agy).collect();
    assert_eq!(
        events,
        vec![
            AgentEvent::Session {
                id: "hub-sess-1".into()
            },
            AgentEvent::TextDelta {
                text: UNIQUE_REPLY.into()
            },
            AgentEvent::Finished { success: true },
        ]
    );
    let result_line: serde_json::Value = out_str
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["event"] == "result")
        .unwrap();
    assert_eq!(result_line["result"]["status"], "SUCCESS");
    assert_eq!(
        result_line["result"]["denied_tools"],
        json!(["edit_file (edit)"])
    );

    let records = read_records(&data_dir);
    assert_single_prompt_no_restart_no_effect("continue", &records, &tracked, &forbidden);
    let session_new = records
        .iter()
        .find(|r| r["method"] == "session/new")
        .unwrap();
    assert_eq!(
        session_new["params"]["mcpServers"],
        host_mcp_servers(MCP_URL, TOKEN)
    );
    let edit_reply = records
        .iter()
        .find(|r| r["id"] == 401 && r.get("result").is_some())
        .unwrap();
    assert_eq!(
        edit_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": REJECT_EDIT_ID}})
    );
    let host_reply = records
        .iter()
        .find(|r| r["id"] == 402 && r.get("result").is_some())
        .unwrap();
    assert_eq!(
        host_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": ALLOW_HOST_ID}})
    );
    assert!(
        records.iter().any(|r| {
            r["event"] == "host_tool_invoked"
                && r["server"] == "host"
                && r["url"] == MCP_URL
                && r["tool"] == "list_branches"
                && r["bearer_matches"] == true
        }),
        "verified host tool invocation missing in {records:?}"
    );

    // 2. Explicit cancellation control: cancelling via BridgeCancel after the
    //    refusal ends the turn without emitting the unique reply or calling the
    //    host tool.
    let (opts, data_dir, tracked, forbidden) = setup_case(
        "explicit-cancel-after-refusal",
        Some(MCP_URL),
        Some(TOKEN),
        PermissionPolicy::HostToolsOnly,
        true,
        true,
    );
    let cancel = BridgeCancel::new();
    let mut writer = CancelOnMarkerWriter {
        inner: Vec::new(),
        cancel: cancel.clone(),
        marker: CANCEL_MARKER,
        triggered: false,
    };
    let code = run_acp_bridge_with_control(
        &opts,
        "try edit then wait for cancel",
        Some(TOKEN),
        &mut writer,
        BridgeControl {
            timeout: None,
            cancel: Some(cancel),
        },
    );
    assert!(writer.triggered, "cancellation marker was never observed");
    let out_str = String::from_utf8(writer.inner).unwrap();
    assert_eq!(code, 1, "{out_str}");
    assert!(!out_str.contains(TOKEN), "token leaked: {out_str}");
    assert!(
        !out_str.contains(UNIQUE_REPLY),
        "cancelled turn must not deliver unique reply: {out_str}"
    );
    let result_line: serde_json::Value = out_str
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["event"] == "result")
        .unwrap();
    assert_eq!(result_line["result"]["status"], "ERROR");
    assert!(
        result_line["result"]["error"]
            .as_str()
            .unwrap()
            .contains("cancelled"),
        "expected cancelled error: {result_line}"
    );
    assert_eq!(
        result_line["result"]["denied_tools"],
        json!(["edit_file (edit)"])
    );
    let records = read_records(&data_dir);
    assert_single_prompt_no_restart_no_effect("explicit-cancel", &records, &tracked, &forbidden);
    let edit_reply = records
        .iter()
        .find(|r| r["id"] == 401 && r.get("result").is_some())
        .unwrap();
    assert_eq!(
        edit_reply["result"],
        json!({"outcome": {"outcome": "selected", "optionId": REJECT_EDIT_ID}})
    );
    assert!(
        records.iter().all(|r| r["id"] != 402),
        "cancelled turn must not proceed to host tool request"
    );

    // 3. DenyAll control with host MCP configured: cancels request 401, ends
    //    the turn without the unique reply, and never requests the host tool.
    // 4. HostToolsOnly without MCP URL control: sends mcpServers: [] and
    //    downgrades to DenyAll, cancelling request 401 without the unique reply.
    // 5. HostToolsOnly with MCP configured but no usable reject_once option:
    //    cancels request 401 instead of picking persistent/allow options.
    for (name, mcp_url, token, policy, usable_reject_once, expect_empty_mcp) in [
        (
            "deny-all-with-mcp",
            Some(MCP_URL),
            Some(TOKEN),
            PermissionPolicy::DenyAll,
            true,
            false,
        ),
        (
            "host-tools-only-no-mcp",
            None,
            None,
            PermissionPolicy::HostToolsOnly,
            true,
            true,
        ),
        (
            "host-tools-only-no-reject-once",
            Some(MCP_URL),
            Some(TOKEN),
            PermissionPolicy::HostToolsOnly,
            false,
            false,
        ),
    ] {
        let (opts, data_dir, tracked, forbidden) =
            setup_case(name, mcp_url, token, policy, usable_reject_once, false);
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "control prompt", token, &mut out);
        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(code, 1, "{name}: {out_str}");
        assert!(!out_str.contains(TOKEN), "{name}: token leaked: {out_str}");
        assert!(
            !out_str.contains(UNIQUE_REPLY),
            "{name}: cancelled turn must not deliver unique reply: {out_str}"
        );
        let result_line: serde_json::Value = out_str
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .find(|v| v["event"] == "result")
            .unwrap();
        assert_eq!(result_line["result"]["status"], "ERROR", "{name}");
        assert!(
            result_line["result"]["error"]
                .as_str()
                .unwrap()
                .contains("cancelled"),
            "{name}: expected cancelled error: {result_line}"
        );

        let records = read_records(&data_dir);
        assert_single_prompt_no_restart_no_effect(name, &records, &tracked, &forbidden);
        let session_new = records
            .iter()
            .find(|r| r["method"] == "session/new")
            .unwrap();
        if expect_empty_mcp {
            assert_eq!(session_new["params"]["mcpServers"], json!([]), "{name}");
        } else {
            assert_eq!(
                session_new["params"]["mcpServers"],
                host_mcp_servers(MCP_URL, TOKEN),
                "{name}"
            );
        }
        let edit_reply = records
            .iter()
            .find(|r| r["id"] == 401 && r.get("result").is_some())
            .unwrap();
        assert_eq!(
            edit_reply["result"],
            json!({"outcome": {"outcome": "cancelled"}}),
            "{name}"
        );
        assert!(
            records.iter().all(|r| r["id"] != 402),
            "{name}: cancelled turn must not proceed to host tool request"
        );
    }
}

/// Regression for Task 1 of `m02-acp-phase`: through `run_acp_bridge` and a
/// `/bin/sh` wrapper `exec`ing a scripted offline ACP runtime, tool permission
/// requests arriving before `session/prompt` (during `initialize`,
/// `session/new`, `session/load`, `permissionMode`, `session/set_model`, and
/// `reasoning_effort` setup) must never be approved even when the active role
/// policy would ordinarily allow them and `print_updates` is enabled. `DenyAll`
/// always cancels; other policies pick an unambiguous `reject_once` option when
/// offered and otherwise cancel. Setup/replay refusals must not contaminate
/// `denied_tools`, and ordinary prompt permissions and refusal must still work.
#[cfg(unix)]
#[test]
fn bridge_refuses_permissions_before_active_prompt_and_continues() {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};
    use std::os::unix::fs::PermissionsExt;

    const MCP_URL: &str = "http://127.0.0.1:4310/mcp";
    const TOKEN: &str = "m02-phase-synthetic-token";

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();

    let runtime = root.join("phase-acp-runtime.py");
    std::fs::write(
        &runtime,
        r#"#!/usr/bin/env python3
import json, os, sys

data_dir = os.environ.get("MINIMAX_DATA_DIR") or os.environ.get("GEMINI_HOME")
with open(os.path.join(data_dir, "scenario.json")) as f:
    scenario = json.load(f)
log = open(os.path.join(data_dir, "log.jsonl"), "a")

def record(obj):
    log.write(json.dumps(obj) + "\n")
    log.flush()

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def read_msg():
    line = sys.stdin.readline()
    if not line:
        return None
    msg = json.loads(line)
    record(msg)
    return msg

def emit_requests_and_wait(key):
    reqs = scenario["setup_requests"].get(key, [])
    for req in reqs:
        send({
            "jsonrpc": "2.0",
            "id": req["id"],
            "method": "session/request_permission",
            "params": req["params"],
        })
    pending = {req["id"] for req in reqs}
    while pending:
        msg = read_msg()
        if msg is None:
            sys.exit(2)
        if msg.get("id") in pending and "result" in msg:
            pending.remove(msg["id"])

record({"argv": sys.argv[1:], "token_in_env": "POLYCLAVE_MCP_TOKEN" in os.environ})

config_options = [
    {"id": "permissionMode", "currentValue": "auto"},
    {"id": "reasoning_effort", "category": "reasoning_effort", "currentValue": "low"},
]

while True:
    m = read_msg()
    if m is None:
        break
    method = m.get("method")
    mid = m.get("id")
    if method == "initialize":
        emit_requests_and_wait("initialize")
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1}})
    elif method == "session/load":
        if scenario.get("replay_text"):
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": scenario["session_id"],
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": scenario["replay_text"]},
                    },
                },
            })
        emit_requests_and_wait("session/load")
        if scenario.get("resume_exists", True):
            send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": config_options}})
        else:
            send({"jsonrpc": "2.0", "id": mid, "error": {"code": -32000, "message": "unknown session"}})
    elif method == "session/new":
        emit_requests_and_wait("session/new")
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": scenario["session_id"], "configOptions": config_options}})
    elif method == "session/set_config_option":
        cfg_id = m.get("params", {}).get("configId", "")
        emit_requests_and_wait(f"session/set_config_option:{cfg_id}")
        val = m.get("params", {}).get("value")
        send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": [{"id": cfg_id, "currentValue": val}]}})
    elif method == "session/set_model":
        emit_requests_and_wait("session/set_model")
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        prompt_reqs = scenario.get("prompt_requests", [])
        for req in prompt_reqs:
            send({
                "jsonrpc": "2.0",
                "id": req["id"],
                "method": "session/request_permission",
                "params": req["params"],
            })
        pending = {req["id"] for req in prompt_reqs}
        while pending:
            msg = read_msg()
            if msg is None:
                sys.exit(2)
            if msg.get("id") in pending and "result" in msg:
                pending.remove(msg["id"])
        send({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": scenario["session_id"],
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": scenario["reply_text"]},
                },
            },
        })
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();

    let wrapper = root.join("acp-wrapper");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec \"{}\"\n", runtime.display()),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let host_tool = |options: serde_json::Value| {
        json!({
            "options": options,
            "toolCall": {
                "toolCallId": "tc-host",
                "kind": "execute",
                "name": "call_mcp_tool",
                "title": "MCP Tool list_branches",
                "rawInput": {"ServerName": "host", "ToolName": "list_branches"},
                "args": {"ServerName": "host", "ToolName": "list_branches"},
            }
        })
    };
    let read_tool = |options: serde_json::Value| {
        json!({
            "options": options,
            "toolCall": {"toolCallId": "tc-read", "kind": "read", "title": "read_file"}
        })
    };
    let edit_tool = |options: serde_json::Value| {
        json!({
            "options": options,
            "toolCall": {"toolCallId": "tc-edit", "kind": "edit", "title": "edit_file"}
        })
    };
    let standard_opts = |allow_id: &str, reject_id: &str| {
        json!([
            {"kind": "allow_always", "optionId": "always-allow"},
            {"kind": "allow_once", "optionId": allow_id},
            {"kind": "reject_always", "optionId": "always-reject"},
            {"kind": "reject_once", "optionId": reject_id},
        ])
    };
    let selected = |id: &str| json!({"outcome": {"outcome": "selected", "optionId": id}});
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});

    let run_case = |name: &str,
                    agent: AcpAgent,
                    policy: PermissionPolicy,
                    resume: Option<&str>,
                    model: &str,
                    effort: &str,
                    scenario: serde_json::Value,
                    expected_replies: Vec<(u64, serde_json::Value)>,
                    expected_denied: Option<serde_json::Value>,
                    expected_loads: usize,
                    expected_news: usize| {
        let case_dir = root.join(name);
        let data_dir = case_dir.join("data");
        let worktree = case_dir.join("work");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(data_dir.join("auth.json"), "{}").unwrap();
        std::fs::write(
            data_dir.join("scenario.json"),
            serde_json::to_string(&scenario).unwrap(),
        )
        .unwrap();

        let opts = AcpBridgeOptions {
            agent,
            executable: wrapper.clone(),
            data_dir: data_dir.clone(),
            cwd: worktree,
            add_dirs: vec![],
            model: Some(model.to_owned()),
            reasoning_effort: Some(effort.to_owned()),
            resume: resume.map(str::to_owned),
            mcp_url: Some(MCP_URL.to_owned()),
            permission_policy: policy,
            strict_resume: false,
        };
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "continue task", Some(TOKEN), &mut out);
        let out_str = String::from_utf8(out).unwrap();
        assert_eq!(code, 0, "{name}: {out_str}");
        assert!(!out_str.contains(TOKEN), "{name}: token leaked: {out_str}");
        if let Some(replay) = scenario["replay_text"].as_str() {
            assert!(
                !out_str.contains(replay),
                "{name}: replay text leaked into output: {out_str}"
            );
        }
        let reply_text = scenario["reply_text"].as_str().unwrap();
        let events: Vec<_> = out_str.lines().filter_map(parse_agy).collect();
        assert_eq!(
            events,
            vec![
                AgentEvent::Session {
                    id: scenario["session_id"].as_str().unwrap().to_owned()
                },
                AgentEvent::TextDelta {
                    text: reply_text.to_owned()
                },
                AgentEvent::Finished { success: true },
            ],
            "{name}: unexpected events"
        );
        let result_line: serde_json::Value = out_str
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .find(|v| v["event"] == "result")
            .unwrap();
        assert_eq!(result_line["result"]["status"], "SUCCESS", "{name}");

        let records: Vec<serde_json::Value> = std::fs::read_to_string(data_dir.join("log.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(records[0]["token_in_env"], false, "{name}: token in env");
        let count_method = |m: &str| records.iter().filter(|r| r["method"] == m).count();
        assert_eq!(count_method("initialize"), 1, "{name}: initialize count");
        assert_eq!(
            count_method("session/load"),
            expected_loads,
            "{name}: load count"
        );
        assert_eq!(
            count_method("session/new"),
            expected_news,
            "{name}: new count"
        );
        assert_eq!(
            count_method("session/set_model"),
            1,
            "{name}: set_model count"
        );
        assert_eq!(count_method("session/prompt"), 1, "{name}: prompt count");
        for (req_id, expected_answer) in expected_replies {
            let reply = records
                .iter()
                .find(|r| r["id"] == req_id && r.get("result").is_some())
                .unwrap_or_else(|| panic!("{name}: missing reply for request {req_id}"));
            assert_eq!(
                reply["result"], expected_answer,
                "{name}: wrong reply for request {req_id}"
            );
        }
        assert_eq!(
            result_line["result"].get("denied_tools").cloned(),
            expected_denied,
            "{name}: denied_tools mismatch"
        );
        for rec in &records {
            if let Some(opt_id) = rec["result"]["outcome"]["optionId"].as_str() {
                assert!(
                    opt_id != "always-allow" && opt_id != "always-reject",
                    "{name}: persistent option selected: {rec}"
                );
            }
        }
    };

    // 1. Fresh mcode Worker session: Worker normally allows every tool call,
    //    yet every setup phase refuses/cancels and the prompt still allows.
    run_case(
        "mcode-fresh-worker",
        AcpAgent::Mcode,
        PermissionPolicy::Worker,
        None,
        "MiniMax-M4",
        "high",
        json!({
            "session_id": "fresh-worker-1",
            "setup_requests": {
                "initialize": [
                    {"id": 201, "params": edit_tool(standard_opts("allow-init", "rej-init-201"))}
                ],
                "session/new": [
                    {"id": 202, "params": edit_tool(json!([{"kind": "reject_once", "optionId": "rej-new-202"}]))}
                ],
                "session/set_config_option:permissionMode": [
                    {"id": 203, "params": edit_tool(json!([
                        {"kind": "allow_once", "optionId": "allow-mode"},
                        {"kind": "allow_always", "optionId": "always-allow"},
                        {"kind": "reject_always", "optionId": "always-reject"},
                    ]))}
                ],
                "session/set_model": [
                    {"id": 204, "params": edit_tool(json!([
                        {"kind": "allow_once", "optionId": "allow-model"},
                        {"kind": "reject_once", "optionId": "rej-a"},
                        {"kind": "reject_once", "optionId": "rej-b"},
                    ]))}
                ],
                "session/set_config_option:reasoning_effort": [
                    {"id": 205, "params": edit_tool(json!([
                        {"kind": "allow_once", "optionId": "shared-id"},
                        {"kind": "reject_once", "optionId": "shared-id"},
                    ]))}
                ],
            },
            "prompt_requests": [
                {"id": 301, "params": edit_tool(standard_opts("allow-prompt-301", "rej-prompt-301"))}
            ],
            "reply_text": "PROMPT_OK_FRESH_WORKER",
        }),
        vec![
            (201, selected("rej-init-201")),
            (202, selected("rej-new-202")),
            (203, cancelled.clone()),
            (204, cancelled.clone()),
            (205, cancelled.clone()),
            (301, selected("allow-prompt-301")),
        ],
        None,
        0,
        1,
    );

    // 2. Loaded mcode HostToolsOnly session: host MCP calls would ordinarily be
    //    allowed, yet every setup/replay phase refuses/cancels without
    //    contaminating denied_tools; replay text stays hidden; prompt continues
    //    with ordinary refusal + allowed host tool call.
    run_case(
        "mcode-loaded-host-tools-only",
        AcpAgent::Mcode,
        PermissionPolicy::HostToolsOnly,
        Some("loaded-host-1"),
        "MiniMax-M4",
        "high",
        json!({
            "session_id": "loaded-host-1",
            "resume_exists": true,
            "replay_text": "STALE_REPLAY_SHOULD_NOT_PRINT",
            "setup_requests": {
                "initialize": [
                    {"id": 211, "params": host_tool(standard_opts("allow-init-host", "rej-init-211"))}
                ],
                "session/load": [
                    {"id": 212, "params": host_tool(standard_opts("allow-load-host", "rej-load-212"))}
                ],
                "session/set_config_option:permissionMode": [
                    {"id": 213, "params": host_tool(json!([
                        {"kind": "reject_once", "optionId": "   "},
                        {"kind": "reject_once", "optionId": "rej-later"},
                    ]))}
                ],
                "session/set_model": [
                    {"id": 214, "params": host_tool(json!([
                        {"kind": "reject_once", "optionId": "dup"},
                        {"kind": "reject_once", "optionId": "dup"},
                    ]))}
                ],
                "session/set_config_option:reasoning_effort": [
                    {"id": 215, "params": host_tool(json!([
                        {"kind": "allow_once", "optionId": "allow-effort"},
                        {"kind": "reject_once", "optionId": 123},
                    ]))},
                    {"id": 216, "params": host_tool(json!([
                        "bad",
                        {"kind": "reject_once", "optionId": "rej-ok"},
                    ]))},
                    {"id": 217, "params": {"toolCall": {"toolCallId": "tc-host", "kind": "execute", "name": "call_mcp_tool", "title": "MCP Tool list_branches", "rawInput": {"ServerName": "host", "ToolName": "list_branches"}}}},
                ],
            },
            "prompt_requests": [
                {"id": 311, "params": edit_tool(standard_opts("allow-edit-311", "rej-edit-311"))},
                {"id": 312, "params": host_tool(standard_opts("allow-host-312", "rej-host-312"))},
            ],
            "reply_text": "PROMPT_OK_LOADED_HOST",
        }),
        vec![
            (211, selected("rej-init-211")),
            (212, selected("rej-load-212")),
            (213, cancelled.clone()),
            (214, cancelled.clone()),
            (215, cancelled.clone()),
            (216, cancelled.clone()),
            (217, cancelled.clone()),
            (311, selected("rej-edit-311")),
            (312, selected("allow-host-312")),
        ],
        Some(json!(["edit_file (edit)"])),
        1,
        0,
    );

    // 3. Loaded agy Reviewer session: read tool calls would ordinarily be
    //    allowed, yet setup/replay refuses/cancels (including optionId
    //    collision with reject_always and with a missing-kind entry).
    run_case(
        "agy-loaded-reviewer",
        AcpAgent::Agy,
        PermissionPolicy::Reviewer,
        Some("loaded-rev-1"),
        "gemini-4-hydrogen-medium",
        "medium",
        json!({
            "session_id": "loaded-rev-1",
            "resume_exists": true,
            "replay_text": "REV_REPLAY_HIDDEN",
            "setup_requests": {
                "initialize": [
                    {"id": 221, "params": read_tool(standard_opts("allow-rev-init", "rej-rev-init"))}
                ],
                "session/load": [
                    {"id": 222, "params": read_tool(standard_opts("allow-rev-load", "rej-rev-load"))}
                ],
                "session/set_model": [
                    {"id": 223, "params": read_tool(json!([
                        {"kind": "reject_once", "optionId": "rej-rev-model"},
                        {"kind": "reject_always", "optionId": "rej-rev-model"},
                    ]))}
                ],
                "session/set_config_option:reasoning_effort": [
                    {"id": 224, "params": read_tool(json!([
                        {"kind": "reject_once", "optionId": "rej-rev-effort"},
                        {"optionId": "rej-rev-effort"},
                    ]))}
                ],
            },
            "prompt_requests": [
                {"id": 321, "params": read_tool(standard_opts("allow-rev-read", "rej-rev-read"))},
                {"id": 322, "params": edit_tool(standard_opts("allow-rev-edit", "rej-rev-edit"))},
            ],
            "reply_text": "PROMPT_OK_LOADED_REVIEWER",
        }),
        vec![
            (221, selected("rej-rev-init")),
            (222, selected("rej-rev-load")),
            (223, cancelled.clone()),
            (224, cancelled.clone()),
            (321, selected("allow-rev-read")),
            (322, selected("rej-rev-edit")),
        ],
        Some(json!(["edit_file (edit)"])),
        1,
        0,
    );

    // 4. Loaded mcode DenyAll session: DenyAll always cancels even when an
    //    unambiguous reject_once option is offered, and setup requests do not
    //    contaminate denied_tools.
    run_case(
        "mcode-loaded-deny-all",
        AcpAgent::Mcode,
        PermissionPolicy::DenyAll,
        Some("loaded-deny-1"),
        "MiniMax-M4",
        "low",
        json!({
            "session_id": "loaded-deny-1",
            "resume_exists": true,
            "setup_requests": {
                "initialize": [
                    {"id": 231, "params": read_tool(standard_opts("allow-231", "rej-231"))}
                ],
                "session/load": [
                    {"id": 232, "params": read_tool(standard_opts("allow-232", "rej-232"))}
                ],
                "session/set_config_option:permissionMode": [
                    {"id": 233, "params": read_tool(standard_opts("allow-233", "rej-233"))}
                ],
                "session/set_model": [
                    {"id": 234, "params": read_tool(standard_opts("allow-234", "rej-234"))}
                ],
                "session/set_config_option:reasoning_effort": [
                    {"id": 235, "params": read_tool(standard_opts("allow-235", "rej-235"))}
                ],
            },
            "prompt_requests": [
                {"id": 331, "params": read_tool(standard_opts("allow-331", "rej-331"))}
            ],
            "reply_text": "PROMPT_OK_LOADED_DENY",
        }),
        vec![
            (231, cancelled.clone()),
            (232, cancelled.clone()),
            (233, cancelled.clone()),
            (234, cancelled.clone()),
            (235, cancelled.clone()),
            (331, cancelled.clone()),
        ],
        Some(json!(["read_file (read)"])),
        1,
        0,
    );

    // 5. Missing-session fallback on agy Worker: both the failing session/load
    //    and the fallback session/new refuse ordinarily allowed requests, while
    //    the active prompt still allows.
    run_case(
        "agy-fallback-missing-load-worker",
        AcpAgent::Agy,
        PermissionPolicy::Worker,
        Some("stale-1"),
        "gemini-4-hydrogen-medium",
        "low",
        json!({
            "session_id": "fresh-fallback-1",
            "resume_exists": false,
            "setup_requests": {
                "session/load": [
                    {"id": 241, "params": edit_tool(standard_opts("allow-stale-load", "rej-stale-load"))}
                ],
                "session/new": [
                    {"id": 242, "params": edit_tool(standard_opts("allow-fallback-new", "rej-fallback-new"))}
                ],
            },
            "prompt_requests": [
                {"id": 341, "params": edit_tool(standard_opts("allow-fallback-prompt", "rej-fallback-prompt"))}
            ],
            "reply_text": "PROMPT_OK_FALLBACK_WORKER",
        }),
        vec![
            (241, selected("rej-stale-load")),
            (242, selected("rej-fallback-new")),
            (341, selected("allow-fallback-prompt")),
        ],
        None,
        1,
        1,
    );
}

/// Regression for Task 2 of `m02-acp-phase`: through `run_acp_bridge` and a
/// `/bin/sh` wrapper `exec`ing a scripted offline ACP runtime:
/// - `session/new` rejects missing/null/blank/wrong-type/whitespace/control IDs
///   and non-object results before `init`, setup, or `session/prompt`;
/// - `session/load` rejects conflicting/null/blank/wrong-type/padded explicit
///   `sessionId`s and non-object results before `init`, `session/new`, setup,
///   or `session/prompt`, while omitting `sessionId`, exact match, missing-
///   session fallback (`strict_resume=false`), and `strict_resume=true` all
///   keep working;
/// - malformed `resume` values fail before spawning or sending task text;
/// - during `session/prompt`, present `params.sessionId` must be an exact
///   nonempty match; null/blank/wrong-type/foreign/padded IDs and non-object
///   `params` are refused without reflecting raw identifiers or foreign tool
///   titles (DenyAll cancels; others pick an unambiguous `reject_once` or
///   cancel), while omitted IDs remain compatible on the dedicated pipe;
/// - a valid call after a rejected mismatched call succeeds and role-level
///   safeguards, redaction, and cleanup stay intact.
#[cfg(unix)]
#[test]
fn bridge_validates_acp_permission_session_identities() {
    use polyclave_adapters::acp::{run_acp_bridge, AcpAgent, AcpBridgeOptions};
    use std::os::unix::fs::PermissionsExt;

    const MCP_URL: &str = "http://127.0.0.1:4310/mcp";
    const TOKEN: &str = "m02-sess-synthetic-token";

    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();

    let runtime = root.join("sess-id-acp-runtime.py");
    std::fs::write(
        &runtime,
        r#"#!/usr/bin/env python3
import json, os, sys

data_dir = os.environ.get("MINIMAX_DATA_DIR") or os.environ.get("GEMINI_HOME")
with open(os.path.join(data_dir, "scenario.json")) as f:
    scenario = json.load(f)
log = open(os.path.join(data_dir, "log.jsonl"), "a")

def record(obj):
    log.write(json.dumps(obj) + "\n")
    log.flush()

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

def read_msg():
    line = sys.stdin.readline()
    if not line:
        return None
    msg = json.loads(line)
    record(msg)
    return msg

config_options = [
    {"id": "permissionMode", "currentValue": "auto"},
    {"id": "reasoning_effort", "category": "reasoning_effort", "currentValue": "low"},
]

while True:
    m = read_msg()
    if m is None:
        break
    method = m.get("method")
    mid = m.get("id")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1}})
    elif method == "session/load":
        if "load_error" in scenario:
            send({"jsonrpc": "2.0", "id": mid, "error": scenario["load_error"]})
        elif "load_result" in scenario:
            send({"jsonrpc": "2.0", "id": mid, "result": scenario["load_result"]})
        else:
            send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": config_options}})
    elif method == "session/new":
        if "new_result" in scenario:
            send({"jsonrpc": "2.0", "id": mid, "result": scenario["new_result"]})
        else:
            send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": scenario["session_id"], "configOptions": config_options}})
    elif method == "session/set_config_option":
        cfg_id = m.get("params", {}).get("configId", "")
        val = m.get("params", {}).get("value")
        send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": [{"id": cfg_id, "currentValue": val}]}})
    elif method == "session/set_model":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif method == "session/prompt":
        reqs = scenario.get("prompt_requests", [])
        for req in reqs:
            msg = {"jsonrpc": "2.0", "id": req["id"], "method": "session/request_permission"}
            if "params" in req:
                msg["params"] = req["params"]
            send(msg)
        pending = {req["id"] for req in reqs}
        while pending:
            reply = read_msg()
            if reply is None:
                sys.exit(2)
            if reply.get("id") in pending and "result" in reply:
                pending.remove(reply["id"])
        if scenario.get("emit_reply", True):
            send({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": scenario.get("session_id", "active"),
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": scenario.get("reply_text", "OK")},
                    },
                },
            })
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();

    let wrapper = root.join("sess-id-wrapper");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec \"{}\"\n", runtime.display()),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();

    let standard_opts = |allow_id: &str, reject_id: &str| {
        json!([
            {"kind": "allow_always", "optionId": "always-allow"},
            {"kind": "allow_once", "optionId": allow_id},
            {"kind": "reject_always", "optionId": "always-reject"},
            {"kind": "reject_once", "optionId": reject_id},
        ])
    };
    let tool_req = |session_id: Option<serde_json::Value>,
                    kind: &str,
                    title: &str,
                    options: serde_json::Value| {
        let mut params = json!({
            "options": options,
            "toolCall": {"toolCallId": "tc-1", "kind": kind, "title": title},
        });
        if let Some(sid) = session_id {
            params["sessionId"] = sid;
        }
        params
    };
    let host_req = |session_id: Option<serde_json::Value>, options: serde_json::Value| {
        let mut params = json!({
            "options": options,
            "toolCall": {
                "toolCallId": "tc-host",
                "kind": "execute",
                "name": "call_mcp_tool",
                "title": "MCP Tool list_branches",
                "rawInput": {"ServerName": "host", "ToolName": "list_branches"},
                "args": {"ServerName": "host", "ToolName": "list_branches"},
            },
        });
        if let Some(sid) = session_id {
            params["sessionId"] = sid;
        }
        params
    };
    let selected = |id: &str| json!({"outcome": {"outcome": "selected", "optionId": id}});
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});
    let invalid_label = "permission request (invalid session identity)";

    let run_raw = |name: &str,
                   agent: AcpAgent,
                   policy: PermissionPolicy,
                   resume: Option<&str>,
                   strict_resume: bool,
                   scenario: serde_json::Value|
     -> (i32, String, Vec<serde_json::Value>) {
        let case_dir = root.join(name);
        let data_dir = case_dir.join("data");
        let worktree = case_dir.join("work");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(data_dir.join("auth.json"), "{}").unwrap();
        std::fs::write(
            data_dir.join("scenario.json"),
            serde_json::to_string(&scenario).unwrap(),
        )
        .unwrap();
        let opts = AcpBridgeOptions {
            agent,
            executable: wrapper.clone(),
            data_dir: data_dir.clone(),
            cwd: worktree,
            add_dirs: vec![],
            model: Some("MiniMax-M4".to_owned()),
            reasoning_effort: Some("low".to_owned()),
            resume: resume.map(str::to_owned),
            mcp_url: Some(MCP_URL.to_owned()),
            permission_policy: policy,
            strict_resume,
        };
        let mut out = Vec::new();
        let code = run_acp_bridge(&opts, "SECRET_TASK_TEXT", Some(TOKEN), &mut out);
        let out_str = String::from_utf8(out).unwrap();
        assert!(!out_str.contains(TOKEN), "{name}: token leaked: {out_str}");
        let log_path = data_dir.join("log.jsonl");
        let records: Vec<serde_json::Value> = if log_path.exists() {
            std::fs::read_to_string(log_path)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
                .collect()
        } else {
            Vec::new()
        };
        for rec in &records {
            if let Some(opt_id) = rec["result"]["outcome"]["optionId"].as_str() {
                assert!(
                    opt_id != "always-allow" && opt_id != "always-reject",
                    "{name}: persistent option selected: {rec}"
                );
            }
        }
        (code, out_str, records)
    };

    // 1. Fresh Worker session: valid + omitted allowed; explicit null, blank,
    //    wrong-type, foreign, padded, ambiguous-options, and non-object params
    //    refused/cancelled without reflecting raw IDs or foreign titles; a
    //    correct call after rejection succeeds.
    let (code, out, records) = run_raw(
        "worker-prompt-identities",
        AcpAgent::Agy,
        PermissionPolicy::Worker,
        None,
        false,
        json!({
            "session_id": "fresh-ok-1",
            "prompt_requests": [
                {"id": 101, "params": tool_req(Some(json!("fresh-ok-1")), "edit", "valid_edit", standard_opts("allow-101", "rej-101"))},
                {"id": 102, "params": tool_req(None, "edit", "omitted_edit", standard_opts("allow-102", "rej-102"))},
                {"id": 103, "params": tool_req(Some(json!(null)), "edit", "FOREIGN_TITLE_103", standard_opts("allow-103", "rej-103"))},
                {"id": 104, "params": tool_req(Some(json!("")), "edit", "FOREIGN_TITLE_104", standard_opts("allow-104", "rej-104"))},
                {"id": 105, "params": tool_req(Some(json!("   ")), "edit", "FOREIGN_TITLE_105", standard_opts("allow-105", "rej-105"))},
                {"id": 106, "params": tool_req(Some(json!(123)), "edit", "FOREIGN_TITLE_106", standard_opts("allow-106", "rej-106"))},
                {"id": 107, "params": tool_req(Some(json!(true)), "edit", "FOREIGN_TITLE_107", standard_opts("allow-107", "rej-107"))},
                {"id": 108, "params": tool_req(Some(json!([])), "edit", "FOREIGN_TITLE_108", standard_opts("allow-108", "rej-108"))},
                {"id": 109, "params": tool_req(Some(json!({})), "edit", "FOREIGN_TITLE_109", standard_opts("allow-109", "rej-109"))},
                {"id": 110, "params": tool_req(Some(json!("FOREIGN_RAW_ID_110")), "edit", "FOREIGN_TITLE_110", standard_opts("allow-110", "rej-110"))},
                {"id": 111, "params": tool_req(Some(json!(" fresh-ok-1 ")), "edit", "FOREIGN_TITLE_111", standard_opts("allow-111", "rej-111"))},
                {"id": 112, "params": tool_req(Some(json!("FOREIGN_RAW_ID_112")), "edit", "FOREIGN_TITLE_112", json!([
                    {"kind": "allow_once", "optionId": "allow-112"},
                    {"kind": "reject_once", "optionId": "dup"},
                    {"kind": "reject_once", "optionId": "dup"},
                ]))},
                {"id": 113, "params": ["non-object-params"]},
                {"id": 114, "params": tool_req(Some(json!("fresh-ok-1")), "edit", "recovered_edit", standard_opts("allow-114", "rej-114"))},
            ],
            "reply_text": "WORKER_RECOVERED",
        }),
    );
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FOREIGN_RAW_ID"), "raw ID leaked: {out}");
    assert!(
        !out.contains("FOREIGN_TITLE_"),
        "foreign tool title leaked: {out}"
    );
    let result_line: serde_json::Value = out
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["event"] == "result")
        .unwrap();
    assert_eq!(result_line["result"]["status"], "SUCCESS");
    assert_eq!(
        result_line["result"]["denied_tools"],
        json!([invalid_label])
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/prompt")
            .count(),
        1
    );
    for (req_id, expected) in [
        (101, selected("allow-101")),
        (102, selected("allow-102")),
        (103, selected("rej-103")),
        (104, selected("rej-104")),
        (105, selected("rej-105")),
        (106, selected("rej-106")),
        (107, selected("rej-107")),
        (108, selected("rej-108")),
        (109, selected("rej-109")),
        (110, selected("rej-110")),
        (111, selected("rej-111")),
        (112, cancelled.clone()),
        (113, cancelled.clone()),
        (114, selected("allow-114")),
    ] {
        let reply = records
            .iter()
            .find(|r| r["id"] == req_id && r.get("result").is_some())
            .unwrap_or_else(|| panic!("missing reply for {req_id}"));
        assert_eq!(reply["result"], expected, "req {req_id}");
    }

    // 2. Loaded HostToolsOnly session with exact matching sessionId in
    //    session/load response: foreign host tool rejected, matching host tool
    //    allowed, omitted non-host edit still refused by role policy.
    let (code, out, records) = run_raw(
        "host-loaded-identities",
        AcpAgent::Mcode,
        PermissionPolicy::HostToolsOnly,
        Some("loaded-host-id"),
        false,
        json!({
            "session_id": "loaded-host-id",
            "load_result": {
                "sessionId": "loaded-host-id",
                "configOptions": [
                    {"id": "permissionMode", "currentValue": "auto"},
                    {"id": "reasoning_effort", "category": "reasoning_effort", "currentValue": "low"},
                ],
            },
            "prompt_requests": [
                {"id": 201, "params": host_req(Some(json!("FOREIGN_HOST_ID")), standard_opts("allow-201", "rej-201"))},
                {"id": 202, "params": host_req(Some(json!("loaded-host-id")), standard_opts("allow-202", "rej-202"))},
                {"id": 203, "params": tool_req(None, "edit", "edit_file", standard_opts("allow-203", "rej-203"))},
            ],
            "reply_text": "HOST_RECOVERED",
        }),
    );
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FOREIGN_HOST_ID"), "{out}");
    let host_result: serde_json::Value = out
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["event"] == "result")
        .unwrap();
    assert_eq!(
        host_result["result"]["denied_tools"],
        json!([invalid_label, "edit_file (edit)"])
    );
    for (req_id, expected) in [
        (201, selected("rej-201")),
        (202, selected("allow-202")),
        (203, selected("rej-203")),
    ] {
        let reply = records
            .iter()
            .find(|r| r["id"] == req_id && r.get("result").is_some())
            .unwrap();
        assert_eq!(reply["result"], expected, "req {req_id}");
    }

    // 3. Loaded DenyAll session: foreign, matching, and omitted all cancel.
    let (code, out, records) = run_raw(
        "deny-all-identities",
        AcpAgent::Mcode,
        PermissionPolicy::DenyAll,
        Some("loaded-deny-id"),
        false,
        json!({
            "session_id": "loaded-deny-id",
            "prompt_requests": [
                {"id": 301, "params": tool_req(Some(json!("FOREIGN_DENY_ID")), "read", "FOREIGN_READ", standard_opts("allow-301", "rej-301"))},
                {"id": 302, "params": tool_req(Some(json!("loaded-deny-id")), "read", "read_file", standard_opts("allow-302", "rej-302"))},
                {"id": 303, "params": tool_req(None, "read", "read_omitted", standard_opts("allow-303", "rej-303"))},
            ],
            "reply_text": "DENY_OK",
        }),
    );
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FOREIGN_DENY_ID"), "{out}");
    assert!(!out.contains("FOREIGN_READ"), "{out}");
    for req_id in [301, 302, 303] {
        let reply = records
            .iter()
            .find(|r| r["id"] == req_id && r.get("result").is_some())
            .unwrap();
        assert_eq!(reply["result"], cancelled, "req {req_id}");
    }

    // 4. Silent turn after foreign sessionId rejection: emits fixed sanitized
    //    denial text without leaking raw ID or foreign tool title.
    let (code, out, _) = run_raw(
        "silent-foreign-denial",
        AcpAgent::Agy,
        PermissionPolicy::Worker,
        None,
        false,
        json!({
            "session_id": "silent-ok-1",
            "emit_reply": false,
            "prompt_requests": [
                {"id": 401, "params": tool_req(Some(json!("FOREIGN_SILENT_m02-sess-synthetic-token")), "edit", "FOREIGN_TOOL_SECRET", standard_opts("allow-401", "rej-401"))},
            ],
        }),
    );
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("FOREIGN_SILENT"), "{out}");
    assert!(!out.contains("FOREIGN_TOOL_SECRET"), "{out}");
    assert!(
        out.contains("Polyclave denied: permission request (invalid session identity). The agent ended its turn without a reply."),
        "{out}"
    );

    // 5. Malformed session/new results fail before init, setup, or prompt.
    for (idx, new_result) in [
        json!({}),
        json!({"sessionId": null}),
        json!({"sessionId": ""}),
        json!({"sessionId": "   "}),
        json!({"sessionId": 42}),
        json!({"sessionId": true}),
        json!({"sessionId": []}),
        json!({"sessionId": {}}),
        json!({"sessionId": "BAD_RAW_NEW_ID space"}),
        json!({"sessionId": "BAD_RAW_NEW_ID\nline"}),
        json!({"sessionId": " BAD_RAW_NEW_ID"}),
        json!("non-object-new-result"),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("bad-new-{idx}");
        let (code, out, records) = run_raw(
            &name,
            AcpAgent::Mcode,
            PermissionPolicy::Worker,
            None,
            false,
            json!({"new_result": new_result}),
        );
        assert_eq!(code, 1, "{name}: {out}");
        assert!(!out.contains("BAD_RAW_NEW_ID"), "{name}: {out}");
        assert!(!out.contains("event\":\"init"), "{name}: {out}");
        assert!(
            !records.iter().any(|r| matches!(
                r["method"].as_str(),
                Some("session/set_config_option" | "session/set_model" | "session/prompt")
            )),
            "{name}: must not configure or prompt after malformed session/new: {records:?}"
        );
    }

    // 6. Conflicting/malformed explicit session/load identities fail before
    //    init, session/new fallback, setup, or prompt (strict_resume false+true).
    for (idx, load_result) in [
        json!({"sessionId": "FOREIGN_LOAD_ID"}),
        json!({"sessionId": null}),
        json!({"sessionId": ""}),
        json!({"sessionId": "   "}),
        json!({"sessionId": 99}),
        json!({"sessionId": " resume-expected "}),
        json!(42),
    ]
    .into_iter()
    .enumerate()
    {
        for strict in [false, true] {
            let name = format!("bad-load-{idx}-{strict}");
            let (code, out, records) = run_raw(
                &name,
                AcpAgent::Mcode,
                PermissionPolicy::Worker,
                Some("resume-expected"),
                strict,
                json!({"load_result": load_result}),
            );
            assert_eq!(code, 1, "{name}: {out}");
            assert!(!out.contains("FOREIGN_LOAD_ID"), "{name}: {out}");
            assert!(!out.contains("resume-expected"), "{name}: {out}");
            assert!(!out.contains("event\":\"init"), "{name}: {out}");
            assert!(
                !records.iter().any(|r| matches!(
                    r["method"].as_str(),
                    Some(
                        "session/new"
                            | "session/set_config_option"
                            | "session/set_model"
                            | "session/prompt"
                    )
                )),
                "{name}: must not fallback, configure, or prompt: {records:?}"
            );
        }
    }

    // 7. Missing-session fallback and strict_resume are preserved.
    let (code, out, records) = run_raw(
        "missing-load-fallback",
        AcpAgent::Agy,
        PermissionPolicy::Worker,
        Some("stale-id"),
        false,
        json!({
            "session_id": "fresh-after-missing",
            "load_error": {"code": -32000, "message": "unknown session"},
            "reply_text": "FALLBACK_OK",
        }),
    );
    assert_eq!(code, 0, "{out}");
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/load")
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/new")
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/prompt")
            .count(),
        1
    );

    let (code, out, records) = run_raw(
        "missing-load-strict",
        AcpAgent::Agy,
        PermissionPolicy::Worker,
        Some("stale-id"),
        true,
        json!({
            "load_error": {"code": -32002, "message": "session not found"},
        }),
    );
    assert_eq!(code, 1, "{out}");
    let strict_result: serde_json::Value = out
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
        .find(|v| v["event"] == "result")
        .unwrap();
    assert_eq!(strict_result["result"]["code"], "session_not_found");
    assert!(
        !records
            .iter()
            .any(|r| matches!(r["method"].as_str(), Some("session/new" | "session/prompt"))),
        "{records:?}"
    );

    // 8. Malformed resume session IDs fail before spawning the ACP process.
    for (idx, bad_resume) in ["", "   ", "BAD_RESUME space", "BAD_RESUME\nline"]
        .into_iter()
        .enumerate()
    {
        let name = format!("bad-resume-{idx}");
        let (code, out, records) = run_raw(
            &name,
            AcpAgent::Agy,
            PermissionPolicy::Worker,
            Some(bad_resume),
            false,
            json!({"session_id": "never-started"}),
        );
        assert_eq!(code, 1, "{name}: {out}");
        assert!(!out.contains("BAD_RESUME"), "{name}: {out}");
        assert!(
            records.is_empty(),
            "{name}: must not spawn ACP peer for malformed resume id: {records:?}"
        );
    }
}

/// A confined one-shot has no host MCP server, so under `Reviewer` every MCP tool
/// is refused once, even one that names the `host` or an allowed user server.
/// Built-in inspection stays allowed, and `DenyAll` still cancels.
#[cfg(unix)]
#[test]
fn one_shot_reviewer_without_host_mcp_refuses_mcp_tools_and_allows_inspection() {
    use polyclave_adapters::acp::{
        run_acp_one_shot_bridge, AcpAgent, AcpBridgeOptions, BridgeControl, OneShotLaunch,
    };
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let agent = dir.path().join("fake-agy");
    std::fs::write(
        &agent,
        r#"#!/usr/bin/env python3
import json, os, sys
def send(m):
    sys.stdout.write(json.dumps(m) + "\n"); sys.stdout.flush()
OPTIONS = [{"kind": k, "optionId": k} for k in ("allow_always", "allow_once", "reject_always", "reject_once")]
CALLS = [
    {"toolCallId": "c0", "kind": "other", "title": "read_repo_file", "_meta": {"mcpServer": "host"}},
    {"toolCallId": "c1", "kind": "other", "title": "recall", "name": "mcp__hindsight__recall"},
    {"toolCallId": "c2", "kind": "execute", "title": "run_command", "rawInput": {"command": "true"}},
    {"toolCallId": "c3", "kind": "edit", "title": "write_to_file"},
]
answers = []
prompt_id = None
def ask():
    send({"jsonrpc": "2.0", "id": 900 + len(answers), "method": "session/request_permission",
          "params": {"sessionId": "s1", "options": OPTIONS, "toolCall": CALLS[len(answers)]}})
for line in sys.stdin:
    m = json.loads(line)
    method = m.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        prompt_id = m["id"]
        ask()
    elif m.get("id") == 900 + len(answers):
        outcome = m["result"]["outcome"]
        answers.append(outcome.get("optionId", outcome["outcome"]))
        if len(answers) < len(CALLS):
            ask()
        else:
            send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": "answers=" + ",".join(answers) + ";"}}}})
            send({"jsonrpc": "2.0", "id": prompt_id, "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();
    std::fs::set_permissions(&agent, std::fs::Permissions::from_mode(0o700)).unwrap();
    let scratch = dir.path().join("scratch");
    let data_dir = dir.path().join("home");
    let cwd = dir.path().join("worktree");
    for path in [&scratch, &data_dir, &cwd] {
        std::fs::create_dir_all(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    for (policy, expected) in [
        (
            PermissionPolicy::Reviewer,
            "reject_once,reject_once,allow_once,reject_once",
        ),
        (
            PermissionPolicy::DenyAll,
            "cancelled,cancelled,cancelled,cancelled",
        ),
    ] {
        let opts = AcpBridgeOptions {
            agent: AcpAgent::Agy,
            executable: agent.clone(),
            data_dir: data_dir.clone(),
            cwd: cwd.clone(),
            add_dirs: Vec::new(),
            model: None,
            reasoning_effort: None,
            resume: None,
            mcp_url: None,
            permission_policy: policy,
            strict_resume: false,
        };
        let mut out = Vec::new();
        let code = run_acp_one_shot_bridge(
            &opts,
            "review",
            &mut out,
            BridgeControl {
                timeout: Some(std::time::Duration::from_secs(60)),
                cancel: None,
            },
            &OneShotLaunch {
                program: agent.clone(),
                args: Vec::new(),
                scratch: scratch.clone(),
            },
        );
        let out = String::from_utf8(out).unwrap();
        assert_eq!(code, 0, "{policy:?}: {out}");
        assert!(
            out.contains(&format!("answers={expected};")),
            "{policy:?}: {out}"
        );
    }
}
