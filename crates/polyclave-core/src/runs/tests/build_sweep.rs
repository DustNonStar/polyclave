use super::*;
use crate::worktree::prepare_attempt_build;
use polyclave_store::maintenance::{MaintenanceJob, MaintenanceResult, BUILD_CACHE_SWEEP};
use std::{
    fs,
    time::{Duration, SystemTime},
};

struct Fixture {
    _dir: tempfile::TempDir,
    state: PathBuf,
    store: Store,
    runs: RunManager,
}

fn fixture() -> Fixture {
    let (dir, store, runs) = test_manager();
    Fixture {
        state: canonical_real_path(dir.path()).unwrap(),
        _dir: dir,
        store,
        runs,
    }
}

fn sql(f: &Fixture, statement: &str) {
    let statement = statement.to_owned();
    f.store
        .write(move |db| {
            db.execute_batch(&statement)?;
            Ok(())
        })
        .unwrap();
}

impl Fixture {
    fn worktree(&self, id: &str) -> PathBuf {
        self.state.join("worktrees").join(format!("{id}-a1"))
    }

    fn root(&self, id: &str) -> PathBuf {
        self.state.join("attempt-build").join(format!("{id}-a1"))
    }

    fn prepare(&self, id: &str) -> std::io::Result<()> {
        prepare_attempt_build(&self.state, &self.worktree(id), id, 1, "boot")
    }

    /// A Run finished long ago, with a registered build directory and output.
    fn built(&self, id: &str) -> PathBuf {
        seed_run(&self.store, id, "done", None);
        sql(
            self,
            &format!("UPDATE runs SET updated_at='2001-01-01' WHERE id='{id}'"),
        );
        self.prepare(id).unwrap();
        let target = self.root(id).join("target");
        fs::write(target.join("artifact"), vec![7u8; 8192]).unwrap();
        target
    }

    fn sweep(&self) -> BuildDirSweep {
        self.sweep_at(SystemTime::now(), "boot")
    }

    fn sweep_at(&self, now: SystemTime, boot: &str) -> BuildDirSweep {
        self.runs
            .sweep_attempt_builds(now, boot, None, || {})
            .unwrap()
    }

