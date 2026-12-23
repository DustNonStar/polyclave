use crate::{
    hub_api::Hub,
    lead_http::{http_json_call, read_http_response, set_on_body_read_hook, DEFAULT_HTTP_TIMEOUT},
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
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

mod ci_status;

struct BodyReadHookGuard;

#[test]
fn mcp_setup_parses_arguments_and_formats_config() {
    use crate::lead_mcp::{mcp_setup_config, parse_mcp_setup_args};
    use std::ffi::OsString;
    for flag in ["--help", "-h"] {
        assert!(parse_mcp_setup_args(&[OsString::from(flag)])
            .unwrap()
            .is_none());
    }
    assert!(parse_mcp_setup_args(&[OsString::from("--label")]).is_err());
    assert!(parse_mcp_setup_args(&[OsString::from("--unknown")]).is_err());
    let options = parse_mcp_setup_args(&["--label", "my lead", "--json"].map(OsString::from))
        .unwrap()
        .unwrap();
    assert_eq!(options.label, "my lead");
    assert!(options.json_output);
    let config = mcp_setup_config("/bin/polyclaved", "token", Some("4321"), Some("/state"));
    assert_eq!(
        config,
        json!({"command":"/bin/polyclaved", "args":["mcp-lead"], "env":{"POLYCLAVE_TOKEN":"token", "POLYCLAVE_PORT":"4321", "POLYCLAVE_STATE_DIR":"/state"}})
    );
    assert_eq!(
        mcp_setup_config("polyclaved", "token", None, None)["env"],
        json!({"POLYCLAVE_TOKEN":"token"})
    );
}

impl Drop for BodyReadHookGuard {
    fn drop(&mut self) {
        set_on_body_read_hook(None);
    }
}

fn spawn_mock_daemon(
    hold_release: Arc<(Mutex<bool>, Condvar)>,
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
            if path == "/api/runs/r_hold" {
                // Send headers then hold the declared body open until the test releases
                // the Condvar gate (zero fixed sleeps).
                let gate = hold_release.clone();
                thread::spawn(move || {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n");
                    let _ = stream.flush();
                    let (lock, cvar) = &*gate;
                    let mut released = lock.lock().unwrap();
                    while !*released {
                        released = cvar.wait(released).unwrap();
                    }
                });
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
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let cfg = config.clone();
    let srv = thread::spawn(move || {
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg, reader, &mut writer).expect("serve_stdio");
    });
    let mut replies = Vec::with_capacity(lines.len());
    for l in lines {
        in_tx.send(format!("{l}\n")).unwrap();
        replies.push(out_rx.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    drop(in_tx);
    srv.join().unwrap();
    replies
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
    let reader = Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    serve_stdio(&cfg, reader, &mut out).unwrap();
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
    assert!(replies[1]["result"]["tools"][0]["annotations"].is_object());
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

    let hold_release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(
        hold_release.clone(),
        move |method, path, auth, body| {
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
        },
    );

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
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg_conc, reader, &mut writer).unwrap();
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

    let wait_for_r_hold_body_read = |rx: &mpsc::Receiver<String>| {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let rem = deadline.saturating_duration_since(Instant::now());
            let path = rx
                .recv_timeout(rem)
                .expect("client should have parsed r_hold headers and entered body read");
            if path == "/api/runs/r_hold" {
                return;
            }
        }
    };

    // Synchronize directly on the client entering the post-header body-read path.
    let (body_tx, body_rx) = mpsc::channel::<String>();
    let _body_hook_guard = BodyReadHookGuard;
    set_on_body_read_hook(Some(body_tx));

    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":103,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r_hold"],"timeout_secs":30,"poll_interval_ms":100}}})
        ))
        .unwrap();
    wait_for_r_hold_body_read(&body_rx);
    let hold_cancel_started = Instant::now();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":103}})
        ))
        .unwrap();
    let hold_cancelled = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(hold_cancelled["id"], 103);
    assert_eq!(hold_cancelled["error"]["code"], -32800);
    assert!(
        hold_cancel_started.elapsed() < Duration::from_secs(1),
        "stalled in-flight post-header body read should cancel promptly"
    );

    // A stalled non-wait tool call (get_run on r_hold) must NOT block notifications/cancelled
    // for a concurrent wait_runs, and the stalled non-wait call itself can be cancelled.
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":104,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r_forever"],"timeout_secs":30,"poll_interval_ms":100}}})
        ))
        .unwrap();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":105,"method":"tools/call","params":{"name":"get_run","arguments":{"run_id":"r_hold"}}})
        ))
        .unwrap();
    wait_for_r_hold_body_read(&body_rx);
    let conc_cancel_started = Instant::now();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":104}})
        ))
        .unwrap();
    let conc_wait_cancelled = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(conc_wait_cancelled["id"], 104);
    assert_eq!(conc_wait_cancelled["error"]["code"], -32800);
    assert!(
        conc_cancel_started.elapsed() < Duration::from_secs(1),
        "wait_runs must cancel promptly even while a non-wait tool call is stalled"
    );
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":105}})
        ))
        .unwrap();
    let conc_tool_cancelled = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(conc_tool_cancelled["id"], 105);
    assert_eq!(conc_tool_cancelled["error"]["code"], -32800);

    // Same-session credential rotation and error redaction within the SAME open stdio session.
    set_on_body_read_hook(None);
    std::fs::write(&auth_file, format!("{cred_b}\n")).unwrap();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"extend_ticket","arguments":{"ticket_id":"t1","add_runs":4}}})
        ))
        .unwrap();
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":"resolve_run","arguments":{"run_id":"r1","decision":"fail","note":"test"}}})
        ))
        .unwrap();
    let rot_ok = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let rot_err = out_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(rot_ok["id"], 21);
    assert_eq!(rot_ok["result"]["isError"], false);
    assert_eq!(rot_err["id"], 22);
    assert_eq!(rot_err["result"]["isError"], true);
    let err_text = rot_err["result"]["content"][0]["text"].as_str().unwrap();
    assert!(err_text.contains("HTTP 409"), "got {err_text}");
    assert!(!err_text.contains(cred_b), "leaked credential: {err_text}");
    assert!(
        err_text.contains("[REDACTED]"),
        "missing redaction: {err_text}"
    );
    drop(in_tx);
    srv_thread.join().unwrap();

    // Closing stdin (EOF) cancels an active long wait promptly instead of blocking until deadline.
    let (eof_body_tx, eof_body_rx) = mpsc::channel::<String>();
    set_on_body_read_hook(Some(eof_body_tx));
    let (eof_in_tx, eof_in_rx) = mpsc::channel::<String>();
    let (eof_out_tx, _eof_out_rx) = mpsc::channel::<Value>();
    let cfg_eof = cfg.clone();
    let eof_thread = thread::spawn(move || {
        let reader = ChannelBufReader {
            rx: eof_in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: eof_out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg_eof, reader, &mut writer).unwrap();
    });
    eof_in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":201,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r_hold"],"timeout_secs":3600,"poll_interval_ms":100}}})
        ))
        .unwrap();
    wait_for_r_hold_body_read(&eof_body_rx);
    let eof_started = Instant::now();
    drop(eof_in_tx);
    eof_thread.join().unwrap();
    assert!(
        eof_started.elapsed() < Duration::from_secs(1),
        "closing stdin must cancel active waits promptly"
    );

    // Worker stdout write failure while stdin stays open must cancel active 3600s waits,
    // skip queued mutations, and return Err promptly without waiting for stdin EOF.
    struct FailingWriter;
    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken pipe"))
        }
    }
    let (bp_body_tx, bp_body_rx) = mpsc::channel::<String>();
    set_on_body_read_hook(Some(bp_body_tx));
    let (bp_in_tx, bp_in_rx) = mpsc::channel::<String>();
    let cfg_bp = cfg.clone();
    let bp_thread = thread::spawn(move || {
        let reader = ChannelBufReader {
            rx: bp_in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = FailingWriter;
        serve_stdio(&cfg_bp, reader, &mut writer)
    });
    bp_in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":301,"method":"tools/call","params":{"name":"wait_runs","arguments":{"run_ids":["r_hold"],"timeout_secs":3600,"poll_interval_ms":100}}})
        ))
        .unwrap();
    wait_for_r_hold_body_read(&bp_body_rx);
    let calls_before_bp = seen_calls.lock().unwrap().len();
    let bp_started = Instant::now();
    bp_in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":302,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}})
        ))
        .unwrap();
    bp_in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":303,"method":"tools/call","params":{"name":"extend_ticket","arguments":{"ticket_id":"t1","add_runs":4}}})
        ))
        .unwrap();
    let bp_res = bp_thread.join().unwrap();
    assert!(
        bp_started.elapsed() < Duration::from_secs(1),
        "worker write failure must shut down active waits even with stdin open"
    );
    assert_eq!(bp_res.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    let post_bp_paths: Vec<String> = seen_calls.lock().unwrap()[calls_before_bp..]
        .iter()
        .map(|(_, path, _, _)| path.clone())
        .collect();
    assert!(
        !post_bp_paths.iter().any(|p| p == "/api/tickets/t1/extend"),
        "queued mutation must not execute after stdout failure: {post_bp_paths:?}"
    );
    drop(bp_in_tx);
    drop(_body_hook_guard);

    *hold_release.0.lock().unwrap() = true;
    hold_release.1.notify_all();

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred_b,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn lead_mcp_wait_runs_uses_long_poll_and_falls_back_on_404() {
    for fallback in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(crate::local_auth_path(tmp.path()), "test-token\n").unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded = calls.clone();
        let (port, handle) = spawn_mock_daemon(
            Arc::new((Mutex::new(false), Condvar::new())),
            move |_, path, _, _| {
                recorded.lock().unwrap().push(path.to_owned());
                if path.starts_with("/api/runs/wait?") {
                    if fallback {
                        (404, "not found".into())
                    } else {
                        (200, json!({"timed_out":false,"runs":[{"id":"r00000001","status":"done"}],"missing_ids":[]}).to_string())
                    }
                } else {
                    (
                        200,
                        json!({"run":{"id":"r00000001","status":"done"}}).to_string(),
                    )
                }
            },
        );
        let config = LeadMcpConfig {
            port,
            state_dir: tmp.path().to_owned(),
        };
        let result = crate::lead_mcp_tools::dispatch_wait_runs(
            &config,
            &json!({"run_ids":["r00000001"],"timeout_secs":5,"poll_interval_ms":1000}),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["completed"], true);
        assert_eq!(result["runs"][0]["status"], "done");
        let paths = calls.lock().unwrap().clone();
        assert!(paths[0].starts_with("/api/runs/wait?ids=r00000001&timeout="));
        assert_eq!(paths.iter().any(|p| p == "/api/runs/r00000001"), fallback);
        let _ = http_json_call(
            port,
            "GET",
            "/__shutdown",
            "test-token",
            None,
            Instant::now() + DEFAULT_HTTP_TIMEOUT,
            None,
        );
        handle.join().unwrap();
    }
}

