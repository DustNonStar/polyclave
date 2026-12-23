use super::*;
use crate::worktree::prepare_attempt_build;
use polyclave_store::maintenance::DISK_LIMIT;
use std::{fs, time::SystemTime};

const MIB: u64 = 1 << 20;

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

impl Fixture {
    fn sql(&self, statement: &str) {
        let statement = statement.to_owned();
        self.store
            .write(move |db| {
                db.execute_batch(&statement)?;
                Ok(())
            })
            .unwrap();
    }

    /// A Run that finished `minutes` ago with 1 MiB of build output.
    fn built(&self, id: &str, minutes: u32) -> PathBuf {
        seed_run(&self.store, id, "done", None);
        self.sql(&format!(
            "UPDATE runs SET updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now','-{minutes} minutes') WHERE id='{id}'"
        ));
        let worktree = self.state.join("worktrees").join(format!("{id}-a1"));
        prepare_attempt_build(&self.state, &worktree, id, 1, "boot").unwrap();
        let artifact = self
            .state
            .join("attempt-build")
            .join(format!("{id}-a1/target/artifact"));
        fs::write(&artifact, vec![7u8; MIB as usize]).unwrap();
        artifact
    }

    fn pass(&self) -> BuildDirSweep {
        self.runs
            .enforce_disk_limit(SystemTime::now(), "boot", None, || {})
            .unwrap()
    }

    /// A pass that runs `act` before its `nth` read of the limit after the
    /// walk: 0 is the read right after it, 1 the one before the first removal.
    fn pass_with(&self, nth: usize, act: impl Fn()) -> BuildDirSweep {
        let reads = std::cell::Cell::new(0);
        self.runs
            .enforce_disk_limit(SystemTime::now(), "boot", None, || {
                if reads.replace(reads.get() + 1) == nth {
                    act();
                }
            })
            .unwrap()
    }

    fn total(&self) -> u64 {
        self.runs.disk_limit().unwrap().usage.unwrap().total_bytes
    }

    fn stored(&self) -> crate::runs::DiskUsage {
        let mut usage = self.runs.disk_limit().unwrap().usage.unwrap();
        // Not the time of the walk.
        usage.measured_at = 0;
        usage
    }

    /// What a new walk stores. It raises the limit so far that nothing is
    /// removed.
    fn fresh(&self) -> crate::runs::DiskUsage {
        self.runs.set_disk_limit(Some(1 << 50)).unwrap();
        self.pass();
        self.stored()
    }

    fn check(&self) -> Result<()> {
        self.runs.check_disk_limit(SystemTime::now())
    }

    fn refusal(&self) -> String {
        match self.check() {
            Err(Error::Refused(why)) => why,
            other => panic!("not refused: {other:?}"),
        }
    }
}

#[test]
fn without_a_limit_nothing_is_measured_removed_or_refused() {
    let f = fixture();
    let artifact = f.built("r1", 60);
    assert_eq!(f.pass(), BuildDirSweep::default());
    f.check().unwrap();
    assert!(f.runs.disk_limit().unwrap().usage.is_none());

    f.runs.set_disk_limit(Some(1)).unwrap();
    f.runs.set_disk_limit(None).unwrap();
    assert_eq!(f.pass(), BuildDirSweep::default());
    f.check().unwrap();
    assert!(artifact.exists());
    for nonsense in [0, u64::MAX] {
        assert!(matches!(
            f.runs.set_disk_limit(Some(nonsense)),
            Err(Error::Invalid(why)) if why.contains("disk_limit_bytes")
        ));
    }
}

#[test]
fn the_oldest_build_directories_go_first_and_only_down_to_90_percent() {
    let f = fixture();
    // Younger than the 24 hours of the hourly sweep.
    let middle = f.built("r1", 120);
    let youngest = f.built("r2", 60);
    let oldest = f.built("r3", 180);
    f.runs.set_disk_limit(Some(1 << 50)).unwrap();
    f.pass();
    let before = f.total();
    // 90 % of the limit is 1.5 MiB under the total: one directory is too little.
    let limit = (before - 3 * MIB / 2) * 100 / 90;
    f.runs.set_disk_limit(Some(limit)).unwrap();
    f.refusal();

    let sweep = f.pass();
    assert_eq!((sweep.eligible, sweep.removed), (2, 2), "{sweep:?}");
    assert!(!oldest.exists() && !middle.exists());
    assert!(youngest.exists());
    assert!(f.total() <= limit / 100 * 90 + 100, "{} {limit}", f.total());
    f.check().unwrap();
}

