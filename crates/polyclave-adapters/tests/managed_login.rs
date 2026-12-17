use polyclave_adapters::{prepare_hub_home_from, prepare_isolated_home_from, Error};
use polyclave_proto::Vendor;
use std::fs;
use std::path::{Path, PathBuf};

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

const AGY_UNIFIED_SESSION: &str = "antigravity-unified-session";
const AGY_UNIFIED_TOKEN: &str = "antigravity-cli/antigravity-oauth-token-unified";
const AGY_LEGACY_TOKEN: &str = "antigravity-cli/antigravity-oauth-token";

type ProvisionFn = fn(&Path, Vendor, Option<&Path>) -> Result<PathBuf, Error>;

fn write_agy_unified_source(source: &Path) {
    fs::create_dir_all(source.join("antigravity-cli")).unwrap();
    // Dummy fixture content only: no real credential value is read or written.
    fs::write(source.join(AGY_UNIFIED_SESSION), b"fixture-session").unwrap();
    fs::write(source.join(AGY_UNIFIED_TOKEN), b"fixture-token-v1").unwrap();
}

fn agy_state(root: &Path) -> PathBuf {
    let state = root.join("state");
    fs::create_dir(&state).unwrap();
    state
}

fn replace_by_rename(dst: &Path, bytes: &[u8]) {
    let parent = dst.parent().unwrap();
    let temp = parent.join("managed-login-replacement.tmp");
    let _ = fs::remove_file(&temp);
    polyclave_os::write_private_file(&temp, bytes).unwrap();
    fs::rename(&temp, dst).unwrap();
}

fn assert_needs_relink(result: Result<PathBuf, Error>, context: &str) {
    match result {
        Err(Error::LoginNeedsRelink) => (),
        other => panic!("{context}: expected LoginNeedsRelink, got {other:?}"),
    }
}

#[cfg(unix)]
fn assert_symlink_to(path: &Path, target: &Path, context: &str) {
    let meta = fs::symlink_metadata(path).unwrap();
    assert!(meta.file_type().is_symlink(), "{context}");
    assert_eq!(fs::read_link(path).unwrap(), target, "{context}");
}

fn assert_regular_file(path: &Path, context: &str) {
    let meta = fs::symlink_metadata(path).unwrap();
    assert!(meta.is_file(), "{context}");
    assert!(!meta.file_type().is_symlink(), "{context}");
}

#[cfg(unix)]
fn source_identity(path: &Path) -> (u64, u64, Option<std::time::SystemTime>, u64) {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(path).unwrap();
    (meta.dev(), meta.ino(), meta.created().ok(), meta.len())
}

#[cfg(unix)]
fn try_chown(path: &Path, uid: u32) -> bool {
    for program in ["/usr/sbin/chown", "/bin/chown", "chown"] {
        let status = std::process::Command::new(program)
            .arg(uid.to_string())
            .arg(path)
            .status();
        if status.is_ok_and(|status| status.success()) {
            return true;
        }
    }
    false
}

