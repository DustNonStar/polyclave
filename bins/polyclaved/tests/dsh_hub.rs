#![cfg(unix)]

use polyclave_hub::{
    cli_provider::{CliHubProvider, SupervisedCli},
    provider::ProviderEvent,
};
use polyclave_proto::Vendor;
use polyclave_store::Store;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{atomic::AtomicBool, Arc};
use tokio::sync::broadcast;

struct HubDir {
    _temp: tempfile::TempDir,
    state: PathBuf,
}

impl HubDir {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let state = polyclave_os::canonical_real_path(temp.path()).unwrap();
        for d in [
            state.join("repo"),
            state.join("hub-read-only"),
            state.join("tmp"),
            state.join("isolated-homes/dsh"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        Self { _temp: temp, state }
    }

    fn tmp(&self) -> PathBuf {
        self.state.join("tmp")
    }

    /// A `dsh_cli` Hub session on a fixture repo.
    fn store(&self) -> Store {
        let store = Store::open(self.state.join("hub.db")).unwrap();
        let repo = self.state.join("repo").to_string_lossy().into_owned();
        store
            .write(move |db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('dsh-cli','DeepSeek Harness CLI','dsh_cli','[\"default\",\"deepseek-reasoner\"]','now');",
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('s-dsh','DSH Hub','hub',?1,'dsh-cli','deepseek-reasoner','now')",
                    [&repo],
                )?;
                Ok(())
            })
            .unwrap();
        store
    }

    fn fake(&self, name: &str, script: &str) -> PathBuf {
        let path = self.state.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }
}

fn transport(store: &Store, dir: &HubDir, executable: PathBuf) -> Arc<SupervisedCli> {
    Arc::new(SupervisedCli {
        store: store.clone(),
        vendor: Vendor::Dsh,
        supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclaved")),
        executable,
        home: dir.state.join("isolated-homes/dsh"),
        scratch: dir.state.join("hub-read-only"),
        tmp: dir.tmp(),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
        manager: false,
        stop: Arc::new(AtomicBool::new(false)),
    })
}

fn drain(rx: &mut broadcast::Receiver<ProviderEvent>) -> Vec<ProviderEvent> {
    let mut seen = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        seen.push(ev);
    }
    seen
}

