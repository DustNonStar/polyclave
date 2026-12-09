use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn setup_preserves_configs_and_requires_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let claude = home.join(".claude.json");
    let codex = home.join(".codex/config.toml");
    fs::create_dir_all(codex.parent().unwrap()).unwrap();
    fs::write(
        &claude,
        r#"{"other":42,"mcpServers":{"another":{"command":"x"}}}"#,
    )
    .unwrap();
    fs::write(&codex, "# keep\n[mcp_servers.another]\ncommand = \"x\"\n").unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_polyclaved"))
            .args(args)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("POLYCLAVE_STATE_DIR", home.join("state"))
            .output()
            .unwrap()
    };
    let before = fs::read(&claude).unwrap();
    let dry = run(&["setup", "--dry-run"]);
    assert!(dry.status.success());
    assert!(!home.join("state").exists());
    assert_eq!(fs::read(&claude).unwrap(), before);
    assert!(String::from_utf8_lossy(&dry.stdout).contains("<redacted>"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_polyclaved"))
        .args(["setup"])
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("POLYCLAVE_STATE_DIR", home.join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"n\n").unwrap();
    assert!(!child.wait_with_output().unwrap().status.success());
    assert!(!home.join("state").exists());
    assert_eq!(fs::read(&claude).unwrap(), before);
    let first = run(&["setup", "--yes"]);
    assert!(first.status.success());
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&claude).unwrap()).unwrap();
    let token = value["mcpServers"]["polyclave"]["env"]["POLYCLAVE_TOKEN"]
        .as_str()
        .unwrap();
    assert!(!String::from_utf8_lossy(&first.stdout).contains(token));
    assert!(run(&["setup", "--yes"]).status.success());
    assert_eq!(value["other"], 42);
    assert_eq!(value["mcpServers"]["another"]["command"], "x");
    let toml = fs::read_to_string(&codex).unwrap();
    assert!(toml.contains("# keep\n[mcp_servers.another]\ncommand = \"x\"\n"));
    assert_eq!(toml.matches("[mcp_servers.polyclave]").count(), 1);
    assert_eq!(toml.matches("[mcp_servers.polyclave.env]").count(), 1);
    fs::write(&claude, "broken").unwrap();
    assert!(!run(&["setup", "--yes"]).status.success());
    assert_eq!(fs::read_to_string(&claude).unwrap(), "broken");
    fs::write(&claude, "").unwrap();
    assert!(!run(&["setup", "--yes"]).status.success());
    assert_eq!(fs::read_to_string(&claude).unwrap(), "");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&codex).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn setup_overrides_and_eof_do_not_touch_default_paths() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let target = home.join("nested/custom.json");
    let invoke = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_polyclaved"));
        command
            .args(["setup", "--client", "claude", "--claude-config"])
            .arg(&target)
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("POLYCLAVE_STATE_DIR", home.join("state"));
        command
    };
    let result = invoke().stdin(Stdio::null()).output().unwrap();
    assert!(!result.status.success());
    assert!(!target.exists());
    assert!(!home.join("state").exists());
    assert!(invoke()
        .arg("--yes")
        .arg("--label")
        .arg("test client")
        .output()
        .unwrap()
        .status
        .success());
    assert!(target.exists());
    assert!(!home.join(".claude.json").exists());
    assert!(!home.join(".codex").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(target.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn homebrew_formula_has_install_and_setup_instructions() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let formula = fs::read_to_string(root.join("packaging/homebrew/polyclave.rb")).unwrap();
    assert!(formula.contains("class Polyclave < Formula"));
    assert!(formula.contains("bin.install"));
    assert!(formula.contains("polyclaved setup"));
    assert!(formula.contains("shell_output(\"#{bin}/polyclaved setup --help\")"));
    assert!(!formula.contains("shell_output(\"#{bin}/polyclaved --help\")"));
}

#[cfg(unix)]
#[test]
fn package_checksum_and_install_work() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let result = Command::new("bash")
        .arg(root.join("scripts/package-cli.sh"))
        .arg("--binary")
        .arg(env!("CARGO_BIN_EXE_polyclaved"))
        .arg("--out-dir")
        .arg(&out)
        .args(["--version", "0.0.0-test"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let sums = fs::read_to_string(out.join("SHA256SUMS")).unwrap();
    let (checksum, filename) = sums.trim().split_once("  ").unwrap();
    assert!(filename.starts_with("polyclave-cli-0.0.0-test-"));
    assert!(out.join(filename).is_file());
    let mut hash = if cfg!(target_os = "macos") {
        let mut cmd = Command::new("shasum");
        cmd.args(["-a", "256"]);
        cmd
    } else {
        Command::new("sha256sum")
    };
    let actual = hash.arg(out.join(filename)).output().unwrap();
    assert!(actual.status.success());
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout)
            .split_whitespace()
            .next()
            .unwrap(),
        checksum
    );
    assert!(Command::new("tar")
        .args(["-xzf"])
        .arg(out.join(filename))
        .arg("-C")
        .arg(dir.path())
        .status()
        .unwrap()
        .success());
    let name = filename.strip_suffix(".tar.gz").unwrap();
    let prefix = dir.path().join("prefix");
    assert!(Command::new(dir.path().join(name).join("install.sh"))
        .env("PREFIX", &prefix)
        .status()
        .unwrap()
        .success());
    let status = Command::new(prefix.join("bin/polyclaved"))
        .args(["status", "--json"])
        .env("POLYCLAVE_STATE_DIR", dir.path().join("state"))
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&status.stdout).unwrap()["status"],
        "stopped"
    );
    assert!(status.stderr.is_empty());
}

