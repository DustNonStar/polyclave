//! The build cache sweep and its ledger across real daemon restarts.

use polyclave_proto::ChangeTopic;
use polyclave_store::{
    maintenance::{MaintenanceJob, BUILD_CACHE_SWEEP},
    Changes, Store,
};
use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// Guards against a hang only; no step waits for this long when it passes.
const LIMIT: Duration = Duration::from_secs(60);

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(dir: &Path) -> Daemon {
    let mut daemon = Daemon(
        Command::new(env!("CARGO_BIN_EXE_polyclaved"))
            .env("POLYCLAVE_STATE_DIR", dir)
            .env("POLYCLAVE_CACHE_DIR", dir.join("cache"))
            .env("POLYCLAVE_PORT", "0")
            .env("HOME", dir)
            .env("USERPROFILE", dir)
            .env_remove("POLYCLAVE_PRINT_TOKEN")
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let stdout = daemon.0.stdout.take().unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = sender.send(result);
    });
    let line = receiver
        .recv_timeout(LIMIT)
        .expect("daemon startup timed out")
        .unwrap();
    assert!(line.starts_with("http://127.0.0.1:"), "{line}");
    daemon
}

/// Starts a daemon, waits for it to finish one pass, and ends it.
fn window(dir: &Path, store: &Store) -> MaintenanceJob {
    // Make the next pass due instead of waiting an interval.
    store
        .write(|db| {
            db.execute_batch("UPDATE maintenance_jobs SET due_at=0, finished_at=0")?;
            Ok(())
        })
        .unwrap();
    let _daemon = start(dir);
    let deadline = Instant::now() + LIMIT;
    loop {
        if let Some(job) = store.maintenance_job(BUILD_CACHE_SWEEP).unwrap() {
            if job.finished_at.is_some_and(|at| at > 0) {
                return job;
            }
        }
        assert!(Instant::now() < deadline, "the sweep did not finish");
        std::thread::yield_now();
    }
}

fn notices(store: &Store) -> Vec<String> {
    let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
        panic!("journal trimmed");
    };
    events
        .into_iter()
        .filter(|e| e.topic == ChangeTopic::Notification && e.entity_id == BUILD_CACHE_SWEEP)
        .map(|e| e.payload["status"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn windows_without_eligible_items_raise_no_notice() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("polyclave.sqlite")).unwrap();
    for _ in 0..2 {
        let job = window(dir.path(), &store);
        assert_eq!((job.eligible, job.effect), (Some(0), Some(0)));
        assert_eq!(job.ineffective, 0);
    }
    assert!(notices(&store).is_empty());
}

type Files = &'static [(&'static str, &'static [u8])];

/// Registers one exact-content cache for each of the finished Runs `ids`.
fn finished_caches(state: &Path, store: &Store, ids: std::ops::Range<usize>, files: Files) {
    let worktrees = state.join("worktrees");
    std::fs::create_dir_all(&worktrees).unwrap();
    let root = state.to_path_buf();
    store.write(move |db| {
        db.execute_batch("INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at) VALUES('p','Test','codex_cli','[]','now');
            INSERT OR IGNORE INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('hub','Hub','hub','/repo','p','default','now');
            INSERT OR IGNORE INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t','hub','/repo','Test','{}','explicit_user','active','now','now');")?;
        for n in ids {
            let id = format!("r{n:08}");
            let path = worktrees.join(format!("{id}-a1"));
            std::fs::create_dir_all(&path).unwrap();
            polyclave_core::worktree::create_build_cache(&root, &path, &path.join("target"), files).unwrap();
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES(?1,'Worker','worker','/repo','p','default','now')", [&id])?;
            db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES(?1,'t','hub',?1,?1,'/repo','codex','do','/mirror','main','base','failed','2001-01-01','2001-01-01')", [&id])?;
            db.execute("INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at) VALUES(?1,1,'agent/run/a1',?2,'completed','now')", [id.as_str(), path.to_str().unwrap()])?;
        }
        Ok(())
    }).unwrap();
}

#[test]
fn caches_without_a_file_raise_no_notice() {
    let dir = tempfile::tempdir().unwrap();
    let state = polyclave_os::canonical_real_path(dir.path()).unwrap();
    let store = Store::open(state.join("polyclave.sqlite")).unwrap();
    for n in 0..2 {
        finished_caches(&state, &store, n..n + 1, &[]);
        let job = window(&state, &store);
        assert_eq!((job.eligible, job.effect), (Some(0), Some(0)));
        assert_eq!(job.reason.as_deref(), Some("empty=1"));
    }
    assert!(notices(&store).is_empty());
}

/// Removal fails for real: the user-immutable flag, which only macOS lets an
/// ordinary user set.
#[cfg(target_os = "macos")]
mod removal_fails {
    use super::*;
    use std::path::PathBuf;

    const ITEMS: usize = 72;
    /// The files in the caches, wherever the sweep has moved them.
    const CACHE_FILES: [&str; 4] = ["-type", "f", "-name", "data"];
    /// The cache directories themselves, which then cannot be renamed.
    const CACHE_DIRS: [&str; 4] = ["-type", "d", "-name", "target"];

    /// Clears the flag again, also when an assertion fails.
    struct Immutable(PathBuf, [&'static str; 4]);
    impl Immutable {
        fn set(&self, flag: &str) {
            let status = Command::new("/usr/bin/find")
                .arg(&self.0)
                .args(self.1)
                .args(["-exec", "/usr/bin/chflags", flag, "{}", "+"])
                .status()
                .unwrap();
            assert!(status.success());
        }
    }
    impl Drop for Immutable {
        fn drop(&mut self) {
            self.set("nouchg");
        }
    }

    fn one_notice_until_removal_works(what: [&'static str; 4]) {
        let dir = tempfile::tempdir().unwrap();
        let state = polyclave_os::canonical_real_path(dir.path()).unwrap();
        let store = Store::open(state.join("polyclave.sqlite")).unwrap();
        finished_caches(&state, &store, 0..ITEMS, &[("data", b"cache")]);
        let locked = Immutable(state.clone(), what);
        locked.set("uchg");

        for passes in 1..=3 {
            let job = window(&state, &store);
            assert_eq!(
                (job.eligible, job.done, job.effect),
                (Some(ITEMS as u64), Some(0), Some(0))
            );
            assert_eq!(job.ineffective, passes);
            let expected: &[&str] = if passes < 2 { &[] } else { &["ineffective"] };
            assert_eq!(notices(&store), expected, "after pass {passes}");
        }

        drop(locked);
        let job = window(&state, &store);
        assert_eq!(job.done, Some(ITEMS as u64));
        assert_eq!(job.effect, Some(ITEMS as u64 * 5));
        assert_eq!(job.ineffective, 0);
        assert_eq!(notices(&store), ["ineffective", "recovered"]);
    }

    #[test]
    fn eligible_items_that_free_nothing_raise_one_notice_across_restarts() {
        one_notice_until_removal_works(CACHE_FILES);
    }

    #[test]
    fn items_that_cannot_be_claimed_raise_one_notice_across_restarts() {
        one_notice_until_removal_works(CACHE_DIRS);
    }
}
