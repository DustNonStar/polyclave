use super::*;
use crate::runner::TurnRunner;
use std::sync::Barrier;

fn fixture(max_runs: u32) -> (tempfile::TempDir, RunManager, RunRequest) {
    let (dir, store, runs) = test_manager();
    let repo = init_git_repo(&dir.path().join("repo"));
    seed_hub_and_ticket(&store, repo.to_str().unwrap(), "t1", max_runs);
    std::fs::create_dir_all(dir.path().join("tmp")).unwrap();
    let request = RunRequest {
        hub_session_id: "hub".into(),
        request_id: "original".into(),
        vendor: Vendor::Codex,
        model: None,
        reasoning_effort: None,
        repo_cwd: repo,
        instructions: "preserve this draft".into(),
        base_branch: "main".into(),
        ticket_id: Some("t1".into()),
        review_only: false,
    };
    (dir, runs, request)
}

fn accept(runs: &RunManager, request: &RunRequest, key: &str) -> RunDto {
    let mut req = request.clone();
    req.request_id = key.into();
    let (run, new) = runs.accept_local_worker(req).unwrap();
    assert!(new);
    run
}

fn used(runs: &RunManager) -> u32 {
    runs.store
        .read(|db| {
            Ok(
                db.query_row("SELECT runs_used FROM tickets WHERE id='t1'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap()
}

fn finish_slot(runs: &RunManager, attempt: AttemptDto) {
    runs.store
        .write(move |db| {
            db.execute(
                "UPDATE attempts SET status='failed' WHERE id=?1",
                [attempt.id],
            )?;
            db.execute(
                "UPDATE runs SET status='failed' WHERE id=?1",
                [attempt.run_id],
            )?;
            Ok(())
        })
        .unwrap()
}

fn runner(dir: &tempfile::TempDir, runs: &RunManager) -> TurnRunner {
    TurnRunner::for_sweep_test(runs.clone(), dir.path().into())
        .with_free_space_probe(|_| Ok(u64::MAX))
}

#[test]
fn reactivation_cap_preserves_chat_progress_and_existing_slots() {
    let (dir, runs, request) = fixture(2);
    let old = accept(&runs, &request, "original");
    let next = accept(&runs, &request, "next");
    runs.set_local_run_cap(1).unwrap();
    // Lowering the limit does not block already reserved work.
    let work = runs.begin(&old.id, TurnMode::Start).unwrap();
    let (rid, sid, aid) = (
        old.id.clone(),
        old.worker_session_id.clone(),
        work.attempt.id,
    );
    runs.store
        .write(move |db| {
            db.execute(
                "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,writer_check,started_at,ended_at)
                 VALUES(?1,?2,?3,'start','completed','authorized','h1','b1','tok-1','exit','excluded','now','now')",
                rusqlite::params![sid, rid, aid],
            )?;
            Ok(())
        })
        .unwrap();
    for mode in [TurnMode::Correction, TurnMode::WorkerChat] {
        assert_eq!(
            runs.begin(&old.id, mode).unwrap().attempt.id,
            work.attempt.id
        );
    }
    let id = old.id.clone();
    runs.store.write(move |db| {
        db.execute("UPDATE attempts SET status='interrupted',report_text='partial' WHERE run_id=?1", [&id])?;
        db.execute("UPDATE runs SET status='needs_review',detail='progress',observed_sha='evidence' WHERE id=?1", [&id])?;
        Ok(())
    }).unwrap();
    let snapshot = runs.get(&old.id).unwrap();
    let saved = runs
        .store
        .read(|db| current_attempt(db, &snapshot))
        .unwrap();
    let runner = runner(&dir, &runs);
    let err = runner
        .schedule(&old.id, TurnMode::WorkerChat, "continue".into())
        .unwrap_err();
    assert!(is_local_run_cap_error(&err));
    assert_eq!(
        runs.accept_local_worker(request).unwrap(),
        (snapshot.clone(), false)
    );
    assert_eq!(
        runs.store
            .read(|db| current_attempt(db, &snapshot))
            .unwrap(),
        saved
    );
    assert_eq!(
        runs.store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT report_text FROM attempts WHERE id=?1",
                    [work.attempt.id],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .unwrap(),
        "partial"
    );
    let next = runs.begin(&next.id, TurnMode::Start).unwrap();
    finish_slot(&runs, next.attempt);
    assert_eq!(
        runs.begin(&old.id, TurnMode::WorkerChat)
            .unwrap()
            .attempt
            .id,
        work.attempt.id
    );
    assert_eq!(runs.active_local_runs().unwrap(), 1);
    assert_eq!(used(&runs), 2);
}

#[test]
fn reactivation_cap_racing_retries_share_one_slot_across_managers() {
    let (_dir, runs, request) = fixture(2);
    let a = accept(&runs, &request, "first");
    let b = accept(&runs, &request, "second");
    runs.store
        .write(|db| {
            db.execute(
                "UPDATE runs SET status='interrupted',detail='prior progress'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    runs.set_local_run_cap(1).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let jobs = [a.id, b.id].map(|id| {
        // Separate admission gates: the writer transaction is the arbiter.
        let mgr = RunManager::new(runs.store.clone(), runs.git.clone());
        let barrier = barrier.clone();
        std::thread::spawn(move || {
            let before = mgr.get(&id).unwrap();
            barrier.wait();
            (before, mgr.begin(&id, TurnMode::Retry))
        })
    });
    let mut winner = None;
    let mut loser = None;
    for job in jobs {
        let (before, result) = job.join().unwrap();
        match result {
            Ok(work) => assert!(winner.replace(work.attempt).is_none()),
            Err(e) => {
                assert!(is_local_run_cap_error(&e));
                assert_eq!(runs.get(&before.id).unwrap(), before);
                loser = Some(before.id);
            }
        }
    }
    assert_eq!(runs.active_local_runs().unwrap(), 1);
    finish_slot(&runs, winner.unwrap());
    let resumed = runs.begin(&loser.unwrap(), TurnMode::Retry).unwrap();
    assert_eq!(resumed.attempt.attempt_no, 1);
    assert_eq!(used(&runs), 2);
}

#[test]
fn reactivation_cap_refuses_verified_revision_before_mutating_evidence() {
    let (dir, runs, request) = fixture(2);
    let prior = accept(&runs, &request, "original");
    let work = runs.begin(&prior.id, TurnMode::Start).unwrap();
    let id = prior.id.clone();
    runs.store.write(move |db| {
        db.execute("UPDATE attempts SET status='completed' WHERE id=?1", [work.attempt.id])?;
        db.execute("INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
            VALUES(?1,?2,?3,'start','completed','authorized','host','boot','fixture','now')",
            params![prior.worker_session_id,id,work.attempt.id])?;
        db.execute("INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
            VALUES(?1,?2,?3,1,json_object('sha',?4),'now')",
            params![id,work.attempt.id,db.last_insert_rowid(),prior.base_sha])?;
        db.execute("UPDATE runs SET status='done',result_sha=base_sha,result_source='agent',accepted_attempt_id=?2 WHERE id=?1",
            params![id,work.attempt.id])?;
        Ok(())
    }).unwrap();
    let verified = runs.get(&prior.id).unwrap();
    runs.set_local_run_cap(1).unwrap();
    accept(&runs, &request, "other");
    let err = runner(&dir, &runs)
        .schedule_revision(&prior.id, "revise".into())
        .unwrap_err();
    assert!(is_local_run_cap_error(&err));
    assert_eq!(runs.get(&prior.id).unwrap(), verified);
    assert_eq!(
        runs.r1_verified_sha(&verified).unwrap(),
        verified.result_sha
    );
    assert_eq!(used(&runs), 2);
}

#[test]
fn reactivation_cap_mesh_uses_only_its_node_limit() {
    let (_dir, runs, request) = fixture(3);
    let mesh = accept(&runs, &request, "mesh");
    let mesh2 = accept(&runs, &request, "mesh2");
    runs.store.write(|db| {
        db.execute("INSERT INTO mesh_nodes(id,name,endpoint,os_family,status,created_at,max_concurrent_runs)
            VALUES('node','Test','unused','test','online','now',1)", [])?;
        db.execute("INSERT INTO mesh_admissions(run_id,node_id,created_at) SELECT id,'node','now' FROM runs", [])?;
        db.execute("UPDATE runs SET status='interrupted'", [])?;
        Ok(())
    }).unwrap();
    runs.set_local_run_cap(1).unwrap();
    accept(&runs, &request, "local");
    runs.begin(&mesh.id, TurnMode::Retry).unwrap();
    assert!(matches!(
        runs.begin(&mesh2.id, TurnMode::Retry),
        Err(Error::ConcurrencyLimit(1))
    ));
    assert_eq!(runs.active_local_runs().unwrap(), 1);
    assert_eq!(runs.store.mesh_node_limit("node").unwrap().active_runs, 1);
}

#[test]
fn post_admission_disk_failure_is_idempotent_and_retry_must_reacquire_budget() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (dir, runs, request) = fixture(1);
    runs.set_local_run_cap(1).unwrap();
    runs.set_min_free_bytes(100).unwrap();
    let full = Arc::new(AtomicBool::new(false));
    let probe = full.clone();
    let host = runner(&dir, &runs)
        .with_free_space_probe(move |_| Ok(if probe.load(Ordering::SeqCst) { 0 } else { 101 }));
    host.check_new_dispatch(&request).unwrap();
    let run = accept(&runs, &request, "original");
    full.store(true, Ordering::SeqCst);
    let fail_start = |id: &str| {
        let err = host
            .schedule(id, TurnMode::Start, request.instructions.clone())
            .unwrap_err();
        assert!(err.to_string().contains("free bytes"));
    };
    fail_start(&run.id);
    let interrupted = runs.get(&run.id).unwrap();
    assert_eq!(interrupted.status, RunStatus::Interrupted);
    assert_eq!(interrupted.current_attempt, 0);
    assert_eq!(interrupted.instructions, request.instructions);
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    assert_eq!(used(&runs), 0);
    host.check_new_dispatch(&request).unwrap();
    assert_eq!(
        runs.accept_local_worker(request.clone()).unwrap(),
        (interrupted.clone(), false)
    );
    // Another request can use the returned reservation. Repeating the failed
    // schedule must not credit it a second time or consume a new Attempt.
    runs.set_local_run_cap(2).unwrap();
    let other = accept(&runs, &request, "other");
    fail_start(&run.id);
    assert_eq!(used(&runs), 1);
    for mode in [TurnMode::Start, TurnMode::Retry] {
        assert!(matches!(
            runs.begin(&run.id, mode),
            Err(Error::BudgetExceededError)
        ));
    }
    assert_eq!(runs.get(&run.id).unwrap(), interrupted);
    fail_start(&other.id);
    let work = runs.begin(&run.id, TurnMode::Retry).unwrap();
    // A delayed Start error cannot unwind a newly claimed generation.
    fail_start(&run.id);
    assert_eq!(runs.get(&run.id).unwrap(), work.run);
    assert_eq!(used(&runs), 1);
    assert_eq!(runs.active_local_runs().unwrap(), 1);
}

#[test]
fn post_admission_turn_insert_fault_interrupts_the_same_attempt_once() {
    let (dir, runs, request) = fixture(1);
    let run = accept(&runs, &request, "original");
    runs.store
        .write(|db| {
            db.execute_batch(
                "CREATE TRIGGER inject_turn_failure BEFORE INSERT ON turns
            BEGIN SELECT RAISE(ABORT, 'injected turn failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let host = runner(&dir, &runs);
    let thread = host
        .schedule(&run.id, TurnMode::Start, run.instructions.clone())
        .unwrap();
    assert!(thread.join().unwrap().is_err());
    let stopped = runs.get(&run.id).unwrap();
    assert_eq!(stopped.status, RunStatus::Interrupted);
    assert_eq!(stopped.current_attempt, 1);
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    let old = runs
        .store
        .read(|db| current_attempt(db, &stopped))
        .unwrap()
        .unwrap();
    assert!(!runs.attempt_has_turn(old.id).unwrap());
    assert_eq!(old.status, polyclave_proto::AttemptStatus::Superseded);
    assert_eq!(used(&runs), 0);
    assert_eq!(runs.accept_local_worker(request).unwrap(), (stopped, false));
    assert_eq!(host.recover().unwrap(), 0);
    let fresh = runs.begin(&run.id, TurnMode::Retry).unwrap();
    assert_eq!(fresh.attempt.attempt_no, 2);
    assert_eq!(used(&runs), 1);
}

#[test]
fn post_admission_rollback_leaves_recoverable_evidence_when_compensation_write_fails() {
    let (dir, runs, request) = fixture(1);
    let run = accept(&runs, &request, "original");
    runs.store
        .write(|db| {
            db.execute_batch(
                "CREATE TRIGGER inject_credit_failure BEFORE UPDATE OF runs_used ON tickets
            BEGIN SELECT RAISE(ABORT, 'injected reservation failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let low = runner(&dir, &runs).with_free_space_probe(|_| Ok(0));
    assert!(low
        .schedule(&run.id, TurnMode::Start, String::new())
        .is_err());
    assert_eq!(runs.get(&run.id).unwrap(), run);
    assert_eq!(used(&runs), 1);
    runs.store
        .write(|db| {
            db.execute_batch("DROP TRIGGER inject_credit_failure;")?;
            Ok(())
        })
        .unwrap();
    drop(low);
    drop(runs);
    let store = Store::open(dir.path().join("db")).unwrap();
    let reopened = RunManager::new(store, Arc::new(MirrorManager::new(dir.path()).unwrap()));
    let host = runner(&dir, &reopened);
    for _ in 0..2 {
        assert_eq!(host.recover().unwrap(), 0);
        assert_eq!(reopened.active_local_runs().unwrap(), 0);
        assert_eq!(used(&reopened), 0);
    }
    let (same, new) = reopened.accept_local_worker(request).unwrap();
    assert!(!new);
    assert_eq!(same.id, run.id);
    assert_eq!(same.current_attempt, 0);
    assert_eq!(same.status, RunStatus::Interrupted);
    reopened.begin(&same.id, TurnMode::Retry).unwrap();
    assert_eq!(used(&reopened), 1);
}

fn crashed_turn(runs: &RunManager, work: RunWork) -> i64 {
    runs.store.write(move |db| {
        db.execute("INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
            VALUES(?1,?2,?3,'start','running','authorized','old','prior-boot',?4,'now')",
            params![work.run.worker_session_id,work.run.id,work.attempt.id,format!("fixture-{}",work.attempt.id)])?;
        Ok(db.last_insert_rowid())
    }).unwrap()
}

#[test]
fn post_admission_recovery_distinguishes_never_started_from_released_and_prior_execution() {
    let (dir, runs, request) = fixture(1);
    let run = accept(&runs, &request, "original");
    let host = runner(&dir, &runs);
    crashed_turn(&runs, runs.begin(&run.id, TurnMode::Start).unwrap());
    assert_eq!(host.recover().unwrap(), 1);
    assert_eq!(used(&runs), 0);
    let second = runs.begin(&run.id, TurnMode::Retry).unwrap();
    assert_eq!(used(&runs), 1);
    let turn = crashed_turn(&runs, second);
    std::fs::write(host.marker(turn), b"fixture").unwrap();
    assert_eq!(host.recover().unwrap(), 1);
    let evidence = runs
        .store
        .read(|db| {
            Ok(
                db.query_row("SELECT end_reason FROM turns WHERE id=?1", [turn], |r| {
                    r.get::<_, String>(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(evidence, "host_lost");
    assert_eq!(used(&runs), 1);
    // Failure of a later attempt does not undo a released earlier turn.
    let third = runs.begin(&run.id, TurnMode::Retry).unwrap();
    runs.interrupt_unstarted_attempt(third.attempt).unwrap();
    assert_eq!(used(&runs), 1);
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    let (same, new) = runs.accept_local_worker(request).unwrap();
    assert!(!new);
    assert_eq!(same.current_attempt, 3);
}

#[test]
fn post_admission_workspace_failure_releases_without_reusing_attempt_files() {
    let (dir, runs, request) = fixture(1);
    let run = accept(&runs, &request, "original");
    let reserved = dir
        .path()
        .join("staging")
        .join(format!("{}-a1.git", run.id));
    std::fs::create_dir_all(&reserved).unwrap();
    let err = runner(&dir, &runs)
        .schedule(&run.id, TurnMode::Start, String::new())
        .unwrap_err();
    assert!(matches!(
        err,
        Error::Invalid("cannot prepare isolated Attempt")
    ));
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    assert_eq!(used(&runs), 0);
    let retry = runs.begin(&run.id, TurnMode::Retry).unwrap();
    assert_eq!(retry.attempt.attempt_no, 2);
    assert_ne!(retry.workspace.staging, reserved);
    assert_eq!(used(&runs), 1);
}

#[test]
fn post_admission_launch_refusal_releases_but_lost_settlement_keeps_release_proof() {
    // Missing isolation fails closed before any executable is invoked.
    for lost_write in [false, true] {
        let (dir, runs, mut request) = fixture(1);
        request.vendor = Vendor::Claude;
        let run = accept(&runs, &request, "original");
        let host = runner(&dir, &runs);
        if lost_write {
            // Simulate evidence of a release followed by a storage outage.
            std::fs::write(host.marker(1), b"fixture").unwrap();
            runs.store
                .write(|db| {
                    db.execute_batch(
                        "CREATE TRIGGER inject_settle_failure BEFORE UPDATE OF status ON turns
                    BEGIN SELECT RAISE(ABORT, 'injected settlement failure'); END;",
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        let result = host
            .schedule(&run.id, TurnMode::Start, run.instructions)
            .unwrap()
            .join()
            .unwrap();
        if !lost_write {
            assert_eq!(result.unwrap().status, RunStatus::Interrupted);
            assert_eq!(used(&runs), 0);
        } else {
            assert!(result.is_err());
            assert!(host.marker(1).exists());
            assert_eq!(used(&runs), 1);
            runs.store
                .write(|db| {
                    db.execute_batch(
                        "DROP TRIGGER inject_settle_failure;
                    UPDATE turns SET host_instance_id='old',boot_epoch='prior-boot';",
                    )?;
                    Ok(())
                })
                .unwrap();
            assert_eq!(host.recover().unwrap(), 1);
            assert!(!host.marker(1).exists());
            assert_eq!(used(&runs), 1);
        }
        assert_eq!(runs.active_local_runs().unwrap(), 0);
    }
}

#[test]
fn post_admission_failed_credit_during_never_started_settlement_is_recoverable() {
    let (dir, runs, mut request) = fixture(1);
    request.vendor = Vendor::Claude;
    let run = accept(&runs, &request, "original");
    let host = runner(&dir, &runs);
    runs.store
        .write(|db| {
            db.execute_batch(
                "CREATE TRIGGER inject_return_failure BEFORE UPDATE OF runs_used ON tickets
            BEGIN SELECT RAISE(ABORT, 'injected return failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    let result = host
        .schedule(&run.id, TurnMode::Start, run.instructions)
        .unwrap()
        .join()
        .unwrap();
    assert!(result.is_err());
    assert_eq!(used(&runs), 1);
    runs.store
        .write(|db| {
            db.execute_batch(
                "DROP TRIGGER inject_return_failure;
            UPDATE turns SET host_instance_id='old',boot_epoch='prior-boot';",
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(host.recover().unwrap(), 1);
    assert_eq!(host.recover().unwrap(), 0);
    assert_eq!(runs.get(&run.id).unwrap().status, RunStatus::Interrupted);
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    assert_eq!(used(&runs), 0);
}

#[test]
fn post_admission_correction_insert_failure_releases_slot_not_previous_execution() {
    let (dir, runs, request) = fixture(1);
    let run = accept(&runs, &request, "original");
    let work = runs.begin(&run.id, TurnMode::Start).unwrap();
    let turn = crashed_turn(&runs, work.clone());
    runs.store.write(move |db| {
        db.execute("UPDATE turns SET status='completed',end_reason='exit',writer_check='excluded' WHERE id=?1",[turn])?;
        db.execute("UPDATE attempts SET status='running',corrections=1 WHERE id=?1",[work.attempt.id])?;
        db.execute_batch("CREATE TRIGGER deny_correction BEFORE INSERT ON turns
            BEGIN SELECT RAISE(ABORT, 'injected correction failure'); END;")?;
        Ok(())
    }).unwrap();
    let result = runner(&dir, &runs)
        .schedule(&run.id, TurnMode::Correction, String::new())
        .unwrap()
        .join()
        .unwrap();
    assert!(result.is_err());
    assert_eq!(runs.active_local_runs().unwrap(), 0);
    let saved = runs
        .store
        .read(|db| load_attempt(db, work.attempt.id))
        .unwrap();
    assert_eq!(saved.status, polyclave_proto::AttemptStatus::Interrupted);
    assert_eq!(saved.corrections, 1);
    assert_eq!(used(&runs), 1);
}