#[test]
fn packaged_setup_clean_home_dispatches_over_stdio() {
    use serde_json::{json, Value};
    use std::{
        io::{BufRead, BufReader},
        net::{Ipv4Addr, TcpListener},
        path::{Path, PathBuf},
        process::{Child, ChildStdout},
    };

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
        child: &mut Child,
        reader: &mut BufReader<ChildStdout>,
        id: u64,
        name: &str,
        args: Value,
    ) -> Value {
        let input = child.stdin.as_mut().unwrap();
        writeln!(input, "{}", json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        assert_ne!(
            reader.read_line(&mut line).unwrap(),
            0,
            "bridge exited during {name}"
        );
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        assert_eq!(reply["result"]["isError"], false, "{name}: {reply}");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
    struct Cleanup {
        binary: PathBuf,
        home: PathBuf,
        state: PathBuf,
        port: u16,
        child: Option<Child>,
    }
    impl Cleanup {
        fn command(&self) -> Command {
            let mut command = Command::new(&self.binary);
            command
                .env("HOME", &self.home)
                .env("USERPROFILE", &self.home)
                .env("POLYCLAVE_STATE_DIR", &self.state)
                .env("POLYCLAVE_PORT", self.port.to_string())
                .env_remove("POLYCLAVE_TOKEN")
                .env_remove("POLYCLAVE_NO_AUTOSTART")
                .env_remove("POLYCLAVE_CLI_NOTIFY");
            command
        }
    }
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if let Some(child) = &mut self.child {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = self
                .command()
                .arg("stop")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().join("home");
    let state = scratch.path().join("state");
    let repo = scratch.path().join("repo");
    let prefix = home.join(".local");
    let bin = prefix.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&repo).unwrap();
    #[cfg(unix)]
    {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out = scratch.path().join("package");
        let result = Command::new("bash")
            .arg(root.join("scripts/package-cli.sh"))
            .arg("--binary")
            .arg(env!("CARGO_BIN_EXE_polyclaved"))
            .arg("--out-dir")
            .arg(&out)
            .args(["--version", "0.0.0-test"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let sums = fs::read_to_string(out.join("SHA256SUMS")).unwrap();
        let filename = sums.trim().split_once("  ").unwrap().1;
        assert!(Command::new("tar")
            .arg("-xzf")
            .arg(out.join(filename))
            .arg("-C")
            .arg(scratch.path())
            .status()
            .unwrap()
            .success());
        let installer = scratch
            .path()
            .join(filename.strip_suffix(".tar.gz").unwrap())
            .join("install.sh");
        assert!(Command::new(installer)
            .env("HOME", &home)
            .env("PREFIX", &prefix)
            .status()
            .unwrap()
            .success());
    }
    #[cfg(windows)]
    fs::copy(env!("CARGO_BIN_EXE_polyclaved"), bin.join("polyclaved.exe")).unwrap();
    for vendor in ["claude", "codex"] {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let fake = bin.join(vendor);
            fs::write(&fake, "#!/bin/sh\nexit 1\n").unwrap();
            fs::set_permissions(fake, fs::Permissions::from_mode(0o755)).unwrap();
        }
        #[cfg(windows)]
        fs::write(bin.join(format!("{vendor}.cmd")), "@exit /b 1\r\n").unwrap();
    }
    let path = std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    git(&repo, &["init", "-b", "main"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.eol", "lf"]);
    git(&repo, &["config", "user.name", "Onboarding Test"]);
    git(
        &repo,
        &["config", "user.email", "onboarding@example.invalid"],
    );
    fs::write(repo.join("README.md"), "onboarding\n").unwrap();
    git(&repo, &["add", "README.md"]);
    git(&repo, &["commit", "-m", "initial"]);
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut cleanup = Cleanup {
        binary: bin.join(if cfg!(windows) {
            "polyclaved.exe"
        } else {
            "polyclaved"
        }),
        home: home.clone(),
        state: state.clone(),
        port,
        child: None,
    };
    let setup = cleanup
        .command()
        .env("PATH", &path)
        .args(["setup", "--yes"])
        .output()
        .unwrap();
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let config: Value =
        serde_json::from_slice(&fs::read(home.join(".claude.json")).unwrap()).unwrap();
    let entry = &config["mcpServers"]["polyclave"];
    assert!(fs::read_to_string(home.join(".codex/config.toml"))
        .unwrap()
        .contains("[mcp_servers.polyclave]"));
    let mut bridge = Command::new(entry["command"].as_str().unwrap());
    bridge
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("POLYCLAVE_STATE_DIR", &state)
        .env("POLYCLAVE_PORT", port.to_string())
        .env("PATH", &path)
        .env_remove("POLYCLAVE_TOKEN")
        .env_remove("POLYCLAVE_NO_AUTOSTART")
        .env_remove("POLYCLAVE_CLI_NOTIFY");
    for arg in entry["args"].as_array().unwrap() {
        bridge.arg(arg.as_str().unwrap());
    }
    for (key, value) in entry["env"].as_object().unwrap() {
        bridge.env(key, value.as_str().unwrap());
    }
    cleanup.child = Some(
        bridge
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let child = cleanup.child.as_mut().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    writeln!(
        child.stdin.as_mut().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
    )
    .unwrap();
    child.stdin.as_mut().unwrap().flush().unwrap();
    let mut line = String::new();
    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
    let init: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(init["id"], 1);
    assert!(init.get("result").is_some());
    let project = call(
        child,
        &mut reader,
        2,
        "register_project",
        json!({"repo_cwd":repo.to_str().unwrap()}),
    );
    assert_eq!(project["role"], "hub");
    let session = project["id"].as_str().unwrap();
    let repo_cwd = project["repo_cwd"].as_str().unwrap();
    let ticket = call(
        child,
        &mut reader,
        3,
        "create_ticket",
        json!({"session_id":session,"title":"Onboarding","goal":"Exercise onboarding","allowed_paths":["README.md"]}),
    );
    let run = call(
        child,
        &mut reader,
        4,
        "dispatch_run",
        json!({"hub_session_id":session,"ticket_id":ticket["id"],"vendor":"codex","repo_cwd":repo_cwd,"base_branch":"main","instructions":"Onboarding test"}),
    );
    let run_id = run["id"].as_str().unwrap();
    let waited = call(
        child,
        &mut reader,
        5,
        "wait_runs",
        json!({"run_ids":[run_id],"timeout_secs":30,"poll_interval_ms":50}),
    );
    assert_eq!(waited["completed"], true, "{waited}");
    let result = waited["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["id"] == run_id)
        .unwrap();
    assert!(matches!(
        result["status"].as_str(),
        Some("failed" | "needs_review" | "interrupted")
    ));
    let item = waited["attention"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["run_id"] == run_id)
        .unwrap();
    assert_eq!(item["kind"], "run");
    assert_eq!(item["id"], run_id);
    assert!(matches!(
        item["status"].as_str(),
        Some("failed" | "needs_review" | "interrupted")
    ));
    assert!(!item["summary"].as_str().unwrap().is_empty());
    let status = cleanup
        .command()
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(status.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&status.stdout).unwrap()["status"],
        "running"
    );
    assert!(cleanup.command().arg("stop").status().unwrap().success());
    assert!(!state.join("daemon.json").exists());
    assert!(!state.join("local-auth.token").exists());
    let status = cleanup
        .command()
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert!(!status.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&status.stdout).unwrap()["status"],
        "stopped"
    );
}
