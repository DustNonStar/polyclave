mod common;
use common::{git, repository};
use polyclave_core::{
    mirror::MirrorManager,
    runner::{RunnerConfig, TurnRunner},
    runs::RunManager,
};
use polyclave_proto::TurnMode;
use std::{fs, sync::Arc};

#[test]
fn restart_keeps_unregistered_tracked_mixed_and_sweep_prefixed_work() {
    let (tmp, runs, req) = repository();
    let state = tmp.path().join("state");
    fs::create_dir(req.repo_cwd.join("target")).unwrap();
    fs::write(req.repo_cwd.join("target/tracked-source"), "tracked").unwrap();
    git(&req.repo_cwd, &["add", "target/tracked-source"]);
    git(
        &req.repo_cwd,
        &["commit", "-m", "source under a conventional cache name"],
    );
    let (r, _) = runs.accept(req).unwrap();
    let w = runs.begin(&r.id, TurnMode::Start).unwrap();
    let work = w.workspace.cwd;
    for name in ["target", "dist", "node_modules", ".polyclave-swept-dist-1"] {
        fs::create_dir_all(work.join(name)).unwrap();
        fs::write(work.join(name).join("only-copy"), "preserve").unwrap();
    }
    let id = r.id;
    runs.store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET status='failed',updated_at='2001-01-01' WHERE id=?1",
                [&id],
            )?;
            db.execute("UPDATE attempts SET status='failed' WHERE run_id=?1", [&id])?;
            Ok(())
        })
        .unwrap();
    drop(runs);
    let runs = RunManager::new(
        polyclave_store::Store::open(state.join("test.sqlite")).unwrap(),
        Arc::new(MirrorManager::new(&state).unwrap()),
    );
    let runner = TurnRunner::new(
        runs,
        &state,
        "new".into(),
        RunnerConfig {
            supervisor: "fixture-only".into(),
            mcp_url: "unused".into(),
            codex: "unused".into(),
            claude: "unused".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    runner.recover().unwrap();
    runner.sweep_build_caches();
    for name in ["target", "dist", "node_modules", ".polyclave-swept-dist-1"] {
        assert_eq!(
            fs::read(work.join(name).join("only-copy")).unwrap(),
            b"preserve"
        );
    }
    assert_eq!(
        fs::read(work.join("target/tracked-source")).unwrap(),
        b"tracked"
    );
}
