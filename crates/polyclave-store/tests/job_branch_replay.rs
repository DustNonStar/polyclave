//! Registration of host-replayed job branch commits.
use polyclave_proto::{PrGateDto, PrGateStatus, ScmPolicy};
use polyclave_store::{Delivery, Error, GateSettlement, NewJobBranchPrGate, Store};

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

/// Tickets `ta` and `tb` each have one R1-verified Run whose result is `aaa…`
/// or `bbb…`.
fn setup() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    let (hub, _) = store.project_hub("/repo", "Hub").unwrap();
    store
        .write(move |db| {
            for (id, n) in [("a", 1), ("b", 2)] {
                let result = sha(id.chars().next().unwrap());
                db.execute_batch(&format!(
                    r#"INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at) VALUES('w{id}','w','worker','/repo','builtin-hub','default','now');
                    INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at) VALUES('t{id}','{hub}','/repo','t','{{}}','explicit_user','active','now','now');
                    INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,result_sha,result_source,accepted_attempt_id,created_at,updated_at)
                      VALUES('r{id}','t{id}','{hub}','w{id}','q{id}','/repo','codex','i','m','main','base','done','{result}','agent',{n},'now','now');
                    INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at) VALUES({n},'r{id}',1,'b','/w','completed','now');
                    INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES({n},'w{id}','r{id}',{n},'start','completed','authorized','h','b','tok{id}','now');
                    INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at) VALUES('r{id}',{n},{n},1,'{{"sha":"{result}"}}','now');"#
                ))?;
            }
            Ok(())
        })
        .unwrap();
    (dir, store)
}

fn rows(store: &Store) -> i64 {
    store
        .read(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM ticket_replay_commits", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap()
}

#[test]
fn a_replay_is_registered_once_with_its_audit_fields_and_belongs_to_one_ticket() {
    let (_dir, store) = setup();
    let (source, base, replay) = (sha('a'), sha('0'), sha('1'));
    let register = |ticket: &str, run: &str, source: &str, base: &str, replay: &str| {
        store.register_ticket_replay(ticket, run, source, base, replay)
    };
    assert!(register("ta", "ra", &source, &base, &replay).unwrap());
    assert!(!register("ta", "ra", &source, &base, &replay).unwrap());
    let found = store.ticket_replays("ta").unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].ticket_id.as_str(),
            found[0].source_run_id.as_str(),
            &found[0].source_sha,
            &found[0].base_sha,
            &found[0].replay_sha,
        ),
        ("ta", "ra", &source, &base, &replay)
    );
    assert!(found[0].recorded_at.ends_with('Z'));
    assert!(store.ticket_replays("tb").unwrap().is_empty());

    // The same commit under another Ticket, or on another recorded base.
    for refused in [
        register("tb", "rb", &sha('b'), &base, &replay),
        register("ta", "ra", &source, &sha('2'), &replay),
        // Another Ticket's own result can never become this Ticket's replay.
        register("ta", "ra", &source, &base, &sha('b')),
    ] {
        assert!(matches!(refused, Err(Error::ConflictError)), "{refused:?}");
    }
    assert_eq!(rows(&store), 1);

    // Taking it back is limited to the owning Ticket.
    store.remove_ticket_replay("tb", &replay).unwrap();
    assert_eq!(rows(&store), 1);
    store.remove_ticket_replay("ta", &replay).unwrap();
    assert_eq!(rows(&store), 0);
}