#[test]
fn only_protected_data_is_refused_until_the_limit_is_raised() {
    let f = fixture();
    let unsettled = f.built("r1", 3000);
    f.sql("UPDATE runs SET status='needs_review' WHERE id='r1'");
    let writer = f.built("r2", 3000);
    f.sql(
        "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,writer_check)
         SELECT 'r2','r2',id,'start','interrupted','prepared','h','boot','x','now','possible' FROM attempts WHERE run_id='r2'",
    );
    let live = f.built("r3", 3000);
    f.runs.set_disk_limit(Some(1)).unwrap();
    let jobs = Mutex::new(crate::runner::Active::from([(
        "r3".to_owned(),
        Arc::new(AtomicBool::new(false)),
    )]));
    let sweep = f
        .runs
        .enforce_disk_limit(SystemTime::now(), "boot", Some(&jobs), || {})
        .unwrap();
    // Nothing is eligible, so the maintenance ledger raises no notice.
    assert_eq!((sweep.eligible, sweep.removed), (0, 0), "{sweep:?}");
    assert!(unsettled.exists() && writer.exists() && live.exists());
    let why = f.refusal();
    let total = f.total();
    for part in [
        format!("used {total} bytes at 2"),
        "over the limit of 1 bytes".into(),
        "need approval".into(),
        "build directories".into(),
    ] {
        assert!(why.contains(&part), "{why}");
    }

    f.runs.set_disk_limit(Some(total)).unwrap();
    f.check().unwrap();
}

#[test]
fn a_refusal_makes_the_disk_pass_due_at_once() {
    let f = fixture();
    f.built("r1", 60);
    f.sql("UPDATE runs SET status='needs_review'");
    f.runs.set_disk_limit(Some(1)).unwrap();
    f.pass();
    f.store
        .start_maintenance(DISK_LIMIT, "bytes", 1_000, 1_300)
        .unwrap();
    f.store
        .finish_maintenance(DISK_LIMIT, 1_000, 4_600, None)
        .unwrap();
    f.refusal();
    let row = f.store.maintenance_job(DISK_LIMIT).unwrap().unwrap();
    assert_eq!(row.due_at, 0);
}

#[cfg(unix)]
#[test]
fn a_failed_measurement_is_unknown_and_an_old_one_refuses_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let locked = f.state.join("worktrees/r9-a1/locked");
    fs::create_dir_all(&locked).unwrap();
    let mode = |mode| fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
    let fails = || {
        f.runs
            .enforce_disk_limit(SystemTime::now(), "boot", None, || {})
            .is_err()
    };

    f.runs.set_disk_limit(Some(1)).unwrap();
    mode(0o000);
    assert!(fails());
    let limit = f.runs.disk_limit().unwrap();
    assert_eq!(limit.usage, None);
    assert!(limit.failure.unwrap().contains("worktrees"));
    f.check().unwrap();

    mode(0o700);
    fs::write(locked.join("file"), "content").unwrap();
    f.pass();
    let known = f.total();
    mode(0o000);
    assert!(fails());
    assert_eq!(f.total(), known);
    assert!(f.refusal().contains("latest measurement failed"));
    f.runs
        .check_disk_limit(SystemTime::now() + std::time::Duration::from_secs(25 * 3600))
        .unwrap();
    mode(0o700);
}

#[cfg(unix)]
#[test]
fn a_hard_link_counts_once_and_a_link_is_not_followed() {
    let f = fixture();
    let worktree = f.state.join("worktrees/r1-a1");
    let shared = f.state.join("cache/cargo-target/repo");
    let outside = f.state.join("outside");
    for dir in [&worktree, &shared, &outside] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(worktree.join("file"), vec![1u8; MIB as usize]).unwrap();
    fs::hard_link(worktree.join("file"), shared.join("file")).unwrap();
    fs::write(outside.join("big"), vec![1u8; 4 * MIB as usize]).unwrap();
    std::os::unix::fs::symlink(&outside, worktree.join("link")).unwrap();

    f.runs.set_disk_limit(Some(1 << 50)).unwrap();
    f.pass();
    let usage = f.runs.disk_limit().unwrap().usage.unwrap();
    assert!((MIB..2 * MIB).contains(&usage.total_bytes), "{usage:?}");
    // No host marked this worktree.
    assert_eq!(usage.needs_approval_bytes, usage.worktrees_bytes);
    assert!(usage.needs_approval_bytes >= MIB, "{usage:?}");
}

