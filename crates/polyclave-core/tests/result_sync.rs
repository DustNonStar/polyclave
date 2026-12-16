mod common;
use common::{git, repository};
use polyclave_core::{
    mirror::MirrorManager,
    runner::{RunnerConfig, TurnRunner},
    runs::{Resolution, RunManager},
};
use polyclave_proto::{RunStatus, TurnMode};
use std::{path::Path, sync::Arc};

fn restart(state: &Path) -> TurnRunner {
    let runs = RunManager::new(
        polyclave_store::Store::open(state.join("test.sqlite")).unwrap(),
        Arc::new(MirrorManager::new(state).unwrap()),
    );
    TurnRunner::new(
        runs,
        state,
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
    .unwrap()
}

#[test]
fn restart_retries_only_unfinished_result_pullback_at_the_exact_sha() {
    let (tmp, runs, req) = repository();
    let state = tmp.path().join("state");
    let repo = req.repo_cwd.clone();
    let (r, _) = runs.accept(req).unwrap();
    let w = runs.begin(&r.id, TurnMode::Start).unwrap();
    let work = &w.workspace.cwd;
    git(
        work,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "verified",
            "--trailer",
            &format!("Run-Id: {}", r.id),
        ],
    );
    let tip = git(work, &["rev-parse", "HEAD"]);
    git(
        work,
        &[
            "push",
            "polyclave-staging",
            &format!("HEAD:{}", w.id.full_ref()),
        ],
    );
    let id = r.id.clone();
    runs.store
        .write(move |db| {
            db.execute("UPDATE runs SET status='needs_review' WHERE id=?1", [&id])?;
            db.execute(
                "UPDATE attempts SET status='interrupted' WHERE run_id=?1",
                [&id],
            )?;
            Ok(())
        })
        .unwrap();
    let result = format!("polyclave/{}", r.id);
    git(&repo, &["checkout", "-b", &result]);
    let done = runs
        .resolve_seen(&r.id, Resolution::Accept, "accept exact result", Some(&tip))
        .unwrap();
    assert_eq!(done.status, RunStatus::Done);
    assert_eq!(git(&repo, &["rev-parse", &result]), r.base_sha);
    drop(runs);
    // A repeated failure must remain retryable without reopening the Run.
    assert_eq!(restart(&state).recover().unwrap(), 0);
    assert_eq!(git(&repo, &["rev-parse", &result]), r.base_sha);
    git(&repo, &["checkout", "main"]);
    assert_eq!(restart(&state).recover().unwrap(), 0);
    assert_eq!(git(&repo, &["rev-parse", &result]), tip);
    // A later owner change is not a new request to synchronize.
    git(
        &repo,
        &[
            "update-ref",
            &format!("refs/heads/{result}"),
            &r.base_sha,
            &tip,
        ],
    );
    assert_eq!(restart(&state).recover().unwrap(), 0);
    assert_eq!(git(&repo, &["rev-parse", &result]), r.base_sha);
}
