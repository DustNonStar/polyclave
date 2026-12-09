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
