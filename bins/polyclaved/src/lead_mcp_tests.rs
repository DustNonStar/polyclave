use crate::{
    lead_http::{http_json_call, read_http_response, DEFAULT_HTTP_TIMEOUT},
    lead_mcp::{parse_loopback_port, serve_stdio, LeadMcpConfig},
};
use serde_json::{json, Value};
use std::{
    io::{BufReader, Cursor, Read, Write},
    net::{Ipv4Addr, TcpListener},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
};

fn spawn_mock_daemon(
    handler: impl Fn(&str, &str, &str, &str) -> (u16, String) + Send + Sync + 'static,
) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    let port = listener.local_addr().unwrap().port();
    let handler = Arc::new(handler);
    let handle = thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut header_end = None;
            let mut content_len = 0usize;
            loop {
                let n = match stream.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                buf.extend_from_slice(&tmp[..n]);
                if header_end.is_none() {
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(pos + 4);
                        let hdr = String::from_utf8_lossy(&buf[..pos]);
                        for line in hdr.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(end) = header_end {
                    if buf.len() >= end + content_len {
                        break;
                    }
                }
            }
            let Some(end) = header_end else { continue };
            let hdr = String::from_utf8_lossy(&buf[..end - 4]);
            let mut lines = hdr.lines();
            let first = lines.next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("");
            let path = parts.next().unwrap_or("");
            let auth = lines
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("authorization")
                        .then(|| v.trim().to_owned())
                })
                .unwrap_or_default();
            let body = String::from_utf8_lossy(&buf[end..end + content_len]).into_owned();
            if path == "/__shutdown" {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
                break;
            }
            let (status, resp_body) = handler(method, path, &auth, &body);
            let resp = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                resp_body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });
    (port, handle)
}

fn run_rpc(config: &LeadMcpConfig, lines: &[Value]) -> Vec<Value> {
    let mut input = String::new();
    for l in lines {
        input.push_str(&l.to_string());
        input.push('\n');
    }
    let mut reader = Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    serve_stdio(config, &mut reader, &mut out).expect("serve_stdio");
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn loopback_url_validation_rejects_remote_and_malformed_hosts() {
    let local_ip = format!("http://{}:4310", Ipv4Addr::LOCALHOST);
    assert_eq!(parse_loopback_port(&local_ip).unwrap(), 4310);
    assert_eq!(parse_loopback_port("http://localhost:4310/").unwrap(), 4310);
    assert!(parse_loopback_port("https://localhost:4310").is_err());
    assert!(parse_loopback_port("http://remote-host:4310").is_err());
    assert!(parse_loopback_port("http://localhost:4310/api").is_err());
    assert!(parse_loopback_port("http://localhost:0").is_err());
}

#[test]
fn stdio_protocol_handles_initialize_list_unknown_invalid_and_parse_error() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: tmp.path().to_path_buf(),
    };
    let input = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\nnot-json\n",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"does/not_exist"}),
        json!({"jsonrpc":"1.0","id":4,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":{"bad":true},"method":"ping"}),
        json!([1, 2, 3]),
    );
    let mut reader = Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    serve_stdio(&cfg, &mut reader, &mut out).unwrap();
    let replies: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 7);
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(
        replies[0]["result"]["serverInfo"]["name"],
        "polyclave-lead-mcp"
    );
    assert_eq!(replies[1]["id"], 2);
    let names: Vec<&str> = replies[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"create_ticket"));
    assert!(names.contains(&"dispatch_run"));
    assert!(names.contains(&"wait_runs"));
    assert_eq!(replies[2]["error"]["code"], -32601);
    assert_eq!(replies[3]["error"]["code"], -32600);
    assert_eq!(replies[4]["error"]["code"], -32600);
    assert_eq!(replies[5]["error"]["code"], -32600);
    assert_eq!(replies[6]["error"]["code"], -32700);
}

#[test]
fn http_response_parser_handles_chunked_and_rejects_malformed_framing() {
    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"ok\":t\r\n4\r\nrue}\r\n0\r\nX-Trailer: 1\r\n\r\n";
    let mut r = BufReader::new(Cursor::new(&chunked[..]));
    let (status, body) = read_http_response(&mut r).unwrap();
    assert_eq!(status, 200);
    assert_eq!(body, "{\"ok\":true}");

    let both =
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n";
    let mut r2 = BufReader::new(Cursor::new(&both[..]));
    assert!(read_http_response(&mut r2).is_err());

    let conflicting = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\n{}";
    let mut r3 = BufReader::new(Cursor::new(&conflicting[..]));
    assert!(read_http_response(&mut r3).is_err());

    let bad_status = b"HTTP/2 200 OK\r\nContent-Length: 2\r\n\r\n{}";
    let mut r4 = BufReader::new(Cursor::new(&bad_status[..]));
    assert!(read_http_response(&mut r4).is_err());

    let truncated = b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{}";
    let mut r5 = BufReader::new(Cursor::new(&truncated[..]));
    assert!(read_http_response(&mut r5).is_err());
}

