use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn command(dir: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polyclaved"));
    cmd.env("POLYCLAVE_STATE_DIR", dir)
        .env("POLYCLAVE_PORT", "0")
        .env_remove("POLYCLAVE_TOKEN");
    cmd
}
#[test]
fn daemon_status_and_stop_real_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut daemon = Daemon(
        command(dir.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dir.path().join("daemon.json").exists() {
        assert!(
            daemon.0.try_wait().unwrap().is_none(),
            "daemon exited before metadata"
        );
        assert!(Instant::now() < deadline, "daemon did not write metadata");
        std::thread::yield_now();
    }
    let status = loop {
        let output = command(dir.path())
            .args(["status", "--json"])
            .output()
            .unwrap();
        if output.status.success() {
            break serde_json::from_slice::<Value>(&output.stdout).unwrap();
        }
        assert!(
            daemon.0.try_wait().unwrap().is_none(),
            "daemon exited before readiness"
        );
        assert!(Instant::now() < deadline, "daemon failed to become ready");
        std::thread::yield_now();
    };
    let metadata: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("daemon.json")).unwrap()).unwrap();
    assert_eq!(status["status"], "running");
    assert_eq!(status["pid"], daemon.0.id());
    assert_eq!(status["port"], metadata["port"]);
    assert_ne!(status["port"], 0);
    let store = polyclave_store::Store::open(dir.path().join("polyclave.sqlite")).unwrap();
    let (_, device_token) = store
        .issue_local_cli_device_token("lifecycle-test")
        .unwrap();
    let port = status["port"].as_u64().unwrap() as u16;
    let mut socket = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(socket, "POST /api/shutdown HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {device_token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    assert!(daemon.0.try_wait().unwrap().is_none());
    assert!(command(dir.path()).arg("stop").status().unwrap().success());
    assert!(daemon.0.wait().unwrap().success());
    assert!(!dir.path().join("daemon.json").exists());
    assert!(!dir.path().join("local-auth.token").exists());
    let output = command(dir.path())
        .env("POLYCLAVE_PORT", "invalid")
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["status"],
        "stopped"
    );
}
#[test]
fn direct_startup_never_writes_credentials_to_service_logs() {
    const SENTINEL: &str = "synthetic-startup-credential";
    let assert_safe = |log: &str| {
        assert!(!log.contains(SENTINEL));
        assert!(!log.contains("#token="));
        // The temporary daemon generates a fresh, 32-hex-character local credential.
        // Do not read it or put captured log contents into assertion diagnostics.
        assert!(!log
            .as_bytes()
            .windows(32)
            .any(|w| w.iter().all(u8::is_ascii_hexdigit)));
    };
    for requested in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let start = || {
            let mut cmd = command(dir.path());
            cmd.env("HOME", dir.path())
                .env("USERPROFILE", dir.path())
                .env("POLYCLAVE_CACHE_DIR", dir.path().join("cache"))
                .env("POLYCLAVE_TOKEN", SENTINEL)
                .env_remove("POLYCLAVE_PRINT_TOKEN");
            if requested {
                cmd.env("POLYCLAVE_PRINT_TOKEN", "1");
            }
            cmd
        };
        let log = dir.path().join("daemon.log");
        let file = std::fs::File::create(&log).unwrap();
        let mut daemon = Daemon(
            start()
                .stdout(file.try_clone().unwrap())
                .stderr(file)
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while !dir.path().join("daemon.json").exists() {
            assert!(daemon.0.try_wait().unwrap().is_none(), "startup failed");
            assert!(Instant::now() < deadline, "daemon did not write metadata");
            std::thread::yield_now();
        }
        assert!(command(dir.path())
            .arg("stop")
            .output()
            .unwrap()
            .status
            .success());
        assert!(daemon.0.wait().unwrap().success());
        let log = std::fs::read_to_string(log).unwrap();
        assert_safe(&log);
        assert!(log.contains("http://127.0.0.1:"));
        assert!(log.contains("local-auth.token"));
        assert_eq!(log.contains("POLYCLAVE_PRINT_TOKEN=1 ignored"), requested);

        let invalid = start().env("POLYCLAVE_PORT", "invalid").output().unwrap();
        assert!(!invalid.status.success());
        assert!(invalid.stdout.is_empty());
        let error = String::from_utf8(invalid.stderr).unwrap();
        assert!(error.contains("invalid loopback port"));
        assert_safe(&error);
    }
}

