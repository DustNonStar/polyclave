use super::tests::{authed_post, daemon_router, setup_git_run_fixture, test_hub};
use super::*;
use http_body_util::BodyExt;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};
use tower::ServiceExt;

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
        store: None,
        repo_cwd: None,
        dsh_user_patch_override: None,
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

fn claude_wrapper(root: &FsPath, name: &str, script: &str) -> PathBuf {
    let py = root.join(format!("{name}.py"));
    let wrapper = root.join(name);
    fs::write(&py, script).unwrap();
    executable(
        &wrapper,
        &format!("#!/bin/sh\nexec python3 -u '{}'\n", py.display()),
    );
    wrapper
}

fn argv_cli_wrapper(root: &FsPath, name: &str, script: &str) -> PathBuf {
    let py = root.join(format!("{name}.py"));
    let wrapper = root.join(name);
    fs::write(&py, script).unwrap();
    executable(
        &wrapper,
        &format!("#!/bin/sh\nexec python3 -u '{}' \"$@\"\n", py.display()),
    );
    wrapper
}

#[tokio::test]
async fn codex_one_shot_disables_local_and_remote_plugins_before_stdin() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let work = root.path().join("work");
    let hub_homes = state.join("hub-homes");
    let home = hub_homes.join("codex");
    for dir in [&state, &work, &hub_homes, &home] {
        polyclave_os::create_private_dir(dir).unwrap();
    }

    let mode_file = root.path().join("mode.txt");
    let invocations_file = root.path().join("invocations.log");
    let reject_file = root.path().join("reject.log");
    let stdin_read_file = root.path().join("stdin_read.log");

    let cli = argv_cli_wrapper(
        root.path(),
        "fake-codex-plugins",
        &format!(
            r#"
import json, os, sys
from pathlib import Path

mode_path = Path({mode_file:?})
invocations = Path({invocations_file:?})
reject = Path({reject_file:?})
stdin_read = Path({stdin_read_file:?})
expected_home = {expected_home:?}

with invocations.open("a") as f:
    f.write("call\n")

def fail(msg):
    reject.write_text(msg)
    sys.stderr.write(msg + "\n")
    sys.exit(2)

mode = mode_path.read_text().strip()
argv = sys.argv[1:]

if "POLYCLAVE_MCP_TOKEN" in os.environ:
    fail("unexpected POLYCLAVE_MCP_TOKEN in env")
actual_home = os.environ.get("CODEX_HOME")
if not actual_home or not os.path.samefile(actual_home, expected_home):
    fail(f"unexpected CODEX_HOME: {{actual_home!r}}")
if any("mcp_servers" in a or "POLYCLAVE_MCP_TOKEN" in a for a in argv):
    fail(f"unexpected host MCP arg in {{argv!r}}")
if not argv or argv[-1] != "-":
    fail(f"missing trailing stdin marker '-': {{argv!r}}")

before = argv[:-1]
plugin_mentions = [
    a for a in argv if "features.plugins" in a or "features.remote_plugin" in a
]
pairs = []
i = 0
while i < len(before):
    if before[i] == "-c" and i + 1 < len(before):
        if before[i + 1] in ("features.plugins=false", "features.remote_plugin=false"):
            pairs.append(before[i + 1])
            i += 2
            continue
    i += 1

if pairs != ["features.plugins=false", "features.remote_plugin=false"] or plugin_mentions != pairs:
    fail(f"bad plugin controls before '-': pairs={{pairs!r}} mentions={{plugin_mentions!r}} argv={{argv!r}}")

expected = {{
    "default": [
        "exec", "--json", "--sandbox", "read-only", "--color", "never",
        "-c", "features.plugins=false", "-c", "features.remote_plugin=false", "-",
    ],
    "explicit": [
        "exec", "--json", "--sandbox", "read-only", "--color", "never",
        "-c", "features.plugins=false", "-c", "features.remote_plugin=false",
        "-m", "gpt-6.2-sol", "-c", 'model_reasoning_effort="xhigh"', "-",
    ],
}}[mode]
if argv != expected:
    fail(f"argv mismatch for {{mode}}: got={{argv!r}} expected={{expected!r}}")

stdin_read.write_text("read\n")
data = sys.stdin.read()
expected_prompt = f"USER:\nreview-{{mode}}\n\n"
if data != expected_prompt:
    fail(f"stdin mismatch: {{data!r}}")

print(json.dumps({{"type": "item.completed", "item": {{"type": "agent_message", "text": f"codex-ok-{{mode}}"}}}}))
"#,
            mode_file = mode_file.to_str().unwrap(),
            invocations_file = invocations_file.to_str().unwrap(),
            reject_file = reject_file.to_str().unwrap(),
            stdin_read_file = stdin_read_file.to_str().unwrap(),
            expected_home = home.to_str().unwrap(),
        ),
    );

    // Confirm the fake executable rejects absent and contradictory flags before reading stdin.
    for (case, bad_args) in [
        (
            "missing",
            vec![
                "exec",
                "--json",
                "--sandbox",
                "read-only",
                "--color",
                "never",
                "-",
            ],
        ),
        (
            "contradictory",
            vec![
                "exec",
                "--json",
                "--sandbox",
                "read-only",
                "--color",
                "never",
                "-c",
                "features.plugins=false",
                "-c",
                "features.plugins=true",
                "-c",
                "features.remote_plugin=false",
                "-",
            ],
        ),
    ] {
        fs::write(&mode_file, "default").unwrap();
        let _ = fs::remove_file(&reject_file);
        let _ = fs::remove_file(&stdin_read_file);
        let output = Command::new(&cli)
            .args(&bad_args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("CODEX_HOME", &home)
            .stdin(std::process::Stdio::piped())
            .output()
            .unwrap();
        assert!(!output.status.success(), "{case} case should be rejected");
        assert!(
            reject_file.exists(),
            "{case} case should record rejection reason"
        );
        assert!(
            !stdin_read_file.exists(),
            "{case} case must reject before reading stdin"
        );
    }

    let provider = OneShotCliModelProvider {
        vendor: Vendor::Codex,
        executable: cli,
        state,
        isolated_home: home.clone(),
        workdir: work,
        seat_repo: None,
        store: None,
        repo_cwd: None,
        dsh_user_patch_override: None,
    };

    for (mode, model, effort) in [
        ("default", "default", None),
        (
            "explicit",
            "gpt-6.2-sol",
            Some(polyclave_proto::ReasoningEffort::Max),
        ),
    ] {
        fs::write(&mode_file, mode).unwrap();
        let _ = fs::remove_file(&invocations_file);
        let _ = fs::remove_file(&reject_file);
        let _ = fs::remove_file(&stdin_read_file);

        let reply = provider
            .complete(
                HubRequest {
                    model: model.into(),
                    reasoning_effort: effort,
                    messages: vec![ChatMessage::text(Role::User, format!("review-{mode}"))],
                    tools: Vec::new(),
                },
                broadcast::channel(8).0,
            )
            .await
            .unwrap_or_else(|e| {
                let reason = fs::read_to_string(&reject_file).unwrap_or_default();
                let read = stdin_read_file.exists();
                panic!("mode={mode} failed: {e:?}; reject={reason:?}; stdin_read={read}");
            });

        assert_eq!(reply.text, format!("codex-ok-{mode}"));
        assert_eq!(
            fs::read_to_string(&invocations_file).unwrap(),
            "call\n",
            "mode={mode} must invoke CLI exactly once"
        );
        assert!(stdin_read_file.exists());
        assert!(
            !reject_file.exists(),
            "unexpected rejection: {:?}",
            fs::read_to_string(&reject_file)
        );
        assert_eq!(
            fs::read_dir(&home).unwrap().count(),
            0,
            "mode={mode} must clean up per-invocation scratch dir"
        );
    }
}

