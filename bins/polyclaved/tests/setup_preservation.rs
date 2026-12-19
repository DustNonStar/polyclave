use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

// Never read a developer's config, use their daemon, or pass a real credential.
fn setup(home: &Path, args: &[&str], port: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_polyclaved"))
        .arg("setup")
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("POLYCLAVE_STATE_DIR", home.join("state"))
        .env("POLYCLAVE_PORT", port)
        .env_remove("POLYCLAVE_TOKEN")
        .output()
        .unwrap()
}

fn configs(home: &Path, json: &str, toml: &str) {
    fs::create_dir_all(home.join(".codex")).unwrap();
    fs::write(home.join(".claude.json"), json).unwrap();
    fs::write(home.join(".codex/config.toml"), toml).unwrap();
}

#[test]
fn preflight_refuses_codex_conflicts_before_writing_either_target() {
    for toml in [
        "[[mcp_servers.polyclave]]\ncommand = 'owner'\n",
        "[[mcp_servers]]\nname = 'other'\n",
        "[mcp_servers.polyclave]\ncommand = 'owner'\nargs = ['mine']\n",
        "[mcp_servers.polyclave.env]\nKEEP = 'synthetic-private'\n",
        "mcp_servers = { other = { command = 'synthetic-private' } }\n",
        "mcp_servers.polyclave.command = 'owner'\n",
        "[mcp_servers]\npolyclave = 'owner'\n",
        "[mcp_servers.\"polyclave\"]\ncustom = 1\n",
        "[mcp_servers.polyclave.custom]\nkeep = 1\n",
        "[mcp_servers.polyclave\n",
        "other = \"unterminated\n",
        "other = 1\nother = 2\n",
        r#"bad = "a\/b""#,
        r#"bad = "\uD83D\uDE00""#,
        "other = [\n  \"a\",\n  \"b\",\n]\n", // valid TOML, outside supported subset
        "other = { value = 42 }\n",           // valid TOML, outside supported subset
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let json = r#"{"other":42}"#;
        configs(home, json, toml);
        for action in ["--dry-run", "--yes"] {
            let result = setup(home, &[action], "4310");
            assert!(!result.status.success(), "should reject: {toml}");
            assert!(!result.stderr.is_empty());
            assert!(!String::from_utf8_lossy(&result.stderr).contains("synthetic-private"));
            assert_eq!(fs::read_to_string(home.join(".claude.json")).unwrap(), json);
            assert_eq!(
                fs::read_to_string(home.join(".codex/config.toml")).unwrap(),
                toml
            );
            assert!(!home.join("state").exists());
        }
    }
}

#[test]
fn existing_claude_entry_is_not_ours_to_replace() {
    for json in [
        r#"{"mcpServers":{"polyclave":{"command":"mine","extra":"synthetic-private"}}}"#,
        r#"{"mcpServers":{"polyclave":null}}"#,
        r#"{"mcpServers":{"polyclave":{"args":["mcp-lead"],"command":"mine","env":{"POLYCLAVE_TOKEN":"synthetic-private"}}}}"#,
        r#"{"mcpServers":{"polyclave":false},"mcpServers":{}}"#,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        configs(home, json, "");
        let result = setup(home, &["--yes"], "4310");
        assert!(!result.status.success());
        assert!(!String::from_utf8_lossy(&result.stderr).contains("synthetic-private"));
        assert_eq!(fs::read_to_string(home.join(".claude.json")).unwrap(), json);
        assert!(!home.join("state").exists());
    }
}

