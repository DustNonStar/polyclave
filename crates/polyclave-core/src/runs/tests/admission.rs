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
