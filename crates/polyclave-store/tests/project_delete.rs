use polyclave_store::{Error, Store};
use rusqlite::Connection;

fn setup() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    for name in ["a", "b"] {
        let repo = format!("/{name}");
        let (hub, _) = store.project_hub(&repo, name).unwrap();
        let name = name.to_owned();
        store.write(move |db| {
            let sql = format!(r#"
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('worker-{name}','worker','worker','{repo}','builtin-hub','default','now');
                INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('ticket-{name}','{hub}','{repo}','ticket','{{}}','explicit_user','done','now','now');
                INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('run-{name}','ticket-{name}','{hub}','worker-{name}','request','{repo}','codex','instructions','mirror','main','base','done','now','now');
                INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at) VALUES({id},'run-{name}',1,'branch','/state/{name}','completed','now');
                INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES({id},'worker-{name}','run-{name}',{id},'start','completed','authorized','host','boot','turn-{name}','now');
                INSERT INTO messages(id,session_id,turn_id,source,text,created_at) VALUES({id},'{hub}',{id},'host','message','now');
                UPDATE tickets SET basis_msg_id={id} WHERE id='ticket-{name}';
                INSERT INTO hub_provider_threads VALUES('{hub}','builtin-hub','thread',0,'now');
                INSERT INTO hub_thread_ack VALUES('{hub}','builtin-hub',{id});
                INSERT INTO hub_input_requests VALUES('{hub}','request',{id});
                INSERT INTO hub_input_recovery VALUES({id});
                INSERT INTO hub_input_holds VALUES({id},'consumed');
                INSERT INTO hub_prompt_revisions VALUES('{hub}','builtin-hub','thread','default','["system","memory","summary"]');
                INSERT INTO hub_turn_profiles VALUES({id},'builtin-hub');
                INSERT INTO hub_api_replay VALUES({id},'[]');
                INSERT INTO hub_api_turn_events(turn_id,kind,created_at) VALUES({id},'request_send','now');
                INSERT INTO remote_dispatches(hub_session_id,request_id,node_id,ticket_id,remote_run_id,outcome,detail,created_at,updated_at) VALUES('{hub}','request','node','ticket-{name}',NULL,'admitted',NULL,'now','now');
                INSERT INTO events(turn_id,event_kind,payload_json,created_at) VALUES({id},'event','{{}}','now');
                INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES('run-{name}',{id},{id},0,'{{}}','now');
                INSERT INTO hub_consumed_receipts VALUES('run-{name}','done');
                INSERT INTO mesh_admissions VALUES('run-{name}','node','now');
                INSERT INTO stage_runs VALUES('run-{name}','stage',1,'worker');
                INSERT INTO stage_outcome_corrections VALUES('correction-{name}','run-{name}',1,'failed','infra_fault','reason','hub','now');
                INSERT INTO run_publish_origins VALUES('run-{name}','[]','[]','now');
                INSERT INTO test_results(run_id,sha,source,name,check_id,status,summary,recorded_at) VALUES('run-{name}','sha','host_run','','','passed','ok','now');
                INSERT INTO run_usage_telemetry(run_id,attempt_no,turn_id,vendor,event_key,telemetry_json,recorded_at) VALUES('run-{name}',1,{id},'codex','turn:{id}','{{}}','now');
                INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,status,created_by,source_run_id,source_turn_id,created_at,updated_at) VALUES('memory-{name}','project','{repo}','decision','unique{name}','content','verified','user','run-{name}',{id},'now','now');
                INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,status,created_by,source_run_id,created_at,updated_at) VALUES('run-memory-{name}','run','{repo}','receipt','receipt{name}','content','verified','user','run-{name}','now','now');
                INSERT INTO councils(id,ticket_id,repo_cwd,level,status,prompt,preference,created_at) VALUES('council-{name}','ticket-{name}','{repo}','detail','cancelled','prompt','balanced','now');
                INSERT INTO council_proposals VALUES('proposal-{name}','council-{name}','label','codex','model','{{}}','hash','now');
                INSERT INTO council_checkpoints VALUES('council-{name}','step','hash','{{}}','now');
                INSERT INTO pr_gates(id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,status,created_at,updated_at) VALUES('gate-{name}','run-{name}','ticket-{name}','org/repo','branch','base','head','merged','now','now');
                INSERT INTO pr_reviews(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,created_at) VALUES('review-{name}','gate-{name}','codex','model','sha','approve','comment','now');
                INSERT INTO pr_gate_checks(id,pr_gate_id,checked_sha,command,exit_status,output,passed,recorded_at) VALUES('check-{name}','gate-{name}','sha','check',0,'',1,'now');
                INSERT INTO pr_gate_fix_commits VALUES('gate-{name}','ticket-{name}','sha','now');
                INSERT INTO ticket_replay_commits VALUES('replay-{name}','ticket-{name}','run-{name}','source','base','now');
                INSERT INTO ticket_lead_merges(ticket_id,run_id,result_sha,merged_sha,merger,verified_at) VALUES('ticket-{name}','run-{name}','result','merged','merge-reviewer','now');
                INSERT INTO admission_policies(repo_cwd,updated_at) VALUES('{repo}','now');
                INSERT INTO project_control_state(repo_cwd,updated_at) VALUES('{repo}','now');
                INSERT INTO project_settings(repo_cwd,updated_at) VALUES('{repo}','now');
                INSERT INTO project_branch_cleanups VALUES('{repo}','now','{{}}');
                INSERT INTO merge_branch_cleanups VALUES('gate-{name}','{repo}','now','{{}}');
                INSERT INTO hidden_projects VALUES('{repo}','now');
                INSERT INTO lead_positions VALUES('{repo}',1,'now');
                INSERT INTO notification_failures VALUES('channel',1,'run','run-{name}','transport','now');
                INSERT INTO stop_unknown_processes(source,turn_id,session_id,repo_cwd,boot_epoch,reason,created_at,cleared_at) VALUES('one_shot',NULL,NULL,'{repo}','boot','cleared','now','now');
                "#, id = if name == "a" { 1 } else { 2 });
            db.execute_batch(&sql)?;
            Ok(())
        }).unwrap();
    }
    (dir, store)
}