#[test]
fn lead_mcp_wait_runs_handles_timeout_duplicates_partial_and_missing() {
    for scenario in ["timeout", "duplicates", "partial", "missing", "many"] {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(crate::local_auth_path(tmp.path()), "test-token\n").unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let recorded = calls.clone();
        let (port, handle) = spawn_mock_daemon(
            Arc::new((Mutex::new(false), Condvar::new())),
            move |_, path, _, _| {
                if path == "/api/pr-gates" {
                    return (404, "not found".into());
                }
                let mut calls = recorded.lock().unwrap();
                calls.push(path.to_owned());
                let count = calls.len();
                drop(calls);
                let runs = match scenario {
                    "timeout" => {
                        let gate = (Mutex::new(false), Condvar::new());
                        let _guard = gate
                            .1
                            .wait_timeout(gate.0.lock().unwrap(), Duration::from_millis(1100))
                            .unwrap();
                        json!([{ "id": "r00000001", "status": "running" }])
                    }
                    "duplicates" => json!([{ "id": "r00000001", "status": "done" }]),
                    "partial" if count == 1 => json!([
                        { "id": "r00000001", "status": "done" },
                        { "id": "r00000002", "status": "running" }
                    ]),
                    "partial" => json!([{ "id": "r00000002", "status": "done" }]),
                    "many" => {
                        let ids = path
                            .split("ids=")
                            .nth(1)
                            .unwrap()
                            .split('&')
                            .next()
                            .unwrap();
                        json!(ids
                            .split(',')
                            .map(|id| json!({"id": id, "status": "done"}))
                            .collect::<Vec<_>>())
                    }
                    _ => json!([]),
                };
                let missing = if scenario == "missing" {
                    json!(["r00000001"])
                } else {
                    json!([])
                };
                (200, json!({"timed_out": scenario == "timeout", "runs": runs, "missing_ids": missing}).to_string())
            },
        );
        let config = LeadMcpConfig {
            port,
            state_dir: tmp.path().to_owned(),
        };
        let ids = match scenario {
            "duplicates" => vec!["r00000001".to_owned(), "r00000001".to_owned()],
            "partial" => vec!["r00000001".to_owned(), "r00000002".to_owned()],
            "many" => (0..65).map(|i| format!("r{i:08x}")).collect(),
            _ => vec!["r00000001".to_owned()],
        };
        let result = crate::lead_mcp_tools::dispatch_wait_runs(
            &config,
            &json!({"run_ids": ids, "timeout_secs": if scenario == "timeout" { 1 } else { 5 }}),
            &AtomicBool::new(false),
        );
        let paths = calls.lock().unwrap().clone();
        match scenario {
            "timeout" => {
                let value = result.unwrap();
                assert_eq!(value["completed"], false);
                assert_eq!(value["runs"][0]["status"], "running");
            }
            "duplicates" => {
                let value = result.unwrap();
                assert_eq!(value["runs"][0]["status"], "done");
                assert_eq!(value["runs"][1]["status"], "done");
                assert_eq!(paths.len(), 1);
                assert!(paths[0].starts_with("/api/runs/wait?ids=r00000001&timeout="));
            }
            "partial" => {
                let value = result.unwrap();
                assert_eq!(value["completed"], true);
                assert_eq!(value["runs"][0]["status"], "done");
                assert_eq!(value["runs"][1]["status"], "done");
                assert_eq!(paths.len(), 2);
                assert!(paths[1].starts_with("/api/runs/wait?ids=r00000002&timeout="));
            }
            "missing" => assert_eq!(
                result.unwrap_err(),
                "Runs not found: [String(\"r00000001\")]"
            ),
            "many" => {
                let value = result.unwrap();
                assert_eq!(value["completed"], true);
                assert_eq!(value["runs"].as_array().unwrap().len(), 65);
                assert_eq!(paths.len(), 2);
                assert!(paths[1].starts_with("/api/runs/wait?ids=r00000040&timeout="));
            }
            _ => unreachable!(),
        }
        let _ = http_json_call(
            port,
            "GET",
            "/__shutdown",
            "test-token",
            None,
            Instant::now() + DEFAULT_HTTP_TIMEOUT,
            None,
        );
        handle.join().unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lead_mcp_real_router_preserves_busy_hub_and_handles_auth_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let repo_raw = dir.path().join("repo");
    std::fs::create_dir_all(&repo_raw).unwrap();
    let repo = polyclave_os::canonical_real_path(&repo_raw).unwrap();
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

    let fake_codex = dir.path().join(if cfg!(windows) {
        "fake-codex.cmd"
    } else {
        "fake-codex"
    });
    let script = if cfg!(windows) {
        "@echo off\r\nexit /b 0\r\n"
    } else {
        "#!/bin/sh\nexit 0\n"
    };
    std::fs::write(&fake_codex, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_codex, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let store = Store::open(dir.path().join("hub.db")).unwrap();
    store.builtin_profiles().unwrap();
    let repo_str = repo.to_str().unwrap().to_owned();
    store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub',?1,'builtin-hub','default','2026-12-01T00:00:00Z')",
                    [&repo_str],
                )?;
                Ok(())
            }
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
            codex: fake_codex,
            claude: "offline".into(),
            worker_isolation: None,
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

    // Run an actual controlled live Hub provider turn before create_ticket runs.
    struct ControlledLiveProvider {
        started: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
        release: tokio::sync::Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    }
    impl polyclave_hub::provider::HubModelProvider for ControlledLiveProvider {
        fn complete(
            &self,
            _request: polyclave_hub::provider::HubRequest,
            events: tokio::sync::broadcast::Sender<polyclave_hub::provider::ProviderEvent>,
        ) -> polyclave_hub::provider::ProviderFuture<'_> {
            Box::pin(async move {
                if let Some(tx) = self.started.lock().unwrap().take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release.lock().await.take() {
                    let _ = rx.await;
                }
                let _ = events.send(polyclave_hub::provider::ProviderEvent::Text("done".into()));
                let _ = events.send(polyclave_hub::provider::ProviderEvent::Finished);
                Ok(polyclave_hub::provider::HubReply {
                    text: "done".into(),
                    ..Default::default()
                })
            })
        }
    }
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    let provider = Arc::new(ControlledLiveProvider {
        started: Mutex::new(Some(started_tx)),
        release: tokio::sync::Mutex::new(Some(release_rx)),
    });
    let (live_turn_id, live_stop_flag, live_turn_handle) =
        hub.spawn_test_live_turn("hub", provider);
    tokio::time::timeout(Duration::from_secs(2), started_rx)
        .await
        .expect("controlled Hub provider should start executing")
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

    // Run list_sessions -> create_ticket -> list_tickets -> extend_ticket -> dispatch_run ->
    // get_run -> wait_runs -> 401 refusal -> restored auth inside ONE open stdio session.
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let srv_stdio = tokio::task::spawn_blocking(move || {
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg, reader, &mut writer).unwrap();
    });

    let call = |id: u64, name: &str, arguments: Value| -> Value {
        in_tx
            .send(format!(
                "{}\n",
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
            ))
            .unwrap();
        let reply = out_rx.recv_timeout(Duration::from_secs(15)).unwrap();
        assert_eq!(reply["id"], id);
        reply
    };

    let sessions_reply = call(1, "list_sessions", json!({}));
    assert_eq!(
        sessions_reply["result"]["isError"], false,
        "{sessions_reply}"
    );

    let ticket_reply = call(
        2,
        "create_ticket",
        json!({"session_id":"hub","title":"Real Router Ticket","goal":"Verify basis_only","allowed_paths":["README.md"],"max_runs":3}),
    );
    assert_eq!(ticket_reply["result"]["isError"], false, "{ticket_reply}");
    let ticket: Value = serde_json::from_str(
        ticket_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let ticket_id = ticket["id"].as_str().unwrap().to_owned();

    // Verify the live Hub provider turn was never cancelled, remains running, and no message was queued.
    assert!(!live_stop_flag.load(Ordering::SeqCst));
    assert!(!live_turn_handle.is_finished());
    assert!(store.hub_idle_sessions().unwrap().is_empty());
    let (turn_status, queued_count): (String, i64) = store
        .read({
            let turn_id = live_turn_id;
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

    // Release the live Hub turn and verify it completes normally without cancellation.
    let _ = release_tx.send(());
    let turn_res = tokio::time::timeout(Duration::from_secs(5), live_turn_handle)
        .await
        .expect("live Hub turn should complete")
        .unwrap();
    assert!(turn_res.is_ok(), "live Hub turn failed: {turn_res:?}");

    let list_tickets_reply = call(3, "list_tickets", json!({}));
    assert_eq!(
        list_tickets_reply["result"]["isError"], false,
        "{list_tickets_reply}"
    );

    let ext_reply = call(
        4,
        "extend_ticket",
        json!({"ticket_id":ticket_id,"add_runs":2}),
    );
    assert_eq!(ext_reply["result"]["isError"], false, "{ext_reply}");

    // Dispatch a real Run through the router, inspect it with get_run, and wait for it to settle.
    let dispatch_reply = call(
        5,
        "dispatch_run",
        json!({
            "hub_session_id": "hub",
            "ticket_id": ticket_id,
            "vendor": "codex",
            "repo_cwd": repo_str,
            "base_branch": "main",
            "instructions": "Real router dispatch test"
        }),
    );
    assert_eq!(
        dispatch_reply["result"]["isError"], false,
        "{dispatch_reply}"
    );
    let dispatched: Value = serde_json::from_str(
        dispatch_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let run_id = dispatched["id"].as_str().unwrap().to_owned();

    let get_reply = call(6, "get_run", json!({"run_id": run_id}));
    assert_eq!(get_reply["result"]["isError"], false, "{get_reply}");

    let wait_reply = call(
        7,
        "wait_runs",
        json!({"run_ids":[run_id],"timeout_secs":10,"poll_interval_ms":50}),
    );
    assert_eq!(wait_reply["result"]["isError"], false, "{wait_reply}");
    let wait_val: Value =
        serde_json::from_str(wait_reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(wait_val["completed"], true);

    // Same open stdio session: wrong auth file -> 401 refusal without leak, then restore valid auth -> succeeds.
    let wrong_cred = "wrong-token-0000";
    std::fs::write(
        crate::local_auth_path(dir.path()),
        format!("{wrong_cred}\n"),
    )
    .unwrap();
    let refused = call(8, "list_sessions", json!({}));
    assert_eq!(refused["result"]["isError"], true);
    let msg = refused["result"]["content"][0]["text"].as_str().unwrap();
    assert!(msg.contains("HTTP 401"), "got {msg}");
    assert!(!msg.contains(wrong_cred));

    std::fs::write(crate::local_auth_path(dir.path()), format!("{cred}\n")).unwrap();
    let ok_again = call(9, "list_sessions", json!({}));
    assert_eq!(ok_again["result"]["isError"], false, "{ok_again}");

    drop(in_tx);
    srv_stdio.await.unwrap();
    srv.abort();
    hub.close().await;
}

#[test]
fn lead_tool_list_sets_mcp_annotations() {
    let tools = crate::lead_mcp_tools::lead_tool_list();
    let arr = tools.as_array().expect("lead_tool_list must return array");
    assert_eq!(arr.len(), 27);
    for name in [
        "register_project",
        "list_projects",
        "set_project_hidden",
        "get_review_policy",
        "set_review_policy",
        "get_repo_scm",
        "set_repo_scm",
        "cancel_run",
        "get_control_mode",
        "set_control_mode",
        "preview_delivery",
        "run_privacy_scan",
        "push_branch",
        "get_ci_status",
    ] {
        assert_eq!(
            arr.iter().filter(|tool| tool["name"] == name).count(),
            1,
            "{name}"
        );
    }

    let read_only = [
        "list_attention",
        "list_sessions",
        "list_tickets",
        "get_run",
        "wait_runs",
        "get_pr_gate",
        "get_control_mode",
        "preview_delivery",
        "run_privacy_scan",
        "get_ci_status",
    ];
    let orchestration = [
        "create_ticket",
        "extend_ticket",
        "close_ticket",
        "dispatch_run",
        "resolve_run",
        "open_pr_gate",
    ];

    for tool in arr {
        let name = tool["name"].as_str().expect("tool name");
        let ann = tool["annotations"]
            .as_object()
            .unwrap_or_else(|| panic!("{name} missing annotations object"));
        assert_eq!(ann.len(), 4, "{name}");
        if [
            "register_project",
            "list_projects",
            "set_project_hidden",
            "get_review_policy",
            "set_review_policy",
            "get_repo_scm",
            "set_repo_scm",
        ]
        .contains(&name)
        {
            let read = ["list_projects", "get_review_policy", "get_repo_scm"].contains(&name);
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(read),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("idempotentHint").and_then(Value::as_bool),
                Some(true),
                "{name}"
            );
            assert_eq!(
                ann.get("openWorldHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            continue;
        }
        assert_eq!(
            ann.get("idempotentHint").and_then(Value::as_bool),
            Some(read_only.contains(&name) || name == "push_branch"),
            "{name}"
        );
        assert_eq!(
            ann.get("openWorldHint").and_then(Value::as_bool),
            Some(
                [
                    "open_pr_gate",
                    "approve_pr_gate",
                    "push_branch",
                    "get_ci_status"
                ]
                .contains(&name)
            ),
            "{name}"
        );
        if read_only.contains(&name) {
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(true),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
        } else if orchestration.contains(&name) {
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
        } else if name == "approve_pr_gate" {
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(true),
                "{name}"
            );
        } else if name == "cancel_run" {
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(true),
                "{name}"
            );
            assert_eq!(
                ann.get("idempotentHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("openWorldHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
        } else if name == "set_control_mode" {
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("idempotentHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("openWorldHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
        } else if name == "push_branch" {
            assert_eq!(
                ann.get("readOnlyHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("destructiveHint").and_then(Value::as_bool),
                Some(false),
                "{name}"
            );
            assert_eq!(
                ann.get("idempotentHint").and_then(Value::as_bool),
                Some(true),
                "{name}"
            );
            assert_eq!(
                ann.get("openWorldHint").and_then(Value::as_bool),
                Some(true),
                "{name}"
            );
        } else {
            panic!("unexpected tool in lead_tool_list: {name}");
        }
    }
}

#[test]
fn attention_building_and_notifications() {
    use crate::lead_mcp_tools::{build_attention, notify_attention};
    let runs = json!([
        {"id":"r1","status":"needs_review"},
        {"id":"r2","status":"failed","resolution":null},
        {"id":"r3","status":"failed","resolution":"confirm_failed"},
        {"id":"r4","status":"running"},
        {"id":"r5","status":"done"}
    ]);
    let gates = json!([
        {"id":"g1","run_id":"r1","status":"awaiting_human_approval"},
        {"id":"g2","run_id":"other","status":"escalated"}
    ]);
    let attention = build_attention(
        runs.as_array().unwrap(),
        gates.as_array().unwrap(),
        false,
        3,
    );
    assert_eq!(attention.len(), 4);
    assert_eq!(attention[2]["status"], "running");
    assert!(attention[2]["summary"].as_str().unwrap().contains("3"));
    assert_eq!(attention[3]["id"], "g1");
    let mut called = 0;
    assert_eq!(
        notify_attention(false, &attention, |_| {
            called += 1;
            Ok(())
        }),
        None
    );
    assert_eq!(
        notify_attention(true, &[], |_| {
            called += 1;
            Ok(())
        }),
        Some(false)
    );
    assert_eq!(
        notify_attention(true, &attention, |message| {
            called += 1;
            assert_eq!(message, "4 Polyclave items need attention");
            Ok(())
        }),
        Some(true)
    );
    assert_eq!(notify_attention(true, &attention, |_| Err(())), Some(false));
    assert_eq!(called, 1);
    assert!(build_attention(&[json!({"id":"r5","status":"done"})], &[], true, 1).is_empty());
    let more = build_attention(
        &[
            json!({"id":"r1","status":"interrupted"}),
            json!({"id":"r2","status":"pending"}),
        ],
        &[
            json!({"id":"g1","run_id":"r1","status":"scope_violation"}),
            json!({"id":"g2","run_id":"r1","status":"escalated"}),
            json!({"id":"g3","run_id":"r1","status":"failed"}),
            json!({"id":"g4","run_id":"r1","status":"failed","resolution":"done"}),
        ],
        false,
        2,
    );
    assert_eq!(more.len(), 5);
    assert!(crate::lead_mcp_tools::validate_wait_runs_args(
        &json!({"run_ids":["r1"],"notify":"yes"})
    )
    .is_err());
}

#[test]
fn attention_tools_use_daemon_routes_and_scrub() {
    let dir = tempfile::tempdir().unwrap();
    let credential = "private-value";
    std::fs::write(crate::local_auth_path(dir.path()), credential).unwrap();
    let (port, handle) = spawn_mock_daemon(
        Arc::new((Mutex::new(false), Condvar::new())),
        move |_, path, _, _| {
            if path == "/api/attention" {
                return (
                    200,
                    json!([{ "title": format!("pending {credential}") }]).to_string(),
                );
            }
            if path == "/api/pr-gates" {
                return (
                    200,
                    json!([{ "id":"g1", "run_id":"r1", "status":"awaiting_human_approval" }])
                        .to_string(),
                );
            }
            (
                200,
                json!({"runs":[{"id":"r1","status":"needs_review"}],"missing_ids":[]}).to_string(),
            )
        },
    );
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_owned(),
    };
    let cancel = AtomicBool::new(false);
    let result =
        crate::lead_mcp_tools::dispatch_wait_runs(&cfg, &json!({"run_ids":["r1"]}), &cancel)
            .unwrap();
    assert_eq!(result["attention"].as_array().unwrap().len(), 2);
    assert_eq!(result["attention"][1]["id"], "g1");
    let list = crate::lead_mcp_tools::dispatch_tool_with_cancel(
        &cfg,
        "list_attention",
        &json!({}),
        &cancel,
    )
    .unwrap();
    assert!(!list.to_string().contains(credential));
    assert!(list.to_string().contains("[REDACTED]"));
    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        credential,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn wait_runs_attention_handles_failed_and_missing_gate_endpoint() {
    for (status, resolution, count) in [
        ("failed", Value::Null, 1),
        ("failed", json!("confirm_failed"), 0),
        ("done", Value::Null, 0),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let credential = "private-value";
        std::fs::write(crate::local_auth_path(dir.path()), credential).unwrap();
        let (port, handle) = spawn_mock_daemon(
            Arc::new((Mutex::new(false), Condvar::new())),
            move |_, path, _, _| {
                if path == "/api/pr-gates" {
                    return (404, "not found".into());
                }
                (200, json!({"runs":[{"id":"r1","status":status,"resolution":resolution}],"missing_ids":[]}).to_string())
            },
        );
        let cfg = LeadMcpConfig {
            port,
            state_dir: dir.path().to_owned(),
        };
        let result = crate::lead_mcp_tools::dispatch_wait_runs(
            &cfg,
            &json!({"run_ids":["r1"]}),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["attention"].as_array().unwrap().len(), count);
        assert!(result["runs"][0].get("resolution").is_none());
        let _ = http_json_call(
            port,
            "GET",
            "/__shutdown",
            credential,
            None,
            Instant::now() + DEFAULT_HTTP_TIMEOUT,
            None,
        );
        handle.join().unwrap();
    }
}

#[test]
fn onboarding_rejects_invalid_arguments_before_http() {
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: PathBuf::new(),
    };
    let cancel = AtomicBool::new(false);
    for (name, args) in [
        (
            "register_project",
            json!({"repo_cwd":"x", "profile_id":"x"}),
        ),
        ("list_projects", json!({"include_hidden":"yes"})),
        (
            "set_project_hidden",
            json!({"repo_cwd":"relative", "hidden":true}),
        ),
        ("get_review_policy", json!({"extra":true})),
        (
            "set_review_policy",
            json!({"mode":"off", "blind_seats":[], "scm_policy":"designated_merger"}),
        ),
        ("get_repo_scm", json!({"repo_slug":"invalid"})),
        (
            "set_repo_scm",
            json!({"repo_slug":"owner/repo", "merge_mode":"invalid"}),
        ),
    ] {
        let error = crate::lead_mcp_tools::dispatch_tool_with_cancel(&cfg, name, &args, &cancel)
            .unwrap_err();
        assert!(!error.contains("connect"), "{name}: {error}");
        assert!(!error.contains("Unknown tool"), "{name}: {error}");
        assert!(!error.contains("unknown tool"), "{name}: {error}");
    }
}

#[test]
fn onboarding_tools_forward_requests_and_scrub_daemon_errors() {
    let dir = tempfile::tempdir().unwrap();
    let credential = "fixture-credential";
    std::fs::write(crate::local_auth_path(dir.path()), credential).unwrap();
    let calls = Arc::new(Mutex::new(Vec::<(String, String, Value)>::new()));
    let seen = calls.clone();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(release, move |method, path, _, body| {
        seen.lock().unwrap().push((
            method.into(),
            path.into(),
            serde_json::from_str(body).unwrap_or(Value::Null),
        ));
        match (method, path) {
            ("GET", "/api/sessions") => (200, json!([{ "id":"h1", "role":"hub", "repo_cwd":"/repo" }, { "id":"w1", "role":"worker", "repo_cwd":"/repo" }]).to_string()),
            ("GET", "/api/settings/hidden-projects") => (200, json!(["/repo"]).to_string()),
            ("GET", "/api/settings/repo-scm") => (200, json!([{ "repo_slug":"a/b" }, { "repo_slug":"c/d" }]).to_string()),
            (_, "/api/settings/review-policy") if method == "PUT" && body.contains("daily_heterogeneous") => (400, json!({"error":credential}).to_string()),
            _ => (200, json!({"ok":true}).to_string()),
        }
    });
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let cancel = AtomicBool::new(false);
    let call = |name, args: Value| {
        crate::lead_mcp_tools::dispatch_tool_with_cancel(&cfg, name, &args, &cancel)
    };
    assert_eq!(
        call("register_project", json!({"repo_cwd":"/repo"})).unwrap(),
        json!({"ok":true})
    );
    assert_eq!(
        call("list_projects", json!({})).unwrap(),
        json!([{"repo_cwd":"/repo","hub_session_id":"h1","hidden":true,"session_count":2}])
    );
    assert_eq!(
        call("list_projects", json!({"include_hidden":false})).unwrap(),
        json!([])
    );
    call(
        "set_project_hidden",
        json!({"repo_cwd":dir.path().to_str().unwrap(),"hidden":true}),
    )
    .unwrap();
    call("get_review_policy", json!({})).unwrap();
    call("set_review_policy", json!({"mode":"off","blind_seats":[]})).unwrap();
    assert_eq!(
        call("get_repo_scm", json!({"repo_slug":"a/b"})).unwrap(),
        json!([{"repo_slug":"a/b"}])
    );
    call("set_repo_scm", json!({"repo_slug":"a/b","merge_mode":null})).unwrap();
    let error = call(
        "set_review_policy",
        json!({"mode":"daily_heterogeneous","blind_seats":[]}),
    )
    .unwrap_err();
    assert!(error.contains("HTTP 400"), "{error}");
    assert!(!error.contains(credential), "{error}");
    let recorded = calls.lock().unwrap();
    assert_eq!(
        recorded[0],
        (
            "POST".into(),
            "/api/sessions".into(),
            json!({"repo_cwd":"/repo","name":"repo"})
        )
    );
    assert!(recorded.iter().any(|(method, path, body)| method == "PUT"
        && path == "/api/settings/repo-scm"
        && body == &json!({"repo_slug":"a/b","merge_mode":null})));
    drop(recorded);
    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        credential,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn onboarding_tools_scrub_all_daemon_errors() {
    let dir = tempfile::tempdir().unwrap();
    let credential = "fixture-credential";
    std::fs::write(crate::local_auth_path(dir.path()), credential).unwrap();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(release, move |_, _, _, _| {
        (400, json!({"error": credential}).to_string())
    });
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let cancel = AtomicBool::new(false);
    for (name, args) in [
        ("register_project", json!({"repo_cwd":"/repo"})),
        ("list_projects", json!({})),
        (
            "set_project_hidden",
            json!({"repo_cwd":dir.path().to_str().unwrap(), "hidden":true}),
        ),
        ("get_review_policy", json!({})),
        ("set_review_policy", json!({"mode":"off", "blind_seats":[]})),
        ("get_repo_scm", json!({})),
        ("set_repo_scm", json!({"repo_slug":"a/b"})),
    ] {
        let error = crate::lead_mcp_tools::dispatch_tool_with_cancel(&cfg, name, &args, &cancel)
            .unwrap_err();
        assert!(error.contains("HTTP 400"), "{name}: {error}");
        assert!(!error.contains(credential), "{name}: {error}");
    }
    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        credential,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn onboarding_tools_are_callable_over_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let credential = "fixture-credential";
    std::fs::write(crate::local_auth_path(dir.path()), credential).unwrap();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(release, |method, path, _, _| {
        let body = match (method, path) {
            ("GET", "/api/sessions")
            | ("GET", "/api/settings/hidden-projects")
            | ("GET", "/api/settings/repo-scm") => json!([]),
            _ => json!({"ok":true}),
        };
        (200, body.to_string())
    });
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let args = [
        ("register_project", json!({"repo_cwd":"/repo"})),
        ("list_projects", json!({})),
        (
            "set_project_hidden",
            json!({"repo_cwd":dir.path().to_str().unwrap(), "hidden":true}),
        ),
        ("get_review_policy", json!({})),
        ("set_review_policy", json!({"mode":"off", "blind_seats":[]})),
        ("get_repo_scm", json!({})),
        ("set_repo_scm", json!({"repo_slug":"a/b"})),
    ];
    let requests: Vec<_> = args.iter().enumerate().map(|(id, (name, arguments))| json!({"jsonrpc":"2.0", "id":id, "method":"tools/call", "params":{"name":name, "arguments":arguments}})).collect();
    let replies = run_rpc(&cfg, &requests);
    assert_eq!(replies.len(), args.len());
    for reply in replies {
        assert_eq!(reply["result"]["isError"], false, "{reply}");
    }
    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        credential,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn wait_runs_defaults_to_fifteen_seconds() {
    let args = crate::lead_mcp_tools::validate_wait_runs_args(&json!({"run_ids": ["r1"]})).unwrap();
    assert_eq!(args.timeout_secs, 15);
}

#[test]
fn credential_selection_and_redaction_use_the_active_token() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(dir.path()), "file-token\n").unwrap();
    let selected = crate::lead_http::resolve_credential(dir.path(), Some(" env-token ")).unwrap();
    assert_eq!(selected, "env-token");
    let mut value = json!({"env-token": ["prefix env-token"]});
    crate::lead_http::scrub_json_value(&mut value, &selected);
    assert_eq!(value, json!({"[REDACTED]": ["prefix [REDACTED]"]}));
    assert_eq!(
        crate::lead_http::resolve_credential(dir.path(), Some(" ")).unwrap(),
        "file-token"
    );
    std::fs::write(crate::local_auth_path(dir.path()), "rotated-token").unwrap();
    let rotated = crate::lead_http::resolve_credential(dir.path(), None).unwrap();
    assert_eq!(
        crate::lead_http::scrub_text("rotated-token", &rotated),
        "[REDACTED]"
    );
}

const SCOPE_RULES: [(&str, &str); 3] = [
    ("expandable_paths", "lib"),
    ("protected_paths", "lib/keys"),
    ("forbidden_paths", "lib/vendor"),
];

/// `create_ticket` arguments without and with scope rules, and their mandates.
fn scope_rule_arguments() -> [(Value, Value); 2] {
    let plain = json!({"session_id":"s1","title":"T","goal":"G","allowed_paths":["src"]});
    let mandate = json!({"goal":"G","allowed_paths":["src"],
        "forbidden_actions":[],"acceptance_criteria":[]});
    let (mut scoped, mut scoped_mandate) = (plain.clone(), mandate.clone());
    for (key, rule) in SCOPE_RULES {
        scoped[key] = json!([rule]);
        scoped_mandate[key] = json!([rule]);
    }
    [(plain, mandate), (scoped, scoped_mandate)]
}

#[test]
fn create_ticket_exposes_and_validates_scope_rules() {
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: PathBuf::new(),
    };
    let list = run_rpc(
        &cfg,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}})],
    );
    let tools = list[0]["result"]["tools"].as_array().unwrap();
    let schema = &tools.iter().find(|t| t["name"] == "create_ticket").unwrap()["inputSchema"];
    let cases = scope_rule_arguments();
    for (key, _) in SCOPE_RULES {
        assert_eq!(schema["properties"][key]["type"], "array", "{key}");
        assert_eq!(schema["properties"][key]["items"]["type"], "string");
        assert!(!schema["required"].as_array().unwrap().contains(&json!(key)));
        for bad in [
            json!("lib"),
            json!([1]),
            json!([""]),
            json!([" "]),
            json!(null),
        ] {
            let mut args = cases[0].0.clone();
            args[key] = bad.clone();
            let error = crate::lead_mcp_tools::dispatch_tool_with_cancel(
                &cfg,
                "create_ticket",
                &args,
                &AtomicBool::new(false),
            )
            .unwrap_err();
            assert!(error.contains(key), "{key}: {bad}: {error}");
        }
    }
    for (args, mandate) in cases {
        assert_eq!(
            crate::lead_mcp_tools::ticket_mandate(&args).unwrap(),
            mandate
        );
    }
}

#[test]
fn create_ticket_forwards_scope_rules_to_daemon() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(dir.path()), "test-credential").unwrap();
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(release, {
        let seen = seen.clone();
        move |_method, path, _auth, body| {
            seen.lock()
                .unwrap()
                .push(serde_json::from_str(body).unwrap());
            if path.ends_with("/messages") {
                (200, json!({"id": 7}).to_string())
            } else {
                (200, json!({"id": "t1"}).to_string())
            }
        }
    });
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    for (args, mandate) in scope_rule_arguments() {
        crate::lead_mcp_tools::dispatch_tool_with_cancel(
            &cfg,
            "create_ticket",
            &args,
            &AtomicBool::new(false),
        )
        .unwrap();
        let requests = std::mem::take(&mut *seen.lock().unwrap());
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0]["ticket_scope"]["mandate"], mandate);
        assert_eq!(requests[1]["mandate"], mandate);
    }

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        "test-credential",
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn close_ticket_rejects_invalid_arguments_before_dispatch() {
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: PathBuf::new(),
    };
    let cancel = AtomicBool::new(false);
    for args in [
        json!({"ticket_id":"../bad", "status":"done"}),
        json!({"ticket_id":"t1", "status":"active"}),
        json!({"ticket_id":"t1"}),
    ] {
        assert!(crate::lead_mcp_tools::dispatch_tool_with_cancel(
            &cfg,
            "close_ticket",
            &args,
            &cancel
        )
        .is_err());
    }
}