#[test]
fn lead_mcp_runs_ticket_dispatch_wait_auth_rotation_and_redacts_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let auth_file = crate::local_auth_path(tmp.path());
    let cred_a = "unit-fixture-alpha-1111";
    let cred_b = "unit-fixture-beta-2222";
    std::fs::write(&auth_file, format!("{cred_a}\n")).unwrap();

    let poll_count = Arc::new(AtomicUsize::new(0));
    let seen_calls = Arc::new(Mutex::new(Vec::<(String, String, String, String)>::new()));
    let pc = poll_count.clone();
    let sc = seen_calls.clone();

    let (port, handle) = spawn_mock_daemon(move |method, path, auth, body| {
        sc.lock().unwrap().push((
            method.to_owned(),
            path.to_owned(),
            auth.to_owned(),
            body.to_owned(),
        ));
        match (method, path) {
            ("GET", "/api/sessions") => (
                200,
                json!([{"id": "s1", "name": "polyclave", "echo": format!("leaked {cred_a}")}])
                    .to_string(),
            ),
            ("POST", "/api/sessions/s1/messages") => {
                let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                assert_eq!(parsed["basis_only"], true);
                (200, json!({"id": 42}).to_string())
            }
            ("POST", "/api/sessions/s1/tickets") => {
                (200, json!({"id": "t1", "status": "active"}).to_string())
            }
            ("POST", "/api/runs") => (200, json!({"id": "r1", "status": "pending"}).to_string()),
            ("GET", "/api/runs/r1") => {
                let n = pc.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    (
                        200,
                        json!({"run": {"id": "r1", "status": "running", "result_sha": null, "observed_sha": null, "detail": null}})
                            .to_string(),
                    )
                } else {
                    (
                        200,
                        json!({"run": {"id": "r1", "status": "done", "result_sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "observed_sha": null, "detail": null}})
                            .to_string(),
                    )
                }
            }
            ("POST", "/api/tickets/t1/extend") => {
                if auth != format!("Bearer {cred_b}") {
                    (401, format!("unauthorized {cred_a}"))
                } else {
                    (200, json!({"id": "t1", "max_runs": 10}).to_string())
                }
            }
            ("POST", "/api/runs/r1/resolve") => (409, format!("refused with {auth}")),
            _ => (404, "not found".to_owned()),
        }
    });

    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };

    let replies = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_ticket","arguments":{"session_id":"s1","title":"Task A","goal":"Wire agy","allowed_paths":["crates","bins"],"max_runs":6}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"dispatch_run","arguments":{"hub_session_id":"s1","ticket_id":"t1","vendor":"agy","model":"gemini-pro-orchestrator-neon","reasoning_effort":"medium","repo_cwd":"/tmp/repo","base_branch":"main","instructions":"Do Task A"}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r1"],"timeout_secs":5,"poll_interval_ms":50}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"get_run","arguments":{"run_id":"../evil"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"list_tickets","arguments":{"session_id":"s1","status":123}}}),
        ],
    );
    assert_eq!(replies.len(), 6);
    for r in &replies[..4] {
        assert_eq!(r["result"]["isError"], false, "unexpected error: {r}");
    }
    // Verify credential scrubbing in successful JSON responses too.
    let sessions_text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!sessions_text.contains(cred_a));
    assert!(sessions_text.contains("[REDACTED]"));

    let wait_body: Value =
        serde_json::from_str(replies[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(wait_body["completed"], true);
    assert_eq!(wait_body["runs"][0]["status"], "done");
    assert!(poll_count.load(Ordering::SeqCst) >= 2);

    // Invalid path segment and invalid optional parameter are rejected before HTTP.
    assert_eq!(replies[4]["result"]["isError"], true);
    assert_eq!(replies[5]["result"]["isError"], true);

    std::fs::write(&auth_file, format!("{cred_b}\n")).unwrap();
    let rotated = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"extend_ticket","arguments":{"ticket_id":"t1","add_runs":4}}}),
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"resolve_run","arguments":{"run_id":"r1","decision":"fail","note":"test"}}}),
        ],
    );
    assert_eq!(rotated[0]["result"]["isError"], false);
    assert_eq!(rotated[1]["result"]["isError"], true);
    let err_text = rotated[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(err_text.contains("HTTP 409"), "got {err_text}");
    assert!(!err_text.contains(cred_b), "leaked credential: {err_text}");
    assert!(
        err_text.contains("[REDACTED]"),
        "missing redaction: {err_text}"
    );

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred_b,
        None,
        DEFAULT_HTTP_TIMEOUT,
    );
    handle.join().unwrap();
}

#[test]
fn hub_record_basis_does_not_queue_turn_for_dispatch() {
    let tmp = tempfile::tempdir().unwrap();
    let store = polyclave_store::Store::open(tmp.path().join("store.db")).unwrap();
    store.builtin_profiles().unwrap();
    store
        .write(|db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('s-basis-test','Lead Basis','hub','/tmp/repo','builtin-hub','default','2026-12-01T00:00:00Z')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let msg = store
        .hub_record_basis(
            "s-basis-test",
            "req-basis-1",
            "External Lead recorded ticket basis",
        )
        .unwrap();
    assert!(!msg.queued);
    assert!(store.hub_idle_sessions().unwrap().is_empty());
    assert!(store
        .hub_claim("s-basis-test", "host-1", "boot-1")
        .unwrap()
        .is_none());
}