#[test]
fn stale_metadata_never_signals_live_unrelated_process() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("daemon.json"),
        json!({"pid":std::process::id(), "port":1, "started_at":1}).to_string(),
    )
    .unwrap();
    let output = command(dir.path())
        .env("POLYCLAVE_PORT", "invalid")
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["status"],
        "stopped"
    );
    assert!(!command(dir.path())
        .env("POLYCLAVE_PORT", "invalid")
        .arg("stop")
        .status()
        .unwrap()
        .success());
    assert!(!dir.path().join("daemon.json").exists());
}

fn start_lead(dir: &std::path::Path, port: u16) -> Child {
    let mut child = command(dir)
        .env("POLYCLAVE_PORT", port.to_string())
        .env_remove("POLYCLAVE_NO_AUTOSTART")
        .arg("mcp-lead")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let input = child.stdin.as_mut().unwrap();
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
    )
    .unwrap();
    writeln!(input, "{}", json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_sessions","arguments":{}}})).unwrap();
    input.flush().unwrap();
    child
}

fn lead_result(child: &mut Child) -> Value {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["id"], 1);
    line.clear();
    reader.read_line(&mut line).unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["id"], 2);
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// A free port below the range that the system hands out to outgoing
/// connections. One from that range can be taken by a connection of a parallel
/// test before the daemon binds it.
fn available_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let first = (std::process::id() % 10_000) as u16;
    (0..10_000)
        .map(|_| 20_000 + (first + NEXT.fetch_add(1, Ordering::Relaxed)) % 10_000)
        .find(|port| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, *port)).is_ok())
        .expect("a free port")
}

fn running_pid(dir: &std::path::Path) -> u64 {
    let output = command(dir).args(["status", "--json"]).output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["pid"]
        .as_u64()
        .unwrap()
}

#[test]
fn mcp_lead_starts_daemon_and_stops_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mut lead = Daemon(start_lead(dir.path(), available_port()));
    let result = lead_result(&mut lead.0);
    assert!(result.is_array(), "{result}");
    assert!(running_pid(dir.path()) > 0);
    assert!(command(dir.path()).arg("stop").status().unwrap().success());
    assert!(!dir.path().join("daemon.json").exists());
    assert!(!dir.path().join("local-auth.token").exists());
}

#[test]
fn concurrent_mcp_leads_share_one_daemon() {
    let dir = tempfile::tempdir().unwrap();
    let port = available_port();
    let mut first = Daemon(start_lead(dir.path(), port));
    let mut second = Daemon(start_lead(dir.path(), port));
    let a = lead_result(&mut first.0);
    let pid = running_pid(dir.path());
    let b = lead_result(&mut second.0);
    assert!(a.is_array());
    assert!(b.is_array());
    assert_eq!(pid, running_pid(dir.path()));
    assert!(command(dir.path()).arg("stop").status().unwrap().success());
}

