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
