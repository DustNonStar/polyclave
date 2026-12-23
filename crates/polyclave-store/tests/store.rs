use polyclave_proto::{
    ChangeTopic, CouncilLevel, CouncilStatus, MemoryKind, MemoryScope, MemoryStatus,
    PlanningPreference, PrGateStatus, ProposalPayload, ReviewMode, ReviewVerdict, Vendor,
};
use polyclave_store::{
    reserve_ticket, CandidateMemory, Changes, Error, MemoryFilter, NewCouncil, NewPrGate,
    NewPrReview, NewProposal, OriginSnapshot, ScmCursor, Store,
};
use rusqlite::Connection;
use serde_json::json;
use std::sync::{Arc, Barrier};

#[test]
fn hidden_projects_round_trip() {
    let (_dir, store) = fixture();
    assert!(store.list_hidden_projects().unwrap().is_empty());
    assert_eq!(
        store.set_project_hidden("/tmp/b", true).unwrap(),
        ["/tmp/b"]
    );
    assert_eq!(
        store.set_project_hidden("/tmp/a", true).unwrap(),
        ["/tmp/a", "/tmp/b"]
    );
    let timestamp = || {
        store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT hidden_at FROM hidden_projects WHERE repo_cwd='/tmp/a'",
                    [],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .unwrap()
    };
    let original = timestamp();
    assert_eq!(
        store.set_project_hidden("/tmp/a", true).unwrap(),
        ["/tmp/a", "/tmp/b"]
    );
    assert_eq!(timestamp(), original);
    assert_eq!(
        store.set_project_hidden("/tmp/a", false).unwrap(),
        ["/tmp/b"]
    );
    assert!(store
        .set_project_hidden("/tmp/b", false)
        .unwrap()
        .is_empty());
    assert!(store
        .set_project_hidden("/tmp/b", false)
        .unwrap()
        .is_empty());
}

#[test]
fn hidden_projects_survive_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    let store = Store::open(&path).unwrap();
    store.set_project_hidden("/tmp/a", true).unwrap();
    drop(store);
    for _ in 0..2 {
        let reopened = Store::open(&path).unwrap();
        assert_eq!(reopened.list_hidden_projects().unwrap(), ["/tmp/a"]);
    }
}

#[test]
fn hiding_a_project_keeps_its_sessions_and_runs() {
    let (_dir, store) = fixture();
    let tickets = serde_json::to_value(store.hub_tickets().unwrap()).unwrap();
    let counts = || {
        store
            .read(|db| {
                ["sessions", "tickets", "runs", "attempts"]
                    .map(|table| {
                        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                            row.get::<_, i64>(0)
                        })
                    })
                    .into_iter()
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .map_err(Into::into)
            })
            .unwrap()
    };
    let before = counts();
    for hidden in [true, false] {
        store.set_project_hidden("repo", hidden).unwrap();
        assert_eq!(counts(), before);
        assert_eq!(
            serde_json::to_value(store.hub_tickets().unwrap()).unwrap(),
            tickets
        );
    }
}

#[test]
fn project_hub_returns_the_same_session_for_one_repo() {
    let (_dir, store) = fixture();
    let (first, created) = store.project_hub("/new-project", "First").unwrap();
    assert!(created);
    assert_eq!(
        store.project_hub("/new-project", "Other").unwrap(),
        (first, false)
    );
    assert!(store.project_hub("/another-project", "Hub").unwrap().1);
}

#[test]
fn local_cli_token_is_persistent_and_peer_unbound() {
    let (dir, store) = fixture();
    let (device, token) = store.issue_local_cli_device_token("lead").unwrap();
    assert_eq!(device.client_kind, polyclave_proto::ClientKind::Cli);
    assert_eq!(device.peer_identity, None);
    assert!(store
        .verify_device_token(&token, Some("remote"))
        .unwrap()
        .is_none());
    drop(store);
    let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
    assert_eq!(
        reopened
            .verify_device_token(&token, None)
            .unwrap()
            .map(|d| d.id),
        Some(device.id)
    );
}

#[test]
fn profile_switch_uses_discovered_models() {
    let (_dir, store) = fixture();
    let models = vec!["default".to_owned(), "vendor/model".to_owned()];
    store
        .hub_switch_profile_with_models("hub", "profile", "vendor/model", Some(models.clone()))
        .unwrap();
    assert_eq!(
        store
            .hub_switch_profile_with_models("hub", "profile", "missing", Some(models))
            .unwrap_err()
            .to_string(),
        "model missing is not offered by profile profile; choose one of: default, vendor/model"
    );
}

#[test]
fn profile_switch_explains_missing_and_unoffered_model() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute(
                "UPDATE provider_profiles SET models_json='[\"a\",\"b\"]' WHERE id='profile'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store
            .hub_switch_profile("hub", "missing", "a")
            .unwrap_err()
            .to_string(),
        "profile not found"
    );
    assert_eq!(
        store
            .hub_switch_profile("hub", "profile", "z")
            .unwrap_err()
            .to_string(),
        "model z is not offered by profile profile; choose one of: a, b"
    );
    store.write(|db| {
        db.execute("INSERT INTO turns(session_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES('hub','hub','running','authorized','host','boot','token','now')", [])?;
        Ok(())
    }).unwrap();
    assert_eq!(
        store
            .hub_switch_profile("hub", "profile", "a")
            .unwrap_err()
            .to_string(),
        "stop the Hub turn before switching profile"
    );
}

#[test]
fn sql_failure_rolls_back_without_disabling_writes() {
    let (_dir, store) = fixture();
    let failed = store.write(|db| {
        db.execute("UPDATE tickets SET runs_used=1", [])?;
        db.execute("INSERT INTO missing_table VALUES(1)", [])?;
        Ok(())
    });
    assert!(matches!(failed, Err(Error::Sql(_))));
    store.ensure_writable().unwrap();
    assert_eq!(store.hub_ticket_mandate("ticket").unwrap().0.used, 0);
    store
        .charge_remote_dispatch("hub", "new", "node", "ticket", "repo")
        .unwrap();
    assert_eq!(store.hub_ticket_mandate("ticket").unwrap().0.used, 1);
}

#[test]
fn stopped_writer_keeps_reads_but_refuses_dispatch_approval_and_settlement() {
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    let clone = store.clone();
    let lost = store.write::<(), _>(|db| {
        db.execute("UPDATE tickets SET runs_used=1", [])?;
        panic!("synthetic failure before commit");
    });
    assert!(matches!(lost, Err(Error::WriterUnavailable)));
    assert!(matches!(
        clone.ensure_writable(),
        Err(Error::WriterUnavailable)
    ));
    assert!(matches!(
        clone.charge_remote_dispatch("hub", "new", "node", "ticket", "repo"),
        Err(Error::WriterUnavailable)
    ));
    assert!(matches!(
        store.approve_pr_gate(&gate.id, "head"),
        Err(Error::WriterUnavailable)
    ));
    assert!(matches!(
        store.auto_close_ticket_if_settled("ticket"),
        Err(Error::WriterUnavailable)
    ));
    assert!(matches!(
        store.close_ticket("ticket", "done"),
        Err(Error::WriterUnavailable)
    ));
    let ticket = clone.hub_ticket_mandate("ticket").unwrap().0;
    assert_eq!(ticket.used, 0);
    assert_eq!(ticket.status, "active");
    assert_eq!(
        clone.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingHumanApproval
    );
    assert!(clone.remote_dispatch("hub", "new").unwrap().is_none());
}

#[test]
fn lost_reply_after_commit_requires_reconciliation_not_replay() {
    let (dir, store) = fixture();
    let lost = store.write::<(), _>(|db| {
        // Fault injection: commit before dropping the reply, as if the
        // writer disappeared between tr.commit() and tx.send().
        db.execute_batch("UPDATE tickets SET runs_used=runs_used+1; COMMIT;")?;
        panic!("synthetic failure after commit");
    });
    assert!(matches!(lost, Err(Error::WriterUnavailable)));
    assert_eq!(store.hub_ticket_mandate("ticket").unwrap().0.used, 1);
    drop(store);
    let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
    assert_eq!(reopened.hub_ticket_mandate("ticket").unwrap().0.used, 1);
    reopened.set_project_hidden("repo", true).unwrap();
}

#[test]
fn remote_reservation_prevents_close_and_closed_ticket_rejects_charge() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    store
        .charge_remote_dispatch("hub", "request", "node", "ticket", "repo")
        .unwrap();
    assert_eq!(
        store
            .close_ticket("ticket", "done")
            .unwrap_err()
            .to_string(),
        "this ticket still has a pending or running run"
    );
    store
        .write(|db| {
            db.execute(
                "UPDATE remote_dispatches SET outcome='unreachable' WHERE request_id='request'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    store.close_ticket("ticket", "done").unwrap();
    assert!(store
        .charge_remote_dispatch("hub", "another", "node", "ticket", "repo")
        .is_err());
    assert!(store
        .charge_remote_dispatch("hub", "request", "node", "ticket", "repo")
        .is_err());
    let source = store
        .hub_enqueue("hub", "cancel-remote", "request")
        .unwrap();
    let cancelled = store
        .hub_ticket("hub", source.id, "cancel", json!({"goal":"work"}), 1)
        .unwrap();
    store.close_ticket(&cancelled.id, "cancelled").unwrap();
    assert!(store
        .charge_remote_dispatch("hub", "cancel-request", "node", &cancelled.id, "repo")
        .is_err());
}

#[test]
fn retry_reserves_remote_dispatch_before_ticket_close() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    store
        .charge_remote_dispatch("hub", "retry", "node", "ticket", "repo")
        .unwrap();
    store
        .record_remote_dispatch_outcome(
            "hub",
            "retry",
            polyclave_store::remote_dispatch::RemoteOutcome::AtLimit,
            None,
            None,
        )
        .unwrap();
    store
        .charge_remote_dispatch("hub", "retry", "node", "ticket", "repo")
        .unwrap();
    assert_eq!(
        store
            .remote_dispatch("hub", "retry")
            .unwrap()
            .unwrap()
            .outcome,
        "reserved"
    );
    assert!(store.close_ticket("ticket", "done").is_err());
    store
        .record_remote_dispatch_outcome(
            "hub",
            "retry",
            polyclave_store::remote_dispatch::RemoteOutcome::AtLimit,
            None,
            None,
        )
        .unwrap();
    store.close_ticket("ticket", "done").unwrap();
    assert!(store
        .charge_remote_dispatch("hub", "retry", "node", "ticket", "repo")
        .is_err());
}

#[test]
fn manual_close_refuses_running_and_closes_after_settle() {
    let (_dir, store) = fixture();
    assert_eq!(
        store
            .close_ticket("ticket", "done")
            .unwrap_err()
            .to_string(),
        "this ticket still has a pending or running run"
    );
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='pending' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store
            .close_ticket("ticket", "done")
            .unwrap_err()
            .to_string(),
        "this ticket still has a pending or running run"
    );
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(store.close_ticket("ticket", "done").unwrap().status, "done");
    assert_eq!(
        store
            .close_ticket("ticket", "cancelled")
            .unwrap_err()
            .to_string(),
        "this ticket is already done"
    );
    assert!(store.extend_ticket_budget("ticket", 1).is_err());
    assert!(store
        .hub_ticket_for_dispatch("hub", "ticket", "repo")
        .is_err());
    let source = store.hub_enqueue("hub", "close-cancel", "request").unwrap();
    let other = store
        .hub_ticket("hub", source.id, "other", json!({"goal":"work"}), 1)
        .unwrap();
    assert_eq!(
        store.close_ticket(&other.id, "cancelled").unwrap().status,
        "cancelled"
    );
    assert!(store.extend_ticket_budget(&other.id, 1).is_err());
    assert!(store
        .hub_ticket_for_dispatch("hub", &other.id, "repo")
        .is_err());
    assert_eq!(
        store
            .close_ticket("missing", "done")
            .unwrap_err()
            .to_string(),
        "ticket not found"
    );
    for (index, initial, target) in [(1, "proposed", "done"), (2, "blocked_on_user", "cancelled")] {
        let id = format!("close-state-{index}");
        let row_id = id.clone();
        store.write(move |db| {
            db.execute("INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at) VALUES(?1,'hub','repo','title','{}','explicit_user',1,?2,'now','now')", rusqlite::params![row_id, initial])?;
            Ok(())
        }).unwrap();
        assert_eq!(store.close_ticket(&id, target).unwrap().status, target);
    }
}

fn closure_gate(store: &Store, run: &str, head: &str) -> String {
    store
        .create_pr_gate(NewPrGate {
            run_id: run.into(),
            repo_slug: "org/repo".into(),
            branch: format!("feature/{run}"),
            base_sha: "base".into(),
            head_sha: head.into(),
            touched_paths: vec![],
        })
        .unwrap()
        .id
}

fn assert_completion_blocked(store: &Store) {
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    assert!(matches!(
        store.close_ticket("ticket", "done"),
        Err(Error::Refused(_))
    ));
    assert!(store.hub_messages("hub").unwrap().is_empty());
}