#[cfg(unix)]
fn run_fake_agy_once(root: &Path, home: &Path) {
    use polyclave_os::{spawn_supervised, SpawnSpec};
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;

    let supervisor = root.join("fake-supervisor");
    fs::write(
        &supervisor,
        r#"#!/usr/bin/env python3
import ctypes, os, struct, subprocess, sys

assert sys.argv[1] == "--supervisor-exec", sys.argv
marker, worker, *worker_args = sys.argv[2:]
pid = os.getpid()
if sys.platform == "darwin":
    libc = ctypes.CDLL("libc.dylib")
    buf = ctypes.create_string_buffer(136)
    assert libc.proc_pidinfo(pid, 3, 0, buf, 136) == 136
    sec, usec = struct.unpack_from("<QQ", buf.raw, 120)
    started_at = f"{sec}.{usec:06d}"
else:
    with open(f"/proc/{pid}/stat", "r", encoding="utf-8") as fh:
        tail = fh.read().rsplit(")", 1)[1].split()
    started_at = tail[19]

sys.stdout.write(f"ready\t{started_at}\n")
sys.stdout.flush()

go_line = sys.stdin.buffer.readline()
if go_line != b"go\n":
    sys.exit(125)
length = int(sys.stdin.buffer.readline().strip())
prompt = sys.stdin.buffer.read(length)
with open(marker, "wb") as fh:
    fh.write(b"released\n")

proc = subprocess.run([worker, *worker_args], input=prompt)
sys.exit(proc.returncode)
"#,
    )
    .unwrap();
    fs::set_permissions(&supervisor, fs::Permissions::from_mode(0o700)).unwrap();

    let bin = root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let upstream = bin.join("agy-upstream");
    fs::write(
        &upstream,
        r#"#!/bin/sh
set -eu
/bin/cat >/dev/null
umask 077
home="${GEMINI_HOME:?}"
token="$home/antigravity-cli/antigravity-oauth-token-unified"
next="$home/antigravity-cli/.antigravity-oauth-token-unified.new"
printf 'fixture-refreshed-token' > "$next"
mv -f "$next" "$token"
printf 'fake-agy-ran\n'
"#,
    )
    .unwrap();
    fs::set_permissions(&upstream, fs::Permissions::from_mode(0o700)).unwrap();
    let wrapper = bin.join("agy");
    fs::write(
        &wrapper,
        "#!/bin/sh\nexec \"${0%/*}/agy-upstream\" \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();

    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    let path = match std::env::var_os("PATH") {
        Some(path) => path,
        None => std::ffi::OsString::from("/usr/bin:/bin:/usr/sbin:/sbin"),
    };
    let spec = SpawnSpec {
        supervisor,
        worker: wrapper,
        args: Vec::new(),
        cwd: work,
        env: vec![
            ("PATH".into(), path),
            ("GEMINI_HOME".into(), home.as_os_str().to_owned()),
            ("AGY_HOME".into(), home.as_os_str().to_owned()),
        ],
        released: root.join("run.released"),
    };
    let mut child = spawn_supervised(&spec).unwrap();
    let mut stdout = child.take_stdout().unwrap();
    let mut stderr = child.take_stderr().unwrap();
    child.go(b"fixture prompt").unwrap();
    let mut out = String::new();
    stdout.read_to_string(&mut out).unwrap();
    let mut err = String::new();
    stderr.read_to_string(&mut err).unwrap();
    let code = child.wait().unwrap();
    assert_eq!(code, 0, "fake agy failed: stdout={out:?} stderr={err:?}");
    assert!(out.contains("fake-agy-ran"), "{out:?}");
    assert!(err.is_empty(), "{err:?}");
}

#[cfg(unix)]
#[test]
fn agy_refresh_during_a_run_is_discarded_and_relinked_on_the_next_run() {
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let state = agy_state(&root);
        let source = root.join("user-agy");
        write_agy_unified_source(&source);
        let canonical_source = polyclave_os::canonical_real_path(&source).unwrap();
        let source_token = source.join(AGY_UNIFIED_TOKEN);
        let before_bytes = fs::read(&source_token).unwrap();
        let before_identity = source_identity(&source_token);
        let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
        let dst = home.join(AGY_UNIFIED_TOKEN);
        assert_symlink_to(&dst, &canonical_source.join(AGY_UNIFIED_TOKEN), bucket);

        run_fake_agy_once(&root, &home);
        assert_regular_file(&dst, bucket);

        let next = provision(&state, Vendor::Agy, Some(&source)).unwrap();
        assert_eq!(next, home, "{bucket}");
        assert_symlink_to(&dst, &canonical_source.join(AGY_UNIFIED_TOKEN), bucket);
        assert_eq!(fs::read(&source_token).unwrap(), before_bytes);
        assert_eq!(source_identity(&source_token), before_identity);
        assert_symlink_to(
            &home.join(AGY_UNIFIED_SESSION),
            &canonical_source.join(AGY_UNIFIED_SESSION),
            bucket,
        );

        run_fake_agy_once(&root, &home);
        provision(&state, Vendor::Agy, Some(&source)).unwrap();
        assert_symlink_to(&dst, &canonical_source.join(AGY_UNIFIED_TOKEN), bucket);
        assert_eq!(fs::read(&source_token).unwrap(), before_bytes);
        assert_eq!(source_identity(&source_token), before_identity);
    }
}

