use polyclave_store::{
    Error, Store, DEFAULT_STALL_LIMIT_MINUTES, MAX_STALL_LIMIT_MINUTES, STUCK_COMMAND_EVENT_KIND,
};
use rusqlite::params;
use tempfile::tempdir;

#[test]
fn stall_limit_setting_validates_persists_and_supports_zero_record_only() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("stall.sqlite");
    let store = Store::open(&db).unwrap();

    // Default is 10 minutes.
    assert_eq!(
        store.stall_limit_minutes().unwrap(),
        DEFAULT_STALL_LIMIT_MINUTES
    );

    // Invalid value above upper bound is rejected without changing stored value.
    let err = store
        .set_stall_limit_minutes(MAX_STALL_LIMIT_MINUTES + 1)
        .unwrap_err();
    assert!(matches!(err, Error::InvalidDetail(_)));
    assert_eq!(
        store.stall_limit_minutes().unwrap(),
        DEFAULT_STALL_LIMIT_MINUTES
    );

    // Valid positive limit persists across reopen.
    assert_eq!(store.set_stall_limit_minutes(25).unwrap(), 25);
    drop(store);
    let reopened = Store::open(&db).unwrap();
    assert_eq!(reopened.stall_limit_minutes().unwrap(), 25);

    // 0 disables auto-stop (record + lead message only) and persists.
    assert_eq!(reopened.set_stall_limit_minutes(0).unwrap(), 0);
    drop(reopened);
    let reopened_zero = Store::open(&db).unwrap();
    assert_eq!(reopened_zero.stall_limit_minutes().unwrap(), 0);

    // Upper bound itself is accepted.
    assert_eq!(
        reopened_zero
            .set_stall_limit_minutes(MAX_STALL_LIMIT_MINUTES)
            .unwrap(),
        MAX_STALL_LIMIT_MINUTES
    );
}

#[test]
fn stuck_commands_and_run_events_return_ordered_records() {
    let dir = tempdir().unwrap();
    let store = Store::open(dir.path().join("events.sqlite")).unwrap();

    assert!(matches!(
        store.run_events("r-missing"),
        Err(Error::NotFound)
    ));

    let turn_id: i64 = store
        .write(|db| {
            db.execute(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p','P','codex_cli','[]','2026-12-18T00:00:00Z')",
                [],
            )?;
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('s-hub','Hub','hub','/repo','p','m','2026-12-18T00:00:00Z'),
                       ('s-w','W','worker','/repo','p','m','2026-12-18T00:00:00Z')",
                [],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                 VALUES('t1','s-hub','/repo','T','{}','explicit_user','active','2026-12-18T00:00:00Z','2026-12-18T00:00:00Z')",
                [],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                 VALUES('r1','t1','s-hub','s-w','req1','/repo','codex','do work','/mirror','main','abc','running',1,'2026-12-18T00:00:00Z','2026-12-18T00:00:00Z')",
                [],
            )?;
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                 VALUES(1,'r1',1,'agent/r1/a1','/wt','running','2026-12-18T00:00:00Z')",
                [],
            )?;
            db.execute(
                "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES('s-w','r1',1,'start','running','authorized','h','b','tok1','2026-12-18T00:00:00Z')",
                [],
            )?;
            let tid = db.last_insert_rowid();
            db.execute(
                "INSERT INTO events(turn_id,event_kind,payload_json,created_at)
                 VALUES(?1,'progress','{\"text\":\"working\"}','2026-12-18T00:01:00Z')",
                [tid],
            )?;
            db.execute(
                "INSERT INTO events(turn_id,event_kind,payload_json,created_at)
                 VALUES(?1,?2,?3,'2026-12-18T00:11:00Z')",
                params![
                    tid,
                    STUCK_COMMAND_EVENT_KIND,
                    serde_json::json!({
                        "run_id": "r1",
                        "turn_id": tid,
                        "command_line": "<worktree>/sleep-bin",
                        "pid": 4242,
                        "duration_stuck_secs": 605,
                        "ended": true
                    })
                    .to_string()
                ],
            )?;
            Ok(tid)
        })
        .unwrap();

    let stuck = store.stuck_commands_for_run("r1").unwrap();
    assert_eq!(stuck.len(), 1);
    assert_eq!(stuck[0].run_id, "r1");
    assert_eq!(stuck[0].turn_id, turn_id);
    assert_eq!(stuck[0].command_line, "<worktree>/sleep-bin");
    assert_eq!(stuck[0].pid, 4242);
    assert_eq!(stuck[0].duration_stuck_secs, 605);
    assert!(stuck[0].ended);
    assert_eq!(stuck[0].created_at, "2026-12-18T00:11:00Z");

    let events = store.run_events("r1").unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event_kind, "progress");
    assert_eq!(events[1].event_kind, STUCK_COMMAND_EVENT_KIND);
    assert_eq!(events[1].payload_json["pid"], 4242);
    assert_eq!(events[1].payload_json["ended"], true);
}