#[test]
fn ticket_closure_keeps_unresolved_siblings_actionable() {
    let (_dir, store) = fixture();
    store.write(|db| {
        db.execute_batch("
            UPDATE runs SET status='done',result_sha='first',result_source='agent' WHERE id='run';
            INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                VALUES('w2','w2','worker','repo','profile','test','now');
            INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                mirror_remote,base_branch,base_sha,status,created_at,updated_at)
                VALUES('other','ticket','hub','w2','req2','repo','codex','task','mirror','main','base','needs_review','now','now');
        ")?;
        Ok(())
    }).unwrap();
    let first = closure_gate(&store, "run", "first");
    store
        .set_pr_gate_status(&first, PrGateStatus::Merged)
        .unwrap();
    for state in ["needs_review", "interrupted", "failed"] {
        store
            .write(move |db| {
                db.execute("UPDATE runs SET status=?1 WHERE id='other'", [state])?;
                Ok(())
            })
            .unwrap();
        assert_completion_blocked(&store);
    }
    // Legacy manual acceptance isn't a verified delivery.
    store.write(|db| {
        db.execute("UPDATE runs SET status='done',result_sha='second',result_source='user',resolution='accept' WHERE id='other'", [])?;
        Ok(())
    }).unwrap();
    assert_completion_blocked(&store);
    store
        .write(|db| {
            db.execute(
                "UPDATE runs SET result_source='agent',resolution=NULL WHERE id='other'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_completion_blocked(&store);
    // The second candidate can still enter review. A failed gate is not a delivery.
    let second = closure_gate(&store, "other", "second");
    for status in [
        PrGateStatus::Failed,
        PrGateStatus::Escalated,
        PrGateStatus::ScopeViolation,
    ] {
        store.set_pr_gate_status(&second, status).unwrap();
        assert_completion_blocked(&store);
    }
    // A different target on the same Run cannot retire the old gate.
    let old = second.clone();
    store
        .write(move |db| {
            db.execute("UPDATE pr_gates SET branch='unrelated' WHERE id=?1", [old])?;
            Ok(())
        })
        .unwrap();
    let replacement = closure_gate(&store, "other", "second");
    store
        .set_pr_gate_status(&replacement, PrGateStatus::Merged)
        .unwrap();
    assert_completion_blocked(&store);
    store.write(move |db| {
        db.execute("UPDATE pr_gates SET branch='feature/other' WHERE id=?1", [second])?;
        db.execute_batch("
            UPDATE attempts SET status='superseded' WHERE run_id='run';
            INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
                VALUES('run',2,'agent/run/a2','worktree2','completed','now');
            UPDATE runs SET current_attempt=2,accepted_attempt_id=last_insert_rowid() WHERE id='run';
        ")?;
        Ok(())
    }).unwrap();
    assert_eq!(
        store
            .auto_close_ticket_if_settled("ticket")
            .unwrap()
            .unwrap()
            .status,
        "done"
    );
}

#[test]
fn ticket_closure_requires_evidence_not_legacy_publication_or_admission() {
    let (_dir, store) = fixture();
    store.write(|db| {
        db.execute("UPDATE runs SET status='done',result_sha='head',result_source='agent' WHERE id='run'", [])?;
        Ok(())
    }).unwrap();
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    let gate = closure_gate(&store, "run", "head");
    store
        .set_pr_gate_status(&gate, PrGateStatus::Merged)
        .unwrap();
    store
        .write(|db| {
            db.execute("UPDATE pr_gates SET scm_policy='local_only',approved_at='now',status_detail='Published polyclave/run at head; not integrated'", [])?;
            Ok(())
        })
        .unwrap();
    assert_completion_blocked(&store);
    store
        .write(|db| {
            db.execute(
                "UPDATE pr_gates SET scm_policy='single_account',head_sha='different'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_completion_blocked(&store);
    store
        .write(|db| {
            db.execute("UPDATE pr_gates SET head_sha='head'", [])?;
            Ok(())
        })
        .unwrap();
    store
        .charge_remote_dispatch("hub", "other", "node", "ticket", "repo")
        .unwrap();
    assert_completion_blocked(&store);
    store
        .write(|db| {
            db.execute(
                "UPDATE remote_dispatches SET outcome='admitted',remote_run_id='remote'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
}

#[test]
fn ticket_closure_and_host_notice_commit_together_and_replay_once() {
    let (dir, store) = fixture();
    let gate = closure_gate(&store, "run", "first");
    store
        .set_pr_gate_status(&gate, PrGateStatus::Merged)
        .unwrap();
    store
        .write(|db| {
            db.execute_batch(
                "
            UPDATE runs SET status='done',result_sha='first',result_source='agent' WHERE id='run';
            UPDATE pr_gates SET pr_number=17;
            CREATE TEMP TRIGGER stop_notice BEFORE INSERT ON messages WHEN NEW.source='host'
              BEGIN SELECT RAISE(ABORT,'interrupted notification'); END;
        ",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(store.auto_close_ticket_if_settled("ticket").is_err());
    drop(store);
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let mut stale = store.pr_gate(&gate).unwrap();
    stale.head_sha = "older".into();
    store.auto_close_ticket_for_gate(&stale).unwrap();
    assert!(store.hub_messages("hub").unwrap().is_empty());
    assert_eq!(
        store
            .auto_close_ticket_if_settled("ticket")
            .unwrap()
            .unwrap()
            .status,
        "done"
    );
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    let messages = store.hub_messages("hub").unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].text, "Ticket ticket closed: PR #17 merged");
    assert_eq!(messages[0].source, "host");
    assert!(messages[0].queued);
    assert_eq!(store.hub_idle_sessions().unwrap(), ["hub"]);
    let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
        panic!("missing durable events")
    };
    let topics: Vec<_> = events
        .into_iter()
        .filter_map(|e| {
            matches!(e.topic, ChangeTopic::Ticket | ChangeTopic::Message).then_some(e.topic)
        })
        .collect();
    assert_eq!(topics, [ChangeTopic::Ticket, ChangeTopic::Message]);
}

#[test]
fn auto_close_waits_for_runs_and_open_gates_and_refuses_new_gates() {
    let (_dir, store) = fixture();
    let input = || NewPrGate {
        run_id: "run".into(),
        repo_slug: "org/repo".into(),
        branch: "feature".into(),
        base_sha: "base".into(),
        head_sha: "head".into(),
        touched_paths: vec![],
    };
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    let gate = store.create_pr_gate(input()).unwrap();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
        .unwrap();
    assert_eq!(
        store
            .auto_close_ticket_if_settled("ticket")
            .unwrap()
            .unwrap()
            .status,
        "done"
    );
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    assert!(matches!(
        store.create_pr_gate(input()),
        Err(Error::Refused(_))
    ));
}

#[test]
fn paused_gate_keeps_ticket_open_until_settled() {
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Paused)
        .unwrap();
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
        .unwrap();
    assert_eq!(
        store
            .auto_close_ticket_if_settled("ticket")
            .unwrap()
            .unwrap()
            .status,
        "done"
    );
}

#[test]
fn auto_close_waits_for_reserved_dispatch_and_preserves_cancelled_tickets() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    store
        .charge_remote_dispatch("hub", "request", "node", "ticket", "repo")
        .unwrap();
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    store
        .record_remote_dispatch_outcome(
            "hub",
            "request",
            polyclave_store::remote_dispatch::RemoteOutcome::AtLimit,
            None,
            None,
        )
        .unwrap();
    store.close_ticket("ticket", "cancelled").unwrap();
    assert!(store
        .auto_close_ticket_if_settled("ticket")
        .unwrap()
        .is_none());
    let input = NewPrGate {
        run_id: "run".into(),
        repo_slug: "org/repo".into(),
        branch: "feature".into(),
        base_sha: "base".into(),
        head_sha: "head".into(),
        touched_paths: vec![],
    };
    assert!(matches!(
        store.create_pr_gate(input),
        Err(Error::Refused(_))
    ));
}

#[test]
fn pr_gate_failure_detail_is_persisted_and_cleared_on_reset() {
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    let failed = store
        .set_pr_gate_failed(&gate.id, "preflight failed")
        .unwrap();
    assert_eq!(failed.status_detail.as_deref(), Some("preflight failed"));
    assert_eq!(
        store.pr_gate(&gate.id).unwrap().status_detail,
        failed.status_detail
    );
    assert_eq!(
        store
            .transition_current_gate(&failed, PrGateStatus::Pending)
            .unwrap()
            .status_detail,
        None
    );
}

#[test]
fn terminal_pr_gate_status_survives_review_updates() {
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Reviewing)
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Escalated)
        .unwrap();
    assert_eq!(
        store
            .set_pr_gate_status_unless_terminal(&gate.id, PrGateStatus::Approved)
            .unwrap()
            .status,
        PrGateStatus::Escalated
    );
    assert_eq!(
        store.begin_revise_round(&gate.id).unwrap().status,
        PrGateStatus::Escalated
    );
    store.record_merger_comment(&gate.id, "head").unwrap();
    assert_eq!(
        store.merger_comment_sha(&gate.id).unwrap().as_deref(),
        Some("head")
    );
}

#[test]
fn awaiting_merger_blocks_a_second_gate_for_the_run() {
    let (_dir, store) = fixture();
    let input = || NewPrGate {
        run_id: "run".into(),
        repo_slug: "org/repo".into(),
        branch: "feature".into(),
        base_sha: "base".into(),
        head_sha: "head".into(),
        touched_paths: vec![],
    };
    let gate = store.create_pr_gate(input()).unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingMerger)
        .unwrap();
    assert!(matches!(
        store.create_pr_gate(input()),
        Err(Error::ConflictError)
    ));
}

#[test]
fn ticket_budget_upgrade_preserves_references_and_is_idempotent() {
    let (dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store.write(|db| { db.execute("INSERT INTO remote_dispatches(hub_session_id,request_id,node_id,ticket_id,outcome,created_at,updated_at) VALUES('hub','remote','node','ticket','reserved','now','now')", [])?; Ok(()) }).unwrap();
    drop(store);
    let path = dir.path().join("state.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA writable_schema=ON; UPDATE sqlite_master SET sql=replace(sql,'BETWEEN 1 AND 100','BETWEEN 1 AND 20') WHERE type='table' AND name='tickets'; PRAGMA writable_schema=OFF;").unwrap();
    drop(db);
    let db = Connection::open(&path).unwrap();
    assert!(db
        .execute("UPDATE tickets SET max_runs=100 WHERE id='ticket'", [])
        .is_err());
    drop(db);
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        store.read(|db| {
            assert_eq!(db.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))?, 1);
            for sql in ["SELECT count(*) FROM tickets WHERE id='ticket'", "SELECT count(*) FROM runs WHERE id='run' AND ticket_id='ticket'", "SELECT count(*) FROM pr_gates WHERE run_id='run' AND ticket_id='ticket'", "SELECT count(*) FROM remote_dispatches WHERE request_id='remote' AND ticket_id='ticket'"] { assert_eq!(db.query_row(sql, [], |r| r.get::<_, i64>(0))?, 1); }
            assert_eq!(db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get::<_, i64>(0))?, 0);
            Ok(())
        }).unwrap();
        assert_eq!(store.pr_gate(&gate.id).unwrap().head_sha, "head");
        store
            .write(|db| {
                db.execute("UPDATE tickets SET max_runs=100 WHERE id='ticket'", [])?;
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn extending_only_unblocks_exhausted_tickets_and_preserves_create_replays() {
    let (_dir, store) = fixture();
    let source = store
        .hub_enqueue("hub", "budget-replay", "request")
        .unwrap();
    let ticket = store
        .hub_ticket("hub", source.id, "title", json!({"goal":"work"}), 1)
        .unwrap();
    store
        .write({
            let id = ticket.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='pause',runs_used=0 WHERE id=?1",
                    [&id],
                )?;
                Ok(())
            }
        })
        .unwrap();
    assert_eq!(
        store.extend_ticket_budget(&ticket.id, 1).unwrap().status,
        "blocked_on_user"
    );
    store
        .write({
            let id = ticket.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET blocked_reason='budget',runs_used=max_runs WHERE id=?1",
                    [&id],
                )?;
                Ok(())
            }
        })
        .unwrap();
    assert_eq!(
        store.extend_ticket_budget(&ticket.id, 1).unwrap().status,
        "active"
    );
    assert_eq!(
        store
            .hub_ticket("hub", source.id, "title", json!({"goal":"work"}), 1)
            .unwrap()
            .id,
        ticket.id
    );
    assert!(store
        .hub_ticket("hub", source.id, "different", json!({"goal":"work"}), 1)
        .is_err());
    assert!(store
        .hub_ticket("hub", source.id, "title", json!({"goal":"different"}), 1)
        .is_err());
}

fn scoped_ticket(store: &Store) -> String {
    let source = store.hub_enqueue("hub", "expand-scope", "work").unwrap();
    let mandate = json!({"goal":"work","allowed_paths":["src/a.rs"],"expandable_paths":["lib"]});
    store
        .hub_ticket("hub", source.id, "title", mandate, 1)
        .unwrap()
        .id
}

/// Stands in for the path policy of polyclave-core, which depends on this
/// crate. The daemon tests run the real policy.
fn expand_scope(
    store: &Store,
    ticket: &str,
    paths: &[&str],
    epoch: Option<u64>,
) -> polyclave_store::Result<serde_json::Value> {
    let paths = paths.iter().map(|p| (*p).to_owned()).collect();
    let policy = |mandate: &serde_json::Value, paths: &[String]| {
        let mut grants = Vec::new();
        for path in paths {
            if mandate["allowed_paths"]
                .as_array()
                .unwrap()
                .contains(&json!(path))
            {
                continue;
            }
            if !path.starts_with("lib/") || path.ends_with("Cargo.toml") {
                return Err(Error::Refused(format!("refused {path}")));
            }
            grants.push((path.clone(), path.clone()));
        }
        Ok(grants)
    };
    let done = store.hub_ticket_expand_scope(
        ticket,
        paths,
        "needed".into(),
        "test".into(),
        epoch,
        policy,
    )?;
    Ok(serde_json::to_value(done)?)
}

fn mandate_and_changes(store: &Store, ticket: &str) -> (serde_json::Value, i64) {
    let ticket = ticket.to_owned();
    store
        .read(move |db| {
            let text: String = db.query_row(
                "SELECT mandate_json FROM tickets WHERE id=?1",
                [&ticket],
                |r| r.get(0),
            )?;
            let changes = db.query_row(
                "SELECT count(*) FROM change_log WHERE topic='ticket' AND entity_id=?1",
                [&ticket],
                |r| r.get(0),
            )?;
            Ok((serde_json::from_str(&text)?, changes))
        })
        .unwrap()
}

#[test]
fn expand_scope_records_an_audit_entry_and_an_event_once() {
    let (_dir, store) = fixture();
    let id = scoped_ticket(&store);
    let (_, changes) = mandate_and_changes(&store, &id);
    let done = expand_scope(&store, &id, &["lib/b.rs", "src/a.rs", "lib/b.rs"], Some(1)).unwrap();
    assert_eq!(done["before_paths"], json!(["src/a.rs"]));
    assert_eq!(done["after_paths"], json!(["src/a.rs", "lib/b.rs"]));
    assert_eq!(done["added_paths"], json!(["lib/b.rs"]));

    let (saved, after) = mandate_and_changes(&store, &id);
    assert_eq!(after, changes + 1);
    assert_eq!(saved["allowed_paths"], json!(["src/a.rs", "lib/b.rs"]));
    let audit = saved["scope_expansions"].as_array().unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["before_paths"], json!(["src/a.rs"]));
    assert_eq!(audit[0]["after_paths"], json!(["src/a.rs", "lib/b.rs"]));
    assert_eq!(audit[0]["added_paths"], json!(["lib/b.rs"]));
    assert_eq!(audit[0]["reason"], "needed");
    assert_eq!(audit[0]["source"], "test");
    assert!(audit[0]["recorded_at"].is_string());
    let event: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT payload_json FROM change_log ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let event: serde_json::Value = serde_json::from_str(&event).unwrap();
    assert_eq!(event["id"], json!(id));
    assert_eq!(event["scope_expansion"]["added_paths"], json!(["lib/b.rs"]));

    let again = expand_scope(&store, &id, &["lib/b.rs"], None).unwrap();
    assert_eq!(again["added_paths"], json!([]));
    assert_eq!(again["before_paths"], again["after_paths"]);
    assert_eq!(mandate_and_changes(&store, &id), (saved, after));

    // Work instructions show the new scope, not the rules or the audit.
    assert_eq!(
        store.hub_ticket_mandate(&id).unwrap().1,
        json!({"goal":"work","allowed_paths":["src/a.rs","lib/b.rs"]})
    );
}

#[test]
fn expand_scope_refuses_the_whole_request_without_a_write() {
    let (_dir, store) = fixture();
    let id = scoped_ticket(&store);
    let before = mandate_and_changes(&store, &id);
    for bad in ["lib/Cargo.toml", "other/a.rs"] {
        assert!(matches!(
            expand_scope(&store, &id, &["lib/b.rs", bad], None),
            Err(Error::Refused(_))
        ));
    }
    for paths in [&[][..], &[" "], &["lib/b.rs", ""]] {
        assert!(matches!(
            expand_scope(&store, &id, paths, None),
            Err(Error::Invalid(_))
        ));
    }
    assert!(matches!(
        expand_scope(&store, &id, &["lib/b.rs"], Some(2)),
        Err(Error::Refused(_))
    ));
    // The size limit of creation still holds.
    let long: Vec<_> = (0..20)
        .map(|n| format!("lib/{n}{}", "x".repeat(900)))
        .collect();
    let long: Vec<_> = long.iter().map(String::as_str).collect();
    assert!(matches!(
        expand_scope(&store, &id, &long, None),
        Err(Error::Refused(_))
    ));
    assert_eq!(mandate_and_changes(&store, &id), before);
}

#[test]
fn expand_scope_requires_an_active_ticket_and_no_pause() {
    let (_dir, store) = fixture();
    let id = scoped_ticket(&store);
    let before = mandate_and_changes(&store, &id);
    assert!(matches!(
        expand_scope(&store, "missing", &["lib/b.rs"], None),
        Err(Error::Missing(_))
    ));
    store.set_pause(true, None).unwrap();
    assert!(matches!(
        expand_scope(&store, &id, &["lib/b.rs"], None),
        Err(Error::Refused(_))
    ));
    store.set_pause(false, None).unwrap();
    for status in ["done", "cancelled", "blocked_on_user"] {
        store
            .write({
                let id = id.clone();
                move |db| {
                    db.execute(
                        "UPDATE tickets SET status=?2 WHERE id=?1",
                        [id, status.into()],
                    )?;
                    Ok(())
                }
            })
            .unwrap();
        assert!(matches!(
            expand_scope(&store, &id, &["lib/b.rs"], None),
            Err(Error::Refused(_))
        ));
    }
    assert_eq!(mandate_and_changes(&store, &id), before);
}

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    store.write(|db| {
        db.execute_batch("
            INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                VALUES('profile','Test','codex_cli','[]','now');
            INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                VALUES('hub','Hub','hub','repo','profile','test','now'),
                      ('worker','Worker','worker','repo','profile','test','now');
            INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                VALUES('ticket','hub','repo','Test','{}','explicit_user',1,'active','now','now');
            INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                VALUES('run','ticket','hub','worker','request','repo','codex','test','mirror','main','base','running',1,'now','now');
            INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
                VALUES('run',1,'agent/run/a1','worktree','running','now');
        ")?;
        Ok(())
    }).unwrap();
    (dir, store)
}

#[test]
fn pr_gate_reads_review_mode_from_ledger() {
    let (_dir, store) = fixture();
    let mut expected = Vec::new();
    for (mode, review_mode) in [
        (Some("off"), Some(ReviewMode::Off)),
        (
            Some("daily_heterogeneous"),
            Some(ReviewMode::DailyHeterogeneous),
        ),
        (None, None),
    ] {
        let gate = store
            .create_pr_gate_with_review_mode(
                NewPrGate {
                    run_id: "run".into(),
                    repo_slug: "owner/repo".into(),
                    branch: "agent/run".into(),
                    base_sha: "base".into(),
                    head_sha: "head".into(),
                    touched_paths: vec![],
                },
                mode.map(str::to_owned),
            )
            .unwrap();
        assert_eq!(store.pr_gate(&gate.id).unwrap().review_mode, review_mode);
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::Failed)
            .unwrap();
        expected.push((gate.id, review_mode));
    }
    let gates = store.list_pr_gates().unwrap();
    assert_eq!(gates.len(), expected.len());
    for (id, review_mode) in expected {
        assert_eq!(
            gates.iter().find(|gate| gate.id == id).unwrap().review_mode,
            review_mode
        );
    }
}

fn contenders<T: Send + 'static>(
    store: &Store,
    action: impl Fn(Store, usize) -> T + Send + Sync + 'static,
) -> [T; 2] {
    let start = Arc::new(Barrier::new(2));
    let action = Arc::new(action);
    [0, 1]
        .map(|i| {
            let (store, start, action) = (store.clone(), start.clone(), action.clone());
            std::thread::spawn(move || {
                start.wait();
                action(store, i)
            })
        })
        .map(|thread| thread.join().unwrap())
}

fn worker(db: &Connection, id: usize) -> polyclave_store::Result<()> {
    db.execute(
        "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
        VALUES('worker','run',1,'start','running','authorized','host','boot',?1,'now')",
        [format!("fixture-worker-{id}")],
    )?;
    Ok(())
}