    fn registry(&self, suffix: &str) -> Vec<PathBuf> {
        let mut found: Vec<_> = fs::read_dir(self.state.join("cache-owners"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(suffix))
            .collect();
        found.sort();
        found
    }
}

fn kept(sweep: &BuildDirSweep) -> Vec<(&str, usize)> {
    sweep.kept.iter().map(|(k, v)| (*k, *v)).collect()
}

#[test]
fn a_young_or_unfinished_run_and_a_possible_writer_keep_the_directory() {
    let f = fixture();
    let target = f.built("r1");
    for (change, restore) in [
        (
            "UPDATE runs SET updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now','-23 hours')",
            "UPDATE runs SET updated_at='2001-01-01'",
        ),
        (
            "UPDATE runs SET status='needs_review'",
            "UPDATE runs SET status='done'",
        ),
        (
            "UPDATE attempts SET status='prepared'",
            "UPDATE attempts SET status='failed'",
        ),
        (
            "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
             SELECT 'r1','r1',id,'start','running','prepared','h','boot','x','now' FROM attempts",
            "UPDATE turns SET status='interrupted',writer_check='excluded'",
        ),
        (
            "UPDATE turns SET writer_check='possible'",
            "UPDATE turns SET writer_check='excluded'",
        ),
    ] {
        sql(&f, change);
        let sweep = f.sweep();
        assert_eq!(kept(&sweep), [("in_use_or_recent", 1)], "{change}");
        assert_eq!((sweep.eligible, sweep.removed), (0, 0), "{change}");
        assert!(target.join("artifact").exists(), "{change}");
        sql(&f, restore);
    }

    let jobs = Mutex::new(crate::runner::Active::from([(
        "r1".to_owned(),
        Arc::new(AtomicBool::new(false)),
    )]));
    let live = f
        .runs
        .sweep_attempt_builds(SystemTime::now(), "boot", Some(&jobs), || {})
        .unwrap();
    assert_eq!(kept(&live), [("live", 1)]);
    let busy = f.runs.with_project_delete(|| Ok(f.sweep())).unwrap();
    assert_eq!(kept(&busy), [("busy", 1)]);
    assert!(target.join("artifact").exists());

    // Windows refuses a plain delete of a read-only file.
    let mut sealed = fs::metadata(target.join("artifact")).unwrap().permissions();
    sealed.set_readonly(true);
    fs::set_permissions(target.join("artifact"), sealed).unwrap();

    let sweep = f.sweep();
    assert_eq!((sweep.eligible, sweep.removed), (1, 1), "{sweep:?}");
    assert!(sweep.bytes >= 8192, "{sweep:?}");
    assert!(!f.root("r1").exists());
    assert!(f.registry(".json").is_empty());
    assert_eq!(f.sweep(), BuildDirSweep::default());
}

#[test]
fn a_replaced_directory_and_an_unknown_entry_are_kept() {
    let f = fixture();
    f.built("r1");
    f.built("r2");
    fs::rename(f.root("r1"), f.state.join("original")).unwrap();
    fs::create_dir(f.root("r1")).unwrap();
    fs::write(f.root("r1").join("only-copy"), "keep").unwrap();
    fs::write(f.root("r2").join("notes"), "keep").unwrap();
    let unregistered = f.state.join("attempt-build/unregistered");
    fs::create_dir(&unregistered).unwrap();
    fs::write(unregistered.join("only-copy"), "keep").unwrap();

    let sweep = f.sweep();
    assert_eq!(kept(&sweep), [("replaced", 1), ("unknown_entry", 1)]);
    assert_eq!((sweep.eligible, sweep.removed, sweep.bytes), (0, 0, 0));
    for path in [
        f.root("r1").join("only-copy"),
        f.root("r2").join("notes"),
        f.root("r2").join("target/artifact"),
        f.state.join("original/target/artifact"),
        unregistered.join("only-copy"),
    ] {
        assert!(path.exists(), "{}", path.display());
    }
}

#[test]
fn an_edited_receipt_is_kept_and_counted() {
    let f = fixture();
    let target = f.built("r1");
    let record = f.registry(".whole.json").remove(0);
    let text = fs::read_to_string(&record)
        .unwrap()
        .replace("\"r1\"", "\"r2\"");
    fs::write(&record, text).unwrap();
    assert_eq!(kept(&f.sweep()), [("invalid_receipt", 1)]);
    assert!(target.join("artifact").exists());
}

/// Cargo and build scripts leave read-only entries, and may leave links.
#[cfg(unix)]
#[test]
fn read_only_entries_are_removed_and_nothing_outside_is_touched() {
    use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
    let f = fixture();
    let target = f.built("r1");
    let outside = f.state.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("file"), vec![1u8; 1 << 16]).unwrap();
    let mode =
        |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    mode(&outside.join("file"), 0o400);
    mode(&outside, 0o500);

    let locked = target.join("locked/deeper");
    fs::create_dir_all(&locked).unwrap();
    fs::write(locked.join("sealed"), vec![2u8; 4096]).unwrap();
    fs::hard_link(locked.join("sealed"), target.join("second-name")).unwrap();
    fs::hard_link(outside.join("file"), target.join("shared")).unwrap();
    symlink(&outside, target.join("dir-link")).unwrap();
    symlink(outside.join("file"), target.join("file-link")).unwrap();
    mode(&locked.join("sealed"), 0o400);
    mode(&locked, 0o500);
    mode(&target.join("locked"), 0o000);