#[test]
fn only_a_verified_result_of_an_active_ticket_can_be_replayed() {
    for change in [
        "UPDATE results SET accepted=0",
        "UPDATE results SET payload_json='{\"sha\":\"other\"}'",
        "UPDATE runs SET result_source='user'",
        "UPDATE runs SET status='needs_review'",
        "UPDATE runs SET detail='unverified'",
        "UPDATE runs SET result_sha=NULL, observed_sha=result_sha",
        "UPDATE tickets SET status='done'",
    ] {
        let (_dir, store) = setup();
        store
            .write(move |db| Ok(db.execute_batch(change)?))
            .unwrap();
        assert!(
            matches!(
                store.register_ticket_replay("ta", "ra", &sha('a'), &sha('0'), &sha('1')),
                Err(Error::ConflictError)
            ),
            "{change}"
        );
        assert_eq!(rows(&store), 0);
    }
    let (_dir, store) = setup();
    for (ticket, run, source) in [("ta", "rb", 'b'), ("tb", "ra", 'a'), ("ta", "ra", 'c')] {
        assert!(matches!(
            store.register_ticket_replay(ticket, run, &sha(source), &sha('0'), &sha('1')),
            Err(Error::ConflictError)
        ));
    }
    for (base, replay) in [
        (sha('0'), sha('a')),
        (sha('0'), sha('0')),
        (sha('a'), sha('1')),
        (sha('0'), "main".into()),
        (sha('0'), sha('A')),
    ] {
        assert!(matches!(
            store.register_ticket_replay("ta", "ra", &sha('a'), &base, &replay),
            Err(Error::Invalid(_))
        ));
    }
    assert_eq!(rows(&store), 0);
}

#[test]
fn an_older_ledger_gains_the_table_and_reopening_keeps_its_rows() {
    let (dir, store) = setup();
    store
        .write(|db| Ok(db.execute_batch("DROP TABLE ticket_replay_commits")?))
        .unwrap();
    drop(store);
    let path = dir.path().join("db.sqlite");
    let store = Store::open(&path).unwrap();
    assert!(store.ticket_replays("ta").unwrap().is_empty());
    assert!(store
        .register_ticket_replay("ta", "ra", &sha('a'), &sha('0'), &sha('1'))
        .unwrap());
    let before = store.ticket_replays("ta").unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.ticket_replays("ta").unwrap(), before);
}

/// The source `aaa…` of `ta` was replayed as `111…` on `000…`, and a job branch
/// gate of that head was approved. With `merge` it is also merged: locally by
/// fast-forward, or by a hosted PR that GitHub squashed. `change` runs last.
fn replayed_gate(
    policy: ScmPolicy,
    merge: bool,
    change: &str,
) -> (tempfile::TempDir, Store, PrGateDto) {
    let (dir, store) = setup();
    let (base, head) = (sha('0'), sha('1'));
    assert!(store
        .register_ticket_replay("ta", "ra", &sha('a'), &base, &head)
        .unwrap());
    let gate = store
        .create_job_branch_pr_gate(
            NewJobBranchPrGate {
                run_id: "ra".into(),
                ticket_id: "ta".into(),
                repo_slug: "org/repo".into(),
                job_branch: "lead/job".into(),
                base_branch: "main".into(),
                base_sha: base,
                head_sha: head.clone(),
                touched_paths: vec![],
            },
            None,
            Some(policy),
            None,
        )
        .unwrap();
    let hosted = policy != ScmPolicy::LocalOnly;
    if hosted {
        store
            .record_pr_opened(&gate.id, 42, "https://example.invalid/42")
            .unwrap();
    }
    let mut gate = store
        .set_pr_gate_status(&gate.id, PrGateStatus::AwaitingHumanApproval)
        .unwrap();
    if hosted {
        gate = store.approve_pr_gate(&gate.id, &head).unwrap();
    }
    if merge && hosted {
        let delivery = Delivery::Hosted {
            repo_slug: "org/repo".into(),
            pr: 42,
            merger: None,
            observed: false,
        };
        let settlement = GateSettlement::new(&gate, delivery, None);
        let (merged, anomaly) = store
            .checkpoint_delivery(&gate, settlement, Some(&sha('5')), None)
            .unwrap();
        assert_eq!(anomaly, None);
        gate = merged;
    } else if merge {
        gate = store
            .record_local_job_branch_merged(&gate.id, &head, &head, "local")
            .unwrap();
    }
    assert_eq!(gate.status == PrGateStatus::Merged, merge);
    let change = change.to_owned();
    store
        .write(move |db| Ok(db.execute_batch(&change)?))
        .unwrap();
    (dir, store, gate)
}