#[test]
fn close_ticket_dispatches_status_to_daemon() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(dir.path()), "test-credential").unwrap();
    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(release, |method, path, _auth, body| {
        assert_eq!((method, path), ("POST", "/api/tickets/t1/close"));
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({"status":"cancelled"})
        );
        (200, json!({"status":"cancelled"}).to_string())
    });
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let response = crate::lead_mcp_tools::dispatch_tool_with_cancel(
        &cfg,
        "close_ticket",
        &json!({"ticket_id":"t1", "status":"cancelled"}),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(response["status"], "cancelled");
    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        "test-credential",
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resolve_run_confirm_failed_accepts_failed_run_and_refuses_needs_review() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    store
        .write(|db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','/repo','p','default','now'),('w1','W1','worker','/repo','p','default','now'),('w2','W2','worker','/repo','p','default','now');
                 INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t1','hub','/repo','Test','{}','explicit_user','active','now','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                 VALUES('r00000001','t1','hub','w1','req1','/repo','codex','do','/mirror','main','base','failed','now','now'),
                       ('r00000002','t1','hub','w2','req2','/repo','codex','do','/mirror','main','base','needs_review','now','now');",
            )?;
            Ok(())
        })
        .unwrap();

    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "lead-resolve-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: format!("http://{}:1/mcp", Ipv4Addr::LOCALHOST),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = tokio::sync::broadcast::channel(8);
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let cred = "resolve-fixture-token";
    std::fs::write(crate::local_auth_path(dir.path()), format!("{cred}\n")).unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs,
            runner,
            stream,
            hub: None,
        },
        crate::auth::LocalAuth::with_store(cred.to_owned(), port, Some(store)),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let srv_stdio = tokio::task::spawn_blocking(move || {
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg, reader, &mut writer).unwrap();
    });

    let call = |id: u64, arguments: Value| -> Value {
        in_tx
            .send(format!(
                "{}\n",
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"resolve_run","arguments":arguments}})
            ))
            .unwrap();
        let reply = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(reply["id"], id);
        reply
    };

    let ok_reply = call(
        1,
        json!({"run_id":"r00000001","decision":"confirm_failed","note":"confirmed failed"}),
    );
    assert_eq!(ok_reply["result"]["isError"], false, "{ok_reply}");
    let ok_body: Value =
        serde_json::from_str(ok_reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(ok_body["status"], "failed");
    assert_eq!(ok_body["resolution"], "confirm_failed");
    assert_eq!(ok_body["result_source"], "user");

    let conflict_reply = call(
        2,
        json!({"run_id":"r00000002","decision":"confirm_failed","note":"wrong state"}),
    );
    assert_eq!(
        conflict_reply["result"]["isError"], true,
        "{conflict_reply}"
    );
    let err_text = conflict_reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(err_text.contains("HTTP 409"), "got {err_text}");

    drop(in_tx);
    srv_stdio.await.unwrap();
    srv.abort();
}

#[test]
fn open_pr_gate_schema_exposes_job_branch_and_base_branch() {
    let tools = crate::lead_mcp_tools::lead_tool_list();
    let arr = tools.as_array().unwrap();
    let open = arr.iter().find(|t| t["name"] == "open_pr_gate").unwrap();
    let props = open["inputSchema"]["properties"].as_object().unwrap();
    for key in ["branch", "job_branch", "work_list"] {
        assert!(
            props.contains_key(key),
            "missing {key} in open_pr_gate schema"
        );
    }
    for forbidden in ["base_branch", "base_sha", "touched_paths"] {
        assert!(
            !props.contains_key(forbidden),
            "{forbidden} must not be exposed in open_pr_gate schema"
        );
    }
}

#[test]
fn open_pr_gate_forwards_job_branch_fields_and_rejects_invalid_types() {
    let seen_calls: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let calls_ref = seen_calls.clone();
    let hold_release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(hold_release, move |method, path, _auth, body| {
        let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        calls_ref
            .lock()
            .unwrap()
            .push((format!("{method} {path}"), parsed));
        (
            200,
            json!({ "id": "g1", "kind": "job_branch", "status": "pending" }).to_string(),
        )
    });
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), "lead-tok\n").unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };

    let replies = run_rpc(
        &cfg,
        &[
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "open_pr_gate",
                    "arguments": {
                        "run_id": "t1",
                        "branch": "lead/gate-local",
                        "job_branch": "lead/gate-local",
                        "work_list": "Job B1"
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "open_pr_gate",
                    "arguments": {
                        "run_id": "t1",
                        "job_branch": 123
                    }
                }
            }),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "open_pr_gate",
                    "arguments": {
                        "run_id": "t1",
                        "branch": "lead/gate-local",
                        "job_branch": "lead/gate-local",
                        "base_branch": "release"
                    }
                }
            }),
        ],
    );
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
    assert_eq!(replies[1]["result"]["isError"], true, "{}", replies[1]);
    assert_eq!(replies[2]["result"]["isError"], true, "{}", replies[2]);

    let calls = seen_calls.lock().unwrap();
    assert_eq!(
        calls.len(),
        1,
        "invalid job_branch or caller base_branch must not hit HTTP"
    );
    assert_eq!(calls[0].0, "POST /api/pr-gates/t1/run");
    assert_eq!(calls[0].1["branch"], "lead/gate-local");
    assert_eq!(calls[0].1["job_branch"], "lead/gate-local");
    assert!(calls[0].1.get("base_branch").is_none());
    assert_eq!(calls[0].1["work_list"], "Job B1");

    let _ = http_json_call(
        port,
        "POST",
        "/__shutdown",
        "lead-tok",
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn open_pr_gate_schema_exposes_kind() {
    let tools = crate::lead_mcp_tools::lead_tool_list();
    let arr = tools.as_array().unwrap();
    let open = arr.iter().find(|t| t["name"] == "open_pr_gate").unwrap();
    assert_eq!(
        open["inputSchema"]["properties"]["kind"],
        json!({"type": "string", "enum": ["per_run", "job_branch"]})
    );
    assert_eq!(open["inputSchema"]["required"], json!(["run_id"]));
}

fn open_pr_gate_reply(cfg: &LeadMcpConfig, arguments: Value) -> Value {
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"open_pr_gate","arguments":arguments}});
    run_rpc(cfg, &[request]).remove(0)
}

/// No daemon runs here, so a request that got past validation would end in a
/// connection error instead of the expected message.
#[test]
fn open_pr_gate_rejects_an_invalid_kind_before_any_request() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), "lead-tok\n").unwrap();
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: tmp.path().to_path_buf(),
    };
    let unknown = "kind must be one of: per_run, job_branch";
    let not_text = "kind must be a non-empty string";
    for (kind, reason) in [
        (json!("bogus"), unknown),
        (json!("PerRun"), unknown),
        (json!(" per_run"), unknown),
        (json!(""), not_text),
        (json!(" "), not_text),
        (json!(null), not_text),
        (json!(1), not_text),
        (json!(true), not_text),
        (json!(["per_run"]), not_text),
        (json!({"per_run": null}), not_text),
    ] {
        let reply = open_pr_gate_reply(&cfg, json!({"run_id": "r1", "kind": kind}));
        assert_eq!(reply["result"]["isError"], true, "{kind}: {reply}");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(reason), "{kind}: {text}");
    }
}

#[test]
fn open_pr_gate_forwards_kind_in_the_post_body() {
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let calls = seen.clone();
    let hold_release = Arc::new((Mutex::new(false), Condvar::new()));
    let (port, handle) = spawn_mock_daemon(hold_release, move |method, path, _auth, body| {
        let parsed = serde_json::from_str(body).unwrap_or(Value::Null);
        calls
            .lock()
            .unwrap()
            .push((format!("{method} {path}"), parsed));
        (200, json!({ "id": "g1", "status": "pending" }).to_string())
    });
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), "lead-tok\n").unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };
    // Omitted stays omitted, so the daemon keeps its own default.
    for body in [
        json!({"kind": "per_run"}),
        json!({"kind": "job_branch", "job_branch": "lead/x"}),
        json!({}),
    ] {
        let mut arguments = body.clone();
        arguments["run_id"] = json!("r1");
        let reply = open_pr_gate_reply(&cfg, arguments);
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        let calls = std::mem::take(&mut *seen.lock().unwrap());
        assert_eq!(calls, [("POST /api/pr-gates/r1/run".to_owned(), body)]);
    }

    let _ = http_json_call(
        port,
        "POST",
        "/__shutdown",
        "lead-tok",
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[test]
fn cancel_run_and_control_mode_schemas_are_strict() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: tmp.path().to_path_buf(),
    };
    let replies = run_rpc(
        &cfg,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
    );
    let arr = replies[0]["result"]["tools"].as_array().unwrap();
    let find = |name: &str| arr.iter().find(|t| t["name"] == name).unwrap();

    // Existing tools remain exposed.
    for existing in [
        "list_sessions",
        "list_tickets",
        "create_ticket",
        "extend_ticket",
        "close_ticket",
        "dispatch_run",
        "get_run",
        "wait_runs",
        "resolve_run",
        "open_pr_gate",
        "get_pr_gate",
        "approve_pr_gate",
    ] {
        assert_eq!(arr.iter().filter(|t| t["name"] == existing).count(), 1);
    }

    let cancel = find("cancel_run");
    assert_eq!(
        cancel["annotations"],
        json!({
            "readOnlyHint": false,
            "destructiveHint": true,
            "idempotentHint": false,
            "openWorldHint": false
        })
    );
    assert_eq!(cancel["inputSchema"]["additionalProperties"], false);
    assert_eq!(cancel["inputSchema"]["required"], json!(["run_id"]));
    assert_eq!(
        cancel["inputSchema"]["properties"],
        json!({ "run_id": { "type": "string" } })
    );

    let get_mode = find("get_control_mode");
    assert_eq!(
        get_mode["annotations"],
        json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        })
    );
    assert_eq!(get_mode["inputSchema"]["additionalProperties"], false);
    assert_eq!(get_mode["inputSchema"]["required"], json!(["repo_cwd"]));
    assert_eq!(
        get_mode["inputSchema"]["properties"],
        json!({ "repo_cwd": { "type": "string" } })
    );

    let set_mode = find("set_control_mode");
    assert_eq!(
        set_mode["annotations"],
        json!({
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": false,
            "openWorldHint": false
        })
    );
    assert_eq!(set_mode["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        set_mode["inputSchema"]["required"],
        json!(["repo_cwd", "control_mode"])
    );
    assert_eq!(
        set_mode["inputSchema"]["properties"]["control_mode"],
        json!({
            "type": "string",
            "enum": ["internal_hub", "external_hub"]
        })
    );
    assert_eq!(
        set_mode["inputSchema"]["properties"]["expected_epoch"],
        json!({
            "type": "integer",
            "minimum": 1
        })
    );
    assert_eq!(
        set_mode["inputSchema"]["properties"]["controller_label"],
        json!({ "type": "string" })
    );
}

#[test]
fn cancel_run_and_control_mode_reject_invalid_args_before_http() {
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: PathBuf::new(),
    };

    let cases: Vec<(&str, Value)> = vec![
        ("cancel_run", json!({})),
        ("cancel_run", json!({"run_id": ""})),
        ("cancel_run", json!({"run_id": "   "})),
        ("cancel_run", json!({"run_id": "../bad"})),
        ("cancel_run", json!({"run_id": "a/b"})),
        ("cancel_run", json!({"run_id": 123})),
        ("cancel_run", json!({"run_id": null})),
        ("cancel_run", json!({"run_id": "r1", "extra": true})),
        ("get_control_mode", json!({})),
        ("get_control_mode", json!({"repo_cwd": ""})),
        ("get_control_mode", json!({"repo_cwd": "   "})),
        ("get_control_mode", json!({"repo_cwd": 42})),
        ("get_control_mode", json!({"repo_cwd": null})),
        ("get_control_mode", json!({"repo_cwd": "/repo", "extra": 1})),
        ("set_control_mode", json!({})),
        ("set_control_mode", json!({"repo_cwd": "/repo"})),
        ("set_control_mode", json!({"control_mode": "external_hub"})),
        (
            "set_control_mode",
            json!({"repo_cwd": "  ", "control_mode": "external_hub"}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "hybrid_hub"}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "bogus"}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": ""}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": 99}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "expected_epoch": 0}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "expected_epoch": -2}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "expected_epoch": 1.5}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "expected_epoch": "1"}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "expected_epoch": null}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "controller_label": ""}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "controller_label": "   "}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "controller_label": 7}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "controller_label": null}),
        ),
        (
            "set_control_mode",
            json!({"repo_cwd": "/repo", "control_mode": "external_hub", "extra": "nope"}),
        ),
    ];

    let reqs: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(idx, (name, args))| {
            json!({
                "jsonrpc": "2.0",
                "id": idx + 1,
                "method": "tools/call",
                "params": { "name": name, "arguments": args }
            })
        })
        .collect();
    let replies = run_rpc(&cfg, &reqs);
    assert_eq!(replies.len(), cases.len());
    for (reply, (name, args)) in replies.iter().zip(cases.iter()) {
        assert_eq!(
            reply["result"]["isError"], true,
            "{name}({args}) should fail validation: {reply}"
        );
        let msg = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(
            !msg.contains("daemon auth file"),
            "{name}({args}) reached auth/HTTP path: {msg}"
        );
        assert!(
            !msg.contains("connect"),
            "{name}({args}) reached HTTP connect: {msg}"
        );
        assert!(
            !msg.to_ascii_lowercase().contains("unknown tool"),
            "{name}({args}) hit unknown tool: {msg}"
        );
    }
}