#[cfg(target_os = "macos")]
#[test]
fn service_install_status_uninstall_real_path() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let plist_dir = dir.path().join("agent & <test>");
    let state = dir.path().join("state & <test>");
    let plist = plist_dir.join("dev.polyclave.daemon.plist");
    let run = |action: &str, no_load: bool| {
        let mut cmd = command(&state);
        cmd.args(["service", action, "--plist-dir"]).arg(&plist_dir);
        if no_load {
            cmd.arg("--no-load");
        }
        cmd.env("POLYCLAVE_TOKEN", "private-test-value")
            .output()
            .unwrap()
    };
    let output = run("install", true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let contents = std::fs::read_to_string(&plist).unwrap();
    assert!(contents.contains("dev.polyclave.daemon"));
    assert!(contents.contains(
        &std::fs::canonicalize(env!("CARGO_BIN_EXE_polyclaved"))
            .unwrap()
            .to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    ));
    assert!(!contents.contains("private-test-value"));
    assert!(contents.contains("state &amp; &lt;test&gt;"));
    assert_eq!(
        std::fs::metadata(&plist).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(state.join("daemon.log"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert!(Command::new("plutil")
        .args(["-lint", "--"])
        .arg(&plist)
        .status()
        .unwrap()
        .success());
    let status = run("status", false);
    assert!(status.status.success());
    assert!(String::from_utf8_lossy(&status.stdout).contains("Service installed"));
    assert!(run("uninstall", true).status.success());
    assert!(!plist.exists());
    let status = run("status", false);
    assert!(!status.status.success());
    assert!(String::from_utf8_lossy(&status.stdout).contains("not installed"));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn service_reports_unsupported_os() {
    let dir = tempfile::tempdir().unwrap();
    for action in ["status", "install"] {
        let output = command(dir.path())
            .args(["service", action])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("unsupported"));
    }
}

fn ready_daemon(dir: &std::path::Path, path: &std::ffi::OsStr) -> Daemon {
    let mut daemon = Daemon(
        command(dir)
            .env("POLYCLAVE_PORT", available_port().to_string())
            .env("PATH", path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    // `status` takes the host lock to test it, so it must not run before the
    // daemon holds it.
    while !dir.join("daemon.json").exists() {
        assert!(daemon.0.try_wait().unwrap().is_none(), "startup failed");
        assert!(Instant::now() < deadline, "daemon did not write metadata");
        std::thread::yield_now();
    }
    while !command(dir)
        .args(["status", "--json"])
        .output()
        .unwrap()
        .status
        .success()
    {
        assert!(daemon.0.try_wait().unwrap().is_none(), "startup failed");
        assert!(Instant::now() < deadline, "daemon failed to become ready");
        std::thread::yield_now();
    }
    daemon
}

fn stop_daemon(dir: &std::path::Path, daemon: &mut Daemon) {
    assert!(command(dir).arg("stop").status().unwrap().success());
    assert!(daemon.0.wait().unwrap().success());
}

fn wait_command(dir: &std::path::Path, repo: &std::path::Path, secs: u32) -> Command {
    let mut cmd = command(dir);
    cmd.env_remove("POLYCLAVE_DAEMON_URL")
        .args(["wait", "--timeout-secs", &secs.to_string(), "--repo"])
        .arg(repo);
    cmd
}

fn answered(code: Option<i32>, stdout: &[u8]) -> Value {
    assert_eq!(code, Some(0));
    let text = std::str::from_utf8(stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "{text}");
    serde_json::from_str(text).unwrap()
}

fn answer_of(mut command: Command) -> Value {
    let output = command.output().unwrap();
    answered(output.status.code(), &output.stdout)
}

fn post(dir: &std::path::Path, path: &str, body: Value) -> Value {
    let metadata: Value =
        serde_json::from_slice(&std::fs::read(dir.join("daemon.json")).unwrap()).unwrap();
    let port = metadata["port"].as_u64().unwrap() as u16;
    let token = std::fs::read_to_string(dir.join("local-auth.token")).unwrap();
    let body = body.to_string();
    let mut socket = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    write!(socket, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", token.trim(), body.len()).unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap()
}

/// Reads diagnostics up to the line that holds `marker`.
fn read_until(lines: &mut impl std::io::BufRead, marker: &str) {
    let mut line = String::new();
    while !line.contains(marker) {
        line.clear();
        assert_ne!(lines.read_line(&mut line).unwrap(), 0, "no line: {marker}");
    }
}

#[test]
fn wait_reports_an_ended_run_over_a_daemon_restart() {
    use polyclave_store::ControlMode;
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let repo = scratch.path().join("repo");
    let fake_bin = scratch.path().join("bin");
    std::fs::create_dir_all(&repo).unwrap();
    // Admission compares the canonical path with the stored text, and the
    // temporary folder can lie behind a link, as on macOS.
    let repo = polyclave_os::canonical_real_path(&repo).unwrap();
    std::fs::create_dir_all(&fake_bin).unwrap();
    std::fs::write(repo.join("hello.txt"), "hello\n").unwrap();
    for args in [
        &["init", "-b", "main", "--template="][..],
        &["config", "user.name", "Wait Test"],
        &["config", "user.email", "wait@example.invalid"],
        &["add", "hello.txt"],
        &["commit", "-m", "initial"],
    ] {
        let git = Command::new("git").current_dir(&repo).args(args).output();
        assert!(git.unwrap().status.success(), "git {args:?}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = fake_bin.join("codex");
        std::fs::write(&fake, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    std::fs::write(fake_bin.join("codex.cmd"), "@exit /b 1\r\n").unwrap();
    let path = std::env::join_paths(std::iter::once(fake_bin).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();

    let mut daemon = ready_daemon(&state, &path);
    let repo_cwd = repo.to_str().unwrap().to_owned();
    let store = polyclave_store::Store::open(state.join("polyclave.sqlite")).unwrap();
    let stored = repo_cwd.clone();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('api','API','openai_compat','[\"m1\"]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('hub','Hub','hub',?1,'api','m1','now')",
                [&stored],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                 VALUES('t1','hub',?1,'wait','{\"allowed_paths\":[\"hello.txt\"]}','explicit_user','active','now','now')",
                [&stored],
            )?;
            Ok(())
        })
        .unwrap();
    store
        .set_project_control_state(&repo_cwd, ControlMode::ExternalHub, None, Some("lead"))
        .unwrap();

    // Nothing was confirmed yet, so the first answer comes at once.
    let first = answer_of(wait_command(&state, &repo, 120));
    assert_eq!(first["resync"], true);
    assert_eq!(first["total"], 0);

    let mut waiting = Daemon(
        wait_command(&state, &repo, 120)
            .args(["--ack", &first["cursor"].to_string()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut diagnostics = std::io::BufReader::new(waiting.0.stderr.take().unwrap());
    read_until(&mut diagnostics, "wait: waiting");
    stop_daemon(&state, &mut daemon);
    read_until(&mut diagnostics, "no answer");
    let mut daemon = ready_daemon(&state, &path);
    let run = post(
        &state,
        "/api/runs",
        json!({"ticket_id":"t1", "hub_session_id":"hub", "request_id":"wait-1",
               "vendor":"codex", "repo_cwd":repo_cwd, "instructions":"fail",
               "base_branch":"main"}),
    );
    let mut stdout = Vec::new();
    let mut pipe = waiting.0.stdout.take().unwrap();
    pipe.read_to_end(&mut stdout).unwrap();
    let woke = answered(waiting.0.wait().unwrap().code(), &stdout);
    let item = woke["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == run["id"])
        .unwrap_or_else(|| panic!("{woke}"));
    assert_eq!(item["topic"], "run");
    assert!(!["pending", "running"].contains(&item["status"].as_str().unwrap()));

    // Without an ack the same items come again.
    let again = answer_of(wait_command(&state, &repo, 120));
    assert_eq!(again["items"], woke["items"]);

    // A closed stdout ends the command.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let mut closed = Daemon(
        wait_command(&state, &repo, 120)
            .stdout(writer)
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    assert_eq!(closed.0.wait().unwrap().code(), Some(1));

    let acked = wait_command(&state, &repo, 1)
        .args(["--ack", &again["cursor"].to_string()])
        .output()
        .unwrap();
    assert_eq!(acked.status.code(), Some(124));
    assert!(acked.stdout.is_empty());

    let usage = command(&state).args(["wait", "--other"]).output().unwrap();
    assert_eq!(usage.status.code(), Some(2));

    store
        .set_project_control_state(&repo_cwd, ControlMode::InternalHub, None, None)
        .unwrap();
    let lost = wait_command(&state, &repo, 120).output().unwrap();
    assert_eq!(lost.status.code(), Some(5));
    assert!(lost.stdout.is_empty());
    assert!(String::from_utf8_lossy(&lost.stderr).contains("not in external_hub mode"));

    // It never starts a daemon.
    stop_daemon(&state, &mut daemon);
    let down = wait_command(&state, &repo, 1).output().unwrap();
    assert_eq!(down.status.code(), Some(124));
    assert!(!state.join("daemon.json").exists());
}
