use crate::{
    hub_api::Hub,
    lead_http::{http_json_call, read_http_response, DEFAULT_HTTP_TIMEOUT},
    lead_mcp::{parse_loopback_port, serve_stdio, LeadMcpConfig},
    lead_mcp_tools::{wait_runs_with_poll_timeout, WaitRunsArgs},
};
use polyclave_core::{
    mirror::MirrorManager,
    runner::{RunnerConfig, TurnRunner},
    runs::RunManager,
};
use polyclave_store::Store;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, BufReader, Cursor, Read, Write},
    net::{Ipv4Addr, TcpListener},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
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
            if path == "/api/runs/r_slow" {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n");
                for _ in 0..30 {
                    if stream.write_all(b" ").is_err() {
                        break;
                    }
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(80));
                }
                continue;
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

struct ChannelBufReader {
    rx: mpsc::Receiver<String>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for ChannelBufReader {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        let src = self.fill_buf()?;
        let n = src.len().min(dst.len());
        dst[..n].copy_from_slice(&src[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl BufRead for ChannelBufReader {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.pos >= self.buf.len() {
            self.buf.clear();
            self.pos = 0;
            if let Ok(line) = self.rx.recv() {
                self.buf.extend_from_slice(line.as_bytes());
            }
        }
        Ok(&self.buf[self.pos..])
    }

    fn consume(&mut self, amt: usize) {
        self.pos += amt;
    }
}

struct ChannelLineWriter {
    tx: mpsc::Sender<Value>,
    pending: Vec<u8>,
}

impl Write for ChannelLineWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        while let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line);
            if let Ok(val) = serde_json::from_str::<Value>(text.trim()) {
                let _ = self.tx.send(val);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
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
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\nnot-json\n",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize"}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"does/not_exist"}),
        json!({"jsonrpc":"1.0","id":4,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":{"bad":true},"method":"ping"}),
        json!({"jsonrpc":"2.0","id":5,"method":"ping","params":42}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized","params":42}),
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
    assert_eq!(replies.len(), 9);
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
    assert_eq!(replies[6]["error"]["code"], -32600);
    assert_eq!(replies[7]["error"]["code"], -32600);
    assert_eq!(replies[8]["error"]["code"], -32700);
}

#[test]
fn http_response_parser_handles_chunked_and_rejects_malformed_framing() {
    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n7\r\n{\"ok\":t\r\n4\r\nrue}\r\n0\r\nX-Trailer: 1\r\n\r\n";
    let mut r = BufReader::new(Cursor::new(&chunked[..]));
    let (status, body) = read_http_response(&mut r).unwrap();
    assert_eq!(status, 200);
    assert_eq!(body, "{\"ok\":true}");

    let huge_trailer = format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n{}\r\n",
        "X-T: 1234567890\r\n".repeat(1200)
    );
    let bad_cases: Vec<&[u8]> = vec![
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 4\r\n\r\n{}",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: notchunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n{}",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}XX0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nMalformedTrailerWithoutColon\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nName : value\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nName: val\x01ue\r\n\r\n",
        b"HTTP/2 200 OK\r\nContent-Length: 2\r\n\r\n{}",
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{}",
        huge_trailer.as_bytes(),
    ];
    for raw in bad_cases {
        let mut cursor = BufReader::new(Cursor::new(raw));
        assert!(read_http_response(&mut cursor).is_err());
    }
}

#[test]
fn lead_mcp_runs_ticket_dispatch_wait_auth_rotation_validation_and_deadline() {
    let tmp = tempfile::tempdir().unwrap();
    let auth_file = crate::local_auth_path(tmp.path());
    let cred_a = "unit-fixture-alpha-1111";
    let cred_b = "unit-fixture-beta-2222";
    std::fs::write(&auth_file, format!("{cred_a}\n")).unwrap();

    let poll_count = Arc::new(AtomicUsize::new(0));
    let flake_count = Arc::new(AtomicUsize::new(0));
    let seen_calls = Arc::new(Mutex::new(Vec::<(String, String, String, String)>::new()));
    let pc = poll_count.clone();
    let fc = flake_count.clone();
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
            ("GET", "/api/runs/r_flake") => {
                let n = fc.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    // Exceed the 150ms per-poll timeout on attempt 1, then succeed on attempt 2.
                    thread::sleep(Duration::from_millis(260));
                }
                (
                    200,
                    json!({"run": {"id": "r_flake", "status": "done", "result_sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "observed_sha": null, "detail": null}})
                        .to_string(),
                )
            }
            ("GET", "/api/runs/r_forever") => (
                200,
                json!({"run": {"id": "r_forever", "status": "running", "result_sha": null, "observed_sha": null, "detail": null}})
                    .to_string(),
            ),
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
        ],
    );
    assert_eq!(replies.len(), 4);
    for r in &replies {
        assert_eq!(r["result"]["isError"], false, "unexpected error: {r}");
    }
    let sessions_text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!sessions_text.contains(cred_a));
    assert!(sessions_text.contains("[REDACTED]"));

    let wait_body: Value =
        serde_json::from_str(replies[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(wait_body["completed"], true);
    assert_eq!(wait_body["runs"][0]["status"], "done");
    assert!(poll_count.load(Ordering::SeqCst) >= 2);

    // Every invalid call below must fail before issuing any HTTP request.
    let calls_before_invalid = seen_calls.lock().unwrap().len();
    let invalid = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"list_tickets","arguments":{"unexpected":1}}}),
            json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"get_run","arguments":{"run_id":"../evil"}}}),
            json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"dispatch_run","arguments":{"hub_session_id":"s1","ticket_id":"t1","vendor":"bogus","repo_cwd":"/tmp/repo","base_branch":"main","instructions":"x"}}}),
            json!({"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"dispatch_run","arguments":{"hub_session_id":"s1","ticket_id":"t1","vendor":"agy","reasoning_effort":"turbo","repo_cwd":"/tmp/repo","base_branch":"main","instructions":"x"}}}),
            json!({"jsonrpc":"2.0","id":14,"method":"tools/call","params":{"name":"dispatch_run","arguments":{"hub_session_id":"s1","ticket_id":"t1","vendor":"agy","model":null,"repo_cwd":"/tmp/repo","base_branch":"main","instructions":"x"}}}),
            json!({"jsonrpc":"2.0","id":15,"method":"tools/call","params":{"name":"open_pr_gate","arguments":{"run_id":"r1","reviewers":123}}}),
            json!({"jsonrpc":"2.0","id":16,"method":"tools/call","params":{"name":"open_pr_gate","arguments":{"run_id":"r1","hub_session_id":"a/b"}}}),
            json!({"jsonrpc":"2.0","id":17,"method":"tools/call","params":{"name":"open_pr_gate","arguments":{"run_id":"r1","review_mode":"bogus"}}}),
            json!({"jsonrpc":"2.0","id":18,"method":"tools/call","params":{"name":"approve_pr_gate","arguments":{"gate_id":"g1","expected_sha":"not-a-sha"}}}),
            json!({"jsonrpc":"2.0","id":19,"method":"tools/call","params":{"name":"resolve_run","arguments":{"run_id":"r1","decision":"ship_it","note":"n"}}}),
        ],
    );
    for r in &invalid {
        assert_eq!(r["result"]["isError"], true, "expected error: {r}");
    }
    assert_eq!(
        seen_calls.lock().unwrap().len(),
        calls_before_invalid,
        "invalid arguments must not trigger HTTP requests"
    );

    // A single poll timeout does NOT end a longer wait while overall budget remains.
    let cancel_false = AtomicBool::new(false);
    let flaked = wait_runs_with_poll_timeout(
        &cfg,
        &WaitRunsArgs {
            ids: vec!["r_flake".to_owned()],
            timeout_secs: 3,
            poll_ms: 50,
        },
        &cancel_false,
        Duration::from_millis(150),
    )
    .unwrap();
    assert_eq!(flaked["completed"], true);
    assert_eq!(flaked["runs"][0]["status"], "done");
    assert!(flake_count.load(Ordering::SeqCst) >= 2);

    // Trickling peer in wait_runs hits absolute deadline and preserves already-polled runs.
    let started = Instant::now();
    let slow_wait = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r1","r_slow"],"timeout_secs":1,"poll_interval_ms":50}}}),
        ],
    );
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(slow_wait[0]["result"]["isError"], false);
    let partial: Value = serde_json::from_str(
        slow_wait[0]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(partial["completed"], false);
    assert_eq!(partial["runs"][0]["id"], "r1");
    assert_eq!(partial["runs"][0]["status"], "done");
    assert_eq!(partial["runs"][1]["id"], "r_slow");
    assert_eq!(partial["runs"][1]["status"], "unknown");

    // Non-blocking stdio: a ping sent during a 30s wait_runs responds immediately,
    // and notifications/cancelled aborts the wait promptly.
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let cfg_conc = cfg.clone();
    let srv_thread = thread::spawn(move || {
        let mut reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg_conc, &mut reader, &mut writer).unwrap();
    });
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":101,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r_forever"],"timeout_secs":30,"poll_interval_ms":100}}})
        ))
        .unwrap();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":102,"method":"ping"})
        ))
        .unwrap();
    let ping_reply = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(ping_reply["id"], 102);
    assert_eq!(ping_reply["result"], json!({}));

    let cancel_started = Instant::now();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":101}})
        ))
        .unwrap();
    let cancelled_reply = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(cancelled_reply["id"], 101);
    assert_eq!(cancelled_reply["error"]["code"], -32800);
    assert!(cancel_started.elapsed() < Duration::from_secs(2));
    drop(in_tx);
    srv_thread.join().unwrap();

    // Credential rotation and error redaction.
    std::fs::write(&auth_file, format!("{cred_b}\n")).unwrap();
    let rotated = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"extend_ticket","arguments":{"ticket_id":"t1","add_runs":4}}}),
            json!({"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":"resolve_run","arguments":{"run_id":"r1","decision":"fail","note":"test"}}}),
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
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
    );
    handle.join().unwrap();
}