fn ticket_status(store: &Store, ticket: &'static str) -> String {
    store
        .read(move |db| {
            Ok(
                db.query_row("SELECT status FROM tickets WHERE id=?1", [ticket], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap()
}

const POLICIES: [ScmPolicy; 2] = [ScmPolicy::LocalOnly, ScmPolicy::SingleAccount];

#[test]
fn a_merged_replay_closes_its_ticket() {
    for policy in POLICIES {
        for change in [
            "",
            // An earlier Run that the source was built on landed with it.
            "UPDATE runs SET ticket_id='ta', result_sha='base', base_sha='older' WHERE id='rb'",
        ] {
            let (_dir, store, _) = replayed_gate(policy, true, change);
            assert_eq!(store.close_ticket("ta", "done").unwrap().status, "done");

            let (_dir, store, gate) = replayed_gate(policy, true, change);
            store.auto_close_ticket_for_gate(&gate).unwrap();
            assert_eq!(ticket_status(&store, "ta"), "done", "{policy:?} {change}");
            assert_eq!(ticket_status(&store, "tb"), "active");
        }
    }
}

#[test]
fn a_replay_without_its_exact_merged_delivery_keeps_the_ticket_open() {
    let blocked = |policy, merge, change: &str| {
        let (_dir, store, gate) = replayed_gate(policy, merge, change);
        store.auto_close_ticket_for_gate(&gate).unwrap();
        let refused = store.close_ticket("ta", "done");
        assert!(
            matches!(refused, Err(Error::Refused(_))),
            "{policy:?} {change}: {refused:?}"
        );
        assert_eq!(ticket_status(&store, "ta"), "active");
    };
    let (b, c) = (sha('b'), sha('c'));
    for policy in POLICIES {
        blocked(policy, false, "");
        for change in [
            "DELETE FROM ticket_replay_commits",
            // Registered for another Ticket, alone or with that Ticket's source.
            "UPDATE ticket_replay_commits SET ticket_id='tb'",
            &format!(
                "UPDATE ticket_replay_commits
                 SET ticket_id='tb', source_run_id='rb', source_sha='{b}'"
            ),
            &format!("UPDATE ticket_replay_commits SET replay_sha='{c}'"),
            "UPDATE ticket_replay_commits SET source_run_id='rb'",
            &format!("UPDATE ticket_replay_commits SET source_sha='{c}'"),
            // The Run has another result than the replayed one.
            &format!("UPDATE runs SET result_sha='{c}' WHERE id='ra'"),
            "UPDATE runs SET base_branch='release' WHERE id='ra'",
            "UPDATE runs SET result_source='user', resolution='accept' WHERE id='ra'",
            "UPDATE pr_gates SET merger_anomaly='held'",
            "UPDATE pr_gates SET merged_sha=NULL",
            // Other work of this Ticket that the replay does not contain.
            "UPDATE runs SET ticket_id='ta' WHERE id='rb'",
            "UPDATE runs SET ticket_id='ta', status='needs_review' WHERE id='rb'",
            "UPDATE runs SET ticket_id='ta', status='running' WHERE id='rb'",
        ] {
            blocked(policy, true, change);
        }
    }
    // A local merge must land the replay itself; a hosted one needs its journal.
    let moved = format!("UPDATE pr_gates SET merged_sha='{c}'");
    blocked(ScmPolicy::LocalOnly, true, &moved);
    for change in [
        "UPDATE pr_gates SET settlement_json=NULL",
        "UPDATE pr_gates SET settlement_json=json_set(settlement_json,'$.head','other')",
        "UPDATE pr_gates SET pr_number=43",
    ] {
        blocked(ScmPolicy::SingleAccount, true, change);
    }
}
