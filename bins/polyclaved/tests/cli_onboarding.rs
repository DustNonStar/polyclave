use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};

fn daemon_command(state: &Path, port: u16) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_polyclaved"));
    cmd.env("POLYCLAVE_STATE_DIR", state)
        .env("POLYCLAVE_PORT", port.to_string())
        .env_remove("POLYCLAVE_TOKEN")
        .env_remove("POLYCLAVE_NO_AUTOSTART")
        .env_remove("POLYCLAVE_CLI_NOTIFY");
    cmd
}

struct Cleanup {
    state: PathBuf,
    port: u16,
    lead: Child,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = self.lead.kill();
        let _ = self.lead.wait();
        let _ = daemon_command(&self.state, self.port)
            .arg("stop")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn git(repo: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn call(
    lead: &mut Child,
    output: &mut BufReader<ChildStdout>,
    id: u64,
    name: &str,
    args: Value,
) -> Value {
    let input = lead.stdin.as_mut().unwrap();
    writeln!(input, "{}", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
    input.flush().unwrap();
    let mut line = String::new();
    assert_ne!(
        output.read_line(&mut line).unwrap(),
        0,
        "lead exited during {name}"
    );
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["id"], id);
    assert_eq!(reply["result"]["isError"], false, "{name}: {reply}");
    serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn onboarding_over_stdio_autostarts_and_stops_daemon() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let repo = scratch.path().join("repo");
    let fake_bin = scratch.path().join("bin");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&fake_bin).unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.eol", "lf"]);
    git(&repo, &["config", "user.name", "Onboarding Test"]);
    git(
        &repo,
        &["config", "user.email", "onboarding@example.invalid"],
    );
    std::fs::write(repo.join("README.md"), "onboarding\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-m", "initial"]);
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
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let lead = daemon_command(&state, port)
        .env("PATH", path)
        .arg("mcp-lead")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut cleanup = Cleanup {
        state: state.clone(),
        port,
        lead,
    };
    let mut output = BufReader::new(cleanup.lead.stdout.take().unwrap());
    let input = cleanup.lead.stdin.as_mut().unwrap();
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
    )
    .unwrap();
    input.flush().unwrap();
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    let init: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(init["id"], 1);
    assert!(init.get("result").is_some(), "{init}");

    let repo_str = repo.to_str().unwrap();
    let registered = call(
        &mut cleanup.lead,
        &mut output,
        2,
        "register_project",
        json!({"repo_cwd":repo_str}),
    );
    let session = registered["id"].as_str().unwrap();
    assert_eq!(registered["role"], "hub");
    let repo_str = registered["repo_cwd"].as_str().unwrap();
    for (id, hidden) in [(3, false), (5, true), (7, false)] {
        let projects = call(
            &mut cleanup.lead,
            &mut output,
            id,
            "list_projects",
            json!({}),
        );
        let project = projects
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["hub_session_id"] == session)
            .unwrap();
        assert_eq!(project["hidden"], hidden);
        assert_eq!(project["session_count"], 1);
        if id < 7 {
            call(
                &mut cleanup.lead,
                &mut output,
                id + 1,
                "set_project_hidden",
                json!({"repo_cwd":repo_str,"hidden":!hidden}),
            );
        }
    }
    let original = call(
        &mut cleanup.lead,
        &mut output,
        8,
        "get_review_policy",
        json!({}),
    );
    assert!(original.is_object());
    call(
        &mut cleanup.lead,
        &mut output,
        9,
        "set_review_policy",
        json!({"mode":"off","blind_seats":[],"auto_gate_on_done":false,"max_revise_rounds":3}),
    );
    let policy = call(
        &mut cleanup.lead,
        &mut output,
        10,
        "get_review_policy",
        json!({}),
    );
    assert_eq!(policy["mode"], "off");
    assert_eq!(policy["blind_seats"], json!([]));
    assert_eq!(policy["max_revise_rounds"], 3);
    assert_eq!(policy["auto_gate_on_done"], false);
    assert!(call(
        &mut cleanup.lead,
        &mut output,
        11,
        "get_repo_scm",
        json!({"repo_slug":"local/onboarding"})
    )
    .as_array()
    .unwrap()
    .is_empty());
    call(
        &mut cleanup.lead,
        &mut output,
        12,
        "set_repo_scm",
        json!({"repo_slug":"local/onboarding","merge_mode":"direct","extra_sensitive_paths":["private"]}),
    );
    let scm = call(
        &mut cleanup.lead,
        &mut output,
        13,
        "get_repo_scm",
        json!({"repo_slug":"local/onboarding"}),
    );
    assert_eq!(scm[0]["merge_mode"], "direct");
    assert_eq!(scm[0]["extra_sensitive_paths"], json!(["private"]));
    let ticket = call(
        &mut cleanup.lead,
        &mut output,
        14,
        "create_ticket",
        json!({"session_id":session,"title":"Onboarding","goal":"Exercise onboarding","allowed_paths":["README.md"]}),
    );
    let ticket_id = ticket["id"].as_str().unwrap();
    assert!(call(
        &mut cleanup.lead,
        &mut output,
        15,
        "list_attention",
        json!({})
    )
    .is_array());
    let run = call(
        &mut cleanup.lead,
        &mut output,
        16,
        "dispatch_run",
        json!({"hub_session_id":session,"ticket_id":ticket_id,"vendor":"codex","repo_cwd":repo_str,"base_branch":"main","instructions":"Onboarding test"}),
    );
    let run_id = run["id"].as_str().unwrap();
    let waited = call(
        &mut cleanup.lead,
        &mut output,
        17,
        "wait_runs",
        json!({"run_ids":[run_id],"timeout_secs":10,"poll_interval_ms":50}),
    );
    let item = waited["attention"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["run_id"] == run_id)
        .unwrap();
    assert_eq!(item["kind"], "run");
    assert_eq!(item["id"], run_id);
    assert!(matches!(
        item["status"].as_str(),
        Some("failed" | "needs_review" | "interrupted" | "pending" | "running")
    ));
    assert!(!item["summary"].as_str().unwrap().is_empty());
    let status = daemon_command(&state, port)
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(status.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&status.stdout).unwrap()["status"],
        "running"
    );
    assert!(daemon_command(&state, port)
        .arg("stop")
        .status()
        .unwrap()
        .success());
    assert!(!state.join("daemon.json").exists());
    assert!(!state.join("local-auth.token").exists());
    let stopped = daemon_command(&state, port)
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(!stopped.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&stopped.stdout).unwrap()["status"],
        "stopped"
    );
}
