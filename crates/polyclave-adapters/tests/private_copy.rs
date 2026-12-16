use polyclave_adapters::{prepare_hub_home_from_for_threads, prepare_isolated_home_from};
use polyclave_proto::Vendor;
use std::fs;

#[test]
fn a_registered_home_cannot_be_replaced_by_another_real_directory() {
    let state = tempfile::tempdir().unwrap();
    let prepare = || prepare_isolated_home_from(state.path(), Vendor::Codex, None);
    let home = prepare().unwrap();
    assert_eq!(prepare().unwrap(), home);
    let saved = state.path().join("saved");
    fs::rename(&home, &saved).unwrap();
    polyclave_os::create_private_dir(&home).unwrap();
    fs::write(home.join("keep"), b"neighbor").unwrap();
    assert!(prepare().is_err());
    assert!(saved.join("skills").is_dir());
    assert!(!home.join("skills").exists());
    assert_eq!(fs::read(home.join("keep")).unwrap(), b"neighbor");
}

#[cfg(unix)]
#[test]
fn directories_must_stay_private_without_chmod_or_link_cleanup() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let state = tempfile::tempdir().unwrap();
    let prepare = || prepare_isolated_home_from(state.path(), Vendor::Claude, None);
    let home = prepare().unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(prepare().is_err());
    assert_eq!(home.metadata().unwrap().permissions().mode() & 0o777, 0o755);
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    let original = state.path().join("original");
    fs::rename(home.join("skills"), &original).unwrap();
    symlink(&original, home.join("skills")).unwrap();
    assert!(prepare().is_err());
    assert_eq!(fs::read_link(home.join("skills")).unwrap(), original);
}

#[test]
fn migration_publishes_a_private_copy_and_preserves_the_source() {
    let state = tempfile::tempdir().unwrap();
    let src = state.path().join("isolated-homes/codex/sessions");
    fs::create_dir_all(&src).unwrap();
    let src = src.join("thread-123.jsonl");
    fs::write(&src, b"history").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&src, fs::Permissions::from_mode(0o644)).unwrap();
    }
    let hub = prepare_hub_home_from_for_threads(
        state.path(),
        Vendor::Codex,
        None,
        &["thread-123".into()],
    )
    .unwrap();
    let dst = hub.join("sessions/thread-123.jsonl");
    assert_eq!(fs::read(&src).unwrap(), b"history");
    assert_eq!(fs::read(&dst).unwrap(), b"history");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(dst.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(src.metadata().unwrap().permissions().mode() & 0o777, 0o644);
    }
}

fn attempt(state: &std::path::Path, n: u32) -> polyclave_proto::AttemptDto {
    let path = state.join(format!("worktrees/r123-a{n}"));
    fs::create_dir_all(&path).unwrap();
    polyclave_proto::AttemptDto {
        id: n as i64,
        run_id: "r123".into(),
        attempt_no: n,
        branch: format!("agent/r123/a{n}"),
        worktree_path: path.to_str().unwrap().into(),
        agent_thread_id: Some("54f31cb0-0889-4f35-8c6b-b4d1667e2582".into()),
        corrections: 0,
        status: polyclave_proto::AttemptStatus::Running,
        created_at: "now".into(),
        ended_at: None,
    }
}

#[test]
fn claude_resume_is_bound_to_the_prior_attempt_and_preserves_history() {
    use polyclave_adapters::sync_claude_session_for_worktree as sync;
    let root = tempfile::tempdir().unwrap();
    let state = polyclave_os::canonical_real_path(root.path())
        .unwrap()
        .join("App Support");
    fs::create_dir(&state).unwrap();
    let projects = prepare_isolated_home_from(&state, Vendor::Claude, None)
        .unwrap()
        .join("projects");
    let prior = attempt(&state, 1);
    let current = attempt(&state, 2);
    let filename = format!("{}.jsonl", prior.agent_thread_id.as_ref().unwrap());
    let project = |path: &str| {
        projects.join(
            path.chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
                .collect::<String>(),
        )
    };
    let old = project(&prior.worktree_path);
    let dst = project(&current.worktree_path).join(&filename);
    let unrelated = projects.join("unrelated");
    fs::create_dir_all(&unrelated).unwrap();
    fs::write(unrelated.join(&filename), b"other").unwrap();
    assert!(sync(&state, &current, Some(&prior)).is_err());
    assert!(!dst.exists());
    fs::create_dir_all(&old).unwrap();
    let src = old.join(&filename);
    fs::write(&src, b"history").unwrap();
    let mut wrong = prior.clone();
    wrong.run_id = "another".into();
    assert!(sync(&state, &current, Some(&wrong)).is_err());
    assert!(!dst.exists());
    #[cfg(unix)]
    {
        let alias = projects.join(prior.worktree_path.replace(['/', '.'], "-"));
        fs::create_dir(&alias).unwrap();
        fs::write(alias.join(&filename), b"ambiguous").unwrap();
        assert!(sync(&state, &current, Some(&prior)).is_err());
        assert!(!dst.exists());
        fs::rename(&alias, projects.join("other-legacy")).unwrap();
    }
    sync(&state, &current, Some(&prior)).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"history");
    fs::write(&dst, b"continued").unwrap();
    sync(&state, &current, Some(&prior)).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"continued");
    assert_eq!(fs::read(&src).unwrap(), b"history");
    assert_eq!(fs::read(unrelated.join(filename)).unwrap(), b"other");
}

#[cfg(unix)]
#[test]
fn linked_history_is_not_migrated_or_marked_complete() {
    use std::os::unix::fs::symlink;
    let state = tempfile::tempdir().unwrap();
    let src = state.path().join("isolated-homes/codex/sessions");
    fs::create_dir_all(&src).unwrap();
    let original = state.path().join("sentinel");
    fs::write(&original, b"untouched").unwrap();
    let alias = src.join("thread-456.jsonl");
    symlink(&original, &alias).unwrap();
    assert!(prepare_hub_home_from_for_threads(
        state.path(),
        Vendor::Codex,
        None,
        &["thread-456".into()]
    )
    .is_err());
    let dst = state.path().join("hub-homes/codex");
    assert!(!dst.join("sessions/thread-456.jsonl").exists());
    assert!(!dst.join(".migrated-from-isolated").exists());
    assert_eq!(fs::read(&original).unwrap(), b"untouched");
    assert_eq!(fs::read_link(alias).unwrap(), original);
}
