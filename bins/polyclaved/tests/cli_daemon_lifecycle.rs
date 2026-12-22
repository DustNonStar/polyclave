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