#[test]
fn install_and_upgrade_preserve_unrelated_data_and_do_not_repeat_writes() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let json = r#"{"unrelated":{ "exact": 1234567890123456789012345 },"mcpServers":{"other":{"custom":true}}}"#;
    let toml = concat!(
        "# personal settings\n",
        "notes = \"\"\"\n[mcp_servers.polyclave]\n\"\"\"\n",
        "[mcp_servers.other]\ncommand = \"other\" # keep\n",
        "[mcp_servers.other.env]\nCUSTOM = \"untouched\"\n",
        "[[plugins]]\nname = 'one'\n[[plugins]]\nname = 'two'\n",
    );
    configs(home, json, toml);
    let claude = home.join(".claude.json");
    let codex = home.join(".codex/config.toml");
    for port in ["4310", "4321"] {
        let result = setup(home, &["--yes"], port);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let c = fs::read_to_string(&claude).unwrap();
        let d = fs::read_to_string(&codex).unwrap();
        assert!(c.contains(r#""unrelated":{ "exact": 1234567890123456789012345 }"#));
        assert!(c.contains(r#""other":{"custom":true}"#));
        assert!(d.starts_with(toml));
        assert_eq!(d.matches("[mcp_servers.polyclave.env]").count(), 1);
        if port == "4321" {
            assert!(d.contains("POLYCLAVE_PORT = \"4321\""));
            assert!(c.contains("4321"));
        }
        let before = fs::metadata(&claude).unwrap().modified().unwrap();
        let codex_before = fs::metadata(&codex).unwrap().modified().unwrap();
        let again = setup(home, &["--yes"], port);
        assert!(again.status.success());
        assert!(fs::read_to_string(&claude).unwrap() == c);
        assert!(fs::read_to_string(&codex).unwrap() == d);
        assert_eq!(fs::metadata(&claude).unwrap().modified().unwrap(), before);
        assert_eq!(
            fs::metadata(&codex).unwrap().modified().unwrap(),
            codex_before
        );
    }
    let db = rusqlite::Connection::open(home.join("state/polyclave.sqlite")).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM paired_devices", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1);
    for (dir, original) in [(home, json), (&home.join(".codex"), toml)] {
        assert!(fs::read_dir(dir).unwrap().flatten().any(|file| {
            file.file_name().to_string_lossy().ends_with(".bak")
                && fs::read_to_string(file.path()).unwrap() == original
        }));
    }
}

#[cfg(unix)]
#[test]
fn symlinked_config_is_not_followed_or_replaced() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let original = home.join("untouched");
    fs::write(&original, "{}").unwrap();
    let link = home.join(".claude.json");
    symlink(&original, &link).unwrap();
    assert!(!setup(home, &["--yes"], "4310").status.success());
    assert!(link.is_symlink());
    assert_eq!(fs::read_to_string(&original).unwrap(), "{}");
    assert!(!home.join("state").exists());
}

#[test]
fn managed_shape_alone_does_not_authorize_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    assert!(setup(home, &["--yes"], "4310").status.success());
    let c = home.join(".claude.json");
    let d = home.join(".codex/config.toml");
    let before = (fs::read(&c).unwrap(), fs::read(&d).unwrap());
    fs::rename(home.join("state"), home.join("previous-state")).unwrap();
    let result = setup(home, &["--yes"], "4321");
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("original preserved"));
    assert!(before == (fs::read(&c).unwrap(), fs::read(&d).unwrap()));
}

fn read_claude_token(path: &Path) -> String {
    let value: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    value["mcpServers"]["polyclave"]["env"]["POLYCLAVE_TOKEN"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn read_codex_token(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("POLYCLAVE_TOKEN = ") {
            return serde_json::from_str(rest).unwrap();
        }
    }
    panic!("POLYCLAVE_TOKEN not found in {}", path.display());
}

fn count_backups(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".bak"))
        .count()
}