#[tokio::test]
async fn lead_mcp_real_router_preserves_busy_hub_and_handles_auth_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    store.builtin_profiles().unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    store
        .write(move |db| {
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'builtin-hub','default','2026-12-01T00:00:00Z')",
                [&repo_str],
            )?;
            Ok(())
        })
        .unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let mcp_placeholder = format!("http://{}:1/mcp", Ipv4Addr::LOCALHOST);
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "lead-router-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: mcp_placeholder,
            codex: "offline".into(),
            claude: "offline".into(),
            claude_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = tokio::sync::broadcast::channel(64);
    let hub = Hub::new(
        store.clone(),
        runs.clone(),
        runner.clone(),
        "lead-router-host".into(),
        dir.path().to_path_buf(),
        stream.clone(),
    )
    .await
    .unwrap();

    // Claim and authorize an active Hub turn before create_ticket runs.
    store.hub_enqueue("hub", "busy-turn", "working").unwrap();
    let claim = store
        .hub_claim("hub", "lead-router-host", "boot-1")
        .unwrap()
        .unwrap();
    store.hub_authorize(claim.id, None).unwrap();

    // Seed a settled Run backed by a real mirror commit so get_run + wait_runs work end-to-end.
    let run_git = {
        let git_ok = |args: &[&str]| {
            let st = std::process::Command::new("git")
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap();
            assert!(st.success(), "git {:?} failed", args);
        };
        git_ok(&["init", "-b", "main", "--template="]);
        git_ok(&["config", "user.name", "Fixture"]);
        git_ok(&["config", "user.email", "fixture@example.invalid"]);
        std::fs::write(repo.join("README.md"), "seed\n").unwrap();
        git_ok(&["add", "."]);
        git_ok(&["commit", "-m", "seed"]);
        MirrorManager::new(dir.path())
            .unwrap()
            .admit(&repo, "ra0000ad1", "main")
            .unwrap()
    };
    store
        .write({
            let repo_str = repo.to_str().unwrap().to_owned();
            let mirror_str = run_git.mirror.to_str().unwrap().to_owned();
            let sha = run_git.base.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w1','Worker','worker','codex',?1,'builtin-hub','default','2026-12-01T00:00:00Z')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES('t_seed','hub',?1,'Seed','{\"goal\":\"g\",\"allowed_paths\":[\"crates\"]}','explicit_user',4,1,'active','2026-12-01T00:00:00Z','2026-12-01T00:00:00Z')",
                    [&repo_str],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,result_sha,status,created_at,updated_at)
                     VALUES('ra0000ad1','t_seed','hub','w1','req-seed',?1,'codex','default','check',?2,'main',?3,NULL,'failed','2026-12-01T00:00:00Z','2026-12-01T00:00:00Z')",
                    rusqlite::params![repo_str, mirror_str, sha],
                )?;
                Ok(())
            }
        })
        .unwrap();

    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let cred = "router-fixture-token-9999";
    std::fs::write(crate::local_auth_path(dir.path()), format!("{cred}\n")).unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs,
            runner,
            stream,
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store(cred.to_owned(), port, Some(store.clone())),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let replies = tokio::task::spawn_blocking(move || {
        run_rpc(
            &cfg,
            &[
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}}),
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_ticket","arguments":{"session_id":"hub","title":"Real Router Ticket","goal":"Verify basis_only","allowed_paths":["crates"],"max_runs":3}}}),
                json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"list_tickets","arguments":{}}}),
                json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_run","arguments":{"run_id":"ra0000ad1"}}}),
                json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["ra0000ad1"],"timeout_secs":5,"poll_interval_ms":50}}}),
            ],
        )
    })
    .await
    .unwrap();

    for r in &replies {
        assert_eq!(r["result"]["isError"], false, "{r}");
    }
    let ticket: Value =
        serde_json::from_str(replies[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let ticket_id = ticket["id"].as_str().unwrap().to_owned();
    let wait_val: Value =
        serde_json::from_str(replies[4]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(wait_val["completed"], true);
    assert_eq!(wait_val["runs"][0]["status"], "failed");

    // Verify exact turn identity, status, and zero queued messages.
    assert!(store.hub_idle_sessions().unwrap().is_empty());
    let (turn_status, queued_count): (String, i64) = store
        .read({
            let turn_id = claim.id;
            move |db| {
                let status: String =
                    db.query_row("SELECT status FROM turns WHERE id=?1", [turn_id], |r| {
                        r.get(0)
                    })?;
                let queued: i64 = db.query_row(
                    "SELECT COUNT(*) FROM messages WHERE session_id='hub' AND queued=1",
                    [],
                    |r| r.get(0),
                )?;
                Ok((status, queued))
            }
        })
        .unwrap();
    assert_eq!(turn_status, "running");
    assert_eq!(queued_count, 0);

    // Extending the created ticket via real router works.
    let cfg_ok = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let ext = tokio::task::spawn_blocking(move || {
        run_rpc(
            &cfg_ok,
            &[json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"extend_ticket","arguments":{"ticket_id":ticket_id,"add_runs":2}}})],
        )
    })
    .await
    .unwrap();
    assert_eq!(ext[0]["result"]["isError"], false, "{}", ext[0]);

    // Wrong auth file -> 401 refusal without leaking credential, then restoring valid auth succeeds.
    let wrong_cred = "wrong-token-0000";
    std::fs::write(
        crate::local_auth_path(dir.path()),
        format!("{wrong_cred}\n"),
    )
    .unwrap();
    let cfg_bad = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let refused = tokio::task::spawn_blocking(move || {
        run_rpc(
            &cfg_bad,
            &[json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}})],
        )
    })
    .await
    .unwrap();
    assert_eq!(refused[0]["result"]["isError"], true);
    let msg = refused[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(msg.contains("HTTP 401"), "got {msg}");
    assert!(!msg.contains(wrong_cred));

    std::fs::write(crate::local_auth_path(dir.path()), format!("{cred}\n")).unwrap();
    let cfg_restored = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let ok_again = tokio::task::spawn_blocking(move || {
        run_rpc(
            &cfg_restored,
            &[json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}})],
        )
    })
    .await
    .unwrap();
    assert_eq!(ok_again[0]["result"]["isError"], false, "{}", ok_again[0]);

    srv.abort();
    hub.close().await;
}
