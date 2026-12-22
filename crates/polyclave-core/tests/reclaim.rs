//! The removal of a finished worktree, through the production launch path.
#![cfg(unix)]

mod common;
use common::{git, repository};
use polyclave_core::{
    runner::{RunnerConfig, TurnRunner},
    runs::Resolution,
};
use polyclave_proto::{RunStatus, TurnMode};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    time::{Duration, SystemTime},
};

/// A `/bin/sh` wrapper that `exec`s a differently named CLI with a long-lived
/// helper, started through `spawn_supervised`. The CLI commits, and pushes to
/// the Attempt's staging repository.
#[test]
fn a_finished_worktree_is_removed_after_its_period_and_its_result_checks_out() {
    let (tmp, manager, request) = repository();
    let root = polyclave_os::canonical_real_path(tmp.path()).unwrap();
    let state = root.join("state");
    let real_cli = root.join("real-cli");
    fs::write(
        &real_cli,
        r#"#!/bin/sh
cat >/dev/null
[ -f work ] && exit 0
branch=$(git symbolic-ref --short HEAD) || exit 3
run=$(echo "$branch" | cut -d/ -f2)
echo result > work
git add work || exit 4
git -c user.name=Test -c user.email=test@example.invalid \
    commit -q --trailer "Run-Id: $run" -m work || exit 5
git push -q polyclave-staging "HEAD:refs/heads/$branch" || exit 6
sleep 30 >/dev/null 2>&1 &
"#,
    )
    .unwrap();
    let wrapper = root.join("fake-codex");
    fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", real_cli.display()),
    )
    .unwrap();
    for path in [&real_cli, &wrapper] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let codex_home = root.join("user-codex");
    fs::create_dir(&codex_home).unwrap();
    let runner = TurnRunner::new(
        manager.clone(),
        &state,
        "reclaim".into(),
        RunnerConfig {
            supervisor: env!("CARGO_BIN_EXE_polyclave-fake-agent").into(),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: wrapper,
            claude: "unavailable".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap()
    .with_codex_user_home(codex_home);
    let (admitted, _) = manager.accept(request).unwrap();
    let run = runner
        .schedule(&admitted.id, TurnMode::Start, "work".into())
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    // No receipt, so a person accepts the commit that the host took.
    assert_eq!(run.status, RunStatus::NeedsReview, "{run:?}");
    let sha = run.observed_sha.clone().expect("the CLI pushed a commit");
    let run = manager
        .resolve_seen(&run.id, Resolution::Accept, "checked", Some(&sha))
        .unwrap();
    assert_eq!(run.result_sha.as_ref(), Some(&sha));
    let ticket = run.ticket_id.clone();
    manager
        .store
        .write(move |db| {
            db.execute(
                "UPDATE tickets SET status='done',updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
                [&ticket],
            )?;
            Ok(())
        })
        .unwrap();
    let worktree = state.join("worktrees").join(format!("{}-a1", run.id));

    let young = runner.reclaim_worktrees_at(SystemTime::now()).unwrap();
    assert_eq!((young.eligible, young.done), (0, 0), "{young:?}");
    assert_eq!(young.reason.as_deref(), Some("not_due=1"));
    assert!(worktree.join("work").is_file());

    let due = SystemTime::now() + Duration::from_secs(25 * 3600);
    let result = runner.reclaim_worktrees_at(due).unwrap();
    assert_eq!((result.eligible, result.done), (1, 1), "{result:?}");
    assert!(result.effect > 0 && result.reason.is_none(), "{result:?}");
    assert!(!worktree.exists());

    let mirror = manager.git.mirror_path(std::path::Path::new(&run.repo_cwd));
    // Branch cleanup deletes the refs of a delivered Run, and Git then prunes.
    for name in [
        format!("refs/heads/agent/{}/a1", run.id),
        format!("refs/bases/{}", run.id),
    ] {
        git(&mirror, &["update-ref", "-d", &name]);
    }
    git(&mirror, &["gc", "--quiet", "--prune=now"]);
    let clean = root.join("clean");
    git(
        &root,
        &[
            "clone",
            "-q",
            "--no-checkout",
            mirror.to_str().unwrap(),
            clean.to_str().unwrap(),
        ],
    );
    git(&clean, &["checkout", "-q", &sha]);
    assert_eq!(fs::read_to_string(clean.join("work")).unwrap(), "result\n");
}