fn device_count(state: &Path) -> i64 {
    let db = rusqlite::Connection::open(state.join("polyclave.sqlite")).unwrap();
    db.query_row("SELECT count(*) FROM paired_devices", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn reinstall_after_revoke_replaces_entry_preserving_unknown_content() {
    use std::{io::Write, process::Stdio};

    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let state = home.join("state");
    let claude = home.join(".claude.json");
    let codex = home.join(".codex/config.toml");
    let json = r#"{"unrelated":{ "exact": 1234567890123456789012345 },"mcpServers":{"other":{"custom":true}}}"#;
    let toml = concat!(
        "# personal settings\n",
        "notes = \"\"\"\n[mcp_servers.polyclave]\n\"\"\"\n",
        "[mcp_servers.other]\ncommand = \"other\" # keep\n",
        "[mcp_servers.other.env]\nCUSTOM = \"untouched\"\n",
        "[[plugins]]\nname = 'one'\n",
    );
    configs(home, json, toml);

    // 1. Initial install.
    let first = setup(home, &["--yes"], "4310");
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let claude_after_install = fs::read_to_string(&claude).unwrap();
    let codex_after_install = fs::read_to_string(&codex).unwrap();
    let old_token = read_claude_token(&claude);
    assert_eq!(old_token, read_codex_token(&codex));
    let store = polyclave_store::Store::open(state.join("polyclave.sqlite")).unwrap();
    let device = store
        .verify_device_token(&old_token, None)
        .unwrap()
        .expect("initial token should authenticate");
    assert_eq!(device.client_kind, polyclave_proto::ClientKind::Cli);
    assert_eq!(device.label, "MCP lead");

    // 2. Revoke the installed device.
    store.revoke_paired_device(&device.id).unwrap();
    assert!(store
        .verify_device_token(&old_token, None)
        .unwrap()
        .is_none());

    let claude_backups_before = count_backups(home);
    let codex_backups_before = count_backups(&home.join(".codex"));

    // 3. Dry-run reports planned replacement without writing or issuing a token.
    let dry = setup(home, &["--dry-run"], "4310");
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    let dry_stdout = String::from_utf8_lossy(&dry.stdout);
    assert!(
        !dry_stdout.contains("unchanged"),
        "dry-run must not say unchanged for revoked token: {dry_stdout}"
    );
    assert!(dry_stdout.contains("update (replace revoked token)"));
    assert!(dry_stdout.contains("<redacted>"));
    assert!(!dry_stdout.contains(&old_token));
    assert_eq!(fs::read_to_string(&claude).unwrap(), claude_after_install);
    assert_eq!(fs::read_to_string(&codex).unwrap(), codex_after_install);
    assert_eq!(count_backups(home), claude_backups_before);
    assert_eq!(count_backups(&home.join(".codex")), codex_backups_before);
    assert_eq!(device_count(&state), 1);

    // 4. Declining confirmation leaves files, backups, and device count untouched.
    let mut child = Command::new(env!("CARGO_BIN_EXE_polyclaved"))
        .arg("setup")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("POLYCLAVE_STATE_DIR", &state)
        .env("POLYCLAVE_PORT", "4310")
        .env_remove("POLYCLAVE_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"n\n").unwrap();
    let declined = child.wait_with_output().unwrap();
    assert!(!declined.status.success());
    let declined_stdout = String::from_utf8_lossy(&declined.stdout);
    assert!(!declined_stdout.contains("unchanged"));
    assert!(declined_stdout.contains("update (replace revoked token)"));
    assert_eq!(fs::read_to_string(&claude).unwrap(), claude_after_install);
    assert_eq!(fs::read_to_string(&codex).unwrap(), codex_after_install);
    assert_eq!(count_backups(home), claude_backups_before);
    assert_eq!(count_backups(&home.join(".codex")), codex_backups_before);
    assert_eq!(device_count(&state), 1);

    // 5. Reinstall with --yes issues a fresh token, preserves unknown bytes, backs up old files.
    let second = setup(home, &["--yes"], "4310");
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let second_stdout = String::from_utf8_lossy(&second.stdout);
    assert!(
        !second_stdout.contains("unchanged"),
        "reinstall over revoked token must not say unchanged: {second_stdout}"
    );
    assert!(second_stdout.contains("update (replace revoked token)"));
    let claude_after_reinstall = fs::read_to_string(&claude).unwrap();
    let codex_after_reinstall = fs::read_to_string(&codex).unwrap();
    let new_token = read_claude_token(&claude);
    assert_eq!(new_token, read_codex_token(&codex));
    assert_ne!(new_token, old_token);
    assert!(!second_stdout.contains(&old_token));
    assert!(!second_stdout.contains(&new_token));

    // Unknown bytes preserved verbatim.
    assert_eq!(
        claude_after_reinstall.replace(&new_token, &old_token),
        claude_after_install
    );
    assert_eq!(
        codex_after_reinstall.replace(&new_token, &old_token),
        codex_after_install
    );
    assert!(
        claude_after_reinstall.contains(r#""unrelated":{ "exact": 1234567890123456789012345 }"#)
    );
    assert!(codex_after_reinstall.starts_with(toml));

    // Backups of the pre-reinstall files exist.
    assert!(count_backups(home) == claude_backups_before + 1);
    assert!(count_backups(&home.join(".codex")) == codex_backups_before + 1);
    assert!(fs::read_dir(home).unwrap().flatten().any(|file| {
        file.file_name().to_string_lossy().ends_with(".bak")
            && fs::read_to_string(file.path()).unwrap() == claude_after_install
    }));
    assert!(fs::read_dir(home.join(".codex"))
        .unwrap()
        .flatten()
        .any(|file| {
            file.file_name().to_string_lossy().ends_with(".bak")
                && fs::read_to_string(file.path()).unwrap() == codex_after_install
        }));

    // Fresh token authenticates; old token remains revoked.
    assert!(store
        .verify_device_token(&old_token, None)
        .unwrap()
        .is_none());
    let old_inspected = store
        .inspect_device_token(&old_token)
        .unwrap()
        .expect("old device row should remain");
    assert!(old_inspected.revoked_at.is_some());
    let new_device = store
        .verify_device_token(&new_token, None)
        .unwrap()
        .expect("fresh token should authenticate");
    assert_eq!(new_device.client_kind, polyclave_proto::ClientKind::Cli);
    assert_eq!(new_device.label, "MCP lead");
    assert!(new_device.revoked_at.is_none());
    assert_eq!(device_count(&state), 2);

    // 6. Third run reports unchanged and writes nothing.
    let claude_mtime = fs::metadata(&claude).unwrap().modified().unwrap();
    let codex_mtime = fs::metadata(&codex).unwrap().modified().unwrap();
    let third = setup(home, &["--yes"], "4310");
    assert!(
        third.status.success(),
        "{}",
        String::from_utf8_lossy(&third.stderr)
    );
    let third_stdout = String::from_utf8_lossy(&third.stdout);
    assert_eq!(third_stdout.matches("Polyclave entry unchanged").count(), 2);
    assert_eq!(fs::read_to_string(&claude).unwrap(), claude_after_reinstall);
    assert_eq!(fs::read_to_string(&codex).unwrap(), codex_after_reinstall);
    assert_eq!(
        fs::metadata(&claude).unwrap().modified().unwrap(),
        claude_mtime
    );
    assert_eq!(
        fs::metadata(&codex).unwrap().modified().unwrap(),
        codex_mtime
    );
    assert_eq!(count_backups(home), claude_backups_before + 1);
    assert_eq!(
        count_backups(&home.join(".codex")),
        codex_backups_before + 1
    );
    assert_eq!(device_count(&state), 2);
}

#[test]
fn unchanged_entry_with_missing_or_foreign_token_is_refused() {
    // Missing store (token does not exist) with unchanged port.
    {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert!(setup(home, &["--yes"], "4310").status.success());
        let c = home.join(".claude.json");
        let d = home.join(".codex/config.toml");
        let before = (fs::read(&c).unwrap(), fs::read(&d).unwrap());
        fs::rename(home.join("state"), home.join("previous-state")).unwrap();
        for action in ["--dry-run", "--yes"] {
            let result = setup(home, &[action], "4310");
            assert!(
                !result.status.success(),
                "should refuse missing token ({action})"
            );
            assert!(!String::from_utf8_lossy(&result.stdout).contains("unchanged"));
            assert!(String::from_utf8_lossy(&result.stderr).contains("original preserved"));
            assert_eq!(before, (fs::read(&c).unwrap(), fs::read(&d).unwrap()));
            assert!(!home.join("state").exists());
        }
    }

    // Wrong label, non-CLI client_kind, and remote peer_identity with unchanged port.
    for sql in [
        "UPDATE paired_devices SET label = 'other label'",
        "UPDATE paired_devices SET client_kind = 'desktop'",
        "UPDATE paired_devices SET peer_identity = 'remote-user'",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        assert!(setup(home, &["--yes"], "4310").status.success());
        let c = home.join(".claude.json");
        let d = home.join(".codex/config.toml");
        let before = (fs::read(&c).unwrap(), fs::read(&d).unwrap());
        let db = rusqlite::Connection::open(home.join("state/polyclave.sqlite")).unwrap();
        db.execute(sql, []).unwrap();
        drop(db);
        for action in ["--dry-run", "--yes"] {
            let result = setup(home, &[action], "4310");
            assert!(
                !result.status.success(),
                "should refuse for {sql} ({action})"
            );
            assert!(!String::from_utf8_lossy(&result.stdout).contains("unchanged"));
            assert!(String::from_utf8_lossy(&result.stderr).contains("original preserved"));
            assert_eq!(before, (fs::read(&c).unwrap(), fs::read(&d).unwrap()));
            assert_eq!(device_count(&home.join("state")), 1);
        }
    }
}

#[test]
fn mixed_valid_and_revoked_configs_only_rewrites_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let state = home.join("state");
    let claude = home.join(".claude.json");
    let codex = home.join(".codex/config.toml");

    assert!(setup(
        home,
        &["--client", "claude", "--label", "lead", "--yes"],
        "4310"
    )
    .status
    .success());
    assert!(setup(
        home,
        &["--client", "codex", "--label", "lead", "--yes"],
        "4310"
    )
    .status
    .success());

    let claude_token = read_claude_token(&claude);
    let codex_token = read_codex_token(&codex);
    assert_ne!(claude_token, codex_token);
    let claude_before = fs::read_to_string(&claude).unwrap();
    let claude_mtime = fs::metadata(&claude).unwrap().modified().unwrap();

    let store = polyclave_store::Store::open(state.join("polyclave.sqlite")).unwrap();
    let codex_device = store
        .inspect_device_token(&codex_token)
        .unwrap()
        .expect("codex device should exist");
    store.revoke_paired_device(&codex_device.id).unwrap();

    let result = setup(home, &["--label", "lead", "--yes"], "4310");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert_eq!(stdout.matches("Polyclave entry unchanged").count(), 1);
    assert!(stdout.contains("update (replace revoked token)"));

    // Valid Claude config is completely untouched.
    assert_eq!(fs::read_to_string(&claude).unwrap(), claude_before);
    assert_eq!(
        fs::metadata(&claude).unwrap().modified().unwrap(),
        claude_mtime
    );
    assert_eq!(count_backups(home), 0);
    assert!(store
        .verify_device_token(&claude_token, None)
        .unwrap()
        .is_some());

    // Revoked Codex config gets a fresh working token; old stays revoked.
    let new_codex_token = read_codex_token(&codex);
    assert_ne!(new_codex_token, codex_token);
    assert_ne!(new_codex_token, claude_token);
    assert!(store
        .verify_device_token(&codex_token, None)
        .unwrap()
        .is_none());
    assert!(store
        .verify_device_token(&new_codex_token, None)
        .unwrap()
        .is_some());
    assert_eq!(count_backups(&home.join(".codex")), 1);
    assert_eq!(device_count(&state), 3);
}

#[test]
fn unchanged_valid_entry_does_not_mutate_last_seen_at() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let state = home.join("state");
    assert!(setup(home, &["--yes"], "4310").status.success());

    let db = rusqlite::Connection::open(state.join("polyclave.sqlite")).unwrap();
    db.execute(
        "UPDATE paired_devices SET last_seen_at = '2020-01-01T00:00:00.000Z'",
        [],
    )
    .unwrap();
    drop(db);

    for action in ["--dry-run", "--yes"] {
        let result = setup(home, &[action], "4310");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&result.stdout)
                .matches("Polyclave entry unchanged")
                .count(),
            2
        );
    }

    let db = rusqlite::Connection::open(state.join("polyclave.sqlite")).unwrap();
    let last_seen: String = db
        .query_row("SELECT last_seen_at FROM paired_devices LIMIT 1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(last_seen, "2020-01-01T00:00:00.000Z");
}

#[test]
fn revoked_token_replacement_aborts_when_other_config_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let state = home.join("state");
    let claude = home.join(".claude.json");
    let codex = home.join(".codex/config.toml");
    assert!(setup(home, &["--yes"], "4310").status.success());

    let claude_before = fs::read_to_string(&claude).unwrap();
    let old_token = read_claude_token(&claude);
    let store = polyclave_store::Store::open(state.join("polyclave.sqlite")).unwrap();
    let device = store.inspect_device_token(&old_token).unwrap().unwrap();
    store.revoke_paired_device(&device.id).unwrap();

    fs::write(&codex, "broken = \"unterminated\n").unwrap();
    let result = setup(home, &["--yes"], "4310");
    assert!(!result.status.success());
    assert_eq!(fs::read_to_string(&claude).unwrap(), claude_before);
    assert_eq!(count_backups(home), 0);
    assert_eq!(device_count(&state), 1);
}
