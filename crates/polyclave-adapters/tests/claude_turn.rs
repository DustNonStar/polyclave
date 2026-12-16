//! Synthetic CLI observations are not native account or service authorization.
#![cfg(unix)]

use polyclave_adapters::{claude_worker, WorkerCommand, WorkerContext};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

// Linux diagnoses preparation and the real command line only, not Seatbelt.
#[cfg(not(target_os = "macos"))]
struct UnconfinedFixture;

#[cfg(not(target_os = "macos"))]
impl polyclave_adapters::WorkerIsolation for UnconfinedFixture {
    fn verified_command(
        &self,
        worker: &Path,
        args: &[std::ffi::OsString],
        _: &[PathBuf],
    ) -> Result<(PathBuf, Vec<std::ffi::OsString>), polyclave_adapters::Error> {
        Ok((worker.to_owned(), args.to_vec()))
    }
}

fn synthetic_root(test: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("POLYCLAVE_TURN_FIXTURE") {
        let root = PathBuf::from(path);
        fs::create_dir(&root).unwrap();
        assert_eq!(std::env::var_os("HOME").unwrap(), root.join("home"));
        assert_eq!(
            std::env::var_os("CLAUDE_CONFIG_DIR").unwrap(),
            root.join("login")
        );
        for child in ["home", "login", "state/tmp", "primary", "mirror"] {
            fs::create_dir_all(root.join(child)).unwrap();
        }
        fs::write(root.join("login/.credentials.json"), "synthetic-login").unwrap();
        fs::write(root.join("login/settings.json"), "management").unwrap();
        fs::write(root.join("home/.claude.json"), "management").unwrap();
        return Some(root);
    }
    let temp = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(temp.path())
        .unwrap()
        .join("fixture");
    let result = Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("POLYCLAVE_TURN_FIXTURE", &root)
        .env("HOME", root.join("home"))
        .env("CLAUDE_CONFIG_DIR", root.join("login"))
        .env("POLYCLAVE_NO_KEYCHAIN", "1")
        .args(["--exact", test, "--nocapture"])
        .status()
        .unwrap();
    assert!(result.success());
    None
}

fn worker(root: &Path, turn: i64) -> WorkerCommand {
    let state = root.join("state");
    let cwd = state.join(format!("worktrees/r{turn}-a1"));
    let staging = state.join(format!("staging/r{turn}-a1.git"));
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&staging).unwrap();
    let ctx = WorkerContext {
        executable: &root.join("fake-cli"),
        state_dir: &state,
        worktree: &cwd,
        staging: &staging,
        primary_repo: &root.join("primary"),
        final_mirror: &root.join("mirror"),
        mcp_url: "http://127.0.0.1:4310/mcp",
        turn_id: turn,
        token: "fixture",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    };
    #[cfg(target_os = "macos")]
    let isolation = polyclave_adapters::MacosSeatbeltIsolation::detect(&state).unwrap();
    #[cfg(not(target_os = "macos"))]
    let isolation = UnconfinedFixture;
    claude_worker(&ctx, Uuid::new_v4(), Some(&isolation)).unwrap()
}

fn install(root: &Path, script: &str) {
    let exe = root.join("fake-cli");
    fs::write(&exe, script).unwrap();
    fs::set_permissions(exe, fs::Permissions::from_mode(0o700)).unwrap();
}

fn run(worker: &WorkerCommand) -> String {
    let output = Command::new(&worker.executable)
        .args(&worker.args)
        .current_dir(&worker.cwd)
        .env_clear()
        .envs(worker.env.iter().cloned())
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn separate_readability_config_loading_and_synthetic_authorization() {
    let Some(root) =
        synthetic_root("separate_readability_config_loading_and_synthetic_authorization")
    else {
        return;
    };
    // The fake CLI recognizes only our local fixture account and the host's
    // explicit config; file readability by itself never grants a capability.
    install(
        &root,
        r#"#!/bin/sh
set -eu
readable=no; loaded=no; login=no; manager=no; strict=no; settings=default; config=''
while [ "$#" -gt 0 ]; do
  case "$1" in
    --strict-mcp-config) strict=yes ;;
    --setting-sources) shift; settings=$1 ;;
    --mcp-config) shift; config=$1 ;;
  esac
  shift
done
if cat "$HOME/.claude.json" >/dev/null 2>&1; then readable=yes; fi
if [ "$strict" != yes ] || [ -n "$settings" ] || [ -e "$CLAUDE_CONFIG_DIR/settings.json" ]; then loaded=yes; fi
if [ "$(cat "$CLAUDE_CONFIG_DIR/.credentials.json")" = synthetic-login ]; then login=yes; fi
grep -q '"host"' "$config"
if grep -q management "$config"; then manager=yes; fi
printf '%s %s %s %s' "$readable" "$loaded" "$login" "$manager"
"#,
    );
    let observed = run(&worker(&root, 3));
    if cfg!(target_os = "macos") {
        assert_eq!(observed, "no no yes no");
    } else {
        assert_eq!(observed, "yes no yes no");
    }
}

#[test]
fn worker_provisioning_rejects_ambiguous_sources_but_keeps_custom_login() {
    use polyclave_adapters::prepare_isolated_home_from;
    use polyclave_proto::Vendor;
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let source = temp.path().join("configured");
    let alias = temp.path().join("alias");
    fs::create_dir(&state).unwrap();
    fs::create_dir(&source).unwrap();
    fs::write(source.join("auth.json"), "login").unwrap();
    std::os::unix::fs::symlink(&source, &alias).unwrap();
    let home = prepare_isolated_home_from(&state, Vendor::Codex, Some(&alias)).unwrap();
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), b"login");
    let missing = temp.path().join("missing");
    std::os::unix::fs::symlink("unknown", &missing).unwrap();
    assert!(prepare_isolated_home_from(&state, Vendor::Codex, Some(&missing)).is_err());
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), b"login");
}
