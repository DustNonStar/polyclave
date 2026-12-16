use super::*;
use crate::runner::{RunnerConfig, TurnRunner};
use polyclave_adapters::WorkerIsolation;
use polyclave_proto::Vendor;
use std::{
    ffi::OsString,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

const LIMIT: Duration = Duration::from_secs(10);

/// Stop at the sandbox boundary before any private home, credentials, or
/// executable can be used. A second arrival would be a late launch attempt.
struct CommandBarrier {
    entered: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl WorkerIsolation for CommandBarrier {
    fn verified_command(
        &self,
        _: &Path,
        _: &[OsString],
        _: &[PathBuf],
    ) -> std::result::Result<(PathBuf, Vec<OsString>), polyclave_adapters::Error> {
        self.entered.send(()).unwrap();
        self.release.lock().unwrap().recv_timeout(LIMIT).unwrap();
        Err(polyclave_adapters::Error::Invalid)
    }
}

fn admit(dir: &Path, runs: &RunManager, name: &str) -> RunDto {
    let repo = init_git_repo(&dir.join(name));
    let hub = format!("hub-{name}");
    let sid = hub.clone();
    let path = path_text(&repo).unwrap();
    runs.store.write(move |db| {
        db.execute("INSERT OR IGNORE INTO provider_profiles(id,display_name,kind,models_json,created_at)
            VALUES('p','Test','codex_cli','[]','now')", [])?;
        db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
            VALUES(?1,'Hub','hub',?2,'p','fixture','now')", params![sid,path])?;
        Ok(())
    }).unwrap();
    runs.accept(RunRequest {
        hub_session_id: hub,
        request_id: name.into(),
        vendor: Vendor::Claude,
        model: None,
        reasoning_effort: None,
        repo_cwd: repo,
        instructions: "fixture".into(),
        base_branch: "main".into(),
        ticket_id: None,
        review_only: false,
    })
    .unwrap()
    .0
}

#[test]
fn slow_git_cannot_block_another_cancel_or_release_a_cancelled_worker() {
    let (dir, store, runs) = test_manager();
    let a = admit(dir.path(), &runs, "a");
    let b = admit(dir.path(), &runs, "b");
    let (entered, command) = mpsc::channel();
    let (release_b, release) = mpsc::channel();
    let mut runner = TurnRunner::new(
        runs.clone(),
        dir.path(),
        "fixture".into(),
        RunnerConfig {
            supervisor: dir.path().join("never-run"),
            mcp_url: "http://127.0.0.1:1/mcp".into(),
            codex: "unused".into(),
            claude: std::env::current_exe().unwrap(),
            worker_isolation: Some(Arc::new(CommandBarrier {
                entered,
                release: Mutex::new(release),
            })),
        },
        |_, _| {},
    )
    .unwrap()
    .with_free_space_probe(|_| Ok(u64::MAX));

    // A refused revision must not strand a reservation on the same Run.
    assert!(matches!(
        runner.schedule_revision(&a.id, String::new()),
        Err(Error::ConflictError)
    ));
    assert!(runner.wait_idle(Duration::ZERO));
    let b_job = runner.schedule(&b.id, TurnMode::Start, "b".into()).unwrap();
    command.recv_timeout(LIMIT).unwrap();

    // Pause A inside the actual Git preparation under the repository lock.
    let (entered, in_git) = mpsc::channel();
    let (release_a, release) = mpsc::channel();
    let release = Mutex::new(release);
    let once = AtomicBool::new(false);
    runner.runs.git = Arc::new(runs.git.with_git_output(move |mut command| {
        if command.get_args().any(|arg| arg == "init") && !once.swap(true, Ordering::AcqRel) {
            entered.send(()).unwrap();
            release.lock().unwrap().recv_timeout(LIMIT).unwrap();
        }
        Ok(command.output()?)
    }));
    let start = runner.clone();
    let id = a.id.clone();
    let a_job = std::thread::spawn(move || start.schedule(&id, TurnMode::Start, "a".into()));
    in_git.recv_timeout(LIMIT).unwrap();
    let (sent, stopped) = mpsc::channel();
    let stop = runner.clone();
    let (aid, bid) = (a.id.clone(), b.id.clone());
    let control = std::thread::spawn(move || {
        stop.cancel(&bid).unwrap();
        assert!(matches!(
            stop.schedule(&aid, TurnMode::Start, "duplicate".into()),
            Err(Error::BusyError)
        ));
        stop.cancel(&aid).unwrap();
        assert!(!stop.wait_idle(Duration::ZERO));
        sent.send(()).unwrap();
    });
    // Release both barriers even on regression; the deadline only detects
    // deadlock. It is not used to decide whether either Run is prepared.
    let before_release = stopped.recv_timeout(Duration::from_secs(4));
    let revoked = store.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE run_id=?1 AND status='running' AND mcp_revoked=1)",
            [&b.id], |r| r.get::<_, bool>(0)
        )?)
    });
    release_a.send(()).unwrap();
    release_b.send(()).unwrap();
    control.join().unwrap();
    before_release.expect("cancellation blocked behind another project's Git");
    assert!(
        revoked.unwrap(),
        "B's authority was still live during A's Git"
    );
    let a_result = a_job.join().unwrap().unwrap().join().unwrap().unwrap();
    assert_eq!(a_result.status, RunStatus::Interrupted);
    b_job.join().unwrap().unwrap();
    assert!(runner.wait_idle(Duration::ZERO));
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    assert!(command.try_recv().is_err(), "A entered the launch path");
    assert!(matches!(runner.cancel(&a.id), Err(Error::ConflictError)));
    let never_released = store.read(|db| Ok(db.query_row(
        "SELECT COUNT(*) FROM turns WHERE run_id=?1 AND phase='prepared' AND end_reason='never_started'
         AND mcp_revoked=1 AND os_proc_id IS NULL", [&a.id], |r| r.get::<_,u32>(0)
    )?)).unwrap();
    assert_eq!(never_released, 1);
    assert_eq!(a_result.current_attempt, 1);
}

#[test]
fn superseded_attempt_cannot_be_resurrected_at_launch() {
    let (dir, store, runs) = test_manager();
    let run = admit(dir.path(), &runs, "stale");
    let runner = TurnRunner::for_sweep_test(runs, dir.path().to_owned())
        .with_free_space_probe(|_| Ok(u64::MAX));
    store.write(|db| {
        db.execute_batch(
            "CREATE TRIGGER supersede_after_reservation AFTER UPDATE OF current_attempt ON runs
             BEGIN UPDATE attempts SET status='superseded' WHERE run_id=NEW.id AND attempt_no=NEW.current_attempt;
             END;"
        )?;
        Ok(())
    }).unwrap();
    let job = runner
        .schedule(&run.id, TurnMode::Start, String::new())
        .unwrap();
    assert!(matches!(job.join().unwrap(), Err(Error::ConflictError)));
    assert!(runner.wait_idle(Duration::ZERO));
    store.read(|db| {
        let state: (String,u32) = db.query_row(
            "SELECT status,(SELECT COUNT(*) FROM turns WHERE attempt_id=a.id) FROM attempts a WHERE run_id=?1",
            [&run.id], |r| Ok((r.get(0)?,r.get(1)?))
        )?;
        assert_eq!(state, ("superseded".into(),0));
        Ok(())
    }).unwrap();
}