    // Allocated blocks of the two files whose last name is inside the tree. The
    // file also linked from outside frees nothing.
    let own = fs::metadata(target.join("artifact")).unwrap().blocks()
        + fs::metadata(target.join("second-name")).unwrap().blocks();
    let sweep = f.sweep();
    assert_eq!((sweep.removed, kept(&sweep)), (1, Vec::new()));
    assert!(
        sweep.bytes >= own * 512 && sweep.bytes < own * 512 + (1 << 16),
        "{sweep:?} {own}"
    );
    assert!(!f.root("r1").exists());
    assert_eq!(fs::read(outside.join("file")).unwrap().len(), 1 << 16);
    assert_eq!(fs::metadata(&outside).unwrap().mode() & 0o777, 0o500);
    assert_eq!(
        fs::metadata(outside.join("file")).unwrap().mode() & 0o777,
        0o400
    );
    mode(&outside, 0o700);
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_build_directory_is_kept() {
    let f = fixture();
    f.built("r1");
    fs::rename(f.root("r1"), f.state.join("original")).unwrap();
    std::os::unix::fs::symlink(f.state.join("original"), f.root("r1")).unwrap();
    assert_eq!(kept(&f.sweep()), [("replaced", 1)]);
    assert!(f.root("r1").is_symlink());
    assert!(f.state.join("original/target/artifact").exists());
}

#[test]
fn a_later_turn_during_and_after_a_removal_gets_a_fresh_directory() {
    let f = fixture();
    let target = f.built("r1");
    let sweep = f
        .runs
        .sweep_attempt_builds(SystemTime::now(), "boot", None, || {
            // Claimed and not yet deleted: the launch must not have to wait.
            f.prepare("r1").unwrap();
            fs::write(target.join("fresh"), "new").unwrap();
        })
        .unwrap();
    assert_eq!((sweep.eligible, sweep.removed), (1, 1), "{sweep:?}");
    assert!(target.join("fresh").exists());
    assert!(!target.join("artifact").exists());
    assert_eq!(f.registry(".whole.json").len(), 1);
    assert!(f.registry(".reclaim.json").is_empty());

    assert_eq!(f.sweep().removed, 1);
    f.prepare("r1").unwrap();
    assert!(target.is_dir());
}

/// Each state a stopped pass can leave behind, seen by a new daemon.
#[test]
fn a_restart_finishes_an_interrupted_removal() {
    // The receipt still has its live name in the first case only.
    for stopped in [
        "between_renames",
        "after_claim",
        "mid_deletion",
        "before_receipt",
    ] {
        let f = fixture();
        f.built("r1");
        let record = f.registry(".whole.json").remove(0);
        let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            f.runs
                .sweep_attempt_builds(SystemTime::now(), "boot", None, || panic!("stop"))
        }));
        assert!(interrupted.is_err());
        let claim = f.registry(".reclaim.json").remove(0);
        let quarantine = claim.with_extension("");
        match stopped {
            "between_renames" => fs::rename(&claim, &record).unwrap(),
            "mid_deletion" => fs::remove_file(quarantine.join("target/artifact")).unwrap(),
            "before_receipt" => fs::remove_dir_all(&quarantine).unwrap(),
            _ => {}
        }
        let runs = RunManager::new(
            f.store.clone(),
            Arc::new(MirrorManager::new(&f.state).unwrap()),
        );
        let sweep = runs
            .sweep_attempt_builds(SystemTime::now(), "boot", None, || {})
            .unwrap();
        assert_eq!((sweep.eligible, sweep.removed), (1, 1), "{stopped}");
        assert!(!quarantine.exists(), "{stopped}");
        assert!(f.registry(".json").is_empty(), "{stopped}");
        f.prepare("r1").unwrap();
    }
}

#[test]
fn a_launch_after_a_stop_between_the_renames_completes_the_claim() {
    let f = fixture();
    let target = f.built("r1");
    let record = f.registry(".whole.json").remove(0);
    let stop = || {
        let claim = f.registry(".reclaim.json").remove(0);
        fs::rename(claim, &record).unwrap();
        f.prepare("r1").unwrap();
    };
    let sweep = f
        .runs
        .sweep_attempt_builds(SystemTime::now(), "boot", None, stop)
        .unwrap();
    assert_eq!(sweep.removed, 1, "{sweep:?}");
    assert!(target.is_dir() && !target.join("artifact").exists());
    assert_eq!(f.registry(".json"), [record]);
}

