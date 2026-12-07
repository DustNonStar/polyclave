#![cfg(unix)]

use polyclave_hub::cli_provider::{CliHubProvider, SupervisedCli};
use polyclave_proto::Vendor;
use polyclave_store::Store;
use std::{
    os::unix::fs::PermissionsExt,
    sync::{atomic::AtomicBool, Arc},
};
use tokio::sync::broadcast;

#[test]
fn claude_hub_launches_selected_model_with_configured_turn_limit() {
    let dir = tempfile::tempdir().unwrap();
    let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
    for name in ["repo", "scratch", "home", "tmp"] {
        std::fs::create_dir_all(root.join(name)).unwrap();
    }
    let log = root.join("args");
    let cli = root.join("fake-claude");
    std::fs::write(&cli, format!(r##"#!/bin/sh
printf '%s\n' "$@" > {:?}
cat >/dev/null
printf '%s\n' '{{"type":"system","subtype":"init","session_id":"fixture"}}' '{{"type":"assistant","message":{{"content":[{{"type":"text","text":"done"}}]}}}}' '{{"type":"result","is_error":false}}'
"##, log)).unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o700)).unwrap();
    let store = Store::open(root.join("hub.db")).unwrap();
    store.builtin_profiles().unwrap();
    let repo = root.join("repo").to_string_lossy().into_owned();
    store.write(move |db| {
        db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('s','Hub','hub',?1,'claude-cli','default','now')", [&repo])?;
        Ok(())
    }).unwrap();
    store
        .hub_switch_profile("s", "claude-cli", "claude-opus-5-5")
        .unwrap();
    store.hub_enqueue("s", "m1", "hello").unwrap();
    let claim = store.hub_claim("s", "host", "boot").unwrap().unwrap();
    std::env::set_var("POLYCLAVE_CLAUDE_HUB_MAX_TURNS", "123");
    let provider = CliHubProvider::new(
        store.clone(),
        Arc::new(SupervisedCli {
            store,
            vendor: Vendor::Claude,
            supervisor: env!("CARGO_BIN_EXE_polyclaved").into(),
            executable: cli,
            home: root.join("home"),
            scratch: root.join("scratch"),
            tmp: root.join("tmp"),
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            manager: false,
            stop: Arc::new(AtomicBool::new(false)),
        }),
    );
    let (tx, _) = broadcast::channel(16);
    provider.reply(claim, "system", &[], tx).unwrap();
    let args = std::fs::read_to_string(log).unwrap();
    let args: Vec<_> = args.lines().collect();
    assert!(args.windows(2).any(|p| p == ["--max-turns", "123"]));
    assert!(args.windows(2).any(|p| p == ["--model", "claude-opus-5-5"]));
}