#[test]
fn agy_external_refresh_is_discarded_and_never_copied_to_the_source() {
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        for entry in [AGY_UNIFIED_SESSION, AGY_UNIFIED_TOKEN] {
            let dir = tempfile::tempdir().unwrap();
            let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
            let state = agy_state(&root);
            let source = root.join("user-agy");
            write_agy_unified_source(&source);
            #[cfg(unix)]
            let canonical_source = polyclave_os::canonical_real_path(&source).unwrap();
            let source_entry = source.join(entry);
            let before_bytes = fs::read(&source_entry).unwrap();
            #[cfg(unix)]
            let before_identity = source_identity(&source_entry);

            let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
            let dst = home.join(entry);
            replace_by_rename(&dst, b"fixture-external-replacement");
            assert_eq!(
                fs::symlink_metadata(&dst).unwrap().len(),
                b"fixture-external-replacement".len() as u64
            );

            let again = provision(&state, Vendor::Agy, Some(&source)).unwrap();
            let context = format!("{bucket} {entry}");
            assert_eq!(again, home, "{context}");
            #[cfg(unix)]
            {
                assert_symlink_to(&dst, &canonical_source.join(entry), &context);
                assert_eq!(source_identity(&source_entry), before_identity);
            }
            assert_eq!(fs::read(&source_entry).unwrap(), before_bytes);
            assert_eq!(fs::read(&dst).unwrap(), before_bytes, "{context}");
            let stable = provision(&state, Vendor::Agy, Some(&source)).unwrap();
            assert_eq!(stable, home, "{context}");
        }
    }
}

#[cfg(unix)]
#[test]
fn agy_refresh_refuses_a_swapped_symlink_and_keeps_it() {
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        for entry in [AGY_UNIFIED_SESSION, AGY_UNIFIED_TOKEN] {
            let dir = tempfile::tempdir().unwrap();
            let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
            let state = agy_state(&root);
            let source = root.join("user-agy");
            write_agy_unified_source(&source);
            let source_entry = source.join(entry);
            let before_bytes = fs::read(&source_entry).unwrap();
            let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
            let dst = home.join(entry);
            let elsewhere = root.join("elsewhere");
            fs::write(&elsewhere, b"fixture-elsewhere").unwrap();
            fs::remove_file(&dst).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &dst).unwrap();

            let result = provision(&state, Vendor::Agy, Some(&source));
            assert_needs_relink(result, &format!("{bucket} {entry}"));
            assert_eq!(fs::read_link(&dst).unwrap(), elsewhere);
            assert_eq!(fs::read(&elsewhere).unwrap(), b"fixture-elsewhere");
            assert_eq!(fs::read(&source_entry).unwrap(), before_bytes);
        }
    }
}

#[test]
fn agy_refresh_refuses_a_hard_linked_replacement_and_keeps_it() {
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let state = agy_state(&root);
        let source = root.join("user-agy");
        write_agy_unified_source(&source);
        let source_token = source.join(AGY_UNIFIED_TOKEN);
        let before_bytes = fs::read(&source_token).unwrap();
        let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
        let dst = home.join(AGY_UNIFIED_TOKEN);
        let other = root.join("hard-link-source");
        polyclave_os::write_private_file(&other, b"fixture-hard-link").unwrap();
        fs::remove_file(&dst).unwrap();
        fs::hard_link(&other, &dst).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(fs::symlink_metadata(&dst).unwrap().nlink(), 2);
        }

        let result = provision(&state, Vendor::Agy, Some(&source));
        assert_needs_relink(result, &format!("{bucket} hard link"));
        assert_regular_file(&dst, &format!("{bucket} hard link"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(fs::symlink_metadata(&dst).unwrap().nlink(), 2);
        }
        assert_eq!(fs::read(&source_token).unwrap(), before_bytes);
    }
}

