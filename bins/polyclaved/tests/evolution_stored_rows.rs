//! Stored evolution suggestions on a real daemon: listed and rolled back, never
//! created or applied.

use polyclave_proto::{EvolutionKind, EvolutionStatus};
use polyclave_store::{stage4::NewEvolutionSuggestion, Store};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

/// Guards against a hang only; no step waits for this long when it passes.
const LIMIT: Duration = Duration::from_secs(60);

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polyclaved"));
    cmd.env("POLYCLAVE_STATE_DIR", dir)
        .env("POLYCLAVE_CACHE_DIR", dir.join("cache"))
        .env("POLYCLAVE_PORT", "0")
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env_remove("POLYCLAVE_PRINT_TOKEN")
        .env_remove("POLYCLAVE_TOKEN");
    cmd
}

/// Returns the daemon, its port and the local token.
fn start(dir: &Path) -> (Daemon, u16, String) {
    let mut daemon = Daemon(
        command(dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = daemon.0.stdout.take().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = sender.send(result);
    });
    let line = receiver
        .recv_timeout(LIMIT)
        .expect("daemon startup timed out")
        .unwrap();
    let port = line
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("{line}"));
    let token = std::fs::read_to_string(dir.join("local-auth.token")).unwrap();
    (daemon, port, token)
}

fn stop(dir: &Path, mut daemon: Daemon) {
    assert!(command(dir).arg("stop").status().unwrap().success());
    assert!(daemon.0.wait().unwrap().success());
}

fn call(port: u16, token: &str, method: &str, path: &str) -> (u16, String) {
    let mut socket = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).unwrap();
    socket.set_read_timeout(Some(LIMIT)).unwrap();
    write!(socket, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).unwrap();
    let status = response.split(' ').nth(1).unwrap().parse().unwrap();
    let body = response.split_once("\r\n\r\n").unwrap().1.to_owned();
    (status, body)
}

/// Id and status of every stored suggestion, as the daemon lists them.
fn listed(port: u16, token: &str) -> Vec<(String, String)> {
    let (status, body) = call(port, token, "GET", "/api/evolution/suggestions");
    assert_eq!(status, 200, "{body}");
    let rows: Vec<Value> = serde_json::from_str(&body).unwrap();
    rows.iter()
        .map(|row| {
            (
                row["id"].as_str().unwrap().to_owned(),
                row["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn suggestion(store: &Store, title: &str) -> String {
    store
        .create_evolution_suggestion(NewEvolutionSuggestion {
            kind: EvolutionKind::Routing,
            title: title.into(),
            rationale: "stored by an older version".into(),
            payload_json: json!({}),
            supersedes_id: None,
        })
        .unwrap()
        .id
}

fn prompt(store: &Store) -> String {
    polyclave_hub::provider::current_inputs(store, &[])
        .map(|frame| frame.content)
        .collect()
}

#[test]
fn stored_suggestions_are_listed_and_rolled_back_but_never_created() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let store = Store::open(dir.join("polyclave.sqlite")).unwrap();
    let applied = suggestion(&store, "Applied earlier");
    store
        .set_evolution_status(&applied, EvolutionStatus::Applied)
        .unwrap();
    let proposed = suggestion(&store, "Still proposed");
    // Enough settled Runs, newer than both rows, that the removed creation
    // would have written another row.
    store
        .write(|db| {
            db.execute_batch("INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('evo-profile','Evo','codex_cli','[]','2000'); INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('evo-hub','Hub','hub','/repo','evo-profile','default','2000'); INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('evo-ticket','evo-hub','/repo','T','{}','explicit_user','active','2000','2000');")?;
            for i in 0..10 {
                let id = format!("evo-{i}");
                db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES(?1,'Worker','worker','/repo','evo-profile','default','2000')", [&id])?;
                db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES(?1,'evo-ticket','evo-hub',?1,?1,'/repo','codex','do','/mirror','main','sha','failed','9999','9999')", [&id])?;
            }
            Ok(())
        })
        .unwrap();
    let both = |first: &str| {
        vec![
            (proposed.clone(), "proposed".to_owned()),
            (applied.clone(), first.to_owned()),
        ]
    };

    let (daemon, port, token) = start(dir);
    assert_eq!(listed(port, &token), both("applied"));
    assert!(prompt(&store).contains("Applied earlier"));
    // An older page may still call the removed routes.
    for path in [
        "/api/evolution/distill".to_owned(),
        format!("/api/evolution/suggestions/{proposed}/apply"),
    ] {
        assert_eq!(call(port, &token, "POST", &path), (404, String::new()));
    }
    assert_eq!(listed(port, &token), both("applied"));
    let rollback = format!("/api/evolution/suggestions/{applied}/rollback");
    assert_eq!(call(port, &token, "POST", &rollback).0, 200);
    assert!(!prompt(&store).contains("Applied earlier"));
    stop(dir, daemon);

    let (daemon, port, token) = start(dir);
    assert_eq!(listed(port, &token), both("rolled_back"));
    stop(dir, daemon);
}
