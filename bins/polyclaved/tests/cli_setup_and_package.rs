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