/// A claimed directory that cannot be deleted is reported and blocks nothing.
#[test]
fn a_failed_removal_is_counted_and_does_not_block_a_launch() {
    let f = fixture();
    let target = f.built("r1");
    let sweep = f
        .runs
        .sweep_attempt_builds(SystemTime::now(), "boot", None, || {
            let quarantine = f.registry(".reclaim").remove(0);
            fs::rename(&quarantine, f.state.join("original")).unwrap();
            fs::write(&quarantine, "not the claimed directory").unwrap();
        })
        .unwrap();
    assert_eq!((sweep.eligible, sweep.removed), (1, 0), "{sweep:?}");
    assert_eq!(kept(&sweep), [("removal_failed", 1)]);
    assert!(f.state.join("original/target/artifact").exists());
    f.prepare("r1").unwrap();
    assert!(target.is_dir());
}

#[test]
fn a_deleted_run_is_reclaimed_only_after_another_boot() {
    let f = fixture();
    let target = f.built("r1");
    sql(&f, "DELETE FROM attempts; DELETE FROM runs");
    let later = SystemTime::now() + Duration::from_secs(25 * 3600);
    for (now, boot) in [
        (later, "boot"),
        (later, ""),
        (SystemTime::now(), "next-boot"),
    ] {
        assert_eq!(kept(&f.sweep_at(now, boot)), [("run_missing_unproven", 1)]);
        assert!(target.join("artifact").exists());
    }
    assert_eq!(f.sweep_at(later, "next-boot").removed, 1);
    assert!(!f.root("r1").exists());
}

#[test]
fn a_pass_that_cannot_run_is_an_error() {
    let f = fixture();
    let runner = crate::runner::TurnRunner::for_sweep_test(f.runs.clone(), f.state.clone());
    fs::create_dir_all(f.state.join("worktrees")).unwrap();
    let (worktrees, build_dirs) = runner.run_build_cache_sweep();
    assert!(worktrees.is_ok() && build_dirs.is_ok());
    fs::write(f.state.join("cache-owners"), "not a directory").unwrap();
    assert!(runner.run_build_cache_sweep().1.is_err());
}

#[test]
fn a_failed_exact_content_pass_does_not_stop_the_build_directory_pass() {
    let f = fixture();
    f.built("r1");
    let runner = crate::runner::TurnRunner::for_sweep_test(f.runs.clone(), f.state.clone());
    // Without the worktree directory the exact-content pass cannot run.
    fs::remove_dir(f.state.join("worktrees")).unwrap();
    let (worktrees, build_dirs) = runner.run_build_cache_sweep();
    assert!(worktrees.is_err(), "{worktrees:?}");
    assert_eq!(build_dirs.unwrap().removed, 1);
    assert!(!f.root("r1").exists());
}

#[test]
fn only_the_exact_receipt_names_of_the_host_are_trusted() {
    let f = fixture();
    let target = f.built("r1");
    // Unfinished, so only a second file can change the outcome.
    sql(&f, "UPDATE runs SET status='needs_review'");
    let record = f.registry(".whole.json").remove(0);
    let text = fs::read_to_string(&record).unwrap();
    let hash = record.file_name().unwrap().to_str().unwrap();
    let hash = hash.strip_suffix(".whole.json").unwrap();
    for name in [
        format!("{hash}.copy.whole.json"),
        format!("{hash}.copy.reclaim.json"),
        format!("{hash}.0000000000000000.reclaim.json"),
    ] {
        let copy = record.with_file_name(name);
        fs::write(&copy, &text).unwrap();
        assert_eq!(
            kept(&f.sweep()),
            [("in_use_or_recent", 1), ("invalid_receipt", 1)],
            "{}",
            copy.display()
        );
        assert!(copy.exists() && target.join("artifact").exists());
        fs::remove_file(copy).unwrap();
    }

    // An empty Run ID, with a name and a path that match it.
    let root = f.root("r1");
    let empty = root.with_file_name("-a1");
    let mut proof: serde_json::Value = serde_json::from_str(&text).unwrap();
    proof["run_id"] = "".into();
    proof["path"] = serde_json::to_value(&empty).unwrap();
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(empty.as_os_str().as_encoded_bytes());
    fs::write(
        record.with_file_name(format!("{hash:x}.whole.json")),
        proof.to_string(),
    )
    .unwrap();
    assert_eq!(
        kept(&f.sweep()),
        [("in_use_or_recent", 1), ("invalid_receipt", 1)]
    );
}