const DELETED_TABLES: &[&str] = &[
    "sessions",
    "tickets",
    "runs",
    "attempts",
    "turns",
    "messages",
    "hub_provider_threads",
    "hub_thread_ack",
    "hub_input_requests",
    "hub_input_recovery",
    "hub_input_holds",
    "hub_prompt_revisions",
    "hub_turn_profiles",
    "hub_api_replay",
    "hub_api_turn_events",
    "remote_dispatches",
    "events",
    "results",
    "hub_consumed_receipts",
    "mesh_admissions",
    "stage_authorizations",
    "stage_runs",
    "stage_outcome_corrections",
    "run_publish_origins",
    "test_results",
    "run_usage_telemetry",
    "memory_items",
    "councils",
    "council_proposals",
    "council_checkpoints",
    "pr_gates",
    "pr_reviews",
    "pr_gate_checks",
    "pr_gate_fix_commits",
    "ticket_replay_commits",
    "ticket_lead_merges",
    "admission_policies",
    "project_control_state",
    "project_settings",
    "project_branch_cleanups",
    "merge_branch_cleanups",
    "hidden_projects",
    "stop_unknown_processes",
    "notification_failures",
    "lead_positions",
];

fn count(db: &Connection, table: &str) -> i64 {
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[test]
fn all_project_tables_are_classified_and_deleted() {
    let (_dir, store) = setup();
    // Not in `setup`: stage mode refuses the remote dispatches other tests add.
    for repo in ["/a", "/b"] {
        store
            .authorize_stage(repo, "stage", 1, 1, &[], None, "user")
            .unwrap();
    }
    let kept = [
        "provider_profiles",
        "change_log",
        "project_deletions",
        "sqlite_sequence",
        "memory_items_fts",
        "memory_items_fts_data",
        "memory_items_fts_idx",
        "memory_items_fts_docsize",
        "memory_items_fts_config",
        "scm_observer_cursors",
        "host_pause_state",
        "pairing_tickets",
        "paired_devices",
        "mesh_nodes",
        "notification_channels",
        "evolution_suggestions",
        "local_skills",
        "community_preferences",
        "role_presets",
        "review_policy",
        "repo_scm_settings",
        "scm_review_cursors",
        "host_codex_settings",
        "host_stall_settings",
        "maintenance_jobs",
        "local_run_settings",
        "local_run_disk_settings",
    ];
    let before = store
        .read(|db| {
            let mut stmt = db.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
            let tables = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for table in &tables {
                assert!(
                    DELETED_TABLES.contains(&table.as_str()) || kept.contains(&table.as_str()),
                    "unclassified table: {table}"
                );
            }
            Ok(DELETED_TABLES
                .iter()
                .map(|table| (*table, count(db, table)))
                .collect::<Vec<_>>())
        })
        .unwrap();
    let result = store.delete_project("/a").unwrap();
    assert_eq!(result.run_ids, ["run-a"]);
    assert_eq!(result.worktree_paths, ["/state/a"]);
    store
        .read(|db| {
            for (table, previous) in &before {
                assert!(*previous >= 2, "missing fixture rows for {table}");
                assert_eq!(count(db, table), previous / 2, "{table}");
            }
            for (table, predicate, expected) in [
                ("sessions", "repo_cwd='/b'", 2),
                ("tickets", "repo_cwd='/b'", 1),
                ("runs", "repo_cwd='/b'", 1),
                ("attempts", "run_id='run-b'", 1),
                ("turns", "id=2", 1),
                ("messages", "id=2", 1),
                (
                    "hub_provider_threads",
                    "session_id IN (SELECT id FROM sessions WHERE repo_cwd='/b')",
                    1,
                ),
                (
                    "hub_thread_ack",
                    "session_id IN (SELECT id FROM sessions WHERE repo_cwd='/b')",
                    1,
                ),
                (
                    "hub_input_requests",
                    "session_id IN (SELECT id FROM sessions WHERE repo_cwd='/b')",
                    1,
                ),
                ("hub_input_recovery", "turn_id=2", 1),
                ("hub_input_holds", "message_id=2", 1),
                (
                    "hub_prompt_revisions",
                    "session_id IN (SELECT id FROM sessions WHERE repo_cwd='/b')",
                    1,
                ),
                ("hub_turn_profiles", "turn_id=2", 1),
                ("hub_api_replay", "message_id=2", 1),
                ("hub_api_turn_events", "turn_id=2", 1),
                ("remote_dispatches", "ticket_id='ticket-b'", 1),
                ("events", "turn_id=2", 1),
                ("results", "run_id='run-b'", 1),
                ("hub_consumed_receipts", "run_id='run-b'", 1),
                ("mesh_admissions", "run_id='run-b'", 1),
                ("stage_authorizations", "repo_cwd='/b'", 1),
                ("stage_runs", "run_id='run-b'", 1),
                ("stage_outcome_corrections", "run_id='run-b'", 1),
                ("run_publish_origins", "run_id='run-b'", 1),
                ("test_results", "run_id='run-b'", 1),
                ("run_usage_telemetry", "run_id='run-b'", 1),
                ("memory_items", "repo_cwd='/b'", 2),
                ("councils", "repo_cwd='/b'", 1),
                ("council_proposals", "council_id='council-b'", 1),
                ("council_checkpoints", "council_id='council-b'", 1),
                ("pr_gates", "run_id='run-b'", 1),
                ("pr_reviews", "pr_gate_id='gate-b'", 1),
                ("pr_gate_checks", "pr_gate_id='gate-b'", 1),
                ("pr_gate_fix_commits", "pr_gate_id='gate-b'", 1),
                ("ticket_replay_commits", "ticket_id='ticket-b'", 1),
                ("admission_policies", "repo_cwd='/b'", 1),
                ("project_control_state", "repo_cwd='/b'", 1),
                ("project_settings", "repo_cwd='/b'", 1),
                ("project_branch_cleanups", "repo_cwd='/b'", 1),
                ("merge_branch_cleanups", "repo_cwd='/b'", 1),
                ("hidden_projects", "repo_cwd='/b'", 1),
            ] {
                let remaining: i64 = db.query_row(
                    &format!("SELECT count(*) FROM {table} WHERE {predicate}"),
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(remaining, expected, "{table} lost the other project's rows");
            }
            assert_eq!(count(db, "memory_items_fts"), 2);
            let foreign_keys: i64 = db.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
            assert_eq!(foreign_keys, 1);
            Ok(())
        })
        .unwrap();
}

#[test]
fn memory_references_are_cleared_and_other_projects_refuse() {
    let (_dir, store) = setup();
    store.write(|db| {
        db.execute_batch("INSERT INTO memory_items(id,scope,kind,title,content,status,created_by,source_run_id,source_turn_id,supersedes_id,created_at,updated_at) VALUES('global','global','decision','global','content','verified','user','run-a',1,'memory-a','now','now');")?;
        Ok(())
    }).unwrap();
    for (column, value) in [
        ("supersedes_id", "'memory-a'"),
        ("source_run_id", "'run-a'"),
        ("source_turn_id", "1"),
    ] {
        store
            .write(move |db| {
                db.execute(
                    &format!("UPDATE memory_items SET {column}={value} WHERE id='memory-b'"),
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        assert!(matches!(
            store.delete_project("/a"),
            Err(Error::ProjectReferenced)
        ));
        store
            .read(|db| {
                assert_eq!(count(db, "sessions"), 4);
                assert_eq!(count(db, "memory_items"), 5);
                Ok(())
            })
            .unwrap();
        store
            .write(move |db| {
                db.execute(
                    &format!("UPDATE memory_items SET {column}=NULL WHERE id='memory-b'"),
                    [],
                )?;
                Ok(())
            })
            .unwrap();
    }
    store.delete_project("/a").unwrap();
    store.read(|db| {
        let refs: (Option<String>, Option<i64>, Option<String>) = db.query_row("SELECT source_run_id,source_turn_id,supersedes_id FROM memory_items WHERE id='global'", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?;
        assert_eq!(refs, (None, None, None));
        let hits: i64 = db.query_row("SELECT count(*) FROM memory_items_fts WHERE memory_items_fts MATCH 'uniquea'", [], |r| r.get(0))?;
        assert_eq!(hits, 0);
        Ok(())
    }).unwrap();
}

#[test]
fn unknown_project_does_not_change_the_ledger() {
    let (_dir, store) = setup();
    let before = store
        .read(|db| Ok((count(db, "sessions"), count(db, "change_log"))))
        .unwrap();
    assert!(matches!(
        store.delete_project("/missing"),
        Err(Error::NotFound)
    ));
    assert_eq!(
        store
            .read(|db| Ok((count(db, "sessions"), count(db, "change_log"))))
            .unwrap(),
        before
    );
}

#[test]
fn deletes_orphan_hidden_project() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    store
        .write(|db| {
            db.execute("INSERT INTO hidden_projects VALUES('/orphan','now')", [])?;
            Ok(())
        })
        .unwrap();
    let deleted = store.delete_project("/orphan").unwrap();
    assert!(deleted.session_ids.is_empty());
    store
        .read(|db| {
            assert_eq!(count(db, "hidden_projects"), 0);
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.delete_project("/orphan"),
        Err(Error::NotFound)
    ));
}

#[test]
fn cross_project_turn_reference_rolls_back_the_deletion() {
    let (_dir, store) = setup();
    store
        .write(|db| {
            db.execute("UPDATE turns SET parent_turn_id=1 WHERE id=2", [])?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.delete_project("/a"),
        Err(Error::ProjectReferenced)
    ));
    store
        .read(|db| {
            assert_eq!(count(db, "sessions"), 4);
            assert_eq!(count(db, "turns"), 2);
            let parent: i64 =
                db.query_row("SELECT parent_turn_id FROM turns WHERE id=2", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(parent, 1);
            Ok(())
        })
        .unwrap();
}

#[test]
fn change_log_drops_project_entries_and_adds_deletion_event() {
    let (_dir, store) = setup();
    store
        .write(|db| {
            for (topic, id) in [
                (polyclave_proto::ChangeTopic::Inbox, "run-a"),
                (polyclave_proto::ChangeTopic::Run, "run-a"),
                (polyclave_proto::ChangeTopic::Run, "run-b"),
            ] {
                Store::append_change(db, topic, id, &serde_json::json!({}))?;
            }
            Ok(())
        })
        .unwrap();
    store.delete_project("/a").unwrap();
    store.read(|db| {
        let removed: i64 = db.query_row("SELECT count(*) FROM change_log WHERE entity_id='run-a'", [], |r| r.get(0))?;
        let other: i64 = db.query_row("SELECT count(*) FROM change_log WHERE entity_id='run-b'", [], |r| r.get(0))?;
        let payload: String = db.query_row("SELECT payload_json FROM change_log WHERE topic='project_deleted' AND entity_id='/a'", [], |r| r.get(0))?;
        assert_eq!(removed, 0);
        assert_eq!(other, 1);
        assert_eq!(serde_json::from_str::<serde_json::Value>(&payload)?, serde_json::json!({"repo_cwd":"/a"}));
        Ok(())
    }).unwrap();
}

#[test]
fn all_live_work_refuses_without_changing_rows() {
    for (sql, reset) in [
        ("UPDATE runs SET status='pending' WHERE id='run-a'", ""),
        ("UPDATE runs SET status='running' WHERE id='run-a'", "UPDATE runs SET status='done' WHERE id='run-a'"),
        ("UPDATE turns SET session_id=(SELECT id FROM sessions WHERE repo_cwd='/a' AND role='hub'),run_id=NULL,attempt_id=NULL,mode='hub',status='running' WHERE id=1", ""),
        ("UPDATE pr_gates SET status='pending' WHERE id='gate-a'", ""),
        ("UPDATE councils SET status='awaiting_user' WHERE id='council-a'", ""),
        ("UPDATE councils SET status='running' WHERE id='council-a'", ""),
    ] {
        let (_dir, store) = setup();
        store.write(move |db| { db.execute_batch(sql)?; Ok(()) }).unwrap();
        assert!(store.project_live_work("/a").unwrap().is_some());
        assert!(matches!(store.delete_project("/a"), Err(Error::ProjectLiveWork(_))));
        store.read(|db| { assert_eq!(count(db,"runs"), 2); assert_eq!(count(db,"sessions"), 4); Ok(()) }).unwrap();
        if !reset.is_empty() { store.write(move |db| { db.execute_batch(reset)?; Ok(()) }).unwrap(); }
    }
}

#[test]
fn deletes_a_registered_project_and_keeps_the_other() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    let (first, _) = store.project_hub("/first", "first").unwrap();
    let (second, _) = store.project_hub("/second", "second").unwrap();
    let deleted = store.delete_project("/first").unwrap();
    assert_eq!(deleted.session_ids, vec![first]);
    assert_eq!(
        store.project_hub("/second", "second").unwrap(),
        (second, false)
    );
    assert!(matches!(
        store.delete_project("/first"),
        Err(Error::NotFound)
    ));
}

#[test]
fn a_claimed_manager_blocks_deletion_until_the_turn_finishes() {
    let (_dir, store) = setup();
    let (hub, _) = store.project_hub("/a", "Hub").unwrap();
    store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"default\"]' WHERE id='builtin-hub'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let manager = store
        .register_manager(&hub, "builtin-hub", "default", "Advisor")
        .unwrap();
    store
        .hub_enqueue(&manager, "question", "Check the proposal")
        .unwrap();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let driver = scope.spawn(|| {
            let claim = store.hub_claim(&manager, "test", "boot").unwrap().unwrap();
            barrier.wait();
            barrier.wait();
            claim
        });
        barrier.wait();
        let blocked = store.delete_project("/a");
        barrier.wait();
        let claim = driver.join().unwrap();
        assert!(
            matches!(blocked, Err(Error::ProjectLiveWork(_))),
            "{blocked:?}"
        );
        store.hub_authorize(claim.id, None).unwrap();
        assert!(matches!(
            store.delete_project("/a"),
            Err(Error::ProjectLiveWork(_))
        ));
        store
            .hub_finish(claim, polyclave_store::HubCompletion::default())
            .unwrap();
    });
    store.delete_project("/a").unwrap();
    assert!(matches!(
        store.hub_claim(&manager, "test", "boot"),
        Err(Error::NotFound)
    ));
    assert!(matches!(
        store.hub_enqueue(&manager, "late", "stale"),
        Err(Error::NotFound)
    ));
}

#[test]
fn non_hub_owners_are_also_checked_by_delete() {
    for sql in [
        "UPDATE turns SET status='running' WHERE id=1",
        "UPDATE turns SET status='running',mode='consult',parent_turn_id=2 WHERE id=1",
        "UPDATE attempts SET status='running' WHERE id=1",
        "UPDATE remote_dispatches SET outcome='reserved' WHERE ticket_id='ticket-a'",
    ] {
        let (_dir, store) = setup();
        store
            .write(move |db| {
                db.execute(sql, [])?;
                Ok(())
            })
            .unwrap();
        assert!(store.project_live_work("/a").unwrap().is_some(), "{sql}");
        assert!(
            matches!(store.delete_project("/a"), Err(Error::ProjectLiveWork(_))),
            "{sql}"
        );
        assert!(store.project_live_work("/b").unwrap().is_none());
    }
}

#[test]
fn historical_fk_damage_is_not_a_new_cross_project_reference() {
    let (_dir, store) = setup();
    // Simulate a pre-existing unrelated violation from an old FK-off migration.
    let legacy = Connection::open(store.db_path()).unwrap();
    legacy.pragma_update(None, "foreign_keys", false).unwrap();
    legacy
        .execute("UPDATE messages SET turn_id=9999 WHERE id=2", [])
        .unwrap();
    drop(legacy);
    store
        .write(|db| {
            db.execute("UPDATE turns SET parent_turn_id=1 WHERE id=2", [])?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.delete_project("/a"),
        Err(Error::ProjectReferenced)
    ));
    store
        .write(|db| {
            db.execute("UPDATE turns SET parent_turn_id=NULL WHERE id=2", [])?;
            Ok(())
        })
        .unwrap();
    store.delete_project("/a").unwrap();
    store
        .read(|db| {
            let bad: (String, i64) = db.query_row(
                "SELECT \"table\", rowid FROM pragma_foreign_key_check",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(bad, ("messages".into(), 2));
            assert_eq!(count(db, "turns"), 1);
            Ok(())
        })
        .unwrap();
}

#[test]
fn cleanup_fence_survives_restart_and_only_explicit_registration_reopens_the_project() {
    let (dir, store) = setup();
    let (hub, _) = store.project_hub("/a", "Hub").unwrap();
    let (other, _) = store.project_hub("/b", "Hub").unwrap();
    store.write(|db| {
        db.execute_batch(
            "INSERT INTO scm_observer_cursors VALUES('org/repo',7,'etag','sha',12,'now');
             INSERT INTO scm_review_cursors VALUES('org/repo',7,99,'now');
             INSERT INTO repo_scm_settings(repo_slug,updated_at) VALUES('org/repo','now');
             INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,status,created_by,source_run_id,created_at,updated_at)
             VALUES('shared','global','/b','decision','title','shared content','verified','user','run-a','now','now');"
        )?;
        Ok(())
    }).unwrap();
    let (generation, inventory) = store
        .begin_project_cleanup("/a", vec![other.clone()])
        .unwrap();
    assert!(inventory.session_ids.contains(&hub));
    assert!(matches!(
        store.project_hub("/a", "too early"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.set_project_hidden("/a", true),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.register_manager(&hub, "builtin-hub", "default", "late"),
        Err(Error::NotFound)
    ));
    drop(store);

    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    assert!(matches!(
        store.mesh_project_hub("/a"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.project_hub("/a", "too early"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.write(|db| {
            db.execute(
                "UPDATE project_settings SET repo_cwd='/a' WHERE repo_cwd='/b'",
                [],
            )?;
            Ok(())
        }),
        Err(Error::ConflictError)
    ));
    let pending = store.begin_project_cleanup("/a", vec![]).unwrap();
    assert_eq!(pending, (generation, inventory));
    store.finish_project_cleanup(generation).unwrap();
    assert!(matches!(
        store.set_project_hidden("/a", true),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.mesh_project_hub("/a"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.begin_project_cleanup("/a", vec![]),
        Err(Error::NotFound)
    ));
    let (new_hub, created) = store.project_hub("/a", "fresh").unwrap();
    assert!(created);
    assert_ne!(new_hub, hub);
    assert!(matches!(
        store.hub_claim(&hub, "test", "boot"),
        Err(Error::NotFound)
    ));
    assert_eq!(store.project_hub("/b", "other").unwrap(), (other, false));
    assert!(store.hub_messages(&new_hub).unwrap().is_empty());
    assert_eq!(store.scm_review_cursor("org/repo", 7).unwrap(), Some(99));
    assert!(store.scm_cursor("org/repo", 7).unwrap().is_some());
    assert!(store.get_repo_scm_setting("org/repo").unwrap().is_some());
    store
        .read(|db| {
            let shared: String = db.query_row(
                "SELECT content FROM memory_items WHERE id='shared' AND source_run_id IS NULL",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(shared, "shared content");
            assert_eq!(count(db, "pr_gates"), 1);
            assert_eq!(count(db, "project_settings"), 1);
            Ok(())
        })
        .unwrap();
    let (next, _) = store.begin_project_cleanup("/a", vec![]).unwrap();
    assert_ne!(next, generation);
    assert!(matches!(
        store.finish_project_cleanup(generation),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.project_hub("/a", "still fenced"),
        Err(Error::ConflictError)
    ));
    store.finish_project_cleanup(next).unwrap();
}

#[test]
fn older_generation_possible_writer_retains_project_regardless_of_run_status() {
    for run_status in ["done", "failed", "interrupted", "needs_review"] {
        let (_dir, store) = setup();
        store
            .write(move |db| {
                // Attempt 1 (older generation) ended with an unconfirmed writer.
                db.execute(
                    "UPDATE attempts SET status='superseded' WHERE id=1",
                    [],
                )?;
                db.execute(
                    "UPDATE turns SET status='interrupted', end_reason='host_lost', writer_check='possible' WHERE id=1",
                    [],
                )?;
                // Attempt 2 (current generation) moved on and settled cleanly.
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                     VALUES(10,'run-a',2,'branch-2','/tmp/wt-a-2','completed','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,end_reason,writer_check,started_at,ended_at)
                     VALUES(10,'worker-a','run-a',10,'retry','completed','authorized','host','boot','tok-a-2','exit','excluded','now','now')",
                    [],
                )?;
                db.execute(
                    "UPDATE runs SET status=?1, current_attempt=2 WHERE id='run-a'",
                    [run_status],
                )?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            store.project_live_work("/a").unwrap(),
            Some(polyclave_store::LiveWork::OtherTurn(1)),
            "run_status={run_status}"
        );
        assert!(
            matches!(
                store.delete_project("/a"),
                Err(Error::ProjectLiveWork(
                    polyclave_store::LiveWork::OtherTurn(1)
                ))
            ),
            "run_status={run_status}"
        );
        // Unrelated project retention does not change.
        assert_eq!(store.project_live_work("/b").unwrap(), None);

        // Once recovery confirms the writer is gone, deletion proceeds.
        store
            .write(|db| {
                db.execute("UPDATE turns SET writer_check='excluded' WHERE id=1", [])?;
                Ok(())
            })
            .unwrap();
        assert_eq!(store.project_live_work("/a").unwrap(), None);
        store.delete_project("/a").unwrap();
    }
}

#[test]
fn session_level_possible_writer_retains_project_until_cleared() {
    let (_dir, store) = setup();
    store
        .write(|db| {
            db.execute(
                "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,mcp_revoked,end_reason,writer_check,started_at,ended_at)
                 VALUES((SELECT id FROM sessions WHERE repo_cwd='/a' AND role='hub'),NULL,NULL,'hub','interrupted','authorized','host-git','boot','tok-git-admit',1,'host_lost','possible','now','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.project_live_work("/a").unwrap(),
        Some(polyclave_store::LiveWork::HubTurn(_))
    ));
    assert!(matches!(
        store.delete_project("/a"),
        Err(Error::ProjectLiveWork(polyclave_store::LiveWork::HubTurn(
            _
        )))
    ));
    assert_eq!(store.project_live_work("/b").unwrap(), None);
    store
        .write(|db| {
            db.execute(
                "UPDATE turns SET writer_check='excluded' WHERE mcp_token='tok-git-admit'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(store.project_live_work("/a").unwrap(), None);
    store.delete_project("/a").unwrap();
}