#[test]
fn writer_serializes_run_and_session_locks_but_consult_does_not_acquire_them() {
    let (_dir, store) = fixture();
    let results = contenders(&store, |s, i| s.write(move |db| worker(db, i)));
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(Error::BusyError)))
            .count(),
        1
    );

    let results = contenders(&store, |s, i| {
        s.write(move |db| {
        db.execute(
            "INSERT INTO turns(session_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
            VALUES('hub','hub','running','authorized','host','boot',?1,'now')",
            [format!("fixture-hub-{i}")],
        )?;
        Ok(())
    })
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(Error::BusyError)))
            .count(),
        1
    );
    store.write(|db| {
        db.execute_batch("
            INSERT INTO turns(session_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                SELECT 'hub',id,'consult','running','authorized','host','boot','fixture-hub-consult','now'
                FROM turns WHERE mode='hub';
            INSERT INTO turns(session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                SELECT 'worker','run',1,id,'consult','running','authorized','host','boot','fixture-worker-consult','now'
                FROM turns WHERE mode='start';
        ")?;
        Ok(())
    }).unwrap();
    store
        .read(|db| {
            let active: i64 = db.query_row(
                "SELECT count(*) FROM turns WHERE status='running'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(active, 4);
            let journal: String = db.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            let timeout: u32 = db.pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
            assert_eq!(journal, "wal");
            assert_eq!(timeout, 5000);
            Ok(())
        })
        .unwrap();
}

#[test]
fn budget_and_non_lock_uniqueness_report_distinct_errors() {
    let (_dir, store) = fixture();
    let results = contenders(&store, |s, _| {
        s.write(|db| reserve_ticket(db, "ticket", "repo"))
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| matches!(r, Err(Error::BudgetExceededError)))
            .count(),
        1
    );
    let duplicate = store.write(|db| {
        db.execute_batch(
            "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
            VALUES('run',1,'other','other','running','now');",
        )?;
        Ok(())
    });
    assert!(matches!(duplicate, Err(Error::ConflictError)));
}

fn search(store: &Store, query: &str) -> Vec<String> {
    store
        .find_memory(MemoryFilter {
            repo: Some("repo"),
            query: Some(query),
            ..Default::default()
        })
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect()
}

#[test]
fn legacy_manual_receipts_stay_historical_without_rewriting_source_or_notes() {
    for source in [Some("user"), None, Some("agent")] {
        let (dir, store) = fixture();
        store.write(move |db| {
            worker(db, 0)?;
            db.execute_batch("
                UPDATE turns SET status='completed';
                UPDATE attempts SET status='completed';
                INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                    VALUES('run',1,1,1,'{\"sha\":\"candidate\"}','old');
                INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,evidence_json,status,created_by,source_run_id,created_at,updated_at)
                    VALUES('old','run','repo','receipt','historical','historical','{\"run_id\":\"run\",\"sha\":\"candidate\"}','verified','host','run','old','old'),
                          ('retry','run','repo','receipt','retryreason','retryreason','{\"run_id\":\"run\",\"sha\":null}','verified','host','run','old','old');
            ")?;
            db.execute("UPDATE runs SET status='done',accepted_attempt_id=1,result_source=?1,
                  resolution=CASE WHEN ?1='user' THEN 'accept' END,result_sha='candidate'", [source])?;
            Ok(())
        }).unwrap();
        for id in ["old", "retry"] {
            store
                .store_memory_embedding(id, &polyclave_store::local_embedding("historical"))
                .unwrap();
        }
        drop(store);
        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        let expected = if source == Some("agent") {
            vec!["old"]
        } else {
            vec![]
        };
        let visible = store.find_memory(Default::default()).unwrap();
        assert_eq!(
            store.read(Store::verified_memory_count).unwrap(),
            expected.len() as i64
        );
        assert_eq!(
            visible.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(search(&store, "historical"), expected);
        let vector = store
            .hybrid_search_memory(&polyclave_store::local_embedding("historical"), 10)
            .unwrap();
        assert_eq!(
            vector
                .iter()
                .map(|(m, _)| m.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        store.read(|db| {
            let preserved: i64 = db.query_row("SELECT COUNT(*) FROM memory_items
                WHERE status='verified' AND created_by='host' AND content IN ('historical','retryreason')
                AND updated_at='old' AND source_run_id='run'", [], |r|r.get(0))?;
            assert_eq!(preserved, 2);
            Ok(())
        }).unwrap();
    }
}

#[test]
fn fts5_syncs_insert_update_and_delete_and_candidate_never_becomes_visible() {
    let (_dir, store) = fixture();
    let turn = store
        .write(|db| {
            worker(db, 0)?;
            Ok(db.last_insert_rowid())
        })
        .unwrap();
    let candidate = store
        .propose_memory(
            turn,
            CandidateMemory {
                kind: MemoryKind::CodebaseFact,
                title: "candidateword".into(),
                content: "unverified worker observation".into(),
                tags: vec!["worker-tag".into()],
            },
        )
        .unwrap();
    assert_eq!(candidate.scope, MemoryScope::Project);
    assert_eq!(candidate.status, MemoryStatus::Candidate);
    assert_eq!(candidate.source_run_id.as_deref(), Some("run"));
    assert_eq!(candidate.source_turn_id, Some(turn));
    assert!(search(&store, "candidateword").is_empty());
    assert!(store
        .find_memory(MemoryFilter::default())
        .unwrap()
        .is_empty());
    store
        .write(|db| {
            Store::record_run_memory(db, "run", "repo", "verifiedword", Some("commit"))?;
            Ok(())
        })
        .unwrap();
    let indexed = search(&store, "verifiedword");
    assert_eq!(indexed.len(), 1);
    store.write(|db| {
        db.execute("UPDATE memory_items SET title='replacementword',content='replacementword' WHERE status='verified'", [])?;
        Ok(())
    }).unwrap();
    assert!(search(&store, "verifiedword").is_empty());
    assert_eq!(search(&store, "replacementword"), indexed);
    store
        .write(|db| {
            db.execute("DELETE FROM memory_items WHERE status='verified'", [])?;
            Ok(())
        })
        .unwrap();
    assert!(search(&store, "replacementword").is_empty());
}

#[test]
fn change_log_rejects_secret_fields_and_resyncs_at_pruned_or_future_cursor() {
    let (_dir, store) = fixture();
    let rejected = store.write(|db| {
        Store::append_change(
            db,
            ChangeTopic::Turn,
            "1",
            &json!({"nested":[{"mcp_token":"test-only"}]}),
        )
    });
    assert!(matches!(rejected, Err(Error::Invalid(_))));
    assert!(matches!(store.changes(Some(0)).unwrap(), Changes::Events(v) if v.is_empty()));
    store
        .write(|db| {
            for i in 1..=10_002 {
                Store::append_change(db, ChangeTopic::Run, "run", &json!({"index":i}))?;
            }
            Ok(())
        })
        .unwrap();
    for cursor in [0, 1, 10_003] {
        assert!(matches!(
            store.changes(Some(cursor)).unwrap(),
            Changes::ResyncRequired
        ));
    }
    let Changes::Events(events) = store.changes(Some(2)).unwrap() else {
        panic!("retained cursor")
    };
    assert_eq!(events.len(), 10_000);
    assert_eq!(events.first().unwrap().seq, 3);
    assert_eq!(events.last().unwrap().seq, 10_002);
}

#[test]
fn fts_multi_word_nul_safety_tag_bounds_and_hub_receipt_edge_cases() {
    let (_dir, store) = fixture();
    store.builtin_profiles().unwrap();
    store
        .write(|db| {
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('s1','hub','hub','repo-second','builtin-hub','default','now')", [])?;
            db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('w1','worker','worker','repo','builtin-hub','default','now')", [])?;
            db.execute("INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at) VALUES('t1','s1','repo','title','{}','explicit_user',3,0,'active','now','now')", [])?;
            db.execute("INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,vendor,instructions,repo_cwd,base_branch,base_sha,mirror_remote,status,current_attempt,max_attempts,created_at,updated_at) VALUES('r1','t1','s1','w1','req1','codex','do','repo','main','base','mirror','interrupted',1,3,'now','now')", [])?;
            db.execute("INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at) VALUES(91,'r1',1,'b','wt','interrupted','now')", [])?;
            db.execute("INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(91,'w1','r1',91,'start','running','authorized','h','b','tok','now')", [])?;
            Ok(())
        })
        .unwrap();

    // Tag bounds
    let too_many_tags = CandidateMemory {
        kind: MemoryKind::Constraint,
        title: "Title".into(),
        content: "Body".into(),
        tags: (0..33).map(|i| format!("t{i}")).collect(),
    };
    assert!(matches!(
        store.propose_memory(91, too_many_tags),
        Err(Error::Invalid(_))
    ));

    // FTS multi-word & embedded NUL safety
    store
        .write(|db| {
            Store::record_run_memory(db, "r1", "repo", "alpha middle omega", Some("sha"))?;
            Ok(())
        })
        .unwrap();
    let found = store
        .find_memory(MemoryFilter {
            query: Some("alpha\0omega"),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(found.len(), 1);

    // Wrong repo must not block active ticket
    assert!(matches!(
        store.hub_ticket_for_dispatch("s1", "t1", "other-repo"),
        Err(Error::ConflictError)
    ));
    assert!(store.hub_ticket_for_dispatch("s1", "t1", "repo").is_ok());

    // Retried attempts ending in same status still emit hub_worker_receipt,
    // and never_started re-queues host receipts.
    assert_eq!(
        store.hub_worker_receipt("r1").unwrap().as_deref(),
        Some("s1")
    );
    store
        .write(|db| {
            db.execute("UPDATE runs SET current_attempt=2 WHERE id='r1'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store.hub_worker_receipt("r1").unwrap().as_deref(),
        Some("s1")
    );

    let turn = store.hub_claim("s1", "h", "b").unwrap().unwrap();
    assert_eq!(turn.input.source, "host");
    store
        .hub_end_without_reply(turn.id, "never_started")
        .unwrap();
    let reclaimed = store.hub_claim("s1", "h", "b").unwrap().unwrap();
    assert_eq!(reclaimed.input.id, turn.input.id);
}

// ---- Stage 2: council, pr_gate, scm cursor and global pause ----------------

fn proposal(label: &str, vendor: Vendor, model: &str, hash: &str) -> NewProposal {
    NewProposal {
        label: label.into(),
        vendor,
        model: model.into(),
        payload: ProposalPayload {
            summary: format!("summary {label}"),
            touched_paths: vec!["src/lib.rs".into()],
            ..Default::default()
        },
        input_hash: hash.into(),
    }
}

fn new_council(store: &Store) -> polyclave_proto::CouncilDto {
    store
        .create_council(NewCouncil {
            ticket_id: Some("ticket".into()),
            repo_cwd: "repo".into(),
            level: CouncilLevel::Direction,
            preference: PlanningPreference::Balanced,
            prompt: "plan the change".into(),
        })
        .unwrap()
}

fn council_events(store: &Store) -> Vec<polyclave_proto::SseEnvelope> {
    let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
        panic!("events")
    };
    events
        .into_iter()
        .filter(|e| e.topic == ChangeTopic::Council)
        .collect()
}

#[test]
fn council_checkpoint_replay_is_idempotent_and_survives_reopen() {
    let (dir, store) = fixture();
    let council = new_council(&store);
    assert_eq!(council.status, CouncilStatus::Running);
    let first = store
        .record_council_checkpoint(&council.id, "fanout:0", "hash-a", json!({"step":1}))
        .unwrap();
    assert_eq!(first, json!({"step":1}));
    // Same input hash: replay returns the stored output, never overwrites it.
    let replay = store
        .record_council_checkpoint(&council.id, "fanout:0", "hash-a", json!({"step":2}))
        .unwrap();
    assert_eq!(replay, json!({"step":1}));
    // Different input for the same step is a conflict.
    assert!(matches!(
        store.record_council_checkpoint(&council.id, "fanout:0", "hash-b", json!({})),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.record_council_checkpoint("missing", "fanout:0", "hash-a", json!({})),
        Err(Error::NotFound)
    ));
    // Proposal insertion replays idempotently on the same input hash.
    store
        .add_council_proposal(&council.id, proposal("方案甲", Vendor::Codex, "m1", "h1"))
        .unwrap();
    let before = council_events(&store).len();
    store
        .add_council_proposal(&council.id, proposal("方案甲", Vendor::Codex, "m1", "h1"))
        .unwrap();
    assert_eq!(council_events(&store).len(), before);
    assert!(matches!(
        store.add_council_proposal(&council.id, proposal("方案甲", Vendor::Claude, "m2", "h2")),
        Err(Error::ConflictError)
    ));
    drop(store);
    let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
    let stored = reopened
        .council_checkpoint(&council.id, "fanout:0")
        .unwrap()
        .unwrap();
    assert_eq!(stored.input_hash, "hash-a");
    assert_eq!(stored.output, json!({"step":1}));
    assert!(reopened
        .council_checkpoint(&council.id, "other")
        .unwrap()
        .is_none());
    assert_eq!(reopened.council(&council.id).unwrap().proposals.len(), 1);
}

#[test]
fn council_proposals_stay_blind_until_decided_including_change_log() {
    let (_dir, store) = fixture();
    let council = new_council(&store);
    store
        .add_council_proposal(
            &council.id,
            proposal("方案甲", Vendor::Codex, "gpt-x", "h1"),
        )
        .unwrap();
    store
        .add_council_proposal(
            &council.id,
            proposal("方案乙", Vendor::Claude, "opus-y", "h2"),
        )
        .unwrap();
    let awaiting = store
        .update_council_status(
            &council.id,
            CouncilStatus::AwaitingUser,
            Some(vec!["level_direction".into()]),
        )
        .unwrap();
    assert_eq!(awaiting.escalation_reasons, vec!["level_direction"]);
    // Insertion order is preserved (not Unicode order of the labels).
    let labels: Vec<_> = awaiting
        .proposals
        .iter()
        .map(|p| p.label.as_str())
        .collect();
    assert_eq!(labels, ["方案甲", "方案乙"]);
    for blind in [&awaiting, &store.council(&council.id).unwrap()] {
        assert!(blind
            .proposals
            .iter()
            .all(|p| p.vendor.is_none() && p.model.is_none()));
    }
    for event in council_events(&store) {
        let text = event.payload.to_string();
        assert!(!text.contains("gpt-x") && !text.contains("opus-y"));
        assert!(!text.contains("\"codex\"") && !text.contains("\"claude\""));
    }
    // Decided is only reachable through resolve; unknown labels are refused.
    assert!(matches!(
        store.update_council_status(&council.id, CouncilStatus::Decided, None),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.resolve_council(&council.id, "方案丙", None),
        Err(Error::Invalid(_))
    ));
    let decided = store
        .resolve_council(&council.id, "方案乙", Some("smaller diff".into()))
        .unwrap();
    assert_eq!(decided.status, CouncilStatus::Decided);
    assert_eq!(decided.chosen_label.as_deref(), Some("方案乙"));
    assert!(decided.decided_at.is_some());
    assert_eq!(decided.proposals[0].vendor, Some(Vendor::Codex));
    assert_eq!(decided.proposals[1].model.as_deref(), Some("opus-y"));
    let last = council_events(&store).pop().unwrap();
    assert_eq!(last.payload["proposals"][1]["vendor"], "claude");
    // A decided council is closed.
    assert!(matches!(
        store.resolve_council(&council.id, "方案甲", None),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.add_council_proposal(&council.id, proposal("方案丙", Vendor::Agy, "m", "h3")),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.list_councils().unwrap().len(), 1);
}

fn review(sha: &str, verdict: ReviewVerdict) -> NewPrReview {
    NewPrReview {
        coverage: None,
        reviewer_vendor: Vendor::Claude,
        reviewer_model: "reviewer".into(),
        reviewed_sha: sha.into(),
        verdict,
        comments: "looks fine".into(),
        github_review_id: Some(7),
    }
}

#[test]
fn review_coverage_round_trips_through_ledger_and_dto() {
    use polyclave_proto::{ReviewCoverageChunkDto, ReviewCoverageDto, ReviewCoverageExcludedDto};
    let (dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "owner/repo".into(),
            branch: "agent/run".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec!["**".into()],
        })
        .unwrap();
    let coverage = ReviewCoverageDto {
        base_sha: "base".into(),
        head_sha: "head".into(),
        chunks: vec![ReviewCoverageChunkDto {
            index: 1,
            files: vec!["src/a".into()],
            bytes: 42,
            sha256: "digest".into(),
        }],
        excluded: vec![ReviewCoverageExcludedDto {
            path: "Cargo.lock".into(),
            reason: "lockfile".into(),
        }],
        total_files: 2,
    };
    let mut input = review("head", ReviewVerdict::Approve);
    input.coverage = Some(coverage.clone());
    store.record_pr_review(&gate.id, input).unwrap();
    drop(store);
    let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
    let result = reopened.pr_gate(&gate.id).unwrap();
    assert_eq!(result.reviews[0].coverage, Some(coverage.clone()));
    let dto: polyclave_proto::PrReviewDto =
        serde_json::from_str(&serde_json::to_string(&result.reviews[0]).unwrap()).unwrap();
    assert_eq!(dto.coverage, Some(coverage));
}

#[test]
fn rearming_requires_the_same_candidate_after_restart() {
    let (dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "owner/repo".into(),
            branch: "agent/run".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/pr/42")
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    let armed = store.arm_auto_merge(&gate.id, "head").unwrap().unwrap();
    drop(store);
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    assert!(matches!(
        store.record_pr_opened(&gate.id, 43, "https://example.invalid/pr/43"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.arm_auto_merge(&gate.id, "old"),
        Err(Error::ConflictError)
    ));
    assert_eq!(
        store.arm_auto_merge(&gate.id, "head").unwrap().unwrap(),
        armed
    );
    assert_eq!(
        store.pr_gate_remote_intent(&gate.id).unwrap().as_deref(),
        Some("enable")
    );
}

#[test]
fn pr_gate_auto_merge_ledger_and_pause_flag_persist_across_reopen() {
    let (dir, store) = fixture();
    assert!(!store.pause_state().unwrap().paused);
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "owner/repo".into(),
            branch: "agent/run".into(),
            base_sha: "base".into(),
            head_sha: "head1".into(),
            touched_paths: vec!["src/**".into()],
        })
        .unwrap();
    assert_eq!(gate.ticket_id, "ticket");
    assert_eq!(gate.status, PrGateStatus::Pending);
    assert!(!gate.auto_merge_armed);
    let violated = store
        .record_scope_violations(&gate.id, vec![".github/workflows/ci.yml".into()])
        .unwrap();
    assert_eq!(violated.status, PrGateStatus::ScopeViolation);
    store.record_scope_violations(&gate.id, vec![]).unwrap();
    store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/pr/42")
        .unwrap();
    // Reviews are pinned to the recorded head.
    assert!(matches!(
        store.record_pr_review(&gate.id, review("stale", ReviewVerdict::Approve)),
        Err(Error::ConflictError)
    ));
    store
        .record_pr_review(&gate.id, review("head1", ReviewVerdict::Revise))
        .unwrap();
    assert_eq!(store.begin_revise_round(&gate.id).unwrap().revise_rounds, 1);
    store.set_pr_head(&gate.id, "head2").unwrap();
    store
        .record_pr_review(&gate.id, review("head2", ReviewVerdict::Approve))
        .unwrap();
    assert!(matches!(
        store.set_pr_gate_status(&gate.id, PrGateStatus::AutoMergeArmed),
        Err(Error::Invalid(_))
    ));
    // Not approved yet, then stale head: arming is refused.
    assert!(matches!(
        store.arm_auto_merge(&gate.id, "head2"),
        Err(Error::ConflictError)
    ));
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    assert!(matches!(
        store.arm_auto_merge(&gate.id, "head1"),
        Err(Error::ConflictError)
    ));
    let armed = store.arm_auto_merge(&gate.id, "head2").unwrap().unwrap();
    assert!(armed.auto_merge_armed);
    assert_eq!(armed.status, PrGateStatus::AutoMergeArmed);
    assert_eq!(armed.reviews.len(), 2);
    // Armed gates refuse head moves and generic transitions.
    assert!(matches!(
        store.set_pr_head(&gate.id, "head3"),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.set_pr_gate_status(&gate.id, PrGateStatus::Reviewing),
        Err(Error::ConflictError)
    ));
    let paused = store.set_pause(true, Some("user pause".into())).unwrap();
    assert!(paused.paused);

    // Simulated crash: the ledger and the pause flag survive.
    drop(store);
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    let pause = store.pause_state().unwrap();
    assert!(pause.paused);
    assert_eq!(pause.reason.as_deref(), Some("user pause"));
    let in_flight = store.armed_pr_gates().unwrap();
    assert_eq!(in_flight.len(), 1);
    assert_eq!(in_flight[0].id, gate.id);
    assert_eq!(in_flight[0].head_sha, "head2");
    let revoked = store
        .disarm_auto_merge(&gate.id, "head2", PrGateStatus::Paused)
        .unwrap();
    assert!(!revoked.auto_merge_armed);
    assert!(store.armed_pr_gates().unwrap().is_empty());
    // New arming is refused while paused, and nothing is armed: the pause flag is
    // read inside the same write transaction as the armed bit.
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    assert!(store.arm_auto_merge(&gate.id, "head2").unwrap().is_none());
    assert!(store.armed_pr_gates().unwrap().is_empty());
    assert!(!store.pr_gate(&gate.id).unwrap().auto_merge_armed);
    assert_eq!(store.pr_gate_remote_intent(&gate.id).unwrap(), None);
    assert!(!store.set_pause(false, None).unwrap().paused);
    store.arm_auto_merge(&gate.id, "head2").unwrap().unwrap();
    let merged = store
        .set_pr_gate_status(&gate.id, PrGateStatus::Merged)
        .unwrap();
    assert!(!merged.auto_merge_armed);
    assert_eq!(store.list_pr_gates().unwrap().len(), 1);

    // Every mutation is on the change log, in order, with monotonic seq.
    let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
        panic!("events")
    };
    let topics: Vec<_> = events.iter().map(|e| e.topic).collect();
    assert!(topics.contains(&ChangeTopic::PrGate));
    assert_eq!(
        topics.iter().filter(|t| **t == ChangeTopic::Pause).count(),
        2
    );
    assert!(events.windows(2).all(|w| w[0].seq < w[1].seq));
    assert_eq!(events.last().unwrap().payload["status"], "merged");
}

#[test]
fn scm_cursor_upserts_and_change_log_rejects_github_tokens() {
    let (_dir, store) = fixture();
    assert!(store.scm_cursor("owner/repo", 42).unwrap().is_none());
    let mut cursor = ScmCursor {
        repo_slug: "owner/repo".into(),
        pr_number: 42,
        last_event_etag: Some("W/\"1\"".into()),
        last_check_sha: Some("head1".into()),
        last_comment_id: Some(10),
    };
    store.save_scm_cursor(cursor.clone()).unwrap();
    cursor.last_comment_id = Some(11);
    cursor.last_event_etag = None;
    store.save_scm_cursor(cursor.clone()).unwrap();
    assert_eq!(store.scm_cursor("owner/repo", 42).unwrap(), Some(cursor));
    for key in ["bot_token", "reviewer_token"] {
        let rejected = store.write(move |db| {
            Store::append_change(db, ChangeTopic::PrGate, "g", &json!({ key: "test-only" }))
        });
        assert!(matches!(rejected, Err(Error::Invalid(_))));
    }
}

#[test]
fn stage3_pairing_revocation_mesh_and_notifications_are_durable() {
    use polyclave_proto::{ClientKind, MeshNodeStatus, NotificationChannelKind};
    use polyclave_store::stage3::{NewMeshNode, NewNotificationChannel};

    let (_dir, store) = fixture();
    let (ticket, secret) = store
        .create_pairing_ticket(ClientKind::Ios, "Dust iPhone", 600)
        .unwrap();
    assert!(ticket.used_at.is_none());

    // Exchange once succeeds; replay fails with ConflictError.
    let (device, raw_token) = store
        .exchange_pairing_ticket(&secret, Some("dust@tailnet".into()))
        .unwrap();
    assert!(matches!(
        store.exchange_pairing_ticket(&secret, Some("dust@tailnet".into())),
        Err(Error::ConflictError)
    ));

    // Dual-identity check: matching peer passes, mismatched peer fails.
    assert!(store
        .verify_device_token(&raw_token, Some("dust@tailnet"))
        .unwrap()
        .is_some());
    assert!(store
        .verify_device_token(&raw_token, Some("other@tailnet"))
        .unwrap()
        .is_none());

    // Expired ticket is rejected.
    let (exp_ticket, exp_secret) = store
        .create_pairing_ticket(ClientKind::Android, "Expired Phone", 60)
        .unwrap();
    store
        .write(move |db| {
            db.execute(
                "UPDATE pairing_tickets SET expires_at='2020-01-01T00:00:00.000Z' WHERE id=?1",
                [&exp_ticket.id],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        store.exchange_pairing_ticket(&exp_secret, None),
        Err(Error::ConflictError)
    ));

    // Instant revocation invalidates token and emits ChangeTopic::Device without secrets.
    let revoked = store.revoke_paired_device(&device.id).unwrap();
    assert!(revoked.revoked_at.is_some());
    assert!(store
        .verify_device_token(&raw_token, Some("dust@tailnet"))
        .unwrap()
        .is_none());

    // Mesh node & notification channel CRUD.
    let node = store
        .upsert_mesh_node(NewMeshNode {
            id: "node-win".into(),
            name: "Win Workstation".into(),
            endpoint: "http://100.64.0.12:4311".into(),
            os_family: "windows".into(),
            allowed_repos: vec!["/repo".into()],
            allowed_actions: vec!["worker_run".into()],
            status: MeshNodeStatus::Online,
        })
        .unwrap();
    assert_eq!(store.list_mesh_nodes().unwrap().len(), 1);
    let rev_node = store.revoke_mesh_node(&node.id).unwrap();
    assert_eq!(rev_node.status, MeshNodeStatus::Revoked);
    assert!(rev_node.allowed_actions.is_empty());

    let ch = store
        .upsert_notification_channel(NewNotificationChannel {
            id: None,
            kind: NotificationChannelKind::Ntfy,
            label: "Private ntfy".into(),
            endpoint: "http://127.0.0.1:8090".into(),
            topic: "polyclave".into(),
            enabled: true,
        })
        .unwrap();
    assert_eq!(store.list_notification_channels().unwrap().len(), 1);
    store.delete_notification_channel(&ch.id).unwrap();
    assert!(store.list_notification_channels().unwrap().is_empty());

    let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
        panic!("events");
    };
    let serialized = serde_json::to_string(&events).unwrap();
    assert!(!serialized.contains(&secret));
    assert!(!serialized.contains(&raw_token));
}

#[test]
fn stage4_cua_mutex_hybrid_memory_evolution_and_skills_work() {
    use polyclave_proto::{EvolutionKind, EvolutionStatus};
    use polyclave_store::stage4::{NewEvolutionSuggestion, NewLocalSkill};

    let (_dir, store) = fixture();

    // Hybrid semantic search on verified memory_items.embedding_blob.
    store
        .write(|db| {
            worker(db, 0)?;
            Store::record_run_memory(db, "run", "repo", "Use Rustls without OpenSSL", None)
        })
        .unwrap();
    let m1 = store
        .find_memory(MemoryFilter::default())
        .unwrap()
        .pop()
        .unwrap();
    store
        .store_memory_embedding(&m1.id, &[1.0, 0.0, 0.0])
        .unwrap();
    let hits = store.hybrid_search_memory(&[1.0, 0.0, 0.0], 5).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0.id, m1.id);

    // Evolution suggestion lifecycle + rollback.
    let sug = store
        .create_evolution_suggestion(NewEvolutionSuggestion {
            kind: EvolutionKind::Routing,
            title: "Prefer Flash".into(),
            rationale: "Lower latency on simple triage".into(),
            payload_json: json!({"default": "deepseek-flash"}),
            supersedes_id: None,
        })
        .unwrap();
    let applied = store
        .set_evolution_status(&sug.id, EvolutionStatus::Applied)
        .unwrap();
    assert_eq!(applied.status, EvolutionStatus::Applied);
    let rolled = store
        .set_evolution_status(&sug.id, EvolutionStatus::RolledBack)
        .unwrap();
    assert_eq!(rolled.status, EvolutionStatus::RolledBack);

    // Teach-Once versioned local skills & rollback.
    let v1 = store
        .save_local_skill(NewLocalSkill {
            name: "verify-rust".into(),
            description: "Run fmt, clippy, test".into(),
            body_md: "# Verify\nRun cargo test".into(),
            synced_vendors: vec![Vendor::Codex, Vendor::Claude],
        })
        .unwrap();
    assert_eq!(v1.version, 1);
    let v2 = store
        .save_local_skill(NewLocalSkill {
            name: "verify-rust".into(),
            description: "Run fmt, clippy, test v2".into(),
            body_md: "# Verify v2\nRun cargo clippy && cargo test".into(),
            synced_vendors: vec![Vendor::Codex, Vendor::Claude, Vendor::Agy],
        })
        .unwrap();
    assert_eq!(v2.version, 2);
    assert_eq!(v2.supersedes_id.as_deref(), Some(v1.id.as_str()));
    let back = store.rollback_local_skill(&v2.id).unwrap();
    assert_eq!(back.id, v1.id);
    assert!(back.enabled);

    // Community opt-in defaults to false.
    assert!(!store.community_opt_in().unwrap());
    assert!(store.set_community_opt_in(true).unwrap());
}

#[test]
fn memory_auto_embeds_and_fuses_fts_with_semantic_search() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            worker(db, 0)?;
            Store::record_run_memory(db, "run", "repo", "Use rustls without openssl", None)
        })
        .unwrap();

    // Auto-populated embedding_blob is present immediately on verified memory.
    let has_blob: bool = store
        .read(|db| {
            db.query_row(
                "SELECT embedding_blob IS NOT NULL FROM memory_items WHERE repo_cwd='repo' LIMIT 1",
                [],
                |r| r.get(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert!(has_blob);

    // Exact FTS match works.
    let fts_hits = store
        .find_memory(MemoryFilter {
            repo: Some("repo"),
            query: Some("rustls"),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(fts_hits.len(), 1);

    // Morphological / trigram-similar query that FTS5 alone misses still matches via hybrid fusion.
    let sem_hits = store
        .find_memory(MemoryFilter {
            repo: Some("repo"),
            query: Some("rustlss openssll"),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(sem_hits.len(), 1);

    // Unrelated query still returns empty.
    let miss = store
        .find_memory(MemoryFilter {
            repo: Some("repo"),
            query: Some("zzzz_qqqq_xxxx"),
            ..Default::default()
        })
        .unwrap();
    assert!(miss.is_empty());
}

#[test]
fn run_origin_snapshot_migrates_from_v9_keeps_the_first_snapshot_and_survives_reopen() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    drop(store);
    // Turn the database back into a version-9 ledger, as an existing install has.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch("DROP TABLE run_publish_origins; PRAGMA user_version=9;")
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store
            .read(|db| Ok(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?))
            .unwrap(),
        11
    );
    // A Run admitted before snapshots existed has none.
    assert_eq!(store.run_origin_snapshot("run").unwrap(), None);

    let first = OriginSnapshot {
        urls: vec!["https://github.com/org/repo.git".into()],
        push_urls: vec![],
    };
    store
        .record_run_origin_snapshot("run", first.clone())
        .unwrap();
    // A later change of origin never replaces the admission snapshot.
    store
        .record_run_origin_snapshot(
            "run",
            OriginSnapshot {
                urls: vec!["https://github.com/evil/repo.git".into()],
                push_urls: vec![],
            },
        )
        .unwrap();
    assert_eq!(
        store.run_origin_snapshot("run").unwrap(),
        Some(first.clone())
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.run_origin_snapshot("run").unwrap(), Some(first));
}

#[test]
fn migration_merges_duplicate_hubs() {
    let (dir, store) = fixture();
    drop(store);
    let path = dir.path().join("state.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("DROP INDEX idx_sessions_one_hub_per_repo; PRAGMA user_version=10;
        UPDATE sessions SET created_at='a' WHERE id='hub';
        INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('h2','Hub','hub','repo','profile','test','b'),('w2','Worker','worker','repo','profile','test','b');
        INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t2','h2','repo','T','{}','explicit_user','active','now','now');
        INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at) VALUES('r2','t2','h2','w2','request','repo','codex','x','m','main','sha','pending','now','now');
        INSERT INTO messages(id,session_id,source,text,created_at) VALUES(101,'hub','user','a','now'),(102,'h2','user','b','now');
        INSERT INTO hub_input_requests VALUES('hub','same',101),('h2','same',102);
        INSERT INTO remote_dispatches(hub_session_id,request_id,node_id,ticket_id,outcome,created_at,updated_at) VALUES('hub','same','n','ticket','reserved','now','now'),('h2','same','n','t2','reserved','now','now');
        INSERT INTO hub_provider_threads(session_id,profile_id,agent_thread_id,updated_at) VALUES('hub','profile','a','now'),('h2','profile','b','now');
        INSERT INTO hub_thread_ack VALUES('hub','profile',101),('h2','profile',102);
        INSERT INTO turns(session_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES('hub','hub','running','authorized','h','b','tok1','now'),('h2','hub','running','authorized','h','b','tok2','now');").unwrap();
    drop(db);
    let store = Store::open(&path).unwrap();
    store.read(|db| {
        for (table, column) in [("messages","session_id"),("turns","session_id"),("tickets","hub_session_id"),("runs","hub_session_id"),("hub_input_requests","session_id"),("remote_dispatches","hub_session_id")] {
            let count: i64 = db.query_row(&format!("SELECT count(*) FROM {table} WHERE {column}='h2'"), [], |r| r.get(0))?;
            assert_eq!(count, 0, "{table}");
            let count: i64 = db.query_row(&format!("SELECT count(*) FROM {table} WHERE {column}='hub'"), [], |r| r.get(0))?;
            assert_eq!(count, 2, "{table}");
        }
        assert_eq!(db.query_row("SELECT request_id FROM runs WHERE id='r2'", [], |r| r.get::<_,String>(0))?, "h2:request");
        for (table, column) in [("runs","hub_session_id"),("hub_input_requests","session_id"),("remote_dispatches","hub_session_id")] {
            let count: i64 = db.query_row(&format!("SELECT count(*) FROM {table} WHERE {column}='hub' AND request_id LIKE 'h2:%'"), [], |r| r.get(0))?;
            assert_eq!(count, 1, "{table}");
        }
        assert_eq!(db.query_row("SELECT count(*) FROM hub_thread_ack", [], |r| r.get::<_,i64>(0))?, 1);
        assert_eq!(db.query_row("SELECT count(*) FROM hub_provider_threads", [], |r| r.get::<_,i64>(0))?, 1);
        assert_eq!(db.query_row("SELECT count(*) FROM turns WHERE session_id='hub' AND status='interrupted' AND end_reason='host_lost' AND ended_at IS NOT NULL", [], |r| r.get::<_,i64>(0))?, 1);
        assert_eq!(db.query_row("SELECT count(*) FROM sessions WHERE role='hub'", [], |r| r.get::<_,i64>(0))?, 1);
        assert!(db.execute("INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('h3','Hub','hub','repo','profile','test','now')", []).is_err());
        Ok(())
    }).unwrap();
}

#[test]
fn mesh_concurrency_column_upgrades_an_existing_ledger_with_default_three() {
    use polyclave_proto::MeshNodeStatus;
    use polyclave_store::stage3::NewMeshNode;
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    store
        .upsert_mesh_node(NewMeshNode {
            id: "node-a".into(),
            name: "Node A".into(),
            endpoint: "http://127.0.0.1:1".into(),
            os_family: "linux".into(),
            allowed_repos: vec!["repo".into()],
            allowed_actions: vec!["worker_run".into()],
            status: MeshNodeStatus::Online,
        })
        .unwrap();
    drop(store);
    // An install from before the cap has neither the column nor the table.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "DROP TABLE mesh_admissions;
             ALTER TABLE mesh_nodes DROP COLUMN max_concurrent_runs;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let limit = store.mesh_node_limit("node-a").unwrap();
    assert_eq!((limit.max_concurrent_runs, limit.active_runs), (3, 0));

    // The owner's value persists across reopen; out-of-range values are refused.
    assert!(matches!(
        store.set_mesh_node_concurrency("node-a", 0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.set_mesh_node_concurrency("node-a", 17),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.set_mesh_node_concurrency("node-missing", 2),
        Err(Error::NotFound)
    ));
    store.set_mesh_node_concurrency("node-a", 16).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.mesh_node_limit("node-a").unwrap().max_concurrent_runs,
        16
    );
}

#[test]
fn test_results_are_keyed_by_sha_and_never_borrow_another_commit() {
    use polyclave_proto::{TestResultSource, TestStatus};
    use polyclave_store::NewTestResult;

    let (_dir, store) = fixture();
    let older = "a".repeat(40);
    let current = "b".repeat(40);
    let claim = NewTestResult {
        run_id: "run".into(),
        sha: current.clone(),
        source: TestResultSource::WorkerClaim,
        name: String::new(),
        check_id: String::new(),
        status: TestStatus::Passed,
        summary: "cargo test: 12 passed".into(),
    };
    let ci = NewTestResult {
        run_id: "run".into(),
        sha: current.clone(),
        source: TestResultSource::Ci,
        name: "ci/rust-test".into(),
        check_id: "101".into(),
        status: TestStatus::Pending,
        summary: "ci/rust-test: queued".into(),
    };
    store.record_test_results(vec![claim, ci.clone()]).unwrap();

    // A row for an older commit is recorded and stays separate.
    store
        .record_test_result(NewTestResult {
            run_id: "run".into(),
            sha: older.clone(),
            source: TestResultSource::Ci,
            name: "ci/rust-test".into(),
            check_id: "101".into(),
            status: TestStatus::Failed,
            summary: "ci/rust-test: failure".into(),
        })
        .unwrap();

    let rows = store.test_results_for_sha("run", &current).unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    // Host checks lead; the Worker's claim never comes first.
    assert_eq!(rows[0].source, TestResultSource::Ci);
    assert_eq!(rows[0].status, TestStatus::Pending);
    assert_eq!(rows[1].source, TestResultSource::WorkerClaim);
    assert_eq!(rows[1].status, TestStatus::Passed);
    assert!(rows.iter().all(|r| r.sha == current));

    // The same check moving to completed replaces only its own row.
    store
        .record_test_result(NewTestResult {
            status: TestStatus::Passed,
            summary: "ci/rust-test: success".into(),
            ..ci
        })
        .unwrap();
    let rows = store.test_results_for_sha("run", &current).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].status, TestStatus::Passed);
    assert_eq!(rows[0].summary, "ci/rust-test: success");

    // The older commit keeps its own (failed) row and is never mixed in.
    let older_rows = store.test_results_for_sha("run", &older).unwrap();
    assert_eq!(older_rows.len(), 1);
    assert_eq!(older_rows[0].status, TestStatus::Failed);

    // Nothing is recorded for an unrelated SHA.
    assert!(store
        .test_results_for_sha("run", &"c".repeat(40))
        .unwrap()
        .is_empty());
}

#[test]
fn test_results_reject_a_bad_sha_empty_summary_or_unknown_run() {
    use polyclave_proto::{TestResultSource, TestStatus};
    use polyclave_store::NewTestResult;

    let (_dir, store) = fixture();
    let good = NewTestResult {
        run_id: "run".into(),
        sha: "d".repeat(40),
        source: TestResultSource::Ci,
        name: "ci/test".into(),
        check_id: "101".into(),
        status: TestStatus::Failed,
        summary: "ci/test: failure".into(),
    };
    assert!(matches!(
        store.record_test_result(NewTestResult {
            sha: "D".repeat(40),
            ..good.clone()
        }),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.record_test_result(NewTestResult {
            summary: "  ".into(),
            ..good.clone()
        }),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        store.record_test_result(NewTestResult {
            run_id: "missing".into(),
            ..good
        }),
        Err(Error::NotFound)
    ));
}

#[test]
fn run_test_sha_prefers_the_verified_result_and_falls_back_to_observed() {
    let (_dir, store) = fixture();
    assert_eq!(store.run_test_sha("run").unwrap(), None);

    let observed = "e".repeat(40);
    let verified = "f".repeat(40);
    let observed_write = observed.clone();
    store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET observed_sha=?1 WHERE id='run'",
                [&observed_write],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store.run_test_sha("run").unwrap().as_deref(),
        Some(observed.as_str())
    );

    let verified_write = verified.clone();
    store
        .write(move |db| {
            db.execute(
                "UPDATE runs SET result_sha=?1 WHERE id='run'",
                [&verified_write],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store.run_test_sha("run").unwrap().as_deref(),
        Some(verified.as_str()),
        "a verified result always wins over the observed tip"
    );
}

#[test]
fn test_results_table_upgrades_without_moving_the_schema_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    let store = Store::open(&path).unwrap();
    let version: i64 = store
        .read(|db| Ok(db.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(version, 11);
    // Reopening runs the additive step again and must stay harmless.
    drop(store);
    let store = Store::open(&path).unwrap();
    let columns: i64 = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM pragma_table_info('test_results')",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    // `check_id` is the fifth key column: the stable check identifier that keeps
    // two same-named checks from different sources apart.
    assert_eq!(columns, 8);
}

#[test]
fn external_hub_input_is_marked_as_an_observation_and_user_input_is_not() {
    let (_dir, store) = fixture();
    let user = store.hub_enqueue("hub", "u1", "carry on").unwrap();
    let observed = store
        .hub_enqueue_external("hub", "scm:org/repo:7:comment:1", "PR #7 comment by alice")
        .unwrap();
    assert_eq!(user.source, "user");
    assert_eq!(user.metadata, None);
    assert_eq!(observed.source, "host");
    assert_eq!(
        observed.metadata,
        Some(json!({"kind": polyclave_store::HOST_OBSERVATION_KIND}))
    );
    // Repeating the same observation is idempotent and keeps its marker.
    let again = store
        .hub_enqueue_external("hub", "scm:org/repo:7:comment:1", "PR #7 comment by alice")
        .unwrap();
    assert_eq!(again.id, observed.id);
    assert_eq!(again.metadata, observed.metadata);
    // An external event can never stand as a Ticket's basis message.
    assert!(matches!(
        store.hub_ticket("hub", observed.id, "from a comment", json!({}), 1),
        Err(Error::ConflictError)
    ));
}

#[test]
fn attempt_from_sha_upgrades_an_existing_ledger_without_moving_the_schema_version() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    let version: i64 = store
        .read(|db| Ok(db.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(version, 11);
    drop(store);
    // A ledger written before revisions has the Attempt row but no start commit.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "ALTER TABLE attempts DROP COLUMN from_sha;
             INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
             VALUES(501,'run',8,'agent/run/a8','wt','completed','now');",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.attempt_from_sha(501).unwrap(), None);
    store
        .write(|db| {
            db.execute(
                "INSERT INTO attempts(id,run_id,attempt_no,from_sha,branch,worktree_path,status,created_at)
                 VALUES(502,'run',9,'deadbeef','agent/run/a9','wt2','prepared','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        store.attempt_from_sha(502).unwrap().as_deref(),
        Some("deadbeef")
    );
    assert!(
        store.attempt_from_sha(999).is_err(),
        "a missing Attempt is an error"
    );
    // Reopening runs the additive step again and must stay harmless.
    drop(store);
    let store = Store::open(&path).unwrap();
    let version: i64 = store
        .read(|db| Ok(db.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(version, 11);
}

#[test]
fn pr_gate_status_detail_column_upgrades_existing_ledger() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    drop(store);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("ALTER TABLE pr_gates DROP COLUMN status_detail;")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        let (count, version): (i64, i64) = store.read(|db| Ok((
            db.query_row("SELECT count(*) FROM pragma_table_info('pr_gates') WHERE name='status_detail'", [], |r| r.get(0))?,
            db.query_row("PRAGMA user_version", [], |r| r.get(0))?,
        ))).unwrap();
        assert_eq!((count, version), (1, 11));
    }
}

#[test]
fn remote_intent_column_upgrades_an_existing_ledger_without_moving_the_schema_version() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    drop(store);
    // A ledger written before the intent column: auto-merge arming had no record
    // of the remote call it was about to make.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch("ALTER TABLE pr_gates DROP COLUMN remote_intent;")
            .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let present: i64 = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM pragma_table_info('pr_gates') WHERE name='remote_intent'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(present, 1);
    let version: i64 = store
        .read(|db| Ok(db.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(version, 11);
    // Reopening runs the additive step again and must stay harmless.
    drop(store);
    let store = Store::open(&path).unwrap();
    assert!(!store.pause_state().unwrap().paused);
}

#[test]
fn same_named_checks_from_different_sources_keep_their_own_rows() {
    use polyclave_proto::{TestResultSource, TestStatus};
    use polyclave_store::NewTestResult;

    let (_dir, store) = fixture();
    let sha = "e".repeat(40);
    let check = |id: &str, status: TestStatus| NewTestResult {
        run_id: "run".into(),
        sha: sha.clone(),
        source: TestResultSource::Ci,
        name: "build".into(),
        check_id: id.into(),
        status,
        summary: format!("build: {id}"),
    };
    // Two different apps both report a check called "build".
    let changes = store
        .record_test_results(vec![
            check("11", TestStatus::Passed),
            check("22", TestStatus::Failed),
        ])
        .unwrap();
    assert_eq!(changes.len(), 2, "both are first sightings: {changes:?}");
    let rows = store.test_results_for_sha("run", &sha).unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().any(|r| r.status == TestStatus::Passed));
    assert!(rows.iter().any(|r| r.status == TestStatus::Failed));

    // Updating one leaves the other exactly as it was.
    let changes = store
        .record_test_results(vec![check("11", TestStatus::Failed)])
        .unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].check_id, "11");
    assert_eq!(changes[0].from, Some(TestStatus::Passed));
    assert_eq!(changes[0].to, TestStatus::Failed);
    let rows = store.test_results_for_sha("run", &sha).unwrap();
    assert_eq!(rows.len(), 2);

    // Re-recording an unchanged row reports no change at all.
    assert!(store
        .record_test_results(vec![check("22", TestStatus::Failed)])
        .unwrap()
        .is_empty());
}

#[test]
fn a_ledger_with_rows_upgrades_to_the_check_id_key_without_losing_them() {
    use polyclave_proto::{TestResultSource, TestStatus};
    use polyclave_store::NewTestResult;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    let sha = "f".repeat(40);
    {
        let store = Store::open(&path).unwrap();
        store
            .write(|db| {
                db.execute_batch(
                    "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                     VALUES('p','test','codex_cli','[]','now');
                     INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('hub','Hub','hub','repo','p','test','now');
                     INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('worker','Worker','worker','repo','p','test','now');
                     INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                     VALUES('ticket','hub','repo','Test','{}','explicit_user',1,'active','now','now');
                     INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                        mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                     VALUES('run','ticket','hub','worker','request','repo','codex','test','mirror','main','base','running',1,'now','now');",
                )?;
                Ok(())
            })
            .unwrap();
        store
            .record_test_results(vec![
                NewTestResult {
                    run_id: "run".into(),
                    sha: sha.clone(),
                    source: TestResultSource::Ci,
                    name: "build".into(),
                    check_id: "11".into(),
                    status: TestStatus::Failed,
                    summary: "build: failure".into(),
                },
                NewTestResult {
                    run_id: "run".into(),
                    sha: sha.clone(),
                    source: TestResultSource::WorkerClaim,
                    name: String::new(),
                    check_id: String::new(),
                    status: TestStatus::Passed,
                    summary: "cargo test: ok".into(),
                },
            ])
            .unwrap();
    }
    // Rebuild the table as a pre-`check_id` ledger would have it, keeping rows.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "ALTER TABLE test_results RENAME TO test_results_now;
             CREATE TABLE test_results(
               run_id      TEXT NOT NULL REFERENCES runs(id),
               sha         TEXT NOT NULL,
               source      TEXT NOT NULL CHECK (source IN ('worker_claim','host_run','ci')),
               name        TEXT NOT NULL DEFAULT '',
               status      TEXT NOT NULL CHECK (status IN ('passed','failed','pending')),
               summary     TEXT NOT NULL,
               recorded_at TEXT NOT NULL,
               PRIMARY KEY(run_id, sha, source, name));
             INSERT INTO test_results SELECT run_id,sha,source,name,status,summary,recorded_at
               FROM test_results_now;
             DROP TABLE test_results_now;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let rows = store.test_results_for_sha("run", &sha).unwrap();
    assert_eq!(rows.len(), 2, "no row was lost in the rebuild: {rows:?}");
    assert!(rows
        .iter()
        .any(|r| r.name == "build" && r.status == TestStatus::Failed));
    assert!(rows
        .iter()
        .any(|r| r.source == TestResultSource::WorkerClaim && r.status == TestStatus::Passed));
    // The rebuilt rows carry no check id, so a later CI row with an id is a new
    // row rather than an overwrite.
    store
        .record_test_result(NewTestResult {
            run_id: "run".into(),
            sha: sha.clone(),
            source: TestResultSource::Ci,
            name: "build".into(),
            check_id: "22".into(),
            status: TestStatus::Passed,
            summary: "build: success".into(),
        })
        .unwrap();
    assert_eq!(store.test_results_for_sha("run", &sha).unwrap().len(), 3);
}

#[test]
fn pr_gates_gains_the_awaiting_state_and_keeps_its_rows_and_reviews() {
    use polyclave_proto::PrGateStatus;

    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    let gate = store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feat/x".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec!["src/**".into()],
        })
        .unwrap();
    store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
        .unwrap();
    store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "sonnet".into(),
                reviewed_sha: "head".into(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "Clean".into(),
                github_review_id: Some(7),
            },
        )
        .unwrap();
    drop(store);

    // Rewrite the ledger the way it looked before this state existed: the CHECK
    // does not accept `awaiting_human_approval`, and no column changes.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE pr_gates_old (
               id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id),
               ticket_id TEXT NOT NULL REFERENCES tickets(id), repo_slug TEXT NOT NULL,
               branch TEXT NOT NULL, base_sha TEXT NOT NULL, head_sha TEXT NOT NULL,
               pr_number INTEGER, pr_url TEXT,
               status TEXT NOT NULL CHECK (status IN ('pending','scope_violation','reviewing','revise_requested',
                    'approved','auto_merge_armed','merged','escalated','paused','failed')),
               touched_paths_json TEXT NOT NULL DEFAULT '[]',
               scope_violations_json TEXT NOT NULL DEFAULT '[]',
               revise_rounds INTEGER NOT NULL DEFAULT 0,
               auto_merge_armed INTEGER NOT NULL DEFAULT 0,
               remote_intent TEXT,
               created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
             INSERT INTO pr_gates_old SELECT id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,touched_paths_json,scope_violations_json,revise_rounds,auto_merge_armed,remote_intent,created_at,updated_at FROM pr_gates;
             CREATE TEMP TABLE reviews_parked AS SELECT * FROM pr_reviews;
             DELETE FROM pr_reviews;
             DROP TABLE pr_gates;
             ALTER TABLE pr_gates_old RENAME TO pr_gates;
             INSERT INTO pr_reviews SELECT * FROM reviews_parked;
             DROP TABLE reviews_parked;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    // The rebuild kept the gate and the review, and the new state is accepted.
    let gate = store.pr_gate(&gate.id).unwrap();
    assert_eq!(gate.reviews.len(), 1, "{gate:?}");
    assert_eq!(gate.pr_number, Some(42));
    let approved = store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    assert_eq!(approved.status, PrGateStatus::Approved);
    let waiting = store.await_human_approval(&gate.id, "head").unwrap();
    assert_eq!(waiting.status, PrGateStatus::AwaitingHumanApproval);
    assert!(!waiting.auto_merge_armed);
    // Arming from the wait is refused (the gate is not `approved`): only a
    // person's approval of this SHA may arm it.
    assert!(store.arm_auto_merge(&gate.id, "head").is_err());
    let approved = store.approve_pr_gate(&gate.id, "head").unwrap();
    assert_eq!(approved.status, PrGateStatus::Approved);
    assert!(store
        .arm_auto_merge(&gate.id, "head")
        .unwrap()
        .is_some_and(|g| g.auto_merge_armed));
    let version: i64 = store
        .read(|db| Ok(db.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(version, 11);
}

#[test]
fn review_mode_column_upgrade_preserves_old_rows_and_is_idempotent() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feat/x".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    drop(store);
    let db = Connection::open(&path).unwrap();
    db.execute_batch("ALTER TABLE pr_gates DROP COLUMN review_mode")
        .unwrap();
    drop(db);
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.pr_gate(&gate.id).unwrap().head_sha, "head");
        assert_eq!(store.pr_gate_review_mode(&gate.id).unwrap(), None);
        let count: i64 = store
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM pragma_table_info('pr_gates') WHERE name='review_mode'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert_eq!(count, 1);
    }
}

#[test]
fn opening_drops_cua_table_and_preserves_stage4_tables() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    drop(Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE cua_lock_state (singleton INTEGER); INSERT INTO cua_lock_state VALUES (1); INSERT INTO local_skills (id, name, version, description, body_md, created_at) VALUES ('keep', 'keep', 1, 'd', 'b', 'now');").unwrap();
    drop(db);
    drop(Store::open(&path).unwrap());
    let db = Connection::open(&path).unwrap();
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='cua_lock_state'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    for table in [
        "evolution_suggestions",
        "local_skills",
        "community_preferences",
    ] {
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table}");
    }
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM local_skills WHERE id='keep'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

#[test]
fn repo_scm_settings_round_trip_and_delete() {
    use polyclave_proto::{ProtectedMode, RepoScmSettingDto};
    let (dir, store) = fixture();
    let dto = RepoScmSettingDto {
        repo_slug: "org/repo".into(),
        protected_mode: Some(ProtectedMode::DesignatedMerger),
        merger_login: Some("reviewer-1".into()),
        merge_mode: None,
        extra_sensitive_paths: vec![],
        updated_at: String::new(),
    };
    let saved = store.set_repo_scm_setting(dto).unwrap();
    assert!(!saved.updated_at.is_empty());
    assert_eq!(
        store.get_repo_scm_setting("org/repo").unwrap(),
        Some(saved.clone())
    );
    assert_eq!(store.list_repo_scm_settings().unwrap(), vec![saved.clone()]);
    drop(store);
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    assert_eq!(
        store.get_repo_scm_setting("org/repo").unwrap(),
        Some(saved.clone())
    );
    store
        .set_repo_scm_setting(RepoScmSettingDto {
            protected_mode: None,
            merger_login: None,
            ..saved
        })
        .unwrap();
    assert!(store.get_repo_scm_setting("org/repo").unwrap().is_none());
    assert!(store.list_repo_scm_settings().unwrap().is_empty());
}

#[test]
fn repo_scm_merge_settings_survive_reopen() {
    use polyclave_proto::{MergeMode, RepoScmSettingDto};
    let (dir, store) = fixture();
    let saved = store
        .set_repo_scm_setting(RepoScmSettingDto {
            repo_slug: "org/repo".into(),
            protected_mode: None,
            merger_login: None,
            merge_mode: Some(MergeMode::ByRisk),
            extra_sensitive_paths: vec!["private/".into()],
            updated_at: String::new(),
        })
        .unwrap();
    drop(store);
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    assert_eq!(store.get_repo_scm_setting("org/repo").unwrap(), Some(saved));
}

#[test]
fn repo_scm_settings_match_case_insensitively() {
    use polyclave_proto::{ProtectedMode, RepoScmSettingDto};
    let (_dir, store) = fixture();
    let make = |slug: &str| RepoScmSettingDto {
        repo_slug: slug.into(),
        protected_mode: Some(ProtectedMode::DesignatedMerger),
        merger_login: Some("merger".into()),
        merge_mode: None,
        extra_sensitive_paths: vec![],
        updated_at: String::new(),
    };
    store.set_repo_scm_setting(make("Org/Repo")).unwrap();
    assert!(store.get_repo_scm_setting("org/repo").unwrap().is_some());
    store.set_repo_scm_setting(make("org/REPO")).unwrap();
    let rows = store.list_repo_scm_settings().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].repo_slug, "org/REPO");
}

#[test]
fn repo_scm_setting_refuses_an_unconfigured_or_inconsistent_mode() {
    use polyclave_proto::{ProtectedMode, RepoScmSettingDto};
    let (_dir, store) = fixture();
    let make = |mode, login: Option<&str>| RepoScmSettingDto {
        repo_slug: "org/repo".into(),
        protected_mode: mode,
        merger_login: login.map(str::to_owned),
        merge_mode: None,
        extra_sensitive_paths: vec![],
        updated_at: String::new(),
    };
    assert!(store
        .set_repo_scm_setting(make(Some(ProtectedMode::DesignatedMerger), None))
        .is_err());
    assert!(store
        .set_repo_scm_setting(make(Some(ProtectedMode::SecondAccount), Some("someone")))
        .is_err());
    assert!(store.list_repo_scm_settings().unwrap().is_empty());
}

#[test]
fn pr_gates_gains_the_awaiting_merger_state_and_keeps_every_column() {
    use polyclave_proto::{PrGateStatus, ScmPolicy};

    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    let gate = store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: "run".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/merger".into(),
                base_sha: "base".into(),
                head_sha: "head".into(),
                touched_paths: vec!["src/**".into()],
            },
            Some("token_saver_blind".into()),
            Some(ScmPolicy::DesignatedMerger),
            Some("merger".into()),
        )
        .unwrap();
    store
        .record_pr_opened(&gate.id, 7, "https://example.invalid/7")
        .unwrap();
    store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "sonnet".into(),
                reviewed_sha: "head".into(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "Clean".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    drop(store);

    // Rewrite the ledger the way batch 3 left it: the CHECK knows
    // `awaiting_human_approval` but not `awaiting_merger`, and the later columns
    // sit at the end as ALTER TABLE added them.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE pr_gates_old (
               id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id),
               ticket_id TEXT NOT NULL REFERENCES tickets(id), repo_slug TEXT NOT NULL,
               branch TEXT NOT NULL, base_sha TEXT NOT NULL, head_sha TEXT NOT NULL,
               pr_number INTEGER, pr_url TEXT,
               status TEXT NOT NULL CHECK (status IN ('pending','scope_violation','reviewing','revise_requested',
                    'awaiting_human_approval','approved','auto_merge_armed','merged','escalated','paused','failed')),
               touched_paths_json TEXT NOT NULL DEFAULT '[]',
               scope_violations_json TEXT NOT NULL DEFAULT '[]',
               revise_rounds INTEGER NOT NULL DEFAULT 0,
               auto_merge_armed INTEGER NOT NULL DEFAULT 0,
               remote_intent TEXT,
               created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
               review_mode TEXT, scm_policy TEXT, merger_login TEXT);
             INSERT INTO pr_gates_old SELECT id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,touched_paths_json,scope_violations_json,revise_rounds,auto_merge_armed,remote_intent,created_at,updated_at,review_mode,scm_policy,merger_login FROM pr_gates;
             CREATE TEMP TABLE reviews_parked AS SELECT * FROM pr_reviews;
             DELETE FROM pr_reviews;
             DROP TABLE pr_gates;
             ALTER TABLE pr_gates_old RENAME TO pr_gates;
             INSERT INTO pr_reviews SELECT * FROM reviews_parked;
             DROP TABLE reviews_parked;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let kept = store.pr_gate(&gate.id).unwrap();
    assert_eq!(kept.reviews.len(), 1, "{kept:?}");
    assert_eq!(kept.pr_number, Some(7));
    assert_eq!(kept.scm_policy, Some(ScmPolicy::DesignatedMerger));
    assert_eq!(kept.merger_login.as_deref(), Some("merger"));
    assert_eq!(kept.review_mode, gate.review_mode);
    let waiting = store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingMerger)
        .unwrap();
    assert_eq!(waiting.status, PrGateStatus::AwaitingMerger);
    // Opening the ledger again does not rebuild or lose anything.
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingMerger
    );
}

#[test]
fn rebuild_preserves_existing_failure_detail() {
    use polyclave_proto::{PrGateStatus, ScmPolicy};

    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    let gate = store
        .create_pr_gate_with_policy(
            polyclave_store::NewPrGate {
                run_id: "run".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/merger".into(),
                base_sha: "base".into(),
                head_sha: "head".into(),
                touched_paths: vec!["src/**".into()],
            },
            Some("token_saver_blind".into()),
            Some(ScmPolicy::DesignatedMerger),
            Some("merger".into()),
        )
        .unwrap();
    store
        .record_pr_opened(&gate.id, 7, "https://example.invalid/7")
        .unwrap();
    store
        .record_pr_review(
            &gate.id,
            polyclave_store::NewPrReview {
                coverage: None,
                reviewer_vendor: polyclave_proto::Vendor::Claude,
                reviewer_model: "sonnet".into(),
                reviewed_sha: "head".into(),
                verdict: polyclave_proto::ReviewVerdict::Approve,
                comments: "Clean".into(),
                github_review_id: None,
            },
        )
        .unwrap();
    store
        .set_pr_gate_failed(&gate.id, "credential unavailable")
        .unwrap();
    drop(store);

    // Rewrite the ledger the way batch 3 left it: the CHECK knows
    // `awaiting_human_approval` but not `awaiting_merger`, and the later columns
    // sit at the end as ALTER TABLE added them.
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE pr_gates_old (
               id TEXT PRIMARY KEY, run_id TEXT NOT NULL REFERENCES runs(id),
               ticket_id TEXT NOT NULL REFERENCES tickets(id), repo_slug TEXT NOT NULL,
               branch TEXT NOT NULL, base_sha TEXT NOT NULL, head_sha TEXT NOT NULL,
               pr_number INTEGER, pr_url TEXT,
               status TEXT NOT NULL CHECK (status IN ('pending','scope_violation','reviewing','revise_requested',
                    'awaiting_human_approval','approved','auto_merge_armed','merged','escalated','paused','failed')),
               touched_paths_json TEXT NOT NULL DEFAULT '[]',
               scope_violations_json TEXT NOT NULL DEFAULT '[]',
               revise_rounds INTEGER NOT NULL DEFAULT 0,
               auto_merge_armed INTEGER NOT NULL DEFAULT 0,
               remote_intent TEXT,
               created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
               review_mode TEXT, scm_policy TEXT, merger_login TEXT, merger_comment_sha TEXT, status_detail TEXT);
             INSERT INTO pr_gates_old SELECT id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,pr_number,pr_url,status,touched_paths_json,scope_violations_json,revise_rounds,auto_merge_armed,remote_intent,created_at,updated_at,review_mode,scm_policy,merger_login,merger_comment_sha,status_detail FROM pr_gates;
             CREATE TEMP TABLE reviews_parked AS SELECT * FROM pr_reviews;
             DELETE FROM pr_reviews;
             DROP TABLE pr_gates;
             ALTER TABLE pr_gates_old RENAME TO pr_gates;
             INSERT INTO pr_reviews SELECT * FROM reviews_parked;
             DROP TABLE reviews_parked;",
        )
        .unwrap();
    }
    let store = Store::open(&path).unwrap();
    let kept = store.pr_gate(&gate.id).unwrap();
    assert_eq!(
        kept.status_detail.as_deref(),
        Some("credential unavailable")
    );
    assert_eq!(kept.reviews.len(), 1, "{kept:?}");
    assert_eq!(kept.pr_number, Some(7));
    assert_eq!(kept.scm_policy, Some(ScmPolicy::DesignatedMerger));
    assert_eq!(kept.merger_login.as_deref(), Some("merger"));
    assert_eq!(kept.review_mode, gate.review_mode);
    // The migration kept a failed gate. Supply its verified snapshot for
    // an explicit reset before exercising the newly supported CHECK value.
    store
        .transition_current_gate(&kept, PrGateStatus::Pending)
        .unwrap();
    let waiting = store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingMerger)
        .unwrap();
    assert_eq!(waiting.status, PrGateStatus::AwaitingMerger);
    assert_eq!(waiting.status_detail, None);
    // Opening the ledger again does not rebuild or lose anything.
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingMerger
    );
}

#[test]
fn awaiting_checks_upgrade_preserves_existing_gate_detail() {
    use polyclave_proto::PrGateStatus;

    let (dir, store) = fixture();
    let gate = store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .set_pr_gate_failed(&gate.id, "failure retained")
        .unwrap();
    drop(store);
    let path = dir.path().join("state.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch("PRAGMA writable_schema=ON; UPDATE sqlite_master SET sql=replace(sql, '''awaiting_checks'', ', '') WHERE name='pr_gates'; PRAGMA writable_schema=OFF;").unwrap();
    drop(db);

    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.pr_gate(&gate.id).unwrap().status_detail.as_deref(),
        Some("failure retained")
    );
    let failed = store.pr_gate(&gate.id).unwrap();
    store
        .transition_current_gate(&failed, PrGateStatus::Pending)
        .unwrap();
    assert_eq!(
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
            .unwrap()
            .status,
        PrGateStatus::AwaitingChecks
    );
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(
        store.pr_gate(&gate.id).unwrap().status,
        PrGateStatus::AwaitingChecks
    );
}

#[test]
fn awaiting_checks_approval_is_exact_and_fallback_keeps_detail() {
    use polyclave_proto::PrGateStatus;
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    assert!(store
        .approve_pr_gate_from(&gate.id, "wrong", PrGateStatus::AwaitingChecks)
        .is_err());
    let waiting = store
        .await_human_approval_with_detail(&gate.id, "head", Some("check failed"))
        .unwrap();
    assert_eq!(waiting.status_detail.as_deref(), Some("check failed"));
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
        .unwrap();
    assert_eq!(
        store
            .approve_pr_gate_from(&gate.id, "head", PrGateStatus::AwaitingChecks)
            .unwrap()
            .status,
        PrGateStatus::Approved
    );
}

#[test]
fn hand_over_after_review_starts_only_from_the_review_pipeline() {
    use polyclave_proto::PrGateStatus::*;
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(polyclave_store::NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    for from in [
        Pending,
        ScopeViolation,
        ReviseRequested,
        AwaitingHumanApproval,
        AwaitingMerger,
        Approved,
        Paused,
    ] {
        let before = store.set_pr_gate_status(&gate.id, from).unwrap();
        assert!(
            matches!(
                store.await_human_after_review(&gate.id, "head", Some("detail")),
                Err(polyclave_store::Error::ConflictError)
            ),
            "{from:?}"
        );
        assert_eq!(store.pr_gate(&gate.id).unwrap(), before, "{from:?}");
    }
    for from in [Reviewing, AwaitingChecks] {
        store.set_pr_gate_status(&gate.id, from).unwrap();
        assert!(store
            .await_human_after_review(&gate.id, "other", None)
            .is_err());
        let waiting = store
            .await_human_after_review(&gate.id, "head", Some("detail"))
            .unwrap();
        assert_eq!(waiting.status, AwaitingHumanApproval, "{from:?}");
        assert_eq!(waiting.status_detail.as_deref(), Some("detail"));
    }
    store.set_pr_gate_status(&gate.id, Escalated).unwrap();
    assert_eq!(
        store
            .await_human_after_review(&gate.id, "head", None)
            .unwrap()
            .status,
        Escalated,
        "a terminal gate is returned unchanged"
    );
}

fn is_iso_utc_millis(ts: &str) -> bool {
    let b = ts.as_bytes();
    b.len() == 24
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'.'
        && b[23] == b'Z'
        && b.iter()
            .enumerate()
            .filter(|(i, _)| !matches!(i, 4 | 7 | 10 | 13 | 16 | 19 | 23))
            .all(|(_, c)| c.is_ascii_digit())
}

#[test]
fn hub_messages_carry_created_at() {
    let (_dir, store) = fixture();
    let first = store.hub_enqueue("hub", "m1", "first message").unwrap();
    let second = store.hub_enqueue("hub", "m2", "second message").unwrap();
    assert!(is_iso_utc_millis(&first.created_at), "{}", first.created_at);
    assert!(
        is_iso_utc_millis(&second.created_at),
        "{}",
        second.created_at
    );

    let messages = store.hub_messages("hub").unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages[0].id < messages[1].id);
    assert_eq!(messages[0].text, "first message");
    assert_eq!(messages[1].text, "second message");
    assert!(
        is_iso_utc_millis(&messages[0].created_at),
        "{}",
        messages[0].created_at
    );
    assert!(
        is_iso_utc_millis(&messages[1].created_at),
        "{}",
        messages[1].created_at
    );
}

#[test]
fn message_with_replay_keeps_its_extra_columns() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    store.hub_enqueue("hub", "r1", "ask").unwrap();
    let claim = store.hub_claim("hub", "host", "boot").unwrap().unwrap();
    store.hub_authorize(claim.id, None).unwrap();
    let replay = json!([{"role": "assistant", "content": "answer"}]);
    store
        .hub_finish_api(
            claim,
            polyclave_store::HubCompletion {
                text: "answer".into(),
                reasoning: Some("chain".into()),
                ..Default::default()
            },
            replay.clone(),
        )
        .unwrap();

    store.hub_enqueue("hub", "r2", "follow-up").unwrap();
    let next = store.hub_claim("hub", "host", "boot").unwrap().unwrap();

    let same = store
        .hub_api_history("hub", "profile", next.input.id)
        .unwrap();
    let reply_row = same
        .iter()
        .find(|row| row.message.source == "agent")
        .expect("agent reply row");
    assert!(reply_row.same_profile);
    assert_eq!(reply_row.message.reasoning.as_deref(), Some("chain"));
    assert_eq!(reply_row.replay.as_ref(), Some(&replay));
    assert!(is_iso_utc_millis(&reply_row.message.created_at));

    let other = store
        .hub_api_history("hub", "other-profile", next.input.id)
        .unwrap();
    let other_row = other
        .iter()
        .find(|row| row.message.source == "agent")
        .expect("agent reply row for other profile");
    assert!(!other_row.same_profile);
    assert!(other_row.message.reasoning.is_none());
    assert!(other_row.replay.is_none());
}

#[test]
fn withdraw_removes_only_a_queued_message() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    let queued = store.hub_enqueue("hub", "w1", "pull this back").unwrap();
    assert!(queued.queued);
    assert!(queued.turn_id.is_none());

    let text = store.hub_withdraw_message("hub", queued.id).unwrap();
    assert_eq!(text, "pull this back");
    assert!(
        store
            .hub_messages("hub")
            .unwrap()
            .into_iter()
            .all(|m| m.id != queued.id),
        "withdrawn message must no longer be in hub_messages"
    );

    // Enqueue another message and let a turn claim it (`turn_id` set).
    let started = store.hub_enqueue("hub", "w2", "already started").unwrap();
    let claim = store.hub_claim("hub", "host", "boot").unwrap().unwrap();
    assert_eq!(claim.input.id, started.id);

    let err = store.hub_withdraw_message("hub", started.id).unwrap_err();
    assert!(
        matches!(
            err,
            polyclave_store::Error::Invalid("message already started")
        ),
        "expected Invalid(\"message already started\"), got {err:?}"
    );
    assert!(
        store
            .hub_messages("hub")
            .unwrap()
            .into_iter()
            .any(|m| m.id == started.id),
        "started message must survive"
    );

    // Unknown id or wrong session -> NotFound.
    assert!(matches!(
        store.hub_withdraw_message("hub", 999_999),
        Err(polyclave_store::Error::NotFound)
    ));
    assert!(matches!(
        store.hub_withdraw_message("other-session", started.id),
        Err(polyclave_store::Error::NotFound)
    ));
}

#[test]
fn withdraw_refuses_a_queued_host_message() {
    let (_dir, store) = fixture();
    let host_msg = store
        .hub_enqueue_external("hub", "host-obs-1", "Run r1 is done and verified")
        .unwrap();
    assert_eq!(host_msg.source, "host");
    assert!(host_msg.queued);
    assert!(host_msg.turn_id.is_none());

    let err = store.hub_withdraw_message("hub", host_msg.id).unwrap_err();
    assert!(
        matches!(
            err,
            polyclave_store::Error::Invalid("only your own queued messages can be withdrawn")
        ),
        "expected Invalid(\"only your own queued messages can be withdrawn\"), got {err:?}"
    );
    assert!(
        store
            .hub_messages("hub")
            .unwrap()
            .into_iter()
            .any(|m| m.id == host_msg.id),
        "queued host message must survive withdraw"
    );
}

#[test]
fn hub_mcp_activity_returns_none_before_first_call_and_clears_on_authorize() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='done' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    store.hub_enqueue("hub", "req-mcp-act", "hello").unwrap();
    let claim = store.hub_claim("hub", "host", "boot").unwrap().unwrap();
    assert!(store.last_hub_mcp_activity(claim.id).is_none());

    store.record_hub_mcp_activity(claim.id);
    let first = store.last_hub_mcp_activity(claim.id).unwrap();

    store.record_hub_mcp_activity(claim.id);
    let second = store.last_hub_mcp_activity(claim.id).unwrap();
    assert!(second >= first);

    store.hub_authorize(claim.id, None).unwrap();
    assert!(store.last_hub_mcp_activity(claim.id).is_none());
}

#[test]
fn hub_claim_claims_while_run_is_running_and_refuses_while_turn_is_running() {
    let (_dir, store) = fixture();
    // fixture() seeds `run` with status='pending'; set it to 'running'.
    store
        .write(|db| {
            db.execute("UPDATE runs SET status='running' WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    let msg1 = store.hub_enqueue("hub", "req-live-1", "first").unwrap();
    let claim1 = store
        .hub_claim("hub", "host", "boot")
        .unwrap()
        .expect("decision 45: hub_claim must claim queued message while a Run is running");
    assert_eq!(claim1.input.id, msg1.id);

    // While a hub turn is running, hub_claim must still refuse with BusyError.
    let msg2 = store.hub_enqueue("hub", "req-live-2", "second").unwrap();
    assert!(matches!(
        store.hub_claim("hub", "host", "boot"),
        Err(polyclave_store::Error::BusyError)
    ));

    // Role guard stays intact: worker session cannot be claimed as hub/manager.
    assert!(matches!(
        store.hub_claim("worker", "host", "boot"),
        Err(polyclave_store::Error::ConflictError)
    ));

    // Once the running hub turn finishes, the next queued message is claimed even while the Run is still running.
    store.hub_authorize(claim1.id, None).unwrap();
    store.hub_end_without_reply(claim1.id, "exit").unwrap();
    let claim2 = store
        .hub_claim("hub", "host", "boot")
        .unwrap()
        .expect("next queued message should be claimed after turn ends");
    assert_eq!(claim2.input.id, msg2.id);

    // Empty queue still returns Ok(None).
    store.hub_authorize(claim2.id, None).unwrap();
    store.hub_end_without_reply(claim2.id, "exit").unwrap();
    assert!(store.hub_claim("hub", "host", "boot").unwrap().is_none());
}

#[test]
fn hub_claim_claims_every_queued_message_in_id_order() {
    let (_dir, store) = fixture();
    let u1 = store
        .hub_enqueue("hub", "req-batch-1", "first user")
        .unwrap();
    let h1 = store
        .hub_enqueue_external("hub", "req-batch-2", "PR #1 comment by alice")
        .unwrap();
    let u2 = store
        .hub_enqueue("hub", "req-batch-3", "second user")
        .unwrap();
    assert!(u1.id < h1.id && h1.id < u2.id);

    let claim = store
        .hub_claim("hub", "host", "boot")
        .unwrap()
        .expect("should claim all queued messages into one turn");
    assert_eq!(claim.input.id, u1.id);
    assert_eq!(
        claim.inputs.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![u1.id, h1.id, u2.id]
    );
    assert_eq!(
        claim
            .inputs
            .iter()
            .map(|m| (m.source.as_str(), m.text.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("user", "first user"),
            ("host", "PR #1 comment by alice"),
            ("user", "second user"),
        ]
    );
    assert_eq!(claim.inputs[0].metadata, None);
    assert_eq!(
        claim.inputs[1].metadata,
        Some(json!({"kind": polyclave_store::HOST_OBSERVATION_KIND}))
    );
    assert_eq!(claim.inputs[2].metadata, None);
    for m in &claim.inputs {
        assert!(!m.queued);
        assert_eq!(m.turn_id, Some(claim.id));
    }

    // A message arriving after the claim stays queued=1, turn_id=NULL for the next turn.
    let u3 = store
        .hub_enqueue("hub", "req-batch-4", "after claim")
        .unwrap();
    let all = store.hub_messages("hub").unwrap();
    let after = all.iter().find(|m| m.id == u3.id).unwrap();
    assert!(after.queued);
    assert_eq!(after.turn_id, None);

    // One-running-turn guard still refuses a second turn while the first runs.
    assert!(matches!(
        store.hub_claim("hub", "host", "boot"),
        Err(polyclave_store::Error::BusyError)
    ));

    // Finishing the first turn lets the next turn claim the post-claim message.
    store.hub_authorize(claim.id, None).unwrap();
    store.hub_end_without_reply(claim.id, "exit").unwrap();
    let next = store
        .hub_claim("hub", "host", "boot")
        .unwrap()
        .expect("post-claim message should be claimed by next turn");
    assert_eq!(next.input.id, u3.id);
    assert_eq!(
        next.inputs.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![u3.id]
    );
}

#[test]
fn runs_vendor_rebuild_preserves_review_only_and_defaults_older_workers_on_reopen() {
    // Reconstruct schema.sql from 7e34031^ (pre-mcode), and 7469076^
    // (pre-review reports). Both exercise the actual runs table rebuild.
    for has_flag in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        let schema: String = include_str!("../src/schema.sql")
            .replace(", 'mcode_cli'", "")
            .replace(", 'mcode'", "")
            .split_inclusive('\n')
            .filter(|line| {
                has_flag
                    || !["review_only", "report_text", "review_verdict"]
                        .iter()
                        .any(|column| line.contains(column))
            })
            .collect();
        assert!(!schema.contains("'mcode'"));
        assert_eq!(schema.contains("review_only"), has_flag);
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "foreign_keys", true).unwrap();
        db.execute_batch(&schema).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        db.execute_batch(
            "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
               VALUES('p','Test','codex_cli','[]','now');
             INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
               VALUES('h','Hub','hub','repo','p','test','now'),
                     ('w1','First','worker','repo','p','test','now'),
                     ('w2','Second','worker','repo','p','test','now');
             INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
               VALUES('t','h','repo','Test','{}','explicit_user','active','now','now');
             INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,created_at,updated_at)
               VALUES('r1','t','h','w1','q1','repo','codex','work','mirror','main','base','pending','now','now'),
                     ('r2','t','h','w2','q2','repo','codex','work','mirror','main','base','pending','now','now');",
        ).unwrap();
        if has_flag {
            assert_eq!(
                db.execute("UPDATE runs SET review_only=1 WHERE id='r2'", [])
                    .unwrap(),
                1
            );
        }
        drop(db);

        for _ in 0..2 {
            let store = Store::open(&path).unwrap();
            store
                .read(|db| {
                    let ddl: String =
                        db.query_row("SELECT sql FROM sqlite_schema WHERE name='runs'", [], |r| {
                            r.get(0)
                        })?;
                    assert!(ddl.contains("'mcode'"));
                    let matched: i64 = db.query_row(
                        "SELECT COUNT(*) FROM runs WHERE
                       (id='r1' AND worker_session_id='w1' AND review_only=0) OR
                       (id='r2' AND worker_session_id='w2' AND review_only=?1)",
                        [has_flag],
                        |r| r.get(0),
                    )?;
                    assert_eq!(matched, 2);
                    assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
                    Ok(())
                })
                .unwrap();
            assert!(!store.run_report_details("r1", 0).unwrap().review_only);
            assert_eq!(
                store.run_report_details("r2", 0).unwrap().review_only,
                has_flag
            );
        }
    }
}

#[test]
fn pre_mcode_schema_migrates_keeping_existing_rows_and_allowing_mcode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pre-mcode.sqlite");
    drop(Store::open(&path).unwrap());

    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", false).unwrap();
    db.execute_batch(
        "CREATE TABLE provider_profiles_old (
            id              TEXT PRIMARY KEY,
            display_name    TEXT NOT NULL,
            kind            TEXT NOT NULL CHECK (kind IN ('openai_compat', 'anthropic_compat', 'codex_cli', 'claude_cli', 'agy_cli', 'dsh_cli')),
            base_url        TEXT,
            keyring_account TEXT,
            models_json     TEXT NOT NULL,
            created_at      TEXT NOT NULL
         );
         DROP TABLE provider_profiles;
         ALTER TABLE provider_profiles_old RENAME TO provider_profiles;
         CREATE TABLE runs_old (
            id                  TEXT PRIMARY KEY,
            ticket_id           TEXT NOT NULL REFERENCES tickets(id),
            hub_session_id      TEXT NOT NULL REFERENCES sessions(id),
            worker_session_id   TEXT NOT NULL UNIQUE REFERENCES sessions(id),
            request_id          TEXT NOT NULL,
            repo_cwd            TEXT NOT NULL,
            vendor              TEXT NOT NULL CHECK (vendor IN ('codex', 'claude', 'agy', 'dsh')),
            model               TEXT,
            instructions        TEXT NOT NULL,
            context_refs_json   TEXT,
            mirror_remote       TEXT NOT NULL,
            base_branch         TEXT NOT NULL,
            base_sha            TEXT NOT NULL,
            review_only         INTEGER NOT NULL DEFAULT 0 CHECK (review_only IN (0, 1)),
            status              TEXT NOT NULL CHECK (status IN ('pending', 'running', 'done', 'interrupted', 'failed', 'needs_review')),
            current_attempt     INTEGER NOT NULL DEFAULT 0,
            max_attempts        INTEGER NOT NULL DEFAULT 5,
            accepted_attempt_id INTEGER,
            detail              TEXT,
            result_sha          TEXT,
            observed_sha        TEXT,
            result_source       TEXT CHECK (result_source IN ('agent', 'user')),
            resolution          TEXT,
            created_at          TEXT NOT NULL,
            updated_at          TEXT NOT NULL,
            reasoning_effort    TEXT
         );
         DROP TABLE runs;
         ALTER TABLE runs_old RENAME TO runs;
         CREATE UNIQUE INDEX idx_runs_idempotent_req ON runs(hub_session_id, request_id);
         INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
           VALUES('builtin-hub','Hub','codex_cli','[]','now'),
                 ('builtin-agy','Agy','agy_cli','[]','now');
         INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
           VALUES('s1','Hub','hub',NULL,'/tmp/repo','builtin-hub','default','now'),
                 ('w1','Worker','worker','agy','/tmp/repo','builtin-agy','default','now'),
                 ('w2','Reviewer','worker','mcode','/tmp/repo','builtin-agy','MiniMax-M4','now');
         INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
           VALUES('t1','s1','/tmp/repo','Existing ticket','{}','explicit_user',4,'active','now','now');
         INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,review_only,status,created_at,updated_at,reasoning_effort)
           VALUES('r1','t1','s1','w1','req-1','/tmp/repo','agy','gemini-4-hydrogen-medium','keep me','/tmp/m','main','abc',1,'done','now','now','medium');",
    )
    .unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    drop(db);

    let reopened = Store::open(&path).unwrap();
    reopened
        .write(|db| {
            let existing: (String, String, i64, String, Option<String>) = db.query_row(
                "SELECT vendor, instructions, review_only, status, reasoning_effort FROM runs WHERE id='r1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            assert_eq!(
                existing,
                (
                    "agy".to_owned(),
                    "keep me".to_owned(),
                    1,
                    "done".to_owned(),
                    Some("medium".to_owned())
                )
            );
            db.execute(
                "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                 VALUES('p-mcode','MiniMax Code','mcode_cli','[\"MiniMax-M4\"]','now')",
                [],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,review_only,status,created_at,updated_at)
                 VALUES('r-mcode','t1','s1','w2','req-mcode','/tmp/repo','mcode','MiniMax-M4','review','/tmp/m','main','abc',1,'pending','now','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn builtin_mcode_profile_seeded_and_role_presets_accept_mcode_without_default() {
    use polyclave_proto::{AgentRole, ReasoningEffort, RolePresetDto, Vendor};

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("mcode-store.db")).unwrap();
    store.builtin_profiles().unwrap();

    let profiles = store.hub_profiles().unwrap();
    let mcode = profiles
        .iter()
        .find(|p| p["id"] == "builtin-mcode")
        .expect("builtin-mcode must be seeded");
    assert_eq!(mcode["kind"], "mcode_cli");

    // mcode must not be the default for any role or the project hub.
    assert!(store.get_role_presets().unwrap().is_empty());
    let (hub_id, created) = store.project_hub("/tmp/mcode-repo", "Hub").unwrap();
    assert!(created);
    let hub_profile: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT profile_id FROM sessions WHERE id=?1",
                [&hub_id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_ne!(hub_profile, "builtin-mcode");

    for role in [
        AgentRole::Hub,
        AgentRole::Worker,
        AgentRole::Reviewer,
        AgentRole::CouncilSeat,
    ] {
        let saved = store
            .upsert_role_preset(RolePresetDto {
                role,
                vendor: Vendor::Mcode,
                model: Some("MiniMax-M4".into()),
                reasoning_effort: Some(ReasoningEffort::Medium),
                updated_at: String::new(),
            })
            .unwrap();
        assert_eq!(saved.vendor, Vendor::Mcode);
        assert_eq!(saved.role, role);
    }
    let all = store.get_role_presets().unwrap();
    assert_eq!(all.len(), 4);
    assert!(all.iter().all(|p| p.vendor == Vendor::Mcode));
}

#[test]
fn mcode_hub_can_switch_to_minimax_m4_even_after_a_worker_run_created_the_profile_row() {
    // A Worker Run inserts `builtin-<vendor>` with an empty model list. On a
    // database that ran an mcode Worker before the Hub profile existed, that
    // row is already there when the Hub seeding runs.
    for worker_row_first in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("mcode-hub-models.db")).unwrap();
        if worker_row_first {
            store
                .write(|db| {
                    db.execute(
                        "INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                         VALUES('builtin-mcode','mcode','mcode_cli','[]','now')",
                        [],
                    )?;
                    Ok(())
                })
                .unwrap();
        }
        store.builtin_profiles().unwrap();
        let (hub, _) = store.project_hub("/tmp/mcode-hub-repo", "Hub").unwrap();
        for model in ["default", "MiniMax-M4"] {
            store
                .hub_switch_profile(&hub, "builtin-mcode", model)
                .unwrap_or_else(|e| {
                    panic!("worker_row_first={worker_row_first} model={model}: {e}")
                });
        }
    }
}

#[test]
fn pre_mcode_council_proposals_and_pr_reviews_migrate_keeping_rows_and_allowing_mcode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pre-mcode-stage2.sqlite");
    drop(Store::open(&path).unwrap());

    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", false).unwrap();
    db.execute_batch(
        "CREATE TABLE council_proposals_old (
            id            TEXT PRIMARY KEY,
            council_id    TEXT NOT NULL REFERENCES councils(id),
            label         TEXT NOT NULL,
            vendor        TEXT NOT NULL CHECK (vendor IN ('codex', 'claude', 'agy', 'dsh')),
            model         TEXT NOT NULL,
            payload_json  TEXT NOT NULL,
            input_hash    TEXT NOT NULL,
            created_at    TEXT NOT NULL,
            UNIQUE (council_id, label)
         );
         DROP TABLE council_proposals;
         ALTER TABLE council_proposals_old RENAME TO council_proposals;
         CREATE TABLE pr_reviews_old (
            id                TEXT PRIMARY KEY,
            pr_gate_id        TEXT NOT NULL REFERENCES pr_gates(id),
            reviewer_vendor   TEXT NOT NULL CHECK (reviewer_vendor IN ('codex', 'claude', 'agy', 'dsh')),
            reviewer_model    TEXT NOT NULL,
            reviewed_sha      TEXT NOT NULL,
            verdict           TEXT NOT NULL CHECK (verdict IN ('approve', 'revise')),
            comments          TEXT NOT NULL,
            github_review_id  INTEGER,
            created_at        TEXT NOT NULL,
            coverage_json     TEXT
         );
         DROP TABLE pr_reviews;
         ALTER TABLE pr_reviews_old RENAME TO pr_reviews;
         INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
           VALUES('builtin-hub','Hub','codex_cli','[]','now');
         INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
           VALUES('s1','Hub','hub',NULL,'/tmp/repo','builtin-hub','default','now'),
                 ('w1','Worker','worker','codex','/tmp/repo','builtin-hub','default','now');
         INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
           VALUES('t1','s1','/tmp/repo','Existing ticket','{}','explicit_user',4,'active','now','now');
         INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,review_only,status,created_at,updated_at)
           VALUES('r1','t1','s1','w1','req-1','/tmp/repo','codex','gpt-5.3-codex','do work','/tmp/m','main','abc',0,'done','now','now');
         INSERT INTO councils(id,ticket_id,repo_cwd,level,status,prompt,preference,created_at)
           VALUES('c1','t1','/tmp/repo','detail','awaiting_user','Design','balanced','now');
         INSERT INTO council_proposals(id,council_id,label,vendor,model,payload_json,input_hash,created_at)
           VALUES('cp-old','c1','Proposal A','codex','gpt-5.3-codex','{\"summary\":\"keep\"}','h1','now');
         INSERT INTO pr_gates(id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,status,created_at,updated_at)
           VALUES('g1','r1','t1','org/repo','feat/1','base1','head1','reviewing','now','now');
         INSERT INTO pr_reviews(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,github_review_id,created_at,coverage_json)
           VALUES('pr-old','g1','claude','claude-sonnet-4-6','head1','approve','LGTM',42,'now','{\"total_files\":1}');",
    )
    .unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    drop(db);

    let reopened = Store::open(&path).unwrap();
    reopened
        .write(|db| {
            let fk_issues: i64 =
                db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                    r.get(0)
                })?;
            assert_eq!(fk_issues, 0);

            let cp: (String, String, String, String) = db.query_row(
                "SELECT label, vendor, model, payload_json FROM council_proposals WHERE id='cp-old'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            assert_eq!(
                cp,
                (
                    "Proposal A".to_owned(),
                    "codex".to_owned(),
                    "gpt-5.3-codex".to_owned(),
                    "{\"summary\":\"keep\"}".to_owned()
                )
            );

            let pr: (String, String, String, Option<i64>, Option<String>) = db.query_row(
                "SELECT reviewer_vendor, reviewer_model, verdict, github_review_id, coverage_json FROM pr_reviews WHERE id='pr-old'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            assert_eq!(
                pr,
                (
                    "claude".to_owned(),
                    "claude-sonnet-4-6".to_owned(),
                    "approve".to_owned(),
                    Some(42),
                    Some("{\"total_files\":1}".to_owned())
                )
            );

            db.execute(
                "INSERT INTO council_proposals(id,council_id,label,vendor,model,payload_json,input_hash,created_at)
                 VALUES('cp-mcode','c1','Proposal B','mcode','MiniMax-M4','{\"summary\":\"new\"}','h2','now')",
                [],
            )?;
            db.execute(
                "INSERT INTO pr_reviews(id,pr_gate_id,reviewer_vendor,reviewer_model,reviewed_sha,verdict,comments,github_review_id,created_at,coverage_json)
                 VALUES('pr-mcode','g1','mcode','MiniMax-M4','head1','approve','VERDICT: APPROVE',NULL,'now',NULL)",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    drop(reopened);

    // Reopen is idempotent and keeps both old and mcode rows.
    let reopened_again = Store::open(&path).unwrap();
    let count: (i64, i64) = reopened_again
        .read(|db| {
            Ok((
                db.query_row("SELECT COUNT(*) FROM council_proposals", [], |r| r.get(0))?,
                db.query_row("SELECT COUNT(*) FROM pr_reviews", [], |r| r.get(0))?,
            ))
        })
        .unwrap();
    assert_eq!(count, (2, 2));
}

#[test]
fn gate_approval_and_audit_failure_are_atomic() {
    let (_dir, store) = fixture();
    let gate = store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "org/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    store
        .write(|db| {
            db.execute_batch(
                "CREATE TRIGGER fail_approval BEFORE INSERT ON change_log
            WHEN json_extract(NEW.payload_json, '$.kind')='approval'
            BEGIN SELECT RAISE(ABORT, 'approval evidence unavailable'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(store.approve_pr_gate(&gate.id, "head").is_err());
    let waiting = store.pr_gate(&gate.id).unwrap();
    assert_eq!(waiting.status, PrGateStatus::AwaitingHumanApproval);
    assert!(waiting.approved_at.is_none());
}

#[test]
fn gate_approval_history_survives_reopen_and_never_relabels_an_auto_or_stale_head() {
    use polyclave_proto::ScmPolicy;
    use polyclave_store::ApprovalActor;
    for policy in [
        ScmPolicy::SingleAccount,
        ScmPolicy::Strict,
        ScmPolicy::DesignatedMerger,
    ] {
        let (dir, store) = fixture();
        let gate = store
            .create_pr_gate_with_policy(
                NewPrGate {
                    run_id: "run".into(),
                    repo_slug: "org/repo".into(),
                    branch: "candidate".into(),
                    base_sha: "base".into(),
                    head_sha: "v1".into(),
                    touched_paths: vec![],
                },
                Some("daily_heterogeneous".into()),
                Some(policy),
                Some("merger".into()),
            )
            .unwrap();
        let designated = policy == ScmPolicy::DesignatedMerger;
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingChecks)
            .unwrap();
        assert!(store
            .approve_pr_gate_by(&gate.id, "v1", ApprovalActor::LocalClient)
            .is_err());
        let automatic = store.approve_pr_gate_by(&gate.id, "v1", ApprovalActor::HostAuto);
        if designated {
            assert!(automatic.is_err());
        } else {
            assert_eq!(automatic.unwrap().status, PrGateStatus::Approved);
        }
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
            .unwrap();
        let v2 = store.set_pr_head(&gate.id, "v2").unwrap();
        assert!(v2.approved_at.is_none());
        assert!(store
            .approve_pr_gate_by(&gate.id, "v1", ApprovalActor::LocalClient)
            .is_err());
        assert!(store
            .approve_pr_gate_by(&gate.id, "v2", ApprovalActor::HostAuto)
            .is_err());
        let approved = store
            .approve_pr_gate_by(&gate.id, "v2", ApprovalActor::LocalClient)
            .unwrap();
        let expected = if designated {
            PrGateStatus::AwaitingMerger
        } else {
            PrGateStatus::Approved
        };
        assert_eq!(approved.status, expected);
        drop(store);
        let store = Store::open(dir.path().join("state.sqlite")).unwrap();
        let history = store
            .read(|db| {
                let raw = db.query_row(
                    "SELECT approval_history_json FROM pr_gates WHERE id=?1",
                    [&gate.id],
                    |r| r.get::<_, String>(0),
                )?;
                Ok(serde_json::from_str::<Vec<serde_json::Value>>(&raw)?)
            })
            .unwrap();
        assert_eq!(history.len(), if designated { 1 } else { 2 });
        if !designated {
            assert_eq!(history[0]["actor"], "host:auto");
            assert_eq!(history[0]["source"], "merge_policy");
            assert_eq!(history[0]["from_status"], "awaiting_checks");
            assert_eq!(history[0]["head_sha"], "v1");
        }
        let latest = history.last().unwrap();
        assert_eq!(latest["actor"], "local_client");
        assert_eq!(latest["source"], "local_auth");
        assert_eq!(latest["head_sha"], "v2");
        assert_eq!(latest["base_sha"], "base");
        assert_eq!(latest["scm_policy"], json!(policy));
        assert_eq!(latest["status"], json!(expected));
        assert_eq!(latest["approved_at"], json!(approved.approved_at));
    }
}

fn c53_gate(store: &Store) -> String {
    store
        .create_pr_gate(NewPrGate {
            run_id: "run".into(),
            repo_slug: "owner/repo".into(),
            branch: "feature".into(),
            base_sha: "base".into(),
            head_sha: "head".into(),
            touched_paths: vec![],
        })
        .unwrap()
        .id
}

#[test]
fn c53_terminal_gates_reject_late_status_scope_failure_and_disarm_updates() {
    for status in [
        PrGateStatus::Merged,
        PrGateStatus::Escalated,
        PrGateStatus::Failed,
    ] {
        let (_dir, store) = fixture();
        let id = c53_gate(&store);
        let terminal = store.set_pr_gate_status(&id, status).unwrap();
        let seq = || {
            store
                .read(|db| {
                    Ok(db.query_row("SELECT MAX(seq) FROM change_log", [], |r| {
                        r.get::<_, i64>(0)
                    })?)
                })
                .unwrap()
        };
        let before = seq();
        for target in [
            PrGateStatus::Pending,
            PrGateStatus::AwaitingMerger,
            PrGateStatus::AwaitingChecks,
            PrGateStatus::AwaitingHumanApproval,
            PrGateStatus::Approved,
            PrGateStatus::Paused,
            PrGateStatus::Reviewing,
            PrGateStatus::Merged,
            PrGateStatus::Escalated,
            PrGateStatus::Failed,
        ] {
            assert_eq!(store.set_pr_gate_status(&id, target).unwrap(), terminal);
        }
        assert_eq!(
            store
                .record_scope_violations(&id, vec!["late".into()])
                .unwrap(),
            terminal
        );
        assert_eq!(
            store.record_scope_violations(&id, vec![]).unwrap(),
            terminal
        );
        assert_eq!(store.set_pr_gate_failed(&id, "late").unwrap(), terminal);
        assert_eq!(
            store
                .set_pr_gate_status_unless_terminal(&id, PrGateStatus::Pending)
                .unwrap(),
            terminal
        );
        assert!(matches!(
            store.set_pr_head(&id, "other"),
            Err(Error::ConflictError)
        ));
        assert_eq!(
            store
                .disarm_auto_merge(&id, "head", PrGateStatus::Paused)
                .unwrap(),
            terminal
        );
        assert_eq!(store.confirm_auto_merge(&id).unwrap(), terminal);
        assert_eq!(store.begin_auto_merge_disable(&id).unwrap(), terminal);
        assert_eq!(
            seq(),
            before,
            "late responses must not republish a terminal gate"
        );
    }
}

#[test]
fn c53_disable_intent_survives_late_enable_confirmation_and_stale_answers() {
    let (dir, store) = fixture();
    let id = c53_gate(&store);
    assert_eq!(
        store
            .record_scope_violations(&id, vec!["scope".into()])
            .unwrap()
            .status,
        PrGateStatus::ScopeViolation
    );
    assert_eq!(
        store.record_scope_violations(&id, vec![]).unwrap().status,
        PrGateStatus::Pending
    );
    store
        .set_pr_gate_status(&id, PrGateStatus::Approved)
        .unwrap();
    store.arm_auto_merge(&id, "head").unwrap().unwrap();
    store.begin_auto_merge_disable(&id).unwrap();
    store.confirm_auto_merge(&id).unwrap();
    drop(store);
    let store = Store::open(dir.path().join("state.sqlite")).unwrap();
    assert_eq!(
        store.pr_gate_remote_intent(&id).unwrap().as_deref(),
        Some("disable")
    );
    assert!(store.pr_gate(&id).unwrap().auto_merge_armed);
    assert!(matches!(
        store.disarm_auto_merge(&id, "stale", PrGateStatus::Paused),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.arm_auto_merge(&id, "head"),
        Err(Error::ConflictError)
    ));
    let late = store
        .disarm_auto_merge(&id, "head", PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    assert!(late.auto_merge_armed);
    assert_eq!(
        store.pr_gate_remote_intent(&id).unwrap().as_deref(),
        Some("disable")
    );
    let paused = store
        .disarm_auto_merge(&id, "head", PrGateStatus::Paused)
        .unwrap();
    assert_eq!(paused.status, PrGateStatus::Paused);
    assert_eq!(store.pr_gate_remote_intent(&id).unwrap(), None);
    assert_eq!(
        store
            .disarm_auto_merge(&id, "head", PrGateStatus::AwaitingHumanApproval)
            .unwrap(),
        paused
    );
}

#[test]
fn c53_reset_requires_the_failed_snapshot_and_exact_head() {
    let (_dir, store) = fixture();
    let id = c53_gate(&store);
    let failed = store.set_pr_gate_failed(&id, "failed").unwrap();
    let mut stale = failed.clone();
    stale.head_sha = "other".into();
    assert!(matches!(
        store.transition_current_gate(&stale, PrGateStatus::Pending),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.pr_gate(&id).unwrap(), failed);
    let reset = store
        .transition_current_gate(&failed, PrGateStatus::Pending)
        .unwrap();
    assert_eq!(reset.status, PrGateStatus::Pending);
    assert!(reset.status_detail.is_none());
    assert!(matches!(
        store.transition_current_gate(&failed, PrGateStatus::Pending),
        Err(Error::ConflictError)
    ));
}

#[test]
fn close_ticket_allows_local_job_branch_fast_forward_after_rework() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute_batch(
                "
                UPDATE runs SET status='done', result_sha='initial', result_source='agent' WHERE id='run';
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                    VALUES('worker-fix','FixWorker','worker','repo','profile','test','now');
                INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                    mirror_remote,base_branch,base_sha,result_sha,status,result_source,current_attempt,created_at,updated_at)
                    VALUES('run-fix','ticket','hub','worker-fix','req-fix','repo','codex','fix',
                           'mirror','lead/job','initial','reworked','done','agent',1,'now','now');
                ",
            )?;
            Ok(())
        })
        .unwrap();

    let gate = store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: "run".into(),
                ticket_id: "ticket".into(),
                repo_slug: "local/repo".into(),
                job_branch: "lead/job".into(),
                base_branch: "main".into(),
                base_sha: "base".into(),
                head_sha: "initial".into(),
                touched_paths: vec![],
            },
            None,
            Some(polyclave_proto::ScmPolicy::LocalOnly),
            None,
        )
        .unwrap();
    store.set_pr_head(&gate.id, "reworked").unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    store.await_human_approval(&gate.id, "reworked").unwrap();
    store
        .record_local_job_branch_merged(
            &gate.id,
            "reworked",
            "reworked",
            "Fast-forwarded lead/job onto main",
        )
        .unwrap();

    let closed = store.close_ticket("ticket", "done").unwrap();
    assert_eq!(closed.status, "done");
}

/// A job of two Runs, `initial` on `main` and `head` on `lead/job`.
fn job_gate(store: &Store, policy: polyclave_proto::ScmPolicy) -> polyclave_proto::PrGateDto {
    store
        .write(|db| {
            db.execute_batch(
                "UPDATE runs SET status='done', result_sha='initial', result_source='agent' WHERE id='run';
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w2','w2','worker','repo','profile','test','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                     mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                     VALUES('run2','ticket','hub','w2','req2','repo','codex','task 2',
                            'mirror','lead/job','initial','head','done','agent','now','now');",
            )?;
            Ok(())
        })
        .unwrap();
    let gate = store
        .create_job_branch_pr_gate(
            polyclave_store::NewJobBranchPrGate {
                run_id: "run2".into(),
                ticket_id: "ticket".into(),
                repo_slug: "org/repo".into(),
                job_branch: "lead/job".into(),
                base_branch: "main".into(),
                base_sha: "base".into(),
                head_sha: "head".into(),
                touched_paths: vec![],
            },
            None,
            Some(policy),
            None,
        )
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap()
}

#[test]
fn hosted_job_branch_approval_needs_a_person_a_pr_and_the_exact_head() {
    use polyclave_proto::ScmPolicy;
    use polyclave_store::ApprovalActor;
    let (_dir, store) = fixture();
    let gate = job_gate(&store, ScmPolicy::SingleAccount);
    let approve = |sha: &str, actor| store.approve_pr_gate_by(&gate.id, sha, actor);
    let refused = |sha: &str, actor| {
        assert!(matches!(approve(sha, actor), Err(Error::ConflictError)));
    };
    refused("head", ApprovalActor::LocalClient); // No PR yet.
    store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
        .unwrap();
    refused("other", ApprovalActor::LocalClient);
    let waits_for = |status| store.set_pr_gate_status(&gate.id, status).unwrap();
    waits_for(PrGateStatus::AwaitingChecks);
    refused("head", ApprovalActor::HostAuto);
    refused("head", ApprovalActor::LocalClient);
    waits_for(PrGateStatus::AwaitingHumanApproval);
    // A hosted gate is never recorded as a local merge.
    assert!(store
        .record_local_job_branch_merged(&gate.id, "head", "head", "local")
        .is_err());

    let approved = approve("head", ApprovalActor::LocalClient).unwrap();
    assert_eq!(approved.status, PrGateStatus::Approved);
    assert!(approved.approved_at.is_some());
    refused("head", ApprovalActor::LocalClient);

    // The local path stays closed to a remote approval.
    let (_dir, store) = fixture();
    let local = job_gate(&store, ScmPolicy::LocalOnly);
    assert!(matches!(
        store.approve_pr_gate_by(&local.id, "head", ApprovalActor::LocalClient),
        Err(Error::ConflictError)
    ));
}

#[test]
fn interrupted_hosted_job_branch_approval_returns_to_the_person() {
    use polyclave_proto::ScmPolicy;
    let (_dir, store) = fixture();
    let gate = job_gate(&store, ScmPolicy::Strict);
    store
        .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
        .unwrap();
    // Without the receipt of an approval there is nothing to take back.
    let bare = store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    assert!(store.unregistered_pr_approvals().unwrap().is_empty());
    assert!(!store.recover_unregistered_pr_approval(&bare, None).unwrap());

    store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    let approved = store.approve_pr_gate(&gate.id, "head").unwrap();
    assert_eq!(
        store.unregistered_pr_approvals().unwrap(),
        std::slice::from_ref(&approved)
    );
    let mut stale = approved.clone();
    stale.head_sha = "other".into();
    assert!(!store
        .recover_unregistered_pr_approval(&stale, None)
        .unwrap());
    assert!(store
        .recover_unregistered_pr_approval(&approved, None)
        .unwrap());
    let waiting = store.pr_gate(&gate.id).unwrap();
    assert_eq!(waiting.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(waiting.approved_at, None);

    // Once armed, only the auto-merge ledger may settle it.
    let approved = store.approve_pr_gate(&gate.id, "head").unwrap();
    store.arm_auto_merge(&gate.id, "head").unwrap().unwrap();
    assert!(store.unregistered_pr_approvals().unwrap().is_empty());
    assert!(!store
        .recover_unregistered_pr_approval(&approved, None)
        .unwrap());
}

#[test]
fn hosted_job_branch_squash_closes_the_ticket_only_with_its_delivery_journal() {
    use polyclave_proto::ScmPolicy;
    use polyclave_store::{Delivery, GateSettlement};
    let merged = |tamper: &str| {
        let (dir, store) = fixture();
        let gate = job_gate(&store, ScmPolicy::SingleAccount);
        store
            .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
            .unwrap();
        let approved = store.approve_pr_gate(&gate.id, "head").unwrap();
        let delivery = Delivery::Hosted {
            repo_slug: "org/repo".into(),
            pr: 42,
            merger: None,
            observed: false,
        };
        let (gate, anomaly) = store
            .checkpoint_delivery(
                &approved,
                GateSettlement::new(&approved, delivery, None),
                Some("squash"),
                None,
            )
            .unwrap();
        assert_eq!((gate.status, anomaly), (PrGateStatus::Merged, None));
        assert_eq!(gate.merged_sha.as_deref(), Some("squash"));
        let tamper = tamper.to_owned();
        store
            .write(move |db| {
                db.execute_batch(&tamper)?;
                Ok(())
            })
            .unwrap();
        (dir, store, gate)
    };
    let (_dir, store, gate) = merged("");
    for _ in 0..2 {
        store.auto_close_ticket_for_gate(&gate).unwrap();
        // Closed, and announced once.
        assert_eq!(store.hub_messages("hub").unwrap().len(), 1);
    }
    assert!(store.close_ticket("ticket", "done").is_err());

    for tamper in [
        "UPDATE pr_gates SET settlement_json=NULL",
        "UPDATE pr_gates SET settlement_json='not json'",
        "UPDATE pr_gates SET settlement_json=json_set(settlement_json,'$.head','other')",
        "UPDATE pr_gates SET pr_number=43",
        "UPDATE pr_gates SET merged_sha=NULL",
        "UPDATE pr_gates SET merger_anomaly='held'",
        // The same record on a local gate does not replace its own head.
        "UPDATE pr_gates SET scm_policy='local_only'",
        // Work that the merged head does not descend from.
        "UPDATE runs SET result_sha='elsewhere' WHERE id='run'",
    ] {
        let (_dir, store, _) = merged(tamper);
        assert_completion_blocked(&store);
    }
}

#[test]
fn close_ticket_refuses_designated_merger_anomaly() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute(
                "UPDATE runs SET status='done', result_sha='head', result_source='agent' WHERE id='run'",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    let gate = store
        .create_pr_gate_with_policy(
            NewPrGate {
                run_id: "run".into(),
                repo_slug: "org/repo".into(),
                branch: "feature/run".into(),
                base_sha: "base".into(),
                head_sha: "head".into(),
                touched_paths: vec![],
            },
            None,
            Some(polyclave_proto::ScmPolicy::DesignatedMerger),
            Some("designated-bot".into()),
        )
        .unwrap();
    store
        .record_pr_opened(&gate.id, 42, "https://github.com/org/repo/pull/42")
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    store.await_human_approval(&gate.id, "head").unwrap();
    let awaiting = store.approve_pr_gate(&gate.id, "head").unwrap();
    assert_eq!(awaiting.status, PrGateStatus::AwaitingMerger);
    store.record_merger_comment(&gate.id, "head").unwrap();

    let (merged, anomaly) = store
        .record_remote_merge(&awaiting, "head", Some("impostor"))
        .unwrap();
    assert_eq!(merged.status, PrGateStatus::Merged);
    assert_eq!(anomaly, Some("designated merger does not match"));

    assert_completion_blocked(&store);
}

#[test]
fn lead_merge_settlement_keeps_a_run_waiting_for_retry_blocking_close() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute_batch(
                "UPDATE runs SET status='done', result_sha='sha1', result_source='agent' WHERE id='run';
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w2','w2','worker','repo','profile','test','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                     mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,created_at,updated_at)
                     VALUES('r_retry','ticket','hub','w2','req2','repo','codex','task2','mirror','main','base',NULL,'interrupted',NULL,'allow_retry','now','now');",
            )?;
            Ok(())
        })
        .unwrap();
    let (_, _, candidates) = store.lead_merge_candidates("ticket").unwrap();
    assert_eq!(candidates.len(), 1);
    store
        .record_lead_merge_settlement(
            "ticket",
            "0123456789abcdef0123456789abcdef01234567",
            "merge-reviewer",
            &candidates,
        )
        .unwrap();

    // allow_retry leaves the Run interrupted and waiting for its retry: still open.
    assert_completion_blocked(&store);

    // A terminal failure decision no longer holds the ticket open.
    store
        .write(|db| {
            db.execute(
                "UPDATE runs SET status='failed',resolution='fail' WHERE id='r_retry'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    assert_eq!(store.close_ticket("ticket", "done").unwrap().status, "done");
}

#[test]
fn lead_merge_settlement_settles_close_and_keeps_anomaly_and_unresolved_blocked() {
    let (_dir, store) = fixture();
    store
        .write(|db| {
            db.execute_batch(
                "UPDATE runs SET status='done', result_sha='sha1', result_source='agent' WHERE id='run';
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w2','w2','worker','repo','profile','test','now'),
                           ('w3','w3','worker','repo','profile','test','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                     mirror_remote,base_branch,base_sha,result_sha,status,result_source,resolution,created_at,updated_at)
                     VALUES('r_accept','ticket','hub','w2','req2','repo','codex','task2','mirror','main','base','sha2','done','user','accept','now','now'),
                           ('r_fail','ticket','hub','w3','req3','repo','codex','task3','mirror','main','base',NULL,'failed','user','confirm_failed','now','now');",
            )?;
            Ok(())
        })
        .unwrap();

    assert_completion_blocked(&store);
    let (_, _, candidates) = store.lead_merge_candidates("ticket").unwrap();
    assert_eq!(candidates.len(), 2);

    let merged_sha = "0123456789abcdef0123456789abcdef01234567";
    let settled = store
        .record_lead_merge_settlement("ticket", merged_sha, "merge-reviewer", &candidates)
        .unwrap();
    assert_eq!(settled.merged_sha, merged_sha);
    assert_eq!(settled.merger, "merge-reviewer");
    assert_eq!(settled.runs.len(), 2);

    // Idempotent for identical evidence.
    let again = store
        .record_lead_merge_settlement("ticket", merged_sha, "merge-reviewer", &candidates)
        .unwrap();
    assert_eq!(again, settled);

    // Conflicting merged_sha or merger is refused.
    assert!(store
        .record_lead_merge_settlement(
            "ticket",
            "ffffffffffffffffffffffffffffffffffffffff",
            "merge-reviewer",
            &candidates,
        )
        .is_err());
    assert!(store
        .record_lead_merge_settlement("ticket", merged_sha, "other-merger", &candidates)
        .is_err());

    // A gate with merger_anomaly still blocks close even with lead-merge settlement.
    let gate = store
        .create_pr_gate_with_policy(
            NewPrGate {
                run_id: "run".into(),
                repo_slug: "org/repo".into(),
                branch: "feature/run".into(),
                base_sha: "base".into(),
                head_sha: "sha1".into(),
                touched_paths: vec![],
            },
            None,
            Some(polyclave_proto::ScmPolicy::DesignatedMerger),
            Some("designated-bot".into()),
        )
        .unwrap();
    store
        .record_pr_opened(&gate.id, 43, "https://github.com/org/repo/pull/43")
        .unwrap();
    store
        .set_pr_gate_status(&gate.id, PrGateStatus::Approved)
        .unwrap();
    store.await_human_approval(&gate.id, "sha1").unwrap();
    let awaiting = store.approve_pr_gate(&gate.id, "sha1").unwrap();
    store.record_merger_comment(&gate.id, "sha1").unwrap();
    let (_, anomaly) = store
        .record_remote_merge(&awaiting, "sha1", Some("impostor"))
        .unwrap();
    assert_eq!(anomaly, Some("designated merger does not match"));
    assert_completion_blocked(&store);

    // Removing the anomaly gate allows close with the recorded lead-merge evidence.
    let gate_id = gate.id.clone();
    store
        .write(move |db| {
            db.execute("DELETE FROM pr_gates WHERE id=?1", [&gate_id])?;
            Ok(())
        })
        .unwrap();
    let closed = store.close_ticket("ticket", "done").unwrap();
    assert_eq!(closed.status, "done");
}

#[test]
fn lead_merge_settlement_reads_old_rows_and_json_as_ancestor_and_persists_verified_by() {
    let (dir, store) = fixture();
    store
        .write(|db| {
            db.execute_batch(
                "UPDATE runs SET status='done', result_sha='sha1', result_source='agent' WHERE id='run';
                 DROP TABLE ticket_lead_merges;
                 CREATE TABLE ticket_lead_merges(
                     ticket_id   TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
                     run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                     result_sha  TEXT NOT NULL,
                     merged_sha  TEXT NOT NULL,
                     merger      TEXT NOT NULL,
                     verified_at TEXT NOT NULL,
                     PRIMARY KEY(ticket_id, run_id));
                 INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at)
                     VALUES('ticket', 'run', 'sha1', '0123456789abcdef0123456789abcdef01234567', 'merge-reviewer', '2026-12-17T00:00:00Z');",
            )?;
            Ok(())
        })
        .unwrap();
    drop(store);

    let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
    let migrated = reopened.lead_merge_settlement("ticket").unwrap().unwrap();
    assert_eq!(migrated.runs.len(), 1);
    assert_eq!(migrated.runs[0].run_id, "run");
    assert_eq!(migrated.runs[0].result_sha, "sha1");
    assert_eq!(migrated.runs[0].verified_by, "ancestor");

    let legacy_json: polyclave_store::LeadMergeRunEvidence =
        serde_json::from_str(r#"{"run_id":"r1","result_sha":"sha1"}"#).unwrap();
    assert_eq!(legacy_json.verified_by, "ancestor");

    // Re-recording with a conflicting verified_by is refused.
    let mut conflicting = migrated.runs.clone();
    conflicting[0].verified_by = "patch_equivalent".into();
    assert!(reopened
        .record_lead_merge_settlement(
            "ticket",
            "0123456789abcdef0123456789abcdef01234567",
            "merge-reviewer",
            &conflicting,
        )
        .is_err());

    // Invalid verified_by values are rejected.
    let mut invalid = migrated.runs.clone();
    invalid[0].verified_by = "invalid".into();
    assert!(reopened
        .record_lead_merge_settlement(
            "ticket",
            "0123456789abcdef0123456789abcdef01234567",
            "merge-reviewer",
            &invalid,
        )
        .is_err());

    // Fresh settlement persists patch_equivalent and reads it back.
    reopened
        .write(|db| {
            db.execute(
                "DELETE FROM ticket_lead_merges WHERE ticket_id='ticket'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (_, _, mut candidates) = reopened.lead_merge_candidates("ticket").unwrap();
    candidates[0].verified_by = "patch_equivalent".into();
    let settled = reopened
        .record_lead_merge_settlement(
            "ticket",
            "0123456789abcdef0123456789abcdef01234567",
            "merge-reviewer",
            &candidates,
        )
        .unwrap();
    assert_eq!(settled.runs[0].verified_by, "patch_equivalent");
    let loaded = reopened.lead_merge_settlement("ticket").unwrap().unwrap();
    assert_eq!(loaded, settled);
}

#[test]
fn lead_merge_settlement_upgrades_legacy_check_schemas_and_preserves_constraints() {
    // 1. Database predating verified_by (no verified_by column).
    {
        let (dir, store) = fixture();
        store
            .write(|db| {
                db.execute_batch(
                    "UPDATE runs SET status='done', result_sha='sha1', result_source='agent' WHERE id='run';
                     INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('w_extra','w_extra','worker','repo','profile','test','now');
                     INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                         mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                         VALUES('r_default','ticket','hub','w_extra','req_d','repo','codex','d','mirror','main','base','sha_d','done','agent','now','now');
                     DROP TABLE ticket_lead_merges;
                     CREATE TABLE ticket_lead_merges(
                         ticket_id   TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
                         run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                         result_sha  TEXT NOT NULL,
                         merged_sha  TEXT NOT NULL,
                         merger      TEXT NOT NULL,
                         verified_at TEXT NOT NULL,
                         PRIMARY KEY(ticket_id, run_id));
                     INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at)
                         VALUES('ticket', 'run', 'sha1', '1111111111111111111111111111111111111111', 'merge-reviewer', '2026-12-16T00:00:00Z');",
                )?;
                Ok(())
            })
            .unwrap();
        drop(store);

        let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
        let migrated = reopened.lead_merge_settlement("ticket").unwrap().unwrap();
        assert_eq!(
            migrated.merged_sha,
            "1111111111111111111111111111111111111111"
        );
        assert_eq!(migrated.merger, "merge-reviewer");
        assert_eq!(migrated.verified_at, "2026-12-16T00:00:00Z");
        assert_eq!(migrated.runs.len(), 1);
        assert_eq!(migrated.runs[0].run_id, "run");
        assert_eq!(migrated.runs[0].result_sha, "sha1");
        assert_eq!(migrated.runs[0].verified_by, "ancestor");

        reopened
            .read(|db| {
                let extra: i64 = db.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='ticket_lead_merges_rebuilt'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(extra, 0);
                Ok(())
            })
            .unwrap();

        // Constraints and default remain enforced after rebuild.
        reopened
            .write(|db| {
                // Omitting verified_by defaults to 'ancestor'.
                db.execute(
                    "INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at)
                     VALUES('ticket', 'r_default', 'sha_d', '1111111111111111111111111111111111111111', 'merge-reviewer', '2026-12-16T01:00:00Z')",
                    [],
                )?;
                let default_method: String = db.query_row(
                    "SELECT verified_by FROM ticket_lead_merges WHERE ticket_id='ticket' AND run_id='r_default'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(default_method, "ancestor");

                // Primary key rejects duplicate (ticket_id, run_id).
                assert!(db
                    .execute(
                        "INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at, verified_by)
                         VALUES('ticket', 'r_default', 'sha_d', '1111111111111111111111111111111111111111', 'merge-reviewer', '2026-12-16T01:00:00Z', 'squash_equivalent')",
                        [],
                    )
                    .is_err());

                // CHECK rejects invalid values and NOT NULL rejects NULL.
                assert!(db
                    .execute(
                        "UPDATE ticket_lead_merges SET verified_by='bogus' WHERE run_id='r_default'",
                        [],
                    )
                    .is_err());
                assert!(db
                    .execute(
                        "UPDATE ticket_lead_merges SET verified_by=NULL WHERE run_id='r_default'",
                        [],
                    )
                    .is_err());

                // squash_equivalent is accepted by the upgraded CHECK constraint.
                db.execute(
                    "UPDATE ticket_lead_merges SET verified_by='squash_equivalent' WHERE run_id='r_default'",
                    [],
                )?;

                // ON DELETE CASCADE removes the child row when the parent run is deleted.
                db.execute("DELETE FROM runs WHERE id='r_default'", [])?;
                let remaining: i64 = db.query_row(
                    "SELECT COUNT(*) FROM ticket_lead_merges WHERE run_id='r_default'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(remaining, 0);
                Ok(())
            })
            .unwrap();

        // Re-recording migrated ancestor row as squash_equivalent is refused.
        let mut conflicting = migrated.runs.clone();
        conflicting[0].verified_by = "squash_equivalent".into();
        assert!(matches!(
            reopened.record_lead_merge_settlement(
                "ticket",
                "1111111111111111111111111111111111111111",
                "merge-reviewer",
                &conflicting,
            ),
            Err(Error::Refused(_))
        ));

        // Invalid verified_by is rejected with Error::Invalid.
        let mut invalid = migrated.runs.clone();
        invalid[0].verified_by = "other".into();
        assert!(matches!(
            reopened.record_lead_merge_settlement(
                "ticket",
                "1111111111111111111111111111111111111111",
                "merge-reviewer",
                &invalid,
            ),
            Err(Error::Invalid(_))
        ));
    }

    // 2. Old 2-value CHECK schema (ancestor / patch_equivalent), including ALTER TABLE layout.
    {
        let (dir, store) = fixture();
        store
            .write(|db| {
                db.execute_batch(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES('w2','w2','worker','repo','profile','test','now'),
                               ('w3','w3','worker','repo','profile','test','now');
                     INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                         VALUES('t_anc','hub','repo','Anc','{}','explicit_user',1,'active','now','now'),
                               ('t_patch','hub','repo','Patch','{}','explicit_user',1,'active','now','now');
                     INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                         mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                         VALUES('r_anc','t_anc','hub','w2','req_a','repo','codex','a','mirror','main','base','sha_a','done','agent','now','now'),
                               ('r_patch','t_patch','hub','w3','req_p','repo','codex','p','mirror','main','base','sha_p','done','agent','now','now');
                     DROP TABLE ticket_lead_merges;
                     CREATE TABLE ticket_lead_merges(
                         ticket_id   TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
                         run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                         result_sha  TEXT NOT NULL,
                         merged_sha  TEXT NOT NULL,
                         merger      TEXT NOT NULL,
                         verified_at TEXT NOT NULL,
                         PRIMARY KEY(ticket_id, run_id));
                     ALTER TABLE ticket_lead_merges
                         ADD COLUMN verified_by TEXT NOT NULL DEFAULT 'ancestor' CHECK(verified_by IN ('ancestor','patch_equivalent'));
                     INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at, verified_by)
                         VALUES('t_anc', 'r_anc', 'sha_a', '2222222222222222222222222222222222222222', 'merge-reviewer', '2026-12-17T01:00:00Z', 'ancestor'),
                               ('t_patch', 'r_patch', 'sha_p', '3333333333333333333333333333333333333333', 'merge-reviewer', '2026-12-17T02:00:00Z', 'patch_equivalent');",
                )?;
                Ok(())
            })
            .unwrap();
        drop(store);

        let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
        let anc = reopened.lead_merge_settlement("t_anc").unwrap().unwrap();
        assert_eq!(anc.verified_at, "2026-12-17T01:00:00Z");
        assert_eq!(anc.runs[0].verified_by, "ancestor");

        let patch = reopened.lead_merge_settlement("t_patch").unwrap().unwrap();
        assert_eq!(patch.verified_at, "2026-12-17T02:00:00Z");
        assert_eq!(patch.runs[0].verified_by, "patch_equivalent");

        // No extra temp table left behind.
        reopened
            .read(|db| {
                let extra: i64 = db.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='ticket_lead_merges_rebuilt'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(extra, 0);
                Ok(())
            })
            .unwrap();

        // Cascading delete works on migrated rows when deleting either parent run or ticket.
        reopened
            .write(|db| {
                db.execute("DELETE FROM runs WHERE id='r_anc'", [])?;
                let anc_left: i64 = db.query_row(
                    "SELECT COUNT(*) FROM ticket_lead_merges WHERE ticket_id='t_anc'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(anc_left, 0);

                // Verify ticket_lead_merges DDL still declares both cascading FKs,
                // primary key, default, and the expanded CHECK constraint.
                let sql: String = db.query_row(
                    "SELECT sql FROM sqlite_master WHERE type='table' AND name='ticket_lead_merges'",
                    [],
                    |r| r.get(0),
                )?;
                assert!(sql.contains("REFERENCES tickets(id) ON DELETE CASCADE"));
                assert!(sql.contains("REFERENCES runs(id) ON DELETE CASCADE"));
                assert!(sql.contains("PRIMARY KEY(ticket_id, run_id)"));
                assert!(sql.contains("DEFAULT 'ancestor'"));
                assert!(sql.contains(
                    "CHECK(verified_by IN ('ancestor','patch_equivalent','squash_equivalent'))"
                ));
                Ok(())
            })
            .unwrap();

        // Verify ticket deletion cascades directly when no other table blocks tickets deletion.
        reopened
            .write(|db| {
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                         VALUES('t_del','hub','repo','Del','{}','explicit_user',1,'active','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at, verified_by)
                         VALUES('t_del', 'r_patch', 'sha_p', '4444444444444444444444444444444444444444', 'merge-reviewer', '2026-12-17T03:00:00Z', 'squash_equivalent')",
                    [],
                )?;
                db.execute("DELETE FROM tickets WHERE id='t_del'", [])?;
                let left: i64 = db.query_row(
                    "SELECT COUNT(*) FROM ticket_lead_merges WHERE ticket_id='t_del'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(left, 0);
                // The patch_equivalent row on t_patch for r_patch is untouched.
                let still_there: i64 = db.query_row(
                    "SELECT COUNT(*) FROM ticket_lead_merges WHERE ticket_id='t_patch' AND run_id='r_patch' AND verified_by='patch_equivalent'",
                    [],
                    |r| r.get(0),
                )?;
                assert_eq!(still_there, 1);
                Ok(())
            })
            .unwrap();

        // CHECK rejects invalid values after upgrade.
        reopened
            .write(|db| {
                assert!(db
                    .execute(
                        "UPDATE ticket_lead_merges SET verified_by='invalid' WHERE ticket_id='t_patch'",
                        [],
                    )
                    .is_err());
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn lead_merge_settlement_persists_replays_and_rejects_conflicts_for_squash_equivalent() {
    let (dir, store) = fixture();
    store
        .write(|db| {
            db.execute_batch(
                "UPDATE runs SET status='done', result_sha='sha1', result_source='agent' WHERE id='run';
                 INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w2','w2','worker','repo','profile','test','now');
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                     mirror_remote,base_branch,base_sha,result_sha,status,result_source,created_at,updated_at)
                     VALUES('r2','ticket','hub','w2','req2','repo','codex','task2','mirror','main','sha1','sha2','done','agent','now','now');",
            )?;
            Ok(())
        })
        .unwrap();

    let (_, _, mut candidates) = store.lead_merge_candidates("ticket").unwrap();
    assert_eq!(candidates.len(), 2);
    for c in &mut candidates {
        c.verified_by = "squash_equivalent".into();
    }
    let squash_sha = "5555555555555555555555555555555555555555";

    // Incomplete candidate list is refused.
    assert!(matches!(
        store.record_lead_merge_settlement(
            "ticket",
            squash_sha,
            "merge-reviewer",
            &candidates[..1]
        ),
        Err(Error::Refused(_))
    ));
    assert!(store.lead_merge_settlement("ticket").unwrap().is_none());

    // Invalid verified_by is rejected.
    let mut bad = candidates.clone();
    bad[1].verified_by = "approx_squash".into();
    assert!(matches!(
        store.record_lead_merge_settlement("ticket", squash_sha, "merge-reviewer", &bad),
        Err(Error::Invalid(_))
    ));
    assert!(store.lead_merge_settlement("ticket").unwrap().is_none());

    // Fresh write persists squash_equivalent for both runs.
    let settled = store
        .record_lead_merge_settlement("ticket", squash_sha, "merge-reviewer", &candidates)
        .unwrap();
    assert_eq!(settled.merged_sha, squash_sha);
    assert_eq!(settled.merger, "merge-reviewer");
    assert_eq!(settled.runs.len(), 2);
    assert!(settled
        .runs
        .iter()
        .all(|r| r.verified_by == "squash_equivalent"));

    // Replay is idempotent and preserves verified_at.
    let replayed = store
        .record_lead_merge_settlement("ticket", squash_sha, "merge-reviewer", &candidates)
        .unwrap();
    assert_eq!(replayed, settled);

    // Reopen preserves everything identically.
    drop(store);
    let reopened = Store::open(dir.path().join("state.sqlite")).unwrap();
    let loaded = reopened.lead_merge_settlement("ticket").unwrap().unwrap();
    assert_eq!(loaded, settled);

    // Replay after reopen is still idempotent.
    let replayed_after_reopen = reopened
        .record_lead_merge_settlement("ticket", squash_sha, "merge-reviewer", &candidates)
        .unwrap();
    assert_eq!(replayed_after_reopen, settled);

    // Conflicting verified_by, merged_sha, and merger are refused.
    for other_method in ["ancestor", "patch_equivalent"] {
        let mut conflicting = candidates.clone();
        conflicting[1].verified_by = other_method.into();
        assert!(matches!(
            reopened.record_lead_merge_settlement(
                "ticket",
                squash_sha,
                "merge-reviewer",
                &conflicting,
            ),
            Err(Error::Refused(_))
        ));
    }
    assert!(matches!(
        reopened.record_lead_merge_settlement(
            "ticket",
            "6666666666666666666666666666666666666666",
            "merge-reviewer",
            &candidates,
        ),
        Err(Error::Refused(_))
    ));
    assert!(matches!(
        reopened.record_lead_merge_settlement("ticket", squash_sha, "other-merger", &candidates),
        Err(Error::Refused(_))
    ));

    // JSON default stays ancestor and squash_equivalent round-trips.
    let legacy_json: polyclave_store::LeadMergeRunEvidence =
        serde_json::from_str(r#"{"run_id":"r1","result_sha":"sha1"}"#).unwrap();
    assert_eq!(legacy_json.verified_by, "ancestor");
    let encoded = serde_json::to_string(&settled.runs[0]).unwrap();
    let decoded: polyclave_store::LeadMergeRunEvidence = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, settled.runs[0]);
    assert_eq!(decoded.verified_by, "squash_equivalent");
}

#[test]
fn lead_merge_settlement_migration_rolls_back_on_invalid_existing_verified_by() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    store
        .write(|db| {
            db.execute_batch(
                "DROP TABLE ticket_lead_merges;
                 CREATE TABLE ticket_lead_merges(
                     ticket_id   TEXT NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
                     run_id      TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                     result_sha  TEXT NOT NULL,
                     merged_sha  TEXT NOT NULL,
                     merger      TEXT NOT NULL,
                     verified_at TEXT NOT NULL,
                     verified_by TEXT NOT NULL DEFAULT 'ancestor',
                     PRIMARY KEY(ticket_id, run_id));
                 INSERT INTO ticket_lead_merges(ticket_id, run_id, result_sha, merged_sha, merger, verified_at, verified_by)
                     VALUES('ticket', 'run', 'sha1', '7777777777777777777777777777777777777777', 'merge-reviewer', '2026-12-17T00:00:00Z', 'invalid_method');",
            )?;
            Ok(())
        })
        .unwrap();
    drop(store);

    assert!(Store::open(&path).is_err());

    let db = Connection::open(&path).unwrap();
    let leftover: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='ticket_lead_merges_rebuilt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(leftover, 0);
    let kept: String = db
        .query_row(
            "SELECT verified_by FROM ticket_lead_merges WHERE ticket_id='ticket' AND run_id='run'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, "invalid_method");
}

#[test]
fn migrating_tickets_classifies_legacy_blocked_rows_and_preserves_reason_on_rebuild() {
    let (dir, store) = fixture();
    let path = dir.path().join("state.sqlite");
    drop(store);
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", false).unwrap();
    db.execute_batch(
        "DROP TABLE tickets;
         CREATE TABLE tickets (
           id              TEXT PRIMARY KEY,
           hub_session_id  TEXT NOT NULL REFERENCES sessions(id),
           repo_cwd        TEXT NOT NULL,
           title           TEXT NOT NULL,
           mandate_json    TEXT NOT NULL,
           source_kind     TEXT NOT NULL CHECK (source_kind IN ('explicit_user', 'inferred_event')),
           basis_msg_id    INTEGER UNIQUE REFERENCES messages(id),
           max_runs        INTEGER NOT NULL DEFAULT 4 CHECK (max_runs BETWEEN 1 AND 20),
           runs_used       INTEGER NOT NULL DEFAULT 0 CHECK (runs_used >= 0),
           status          TEXT NOT NULL CHECK (status IN ('proposed', 'active', 'blocked_on_user', 'done', 'cancelled')),
           created_at      TEXT NOT NULL,
           updated_at      TEXT NOT NULL
         );
         INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at) VALUES
           ('ticket','hub','repo','Test','{}','explicit_user',1,0,'active','now','now'),
           ('t-budget','hub','repo','Budget','{}','explicit_user',2,2,'blocked_on_user','now','now'),
           ('t-over','hub','repo','Over','{}','explicit_user',1,2,'blocked_on_user','now','now'),
           ('t-pause','hub','repo','Pause','{}','explicit_user',2,1,'blocked_on_user','now','now'),
           ('t-active','hub','repo','Active','{}','explicit_user',2,2,'active','now','now');",
    )
    .unwrap();
    drop(db);

    let migrated = Store::open(&path).unwrap();
    let reason = |id: &str| migrated.hub_ticket_mandate(id).unwrap().0.blocked_reason;
    assert_eq!(reason("t-budget").as_deref(), Some("budget"));
    assert_eq!(reason("t-over").as_deref(), Some("budget"));
    assert_eq!(reason("t-pause").as_deref(), Some("pause"));
    assert_eq!(reason("t-active"), None);
    migrated
        .read(|db| {
            assert_eq!(
                db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r
                    .get::<_, i64>(
                    0
                ))?,
                0
            );
            Ok(())
        })
        .unwrap();
    migrated
        .write(|db| {
            db.execute("UPDATE tickets SET max_runs=100 WHERE id='t-active'", [])?;
            db.execute("UPDATE tickets SET runs_used=2 WHERE id='t-pause'", [])?;
            Ok(())
        })
        .unwrap();
    drop(migrated);

    // Reopening does not overwrite a pause sitting at runs_used >= max_runs.
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened
            .hub_ticket_mandate("t-pause")
            .unwrap()
            .0
            .blocked_reason
            .as_deref(),
        Some("pause")
    );
}

#[test]
fn budget_paths_record_budget_reason_and_extend_preserves_pause_at_limit() {
    let (_dir, store) = fixture();

    let s1 = store.hub_enqueue("hub", "b-dispatch", "req").unwrap();
    let t1 = store
        .hub_ticket("hub", s1.id, "dispatch", json!({"goal":"work"}), 1)
        .unwrap();
    assert_eq!(t1.blocked_reason, None);
    assert!(serde_json::to_value(&t1)
        .unwrap()
        .get("blocked_reason")
        .is_none());
    store
        .write({
            let id = t1.id.clone();
            move |db| {
                db.execute("UPDATE tickets SET runs_used=1 WHERE id=?1", [&id])?;
                Ok(())
            }
        })
        .unwrap();
    assert!(store
        .hub_ticket_for_dispatch("hub", &t1.id, "repo")
        .is_err());
    let blocked = store.hub_ticket_mandate(&t1.id).unwrap().0;
    assert_eq!(blocked.status, "blocked_on_user");
    assert_eq!(blocked.blocked_reason.as_deref(), Some("budget"));
    assert_eq!(
        serde_json::to_value(&blocked).unwrap()["blocked_reason"],
        "budget"
    );
    let extended = store.extend_ticket_budget(&t1.id, 1).unwrap();
    assert_eq!(extended.status, "active");
    assert_eq!(extended.blocked_reason, None);

    // hub_close_ticket_budget records "budget".
    let s2 = store.hub_enqueue("hub", "b-close", "req").unwrap();
    let t2 = store
        .hub_ticket("hub", s2.id, "close", json!({"goal":"work"}), 1)
        .unwrap();
    store
        .write({
            let id = t2.id.clone();
            move |db| {
                db.execute("UPDATE tickets SET runs_used=1 WHERE id=?1", [&id])?;
                Ok(())
            }
        })
        .unwrap();
    store.hub_close_ticket_budget(&t2.id).unwrap();
    let closed = store.hub_ticket_mandate(&t2.id).unwrap().0;
    assert_eq!(closed.status, "blocked_on_user");
    assert_eq!(closed.blocked_reason.as_deref(), Some("budget"));

    // charge_remote_dispatch exhaustion records "budget".
    let s3 = store.hub_enqueue("hub", "b-remote", "req").unwrap();
    let t3 = store
        .hub_ticket("hub", s3.id, "remote", json!({"goal":"work"}), 1)
        .unwrap();
    store
        .charge_remote_dispatch("hub", "rd-1", "node", &t3.id, "repo")
        .unwrap();
    assert!(matches!(
        store.charge_remote_dispatch("hub", "rd-2", "node", &t3.id, "repo"),
        Err(Error::BudgetExceededError)
    ));
    let remote = store.hub_ticket_mandate(&t3.id).unwrap().0;
    assert_eq!(remote.status, "blocked_on_user");
    assert_eq!(remote.blocked_reason.as_deref(), Some("budget"));

    // A manual pause sitting at its limit stays paused after extend_ticket_budget.
    let s4 = store.hub_enqueue("hub", "b-pause", "req").unwrap();
    let t4 = store
        .hub_ticket("hub", s4.id, "pause", json!({"goal":"work"}), 1)
        .unwrap();
    store
        .write({
            let id = t4.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='pause',runs_used=1 WHERE id=?1",
                    [&id],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let paused_ext = store.extend_ticket_budget(&t4.id, 2).unwrap();
    assert_eq!(paused_ext.status, "blocked_on_user");
    assert_eq!(paused_ext.blocked_reason.as_deref(), Some("pause"));
    assert_eq!(paused_ext.limit, 3);

    // A blocked_on_user row with NULL reason is not lifted even at limit.
    let s5 = store.hub_enqueue("hub", "b-null", "req").unwrap();
    let t5 = store
        .hub_ticket("hub", s5.id, "null", json!({"goal":"work"}), 1)
        .unwrap();
    store
        .write({
            let id = t5.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason=NULL,runs_used=1 WHERE id=?1",
                    [&id],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let null_ext = store.extend_ticket_budget(&t5.id, 1).unwrap();
    assert_eq!(null_ext.status, "blocked_on_user");
    assert_eq!(null_ext.blocked_reason, None);
    assert_eq!(null_ext.limit, 2);

    // A budget block stays blocked until max_runs exceeds runs_used.
    let s6 = store.hub_enqueue("hub", "b-over", "req").unwrap();
    let t6 = store
        .hub_ticket("hub", s6.id, "over", json!({"goal":"work"}), 1)
        .unwrap();
    store
        .write({
            let id = t6.id.clone();
            move |db| {
                db.execute(
                    "UPDATE tickets SET status='blocked_on_user',blocked_reason='budget',runs_used=3 WHERE id=?1",
                    [&id],
                )?;
                Ok(())
            }
        })
        .unwrap();
    let still_blocked = store.extend_ticket_budget(&t6.id, 2).unwrap();
    assert_eq!(still_blocked.status, "blocked_on_user");
    assert_eq!(still_blocked.blocked_reason.as_deref(), Some("budget"));
    assert_eq!(still_blocked.limit, 3);
    let lifted = store.extend_ticket_budget(&t6.id, 1).unwrap();
    assert_eq!(lifted.status, "active");
    assert_eq!(lifted.blocked_reason, None);
    assert_eq!(lifted.limit, 4);
}

#[test]
fn notification_progress_migration_starts_old_channels_at_the_journal_head() {
    use polyclave_proto::NotificationChannelKind;
    use polyclave_store::stage3::NewNotificationChannel;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = Store::open(&path).unwrap();
    let channel = store
        .upsert_notification_channel(NewNotificationChannel {
            id: None,
            kind: NotificationChannelKind::Ntfy,
            label: "Local".into(),
            endpoint: "http://127.0.0.1:9".into(),
            topic: "poly".into(),
            enabled: true,
        })
        .unwrap();
    // The ledger as it was before the columns existed.
    store
        .write(|db| {
            db.execute_batch(
                "ALTER TABLE notification_channels DROP COLUMN position;
                 ALTER TABLE notification_channels DROP COLUMN attempts;
                 ALTER TABLE notification_channels DROP COLUMN retry_at;
                 DROP TABLE notification_failures;",
            )?;
            Ok(())
        })
        .unwrap();
    drop(store);

    let position = |store: &Store| {
        store
            .notification_delivery(&channel.id)
            .unwrap()
            .unwrap()
            .position
    };
    let store = Store::open(&path).unwrap();
    let head: i64 = store
        .read(|db| Ok(db.query_row("SELECT MAX(seq) FROM change_log", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(position(&store), head);
    store
        .write(|db| {
            Store::append_change(
                db,
                polyclave_proto::ChangeTopic::Run,
                "later",
                &serde_json::json!({}),
            )
        })
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(position(&store), head, "a second open changes nothing");
}

#[test]
fn notification_delivery_is_read_from_one_moment() {
    use polyclave_proto::NotificationChannelKind;
    use polyclave_store::stage3::NewNotificationChannel;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    let save = |enabled| {
        store
            .upsert_notification_channel(NewNotificationChannel {
                id: Some("a".into()),
                kind: NotificationChannelKind::Ntfy,
                label: "Local".into(),
                endpoint: "http://127.0.0.1:9".into(),
                topic: "poly".into(),
                enabled,
            })
            .unwrap();
    };
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..300 {
                save(true);
                save(false);
                save(true);
                store.delete_notification_channel("a").unwrap();
            }
            done.store(true, Ordering::Release);
        });
        let mut torn = None;
        while !done.load(Ordering::Acquire) {
            match store.notification_delivery("a") {
                Ok(Some(state)) if !state.channel.enabled => torn = Some("disabled".to_owned()),
                Ok(_) => {}
                Err(err) => torn = Some(err.to_string()),
            }
        }
        assert_eq!(torn, None);
    });
}

#[test]
fn failure_receipt_is_replaced_by_every_escalation() {
    use polyclave_proto::delivery_receipt::{
        FailureCategory, ProtectedActionTier, StructuredFailureReceipt,
    };
    let receipt = |category| StructuredFailureReceipt {
        category,
        tier: ProtectedActionTier::Ordinary,
        summary: "stopped".into(),
        affected_paths: Vec::new(),
        expected_sha: None,
        observed_sha: None,
        recoverable: true,
        next_action: "look".into(),
        evidence_refs: Vec::new(),
        recorded_at: "2026-12-23T00:00:00.000Z".into(),
    };
    for armed in [false, true] {
        let (_dir, store) = fixture();
        let gate = store
            .create_pr_gate(NewPrGate {
                run_id: "run".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/x".into(),
                base_sha: "base".into(),
                head_sha: "head".into(),
                touched_paths: vec![],
            })
            .unwrap();
        let stale = receipt(FailureCategory::HostCheckFailed);
        store
            .record_pr_gate_check_failure(&gate.id, "check failed", &stale)
            .unwrap();
        // Another status keeps the reason; only an escalation has its own.
        store
            .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
            .unwrap();
        assert_eq!(
            store.pr_gate_failure_receipt(&gate.id).unwrap(),
            Some(stale)
        );
        if armed {
            store
                .write(|db| {
                    db.execute(
                        "UPDATE pr_gates SET status='auto_merge_armed', auto_merge_armed=1",
                        [],
                    )?;
                    Ok(())
                })
                .unwrap();
            let moved = receipt(FailureCategory::TargetMoved);
            let stopped = store.disarm_and_escalate(&gate.id, "head", &moved).unwrap();
            assert_eq!(stopped.status, PrGateStatus::Escalated);
            assert_eq!(
                store.pr_gate_failure_receipt(&gate.id).unwrap(),
                Some(moved)
            );
        } else {
            store
                .set_pr_gate_status(&gate.id, PrGateStatus::Escalated)
                .unwrap();
            assert_eq!(store.pr_gate_failure_receipt(&gate.id).unwrap(), None);
        }
    }
}

#[test]
fn failure_receipt_and_combined_head_upgrade_a_legacy_ledger_and_round_trip() {
    use polyclave_proto::delivery_receipt::{
        FailureCategory, ProtectedActionTier, StructuredFailureReceipt,
    };

    // `rebuild` also gives the ledger an older status CHECK, so that opening it
    // rebuilds the whole table instead of only adding columns.
    for rebuild in [false, true] {
        let (dir, store) = fixture();
        let path = dir.path().join("state.sqlite");
        let gate = store
            .create_pr_gate(NewPrGate {
                run_id: "run".into(),
                repo_slug: "org/repo".into(),
                branch: "feat/legacy".into(),
                base_sha: "base".into(),
                head_sha: "head".into(),
                touched_paths: vec!["src/**".into()],
            })
            .unwrap();
        drop(store);
        let age_check = |db: &Connection| {
            if rebuild {
                db.execute_batch("PRAGMA writable_schema=ON; UPDATE sqlite_master SET sql=replace(sql, '''awaiting_checks'', ', '') WHERE name='pr_gates'; PRAGMA writable_schema=OFF;").unwrap();
            }
        };
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "ALTER TABLE pr_gates DROP COLUMN failure_receipt_json;
             ALTER TABLE pr_gates DROP COLUMN combined_head_sha;",
        )
        .unwrap();
        age_check(&db);
        drop(db);

        let store = Store::open(&path).unwrap();
        assert_eq!(store.pr_gate(&gate.id).unwrap(), gate);
        assert_eq!(store.pr_gate_failure_receipt(&gate.id).unwrap(), None);
        assert_eq!(store.pr_gate_combined_head(&gate.id).unwrap(), None);
        assert!(matches!(
            store.pr_gate_failure_receipt("missing"),
            Err(Error::NotFound)
        ));

        store
            .record_verified_combination(&gate, "combined", true)
            .unwrap();
        let receipt = StructuredFailureReceipt {
            category: FailureCategory::MergeConflict,
            tier: ProtectedActionTier::Ordinary,
            summary: "conflict".into(),
            affected_paths: vec!["src/a.rs".into()],
            expected_sha: Some("expected".into()),
            observed_sha: None,
            recoverable: true,
            next_action: "rework".into(),
            evidence_refs: vec!["ticket:T1".into()],
            recorded_at: "2026-12-23T00:00:00.000Z".into(),
        };
        store
            .record_pr_gate_failure_receipt(&gate.id, &receipt)
            .unwrap();
        drop(store);

        // Both values survive a restart, and a rebuild of the populated table.
        let db = Connection::open(&path).unwrap();
        age_check(&db);
        drop(db);
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.pr_gate_failure_receipt(&gate.id).unwrap(),
            Some(receipt.clone())
        );
        assert_eq!(
            store.pr_gate_combined_head(&gate.id).unwrap().as_deref(),
            Some("combined")
        );
        // An escalation without a structured reason must not keep the old one.
        store
            .set_pr_gate_escalated_detail(&gate.id, "other")
            .unwrap();
        assert_eq!(store.pr_gate_failure_receipt(&gate.id).unwrap(), None);
        // A closed gate is not changed by a late refusal.
        store
            .record_pr_gate_failure_receipt(&gate.id, &receipt)
            .unwrap();
        assert_eq!(store.pr_gate_failure_receipt(&gate.id).unwrap(), None);
    }
}