impl Fixture {
    /// A Run finished long ago whose worktree the exact-content pass accepts.
    fn finished_worktree(&self, id: &str) -> PathBuf {
        seed_run(&self.store, id, "done", None);
        let worktree = self.worktree(id);
        fs::create_dir_all(&worktree).unwrap();
        let (id, path) = (id.to_owned(), worktree.to_str().unwrap().to_owned());
        self.store
            .write(move |db| {
                db.execute("UPDATE runs SET updated_at='2001-01-01' WHERE id=?1", [&id])?;
                db.execute(
                    "UPDATE attempts SET worktree_path=?2 WHERE run_id=?1",
                    [&id, &path],
                )?;
                Ok(())
            })
            .unwrap();
        worktree
    }

    fn cache(&self, worktree: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let path = worktree.join(name);
        crate::worktree::create_build_cache(&self.state, worktree, &path, files).unwrap();
        path
    }

    fn production_pass(&self) -> MaintenanceResult {
        fs::create_dir_all(self.state.join("worktrees")).unwrap();
        let runner =
            crate::runner::TurnRunner::for_sweep_test(self.runs.clone(), self.state.clone());
        runner.sweep_build_caches().unwrap()
    }

    /// The counts the ledger gets from one production pass.
    fn ledger(&self) -> (u64, u64, Option<String>, bool) {
        let result = self.production_pass();
        (result.eligible, result.done, result.reason, result.partial)
    }
}

fn why(eligible: u64, done: u64, reason: &str) -> (u64, u64, Option<String>, bool) {
    let reason = (!reason.is_empty()).then(|| reason.to_owned());
    (eligible, done, reason, false)
}

#[test]
fn directories_without_a_file_are_removed_but_are_not_eligible_work() {
    let f = fixture();
    seed_run(&f.store, "r1", "done", None);
    sql(&f, "UPDATE runs SET updated_at='2001-01-01'");
    f.prepare("r1").unwrap();
    // A Worker that never compiled, also with directories and no file.
    fs::create_dir_all(f.root("r1").join("target/debug/deps")).unwrap();
    let worktree = f.finished_worktree("r2");
    let cache = f.cache(&worktree, "target", &[]);

    assert_eq!(f.ledger(), why(0, 0, "empty=2"));
    assert!(!f.root("r1").exists() && !cache.exists());
    assert!(f.registry(".json").is_empty());
}

#[test]
fn a_claim_stopped_between_its_renames_stays_eligible() {
    let f = fixture();
    f.built("r1");
    let record = f.registry(".whole.json").remove(0);
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        f.runs
            .sweep_attempt_builds(SystemTime::now(), "boot", None, || panic!("stop"))
    }));
    assert!(stopped.is_err());
    // The second rename did not happen, and keeps failing.
    let claim = f.registry(".reclaim.json").remove(0);
    fs::rename(&claim, &record).unwrap();
    fs::create_dir(&claim).unwrap();
    for _ in 0..2 {
        let sweep = f.sweep();
        assert_eq!((sweep.eligible, sweep.removed), (1, 0), "{sweep:?}");
    }
}

#[test]
fn a_stuck_directory_removed_by_hand_is_no_longer_eligible() {
    let f = fixture();
    f.built("r1");
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        f.runs
            .sweep_attempt_builds(SystemTime::now(), "boot", None, || panic!("stop"))
    }));
    assert!(stopped.is_err());
    fs::remove_dir_all(f.registry(".reclaim").remove(0)).unwrap();
    assert_eq!(f.ledger(), why(0, 0, ""));
    assert!(f.registry(".json").is_empty());
}

