use polyclave_adapters::{prepare_hub_home_from, prepare_isolated_home_from};
use polyclave_proto::Vendor;
use std::fs;

#[test]
fn unknown_and_manually_changed_copies_stop_automatic_use_without_removal() {
    for provision in [prepare_isolated_home_from, prepare_hub_home_from] {
        for registered in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("source");
            fs::create_dir(&source).unwrap();
            let original = source.join("auth.json");
            let prepare = || provision(root.path(), Vendor::Codex, Some(&source));
            if registered {
                fs::write(&original, b"fixture").unwrap();
            }
            let home = prepare().unwrap();
            let dst = home.join("auth.json");
            if registered {
                fs::remove_file(&dst).unwrap();
            }
            polyclave_os::write_private_file(&dst, b"manual").unwrap();
            fs::write(&original, b"rotated").unwrap();
            assert!(prepare().is_err());
            assert_eq!(fs::read(&dst).unwrap(), b"manual");
            assert_eq!(fs::read(&original).unwrap(), b"rotated");
            fs::remove_file(&original).unwrap();
            assert!(prepare().is_err());
            assert_eq!(fs::read(&dst).unwrap(), b"manual");
        }
    }
}

#[test]
fn unavailable_root_is_not_deletion_and_matching_removal_preserves_other_state() {
    let state = tempfile::tempdir().unwrap();
    let source = state.path().join("source");
    fs::create_dir(&source).unwrap();
    let login = source.join("auth.json");
    fs::write(&login, b"fixture-v1").unwrap();
    let prepare = || prepare_isolated_home_from(state.path(), Vendor::Codex, Some(&source));
    let home = prepare().unwrap();
    let dst = home.join("auth.json");
    let history = home.join("history");
    fs::write(&history, b"history").unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"fixture-v1");
    let offline = state.path().join("offline");
    fs::rename(&source, &offline).unwrap();
    assert!(prepare().is_err());
    assert!(dst.symlink_metadata().is_ok());
    fs::rename(&offline, &source).unwrap();
    fs::write(&login, b"fixture-v2").unwrap();
    assert_eq!(prepare().unwrap(), home);
    assert_eq!(fs::read(&dst).unwrap(), b"fixture-v2");
    fs::remove_file(&login).unwrap();
    assert_eq!(prepare().unwrap(), home);
    assert!(dst.symlink_metadata().is_err());
    assert_eq!(fs::read(history).unwrap(), b"history");
    fs::write(&login, b"fixture-v3").unwrap();
    assert_eq!(prepare().unwrap(), home);
    assert_eq!(fs::read(dst).unwrap(), b"fixture-v3");
}

#[test]
fn a_source_directory_swap_is_not_a_logout() {
    let state = tempfile::tempdir().unwrap();
    let source = state.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("auth.json"), b"fixture").unwrap();
    let prepare = || prepare_isolated_home_from(state.path(), Vendor::Codex, Some(&source));
    let dst = prepare().unwrap().join("auth.json");
    let original = state.path().join("original");
    fs::rename(&source, &original).unwrap();
    fs::create_dir(&source).unwrap();
    assert!(prepare().is_err());
    assert!(dst.symlink_metadata().is_ok());
    fs::rename(&source, state.path().join("other")).unwrap();
    fs::rename(&original, &source).unwrap();
    prepare().unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"fixture");
}

#[cfg(unix)]
#[test]
fn unreadable_file_and_wrong_link_do_not_clear_an_original() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let state = tempfile::tempdir().unwrap();
    let source = state.path().join("source");
    fs::create_dir(&source).unwrap();
    let login = source.join("auth.json");
    fs::write(&login, b"fixture").unwrap();
    let prepare = || prepare_hub_home_from(state.path(), Vendor::Codex, Some(&source));
    let dst = prepare().unwrap().join("auth.json");
    let link = fs::read_link(&dst).unwrap();
    fs::set_permissions(&login, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(prepare().is_err());
    assert_eq!(fs::read_link(&dst).unwrap(), link);
    fs::set_permissions(&login, fs::Permissions::from_mode(0o600)).unwrap();
    let sentinel = state.path().join("sentinel");
    fs::write(&sentinel, b"manual").unwrap();
    fs::rename(&dst, state.path().join("prior-link")).unwrap();
    symlink(&sentinel, &dst).unwrap();
    assert!(prepare().is_err());
    assert_eq!(fs::read_link(&dst).unwrap(), sentinel);
    assert_eq!(fs::read(login).unwrap(), b"fixture");
    assert_eq!(fs::read(sentinel).unwrap(), b"manual");
}

