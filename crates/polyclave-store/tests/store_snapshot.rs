//! Ledger-only recovery fixtures. A SQLite image is NOT a backup of a Run's
//! Git objects, worktree or vendor state, and never authorizes their cleanup.
use polyclave_proto::{ChangeTopic, PrGateStatus};
use polyclave_store::{Changes, Error, Store};
use rusqlite::Connection;
use std::{path::Path, sync::mpsc};

fn seed(store: &Store, legacy_gate: bool) {
    store.write(move |db| {
        if legacy_gate {
            // Synthetic mixed-version restore: the parent still has the earlier
            // status CHECK while the independent fix-commit ledger already exists.
            let schema: String = db.query_row(
                "SELECT sql FROM sqlite_master WHERE name='pr_gates'", [], |r| r.get(0),
            )?;
            let old = schema.replace("'awaiting_checks',", "");
            assert_ne!(old, schema);
            db.execute_batch("DROP TABLE pr_gates")?; // Empty fixture only.
            db.execute_batch(&old)?;
        }
        db.execute_batch(
            "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','Test','codex_cli','[]','old');
             INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('h','Hub','hub','repo','p','test','old'),('w','Worker','worker','repo','p','test','old');
             INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                 VALUES('t','h','repo','Test','{}','explicit_user','active','old','old');
             INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                 mirror_remote,base_branch,base_sha,status,current_attempt,accepted_attempt_id,result_sha,created_at,updated_at)
                 VALUES('r','t','h','w','request','repo','codex','test','mirror','main','base','done',1,1,'head','old','old');
             INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                 VALUES(1,'r',1,'agent/r/a1','work','completed','old');
             INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,mcp_revoked,started_at)
                 VALUES(1,'w','r',1,'start','completed','authorized','fixture','boot','test-only',1,'old');
             INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                 VALUES('r',1,1,1,'{}','old');
             INSERT INTO events(turn_id,event_kind,payload_json,created_at) VALUES(1,'progress','{}','old');
             INSERT INTO pr_gates(id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,status,created_at,updated_at)
                 VALUES('g','r','t','org/repo','candidate','base','head','reviewing','old','old');
             INSERT INTO pr_reviews(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,created_at)
                 VALUES('v','g','codex','test','head','revise','fix','old');
             INSERT INTO pr_gate_checks(id,pr_gate_id,checked_sha,command,exit_status,output,passed,recorded_at)
                 VALUES('c','g','head','test',1,'failed',0,'old');",
        )?;
        Ok(())
    }).unwrap();
    store.record_pr_gate_fix_commit("g", "t", "head").unwrap();
}