#[test]
fn one_failed_cache_among_several_is_counted() {
    let f = fixture();
    let worktree = f.finished_worktree("r1");
    f.cache(&worktree, "target", &[("data", b"one")]);
    f.cache(&worktree, "dist", &[("data", b"two")]);
    let record = f
        .registry(".json")
        .into_iter()
        .find(|p| fs::read_to_string(p).unwrap().contains("dist\""))
        .unwrap();
    // Something else stands where the quarantine belongs.
    fs::write(record.with_extension("quarantine"), "in the way").unwrap();
    assert_eq!(f.ledger(), why(2, 1, "cache_retained=1"));
    assert!(worktree.join("dist/data").exists());
}

/// Without write permission on the worktree, the rename into quarantine fails.
#[cfg(unix)]
#[test]
fn a_cache_that_cannot_be_claimed_is_counted() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let worktree = f.finished_worktree("r1");
    let cache = f.cache(&worktree, "target", &[("data", b"one")]);
    let mode = |mode| fs::set_permissions(&worktree, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    let found = f.ledger();
    mode(0o700);
    assert_eq!(found, why(1, 0, "cache_retained=1"));
    assert!(cache.join("data").exists());
}

#[test]
fn a_busy_scheduling_gate_makes_the_pass_partial() {
    let f = fixture();
    // Either pass alone reports it.
    f.finished_worktree("r1");
    let exact = f.runs.with_project_delete(|| Ok(f.ledger())).unwrap();
    assert!(exact.3, "{exact:?}");
    sql(&f, "DELETE FROM attempts; DELETE FROM runs");
    f.built("r2");
    let builds = f.runs.with_project_delete(|| Ok(f.ledger())).unwrap();
    assert!(builds.3, "{builds:?}");
    assert!(!f.ledger().3);
}

impl Fixture {
    /// One production pass while the scheduling gate is held, recorded in the
    /// maintenance ledger as the daemon does.
    fn recorded_busy_pass(&self) -> (MaintenanceResult, MaintenanceJob) {
        self.store
            .start_maintenance(BUILD_CACHE_SWEEP, "bytes", 0, 1)
            .unwrap();
        let result = self
            .runs
            .with_project_delete(|| Ok(self.production_pass()))
            .unwrap();
        self.store
            .finish_maintenance(BUILD_CACHE_SWEEP, 1, 2, Some(result.clone()))
            .unwrap();
        let job = self.store.maintenance_job(BUILD_CACHE_SWEEP).unwrap();
        (result, job.unwrap())
    }
}

#[test]
fn a_busy_item_does_not_hide_a_failed_removal() {
    let f = fixture();
    f.built("r1");
    // An earlier pass claimed r1, and its quarantine cannot be removed since.
    f.runs
        .sweep_attempt_builds(SystemTime::now(), "boot", None, || {
            let quarantine = f.registry(".reclaim").remove(0);
            fs::rename(&quarantine, f.state.join("original")).unwrap();
            fs::write(&quarantine, "not the claimed directory").unwrap();
        })
        .unwrap();
    // The held gate stops both passes from looking at these two.
    f.built("r2");
    f.finished_worktree("r3");

    for pass in 1..=2 {
        let (result, job) = f.recorded_busy_pass();
        assert_eq!(
            result,
            MaintenanceResult {
                eligible: 1,
                done: 0,
                effect: 0,
                reason: Some("busy=1,removal_failed=1".into()),
                partial: false,
            }
        );
        assert_eq!(job.ineffective, pass);
        assert_eq!(job.notice(), (pass == 2).then_some("ineffective"));
    }
    assert!(f.root("r2").join("target/artifact").exists());
}

#[test]
fn a_pass_with_only_busy_items_is_partial_and_not_counted() {
    let f = fixture();
    f.built("r1");
    f.finished_worktree("r2");
    for _ in 0..2 {
        let (result, job) = f.recorded_busy_pass();
        assert_eq!(
            result,
            MaintenanceResult {
                eligible: 0,
                done: 0,
                effect: 0,
                reason: Some("busy=1".into()),
                partial: true,
            }
        );
        assert_eq!((job.ineffective, job.notice()), (0, None));
    }
}