#[test]
fn concurrent_provisioning_publishes_one_reusable_login_record() {
    let state = tempfile::tempdir().unwrap();
    let source = state.path().join("user");
    fs::create_dir(&source).unwrap();
    let src = source.join("auth.json");
    fs::write(&src, b"fixture").unwrap();
    let gate = std::sync::Barrier::new(4);
    let prepare = || prepare_isolated_home_from(state.path(), Vendor::Codex, Some(&source));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                gate.wait();
                let home = prepare().unwrap();
                assert_eq!(fs::read(home.join("auth.json")).unwrap(), b"fixture");
            });
        }
    });
    fs::remove_file(&src).unwrap();
    let home = prepare().unwrap();
    assert!(home.join("auth.json").symlink_metadata().is_err());
}

#[test]
fn nested_login_parent_disappearing_differs_from_detaching_the_source() {
    let state = tempfile::tempdir().unwrap();
    let source = state.path().join("user");
    let other = state.path().join("new-source");
    let nested = source.join("antigravity-cli");
    let backup = source.join("offline");
    let key = "antigravity-cli/antigravity-oauth-token";
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(source.join(key), b"fixture").unwrap();
    let prepare =
        |root: &std::path::Path| prepare_isolated_home_from(state.path(), Vendor::Agy, Some(root));
    let dst = prepare(&source).unwrap().join(key);
    fs::rename(&nested, &backup).unwrap();
    assert!(prepare(&source).is_err());
    assert!(dst.symlink_metadata().is_ok());
    fs::rename(&backup, &nested).unwrap();
    prepare(&source).unwrap();
    assert_eq!(fs::read(&dst).unwrap(), b"fixture");
    prepare(&other).unwrap();
    assert!(dst.symlink_metadata().is_err());
    assert_eq!(fs::read(source.join(key)).unwrap(), b"fixture");
}

/// Builds the layout an install on the previous release left behind: a
/// private `<bucket>/codex` home whose `auth.json` is a plain symlink to the
/// user's login, with no provenance record yet.
#[cfg(unix)]
fn legacy_home(
    state: &std::path::Path,
    bucket: &str,
    target: &std::path::Path,
) -> std::path::PathBuf {
    for dir in [
        state.to_path_buf(),
        state.join(bucket),
        state.join(bucket).join("codex"),
    ] {
        if !dir.exists() {
            polyclave_os::create_private_dir(&dir).unwrap();
        }
    }
    let home = state.join(bucket).join("codex");
    std::os::unix::fs::symlink(target, home.join("auth.json")).unwrap();
    home
}

