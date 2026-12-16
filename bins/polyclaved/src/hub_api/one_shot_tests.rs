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
        polyclave_os::create_private_dir(dir).unwrap();
    }
    for file in [".codex/auth.json", ".dsh/.credentials.yaml"] {
        let path = root.join(file);
        polyclave_os::create_private_dir(path.parent().unwrap()).unwrap();
        polyclave_os::write_private_file(&path, b"fixture-login").unwrap();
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
        supervisor: one_shot::supervisor().unwrap(),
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

fn fake_codex(root: &FsPath, script: &str) -> OneShotCliModelProvider {
    let work = root.join("work");
    let home = root.join("home");
    fs::create_dir(&work).unwrap();
    polyclave_os::create_private_dir(&home).unwrap();
    let cli = root.join("launcher");
    executable(&cli, "#!/bin/sh\nexec python3 -u ./fake.py\n");
    fs::write(work.join("fake.py"), script).unwrap();
    OneShotCliModelProvider {
        vendor: Vendor::Codex,
        executable: cli,
        state: root.to_path_buf(),
        isolated_home: home,
        workdir: work,
        seat_repo: None,
    }
}

#[tokio::test]
async fn one_shot_drains_both_pipes_during_large_input() {
    let root = tempfile::tempdir().unwrap();
    let provider = fake_codex(
        root.path(),
        r#"
import json, sys
sys.stderr.write('x' * (2 ** 21))
sys.stdout.write(' ' * (2 ** 21) + '\n')
data = sys.stdin.read()
assert data == 'USER:\n' + 'p' * (2 ** 21) + '\n\n'
print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':'complete'}}))
"#,
    );
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        provider.complete(request(&"p".repeat(1 << 21)), broadcast::channel(8).0),
    )
    .await
    .expect("writing a prompt cannot block draining output")
    .unwrap();
    assert_eq!(result.text, "complete");
    assert_eq!(fs::read_dir(provider.isolated_home).unwrap().count(), 0);
}

#[tokio::test]
async fn one_shot_failed_exit_does_not_approve_or_redispatch() {
    let root = tempfile::tempdir().unwrap();
    let provider = fake_codex(
        root.path(),
        r#"
import json, sys
sys.stdin.read()
with open('starts', 'a') as log: log.write('start\n')
text = json.dumps({'verdict':'approve', 'comments':'ok'})
print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':text}}))
sys.exit(9)
"#,
    );
    let reply = provider
        .complete(request("review"), broadcast::channel(8).0)
        .await;
    assert!(reply.is_err(), "a failed reviewer cannot return approval");
    assert_eq!(
        fs::read_to_string(provider.workdir.join("starts")).unwrap(),
        "start\n"
    );
}

async fn stalled_after_stdout(cancel: bool) {
    let root = tempfile::tempdir().unwrap();
    let provider = fake_codex(
        root.path(),
        r#"
import json, os, signal, subprocess, sys
sys.stdin.read()
if len(sys.argv) == 1:
    helper = subprocess.Popen([sys.executable, '-u', __file__, 'helper'], stdin=subprocess.PIPE)
    os.close(1)
    os.close(2)
    helper.stdin.close()  # Release the helper only after the CLI closed its pipes.
else:
    pids = f'{os.getppid()} {os.getpid()}'
    print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':pids}}))
    os.close(1)
    os.close(2)
signal.pause()
"#,
    );
    let (events, mut ready) = broadcast::channel(8);
    let home = provider.isolated_home.clone();
    let limit = if cancel {
        AGY_REVIEW_TIMEOUT
    } else {
        Duration::from_secs(3)
    };
    let task = tokio::spawn(async move {
        provider
            .complete_with_timeout(request("review"), events, limit)
            .await
    });
    let ProviderEvent::Text(pids) = tokio::time::timeout(Duration::from_secs(10), ready.recv())
        .await
        .unwrap()
        .unwrap()
    else {
        panic!("expected a ready event from the helper");
    };
    let identities: Vec<_> = pids
        .split_whitespace()
        .map(|pid| {
            polyclave_os::process_identity(pid.parse().unwrap())
                .unwrap()
                .unwrap()
        })
        .collect();
    assert_eq!(identities.len(), 2);
    if cancel {
        task.abort();
    }
    let result = tokio::time::timeout(Duration::from_secs(15), task)
        .await
        .unwrap();
    if cancel {
        assert!(result.is_err_and(|e| e.is_cancelled()));
    } else {
        assert!(matches!(result, Ok(Err(Error::Transport))));
    }
    for identity in identities {
        assert_ne!(
            polyclave_os::process_identity(identity.pid).unwrap(),
            Some(identity)
        );
    }
    assert_eq!(fs::read_dir(home).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_shot_drop_after_stdout_closes_reaps_wrapper_and_helper() {
    stalled_after_stdout(true).await;
}

#[tokio::test]
async fn one_shot_deadline_after_stdout_closes_reaps_wrapper_and_helper() {
    stalled_after_stdout(false).await;
}