#[tokio::test]
async fn claude_one_shot_restricts_to_empty_strict_mcp_config_before_input() {
    // Isolate synthetic credentials and poison MCP env vars in a child copy of
    // this test so we never mutate process env or touch personal config/logins.
    if std::env::var_os("M02_CLAUDE_MCP_FIXTURE") != std::env::var_os("HOME")
        || std::env::var_os("M02_CLAUDE_MCP_FIXTURE").is_none()
    {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hub_api::one_shot_tests::claude_one_shot_restricts_to_empty_strict_mcp_config_before_input",
            ])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("TMPDIR", dir.path())
            .env("POLYCLAVE_NO_KEYCHAIN", "1")
            .env("M02_CLAUDE_MCP_FIXTURE", dir.path())
            .env("CLAUDE_CODE_OAUTH_TOKEN", "fixture-login")
            .env("POLYCLAVE_MCP_TOKEN", "unrelated-token")
            .env("POLYCLAVE_MCP_URL", "http://127.0.0.1:1/mcp")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(dir.path().join("verified").is_file());
        return;
    }

    let root = PathBuf::from(std::env::var_os("HOME").unwrap());
    let state = root.join("state");
    let work = root.join("work");
    let hub_homes = state.join("hub-homes");
    let home = hub_homes.join("claude");
    for dir in [&state, &work, &hub_homes, &home] {
        polyclave_os::create_private_dir(dir).unwrap();
    }
    // Inert user MCP config marker in synthetic HOME; must never be referenced.
    polyclave_os::write_private_file(&root.join(".mcp.json"), b"{\"mcpServers\":{}}").unwrap();

    let mode_file = root.join("mode.txt");
    let invocations_file = root.join("invocations.log");
    let reject_file = root.join("reject.log");
    let stdin_read_file = root.join("stdin_read.log");

    let cli = argv_cli_wrapper(
        &root,
        "fake-claude-strict-mcp",
        &format!(
            r#"
import json, os, sys
from pathlib import Path

mode_path = Path({mode_file:?})
invocations = Path({invocations_file:?})
reject = Path({reject_file:?})
stdin_read = Path({stdin_read_file:?})
expected_home = {expected_home:?}

with invocations.open("a") as f:
    f.write("call\n")

def fail(msg):
    reject.write_text(msg)
    sys.stderr.write(msg + "\n")
    sys.exit(2)

mode = mode_path.read_text().strip()
argv = sys.argv[1:]

for forbidden in ("POLYCLAVE_MCP_TOKEN", "POLYCLAVE_MCP_URL"):
    if forbidden in os.environ:
        fail(f"unexpected {{forbidden}} in env")
actual_home = os.environ.get("CLAUDE_CONFIG_DIR")
if not actual_home or not os.path.samefile(actual_home, expected_home):
    fail(f"unexpected CLAUDE_CONFIG_DIR: {{actual_home!r}}")
if any(
    bad in a
    for a in argv
    for bad in ("--mcp-config", "mcp_servers", "POLYCLAVE_MCP_TOKEN", "127.0.0.1", "mcp.json")
):
    fail(f"unexpected MCP config/host arg in {{argv!r}}")
if argv.count("--strict-mcp-config") != 1:
    fail(f"expected single --strict-mcp-config in {{argv!r}}")

expected = {{
    "default": [
        "-p", "--verbose", "--output-format", "stream-json",
        "--tools", "", "--setting-sources", "", "--strict-mcp-config",
    ],
    "explicit": [
        "-p", "--verbose", "--output-format", "stream-json",
        "--tools", "", "--setting-sources", "", "--strict-mcp-config",
        "--model", "opus", "--effort", "medium",
    ],
}}[mode]
if argv != expected:
    fail(f"argv mismatch for {{mode}}: got={{argv!r}} expected={{expected!r}}")

stdin_read.write_text("read\n")
data = sys.stdin.read()
expected_prompt = f"USER:\nreview-{{mode}}\n\n"
if data != expected_prompt:
    fail(f"stdin mismatch: {{data!r}}")

print(json.dumps({{"type": "assistant", "message": {{"content": [{{"type": "text", "text": f"claude-ok-{{mode}}"}}]}}}}))
print(json.dumps({{"type": "result", "is_error": False, "subtype": "success"}}))
"#,
            mode_file = mode_file.to_str().unwrap(),
            invocations_file = invocations_file.to_str().unwrap(),
            reject_file = reject_file.to_str().unwrap(),
            stdin_read_file = stdin_read_file.to_str().unwrap(),
            expected_home = home.to_str().unwrap(),
        ),
    );

    // Confirm the fake executable rejects missing or supplied MCP config before reading stdin.
    for (case, bad_args) in [
        (
            "missing",
            vec![
                "-p",
                "--verbose",
                "--output-format",
                "stream-json",
                "--tools",
                "",
                "--setting-sources",
                "",
            ],
        ),
        (
            "supplied-server",
            vec![
                "-p",
                "--verbose",
                "--output-format",
                "stream-json",
                "--tools",
                "",
                "--setting-sources",
                "",
                "--strict-mcp-config",
                "--mcp-config",
                "/tmp/forbidden.json",
            ],
        ),
    ] {
        fs::write(&mode_file, "default").unwrap();
        let _ = fs::remove_file(&reject_file);
        let _ = fs::remove_file(&stdin_read_file);
        let output = Command::new(&cli)
            .args(&bad_args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("CLAUDE_CONFIG_DIR", &home)
            .stdin(std::process::Stdio::piped())
            .output()
            .unwrap();
        assert!(!output.status.success(), "{case} case should be rejected");
        assert!(
            reject_file.exists(),
            "{case} case should record rejection reason"
        );
        assert!(
            !stdin_read_file.exists(),
            "{case} case must reject before reading stdin"
        );
    }

    let provider = OneShotCliModelProvider {
        vendor: Vendor::Claude,
        executable: cli,
        state,
        isolated_home: home.clone(),
        workdir: work,
        seat_repo: None,
        store: None,
        repo_cwd: None,
        dsh_user_patch_override: None,
    };

    for (mode, model, effort) in [
        ("default", "default", None),
        (
            "explicit",
            "opus",
            Some(polyclave_proto::ReasoningEffort::Medium),
        ),
    ] {
        fs::write(&mode_file, mode).unwrap();
        let _ = fs::remove_file(&invocations_file);
        let _ = fs::remove_file(&reject_file);
        let _ = fs::remove_file(&stdin_read_file);

        let reply = provider
            .complete(
                HubRequest {
                    model: model.into(),
                    reasoning_effort: effort,
                    messages: vec![ChatMessage::text(Role::User, format!("review-{mode}"))],
                    tools: Vec::new(),
                },
                broadcast::channel(8).0,
            )
            .await
            .unwrap_or_else(|e| {
                let reason = fs::read_to_string(&reject_file).unwrap_or_default();
                let read = stdin_read_file.exists();
                panic!("mode={mode} failed: {e:?}; reject={reason:?}; stdin_read={read}");
            });

        assert_eq!(reply.text, format!("claude-ok-{mode}"));
        assert_eq!(
            fs::read_to_string(&invocations_file).unwrap(),
            "call\n",
            "mode={mode} must invoke CLI exactly once"
        );
        assert!(stdin_read_file.exists());
        assert!(
            !reject_file.exists(),
            "unexpected rejection: {:?}",
            fs::read_to_string(&reject_file)
        );
        assert_eq!(
            fs::read_dir(&home).unwrap().count(),
            0,
            "mode={mode} must clean up per-invocation scratch dir"
        );
    }

    fs::write(root.join("verified"), "ok").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_shot_redacts_launch_secrets_across_pr_gate_council_and_cancel() {
    const SYNTHETIC_TOKEN: &str = "syn-r31-oneshot-marker-987654";
    let prefix = &SYNTHETIC_TOKEN[..12];

    // Isolate the synthetic credential in a child copy of this test process so
    // we never mutate global env or touch a real user login or keychain.
    if std::env::var_os("R31_ONE_SHOT_FIXTURE") != std::env::var_os("HOME")
        || std::env::var_os("R31_ONE_SHOT_FIXTURE").is_none()
    {
        let dir = tempfile::tempdir().unwrap();
        let path_env = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "hub_api::one_shot_tests::one_shot_redacts_launch_secrets_across_pr_gate_council_and_cancel",
            ])
            .env_clear()
            .env("PATH", path_env)
            .env("HOME", dir.path())
            .env("TMPDIR", dir.path())
            .env("POLYCLAVE_NO_KEYCHAIN", "1")
            .env("R31_ONE_SHOT_FIXTURE", dir.path())
            .env("CLAUDE_CODE_OAUTH_TOKEN", SYNTHETIC_TOKEN)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(dir.path().join("verified").is_file());
        return;
    }

    let root = PathBuf::from(std::env::var_os("HOME").unwrap());
    let state = root.join("state");
    let work = root.join("work");
    polyclave_os::create_private_dir(&state).unwrap();
    polyclave_os::create_private_dir(&work).unwrap();

    // 1. Direct one-shot streaming + reply: whole token, split across lines,
    // and split across stdout chunks in both text and reasoning.
    let stream_cli = claude_wrapper(
        &root,
        "fake-claude-stream",
        r#"
import json, os, sys
sys.stdin.read()
tok = os.environ["CLAUDE_CODE_OAUTH_TOKEN"]
mid = len(tok) // 2
def emit(delta_type, key, value):
    ev = {"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": delta_type, key: value}}}
    sys.stdout.write(json.dumps(ev) + "\n")
    sys.stdout.flush()
