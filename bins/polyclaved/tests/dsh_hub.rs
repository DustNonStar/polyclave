#[cfg(unix)]
#[test]
fn dsh_supervised_cli_hub_runs_read_only_with_mcp_overlay_and_real_jsonl() {
    use polyclave_hub::{
        cli_provider::{CliHubProvider, SupervisedCli},
        provider::ProviderEvent,
    };
    use polyclave_proto::Vendor;
    use polyclave_store::Store;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::{atomic::AtomicBool, Arc};
    use tokio::sync::broadcast;

    let dir = tempfile::tempdir().unwrap();
    let state = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let repo = state.join("repo");
    let scratch = state.join("hub-read-only");
    let tmp = state.join("tmp");
    let home = state.join("isolated-homes/dsh");
    for d in [&repo, &scratch, &tmp, &home] {
        std::fs::create_dir_all(d).unwrap();
    }

    let store = Store::open(state.join("hub.db")).unwrap();
    let repo_str = repo.to_string_lossy().into_owned();
    store
        .write({
            let repo_str = repo_str.clone();
            move |db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('dsh-cli','DeepSeek Harness CLI','dsh_cli','[\"default\",\"deepseek-reasoner\"]','now');",
                )?;
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('s-dsh','DSH Hub','hub',?1,'dsh-cli','deepseek-reasoner','now')",
                    [&repo_str],
                )?;
                Ok(())
            }
        })
        .unwrap();

    let log = state.join("dsh-hub-calls.jsonl");
    let fake_dsh = state.join("fake-dsh");
    let script = format!(
        r#"#!/usr/bin/env python3
import json, os, stat, sys

argv = sys.argv[1:]
assert argv[:3] == ["--profile", "headless", "--patch"], argv
patch_path = argv[3]
rest = argv[4:]
assert rest[:5] == ["--json", "--permission-mode", "read-only", "--approval-policy", "never"], rest
assert rest[-1] == "-", rest
assert "--model" not in argv, argv

assert os.environ.get("DSH_PERMISSION_MODE") == "read-only", os.environ
assert os.environ.get("DSH_HOME") == {home:?}, os.environ
assert os.getcwd() == {scratch:?}, (os.getcwd(), {scratch:?})
assert stat.S_IMODE(os.stat(patch_path).st_mode) == 0o600

patch_text = open(patch_path, "r", encoding="utf-8").read()
assert "- id: agent-default-model\n  config:\n    provider: deepseek-official\n    model: \"deepseek-reasoner\"" in patch_text, patch_text
assert "- insert:\n    - id: mcp-polyclave" in patch_text, patch_text
assert "url: \"http://127.0.0.1:4310/mcp\"" in patch_text, patch_text
token = os.environ["POLYCLAVE_MCP_TOKEN"]
assert token not in " ".join(argv), argv
assert f'Authorization: "Bearer {{token}}"' in patch_text, patch_text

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
    print(json.dumps({{"type": "final", "sessionId": "dsh-hub-thread-2", "reason": "completed", "text": "rebuilt answer"}}), flush=True)
    sys.exit(0)
print(json.dumps({{"type": "session", "sessionId": "dsh-hub-thread-1"}}), flush=True)
print(json.dumps({{"type": "thinking", "text": "reading memory"}}), flush=True)
print(json.dumps({{"type": "text", "text": "hub response"}}), flush=True)
print(json.dumps({{"type": "final", "sessionId": "dsh-hub-thread-1", "reason": "completed", "text": "hub response"}}), flush=True)
"#,
        home = home.to_string_lossy(),
        scratch = scratch.to_string_lossy(),
        log = log.to_string_lossy(),
    );
    std::fs::write(&fake_dsh, script).unwrap();
    std::fs::set_permissions(&fake_dsh, std::fs::Permissions::from_mode(0o700)).unwrap();

    let transport = Arc::new(SupervisedCli {
        store: store.clone(),
        vendor: Vendor::Dsh,
        supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclaved")),
        executable: fake_dsh,
        home,
        scratch,
        tmp: tmp.clone(),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
        manager: false,
        stop: Arc::new(AtomicBool::new(false)),
    });
    let provider = CliHubProvider::new(store.clone(), transport);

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
    let mut streamed = Vec::new();
    while let Ok(ev) = rx1.try_recv() {
        streamed.push(ev);
    }
    assert!(streamed.contains(&ProviderEvent::Reasoning("reading memory".into())));
    assert!(streamed.contains(&ProviderEvent::Text("hub response".into())));
    assert!(streamed.contains(&ProviderEvent::Finished));

    // The turn's patch overlay and release marker are gone once the turn ends.
    assert!(tmp.read_dir().unwrap().next().is_none());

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
    let (tx2, _) = broadcast::channel(16);
    let reply2 = provider.reply(claim2, "system", &[], tx2).unwrap();
    assert_eq!(reply2.native_thread.as_deref(), Some("dsh-hub-thread-2"));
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
    assert!(tmp.read_dir().unwrap().next().is_none());
}