#[test]
fn dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl() {
    let dir = HubDir::new();
    let home = dir.state.join("isolated-homes/dsh");
    let scratch = dir.state.join("hub-read-only");
    let log = dir.state.join("dsh-hub-calls.jsonl");
    let fake_dsh = dir.fake(
        "fake-dsh",
        &format!(
            r#"#!/usr/bin/env python3
import json, os, stat, sys

argv = sys.argv[1:]
assert argv[:3] == ["--profile", "headless", "--patch"], argv
idx = 2
patch_path = None
while idx < len(argv) and argv[idx] == "--patch":
    patch_path = argv[idx + 1]
    idx += 2
assert patch_path is not None, argv
rest = argv[idx:]
assert rest[:5] == ["--json", "--permission-mode", "read-only", "--approval-policy", "never"], rest
assert rest[-1] == "-", rest
assert "--model" not in argv, argv

assert os.environ.get("DSH_PERMISSION_MODE") == "read-only", os.environ
assert "POLYCLAVE_MCP_TOKEN" not in os.environ, os.environ
assert os.environ.get("DSH_HOME") == {home:?}, os.environ
assert os.getcwd() == {scratch:?}, (os.getcwd(), {scratch:?})
assert stat.S_IMODE(os.stat(patch_path).st_mode) == 0o600

patch_text = open(patch_path, "r", encoding="utf-8").read()
assert "- id: credentials\n  disabled: false\n" in patch_text, patch_text
assert "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: \"deepseek-reasoner\"" in patch_text, patch_text
assert "- insert:\n    - id: mcp-polyclave" in patch_text, patch_text
assert "url: \"http://127.0.0.1:4310/mcp\"" in patch_text, patch_text
assert 'Authorization: "Bearer ' in patch_text, patch_text

prompt = sys.stdin.read()
with open({log:?}, "a", encoding="utf-8") as fh:
    fh.write(json.dumps({{"argv": argv, "prompt": prompt}}) + "\n")

calls = {log:?} + ".calls"
count = int(open(calls, encoding="utf-8").read()) + 1 if os.path.exists(calls) else 1
with open(calls, "w", encoding="utf-8") as fh:
    fh.write(str(count))

if "--session-id" in rest:
    # Only the stale handle written into SQLite may reach the CLI here.
    assert rest[rest.index("--session-id") + 1] == "missing-session", rest
    print(json.dumps({{"type": "status", "status": "turn_start"}}), flush=True)
    print(json.dumps({{"type": "error", "message": "session not found"}}), flush=True)
    sys.exit(1)
if count == 3:
    # Rebuild after the refused thread: the whole history is resent under a new
    # session and only the terminal `final` event carries the reply text.
    assert "hello dsh hub" in prompt and "hub response" in prompt, prompt
    print(json.dumps({{"type": "final", "sessionId": "dsh-hub-thread-2", "reason": {{"kind": "completed"}}, "text": "rebuilt answer"}}), flush=True)
    sys.exit(0)
print(json.dumps({{"type": "session", "sessionId": "dsh-hub-thread-1"}}), flush=True)
print(json.dumps({{"type": "thinking", "text": "reading memory"}}), flush=True)
print(json.dumps({{"type": "text", "text": "hub response"}}), flush=True)
print(json.dumps({{"type": "final", "sessionId": "dsh-hub-thread-1", "reason": {{"kind": "completed"}}, "text": "hub response"}}), flush=True)
"#,
            home = home.to_string_lossy(),
            scratch = scratch.to_string_lossy(),
            log = log.to_string_lossy(),
        ),
    );
    let store = dir.store();
    let provider = CliHubProvider::new(store.clone(), transport(&store, &dir, fake_dsh));

    store.hub_enqueue("s-dsh", "m1", "hello dsh hub").unwrap();
    let claim1 = store
        .hub_claim("s-dsh", "test-host", "boot")
        .unwrap()
        .unwrap();
    let (tx1, mut rx1) = broadcast::channel(16);
    let reply1 = provider.reply(claim1, "system", &[], tx1).unwrap();
    assert_eq!(reply1.native_thread.as_deref(), Some("dsh-hub-thread-1"));
    assert_eq!(reply1.reasoning, "reading memory");
    assert_eq!(reply1.text, "hub response");
    let streamed = drain(&mut rx1);
    // The redactor holds back a tail that could start a secret (the random MCP
    // token) and releases it at turn end, so one reply can stream as several
    // deltas. The deltas together must be the whole reply.
    let streamed_text: String = streamed
        .iter()
        .filter_map(|ev| match ev {
            ProviderEvent::Text(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    let streamed_reasoning: String = streamed
        .iter()
        .filter_map(|ev| match ev {
            ProviderEvent::Reasoning(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(streamed_reasoning, "reading memory");
    assert_eq!(streamed_text, "hub response");
    assert!(streamed.contains(&ProviderEvent::Finished));

    // The turn's patch overlay and release marker are gone once the turn ends.
    assert!(dir.tmp().read_dir().unwrap().next().is_none());

    // Simulate a stale handle and verify missing-thread rebuild + `final`-only fallback text.
    store
        .write(|db| {
            db.execute(
                "UPDATE hub_provider_threads SET agent_thread_id='missing-session' WHERE session_id='s-dsh'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    store.hub_enqueue("s-dsh", "m2", "follow up").unwrap();
    let claim2 = store
        .hub_claim("s-dsh", "test-host", "boot")
        .unwrap()
        .unwrap();
    let (tx2, mut rx2) = broadcast::channel(16);
    let reply2 = provider.reply(claim2, "system", &[], tx2).unwrap();
    assert_eq!(reply2.native_thread.as_deref(), Some("dsh-hub-thread-2"));
    assert!(drain(&mut rx2).contains(&ProviderEvent::Finished));
    assert_eq!(reply2.text, "rebuilt answer");
    let stored: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT agent_thread_id FROM hub_provider_threads WHERE session_id='s-dsh'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(stored, "dsh-hub-thread-2");
    assert!(dir.tmp().read_dir().unwrap().next().is_none());
}

/// A `dsh` turn is complete only when its terminal `final` reports
/// `reason.kind == "completed"`; exit status and streamed text are not enough.
#[test]
fn dsh_hub_requires_a_completed_final_or_fails_closed() {
    for (name, terminal, ok) in [
        (
            "no-final",
            r#"print(json.dumps({"type": "text", "text": "verdict: approve"}), flush=True)"#,
            false,
        ),
        (
            "unknown-kind",
            r#"print(json.dumps({"type": "text", "text": "verdict: approve"}), flush=True)
print(json.dumps({"type": "final", "sessionId": "dsh-hub-thread-1", "reason": {"kind": "something_new"}, "text": "verdict: approve"}), flush=True)"#,
            false,
        ),
        (
            "null-reason",
            r#"print(json.dumps({"type": "text", "text": "verdict: approve"}), flush=True)
print(json.dumps({"type": "final", "sessionId": "dsh-hub-thread-1", "reason": None, "text": "verdict: approve"}), flush=True)"#,
            false,
        ),
        (
            "completed",
            r#"print(json.dumps({"type": "text", "text": "verdict: approve"}), flush=True)
print(json.dumps({"type": "final", "sessionId": "dsh-hub-thread-1", "reason": {"kind": "completed"}, "text": "verdict: approve"}), flush=True)"#,
            true,
        ),
    ] {
        let dir = HubDir::new();
        let fake_dsh = dir.fake(
            "fake-dsh",
            &format!(
                r#"#!/usr/bin/env python3
import json, os, sys

argv = sys.argv[1:]
assert argv[:3] == ["--profile", "headless", "--patch"], argv
sys.stdin.read()
print(json.dumps({{"type": "session", "sessionId": "dsh-hub-thread-1"}}), flush=True)
{terminal}
"#,
                terminal = terminal,
            ),
        );
        let store = dir.store();
        let provider = CliHubProvider::new(store.clone(), transport(&store, &dir, fake_dsh));
        store.hub_enqueue("s-dsh", "m1", "review this").unwrap();
        let claim = store
            .hub_claim("s-dsh", "test-host", "boot")
            .unwrap()
            .unwrap();
        let (tx, mut rx) = broadcast::channel(16);
        let reply = provider.reply(claim, "system", &[], tx);
        if ok {
            let reply = reply.unwrap_or_else(|_| panic!("{name}: completed final must succeed"));
            assert_eq!(reply.native_thread.as_deref(), Some("dsh-hub-thread-1"));
            assert_eq!(reply.text, "verdict: approve");
            assert!(drain(&mut rx).contains(&ProviderEvent::Finished));
        } else {
            assert!(
                reply.is_err(),
                "{name}: a turn without a completed final must fail closed"
            );
        }
        assert!(
            dir.tmp().read_dir().unwrap().next().is_none(),
            "{name}: the turn overlay must not outlive the turn"
        );
    }
}

#[test]
fn hub_turn_cleanup_kills_setsid_grandchild_on_exit_and_cancel() {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    for cancel_turn in [false, true] {
        let dir = HubDir::new();
        let pid_file = dir.state.join("grandchild.pid");
        let tail = if cancel_turn {
            "time.sleep(30)"
        } else {
            r#"
print(json.dumps({"type": "text", "text": "done"}), flush=True)
print(json.dumps({"type": "final", "sessionId": "dsh-hub-thread-1", "reason": {"kind": "completed"}, "text": "done"}), flush=True)
"#
        };
        let fake_dsh = dir.fake(
            "fake-dsh",
            &format!(
                r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time

sys.stdin.read()
p = subprocess.Popen(["/bin/sleep", "30"], preexec_fn=os.setsid)
tmp = {pid_file:?} + ".tmp"
with open(tmp, "w") as f:
    f.write(str(p.pid))
os.replace(tmp, {pid_file:?})
print(json.dumps({{"type": "session", "sessionId": "dsh-hub-thread-1"}}), flush=True)
{tail}
"#,
                pid_file = pid_file.to_string_lossy().into_owned(),
                tail = tail,
            ),
        );
        let store = dir.store();
        let cli = transport(&store, &dir, fake_dsh);
        let stop = cli.stop.clone();
        let provider = CliHubProvider::new(store.clone(), cli);
        store.hub_enqueue("s-dsh", "m1", "run").unwrap();
        let claim = store
            .hub_claim("s-dsh", "test-host", "boot")
            .unwrap()
            .unwrap();
        let (tx, _rx) = broadcast::channel(16);

        let handle = std::thread::spawn(move || provider.reply(claim, "system", &[], tx));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pid_file.exists() {
            assert!(Instant::now() < deadline, "grandchild did not start");
            std::thread::sleep(Duration::from_millis(10));
        }
        let grandchild_pid: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        if cancel_turn {
            stop.store(true, Ordering::Release);
        }
        let reply = handle.join().unwrap();
        if cancel_turn {
            assert!(reply.is_err());
        } else {
            assert!(reply.is_ok(), "normal turn failed: {reply:?}");
        }
        assert!(
            polyclave_os::process_identity(grandchild_pid)
                .unwrap()
                .is_none(),
            "setsid grandchild {grandchild_pid} survived turn cleanup (cancel={cancel_turn})"
        );
    }
}
