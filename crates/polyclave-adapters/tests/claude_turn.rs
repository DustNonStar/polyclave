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
        fs::write(
            root.join("home/.claude.json"),
            r#"{"host":{},"management":"fixture"}"#,
        )
        .unwrap();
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
    worker_for(root, turn, turn, None)
}

fn worker_for(root: &Path, turn: i64, run: i64, thread: Option<&str>) -> WorkerCommand {
    let state = root.join("state");
    let cwd = state.join(format!("worktrees/r{run}-a1"));
    let staging = state.join(format!("staging/r{run}-a1.git"));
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
        thread,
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
    let control = Command::new(root.join("fake-cli"))
        .arg("--mcp-config")
        .arg(root.join("home/.claude.json"))
        .output()
        .unwrap();
    assert!(control.status.success());
    assert_eq!(control.stdout, b"yes yes yes yes");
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

fn env_path(worker: &WorkerCommand, key: &str) -> PathBuf {
    let mut values = worker.env.iter().filter(|(name, _)| name == key);
    let path = PathBuf::from(&values.next().unwrap().1);
    assert!(values.next().is_none());
    path
}

#[test]
fn concurrent_claude_turns_keep_private_state_and_do_not_reuse_a_revoked_login() {
    let Some(root) = synthetic_root(
        "concurrent_claude_turns_keep_private_state_and_do_not_reuse_a_revoked_login",
    ) else {
        return;
    };
    install(
        &root,
        r#"#!/bin/sh
set -eu
[ "$CLAUDE_CODE_TMPDIR" = "$TMPDIR" ]
printf '%s' "$PWD" > "$CLAUDE_CONFIG_DIR/marker"
printf '%s' "$PWD" > "$CLAUDE_CODE_TMPDIR/marker"
if [ -f "$CLAUDE_CONFIG_DIR/.credentials.json" ]; then cat "$CLAUDE_CONFIG_DIR/.credentials.json"; else printf missing; fi
"#,
    );
    let barrier = std::sync::Barrier::new(2);
    let launch = |turn| {
        barrier.wait();
        let cmd = worker(&root, turn);
        assert_eq!(run(&cmd), "synthetic-login");
        cmd
    };
    let (first, second) = std::thread::scope(|scope| {
        let one = scope.spawn(|| launch(21));
        let two = scope.spawn(|| launch(22));
        (one.join().unwrap(), two.join().unwrap())
    });
    let home = env_path(&first, "CLAUDE_CONFIG_DIR");
    assert_ne!(home, env_path(&second, "CLAUDE_CONFIG_DIR"));
    for key in ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_TMPDIR"] {
        let sibling = env_path(&second, key);
        let own = env_path(&first, key);
        assert_ne!(own, sibling);
        assert_eq!(
            fs::read_to_string(own.join("marker")).unwrap(),
            first.cwd.to_str().unwrap()
        );
        assert_eq!(
            fs::read_to_string(sibling.join("marker")).unwrap(),
            second.cwd.to_str().unwrap()
        );
        #[cfg(target_os = "macos")]
        for op in ["/bin/cat", "/usr/bin/touch"] {
            let probe = Command::new(&first.executable)
                .args(&first.args[..2])
                .arg(op)
                .arg(sibling.join("marker"))
                .output()
                .unwrap();
            assert!(!probe.status.success(), "sibling access via {op}");
        }
    }

    // Model a CLI-local refresh, then host logout. Never follow a login link
    // for a write. No later launch may discover this turn's replacement.
    assert!(home.starts_with(root.join("state/tmp/worker-21")));
    fs::remove_file(home.join(".credentials.json")).unwrap();
    fs::write(home.join(".credentials.json"), "stale").unwrap();
    let login = root.join("login/.credentials.json");
    assert_eq!(fs::read(&login).unwrap(), b"synthetic-login");
    fs::remove_file(&login).unwrap();
    let revoked = worker(&root, 23);
    assert_eq!(run(&revoked), "missing");
    assert_eq!(fs::read(home.join(".credentials.json")).unwrap(), b"stale");
    fs::write(login, "renewed").unwrap();
    assert_eq!(run(&worker(&root, 24)), "renewed");
}

#[test]
fn fresh_turn_keeps_only_its_worktree_transcript_and_skills() {
    let Some(root) = synthetic_root("fresh_turn_keeps_only_its_worktree_transcript_and_skills")
    else {
        return;
    };
    let shared = polyclave_adapters::prepare_isolated_home(
        &root.join("state"),
        polyclave_proto::Vendor::Claude,
    )
    .unwrap();
    fs::create_dir_all(shared.join("skills/local")).unwrap();
    fs::write(shared.join("skills/local/SKILL.md"), "approved").unwrap();
    fs::write(shared.join("CLAUDE.md"), "old turn").unwrap();
    fs::create_dir_all(shared.join("projects/unrelated")).unwrap();
    install(
        &root,
        r#"#!/bin/sh
set -eu
[ ! -e "$CLAUDE_CONFIG_DIR/CLAUDE.md" ]
[ ! -e "$CLAUDE_CONFIG_DIR/projects/unrelated" ]
[ "$(cat "$CLAUDE_CONFIG_DIR/skills/local/SKILL.md")" = approved ]
while [ "$#" -gt 0 ]; do
  case "$1" in
    --session-id|--resume) mode=$1; shift; thread=$1 ;;
  esac
  shift
done
set -- "$CLAUDE_CONFIG_DIR"/projects/*
[ "$#" = 1 ]
if [ "$mode" = --session-id ]; then
    printf first > "$1/$thread.jsonl"
else
    cat "$1/$thread.jsonl"
fi
"#,
    );
    let first = worker(&root, 41);
    assert_eq!(run(&first), "");
    let id = first
        .args
        .windows(2)
        .find(|w| w[0] == "--session-id")
        .unwrap()[1]
        .to_str()
        .unwrap();
    let next = worker_for(&root, 42, 41, Some(id));
    for key in ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_TMPDIR"] {
        assert_ne!(env_path(&first, key), env_path(&next, key));
    }
    assert_eq!(run(&next), "first");
    #[cfg(target_os = "macos")]
    for (op, path) in [
        ("/usr/bin/touch", shared.join("skills/local/SKILL.md")),
        ("/bin/cat", shared.join("CLAUDE.md")),
        ("/usr/bin/touch", shared.join("CLAUDE.md")),
    ] {
        let probe = Command::new(&next.executable)
            .args(&next.args[..2])
            .arg(op)
            .arg(path)
            .output()
            .unwrap();
        assert!(!probe.status.success(), "shared state access via {op}");
    }
    let projects = env_path(&next, "CLAUDE_CONFIG_DIR").join("projects");
    assert_eq!(fs::read_dir(projects).unwrap().count(), 1);
    assert_eq!(fs::read(shared.join("CLAUDE.md")).unwrap(), b"old turn");
}