#[cfg(unix)]
#[test]
fn legacy_login_links_from_the_previous_release_are_adopted_and_foreign_links_are_not() {
    type Provision = fn(
        &std::path::Path,
        Vendor,
        Option<&std::path::Path>,
    ) -> Result<std::path::PathBuf, polyclave_adapters::Error>;
    for (provision, bucket) in [
        (prepare_isolated_home_from as Provision, "isolated-homes"),
        (prepare_hub_home_from as Provision, "hub-homes"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let root_path = polyclave_os::canonical_real_path(root.path()).unwrap();
        let state = root_path.join("state");
        let source = root_path.join("source");
        fs::create_dir(&source).unwrap();
        let real = source.join("auth.json");
        fs::write(&real, b"fixture").unwrap();
        let home = legacy_home(&state, bucket, &real);
        let dst = home.join("auth.json");
        assert_eq!(
            provision(&state, Vendor::Codex, Some(&source)).unwrap(),
            home,
            "{bucket}"
        );
        assert_eq!(fs::read(&dst).unwrap(), b"fixture");
        // Adopted and recorded: a second run is stable and rotations follow.
        assert_eq!(
            provision(&state, Vendor::Codex, Some(&source)).unwrap(),
            home
        );
        fs::write(&real, b"rotated").unwrap();
        assert_eq!(
            provision(&state, Vendor::Codex, Some(&source)).unwrap(),
            home
        );
        assert_eq!(fs::read(&dst).unwrap(), b"rotated");
        assert!(state.join("private-copies").read_dir().unwrap().count() > 0);

        // A link that points anywhere else is not ours to adopt.
        let root = tempfile::tempdir().unwrap();
        let root_path = polyclave_os::canonical_real_path(root.path()).unwrap();
        let state = root_path.join("state");
        let source = root_path.join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("auth.json"), b"fixture").unwrap();
        let elsewhere = root_path.join("elsewhere.json");
        fs::write(&elsewhere, b"other").unwrap();
        let home = legacy_home(&state, bucket, &elsewhere);
        let dst = home.join("auth.json");
        assert!(
            provision(&state, Vendor::Codex, Some(&source)).is_err(),
            "{bucket}"
        );
        assert_eq!(fs::read_link(&dst).unwrap(), elsewhere);
        assert_eq!(fs::read(&elsewhere).unwrap(), b"other");
    }
}

#[cfg(unix)]
#[test]
fn a_legacy_agy_login_in_an_open_nested_folder_is_adopted_and_the_folder_closed() {
    use std::os::unix::fs::PermissionsExt;
    type Provision = fn(
        &std::path::Path,
        Vendor,
        Option<&std::path::Path>,
    ) -> Result<std::path::PathBuf, polyclave_adapters::Error>;
    for (provision, bucket) in [
        (prepare_isolated_home_from as Provision, "isolated-homes"),
        (prepare_hub_home_from as Provision, "hub-homes"),
    ] {
        for (mode, adopted) in [(0o755, true), (0o775, false)] {
            let root = tempfile::tempdir().unwrap();
            let root_path = polyclave_os::canonical_real_path(root.path()).unwrap();
            let state = root_path.join("state");
            let source = root_path.join("source");
            fs::create_dir_all(source.join("antigravity-cli")).unwrap();
            let real = source.join("antigravity-cli/antigravity-oauth-token");
            fs::write(&real, b"fixture").unwrap();
            let home = state.join(bucket).join("agy");
            for dir in [state.clone(), state.join(bucket), home.clone()] {
                polyclave_os::create_private_dir(&dir).unwrap();
            }
            // The previous release left this folder at the default umask.
            let nested = home.join("antigravity-cli");
            fs::create_dir(&nested).unwrap();
            fs::set_permissions(&nested, fs::Permissions::from_mode(mode)).unwrap();
            let dst = nested.join("antigravity-oauth-token");
            std::os::unix::fs::symlink(&real, &dst).unwrap();
            let result = provision(&state, Vendor::Agy, Some(&source));
            let found = fs::symlink_metadata(&nested).unwrap().permissions().mode() & 0o777;
            if adopted {
                assert_eq!(result.unwrap(), home, "{bucket}");
                assert_eq!(fs::read(&dst).unwrap(), b"fixture");
                assert_eq!(found, 0o700, "{bucket}");
                fs::write(&real, b"rotated").unwrap();
                provision(&state, Vendor::Agy, Some(&source)).unwrap();
                assert_eq!(fs::read(&dst).unwrap(), b"rotated");
            } else {
                // Writable by others: never tightened or adopted.
                assert!(result.is_err(), "{bucket}");
                assert_eq!(found, mode, "{bucket}");
                assert_eq!(fs::read_link(&dst).unwrap(), real);
            }
        }
    }
}
