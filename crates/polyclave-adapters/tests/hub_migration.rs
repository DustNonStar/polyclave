use polyclave_adapters::{
    prepare_hub_home_from_for_threads, prepare_hub_home_without_migration_for_test,
};
use polyclave_proto::Vendor;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Barrier};
use std::time::Duration;

const MARKER: &str = ".migrated-from-isolated";

fn codex_state(root: &Path) -> (PathBuf, PathBuf) {
    let src = root.join("isolated-homes/codex/sessions");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("hub-a.jsonl"), b"first").unwrap();
    let dst = prepare_hub_home_without_migration_for_test(root, Vendor::Codex, None).unwrap();
    (src, dst)
}

fn migrate_codex(root: &Path) -> Result<PathBuf, polyclave_adapters::Error> {
    prepare_hub_home_from_for_threads(root, Vendor::Codex, None, &["hub-a".into()])
}

#[test]
fn concurrent_first_migrations_wait_for_the_same_home_only() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let (src, dst) = codex_state(first.path());
    codex_state(second.path());

    // Model a migrator in another process holding its own open file description.
    let owner = fs::File::create_new(dst.join(".migration.lock")).unwrap();
    owner.lock().unwrap();
    let barrier = Barrier::new(9);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut contenders = Vec::new();
        for _ in 0..8 {
            contenders.push(scope.spawn(|| {
                barrier.wait();
                let home = migrate_codex(first.path()).unwrap();
                assert!(home.join(MARKER).is_file());
                assert_eq!(
                    fs::read(home.join("sessions/hub-a.jsonl")).unwrap(),
                    b"first"
                );
            }));
        }
        barrier.wait();
        let other_vendor = first.path();
        let other_root = second.path();
        scope.spawn(move || {
            prepare_hub_home_from_for_threads(other_vendor, Vendor::Claude, None, &[]).unwrap();
            migrate_codex(other_root).unwrap();
            tx.send(()).unwrap();
        });
        let independent = rx.recv_timeout(Duration::from_secs(10));
        let published = dst.join(MARKER).exists();
        let copied = dst.join("sessions/hub-a.jsonl").exists();
        drop(owner);
        independent.expect("a different vendor and a different root must not block");
        assert!(!published && !copied, "another owner still holds this home");
        for contender in contenders {
            contender.join().unwrap();
        }
    });

    fs::write(src.join("late-hub-a.jsonl"), b"late").unwrap();
    assert_eq!(migrate_codex(first.path()).unwrap(), dst);
    assert!(!dst.join("sessions/late-hub-a.jsonl").exists());
}

#[test]
fn migration_failure_leaves_no_completion_and_can_be_retried() {
    let root = tempfile::tempdir().unwrap();
    let (_, dst) = codex_state(root.path());
    fs::write(dst.join("sessions"), b"conflict").unwrap();
    assert!(migrate_codex(root.path()).is_err());
    assert!(!dst.join(MARKER).exists());
    fs::rename(dst.join("sessions"), dst.join("preserved")).unwrap();
    migrate_codex(root.path()).unwrap();
    assert_eq!(fs::read(dst.join("preserved")).unwrap(), b"conflict");
    assert_eq!(
        fs::read(dst.join("sessions/hub-a.jsonl")).unwrap(),
        b"first"
    );
    assert!(dst.join(MARKER).is_file());
}

#[test]
fn a_malformed_marker_or_unusable_source_is_not_success() {
    let root = tempfile::tempdir().unwrap();
    let (src, dst) = codex_state(root.path());
    fs::create_dir(dst.join(MARKER)).unwrap();
    assert!(migrate_codex(root.path()).is_err());
    fs::rename(dst.join(MARKER), dst.join("preserved")).unwrap();
    fs::rename(&src, src.with_extension("saved")).unwrap();
    fs::write(&src, b"not a directory").unwrap();
    assert!(migrate_codex(root.path()).is_err());
    assert!(!dst.join(MARKER).exists());
}