#[test]
fn agy_refresh_refuses_a_swapped_destination_parent_and_keeps_the_file() {
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let state = agy_state(&root);
        let source = root.join("user-agy");
        write_agy_unified_source(&source);
        let source_token = source.join(AGY_UNIFIED_TOKEN);
        let before_bytes = fs::read(&source_token).unwrap();
        let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
        let parent = home.join("antigravity-cli");
        let saved = home.join("saved-parent");
        fs::rename(&parent, &saved).unwrap();
        polyclave_os::create_private_dir(&parent).unwrap();
        let dst = parent.join("antigravity-oauth-token-unified");
        polyclave_os::write_private_file(&dst, b"fixture-swapped-parent").unwrap();
        let before_len = fs::symlink_metadata(&dst).unwrap().len();

        let result = provision(&state, Vendor::Agy, Some(&source));
        assert_needs_relink(result, &format!("{bucket} swapped parent"));
        assert_regular_file(&dst, bucket);
        assert_eq!(
            fs::symlink_metadata(&dst).unwrap().len(),
            before_len,
            "{bucket}"
        );
        assert!(saved.join("antigravity-oauth-token-unified").exists());
        assert_eq!(fs::read(&source_token).unwrap(), before_bytes);
    }
}

#[test]
fn agy_non_refreshing_entry_turned_into_a_regular_file_is_refused() {
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let state = agy_state(&root);
        let source = root.join("user-agy");
        fs::create_dir_all(source.join("antigravity-cli")).unwrap();
        let source_token = source.join(AGY_LEGACY_TOKEN);
        fs::write(&source_token, b"fixture-legacy-token").unwrap();
        let before_bytes = fs::read(&source_token).unwrap();
        let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
        let dst = home.join(AGY_LEGACY_TOKEN);
        replace_by_rename(&dst, b"fixture-regular-replacement");
        let before_len = fs::symlink_metadata(&dst).unwrap().len();

        let result = provision(&state, Vendor::Agy, Some(&source));
        assert_needs_relink(result, &format!("{bucket} non-refreshing"));
        assert_regular_file(&dst, bucket);
        assert_eq!(
            fs::symlink_metadata(&dst).unwrap().len(),
            before_len,
            "{bucket}"
        );
        assert_eq!(fs::read(&source_token).unwrap(), before_bytes);
    }
}

#[cfg(unix)]
#[test]
fn agy_refresh_refuses_a_replacement_not_owned_by_current_user_when_chown_works() {
    use std::os::unix::fs::MetadataExt;
    for (provision, bucket) in [
        (prepare_isolated_home_from as ProvisionFn, "isolated-homes"),
        (prepare_hub_home_from as ProvisionFn, "hub-homes"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let state = agy_state(&root);
        let source = root.join("user-agy");
        write_agy_unified_source(&source);
        let source_token = source.join(AGY_UNIFIED_TOKEN);
        let before_bytes = fs::read(&source_token).unwrap();
        let home = provision(&state, Vendor::Agy, Some(&source)).unwrap();
        let dst = home.join(AGY_UNIFIED_TOKEN);
        replace_by_rename(&dst, b"fixture-not-owned");
        let owner = fs::symlink_metadata(&dst).unwrap().uid();
        let other = if owner == 0 { 1 } else { 0 };
        if !try_chown(&dst, other) {
            // Hosts without chown privileges cover the ownership gate in
            // managed_login::tests::discardable_refresh_requires_regular_single_link_owned_file.
            continue;
        }
        assert_eq!(fs::symlink_metadata(&dst).unwrap().uid(), other);
        let result = provision(&state, Vendor::Agy, Some(&source));
        assert_needs_relink(result, &format!("{bucket} not owned"));
        assert_eq!(fs::symlink_metadata(&dst).unwrap().uid(), other);
        assert_eq!(fs::read(&source_token).unwrap(), before_bytes);
    }
}
