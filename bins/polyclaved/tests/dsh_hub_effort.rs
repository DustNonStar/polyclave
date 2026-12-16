#![cfg(unix)]

use polyclave_hub::cli_provider::{CliHubProvider, SupervisedCli};
use polyclave_proto::{ReasoningEffort, Vendor};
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
            state.join("empty-user-dsh"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        Self { _temp: temp, state }
    }

    fn tmp(&self) -> PathBuf {
        self.state.join("tmp")
    }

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

fn transport(
    store: &Store,
    dir: &HubDir,
    executable: PathBuf,
    manager: bool,
) -> Arc<SupervisedCli> {
    Arc::new(SupervisedCli {
        store: store.clone(),
        vendor: Vendor::Dsh,
        supervisor: std::path::PathBuf::from(env!("CARGO_BIN_EXE_polyclaved")),
        executable,
        home: dir.state.join("isolated-homes/dsh"),
        scratch: dir.state.join("hub-read-only"),
        tmp: dir.tmp(),
        mcp_url: "http://127.0.0.1:4310/mcp".into(),
        manager,
        stop: Arc::new(AtomicBool::new(false)),
    })
}

#[test]
fn dsh_hub_and_manager_turns_pass_effort_in_the_last_overlay_and_reject_unsupported() {
    // This single-test process points the production user-profile lookup at an
    // empty isolated DSH_HOME, so a developer's real headless profile never
    // changes the expected overlay for the unspecified-effort case.
    let dir = HubDir::new();
    std::env::set_var("DSH_HOME", dir.state.join("empty-user-dsh"));
    let capture = dir.state.join("captured-dsh-effort-overlay.yml");
    let fake_dsh = dir.fake(
        "fake-dsh-effort",
        &format!(
            r#"#!/usr/bin/env python3
import json, sys
argv = sys.argv[1:]
assert argv[:2] == ["--profile", "headless"], argv
i = 2
patches = []
while i < len(argv) and argv[i] == "--patch":
    patches.append(argv[i + 1])
    i += 2
assert patches, argv
assert argv[i:i + 5] == ["--json", "--permission-mode", "read-only", "--approval-policy", "never"], argv
assert argv[-1] == "-", argv
overlay = open(patches[-1], "r", encoding="utf-8").read()
with open({capture:?}, "w", encoding="utf-8") as out:
    out.write(overlay)
sys.stdin.read()
print(json.dumps({{"type": "session", "sessionId": "dsh-effort-thread"}}), flush=True)
print(json.dumps({{"type": "final", "sessionId": "dsh-effort-thread", "reason": {{"kind": "completed"}}, "text": "effort ok"}}), flush=True)
"#,
            capture = capture.to_string_lossy(),
        ),
    );
    let store = dir.store();
    let provider = CliHubProvider::new(
        store.clone(),
        transport(&store, &dir, fake_dsh.clone(), false),
    );
    for (index, (effort, expected)) in [
        (Some(ReasoningEffort::Max), Some("max")),
        (Some(ReasoningEffort::High), Some("high")),
        (Some(ReasoningEffort::Low), Some("low")),
        (None, None),
    ]
    .into_iter()
    .enumerate()
    {
        let request_id = format!("hub-effort-{index}");
        store
            .hub_enqueue("s-dsh", &request_id, "describe effort")
            .unwrap();
        let claim = store
            .hub_claim("s-dsh", "test-host", "boot")
            .unwrap()
            .unwrap();
        let (tx, _rx) = broadcast::channel(16);
        let reply = provider
            .reply_with_effort(claim, "system", &[], tx, effort)
            .unwrap();
        assert_eq!(reply.text, "effort ok");
        let overlay = std::fs::read_to_string(&capture).unwrap();
        assert!(
            overlay.contains("    provider: deepseek-official\n")
                && overlay.contains("    model: \"deepseek-reasoner\"\n"),
            "{overlay}"
        );
        match expected {
            Some(level) => assert!(
                overlay.contains(&format!("    reasoningEffort: {level}\n")),
                "{overlay}"
            ),
            None => assert!(!overlay.contains("reasoningEffort"), "{overlay}"),
        }
        assert!(dir.tmp().read_dir().unwrap().next().is_none());
    }

    // A stored legacy medium request is refused before any process is launched.
    let before = std::fs::read_to_string(&capture).unwrap();
    store
        .hub_enqueue("s-dsh", "hub-effort-medium", "legacy medium")
        .unwrap();
    let claim = store
        .hub_claim("s-dsh", "test-host", "boot")
        .unwrap()
        .unwrap();
    let (tx, _rx) = broadcast::channel(16);
    let error = provider
        .reply_with_effort(claim, "system", &[], tx, Some(ReasoningEffort::Medium))
        .unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains("deepseek-official/deepseek-reasoner"),
        "{message}"
    );
    assert!(message.contains("reasoning effort 'medium'"), "{message}");
    assert!(message.contains("off, low, high, max"), "{message}");
    assert!(message.contains("low, high, max"), "{message}");
    assert_eq!(std::fs::read_to_string(&capture).unwrap(), before);
    assert!(dir.tmp().read_dir().unwrap().next().is_none());

    // Manager turns share the same launcher; a supplied effort reaches the patch.
    let manager = store
        .register_manager("s-dsh", "dsh-cli", "deepseek-reasoner", "DSH Advisor")
        .unwrap();
    let manager_provider =
        CliHubProvider::new(store.clone(), transport(&store, &dir, fake_dsh, true));
    store
        .hub_enqueue(&manager, "manager-effort-max", "advise")
        .unwrap();
    let claim = store
        .hub_claim(&manager, "test-host", "boot")
        .unwrap()
        .unwrap();
    let (tx, _rx) = broadcast::channel(16);
    manager_provider
        .reply_with_effort(claim, "system", &[], tx, Some(ReasoningEffort::Max))
        .unwrap();
    let overlay = std::fs::read_to_string(&capture).unwrap();
    assert!(overlay.contains("    reasoningEffort: max\n"), "{overlay}");
    assert!(dir.tmp().read_dir().unwrap().next().is_none());
}