// Use SQLite's transaction view on synthetic data, not a live file copy.
fn snapshot(store: &Store, dest: &Path) {
    store
        .read(|db| {
            db.execute("VACUUM INTO ?1", [dest.to_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
}

fn check_evidence(store: &Store) {
    let gate = store.pr_gate("g").unwrap();
    assert_eq!(gate.head_sha, "head");
    assert_eq!(gate.host_checks[0].output, "failed");
    assert_eq!(gate.reviews[0].comments, "fix");
    assert_eq!(store.pr_gate_fix_commits_for_ticket("t").unwrap(), ["head"]);
    store
        .read(|db| {
            let ok: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
            assert_eq!(ok, "ok");
            let broken: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
                [],
                |r| r.get(0),
            )?;
            assert!(!broken);
            let evidence: i64 = db.query_row(
                "SELECT count(*) FROM results s JOIN turns t ON t.id=s.turn_id
                   JOIN events e ON e.turn_id=t.id JOIN runs r ON r.id=s.run_id
                 WHERE r.id='r' AND s.attempt_id=r.accepted_attempt_id AND s.accepted=1
                   AND t.mcp_revoked=1 AND e.event_kind='progress' AND e.created_at='old'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(evidence, 1);
            Ok(())
        })
        .unwrap();
}

#[test]
fn wal_snapshot_keeps_committed_evidence_not_an_inflight_writer_or_expired_feed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.sqlite");
    // Close once so the main-only negative control has an empty schema.
    drop(Store::open(&path).unwrap());
    let store = Store::open(&path).unwrap();
    // Pin the pre-write snapshot so the next commit cannot be checkpointed.
    let reader = Connection::open(&path).unwrap();
    let pin = reader.unchecked_transaction().unwrap();
    let gate_count = |db: &Connection| {
        db.query_row("SELECT count(*) FROM pr_gates", [], |r| r.get::<_, u32>(0))
            .unwrap()
    };
    assert_eq!(gate_count(&pin), 0);
    seed(&store, false);
    store.write(|db| {
        db.execute_batch(
            "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<10000)
             INSERT INTO change_log(topic,entity_id,payload_json,created_at) SELECT 'run','r','{}','old' FROM n;",
        )?;
        Store::append_change(db, ChangeTopic::Run, "r", &serde_json::json!({}))
    }).unwrap();
    assert!(dir.path().join("live.sqlite-wal").metadata().unwrap().len() > 0);
    // Negative control: with only the main file the committed evidence is missing.
    let raw = dir.path().join("main-only.sqlite");
    std::fs::copy(&path, &raw).unwrap();
    assert_eq!(gate_count(&Connection::open(raw).unwrap()), 0);

    let writer = store.clone();
    let (ready, waiting) = mpsc::channel();
    let (resume, release) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        writer.write(move |db| {
            db.execute("UPDATE pr_gates SET head_sha='later' WHERE id='g'", [])?;
            ready.send(()).unwrap();
            release.recv().map_err(|_| Error::Closed)?;
            db.execute(
                "INSERT INTO pr_gate_fix_commits VALUES('g','t','later','new')",
                [],
            )?;
            Ok(())
        })
    });
    waiting.recv().unwrap();
    let dest = dir.path().join("snapshot.sqlite");
    snapshot(&store, &dest);
    resume.send(()).unwrap();
    worker.join().unwrap().unwrap();
    assert_eq!(store.pr_gate("g").unwrap().head_sha, "later");
    assert_eq!(store.pr_gate_fix_commits_for_ticket("t").unwrap().len(), 2);

    let restored = Store::open(dest).unwrap();
    assert!(matches!(
        restored.changes(Some(0)).unwrap(),
        Changes::ResyncRequired
    ));
    check_evidence(&restored);
}

#[test]
fn restored_gate_rebuild_preserves_fix_commits_reviews_and_checks_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let source = Store::open(dir.path().join("source.sqlite")).unwrap();
    seed(&source, true);
    let image = dir.path().join("snapshot.sqlite");
    snapshot(&source, &image);
    {
        let restored = Store::open(&image).unwrap();
        check_evidence(&restored);
        restored
            .set_pr_gate_awaiting_checks_detail("g", "pending")
            .unwrap();
    }
    let reopened = Store::open(&image).unwrap();
    check_evidence(&reopened);
    assert_eq!(
        reopened.pr_gate("g").unwrap().status,
        PrGateStatus::AwaitingChecks
    );
    assert_eq!(source.pr_gate("g").unwrap().status, PrGateStatus::Reviewing);
    check_evidence(&source);
}

#[test]
fn incomplete_gate_restore_rolls_back_without_discarding_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let source = Store::open(dir.path().join("source.sqlite")).unwrap();
    seed(&source, true);
    let image = dir.path().join("incomplete.sqlite");
    snapshot(&source, &image);
    {
        let db = Connection::open(&image).unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute(
            "INSERT INTO pr_gate_fix_commits VALUES('missing','t','unresolved','old')",
            [],
        )
        .unwrap();
    }
    assert!(matches!(
        Store::open(&image),
        Err(Error::Invalid(
            "incomplete PR gate evidence during migration"
        ))
    ));
    let db = Connection::open(&image).unwrap();
    let preserved: bool = db
        .query_row(
            "SELECT instr(sql,'awaiting_checks')=0 AND (SELECT count(*) FROM pr_gate_fix_commits)=2
               AND EXISTS(SELECT 1 FROM pr_gate_fix_commits WHERE sha='unresolved')
               AND EXISTS(SELECT 1 FROM pr_gate_fix_commits WHERE sha='head')
               FROM sqlite_master WHERE name='pr_gates'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(preserved);
    check_evidence(&source);
}

#[test]
fn gate_rebuild_refuses_a_restore_whose_fk_action_would_silently_erase_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mixed.sqlite");
    let store = Store::open(&path).unwrap();
    seed(&store, true);
    store
        .write(|db| {
            db.execute_batch(
                "CREATE TABLE extra_evidence(gate TEXT REFERENCES pr_gates(id) ON DELETE CASCADE);
             INSERT INTO extra_evidence VALUES('g');",
            )?;
            Ok(())
        })
        .unwrap();
    drop(store);
    assert!(matches!(
        Store::open(&path),
        Err(Error::Invalid("unsafe PR gate evidence migration"))
    ));
    let db = Connection::open(path).unwrap();
    let gate: String = db
        .query_row("SELECT gate FROM extra_evidence", [], |r| r.get(0))
        .unwrap();
    assert_eq!(gate, "g");
}
