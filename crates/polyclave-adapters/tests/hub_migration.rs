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

fn claude_fixture(root: &Path) -> (PathBuf, PathBuf, String, String) {
    let state = root.join("Application Support/Polyclave +雪.📁");
    let projects = state.join("isolated-homes/claude/projects");
    fs::create_dir_all(&projects).unwrap();
    let state = polyclave_os::canonical_real_path(&state).unwrap();
    let cwd = state.join("hub-read-only");
    let scalar: String = cwd
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // Cover both observed scalar-style naming and the UTF-16 spelling
    // without assuming a particular vendor version for either.
    let prefix = scalar
        .strip_suffix("-Application-Support-Polyclave------hub-read-only")
        .unwrap();
    let utf16 = format!("{prefix}-Application-Support-Polyclave-------hub-read-only");
    (state, projects, scalar, utf16)
}

fn migrate_claude(state: &Path) -> Result<PathBuf, polyclave_adapters::Error> {
    prepare_hub_home_from_for_threads(state, Vendor::Claude, None, &[])
}

fn transcript(project: &Path, cwd: &Path) -> Vec<u8> {
    fs::create_dir_all(project).unwrap();
    let data = serde_json::json!({"type": "user", "cwd": cwd, "message": "test"}).to_string();
    fs::write(project.join("session.jsonl"), &data).unwrap();
    data.into_bytes()
}

#[test]
fn claude_unicode_keys_preserve_the_single_observed_encoding() {
    for wide in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (state, projects, scalar, utf16) = claude_fixture(root.path());
        let key = if wide { utf16 } else { scalar };
        let source = projects.join(&key);
        let data = transcript(&source, &state.join("hub-read-only"));
        let home = migrate_claude(&state).unwrap();
        let dst = home.join("projects").join(&key).join("session.jsonl");
        assert_eq!(fs::read(&dst).unwrap(), data);
        assert_eq!(fs::read(source.join("session.jsonl")).unwrap(), data);
        assert!(home.join(MARKER).is_file());
        fs::write(&dst, b"newer").unwrap();
        migrate_claude(&state).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"newer");
    }
}

#[cfg(unix)]
#[test]
fn claude_legacy_separator_only_key_keeps_spaces_and_special_characters() {
    let root = tempfile::tempdir().unwrap();
    let (state, projects, current, _) = claude_fixture(root.path());
    let cwd = state.join("hub-read-only");
    let legacy = cwd.to_str().unwrap().replace(['/', '.'], "-");
    let data = transcript(&projects.join(legacy), &cwd);
    let home = migrate_claude(&state).unwrap();
    assert_eq!(
        fs::read(home.join("projects").join(current).join("session.jsonl")).unwrap(),
        data
    );
}

#[test]
fn claude_duplicate_sources_are_not_merged_or_chosen_by_directory_order() {
    let root = tempfile::tempdir().unwrap();
    let (state, projects, scalar, utf16) = claude_fixture(root.path());
    let cwd = state.join("hub-read-only");
    let source = projects.join(&scalar);
    let data = transcript(&source, &cwd);
    let rival = projects.join(&utf16);
    fs::create_dir_all(&rival).unwrap();
    fs::write(rival.join("session.jsonl"), br#"{"message":"other"}"#).unwrap();
    assert!(migrate_claude(&state).is_err());
    let home = state.join("hub-homes/claude");
    assert!(!home.join(MARKER).exists());
    assert!(!home.join("projects").exists());
    assert_eq!(fs::read(source.join("session.jsonl")).unwrap(), data);
    fs::rename(rival, root.path().join("preserved")).unwrap();
    migrate_claude(&state).unwrap();
    assert!(home.join(MARKER).is_file());
}

#[test]
fn claude_lossy_key_with_conflicting_cwd_stays_unmigrated() {
    let root = tempfile::tempdir().unwrap();
    let (state, projects, scalar, _) = claude_fixture(root.path());
    let source = projects.join(scalar);
    let mut data = transcript(&source, &state.join("hub-read-only"));
    let other = state.join("hub.read.only");
    data.push(b'\n');
    data.extend(serde_json::json!({"cwd":other}).to_string().bytes());
    fs::write(source.join("session.jsonl"), &data).unwrap();
    assert!(migrate_claude(&state).is_err());
    assert!(!state.join("hub-homes/claude/projects").exists());
    assert!(!state.join("hub-homes/claude").join(MARKER).exists());
    assert_eq!(fs::read(source.join("session.jsonl")).unwrap(), data);
}

#[test]
fn claude_extra_leading_dashes_do_not_prove_a_project_match() {
    let root = tempfile::tempdir().unwrap();
    let (state, projects, scalar, _) = claude_fixture(root.path());
    let alias = projects.join(format!("--------{scalar}"));
    fs::create_dir_all(&alias).unwrap();
    fs::write(alias.join("other.jsonl"), br#"{"type":"user"}"#).unwrap();
    let home = migrate_claude(&state).unwrap();
    assert!(!home.join("projects").exists());
    assert!(home.join(MARKER).is_file());
}
