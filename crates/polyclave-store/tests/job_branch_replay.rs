//! Registration of host-replayed job branch commits.
use polyclave_store::{Error, Store};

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
