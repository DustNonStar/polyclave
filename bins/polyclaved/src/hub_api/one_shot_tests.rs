use super::*;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

fn executable(path: &FsPath, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn request(prompt: &str) -> HubRequest {
    HubRequest {
        model: "default".into(),
        reasoning_effort: None,
        messages: vec![ChatMessage::text(Role::User, prompt)],
        tools: Vec::new(),
    }
}

#[tokio::test]
async fn one_shot_environment_selects_only_the_requested_login() {
    // Never change the Rust test process's environment or inspect a user's login.
    // A separate copy of this test is the daemon, with *only* synthetic inputs.
    if std::env::var_os("B6_ENV_FIXTURE") != std::env::var_os("HOME")
        || std::env::var_os("B6_ENV_FIXTURE").is_none()
    {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hub_api::one_shot_tests::one_shot_environment_selects_only_the_requested_login",
            ])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("TMPDIR", dir.path())
            .env("POLYCLAVE_NO_KEYCHAIN", "1")
            .env("B6_ENV_FIXTURE", dir.path())
            .env("POLYCLAVE_MCP_TOKEN", "unrelated")
            .env("GITHUB_TOKEN", "unrelated")
            .env("SSH_AUTH_SOCK", "unrelated")
            .env("CLAUDE_CODE_OAUTH_TOKEN", "fixture-login")
            .env("HTTPS_PROXY", "http://fixture.invalid")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(dir.path().join("verified").is_file());
        return;
    }

    let root = PathBuf::from(std::env::var_os("HOME").unwrap());
    let state = root.join("state");
    let work = root.join("work");
    let repo = root.join("repo");
    let mirror = root.join("mirror");
    let staging = root.join("staging");
    for dir in [&state, &work, &repo, &mirror, &staging] {
        fs::create_dir(dir).unwrap();
    }
    for file in [".codex/auth.json", ".dsh/.credentials.yaml"] {
        let path = root.join(file);
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(path, "fixture-login").unwrap();
    }
    let cli = root.join("cli");
    executable(
        &cli,
        r#"#!/bin/sh
set -eu
test -z "${B6_ENV_FIXTURE+x}${GITHUB_TOKEN+x}${SSH_AUTH_SOCK+x}"
test "$HTTPS_PROXY" = http://fixture.invalid
test "$TMPDIR" != "$HOME" && test "$TMP" = "$TMPDIR" && test "$TEMP" = "$TMPDIR"
test -d "$TMPDIR"
test "$PWD" -ef "$HOME/work"
if [ "${1:-}" != descendant ]; then
    cat >/dev/null
    /bin/sh "$0" descendant
    exit
fi
if [ -n "${CODEX_HOME:-}" ]; then
    test -z "${CLAUDE_CODE_OAUTH_TOKEN+x}${DSH_HOME+x}"
    test -r "$CODEX_HOME/auth.json"
    if [ "$CODEX_HOME" -ef "$HOME/state/isolated-homes/codex" ]; then
        test "$POLYCLAVE_MCP_TOKEN" = worker-turn
        exit 0
    fi
    test "$CODEX_HOME" -ef "$HOME/state/hub-homes/codex"
    test -z "${POLYCLAVE_MCP_TOKEN+x}"
    echo '{"type":"item.completed","item":{"type":"agent_message","text":"env-ok"}}'
elif [ -n "${CLAUDE_CONFIG_DIR:-}" ]; then
    test -z "${POLYCLAVE_MCP_TOKEN+x}${DSH_HOME+x}"
    test "$CLAUDE_CODE_OAUTH_TOKEN" = fixture-login
    test "$CLAUDE_CODE_TMPDIR" = "$TMPDIR"
    echo '{"type":"assistant","message":{"content":[{"type":"text","text":"env-ok"}]}}'
else
    test -z "${CLAUDE_CODE_OAUTH_TOKEN+x}${POLYCLAVE_MCP_TOKEN+x}"
    test -r "$DSH_HOME/.credentials.yaml"
    test "$DSH_PERMISSION_MODE" = read-only
    echo '{"type":"final","reason":{"kind":"completed"},"text":"env-ok"}'
fi
"#,
    );
    let worker = polyclave_adapters::codex_worker(&polyclave_adapters::WorkerContext {
        executable: &cli,
        state_dir: &state,
        worktree: &work,
        staging: &staging,
        primary_repo: &repo,
        final_mirror: &mirror,
        mcp_url: "http://127.0.0.1:1/mcp",
        turn_id: 1,
        token: "worker-turn",
        model: None,
        reasoning_effort: None,
        codex_service_tier: None,
        thread: None,
    })
    .unwrap();
    let mut child = polyclave_os::spawn_supervised(&polyclave_os::SpawnSpec {
        supervisor: test_supervisor(),
        worker: worker.executable,
        args: worker.args,
        cwd: worker.cwd,
        env: worker.env,
        released: root.join("worker.released"),
    })
    .unwrap();
    child.go(b"worker").unwrap();
    assert_eq!(child.wait().unwrap(), 0, "worker control");

    for vendor in [Vendor::Codex, Vendor::Claude, Vendor::Dsh] {
        let provider =
            OneShotCliModelProvider::from_vendor_with_bin(vendor, &cli, &state, &work).unwrap();
        let reply = provider
            .complete(request("review"), broadcast::channel(8).0)
            .await;
        assert_eq!(
            reply.unwrap_or_else(|e| panic!("{vendor:?}: {e:?}")).text,
            "env-ok"
        );
    }
    fs::write(root.join("verified"), "ok").unwrap();
}