#[test]
fn cancel_run_and_control_mode_dispatch_encode_and_propagate_errors() {
    let cred = "fixture-control-secret-999";
    let recorded: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec = recorded.clone();
    let (port, handle) = spawn_mock_daemon(
        Arc::new((Mutex::new(false), Condvar::new())),
        move |method, path, _auth, body| {
            rec.lock()
                .unwrap()
                .push((method.to_owned(), path.to_owned(), body.to_owned()));
            match (method, path) {
                ("POST", "/api/runs/r_live/cancel") => (
                    200,
                    json!({"accepted": true, "broker_stopped": true}).to_string(),
                ),
                ("POST", "/api/runs/r_done/cancel") => (
                    409,
                    json!({"error": "conflict", "message": format!("already stopped {cred}")})
                        .to_string(),
                ),
                ("GET", p) if p.starts_with("/api/projects/control-mode?repo_cwd=") => (
                    200,
                    json!({
                        "repo_cwd": "/tmp/my repo+1&a=b?c#d%e/é",
                        "control_mode": "internal_hub",
                        "control_epoch": 1,
                        "primary_controller_kind": "internal_hub",
                        "primary_controller_label": "",
                        "updated_at": ""
                    })
                    .to_string(),
                ),
                ("POST", "/api/projects/control-mode") => {
                    let parsed: Value = serde_json::from_str(body).unwrap();
                    if parsed.get("expected_epoch") == Some(&json!(1)) {
                        (
                            409,
                            json!({
                                "error": "conflict",
                                "message": format!("stale epoch {cred}")
                            })
                            .to_string(),
                        )
                    } else {
                        (
                            200,
                            json!({
                                "repo_cwd": parsed["repo_cwd"],
                                "control_mode": parsed["control_mode"],
                                "control_epoch": 3,
                                "primary_controller_kind": parsed["control_mode"],
                                "primary_controller_label": parsed.get("controller_label").cloned().unwrap_or(json!("")),
                                "updated_at": "2026-12-20T00:00:00Z"
                            })
                            .to_string(),
                        )
                    }
                }
                _ => (404, "not found".to_owned()),
            }
        },
    );
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), format!("{cred}\n")).unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };

    let special_repo = "/tmp/my repo+1&a=b?c#d%e/é";
    let replies = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"cancel_run","arguments":{"run_id":"r_live"}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"cancel_run","arguments":{"run_id":"r_done"}}}),
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_control_mode","arguments":{"repo_cwd": format!("  {special_repo}  ")}}}),
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"set_control_mode","arguments":{"repo_cwd": special_repo, "control_mode": "external_hub", "expected_epoch": 2, "controller_label": "  lead-a  "}}}),
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"set_control_mode","arguments":{"repo_cwd": special_repo, "control_mode": "internal_hub"}}}),
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"set_control_mode","arguments":{"repo_cwd": special_repo, "control_mode": "external_hub", "expected_epoch": 1}}}),
        ],
    );
    assert_eq!(replies.len(), 6);

    assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
    let cancel_ok: Value =
        serde_json::from_str(replies[0]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(cancel_ok, json!({"accepted": true, "broker_stopped": true}));

    assert_eq!(replies[1]["result"]["isError"], true, "{}", replies[1]);
    let cancel_err = replies[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(cancel_err.contains("HTTP 409"), "got {cancel_err}");
    assert!(!cancel_err.contains(cred), "leaked secret: {cancel_err}");
    assert!(cancel_err.contains("[REDACTED]"));

    assert_eq!(replies[2]["result"]["isError"], false, "{}", replies[2]);
    let get_state: Value =
        serde_json::from_str(replies[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(get_state["control_mode"], "internal_hub");
    assert_eq!(get_state["control_epoch"], 1);

    assert_eq!(replies[3]["result"]["isError"], false, "{}", replies[3]);
    let set_state: Value =
        serde_json::from_str(replies[3]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(set_state["control_mode"], "external_hub");
    assert_eq!(set_state["control_epoch"], 3);
    assert_eq!(set_state["primary_controller_label"], "lead-a");

    assert_eq!(replies[4]["result"]["isError"], false, "{}", replies[4]);

    assert_eq!(replies[5]["result"]["isError"], true, "{}", replies[5]);
    let conflict_err = replies[5]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(conflict_err.contains("HTTP 409"), "got {conflict_err}");
    assert!(
        !conflict_err.contains(cred),
        "leaked secret: {conflict_err}"
    );
    assert!(conflict_err.contains("[REDACTED]"));

    let calls = recorded.lock().unwrap();
    assert_eq!(calls.len(), 6);
    assert_eq!(calls[0].0, "POST");
    assert_eq!(calls[0].1, "/api/runs/r_live/cancel");
    assert!(calls[0].2.is_empty());
    assert_eq!(calls[1].0, "POST");
    assert_eq!(calls[1].1, "/api/runs/r_done/cancel");
    assert_eq!(
        calls[2].1,
        "/api/projects/control-mode?repo_cwd=%2Ftmp%2Fmy%20repo%2B1%26a%3Db%3Fc%23d%25e%2F%C3%A9"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&calls[3].2).unwrap(),
        json!({
            "repo_cwd": special_repo,
            "control_mode": "external_hub",
            "expected_epoch": 2,
            "controller_label": "lead-a"
        })
    );
    assert_eq!(
        serde_json::from_str::<Value>(&calls[4].2).unwrap(),
        json!({
            "repo_cwd": special_repo,
            "control_mode": "internal_hub"
        })
    );
    drop(calls);

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lead_mcp_control_mode_roundtrip_and_cancel_against_real_router() {
    let dir = tempfile::tempdir().unwrap();
    let repo_dir = dir.path().join("my repo+project");
    std::fs::create_dir_all(&repo_dir).unwrap();
    let repo = repo_dir.to_str().unwrap().to_owned();
    let canonical_repo_raw = std::fs::canonicalize(&repo_dir)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let canonical_repo = canonical_repo_raw
        .strip_prefix(r"\\?\UNC\")
        .map(|unc| format!(r"\\{unc}"))
        .or_else(|| canonical_repo_raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or(canonical_repo_raw);

    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "lead-control-mode-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: format!("http://{}:1/mcp", Ipv4Addr::LOCALHOST),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = tokio::sync::broadcast::channel(16);
    let hub = Hub::new(
        store.clone(),
        runs.clone(),
        runner.clone(),
        "lead-control-mode-host".into(),
        dir.path().to_path_buf(),
        stream.clone(),
    )
    .await
    .unwrap();

    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let cred = "control-mode-fixture-token";
    std::fs::write(crate::local_auth_path(dir.path()), format!("{cred}\n")).unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs,
            runner,
            stream,
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store(cred.to_owned(), port, Some(store)),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let srv_stdio = tokio::task::spawn_blocking(move || {
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg, reader, &mut writer).unwrap();
    });

    let call = |id: u64, name: &str, arguments: Value| -> Value {
        in_tx
            .send(format!(
                "{}\n",
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
            ))
            .unwrap();
        let reply = out_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(reply["id"], id);
        reply
    };

    // Default state is internal_hub at epoch 1 (query encoding handles space and '+').
    let r1 = call(1, "get_control_mode", json!({"repo_cwd": repo}));
    assert_eq!(r1["result"]["isError"], false, "{r1}");
    let s1: Value =
        serde_json::from_str(r1["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(s1["repo_cwd"], canonical_repo);
    assert_eq!(s1["control_mode"], "internal_hub");
    assert_eq!(s1["control_epoch"], 1);

    // Switch to external_hub with matching expected_epoch=1.
    let r2 = call(
        2,
        "set_control_mode",
        json!({
            "repo_cwd": repo,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-lead"
        }),
    );
    assert_eq!(r2["result"]["isError"], false, "{r2}");
    let s2: Value =
        serde_json::from_str(r2["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(s2["control_mode"], "external_hub");
    assert_eq!(s2["control_epoch"], 2);
    assert_eq!(s2["primary_controller_kind"], "external_hub");
    assert_eq!(s2["primary_controller_label"], "ext-lead");

    // Stale expected_epoch=1 returns HTTP 409 and does not mutate state.
    let r3 = call(
        3,
        "set_control_mode",
        json!({
            "repo_cwd": repo,
            "control_mode": "internal_hub",
            "expected_epoch": 1
        }),
    );
    assert_eq!(r3["result"]["isError"], true, "{r3}");
    let stale_err = r3["result"]["content"][0]["text"].as_str().unwrap();
    assert!(stale_err.contains("HTTP 409"), "got {stale_err}");

    let r4 = call(4, "get_control_mode", json!({"repo_cwd": repo}));
    assert_eq!(r4["result"]["isError"], false, "{r4}");
    let s4: Value =
        serde_json::from_str(r4["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(s4, s2);

    // Reversible switch back to internal_hub with expected_epoch=2.
    let r5 = call(
        5,
        "set_control_mode",
        json!({
            "repo_cwd": repo,
            "control_mode": "internal_hub",
            "expected_epoch": 2
        }),
    );
    assert_eq!(r5["result"]["isError"], false, "{r5}");
    let s5: Value =
        serde_json::from_str(r5["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(s5["control_mode"], "internal_hub");
    assert_eq!(s5["control_epoch"], 3);
    assert_eq!(s5["primary_controller_label"], "");

    // cancel_run hits the real POST /api/runs/{id}/cancel route and propagates HTTP 409 for an inactive run.
    let r6 = call(6, "cancel_run", json!({"run_id": "r_inactive"}));
    assert_eq!(r6["result"]["isError"], true, "{r6}");
    let cancel_err = r6["result"]["content"][0]["text"].as_str().unwrap();
    assert!(cancel_err.contains("HTTP 409"), "got {cancel_err}");

    drop(in_tx);
    srv_stdio.await.unwrap();
    hub.close().await;
    srv.abort();
}

fn dp_git(dir: &std::path::Path, args: &[&str]) -> String {
    let git = polyclave_os::resolve_cli_binary(std::path::Path::new("git")).expect("git on PATH");
    let mut cmd = std::process::Command::new(git);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn setup_delivery_preview_fixture(
    dir: &std::path::Path,
    store: &Store,
    lead_branch: &str,
) -> (PathBuf, PathBuf, String, String, String) {
    setup_delivery_ticket_fixture(
        dir,
        store,
        lead_branch,
        "fixture@example.invalid",
        "worker@example.invalid",
        None,
    )
}

fn setup_delivery_ticket_fixture(
    dir: &std::path::Path,
    store: &Store,
    lead_branch: &str,
    base_email: &str,
    worker_email: &str,
    extra_file: Option<(&str, &str)>,
) -> (PathBuf, PathBuf, String, String, String) {
    let raw_repo = dir.join("repo");
    std::fs::create_dir_all(&raw_repo).unwrap();
    let repo = polyclave_os::canonical_real_path(&raw_repo).unwrap();
    dp_git(&repo, &["init", "-b", "main", "--template="]);
    dp_git(&repo, &["config", "core.autocrlf", "false"]);
    dp_git(&repo, &["config", "core.eol", "lf"]);
    dp_git(&repo, &["config", "user.name", "Fixture"]);
    dp_git(&repo, &["config", "user.email", base_email]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/base.rs"), "pub fn base() {}\n").unwrap();
    dp_git(&repo, &["add", "."]);
    dp_git(&repo, &["commit", "-m", "main base"]);
    let base_sha = dp_git(&repo, &["rev-parse", "HEAD"]);

    let mirrors = MirrorManager::new(dir).unwrap();
    let run1_id = "rd0000001".to_owned();
    let run_git_1 = mirrors.admit(&repo, &run1_id, "main").unwrap();
    let work = dir.join("work-dp");
    dp_git(
        dir,
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work.to_str().unwrap(),
        ],
    );
    dp_git(&work, &["config", "core.autocrlf", "false"]);
    dp_git(&work, &["config", "core.eol", "lf"]);
    dp_git(&work, &["config", "user.name", "Worker"]);
    dp_git(&work, &["config", "user.email", worker_email]);
    std::fs::write(work.join("src/one.rs"), "pub fn one() -> i32 { 1 }\n").unwrap();
    dp_git(&work, &["add", "."]);
    dp_git(
        &work,
        &[
            "commit",
            "-m",
            "task 1",
            "--trailer",
            &format!("Run-Id: {run1_id}"),
        ],
    );
    let c1_sha = dp_git(&work, &["rev-parse", "HEAD"]);
    dp_git(
        &work,
        &[
            "push",
            run_git_1.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run1_id}/a1"),
        ],
    );
    let job_ref = format!("refs/heads/{lead_branch}");
    dp_git(&repo, &["branch", lead_branch, &base_sha]);
    dp_git(
        &repo,
        &[
            "fetch",
            run_git_1.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run1_id}/a1:{job_ref}"),
        ],
    );

    let run2_id = "rd0000002".to_owned();
    let run_git_2 = mirrors.admit(&repo, &run2_id, lead_branch).unwrap();
    dp_git(&work, &["checkout", "-B", "task2", &c1_sha]);
    std::fs::write(work.join("src/two.rs"), "pub fn two() -> i32 { 2 }\n").unwrap();
    if let Some((rel_path, content)) = extra_file {
        let dest = work.join(rel_path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(dest, content).unwrap();
    }
    dp_git(&work, &["add", "."]);
    dp_git(
        &work,
        &[
            "commit",
            "-m",
            "task 2",
            "--trailer",
            &format!("Run-Id: {run2_id}"),
        ],
    );
    let c2_sha = dp_git(&work, &["rev-parse", "HEAD"]);
    dp_git(
        &work,
        &[
            "push",
            run_git_2.mirror.to_str().unwrap(),
            &format!("HEAD:refs/heads/agent/{run2_id}/a1"),
        ],
    );
    dp_git(
        &repo,
        &[
            "fetch",
            run_git_2.mirror.to_str().unwrap(),
            &format!("refs/heads/agent/{run2_id}/a1:{job_ref}"),
        ],
    );

    let repo_str = repo.to_str().unwrap().to_owned();
    let mirror_str = run_git_2.mirror.to_str().unwrap().to_owned();
    let b_sha = base_sha.clone();
    let c1 = c1_sha.clone();
    let c2 = c2_sha.clone();
    let jb = lead_branch.to_owned();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('api','API','openai_compat','[\"m1\"]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub','codex',?1,'api','gpt-5','now'),
                       ('w-dp-1','Worker1','worker','codex',?1,'api','gpt-5','now'),
                       ('w-dp-2','Worker2','worker','codex',?1,'api','gpt-5','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                 VALUES('t-dp','hub',?1,'Delivery preview','{\"goal\":\"preview\",\"allowed_paths\":[\"src/**\"]}','explicit_user',6,2,'active','now','now')",
                [&repo_str],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                 VALUES(?1,'t-dp','hub','w-dp-1','req-dp-1',?3,'codex','gpt-5','task 1',?4,'main',?5,?6,?6,'done',91,'agent','now','now'),
                       (?2,'t-dp','hub','w-dp-2','req-dp-2',?3,'codex','gpt-5','task 2',?4,?8,?6,?7,?7,'done',92,'agent','now','now')",
                rusqlite::params![run1_id, run2_id, repo_str, mirror_str, b_sha, c1, c2, jb],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                 VALUES(91,?1,1,?3,?5,'completed','now','now'),
                       (92,?2,1,?4,?5,'completed','now','now')",
                rusqlite::params![run1_id, run2_id, format!("agent/{run1_id}/a1"), format!("agent/{run2_id}/a1"), repo_str],
            )?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                 VALUES(91,'w-dp-1',?1,91,'start','completed','authorized','host','boot','tok-91','now','now'),
                       (92,'w-dp-2',?2,92,'start','completed','authorized','host','boot','tok-92','now','now')",
                rusqlite::params![run1_id, run2_id],
            )?;
            db.execute(
                "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES(?1,91,91,1,?3,'now'),
                       (?2,92,92,1,?4,'now')",
                rusqlite::params![
                    run1_id,
                    run2_id,
                    format!("{{\"sha\":\"{c1}\",\"tests\":null}}"),
                    format!("{{\"sha\":\"{c2}\",\"tests\":null}}"),
                ],
            )?;
            Ok(())
        })
        .unwrap();

    (repo, run_git_2.mirror, base_sha, c1_sha, c2_sha)
}

#[test]
fn preview_delivery_schema_is_strict_and_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: tmp.path().to_path_buf(),
    };
    let replies = run_rpc(
        &cfg,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
    );
    let arr = replies[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(
        arr.iter()
            .filter(|t| t["name"] == "preview_delivery")
            .count(),
        1,
        "preview_delivery must appear exactly once in tools/list"
    );
    let tool = arr
        .iter()
        .find(|t| t["name"] == "preview_delivery")
        .unwrap();
    assert_eq!(
        tool["annotations"],
        json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        })
    );
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        tool["inputSchema"]["required"],
        json!(["ticket_id", "lead_branch", "expected_sha"])
    );
    let props = tool["inputSchema"]["properties"].as_object().unwrap();
    assert_eq!(props.len(), 3);
    for key in ["ticket_id", "lead_branch", "expected_sha"] {
        assert_eq!(
            props[key]["type"], "string",
            "expected string type for {key}"
        );
    }
    for forbidden in [
        "repo_cwd",
        "remote_url",
        "credentials",
        "refspec",
        "base_branch",
        "authorization",
        "publish",
    ] {
        assert!(
            !props.contains_key(forbidden),
            "{forbidden} must not be exposed in preview_delivery schema"
        );
    }
    let desc = tool["description"].as_str().unwrap().to_ascii_lowercase();
    assert!(desc.contains("read-only"), "description: {desc}");
    assert!(desc.contains("authoriz"), "description: {desc}");
}

#[test]
fn preview_delivery_rejects_invalid_args_before_http() {
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: PathBuf::new(),
    };
    let valid_sha = "0123456789abcdef0123456789abcdef01234567";
    let upper_sha = "0123456789ABCDEF0123456789ABCDEF01234567";
    let non_hex_sha = "0123456789abcdef0123456789abcdef0123456z";
    let short_sha = "0123456789ab";
    let sha_39 = &valid_sha[..39];
    let sha_41 = format!("{valid_sha}a");

    let cases: Vec<Value> = vec![
        json!({}),
        json!({"lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job"}),
        // Strict ticket_id validation
        json!({"ticket_id": "", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "   ", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "../bad", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t/1", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t?x=1", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t#frag", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t%2f1", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": " t-1 ", "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": 123, "lead_branch": "lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": null, "lead_branch": "lead/job", "expected_sha": valid_sha}),
        // Strict lead_branch validation
        json!({"ticket_id": "t-1", "lead_branch": "", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "   ", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "main", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "refs/heads/lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "refs/remotes/origin/lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "agent/r1/a1", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/bad branch", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/a:b", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/a..b", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/a@{0}", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": " lead/job", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job ", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/a\nb", "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": 42, "expected_sha": valid_sha}),
        json!({"ticket_id": "t-1", "lead_branch": null, "expected_sha": valid_sha}),
        // Strict expected_sha validation
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": ""}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": "   "}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": short_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": upper_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": non_hex_sha}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": sha_39}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": sha_41}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": format!(" {valid_sha}")}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": format!("{valid_sha} ")}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": 99}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": null}),
        // Forbidden/extra arguments rejected before HTTP
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": valid_sha, "repo_cwd": "/tmp/repo"}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": valid_sha, "remote_url": "https://example.invalid/r.git"}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": valid_sha, "credentials": "tok"}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": valid_sha, "refspec": "HEAD:refs/heads/main"}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": valid_sha, "base_branch": "main"}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": valid_sha, "extra": true}),
    ];

    let reqs: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(idx, args)| {
            json!({
                "jsonrpc": "2.0",
                "id": idx + 1,
                "method": "tools/call",
                "params": { "name": "preview_delivery", "arguments": args }
            })
        })
        .collect();
    let replies = run_rpc(&cfg, &reqs);
    assert_eq!(replies.len(), cases.len());
    for (reply, args) in replies.iter().zip(cases.iter()) {
        assert_eq!(
            reply["result"]["isError"], true,
            "preview_delivery({args}) should fail validation: {reply}"
        );
        let msg = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(
            !msg.contains("daemon auth file"),
            "preview_delivery({args}) reached auth/HTTP path: {msg}"
        );
        assert!(
            !msg.contains("connect"),
            "preview_delivery({args}) reached HTTP connect: {msg}"
        );
        assert!(
            !msg.to_ascii_lowercase().contains("unknown tool"),
            "preview_delivery({args}) hit unknown tool: {msg}"
        );
    }
}

#[test]
fn preview_delivery_propagates_and_redacts_daemon_errors() {
    let cred = "fixture-preview-bearer-secret-4242";
    let sha = "abcdef0123456789abcdef0123456789abcdef01";
    let recorded: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec = recorded.clone();
    let (port, handle) = spawn_mock_daemon(
        Arc::new((Mutex::new(false), Condvar::new())),
        move |method, path, _auth, body| {
            rec.lock()
                .unwrap()
                .push((method.to_owned(), path.to_owned(), body.to_owned()));
            match (method, path) {
                ("POST", "/api/tickets/t-ok/delivery-preview") => (
                    200,
                    json!({
                        "ticket_id": "t-ok",
                        "remote_state": "unknown",
                        "publish_authorized": false,
                        "echo": format!("leaked {cred}")
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-err/delivery-preview") => (
                    409,
                    json!({
                        "error": "conflict",
                        "message": format!("refused with {cred}")
                    })
                    .to_string(),
                ),
                _ => (404, "not found".to_owned()),
            }
        },
    );
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), format!("{cred}\n")).unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };

    let replies = run_rpc(
        &cfg,
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"preview_delivery","arguments":{"ticket_id":"t-ok","lead_branch":"lead/job","expected_sha":sha}}}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"preview_delivery","arguments":{"ticket_id":"t-err","lead_branch":"lead/job","expected_sha":sha}}}),
        ],
    );
    assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
    let ok_text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!ok_text.contains(cred), "leaked bearer in 200: {ok_text}");
    assert!(ok_text.contains("[REDACTED]"));
    let ok_body: Value = serde_json::from_str(ok_text).unwrap();
    assert_eq!(ok_body["remote_state"], "unknown");
    assert_eq!(ok_body["publish_authorized"], false);

    assert_eq!(replies[1]["result"]["isError"], true, "{}", replies[1]);
    let err_text = replies[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(err_text.contains("HTTP 409"), "got {err_text}");
    assert!(!err_text.contains(cred), "leaked bearer in 409: {err_text}");
    assert!(err_text.contains("[REDACTED]"));

    let calls = recorded.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "POST");
    assert_eq!(calls[0].1, "/api/tickets/t-ok/delivery-preview");
    assert_eq!(
        serde_json::from_str::<Value>(&calls[0].2).unwrap(),
        json!({"lead_branch": "lead/job", "expected_sha": sha})
    );
    drop(calls);

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn preview_delivery_real_router_covers_plan_cases_without_mutations_or_leaks() {
    let dir = tempfile::tempdir().unwrap();
    let lead_branch = "lead/dp-ok";
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let (repo, mirror, base_sha, c1_sha, c2_sha) =
        setup_delivery_preview_fixture(dir.path(), &store, lead_branch);
    let repo_str = repo.to_str().unwrap().to_owned();

    // Configure a synthetic credential-bearing origin and a local bare remote with an unfetched commit.
    let synthetic_secret = "fixture-only-mcp-preview-secret-7777";
    let net_sentinel = dir.path().join("network-git-invoked");
    dp_git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{synthetic_secret}@example.invalid/org/repo.git"),
        ],
    );
    #[cfg(unix)]
    {
        let sentinel_str = net_sentinel.to_str().unwrap();
        dp_git(
            &repo,
            &[
                "config",
                "credential.helper",
                &format!("!/bin/sh -c 'touch \"{sentinel_str}\"; exit 1'"),
            ],
        );
        dp_git(
            &repo,
            &[
                "config",
                "core.sshCommand",
                &format!("touch \"{sentinel_str}\""),
            ],
        );
    }
    let bare = dir.path().join("bare-remote.git");
    dp_git(
        dir.path(),
        &[
            "clone",
            "--bare",
            repo.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    let bare_work = dir.path().join("work-bare");
    dp_git(
        dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            bare.to_str().unwrap(),
            bare_work.to_str().unwrap(),
        ],
    );
    dp_git(&bare_work, &["config", "user.name", "Remote"]);
    dp_git(
        &bare_work,
        &["config", "user.email", "remote@example.invalid"],
    );
    std::fs::write(bare_work.join("src/remote_only.rs"), "pub fn r() {}\n").unwrap();
    dp_git(&bare_work, &["add", "."]);
    dp_git(&bare_work, &["commit", "-m", "remote-only commit"]);
    dp_git(&bare_work, &["push", "origin", "HEAD:refs/heads/main"]);
    dp_git(&repo, &["remote", "add", "bare", bare.to_str().unwrap()]);

    // Issue tokens for owner, local CLI, legacy paired device (wrong role), and read-only device (wrong role).
    let owner_token = "dp-owner-fixture-token-1111";
    let (_, cli_token) = store.issue_local_cli_device_token("dp-lead").unwrap();
    let (_, legacy_secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "dp-legacy", 60)
        .unwrap();
    let (_, legacy_token) = store.exchange_pairing_ticket(&legacy_secret, None).unwrap();
    let (_, reader_secret) = store
        .create_device_invite(
            polyclave_proto::ClientKind::Cli,
            "dp-reader".into(),
            60,
            polyclave_store::stage3::DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = store.exchange_pairing_ticket(&reader_secret, None).unwrap();
    let secrets = [
        synthetic_secret,
        owner_token,
        cli_token.as_str(),
        legacy_token.as_str(),
        reader_token.as_str(),
    ];

    let runs = RunManager::new(
        store.clone(),
        Arc::new(MirrorManager::new(dir.path()).unwrap()),
    );
    let runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "lead-delivery-preview-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: format!("http://{}:1/mcp", Ipv4Addr::LOCALHOST),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = tokio::sync::broadcast::channel(16);
    let hub = Hub::new(
        store.clone(),
        runs.clone(),
        runner.clone(),
        "lead-delivery-preview-host".into(),
        dir.path().to_path_buf(),
        stream.clone(),
    )
    .await
    .unwrap();

    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let auth_file = crate::local_auth_path(dir.path());
    std::fs::write(&auth_file, format!("{owner_token}\n")).unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs,
            runner,
            stream,
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store(owner_token.to_owned(), port, Some(store.clone())),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.path().to_path_buf(),
    };
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let srv_stdio = tokio::task::spawn_blocking(move || {
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg, reader, &mut writer).unwrap();
    });

    let call = |id: u64, name: &str, arguments: Value| -> Value {
        in_tx
            .send(format!(
                "{}\n",
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
            ))
            .unwrap();
        let reply = out_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(reply["id"], id);
        let text = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        for secret in secrets {
            assert!(
                !text.contains(secret),
                "{name} (id={id}) leaked forbidden value into reply: {text}"
            );
        }
        if name == "preview_delivery" {
            assert!(
                !text.contains(&repo_str),
                "{name} (id={id}) leaked repository path into reply: {text}"
            );
        }
        reply
    };

    let repo_refs_initial = dp_git(&repo, &["for-each-ref"]);
    let repo_head_initial = dp_git(&repo, &["rev-parse", "HEAD"]);
    let mirror_refs_initial = dp_git(&mirror, &["for-each-ref"]);

    // 1. Default internal_hub control mode refuses preview (mode gate).
    let r_mode_block = call(
        1,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(r_mode_block["result"]["isError"], true, "{r_mode_block}");
    let mode_err = r_mode_block["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(mode_err.contains("HTTP 409"), "got {mode_err}");
    assert!(mode_err.contains("external_hub"), "got {mode_err}");

    // 2. Switch to external_hub via set_control_mode (epoch 1 -> 2).
    let r_ext = call(
        2,
        "set_control_mode",
        json!({
            "repo_cwd": repo_str,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-preview"
        }),
    );
    assert_eq!(r_ext["result"]["isError"], false, "{r_ext}");

    // 3. Valid candidate returns exact read-only preview with publish_authorized=false and remote_state="unknown".
    let r_ok = call(
        3,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(r_ok["result"]["isError"], false, "{r_ok}");
    let preview: Value =
        serde_json::from_str(r_ok["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(preview["ticket_id"], "t-dp");
    assert_eq!(preview["ticket_status"], "active");
    assert_eq!(preview["source_branch"], lead_branch);
    assert_eq!(preview["source_ref"], format!("refs/heads/{lead_branch}"));
    assert_eq!(preview["source_sha"], c2_sha);
    assert_eq!(preview["target_branch"], "main");
    assert_eq!(preview["target_ref"], "refs/heads/main");
    assert_eq!(preview["target_sha"], base_sha);
    assert_eq!(preview["control_mode"], "external_hub");
    assert_eq!(preview["control_epoch"], 2);
    assert_eq!(preview["range"], format!("{base_sha}..{c2_sha}"));
    assert_eq!(preview["commit_shas"], json!([c1_sha, c2_sha]));
    assert_eq!(preview["commit_count"], 2);
    assert_eq!(preview["remote_state"], "unknown");
    assert_eq!(preview["publish_authorized"], false);
    assert_eq!(
        preview["missing_gates"],
        json!([
            "independent_review",
            "host_checks",
            "privacy_scan",
            "remote_verification",
            "ci_status",
            "approval"
        ])
    );

    // 4. Wrong roles (ReadOnly and Legacy paired device) are rejected with HTTP 403; LocalCli is allowed.
    std::fs::write(&auth_file, format!("{reader_token}\n")).unwrap();
    let r_reader = call(
        4,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(r_reader["result"]["isError"], true, "{r_reader}");
    assert!(
        r_reader["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("HTTP 403"),
        "{r_reader}"
    );

    std::fs::write(&auth_file, format!("{legacy_token}\n")).unwrap();
    let r_legacy = call(
        5,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(r_legacy["result"]["isError"], true, "{r_legacy}");
    assert!(
        r_legacy["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("HTTP 403"),
        "{r_legacy}"
    );

    std::fs::write(&auth_file, format!("{cli_token}\n")).unwrap();
    let r_cli = call(
        6,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(r_cli["result"]["isError"], false, "{r_cli}");
    let cli_preview: Value =
        serde_json::from_str(r_cli["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(cli_preview["publish_authorized"], false);
    assert_eq!(cli_preview["remote_state"], "unknown");
    std::fs::write(&auth_file, format!("{owner_token}\n")).unwrap();

    // 5. Moved head (expected_sha != tip) returns HTTP 409.
    let r_moved = call(
        7,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": base_sha}),
    );
    assert_eq!(r_moved["result"]["isError"], true, "{r_moved}");
    assert!(
        r_moved["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("HTTP 409"),
        "{r_moved}"
    );

    // 6. Invalid server-side refs (missing, symbolic, and Unix symlink) return HTTP 409.
    let r_missing = call(
        8,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": "lead/missing", "expected_sha": c2_sha}),
    );
    assert_eq!(r_missing["result"]["isError"], true, "{r_missing}");
    assert!(
        r_missing["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("HTTP 409"),
        "{r_missing}"
    );

    dp_git(
        &repo,
        &[
            "symbolic-ref",
            "refs/heads/lead/sym",
            &format!("refs/heads/{lead_branch}"),
        ],
    );
    let r_sym = call(
        9,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": "lead/sym", "expected_sha": c2_sha}),
    );
    assert_eq!(r_sym["result"]["isError"], true, "{r_sym}");
    let sym_err = r_sym["result"]["content"][0]["text"].as_str().unwrap();
    assert!(sym_err.contains("HTTP 409"), "got {sym_err}");
    assert!(sym_err.contains("symbolic"), "got {sym_err}");

    #[cfg(unix)]
    {
        let sym_path = repo.join(".git/refs/heads/lead/fslink");
        std::os::unix::fs::symlink(
            repo.join(format!(".git/refs/heads/{lead_branch}")),
            &sym_path,
        )
        .unwrap();
        let r_fslink = call(
            10,
            "preview_delivery",
            json!({"ticket_id": "t-dp", "lead_branch": "lead/fslink", "expected_sha": c2_sha}),
        );
        assert_eq!(r_fslink["result"]["isError"], true, "{r_fslink}");
        let fslink_err = r_fslink["result"]["content"][0]["text"].as_str().unwrap();
        assert!(fslink_err.contains("HTTP 409"), "got {fslink_err}");
        assert!(fslink_err.contains("symlink"), "got {fslink_err}");
        std::fs::remove_file(&sym_path).unwrap();
    }
    dp_git(
        &repo,
        &["update-ref", "--no-deref", "-d", "refs/heads/lead/sym"],
    );

    // No ref or mirror mutations occurred across valid, wrong-role, moved-head, or invalid-ref previews.
    assert_eq!(dp_git(&repo, &["for-each-ref"]), repo_refs_initial);
    assert_eq!(dp_git(&repo, &["rev-parse", "HEAD"]), repo_head_initial);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);

    // 7. Foreign commit on lead branch returns HTTP 409 naming the foreign SHA and leaves mirror untouched.
    let work_foreign = dir.path().join("work-dp-foreign");
    dp_git(
        dir.path(),
        &[
            "clone",
            "-c",
            "core.autocrlf=false",
            "-c",
            "core.eol=lf",
            repo.to_str().unwrap(),
            work_foreign.to_str().unwrap(),
        ],
    );
    dp_git(&work_foreign, &["config", "user.name", "Other"]);
    dp_git(
        &work_foreign,
        &["config", "user.email", "other@example.invalid"],
    );
    dp_git(&work_foreign, &["checkout", lead_branch]);
    std::fs::write(work_foreign.join("src/foreign.rs"), "pub fn foreign() {}\n").unwrap();
    dp_git(&work_foreign, &["add", "."]);
    dp_git(&work_foreign, &["commit", "-m", "foreign commit"]);
    let foreign_sha = dp_git(&work_foreign, &["rev-parse", "HEAD"]);
    dp_git(
        &work_foreign,
        &[
            "push",
            repo.to_str().unwrap(),
            &format!("HEAD:refs/heads/{lead_branch}"),
        ],
    );
    let repo_refs_with_foreign = dp_git(&repo, &["for-each-ref"]);
    let r_foreign = call(
        11,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": foreign_sha}),
    );
    assert_eq!(r_foreign["result"]["isError"], true, "{r_foreign}");
    let foreign_err = r_foreign["result"]["content"][0]["text"].as_str().unwrap();
    assert!(foreign_err.contains("HTTP 409"), "got {foreign_err}");
    assert!(foreign_err.contains(&foreign_sha), "got {foreign_err}");
    assert_eq!(dp_git(&repo, &["for-each-ref"]), repo_refs_with_foreign);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);

    // 8. Mode change back to internal_hub refuses preview again (epoch 2 -> 3).
    dp_git(
        &repo,
        &["update-ref", &format!("refs/heads/{lead_branch}"), &c2_sha],
    );
    let r_int = call(
        12,
        "set_control_mode",
        json!({
            "repo_cwd": repo_str,
            "control_mode": "internal_hub",
            "expected_epoch": 2
        }),
    );
    assert_eq!(r_int["result"]["isError"], false, "{r_int}");
    let r_after_switch = call(
        13,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(
        r_after_switch["result"]["isError"], true,
        "{r_after_switch}"
    );
    let after_err = r_after_switch["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(after_err.contains("HTTP 409"), "got {after_err}");
    assert!(after_err.contains("external_hub"), "got {after_err}");

    // Assert zero network Git invocations and zero remote-tracking refs created.
    assert!(
        dp_git(&repo, &["for-each-ref", "refs/remotes"]).is_empty(),
        "preview must not fetch remote-tracking refs"
    );
    assert!(
        !net_sentinel.exists(),
        "preview must not invoke network Git credentials or SSH"
    );
    assert_eq!(dp_git(&repo, &["for-each-ref"]), repo_refs_initial);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);

    drop(in_tx);
    srv_stdio.await.unwrap();
    hub.close().await;
    srv.abort();
}

async fn start_delivery_mcp_harness(
    dir: &std::path::Path,
    store: &Store,
    owner_token: &str,
) -> (
    PathBuf,
    mpsc::Sender<String>,
    mpsc::Receiver<Value>,
    tokio::task::JoinHandle<()>,
    Hub,
    tokio::task::JoinHandle<()>,
) {
    let runs = RunManager::new(store.clone(), Arc::new(MirrorManager::new(dir).unwrap()));
    let runner = TurnRunner::new(
        runs.clone(),
        dir,
        "lead-delivery-privacy-host".into(),
        RunnerConfig {
            supervisor: "offline".into(),
            mcp_url: format!("http://{}:1/mcp", Ipv4Addr::LOCALHOST),
            codex: "offline".into(),
            claude: "offline".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    let (stream, _rx) = tokio::sync::broadcast::channel(16);
    let hub = Hub::new(
        store.clone(),
        runs.clone(),
        runner.clone(),
        "lead-delivery-privacy-host".into(),
        dir.to_path_buf(),
        stream.clone(),
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let auth_file = crate::local_auth_path(dir);
    std::fs::write(&auth_file, format!("{owner_token}\n")).unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: store.clone(),
            runs,
            runner,
            stream,
            hub: Some(hub.clone()),
        },
        crate::auth::LocalAuth::with_store(owner_token.to_owned(), port, Some(store.clone())),
    );
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let cfg = LeadMcpConfig {
        port,
        state_dir: dir.to_path_buf(),
    };
    let (in_tx, in_rx) = mpsc::channel::<String>();
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let srv_stdio = tokio::task::spawn_blocking(move || {
        let reader = ChannelBufReader {
            rx: in_rx,
            buf: Vec::new(),
            pos: 0,
        };
        let mut writer = ChannelLineWriter {
            tx: out_tx,
            pending: Vec::new(),
        };
        serve_stdio(&cfg, reader, &mut writer).unwrap();
    });
    (auth_file, in_tx, out_rx, srv_stdio, hub, srv)
}

fn call_mcp_checked(
    in_tx: &mpsc::Sender<String>,
    out_rx: &mpsc::Receiver<Value>,
    id: u64,
    name: &str,
    arguments: Value,
    secrets: &[&str],
) -> Value {
    in_tx
        .send(format!(
            "{}\n",
            json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}})
        ))
        .unwrap();
    let reply = out_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(reply["id"], id);
    let text = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
    for secret in secrets {
        assert!(
            !text.contains(secret),
            "{name} (id={id}) leaked forbidden value into reply: {text}"
        );
    }
    reply
}

fn parse_stale_409(reply: &Value) -> Value {
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    let body_str = text
        .strip_prefix("HTTP 409: ")
        .unwrap_or_else(|| panic!("expected HTTP 409 stale reply, got: {text}"));
    let body: Value = serde_json::from_str(body_str)
        .unwrap_or_else(|e| panic!("expected JSON 409 body ({e}): {body_str}"));
    assert_eq!(body["code"], "stale", "{body}");
    assert_eq!(body["status"], "stale", "{body}");
    assert_eq!(body["passed"], false, "{body}");
    assert_eq!(body["publish_authorized"], false, "{body}");
    body
}

#[test]
fn run_privacy_scan_schema_is_strict_and_never_implies_push_auth() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: tmp.path().to_path_buf(),
    };
    let replies = run_rpc(
        &cfg,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
    );
    let arr = replies[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(
        arr.iter()
            .filter(|t| t["name"] == "run_privacy_scan")
            .count(),
        1,
        "run_privacy_scan must appear exactly once in tools/list"
    );
    let tool = arr
        .iter()
        .find(|t| t["name"] == "run_privacy_scan")
        .unwrap();
    assert_eq!(
        tool["annotations"],
        json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        })
    );
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        tool["inputSchema"]["required"],
        json!([
            "ticket_id",
            "lead_branch",
            "expected_sha",
            "expected_base_sha",
            "expected_epoch"
        ])
    );
    let props = tool["inputSchema"]["properties"].as_object().unwrap();
    assert_eq!(props.len(), 5);
    for key in [
        "ticket_id",
        "lead_branch",
        "expected_sha",
        "expected_base_sha",
    ] {
        assert_eq!(
            props[key]["type"], "string",
            "expected string type for {key}"
        );
    }
    assert_eq!(props["expected_epoch"]["type"], "integer");
    assert_eq!(props["expected_epoch"]["minimum"], 1);
    for forbidden in [
        "repo_cwd",
        "remote_url",
        "credentials",
        "refspec",
        "base_branch",
        "scanner_path",
        "flags",
        "args",
        "command",
        "authorization",
        "publish",
    ] {
        assert!(
            !props.contains_key(forbidden),
            "{forbidden} must not be exposed in run_privacy_scan schema"
        );
    }
    let desc = tool["description"].as_str().unwrap().to_ascii_lowercase();
    for term in ["clean", "findings", "incomplete", "stale", "authoriz"] {
        assert!(desc.contains(term), "description missing {term}: {desc}");
    }
}

#[test]
fn run_privacy_scan_rejects_invalid_args_before_http() {
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: PathBuf::new(),
    };
    let head_sha = "0123456789abcdef0123456789abcdef01234567";
    let base_sha = "fedcba9876543210fedcba9876543210fedcba98";
    let upper_sha = "0123456789ABCDEF0123456789ABCDEF01234567";
    let non_hex_sha = "0123456789abcdef0123456789abcdef0123456z";
    let sha_39 = &head_sha[..39];
    let sha_41 = format!("{head_sha}a");

    let valid = |key: &str, value: Value| {
        let mut obj = json!({
            "ticket_id": "t-1",
            "lead_branch": "lead/job",
            "expected_sha": head_sha,
            "expected_base_sha": base_sha,
            "expected_epoch": 2
        });
        obj[key] = value;
        obj
    };
    let mut cases: Vec<Value> = vec![
        json!({}),
        json!({"lead_branch": "lead/job", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": head_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": head_sha, "expected_base_sha": base_sha}),
    ];
    for bad in [
        json!(""),
        json!("   "),
        json!("../bad"),
        json!("t/1"),
        json!("t?x=1"),
        json!("t#frag"),
        json!("t%2f1"),
        json!(" t-1 "),
        json!(123),
        json!(null),
    ] {
        cases.push(valid("ticket_id", bad));
    }
    for bad in [
        json!(""),
        json!("main"),
        json!("refs/heads/lead/job"),
        json!("lead/"),
        json!("lead/bad branch"),
        json!("lead/a:b"),
        json!("lead/a..b"),
        json!("lead/a@{0}"),
        json!(" lead/job"),
        json!("lead/job "),
        json!("lead/a\nb"),
        json!(42),
    ] {
        cases.push(valid("lead_branch", bad));
    }
    for sha_key in ["expected_sha", "expected_base_sha"] {
        for bad in [
            json!(""),
            json!("0123456789ab"),
            json!(upper_sha),
            json!(non_hex_sha),
            json!(sha_39),
            json!(sha_41),
            json!(format!(" {head_sha}")),
            json!(format!("{head_sha} ")),
            json!(99),
            json!(null),
        ] {
            cases.push(valid(sha_key, bad));
        }
    }
    for bad in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("2"),
        json!(true),
        json!(null),
        json!(u64::MAX),
    ] {
        cases.push(valid("expected_epoch", bad));
    }
    for (k, v) in [
        ("repo_cwd", json!("/tmp/repo")),
        ("remote_url", json!("https://example.invalid/r.git")),
        ("credentials", json!("tok")),
        ("refspec", json!("HEAD:refs/heads/main")),
        ("base_branch", json!("main")),
        ("scanner_path", json!("/tmp/evil.py")),
        ("flags", json!(["--no-verify"])),
        ("args", json!(["HEAD"])),
        ("extra", json!(true)),
    ] {
        cases.push(valid(k, v));
    }

    let reqs: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(idx, args)| {
            json!({
                "jsonrpc": "2.0",
                "id": idx + 1,
                "method": "tools/call",
                "params": { "name": "run_privacy_scan", "arguments": args }
            })
        })
        .collect();
    let replies = run_rpc(&cfg, &reqs);
    assert_eq!(replies.len(), cases.len());
    for (reply, args) in replies.iter().zip(cases.iter()) {
        assert_eq!(
            reply["result"]["isError"], true,
            "run_privacy_scan({args}) should fail validation: {reply}"
        );
        let msg = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(
            !msg.contains("daemon auth file"),
            "run_privacy_scan({args}) reached auth/HTTP path: {msg}"
        );
        assert!(
            !msg.contains("connect"),
            "run_privacy_scan({args}) reached HTTP connect: {msg}"
        );
        assert!(
            !msg.to_ascii_lowercase().contains("unknown tool"),
            "run_privacy_scan({args}) hit unknown tool: {msg}"
        );
    }
}

#[test]
fn run_privacy_scan_preserves_statuses_and_redacts_daemon_output() {
    let cred = "fixture-privacy-bearer-secret-8181";
    let head_sha = "abcdef0123456789abcdef0123456789abcdef01";
    let base_sha = "1111111111111111111111111111111111111111";
    let recorded: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec = recorded.clone();
    let (port, handle) = spawn_mock_daemon(
        Arc::new((Mutex::new(false), Condvar::new())),
        move |method, path, _auth, body| {
            rec.lock()
                .unwrap()
                .push((method.to_owned(), path.to_owned(), body.to_owned()));
            match (method, path) {
                ("POST", "/api/tickets/t-clean/delivery-privacy") => (
                    200,
                    json!({
                        "status": "clean",
                        "passed": true,
                        "publish_authorized": false,
                        "echo": format!("leaked {cred}")
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-findings/delivery-privacy") => (
                    200,
                    json!({
                        "status": "findings",
                        "passed": false,
                        "publish_authorized": false,
                        "finding_count": 1,
                        "finding_rules": ["email address"],
                        "reason": "privacy_findings"
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-incomplete/delivery-privacy") => (
                    200,
                    json!({
                        "status": "incomplete",
                        "passed": false,
                        "publish_authorized": false,
                        "finding_count": 0,
                        "finding_rules": [],
                        "reason": "scanner_timeout",
                        "echo": format!("leaked {cred}")
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-stale/delivery-privacy") => (
                    409,
                    json!({
                        "status": "stale",
                        "passed": false,
                        "publish_authorized": false,
                        "reason": "control_epoch_changed",
                        "code": "stale",
                        "message": format!("refused with {cred}")
                    })
                    .to_string(),
                ),
                _ => (404, "not found".to_owned()),
            }
        },
    );
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), format!("{cred}\n")).unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };
    let req = |id: u64, ticket_id: &str| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "run_privacy_scan",
                "arguments": {
                    "ticket_id": ticket_id,
                    "lead_branch": "lead/job",
                    "expected_sha": head_sha,
                    "expected_base_sha": base_sha,
                    "expected_epoch": 2
                }
            }
        })
    };
    let replies = run_rpc(
        &cfg,
        &[
            req(1, "t-clean"),
            req(2, "t-findings"),
            req(3, "t-incomplete"),
            req(4, "t-stale"),
        ],
    );

    assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
    let clean_text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!clean_text.contains(cred));
    assert!(clean_text.contains("[REDACTED]"));
    let clean_body: Value = serde_json::from_str(clean_text).unwrap();
    assert_eq!(clean_body["status"], "clean");
    assert_eq!(clean_body["passed"], true);
    assert_eq!(clean_body["publish_authorized"], false);

    assert_eq!(replies[1]["result"]["isError"], false, "{}", replies[1]);
    let findings_body: Value =
        serde_json::from_str(replies[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(findings_body["status"], "findings");
    assert_eq!(findings_body["passed"], false);
    assert_eq!(findings_body["publish_authorized"], false);
    assert_eq!(findings_body["finding_count"], 1);
    assert_eq!(findings_body["finding_rules"], json!(["email address"]));
    assert_eq!(findings_body["reason"], "privacy_findings");

    assert_eq!(replies[2]["result"]["isError"], false, "{}", replies[2]);
    let inc_text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!inc_text.contains(cred));
    assert!(inc_text.contains("[REDACTED]"));
    let inc_body: Value = serde_json::from_str(inc_text).unwrap();
    assert_eq!(inc_body["status"], "incomplete");
    assert_eq!(inc_body["passed"], false);
    assert_eq!(inc_body["publish_authorized"], false);
    assert_eq!(inc_body["reason"], "scanner_timeout");

    let stale_body = parse_stale_409(&replies[3]);
    assert_eq!(stale_body["reason"], "control_epoch_changed");
    assert!(!stale_body["message"].as_str().unwrap().contains(cred));
    assert!(stale_body["message"]
        .as_str()
        .unwrap()
        .contains("[REDACTED]"));

    let calls = recorded.lock().unwrap();
    assert_eq!(calls.len(), 4);
    for (idx, tid) in ["t-clean", "t-findings", "t-incomplete", "t-stale"]
        .iter()
        .enumerate()
    {
        assert_eq!(calls[idx].0, "POST");
        assert_eq!(calls[idx].1, format!("/api/tickets/{tid}/delivery-privacy"));
        assert_eq!(
            serde_json::from_str::<Value>(&calls[idx].2).unwrap(),
            json!({
                "lead_branch": "lead/job",
                "expected_sha": head_sha,
                "expected_base_sha": base_sha,
                "expected_epoch": 2
            })
        );
    }
    drop(calls);

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_privacy_scan_real_router_covers_binding_findings_incomplete_stale_and_auth() {
    // 1. Clean candidate with real bundled privacy_scan.py, auth roles, stale bindings, moved head, and shallow incomplete.
    let dir = tempfile::tempdir().unwrap();
    let lead_branch = "lead/rp-clean";
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let (repo, mirror, base_sha, c1_sha, c2_sha) = setup_delivery_ticket_fixture(
        dir.path(),
        &store,
        lead_branch,
        "fixture@users.noreply.github.com",
        "worker@users.noreply.github.com",
        None,
    );
    let repo_str = repo.to_str().unwrap().to_owned();
    let state_str = dir.path().to_str().unwrap().to_owned();

    let synthetic_secret = "fixture-only-mcp-privacy-secret-9090";
    let net_sentinel = dir.path().join("network-git-invoked");
    dp_git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{synthetic_secret}@example.invalid/org/repo.git"),
        ],
    );
    #[cfg(unix)]
    {
        let sentinel_str = net_sentinel.to_str().unwrap();
        dp_git(
            &repo,
            &[
                "config",
                "credential.helper",
                &format!("!/bin/sh -c 'touch \"{sentinel_str}\"; exit 1'"),
            ],
        );
        dp_git(
            &repo,
            &[
                "config",
                "core.sshCommand",
                &format!("touch \"{sentinel_str}\""),
            ],
        );
    }

    let owner_token = "rp-owner-fixture-token-1111";
    let (_, cli_token) = store.issue_local_cli_device_token("rp-lead").unwrap();
    let (_, legacy_secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "rp-legacy", 60)
        .unwrap();
    let (_, legacy_token) = store.exchange_pairing_ticket(&legacy_secret, None).unwrap();
    let (_, reader_secret) = store
        .create_device_invite(
            polyclave_proto::ClientKind::Cli,
            "rp-reader".into(),
            60,
            polyclave_store::stage3::DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = store.exchange_pairing_ticket(&reader_secret, None).unwrap();
    let secrets = [
        synthetic_secret,
        owner_token,
        cli_token.as_str(),
        legacy_token.as_str(),
        reader_token.as_str(),
    ];

    let (auth_file, in_tx, out_rx, srv_stdio, hub, srv) =
        start_delivery_mcp_harness(dir.path(), &store, owner_token).await;
    let call = |id: u64, name: &str, arguments: Value| -> Value {
        let reply = call_mcp_checked(&in_tx, &out_rx, id, name, arguments, &secrets);
        if name == "run_privacy_scan" {
            let text = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
            assert!(!text.contains(&repo_str), "leaked repo path: {text}");
            assert!(!text.contains(&state_str), "leaked state path: {text}");
        }
        reply
    };
    let scan_args = |sha: &str, base: &str, epoch: i64| {
        json!({
            "ticket_id": "t-dp",
            "lead_branch": lead_branch,
            "expected_sha": sha,
            "expected_base_sha": base,
            "expected_epoch": epoch
        })
    };

    let repo_refs_initial = dp_git(&repo, &["for-each-ref"]);
    let repo_head_initial = dp_git(&repo, &["rev-parse", "HEAD"]);
    let mirror_refs_initial = dp_git(&mirror, &["for-each-ref"]);
    let status_initial = dp_git(&repo, &["status", "--porcelain"]);

    // Internal hub mode (epoch 1) rejects scan as stale 409.
    let mode_stale = parse_stale_409(&call(
        1,
        "run_privacy_scan",
        scan_args(&c2_sha, &base_sha, 1),
    ));
    assert_eq!(mode_stale["reason"], "control_mode_changed");

    // Switch to external_hub (epoch 1 -> 2).
    let ext = call(
        2,
        "set_control_mode",
        json!({
            "repo_cwd": repo_str,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-privacy"
        }),
    );
    assert_eq!(ext["result"]["isError"], false, "{ext}");

    // ReadOnly and Legacy paired device tokens are rejected with HTTP 403.
    std::fs::write(&auth_file, format!("{reader_token}\n")).unwrap();
    let r_reader = call(3, "run_privacy_scan", scan_args(&c2_sha, &base_sha, 2));
    assert_eq!(r_reader["result"]["isError"], true, "{r_reader}");
    assert!(
        r_reader["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("HTTP 403"),
        "{r_reader}"
    );
    std::fs::write(&auth_file, format!("{legacy_token}\n")).unwrap();
    let r_legacy = call(4, "run_privacy_scan", scan_args(&c2_sha, &base_sha, 2));
    assert_eq!(r_legacy["result"]["isError"], true, "{r_legacy}");
    assert!(
        r_legacy["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("HTTP 403"),
        "{r_legacy}"
    );

    // LocalCli (mcp-setup) and Owner tokens both succeed with clean bound evidence and publish_authorized=false.
    std::fs::write(&auth_file, format!("{cli_token}\n")).unwrap();
    let r_cli = call(5, "run_privacy_scan", scan_args(&c2_sha, &base_sha, 2));
    assert_eq!(r_cli["result"]["isError"], false, "{r_cli}");
    let cli_report: Value =
        serde_json::from_str(r_cli["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(cli_report["status"], "clean");
    assert_eq!(cli_report["passed"], true);
    assert_eq!(cli_report["publish_authorized"], false);
    assert_eq!(cli_report["ticket_id"], "t-dp");
    assert_eq!(cli_report["source_branch"], lead_branch);
    assert_eq!(
        cli_report["source_ref"],
        format!("refs/heads/{lead_branch}")
    );
    assert_eq!(cli_report["source_sha"], c2_sha);
    assert_eq!(cli_report["target_branch"], "main");
    assert_eq!(cli_report["target_ref"], "refs/heads/main");
    assert_eq!(cli_report["target_sha"], base_sha);
    assert_eq!(cli_report["range"], format!("{base_sha}..{c2_sha}"));
    assert_eq!(cli_report["commit_count"], 2);
    assert_eq!(cli_report["control_mode"], "external_hub");
    assert_eq!(cli_report["control_epoch"], 2);
    let scanner_version = cli_report["scanner_version"].as_str().unwrap();
    assert!(
        scanner_version.starts_with("privacy-scan-py:sha256:") && scanner_version.len() == 87,
        "unexpected scanner_version: {scanner_version}"
    );
    assert_eq!(cli_report["finding_count"], 0);
    assert_eq!(cli_report["finding_rules"], json!([]));
    assert!(cli_report.get("reason").is_none());

    std::fs::write(&auth_file, format!("{owner_token}\n")).unwrap();
    let r_owner = call(6, "run_privacy_scan", scan_args(&c2_sha, &base_sha, 2));
    assert_eq!(r_owner["result"]["isError"], false, "{r_owner}");
    let owner_report: Value =
        serde_json::from_str(r_owner["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(owner_report, cli_report);

    // preview_delivery still reports privacy_scan missing and publish_authorized=false.
    let r_prev = call(
        7,
        "preview_delivery",
        json!({"ticket_id": "t-dp", "lead_branch": lead_branch, "expected_sha": c2_sha}),
    );
    assert_eq!(r_prev["result"]["isError"], false, "{r_prev}");
    let preview: Value =
        serde_json::from_str(r_prev["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(preview["publish_authorized"], false);
    assert!(preview["missing_gates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g == "privacy_scan"));

    // Stale epoch, base SHA, and head SHA bindings return HTTP 409 stale.
    let epoch_low = parse_stale_409(&call(
        8,
        "run_privacy_scan",
        scan_args(&c2_sha, &base_sha, 1),
    ));
    assert_eq!(epoch_low["reason"], "control_epoch_changed");
    let epoch_high = parse_stale_409(&call(
        9,
        "run_privacy_scan",
        scan_args(&c2_sha, &base_sha, 3),
    ));
    assert_eq!(epoch_high["reason"], "control_epoch_changed");
    let bad_base = parse_stale_409(&call(
        10,
        "run_privacy_scan",
        scan_args(&c2_sha, &c1_sha, 2),
    ));
    assert_eq!(bad_base["reason"], "base_sha_mismatch");
    let bad_head = parse_stale_409(&call(
        11,
        "run_privacy_scan",
        scan_args(&c1_sha, &base_sha, 2),
    ));
    assert_eq!(bad_head["reason"], "head_sha_mismatch");

    assert_eq!(dp_git(&repo, &["for-each-ref"]), repo_refs_initial);
    assert_eq!(dp_git(&repo, &["rev-parse", "HEAD"]), repo_head_initial);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);
    assert_eq!(dp_git(&repo, &["status", "--porcelain"]), status_initial);

    // Moving the lead branch head rejects the stale expected_sha with HTTP 409.
    let moved_sha = dp_git(
        &repo,
        &[
            "commit-tree",
            &format!("{c2_sha}^{{tree}}"),
            "-p",
            &c2_sha,
            "-m",
            "moved head",
        ],
    );
    dp_git(
        &repo,
        &[
            "update-ref",
            &format!("refs/heads/{lead_branch}"),
            &moved_sha,
        ],
    );
    let moved_stale = parse_stale_409(&call(
        12,
        "run_privacy_scan",
        scan_args(&c2_sha, &base_sha, 2),
    ));
    assert_eq!(moved_stale["reason"], "head_sha_mismatch");
    dp_git(
        &repo,
        &["update-ref", &format!("refs/heads/{lead_branch}"), &c2_sha],
    );

    // Shallow history returns status="incomplete" (not clean, not push-authorized).
    let shallow_file = repo.join(".git/shallow");
    std::fs::write(&shallow_file, format!("{base_sha}\n")).unwrap();
    let r_shallow = call(13, "run_privacy_scan", scan_args(&c2_sha, &base_sha, 2));
    assert_eq!(r_shallow["result"]["isError"], false, "{r_shallow}");
    let shallow_report: Value =
        serde_json::from_str(r_shallow["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(shallow_report["status"], "incomplete");
    assert_eq!(shallow_report["passed"], false);
    assert_eq!(shallow_report["publish_authorized"], false);
    assert_eq!(shallow_report["reason"], "shallow_repository");
    std::fs::remove_file(&shallow_file).unwrap();

    // Switching back to internal_hub (epoch 2 -> 3) rejects old epoch 2 with HTTP 409 stale.
    let r_int = call(
        14,
        "set_control_mode",
        json!({
            "repo_cwd": repo_str,
            "control_mode": "internal_hub",
            "expected_epoch": 2
        }),
    );
    assert_eq!(r_int["result"]["isError"], false, "{r_int}");
    let after_mode = parse_stale_409(&call(
        15,
        "run_privacy_scan",
        scan_args(&c2_sha, &base_sha, 2),
    ));
    assert_eq!(after_mode["reason"], "control_mode_changed");

    assert!(dp_git(&repo, &["for-each-ref", "refs/remotes"]).is_empty());
    assert!(!net_sentinel.exists());
    assert_eq!(dp_git(&repo, &["for-each-ref"]), repo_refs_initial);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);
    let tmp_dir = dir.path().join("tmp");
    if tmp_dir.is_dir() {
        let leftover: Vec<_> = std::fs::read_dir(&tmp_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("delivery-privacy-")
            })
            .collect();
        assert!(leftover.is_empty(), "leftover scratch dirs: {leftover:?}");
    }

    drop(in_tx);
    srv_stdio.await.unwrap();
    hub.close().await;
    srv.abort();

    // 2. Synthetic findings return status="findings" without leaking matched bytes, paths, or blob IDs.
    let dirty_dir = tempfile::tempdir().unwrap();
    let dirty_branch = "lead/rp-dirty";
    let leak_path = ["/", "Users", "/fixture/private-secret.txt"].concat();
    let leak_email = ["synthetic-leak", "@", "private.invalid"].concat();
    let leak_body = format!("{leak_path}\n{leak_email}\n");
    let dirty_store = Store::open(dirty_dir.path().join("hub.db")).unwrap();
    let (dirty_repo, dirty_mirror, dirty_base, _dirty_c1, dirty_head) =
        setup_delivery_ticket_fixture(
            dirty_dir.path(),
            &dirty_store,
            dirty_branch,
            "fixture@users.noreply.github.com",
            "worker@users.noreply.github.com",
            Some(("src/leak-file.txt", &leak_body)),
        );
    let dirty_repo_str = dirty_repo.to_str().unwrap().to_owned();
    let dirty_state_str = dirty_dir.path().to_str().unwrap().to_owned();
    let leak_blob = dp_git(
        &dirty_repo,
        &["rev-parse", &format!("{dirty_head}:src/leak-file.txt")],
    );
    let dirty_mirror_initial = dp_git(&dirty_mirror, &["for-each-ref"]);
    let dirty_owner = "rp-dirty-owner-token-2222";
    let (_df, d_in, d_out, d_stdio, d_hub, d_srv) =
        start_delivery_mcp_harness(dirty_dir.path(), &dirty_store, dirty_owner).await;
    let d_ext = call_mcp_checked(
        &d_in,
        &d_out,
        1,
        "set_control_mode",
        json!({
            "repo_cwd": dirty_repo_str,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-dirty"
        }),
        &[dirty_owner],
    );
    assert_eq!(d_ext["result"]["isError"], false, "{d_ext}");
    let d_scan = call_mcp_checked(
        &d_in,
        &d_out,
        2,
        "run_privacy_scan",
        json!({
            "ticket_id": "t-dp",
            "lead_branch": dirty_branch,
            "expected_sha": dirty_head,
            "expected_base_sha": dirty_base,
            "expected_epoch": 2
        }),
        &[
            dirty_owner,
            &leak_path,
            &leak_email,
            "src/leak-file.txt",
            "leak-file",
            &leak_blob[..12],
            &dirty_repo_str,
            &dirty_state_str,
            "privacy-scan:",
        ],
    );
    assert_eq!(d_scan["result"]["isError"], false, "{d_scan}");
    let d_report: Value =
        serde_json::from_str(d_scan["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(d_report["status"], "findings");
    assert_eq!(d_report["passed"], false);
    assert_eq!(d_report["publish_authorized"], false);
    assert_eq!(d_report["finding_count"], 2);
    assert_eq!(
        d_report["finding_rules"],
        json!(["email address", "private path or secret"])
    );
    assert_eq!(d_report["reason"], "privacy_findings");
    assert_eq!(d_report["source_sha"], dirty_head);
    assert_eq!(d_report["target_sha"], dirty_base);
    assert_eq!(d_report["control_epoch"], 2);
    assert_eq!(d_report["scanner_version"], scanner_version);
    assert_eq!(
        dp_git(&dirty_mirror, &["for-each-ref"]),
        dirty_mirror_initial
    );

    drop(d_in);
    d_stdio.await.unwrap();
    d_hub.close().await;
    d_srv.abort();
}

fn parse_http_error_json(reply: &Value, expected_status: u16) -> Value {
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    let prefix = format!("HTTP {expected_status}: ");
    let body_str = text
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("expected {prefix}reply, got: {text}"));
    serde_json::from_str(body_str)
        .unwrap_or_else(|e| panic!("expected JSON {expected_status} body ({e}): {body_str}"))
}

fn assert_no_privacy_scratch_dirs(state_dir: &std::path::Path) {
    let tmp_dir = state_dir.join("tmp");
    if tmp_dir.is_dir() {
        let leftover: Vec<_> = std::fs::read_dir(&tmp_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("delivery-privacy-")
            })
            .collect();
        assert!(leftover.is_empty(), "leftover scratch dirs: {leftover:?}");
    }
}

#[test]
fn push_branch_schema_is_strict_and_accurate() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = LeadMcpConfig {
        port: 4310,
        state_dir: tmp.path().to_path_buf(),
    };
    let replies = run_rpc(
        &cfg,
        &[json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})],
    );
    let arr = replies[0]["result"]["tools"].as_array().unwrap();
    assert_eq!(
        arr.iter().filter(|t| t["name"] == "push_branch").count(),
        1,
        "push_branch must appear exactly once in tools/list"
    );
    let tool = arr.iter().find(|t| t["name"] == "push_branch").unwrap();
    assert_eq!(
        tool["annotations"],
        json!({
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": true
        })
    );
    assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        tool["inputSchema"]["required"],
        json!([
            "ticket_id",
            "lead_branch",
            "expected_sha",
            "expected_base_sha",
            "expected_epoch"
        ])
    );
    let props = tool["inputSchema"]["properties"].as_object().unwrap();
    assert_eq!(props.len(), 5);
    for key in [
        "ticket_id",
        "lead_branch",
        "expected_sha",
        "expected_base_sha",
    ] {
        assert_eq!(props[key]["type"], "string", "expected string for {key}");
    }
    assert_eq!(props["expected_epoch"]["type"], "integer");
    assert_eq!(props["expected_epoch"]["minimum"], 1);
    for forbidden in [
        "repo_cwd",
        "remote_url",
        "url",
        "credentials",
        "refspec",
        "base_branch",
        "scanner_path",
        "flags",
        "args",
        "command",
        "authorization",
        "approved",
        "skip_scan",
        "force",
        "publish",
        "merge",
    ] {
        assert!(
            !props.contains_key(forbidden),
            "{forbidden} must not be exposed in push_branch schema"
        );
    }
    let desc = tool["description"].as_str().unwrap().to_ascii_lowercase();
    for term in ["create-only", "force", "main", "already_published"] {
        assert!(desc.contains(term), "description missing {term}: {desc}");
    }
}

#[test]
fn push_branch_rejects_invalid_args_before_http() {
    let cfg = LeadMcpConfig {
        port: 1,
        state_dir: PathBuf::new(),
    };
    let head_sha = "0123456789abcdef0123456789abcdef01234567";
    let base_sha = "fedcba9876543210fedcba9876543210fedcba98";
    let upper_sha = "0123456789ABCDEF0123456789ABCDEF01234567";
    let non_hex_sha = "0123456789abcdef0123456789abcdef0123456z";
    let sha_39 = &head_sha[..39];
    let sha_41 = format!("{head_sha}a");
    let overlong_branch = format!("lead/{}", "a".repeat(200));

    let valid = |key: &str, value: Value| {
        let mut obj = json!({
            "ticket_id": "t-1",
            "lead_branch": "lead/job",
            "expected_sha": head_sha,
            "expected_base_sha": base_sha,
            "expected_epoch": 2
        });
        obj[key] = value;
        obj
    };
    let mut cases: Vec<Value> = vec![
        json!(null),
        json!({}),
        json!({"lead_branch": "lead/job", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "expected_sha": head_sha, "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_base_sha": base_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": head_sha, "expected_epoch": 2}),
        json!({"ticket_id": "t-1", "lead_branch": "lead/job", "expected_sha": head_sha, "expected_base_sha": base_sha}),
        // Equal head and base SHA (empty range).
        valid("expected_sha", json!(base_sha)),
    ];
    for bad in [
        json!(""),
        json!("   "),
        json!("../bad"),
        json!("t/1"),
        json!("t\\1"),
        json!("t?x=1"),
        json!("t#frag"),
        json!("t%2f1"),
        json!(" t-1 "),
        json!("t\0id"),
        json!(123),
        json!(null),
    ] {
        cases.push(valid("ticket_id", bad));
    }
    for bad in [
        json!(""),
        json!("main"),
        json!("refs/heads/lead/job"),
        json!("refs/remotes/origin/lead/job"),
        json!("agent/r1/a1"),
        json!("lead/"),
        json!("lead/bad branch"),
        json!("lead/a:b"),
        json!("lead/a..b"),
        json!("lead/a@{0}"),
        json!("lead/a~1"),
        json!("lead/a^1"),
        json!("lead/a?b"),
        json!("lead/a*b"),
        json!("lead/a[b"),
        json!("lead/a\\b"),
        json!("lead/a//b"),
        json!("lead/a/"),
        json!("lead/.hidden"),
        json!("lead/a.lock"),
        json!("lead/a."),
        json!(" lead/job"),
        json!("lead/job "),
        json!("lead/a\nb"),
        json!(overlong_branch),
        json!(42),
        json!(null),
    ] {
        cases.push(valid("lead_branch", bad));
    }
    for sha_key in ["expected_sha", "expected_base_sha"] {
        for bad in [
            json!(""),
            json!("0123456789ab"),
            json!(upper_sha),
            json!(non_hex_sha),
            json!(sha_39),
            json!(sha_41),
            json!(format!(" {head_sha}")),
            json!(format!("{head_sha} ")),
            json!(99),
            json!(null),
        ] {
            cases.push(valid(sha_key, bad));
        }
    }
    for bad in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("2"),
        json!(true),
        json!(null),
        json!(u64::MAX),
    ] {
        cases.push(valid("expected_epoch", bad));
    }
    for (k, v) in [
        ("repo_cwd", json!("/tmp/repo")),
        ("remote_url", json!("https://example.invalid/r.git")),
        ("url", json!("https://example.invalid/r.git")),
        ("credentials", json!("tok")),
        ("refspec", json!("HEAD:refs/heads/main")),
        ("base_branch", json!("main")),
        ("scanner_path", json!("/tmp/evil.py")),
        ("flags", json!(["--force"])),
        ("args", json!(["--force"])),
        ("command", json!("git push --force")),
        ("authorization", json!(true)),
        ("approved", json!(true)),
        ("skip_scan", json!(true)),
        ("force", json!(true)),
        ("publish", json!(true)),
        ("extra", json!(true)),
    ] {
        cases.push(valid(k, v));
    }

    let reqs: Vec<Value> = cases
        .iter()
        .enumerate()
        .map(|(idx, args)| {
            json!({
                "jsonrpc": "2.0",
                "id": idx + 1,
                "method": "tools/call",
                "params": { "name": "push_branch", "arguments": args }
            })
        })
        .collect();
    let replies = run_rpc(&cfg, &reqs);
    assert_eq!(replies.len(), cases.len());
    for (reply, args) in replies.iter().zip(cases.iter()) {
        assert_eq!(
            reply["result"]["isError"], true,
            "push_branch({args}) should fail validation: {reply}"
        );
        let msg = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
        assert!(
            !msg.contains("daemon auth file"),
            "push_branch({args}) reached auth/HTTP path: {msg}"
        );
        assert!(
            !msg.contains("connect"),
            "push_branch({args}) reached HTTP connect: {msg}"
        );
        assert!(
            !msg.to_ascii_lowercase().contains("unknown tool"),
            "push_branch({args}) hit unknown tool: {msg}"
        );
    }

    // Non-object arguments are rejected by JSON-RPC framing with -32602 before dispatch.
    let non_object_reqs = [json!([]), json!("bad")]
        .into_iter()
        .enumerate()
        .map(|(idx, args)| {
            json!({
                "jsonrpc": "2.0",
                "id": 1000 + idx,
                "method": "tools/call",
                "params": { "name": "push_branch", "arguments": args }
            })
        })
        .collect::<Vec<_>>();
    let non_object_replies = run_rpc(&cfg, &non_object_reqs);
    assert_eq!(non_object_replies.len(), 2);
    for reply in non_object_replies {
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }
}

#[test]
fn push_branch_forwards_strict_payload_and_redacts_daemon_output() {
    let cred = "fixture-push-bearer-secret-9292";
    let head_sha = "abcdef0123456789abcdef0123456789abcdef01";
    let base_sha = "1111111111111111111111111111111111111111";
    let recorded: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let rec = recorded.clone();
    let (port, handle) = spawn_mock_daemon(
        Arc::new((Mutex::new(false), Condvar::new())),
        move |method, path, _auth, body| {
            rec.lock()
                .unwrap()
                .push((method.to_owned(), path.to_owned(), body.to_owned()));
            match (method, path) {
                ("POST", "/api/tickets/t-pushed/delivery-push") => (
                    200,
                    json!({
                        "status": "pushed",
                        "pushed": true,
                        "push_attempted": true,
                        "remote_confirmed": true,
                        "publish_authorized": false,
                        "merge_approved": false,
                        "echo": format!("leaked {cred}")
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-repeat/delivery-push") => (
                    200,
                    json!({
                        "status": "already_published",
                        "pushed": false,
                        "push_attempted": false,
                        "remote_confirmed": true,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-recon/delivery-push") => (
                    200,
                    json!({
                        "status": "reconciled",
                        "pushed": false,
                        "push_attempted": true,
                        "remote_confirmed": true,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-conflict/delivery-push") => (
                    409,
                    json!({
                        "code": "candidate_conflict",
                        "reason": "candidate_conflict",
                        "message": format!("refused with {cred}"),
                        "push_attempted": false,
                        "remote_confirmed": false,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                ("POST", "/api/tickets/t-ambig/delivery-push") => (
                    502,
                    json!({
                        "code": "ambiguous_transport",
                        "reason": "ambiguous_transport",
                        "message": format!("failed with {cred}"),
                        "push_attempted": true,
                        "remote_confirmed": false,
                        "publish_authorized": false,
                        "merge_approved": false
                    })
                    .to_string(),
                ),
                _ => (404, "not found".to_owned()),
            }
        },
    );
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(crate::local_auth_path(tmp.path()), format!("{cred}\n")).unwrap();
    let cfg = LeadMcpConfig {
        port,
        state_dir: tmp.path().to_path_buf(),
    };
    let req = |id: u64, ticket_id: &str| {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "push_branch",
                "arguments": {
                    "ticket_id": ticket_id,
                    "lead_branch": "lead/job",
                    "expected_sha": head_sha,
                    "expected_base_sha": base_sha,
                    "expected_epoch": 2
                }
            }
        })
    };
    let replies = run_rpc(
        &cfg,
        &[
            req(1, "t-pushed"),
            req(2, "t-repeat"),
            req(3, "t-recon"),
            req(4, "t-conflict"),
            req(5, "t-ambig"),
        ],
    );

    assert_eq!(replies[0]["result"]["isError"], false, "{}", replies[0]);
    let pushed_text = replies[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!pushed_text.contains(cred));
    assert!(pushed_text.contains("[REDACTED]"));
    let pushed_body: Value = serde_json::from_str(pushed_text).unwrap();
    assert_eq!(pushed_body["status"], "pushed");
    assert_eq!(pushed_body["pushed"], true);
    assert_eq!(pushed_body["remote_confirmed"], true);
    assert_eq!(pushed_body["merge_approved"], false);

    assert_eq!(replies[1]["result"]["isError"], false, "{}", replies[1]);
    let repeat_body: Value =
        serde_json::from_str(replies[1]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(repeat_body["status"], "already_published");
    assert_eq!(repeat_body["push_attempted"], false);

    assert_eq!(replies[2]["result"]["isError"], false, "{}", replies[2]);
    let recon_body: Value =
        serde_json::from_str(replies[2]["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(recon_body["status"], "reconciled");
    assert_eq!(recon_body["push_attempted"], true);
    assert_eq!(recon_body["remote_confirmed"], true);

    let conflict = parse_http_error_json(&replies[3], 409);
    assert_eq!(conflict["code"], "candidate_conflict");
    assert_eq!(conflict["push_attempted"], false);
    assert!(!conflict["message"].as_str().unwrap().contains(cred));
    assert!(conflict["message"].as_str().unwrap().contains("[REDACTED]"));

    let ambig = parse_http_error_json(&replies[4], 502);
    assert_eq!(ambig["code"], "ambiguous_transport");
    assert_eq!(ambig["push_attempted"], true);
    assert!(!ambig["message"].as_str().unwrap().contains(cred));
    assert!(ambig["message"].as_str().unwrap().contains("[REDACTED]"));

    let calls = recorded.lock().unwrap();
    assert_eq!(calls.len(), 5);
    for (idx, tid) in ["t-pushed", "t-repeat", "t-recon", "t-conflict", "t-ambig"]
        .iter()
        .enumerate()
    {
        assert_eq!(calls[idx].0, "POST");
        assert_eq!(calls[idx].1, format!("/api/tickets/{tid}/delivery-push"));
        assert_eq!(
            serde_json::from_str::<Value>(&calls[idx].2).unwrap(),
            json!({
                "lead_branch": "lead/job",
                "expected_sha": head_sha,
                "expected_base_sha": base_sha,
                "expected_epoch": 2
            })
        );
    }
    drop(calls);

    let _ = http_json_call(
        port,
        "GET",
        "/__shutdown",
        cred,
        None,
        Instant::now() + DEFAULT_HTTP_TIMEOUT,
        None,
    );
    handle.join().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_branch_real_router_isolated_end_to_end_and_recovery() {
    use crate::hub_api::delivery_push_test_support::{
        init_bare_remote, remote_tip, IsolatedBareRemotePusher,
    };
    use polyclave_store::OriginSnapshot;

    // 1. Clean candidate via real MCP -> router -> isolated disposable bare remote.
    let dir = tempfile::tempdir().unwrap();
    let lead_branch = "lead/pb-ok";
    let store = Store::open(dir.path().join("hub.db")).unwrap();
    let (repo, mirror, base_sha, c1_sha, c2_sha) = setup_delivery_ticket_fixture(
        dir.path(),
        &store,
        lead_branch,
        "fixture@users.noreply.github.com",
        "worker@users.noreply.github.com",
        None,
    );
    for run_id in ["rd0000001", "rd0000002"] {
        store
            .record_run_origin_snapshot(
                run_id,
                OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
    }
    let repo_str = repo.to_str().unwrap().to_owned();
    let state_str = dir.path().to_str().unwrap().to_owned();

    // Poison live .git/config origin and install Unix sentinels to prove live config/network are untouched.
    let synthetic_secret = "fixture-only-mcp-push-secret-9191";
    let net_sentinel = dir.path().join("network-git-invoked");
    dp_git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://user:{synthetic_secret}@example.invalid/evil/other.git"),
        ],
    );
    #[cfg(unix)]
    {
        let sentinel_str = net_sentinel.to_str().unwrap();
        dp_git(
            &repo,
            &[
                "config",
                "credential.helper",
                &format!("!/bin/sh -c 'touch \"{sentinel_str}\"; exit 1'"),
            ],
        );
        dp_git(
            &repo,
            &[
                "config",
                "core.sshCommand",
                &format!("touch \"{sentinel_str}\""),
            ],
        );
    }

    let bare_remote = init_bare_remote(dir.path(), "pb-remote.git", &repo, &base_sha);
    let bare_str = bare_remote.to_str().unwrap().to_owned();
    let pusher = Arc::new(IsolatedBareRemotePusher::default());
    pusher.register_remote("org/repo", bare_remote.clone());

    let owner_token = "pb-owner-fixture-token-1111";
    let (_, cli_token) = store.issue_local_cli_device_token("pb-lead").unwrap();
    let (_, legacy_secret) = store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "pb-legacy", 60)
        .unwrap();
    let (_, legacy_token) = store.exchange_pairing_ticket(&legacy_secret, None).unwrap();
    let (_, reader_secret) = store
        .create_device_invite(
            polyclave_proto::ClientKind::Cli,
            "pb-reader".into(),
            60,
            polyclave_store::stage3::DeviceAccess::ReadOnly {
                project_ids: vec!["hub".into()],
            },
        )
        .unwrap();
    let (_, reader_token) = store.exchange_pairing_ticket(&reader_secret, None).unwrap();
    let secrets = [
        synthetic_secret,
        owner_token,
        cli_token.as_str(),
        legacy_token.as_str(),
        reader_token.as_str(),
    ];

    let (auth_file, in_tx, out_rx, srv_stdio, hub, srv) =
        start_delivery_mcp_harness(dir.path(), &store, owner_token).await;
    hub.set_candidate_pusher(pusher.clone());

    let call = |id: u64, name: &str, arguments: Value| -> Value {
        let reply = call_mcp_checked(&in_tx, &out_rx, id, name, arguments, &secrets);
        if name == "push_branch" {
            let text = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
            for path_frag in [repo_str.as_str(), state_str.as_str(), bare_str.as_str()] {
                assert!(!text.contains(path_frag), "leaked path {path_frag}: {text}");
            }
        }
        reply
    };
    let push_args = |tid: &str, branch: &str, sha: &str, base: &str, epoch: i64| {
        json!({
            "ticket_id": tid,
            "lead_branch": branch,
            "expected_sha": sha,
            "expected_base_sha": base,
            "expected_epoch": epoch
        })
    };

    let repo_head_initial = dp_git(&repo, &["rev-parse", "HEAD"]);
    let mirror_refs_initial = dp_git(&mirror, &["for-each-ref"]);
    let status_initial = dp_git(&repo, &["status", "--porcelain"]);

    // Default internal_hub mode refuses push (0 remote calls).
    let mode_err = parse_http_error_json(
        &call(
            1,
            "push_branch",
            push_args("t-dp", lead_branch, &c2_sha, &base_sha, 1),
        ),
        409,
    );
    assert_eq!(mode_err["reason"], "control_mode_changed");
    assert_eq!(mode_err["push_attempted"], false);
    assert_eq!(pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 0);

    // Switch to external_hub (epoch 1 -> 2).
    let ext = call(
        2,
        "set_control_mode",
        json!({
            "repo_cwd": repo_str,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-push"
        }),
    );
    assert_eq!(ext["result"]["isError"], false, "{ext}");

    // ReadOnly and Legacy tokens are rejected with HTTP 403 before touching remote.
    for (id, tok) in [(3, reader_token.as_str()), (4, legacy_token.as_str())] {
        std::fs::write(&auth_file, format!("{tok}\n")).unwrap();
        let denied = call(
            id,
            "push_branch",
            push_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
        );
        assert_eq!(denied["result"]["isError"], true, "{denied}");
        assert!(
            denied["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("HTTP 403"),
            "{denied}"
        );
    }
    assert_eq!(pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 0);

    // LocalCli token pushes exact candidate SHA and leaves main untouched.
    std::fs::write(&auth_file, format!("{cli_token}\n")).unwrap();
    let pushed = call(
        5,
        "push_branch",
        push_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(pushed["result"]["isError"], false, "{pushed}");
    let body: Value =
        serde_json::from_str(pushed["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(body["status"], "pushed");
    assert_eq!(body["pushed"], true);
    assert_eq!(body["push_attempted"], true);
    assert_eq!(body["remote_confirmed"], true);
    assert_eq!(body["publish_authorized"], false);
    assert_eq!(body["merge_approved"], false);
    assert_eq!(body["ticket_id"], "t-dp");
    assert_eq!(body["repo_slug"], "org/repo");
    assert_eq!(body["source_branch"], lead_branch);
    assert_eq!(body["source_sha"], c2_sha);
    assert_eq!(body["target_branch"], "main");
    assert_eq!(body["target_sha"], base_sha);
    assert_eq!(body["control_mode"], "external_hub");
    assert_eq!(body["control_epoch"], 2);
    assert_eq!(body["privacy"]["status"], "clean");
    assert_eq!(body["privacy"]["passed"], true);
    assert_eq!(body["remote"]["repo_slug"], "org/repo");
    assert_eq!(
        body["remote"]["candidate_ref"],
        format!("refs/heads/{lead_branch}")
    );
    assert_eq!(body["remote"]["main_sha"], base_sha);
    assert_eq!(body["remote"]["candidate_sha"], c2_sha);
    assert_eq!(
        remote_tip(&bare_remote, "refs/heads/main"),
        Some(base_sha.clone())
    );
    assert_eq!(
        remote_tip(&bare_remote, &format!("refs/heads/{lead_branch}")),
        Some(c2_sha.clone())
    );
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 1);
    assert_eq!(pusher.before_send_calls.load(Ordering::SeqCst), 1);
    assert_no_privacy_scratch_dirs(dir.path());

    // Exact-SHA repeat (with owner token) returns already_published without another push.
    std::fs::write(&auth_file, format!("{owner_token}\n")).unwrap();
    let repeat = call(
        6,
        "push_branch",
        push_args("t-dp", lead_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(repeat["result"]["isError"], false, "{repeat}");
    let repeat_body: Value =
        serde_json::from_str(repeat["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(repeat_body["status"], "already_published");
    assert_eq!(repeat_body["pushed"], false);
    assert_eq!(repeat_body["push_attempted"], false);
    assert_eq!(repeat_body["remote_confirmed"], true);
    assert_eq!(repeat_body["publish_authorized"], false);
    assert_eq!(repeat_body["merge_approved"], false);
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 1);

    // Denied stale/wrong bindings on real router.
    for (id, tid, sha, base, epoch, expected_status, expected_reason) in [
        (
            7,
            "t-dp",
            c2_sha.as_str(),
            base_sha.as_str(),
            1,
            409,
            "control_epoch_changed",
        ),
        (
            8,
            "t-dp",
            c2_sha.as_str(),
            base_sha.as_str(),
            3,
            409,
            "control_epoch_changed",
        ),
        (
            9,
            "t-dp",
            c2_sha.as_str(),
            c1_sha.as_str(),
            2,
            409,
            "base_sha_mismatch",
        ),
        (
            10,
            "t-dp",
            c1_sha.as_str(),
            base_sha.as_str(),
            2,
            409,
            "head_sha_mismatch",
        ),
        (
            11,
            "t-missing",
            c2_sha.as_str(),
            base_sha.as_str(),
            2,
            404,
            "ticket_missing",
        ),
    ] {
        let err = parse_http_error_json(
            &call(
                id,
                "push_branch",
                push_args(tid, lead_branch, sha, base, epoch),
            ),
            expected_status,
        );
        assert_eq!(err["reason"], expected_reason, "id={id}: {err}");
        assert_eq!(err["push_attempted"], false, "id={id}: {err}");
        assert_eq!(err["remote_confirmed"], false, "id={id}: {err}");
        assert_eq!(err["publish_authorized"], false, "id={id}: {err}");
        assert_eq!(err["merge_approved"], false, "id={id}: {err}");
    }
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 1);

    // Existing remote candidate at different commit (even fast-forwardable) is refused.
    let conflict_branch = "lead/pb-conflict";
    dp_git(&repo, &["branch", conflict_branch, &c2_sha]);
    dp_git(&bare_remote, &["branch", conflict_branch, &base_sha]);
    let conflict_err = parse_http_error_json(
        &call(
            12,
            "push_branch",
            push_args("t-dp", conflict_branch, &c2_sha, &base_sha, 2),
        ),
        409,
    );
    assert_eq!(conflict_err["code"], "candidate_conflict");
    assert_eq!(conflict_err["push_attempted"], false);
    assert_eq!(
        remote_tip(&bare_remote, &format!("refs/heads/{conflict_branch}")),
        Some(base_sha.clone())
    );
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 1);

    // Lost acknowledgement reconciles cleanly via read-back, then repeat returns already_published.
    let recon_branch = "lead/pb-recon";
    dp_git(&repo, &["branch", recon_branch, &c2_sha]);
    pusher.lost_ack.store(true, Ordering::SeqCst);
    let recon = call(
        13,
        "push_branch",
        push_args("t-dp", recon_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(recon["result"]["isError"], false, "{recon}");
    let recon_body: Value =
        serde_json::from_str(recon["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(recon_body["status"], "reconciled");
    assert_eq!(recon_body["pushed"], false);
    assert_eq!(recon_body["push_attempted"], true);
    assert_eq!(recon_body["remote_confirmed"], true);
    assert_eq!(recon_body["publish_authorized"], false);
    assert_eq!(recon_body["merge_approved"], false);
    assert_eq!(
        remote_tip(&bare_remote, &format!("refs/heads/{recon_branch}")),
        Some(c2_sha.clone())
    );
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 2);

    let recon_repeat = call(
        14,
        "push_branch",
        push_args("t-dp", recon_branch, &c2_sha, &base_sha, 2),
    );
    assert_eq!(recon_repeat["result"]["isError"], false, "{recon_repeat}");
    let recon_repeat_body: Value = serde_json::from_str(
        recon_repeat["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(recon_repeat_body["status"], "already_published");
    assert_eq!(recon_repeat_body["push_attempted"], false);
    assert_eq!(pusher.push_calls.load(Ordering::SeqCst), 2);

    // Local repo main/candidate/HEAD/worktree, mirror refs, and remote main are unchanged.
    assert_eq!(dp_git(&repo, &["rev-parse", "refs/heads/main"]), base_sha);
    assert_eq!(
        dp_git(&repo, &["rev-parse", &format!("refs/heads/{lead_branch}")]),
        c2_sha
    );
    assert_eq!(dp_git(&repo, &["rev-parse", "HEAD"]), repo_head_initial);
    assert_eq!(dp_git(&repo, &["status", "--porcelain"]), status_initial);
    assert_eq!(dp_git(&mirror, &["for-each-ref"]), mirror_refs_initial);
    assert_eq!(
        remote_tip(&bare_remote, "refs/heads/main"),
        Some(base_sha.clone())
    );
    assert!(dp_git(&repo, &["for-each-ref", "refs/remotes"]).is_empty());
    assert!(!net_sentinel.exists());
    assert_no_privacy_scratch_dirs(dir.path());

    drop(in_tx);
    srv_stdio.await.unwrap();
    hub.close().await;
    srv.abort();

    // 2. Privacy findings refuse push via real MCP -> router without touching bare remote or leaking bytes.
    let dirty_dir = tempfile::tempdir().unwrap();
    let dirty_branch = "lead/pb-dirty";
    let leak_path = ["/", "Users", "/fixture/private-push-mcp.txt"].concat();
    let leak_email = ["synthetic-push-leak", "@", "private.invalid"].concat();
    let leak_body = format!("{leak_path}\n{leak_email}\n");
    let dirty_store = Store::open(dirty_dir.path().join("hub.db")).unwrap();
    let (dirty_repo, _dirty_mirror, dirty_base, _dirty_c1, dirty_head) =
        setup_delivery_ticket_fixture(
            dirty_dir.path(),
            &dirty_store,
            dirty_branch,
            "fixture@users.noreply.github.com",
            "worker@users.noreply.github.com",
            Some(("src/leak-file.txt", &leak_body)),
        );
    for run_id in ["rd0000001", "rd0000002"] {
        dirty_store
            .record_run_origin_snapshot(
                run_id,
                OriginSnapshot {
                    urls: vec!["https://github.com/org/repo.git".into()],
                    push_urls: Vec::new(),
                },
            )
            .unwrap();
    }
    let dirty_repo_str = dirty_repo.to_str().unwrap().to_owned();
    let dirty_state_str = dirty_dir.path().to_str().unwrap().to_owned();
    let leak_blob = dp_git(
        &dirty_repo,
        &["rev-parse", &format!("{dirty_head}:src/leak-file.txt")],
    );
    let dirty_remote = init_bare_remote(
        dirty_dir.path(),
        "pb-dirty-remote.git",
        &dirty_repo,
        &dirty_base,
    );
    let dirty_remote_str = dirty_remote.to_str().unwrap().to_owned();
    let dirty_pusher = Arc::new(IsolatedBareRemotePusher::default());
    dirty_pusher.register_remote("org/repo", dirty_remote.clone());
    let dirty_owner = "pb-dirty-owner-token-2222";
    let (_df, d_in, d_out, d_stdio, d_hub, d_srv) =
        start_delivery_mcp_harness(dirty_dir.path(), &dirty_store, dirty_owner).await;
    d_hub.set_candidate_pusher(dirty_pusher.clone());

    let d_ext = call_mcp_checked(
        &d_in,
        &d_out,
        1,
        "set_control_mode",
        json!({
            "repo_cwd": dirty_repo_str,
            "control_mode": "external_hub",
            "expected_epoch": 1,
            "controller_label": "ext-push-dirty"
        }),
        &[dirty_owner],
    );
    assert_eq!(d_ext["result"]["isError"], false, "{d_ext}");
    let d_push = parse_http_error_json(
        &call_mcp_checked(
            &d_in,
            &d_out,
            2,
            "push_branch",
            json!({
                "ticket_id": "t-dp",
                "lead_branch": dirty_branch,
                "expected_sha": dirty_head,
                "expected_base_sha": dirty_base,
                "expected_epoch": 2
            }),
            &[
                dirty_owner,
                &leak_path,
                &leak_email,
                "src/leak-file.txt",
                "leak-file",
                &leak_blob[..12],
                &dirty_repo_str,
                &dirty_state_str,
                &dirty_remote_str,
                "privacy-scan:",
            ],
        ),
        409,
    );
    assert_eq!(d_push["code"], "privacy_findings");
    assert_eq!(d_push["privacy"]["status"], "findings");
    assert_eq!(d_push["privacy"]["finding_count"], 2);
    assert_eq!(d_push["push_attempted"], false);
    assert_eq!(d_push["remote_confirmed"], false);
    assert_eq!(d_push["publish_authorized"], false);
    assert_eq!(d_push["merge_approved"], false);
    assert_eq!(dirty_pusher.ls_remote_calls.load(Ordering::SeqCst), 0);
    assert_eq!(dirty_pusher.push_calls.load(Ordering::SeqCst), 0);
    assert_eq!(
        remote_tip(&dirty_remote, &format!("refs/heads/{dirty_branch}")),
        None
    );
    assert_eq!(
        remote_tip(&dirty_remote, "refs/heads/main"),
        Some(dirty_base)
    );
    assert_no_privacy_scratch_dirs(dirty_dir.path());

    drop(d_in);
    d_stdio.await.unwrap();
    d_hub.close().await;
    d_srv.abort();
}