#[test]
fn a_limit_cleared_or_raised_during_the_pass_stops_the_removals() {
    for raised in [None, Some(1 << 50)] {
        // After the walk, before the first removal, before the second.
        for (nth, removed) in [(0, 0), (1, 0), (2, 1)] {
            let f = fixture();
            let older = f.built("r1", 120);
            let newer = f.built("r2", 60);
            f.runs.set_disk_limit(Some(1)).unwrap();
            let sweep = f.pass_with(nth, || f.runs.set_disk_limit(raised).unwrap());
            assert_eq!(sweep.removed, removed, "{raised:?} {nth} {sweep:?}");
            assert_eq!(older.exists(), removed == 0, "{raised:?} {nth}");
            assert!(newer.exists(), "{raised:?} {nth}");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_limit_cleared_after_the_first_removal_causes_no_second_walk() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let older = f.built("r1", 120);
    let newer = f.built("r2", 60);
    let locked = f.state.join("worktrees/r9-a1/locked");
    f.runs.set_disk_limit(Some(1)).unwrap();
    // A second walk would fail at this folder, and `pass_with` with it.
    let sweep = f.pass_with(2, || {
        fs::create_dir_all(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        f.runs.set_disk_limit(None).unwrap();
    });
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(sweep.removed, 1, "{sweep:?}");
    assert!(!older.exists() && newer.exists());
}

#[test]
fn a_raised_limit_that_is_still_exceeded_is_followed_until_it_is_met() {
    let f = fixture();
    let older = f.built("r1", 120);
    let newer = f.built("r2", 60);
    f.runs.set_disk_limit(Some(1 << 50)).unwrap();
    f.pass();
    // One directory is enough for this limit, but not for 90 % of it.
    let raised = f.total() - MIB / 2;
    f.runs.set_disk_limit(Some(1)).unwrap();
    let sweep = f.pass_with(2, || f.runs.set_disk_limit(Some(raised)).unwrap());
    assert_eq!(sweep.removed, 1, "{sweep:?}");
    assert!(!older.exists() && newer.exists());
    f.check().unwrap();
}

#[test]
fn what_was_built_after_the_walk_is_not_taken_from_the_total() {
    let f = fixture();
    let artifact = f.built("r1", 60);
    let worktree = f.state.join("worktrees/r9-a1");
    fs::create_dir_all(&worktree).unwrap();
    fs::write(worktree.join("file"), vec![1u8; 2 * MIB as usize]).unwrap();
    f.runs.set_disk_limit(Some(1)).unwrap();
    let sweep = f.pass_with(0, || {
        fs::write(artifact.with_file_name("late"), vec![1u8; 4 * MIB as usize]).unwrap();
    });
    assert!(sweep.bytes >= 5 * MIB, "{sweep:?}");
    let usage = f.stored();
    assert_eq!(usage.attempt_build_bytes, 0, "{usage:?}");
    assert!(usage.worktrees_bytes >= 2 * MIB, "{usage:?}");
    assert_eq!(
        usage.total_bytes,
        usage.worktrees_bytes + usage.cache_owners_bytes + usage.shared_cache_bytes,
        "{usage:?}"
    );
    assert_eq!(usage, f.fresh());
}

#[test]
fn growth_after_the_walk_does_not_hide_what_another_directory_holds() {
    let f = fixture();
    let older = f.built("r1", 120);
    let newer = f.built("r2", 60);
    f.runs.set_disk_limit(Some(1 << 50)).unwrap();
    f.pass();
    // By the walk, both directories have to go to meet this limit.
    let limit = f.total() - 3 * MIB / 2;
    f.runs.set_disk_limit(Some(limit)).unwrap();
    let sweep = f.pass_with(0, || {
        fs::write(older.with_file_name("late"), vec![1u8; 4 * MIB as usize]).unwrap();
    });
    // What the older one freed seemed enough, so the newer one is still there.
    assert_eq!(sweep.removed, 1, "{sweep:?}");
    assert!(!older.exists() && newer.exists());
    let usage = f.stored();
    f.refusal();
    assert!(usage.total_bytes > limit, "{limit} {usage:?}");
    assert_eq!(usage, f.fresh());
}

#[test]
fn a_build_directory_without_files_is_removed_and_not_counted() {
    let f = fixture();
    fs::remove_file(f.built("r1", 60)).unwrap();
    f.runs.set_disk_limit(Some(1)).unwrap();
    let sweep = f.pass();
    assert_eq!((sweep.eligible, sweep.removed), (0, 0), "{sweep:?}");
    assert!(!f.state.join("attempt-build/r1-a1").exists());
    let hourly = f
        .runs
        .sweep_attempt_builds(SystemTime::now(), "boot", None, || {})
        .unwrap();
    assert_eq!(hourly, BuildDirSweep::default());
}