emit("thinking_delta", "thinking", f"reason whole={tok} split={tok[:mid]}")
emit("thinking_delta", "thinking", f"{tok[mid:]} done")
emit("text_delta", "text", f"normal review whole={tok}\nsplit={tok[:mid]}")
emit("text_delta", "text", f"{tok[mid:]}\n")
chunk_line = json.dumps({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": f"chunked={tok} ok"}}}) + "\n"
cut = len(chunk_line) // 2
sys.stdout.write(chunk_line[:cut])
sys.stdout.flush()
sys.stdout.write(chunk_line[cut:])
sys.stdout.flush()
sys.stdout.write(json.dumps({"type": "result", "is_error": False, "subtype": "success"}) + "\n")
sys.stdout.flush()
"#,
    );
    let stream_provider =
        OneShotCliModelProvider::from_vendor_with_bin(Vendor::Claude, &stream_cli, &state, &work)
            .unwrap();
    let (stream_tx, mut stream_rx) = broadcast::channel(64);
    let reply = stream_provider
        .complete(request("review"), stream_tx)
        .await
        .unwrap();
    let mut streamed_text = String::new();
    let mut streamed_reasoning = String::new();
    while let Ok(ev) = stream_rx.try_recv() {
        match ev {
            ProviderEvent::Text(s) => {
                assert!(!s.contains(SYNTHETIC_TOKEN));
                assert!(!s.contains(prefix));
                streamed_text.push_str(&s);
            }
            ProviderEvent::Reasoning(s) => {
                assert!(!s.contains(SYNTHETIC_TOKEN));
                assert!(!s.contains(prefix));
                streamed_reasoning.push_str(&s);
            }
            _ => {}
        }
    }
    assert_eq!(streamed_text, reply.text);
    assert_eq!(streamed_reasoning, reply.reasoning);
    assert_eq!(
        reply.text.matches("[redacted]").count(),
        3,
        "{}",
        reply.text
    );
    assert_eq!(
        reply.reasoning.matches("[redacted]").count(),
        2,
        "{}",
        reply.reasoning
    );
    assert!(reply.text.contains("normal review"));
    assert!(!reply.text.contains(SYNTHETIC_TOKEN));
    assert!(!reply.text.contains(prefix));
    assert!(!reply.reasoning.contains(SYNTHETIC_TOKEN));
    assert!(!reply.reasoning.contains(prefix));

    // 2. PR Gate one-shot reviewer through the daemon's real gate path.
    let (dir, hub, _rx) = test_hub().await;
    let (run_id, _, _) = setup_git_run_fixture(dir.path(), &hub);
    let gate_cli = claude_wrapper(
        &root,
        "fake-claude-gate",
        r###"
import json, os, sys
sys.stdin.read()
tok = os.environ["CLAUDE_CODE_OAUTH_TOKEN"]
mid = len(tok) // 2
payload = json.dumps({
    "verdict": "approve",
    "comments": (
        f"## Callers\nChecked whole={tok}.\n\n"
        f"## Safety constraints\nChecked split={tok}.\n\n"
        "## Frequency claims\nChecked.\n\n"
        "VERDICT: APPROVE"
    ),
    "files": ["src/lib.rs"],
})
pos = payload.rfind(tok) + mid
for part in (payload[:pos], payload[pos:]):
    line = json.dumps({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": part}}}) + "\n"
    cut = len(line) // 2
    sys.stdout.write(line[:cut])
    sys.stdout.flush()
    sys.stdout.write(line[cut:])
    sys.stdout.flush()
sys.stdout.write(json.dumps({"type": "result", "is_error": False, "subtype": "success"}) + "\n")
sys.stdout.flush()
"###,
    );
    let executor = HostReviewerExecutor {
        store: hub.store.clone(),
        state: dir.path().to_path_buf(),
        cli_overrides: vec![(Vendor::Claude, gate_cli)],
    };
    hub.set_reviewer(Arc::new(executor));
    hub.store
        .set_review_policy_with_auto_gate(
            ReviewMode::DailyHeterogeneous,
            vec![],
            1,
            polyclave_proto::ScmPolicy::LocalOnly,
            false,
        )
        .unwrap();
    hub.set_default_reviewers(vec![ReviewerSpec {
        reasoning_effort: None,
        vendor: Vendor::Claude,
        model: "claude-sonnet-4-6".into(),
    }]);

    let app = daemon_router(&hub);
    let res = app
        .oneshot(authed_post(
            &format!("/api/pr-gates/{run_id}/run"),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let gate_json: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let gate_id = gate_json["id"].as_str().unwrap().to_owned();
    hub.wait_pr_gate(&gate_id).await;

    let settled = hub.store.pr_gate(&gate_id).unwrap();
    assert_eq!(
        settled.status,
        polyclave_proto::PrGateStatus::AwaitingHumanApproval,
        "{settled:?}"
    );
    assert_eq!(settled.reviews.len(), 1, "{settled:?}");
    assert_eq!(settled.reviews[0].verdict, ReviewVerdict::Approve);
    assert!(settled.reviews[0].comments.contains("VERDICT: APPROVE"));
    assert_eq!(
        settled.reviews[0].comments.matches("[redacted]").count(),
        2,
        "{}",
        settled.reviews[0].comments
    );
    assert!(!settled.reviews[0].comments.contains(SYNTHETIC_TOKEN));
    assert!(!settled.reviews[0].comments.contains(prefix));

    // 3. Council seat through OneShotCliModelProvider::for_council_seat_with_bin.
    let council_cli = claude_wrapper(
        &root,
        "fake-claude-council",
        r#"
import json, os, sys
sys.stdin.read()
tok = os.environ["CLAUDE_CODE_OAUTH_TOKEN"]
mid = len(tok) // 2
payload = json.dumps({
    "summary": f"Seat plan whole={tok}",
    "approach": f"Check split={tok} safely",
    "touched_paths": ["src/lib.rs"],
    "public_interface_changes": False,
    "new_dependencies": [],
    "security_sensitive": False,
    "beyond_request": False,
    "open_questions": [],
    "pros": ["clean"],
    "cons": [],
})
pos = payload.rfind(tok) + mid
for part in (payload[:pos], payload[pos:]):
    line = json.dumps({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": part}}}) + "\n"
    sys.stdout.write(line)
    sys.stdout.flush()
sys.stdout.write(json.dumps({"type": "result", "is_error": False, "subtype": "success"}) + "\n")
sys.stdout.flush()
"#,
    );
    let repo = dir.path().join("repo");
    let council_provider = OneShotCliModelProvider::for_council_seat_with_bin(
        Vendor::Claude,
        &council_cli,
        dir.path(),
        &repo,
    )
    .unwrap();
    let council = polyclave_hub::council::start_council(
        &hub.store,
        polyclave_hub::council::StartCouncilRequest {
            review_mode: None,
            council_id: None,
            hub_session_id: None,
            ticket_id: None,
            repo_cwd: repo.to_str().unwrap().to_owned(),
            level: Some(polyclave_proto::CouncilLevel::Detail),
            preference: polyclave_proto::PlanningPreference::Balanced,
            prompt: "plan the work".into(),
            participants: vec![CouncilParticipant {
                reasoning_effort: None,
                vendor: Vendor::Claude,
                model: "claude-sonnet-4-6".into(),
                profile: None,
                provider: Arc::new(council_provider),
            }],
        },
    )
    .await
    .unwrap();
    let stored_council = hub.store.council(&council.id).unwrap();
    assert_eq!(stored_council.proposals.len(), 1, "{stored_council:?}");
    let stored_json = serde_json::to_string(&stored_council).unwrap();
    assert_eq!(
        stored_json.matches("[redacted]").count(),
        2,
        "{stored_json}"
    );
    assert!(!stored_json.contains(SYNTHETIC_TOKEN));
    assert!(!stored_json.contains(prefix));

    // 4. Cancelled one-shot drops the held prefix from both text and reasoning.
    let cancel_cli = claude_wrapper(
        &root,
        "fake-claude-cancel",
        r#"
import json, os, signal, sys
sys.stdin.read()
tok = os.environ["CLAUDE_CODE_OAUTH_TOKEN"]
prefix = tok[:12]
for delta_type, key, value in (
    ("text_delta", "text", f"ready: {prefix}"),
    ("thinking_delta", "thinking", f"thought: {prefix}"),
):
    ev = {"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": delta_type, key: value}}}
    sys.stdout.write(json.dumps(ev) + "\n")
    sys.stdout.flush()
signal.pause()
"#,
    );
    let cancel_provider =
        OneShotCliModelProvider::from_vendor_with_bin(Vendor::Claude, &cancel_cli, &state, &work)
            .unwrap();
    let (cancel_tx, mut cancel_rx) = broadcast::channel(64);
    let cancel_task = tokio::spawn(async move {
        cancel_provider
            .complete_with_timeout(request("cancel"), cancel_tx, Duration::from_secs(30))
            .await
    });
    let mut saw_ready = false;
    let mut saw_thought = false;
    while !(saw_ready && saw_thought) {
        let ev = tokio::time::timeout(Duration::from_secs(10), cancel_rx.recv())
            .await
            .unwrap()
            .unwrap();
        match ev {
            ProviderEvent::Text(s) => {
                assert!(!s.contains(SYNTHETIC_TOKEN));
                assert!(!s.contains(prefix));
                if s.contains("ready: ") {
                    saw_ready = true;
                }
            }
            ProviderEvent::Reasoning(s) => {
                assert!(!s.contains(SYNTHETIC_TOKEN));
                assert!(!s.contains(prefix));
                if s.contains("thought: ") {
                    saw_thought = true;
                }
            }
            ProviderEvent::Finished => panic!("cancelled one-shot cannot finish"),
            _ => {}
        }
    }
    cancel_task.abort();
    let cancel_res = tokio::time::timeout(Duration::from_secs(15), cancel_task)
        .await
        .unwrap();
    assert!(cancel_res.is_err_and(|e| e.is_cancelled()));
    loop {
        match tokio::time::timeout(Duration::from_secs(10), cancel_rx.recv())
            .await
            .unwrap()
        {
            Ok(ProviderEvent::Text(s) | ProviderEvent::Reasoning(s)) => {
                assert!(!s.contains(SYNTHETIC_TOKEN));
                assert!(!s.contains(prefix));
            }
            Ok(ProviderEvent::Finished) => panic!("cancelled one-shot cannot emit Finished"),
            Ok(_) => {}
            Err(broadcast::error::RecvError::Closed) => break,
            Err(broadcast::error::RecvError::Lagged(n)) => panic!("unexpected lag: {n}"),
        }
    }

    hub.close().await;
    fs::write(root.join("verified"), "ok").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_shot_and_hub_turn_bound_unconfirmable_wrapper_helper_and_other_project_completes() {
    struct KillPidsOnDrop(Vec<i32>);
    impl Drop for KillPidsOnDrop {
        fn drop(&mut self) {
            for pid in self.0.drain(..) {
                let _ = Command::new("/bin/kill")
                    .args(["-9", &pid.to_string()])
                    .status();
            }
        }
    }

    let root = tempfile::tempdir().unwrap();
    let mut cleanup_pids = KillPidsOnDrop(Vec::new());
    let helper_pid_file = root.path().join("oneshot_helper.pid");
    let before_count = polyclave_hub::pending_stop_unknown_records().len();

    // Real /bin/sh wrapper that execs a differently-named Python binary, which
    // spawns a detached helper holding stdout open and ignoring SIGTERM.
    let stuck_one_shot = fake_codex(
        root.path(),
        &format!(
            r#"
import json, os, signal, subprocess, sys
from pathlib import Path
sys.stdin.read()
helper_env = {{k: v for k, v in os.environ.items() if k != 'POLYCLAVE_TURN_SCOPE'}}
helper = subprocess.Popen(
    [sys.executable, '-c', 'import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(60)'],
    stdin=subprocess.DEVNULL,
    stdout=1,
    stderr=subprocess.DEVNULL,
    env=helper_env,
    start_new_session=True,
    close_fds=False,
)
tmp = Path('{pid}.tmp')
tmp.write_text(str(helper.pid))
tmp.replace('{pid}')
print(json.dumps({{'type':'item.completed','item':{{'type':'agent_message','text':'ready'}}}}), flush=True)
"#,
            pid = helper_pid_file.display()
        ),
    );

    // Concurrent healthy one-shot in another project directory.
    let other_root = tempfile::tempdir().unwrap();
    let healthy_one_shot = fake_codex(
        other_root.path(),
        r#"
import json, sys
sys.stdin.read()
print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':'other-project-ok'}}), flush=True)
"#,
    );

    let (stuck_tx, mut stuck_rx) = broadcast::channel(8);
    let stuck_task = tokio::spawn(async move {
        stuck_one_shot
            .complete_with_timeout(request("review"), stuck_tx, Duration::from_secs(1))
            .await
    });

    // Wait for the wrapper-plus-helper barrier event (no fixed sleep).
    let ev = tokio::time::timeout(Duration::from_secs(10), stuck_rx.recv())
        .await
        .expect("timed out waiting for stuck one-shot ready event")
        .unwrap();
    assert!(matches!(ev, ProviderEvent::Text(ref t) if t == "ready"));
    let helper_pid: i32 = fs::read_to_string(&helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    cleanup_pids.0.push(helper_pid);

    // Run the other project's one-shot concurrently and verify it completes.
    let healthy_reply = tokio::time::timeout(
        Duration::from_secs(10),
        healthy_one_shot.complete(request("review other"), broadcast::channel(8).0),
    )
    .await
    .expect("other project one-shot timed out")
    .expect("other project one-shot should succeed");
    assert_eq!(healthy_reply.text, "other-project-ok");

    // Outer timeout so regression (hang on main 09fab38) fails instead of hanging CI.
    let outer_limit = polyclave_hub::UNCONFIRMABLE_STOP_WAIT_BOUND + Duration::from_secs(3);
    let stuck_result = tokio::time::timeout(outer_limit, stuck_task)
        .await
        .expect("one-shot hung past unconfirmable-stop bound")
        .unwrap();
    assert!(
        matches!(stuck_result, Err(Error::Transport)),
        "expected Transport (not Ok or NotStarted), got: {stuck_result:?}"
    );
    let records = polyclave_hub::pending_stop_unknown_records();
    assert!(
        records[before_count..].iter().any(|r| {
            r.source == polyclave_hub::StopUnknownSource::OneShot && r.identity.is_some()
        }),
        "expected OneShot stop-unknown record handed to isolation recovery, got: {:?}",
        &records[before_count..]
    );

    // Now exercise a real-supervisor Hub turn + finish_error with the same
    // wrapper-plus-helper shape alongside a concurrent Hub turn in another project.
    let hub_root = tempfile::tempdir().unwrap();
    let store = Store::open(hub_root.path().join("hub.db")).unwrap();
    let repo1 = hub_root.path().join("repo1");
    let scratch1 = hub_root.path().join("scratch1");
    let home1 = hub_root.path().join("home1");
    let repo2 = hub_root.path().join("repo2");
    let scratch2 = hub_root.path().join("scratch2");
    let home2 = hub_root.path().join("home2");
    let tmp = hub_root.path().join("tmp");
    for dir in [&repo1, &scratch1, &home1, &repo2, &scratch2, &home2, &tmp] {
        polyclave_os::create_private_dir(dir).unwrap();
    }
    let repo1_str = repo1.to_string_lossy().into_owned();
    let repo2_str = repo2.to_string_lossy().into_owned();
    store
        .write(move |db| {
            db.execute_batch(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('cli','CLI','codex_cli','[\"test\"]','now');",
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,rolling_summary,created_at)
                 VALUES('hub1','Hub1','hub',?1,'cli','test','summary1','now')",
                [&repo1_str],
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,rolling_summary,created_at)
                 VALUES('hub2','Hub2','hub',?1,'cli','test','summary2','now')",
                [&repo2_str],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_enqueue("hub1", "m1", "stuck hub turn").unwrap();
    let claim1 = store
        .hub_claim("hub1", "host-1", "boot-1")
        .unwrap()
        .unwrap();
    let turn1_id = claim1.id;
    let input1_id = claim1.input.id;
    store.hub_enqueue("hub2", "m2", "healthy hub turn").unwrap();
    let claim2 = store
        .hub_claim("hub2", "host-1", "boot-1")
        .unwrap()
        .unwrap();

    let hub_helper_pid_file = hub_root.path().join("hub_helper.pid");
    let stuck_cli_py = hub_root.path().join("hub_stuck.py");
    let stuck_cli_sh = hub_root.path().join("hub_stuck_wrapper");
    fs::write(
        &stuck_cli_py,
        format!(
            r#"
import json, os, signal, subprocess, sys
from pathlib import Path
sys.stdin.read()
helper_env = {{k: v for k, v in os.environ.items() if k != 'POLYCLAVE_TURN_SCOPE'}}
helper = subprocess.Popen(
    [sys.executable, '-c', 'import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(60)'],
    stdin=subprocess.DEVNULL,
    stdout=1,
    stderr=subprocess.DEVNULL,
    env=helper_env,
    start_new_session=True,
    close_fds=False,
)
tmp = Path('{pid}.tmp')
tmp.write_text(str(helper.pid))
tmp.replace('{pid}')
print(json.dumps({{'type':'thread.started','thread_id':'hub-stuck-thread'}}), flush=True)
print(json.dumps({{'type':'item.completed','item':{{'type':'agent_message','text':'hub-ready'}}}}), flush=True)
"#,
            pid = hub_helper_pid_file.display()
        ),
    )
    .unwrap();
    executable(
        &stuck_cli_sh,
        &format!("#!/bin/sh\nexec python3 -u '{}'\n", stuck_cli_py.display()),
    );

    let healthy_cli_py = hub_root.path().join("hub_ok.py");
    let healthy_cli_sh = hub_root.path().join("hub_ok_wrapper");
    fs::write(
        &healthy_cli_py,
        r#"
import json, sys
sys.stdin.read()
print(json.dumps({'type':'thread.started','thread_id':'hub-ok-thread'}), flush=True)
print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':'hub-other-project-ok'}}), flush=True)
print(json.dumps({'type':'turn.completed'}), flush=True)
"#,
    )
    .unwrap();
    executable(
        &healthy_cli_sh,
        &format!(
            "#!/bin/sh\nexec python3 -u '{}'\n",
            healthy_cli_py.display()
        ),
    );

    let supervisor = one_shot::supervisor().unwrap();
    let stop1 = Arc::new(AtomicBool::new(false));
    let transport1 = polyclave_hub::cli_provider::SupervisedCli {
        store: store.clone(),
        vendor: Vendor::Codex,
        supervisor: supervisor.clone(),
        executable: stuck_cli_sh,
        home: home1,
        scratch: scratch1,
        tmp: tmp.clone(),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
        manager: false,
        stop: stop1.clone(),
    };
    let transport2 = polyclave_hub::cli_provider::SupervisedCli {
        store: store.clone(),
        vendor: Vendor::Codex,
        supervisor,
        executable: healthy_cli_sh,
        home: home2,
        scratch: scratch2,
        tmp: tmp.clone(),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
        manager: false,
        stop: Arc::new(AtomicBool::new(false)),
    };

    let (hub1_tx, mut hub1_rx) = broadcast::channel(8);
    let store1 = store.clone();
    let hub1_task = tokio::task::spawn_blocking(move || {
        polyclave_hub::cli_provider::CliHubProvider::new(store1, Arc::new(transport1)).reply(
            claim1,
            "system",
            &[],
            hub1_tx,
        )
    });

    let ev = tokio::time::timeout(Duration::from_secs(10), hub1_rx.recv())
        .await
        .expect("timed out waiting for stuck Hub turn ready event")
        .unwrap();
    assert!(matches!(ev, ProviderEvent::Text(ref t) if t == "hub-ready"));
    let hub_helper_pid: i32 = fs::read_to_string(&hub_helper_pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    cleanup_pids.0.push(hub_helper_pid);

    // Cancel project 1's Hub turn and run project 2's Hub turn concurrently.
    stop1.store(true, Ordering::Release);
    let store2 = store.clone();
    let hub2_reply =
        tokio::time::timeout(
            Duration::from_secs(10),
            tokio::task::spawn_blocking(move || {
                polyclave_hub::cli_provider::CliHubProvider::new(store2, Arc::new(transport2))
                    .reply(claim2, "system", &[], broadcast::channel(8).0)
            }),
        )
        .await
        .expect("other project Hub turn timed out")
        .unwrap()
        .expect("other project Hub turn should succeed");
    assert_eq!(hub2_reply.text, "hub-other-project-ok");

    let hub1_err = tokio::time::timeout(outer_limit, hub1_task)
        .await
        .expect("Hub turn hung past unconfirmable-stop bound")
        .unwrap()
        .expect_err("stuck Hub turn must not succeed");
    assert!(
        matches!(hub1_err, Error::Transport),
        "expected Transport (not NotStarted or Cancelled), got: {hub1_err:?}"
    );

    // Finalize through daemon's `finish_error` and verify stop-unknown persists.
    let stop_unknown = finish_error(&store, &tmp, turn1_id, input1_id, "exit", hub1_err).unwrap();
    assert!(stop_unknown);
    let (status, end_reason, writer_check, os_proc_id): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT status, end_reason, writer_check, os_proc_id FROM turns WHERE id = ?1",
                [turn1_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?)
        })
        .unwrap();
    assert_eq!(status, "interrupted");
    assert_eq!(end_reason.as_deref(), Some("host_lost"));
    assert_eq!(writer_check.as_deref(), Some("possible"));
    assert!(os_proc_id.is_some());
    assert!(
        tmp.join(format!("turn-{turn1_id}.released")).exists(),
        "release marker must be preserved when stop is unknown"
    );
    let host_msg: String = store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT text FROM messages WHERE turn_id = ?1 AND source = 'host'",
                [turn1_id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(
        host_msg.contains("stop could not be confirmed"),
        "host message must not claim process stopped: {host_msg}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn stop_unknown_recovery_persists_consumes_and_unblocks_session() {
    use polyclave_core::{
        runner::{RunnerConfig, TurnRunner},
        runs::RunManager,
    };

    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let repo_a = root.path().join("repo-a");
    let repo_b = root.path().join("repo-b");
    for d in [&state, &repo_a, &repo_b] {
        polyclave_os::create_private_dir(d).unwrap();
    }
    polyclave_os::create_private_dir(&state.join("tmp")).unwrap();
    let store = Store::open(state.join("hub.db")).unwrap();
    let repo_a_str = repo_a.to_string_lossy().into_owned();
    let repo_b_str = repo_b.to_string_lossy().into_owned();
    store
        .write({
            let repo_a_str = repo_a_str.clone();
            let repo_b_str = repo_b_str.clone();
            move |db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('cli','CLI','codex_cli','[\"test\"]','now');",
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,rolling_summary,created_at)
                     VALUES('hub-a','Hub A','hub',?1,'cli','test','','now')",
                    [&repo_a_str],
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,rolling_summary,created_at)
                     VALUES('hub-b','Hub B','hub',?1,'cli','test','','now')",
                    [&repo_b_str],
                )?;
                Ok(())
            }
        })
        .unwrap();

    // Spawn a real child process in its own process group so we have a genuine
    // OS ProcessIdentity that recovery will exclude and confirm gone.
    use std::os::unix::process::CommandExt;
    let mut sleeper = std::process::Command::new("/bin/sh")
        .args(["-c", "exec sleep 60"])
        .process_group(0)
        .spawn()
        .unwrap();
    let sleeper_pid = sleeper.id();
    let sleeper_id = polyclave_os::process_identity(sleeper_pid)
        .unwrap()
        .expect("spawned sleeper must have process identity");
    let boot = polyclave_os::boot_epoch().unwrap();

    // 1. Hub turn ends with stop-unknown: persisted in both `turns` and
    // `stop_unknown_processes`, blocking `hub_claim` on `hub-a` and retaining
    // `repo-a`, while `hub-b` / `repo-b` remain completely unaffected.
    store.hub_enqueue("hub-a", "req-a1", "first").unwrap();
    let turn_a = store.hub_claim("hub-a", "host1", &boot).unwrap().unwrap();
    store
        .hub_authorize(
            turn_a.id,
            Some((sleeper_id.pid, sleeper_id.started_at.clone())),
        )
        .unwrap();
    store.hub_end_without_reply(turn_a.id, "host_lost").unwrap();
    let turn_a_id = turn_a.id;
    store
        .write(move |db| {
            db.execute(
                "UPDATE turns SET writer_check='possible' WHERE id=?1",
                [turn_a_id],
            )?;
            Ok(())
        })
        .unwrap();
    store
        .record_stop_unknown(
            "hub_turn",
            Some(turn_a_id),
            Some("hub-a"),
            Some(&repo_a_str),
            &boot,
            Some((sleeper_id.pid, sleeper_id.started_at.as_str())),
            "hub supervisor did not exit within stop bound",
        )
        .unwrap();
    polyclave_hub::hand_off_stop_unknown(polyclave_hub::StopUnknownRecord {
        source: polyclave_hub::StopUnknownSource::HubTurn,
        turn_id: Some(turn_a_id),
        identity: Some(sleeper_id.clone()),
        reason: "hub supervisor did not exit within stop bound".into(),
    });
    // Also queue a None-identity record in memory to prove sweep drops it without leaking.
    polyclave_hub::hand_off_stop_unknown(polyclave_hub::StopUnknownRecord {
        source: polyclave_hub::StopUnknownSource::OneShot,
        turn_id: None,
        identity: None,
        reason: "one-shot supervisor start stop unconfirmed".into(),
    });

    // F3: new turn in `hub-a` is blocked while writer_check='possible' is uncleared.
    store.hub_enqueue("hub-a", "req-a2", "second").unwrap();
    assert!(
        matches!(
            store.hub_claim("hub-a", "host1", &boot),
            Err(polyclave_store::Error::BusyError)
        ),
        "hub_claim must block while stop-unknown writer_check='possible' is uncleared"
    );
    assert!(store.project_live_work(&repo_a_str).unwrap().is_some());

    // Unrelated project `hub-b` is unaffected.
    assert!(store.project_live_work(&repo_b_str).unwrap().is_none());
    store.hub_enqueue("hub-b", "req-b1", "other").unwrap();
    let turn_b = store.hub_claim("hub-b", "host1", &boot).unwrap().unwrap();
    store.hub_end_without_reply(turn_b.id, "exit").unwrap();

    // 2. Also persist a one-shot stop-unknown with no process identity (same boot)
    // to prove it survives recovery on the same boot and clears on reboot.
    store
        .record_stop_unknown(
            "one_shot",
            None,
            None,
            Some(&repo_a_str),
            &boot,
            None,
            "one-shot supervisor start stop unconfirmed",
        )
        .unwrap();

    // 3. Run real startup recovery + Hub::new() consumer.
    // Reap the sleeper in a background thread once recovery kills it so Darwin
    // does not leave it as a zombie while `exclude_old_supervisor` polls.
    let reaper = std::thread::spawn(move || {
        let _ = sleeper.wait();
    });
    let mirror = Arc::new(polyclave_core::mirror::MirrorManager::new(&state).unwrap());
    let runs = RunManager::new(store.clone(), mirror);
    let runner = TurnRunner::new(
        runs.clone(),
        &state,
        "host2".into(),
        RunnerConfig {
            mcp_url: "http://127.0.0.1:0/mcp".into(),
            supervisor: std::env::current_exe().unwrap(),
            worker_isolation: None,
            codex: PathBuf::from("codex"),
            claude: PathBuf::from("claude"),
        },
        |_, _| {},
    )
    .unwrap();
    let (stream_tx, _) = broadcast::channel(16);
    let hub = Hub::new(
        store.clone(),
        runs,
        runner.clone(),
        "host2".into(),
        state.clone(),
        stream_tx,
    )
    .await
    .unwrap();
    reaper.join().unwrap();

    // The real-PID hub_turn record was consumed and cleared; turns.writer_check
    // is now 'excluded', and `hub-a` can claim its queued message again!
    let wc: Option<String> = store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT writer_check FROM turns WHERE id=?1",
                [turn_a_id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(wc.as_deref(), Some("excluded"));
    let claimed_after = store.hub_claim("hub-a", "host2", &boot).unwrap();
    assert!(
        claimed_after.is_some(),
        "hub_claim must succeed after recovery excludes the stop-unknown process"
    );
    store
        .hub_end_without_reply(claimed_after.unwrap().id, "exit")
        .unwrap();

    // In-memory queue consumed both the excluded identity and the None-identity record.
    let mem_pending = polyclave_hub::pending_stop_unknown_records();
    assert!(
        !mem_pending
            .iter()
            .any(|r| r.identity.as_ref() == Some(&sleeper_id) || r.identity.is_none()),
        "in-memory queue must not retain excluded or None-identity records: {mem_pending:?}"
    );

    // The same-boot None-identity one-shot row stays persisted in SQLite and
    // retains `repo-a` until reboot, while `repo-b` stays unaffected.
    let db_pending = store.pending_stop_unknown().unwrap();
    assert_eq!(db_pending.len(), 1);
    assert_eq!(db_pending[0].source, "one_shot");
    assert!(store.project_live_work(&repo_a_str).unwrap().is_some());
    assert!(store.project_live_work(&repo_b_str).unwrap().is_none());

    // After reboot (`boot_epoch` from prior boot), recovery clears the None-identity row.
    store
        .write(|db| {
            db.execute(
                "UPDATE stop_unknown_processes SET boot_epoch='prior-boot'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let cleared = hub.sweep_stop_unknown_recovery().await;
    assert_eq!(cleared, 1);
    assert!(store.pending_stop_unknown().unwrap().is_empty());
    assert!(store.project_live_work(&repo_a_str).unwrap().is_none());
    hub.begin_shutdown();
}
