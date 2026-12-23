//! Persisted stage authorization: identity, project separation and the remote fence.
use polyclave_store::{Error, Store};
use rusqlite::params;

fn setup() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    for name in ["a", "b"] {
        let repo = format!("/{name}");
        let (hub, _) = store.project_hub(&repo, name).unwrap();
        store
            .write(move |db| {
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                     VALUES(?1,?2,?3,'t','{}','explicit_user',9,'active','now','now')",
                    params![format!("ticket-{name}"), hub, repo],
                )?;
                Ok(())
            })
            .unwrap();
    }
    (dir, store)
}

fn authorize(
    store: &Store,
    repo: &str,
    stage: &str,
    epoch: u64,
    tickets: &[&str],
    cleanup: Option<&str>,
) -> Result<(), Error> {
    let tickets: Vec<_> = tickets.iter().map(|t| t.to_string()).collect();
    store
        .authorize_stage(repo, stage, epoch, 4, &tickets, cleanup, "user")
        .map(|_| ())
}

fn allowed(store: &Store, repo: &str, ticket: &str) -> bool {
    let checked = store.read(|db| Store::check_stage_dispatch(db, repo, Some(ticket), false, None));
    match checked {
        Ok(slot) => slot.is_some(),
        Err(Error::Refused(_)) => false,
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn projects_with_the_same_stage_name_stay_separate_across_reopen() {
    let (dir, store) = setup();
    for repo in ["/a", "/b"] {
        authorize(&store, repo, "stage", 1, &["ticket-a", "ticket-b"], None).unwrap();
    }
    store
        .reach_stage_endpoint("/a", "stage", 1, "host")
        .unwrap();
    drop(store);
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    assert!(!allowed(&store, "/a", "ticket-a"));
    assert!(allowed(&store, "/b", "ticket-b"));
    // An unregistered spelling must not look like a project without a stage.
    assert!(matches!(
        authorize(&store, "/unknown", "stage", 1, &[], None),
        Err(Error::NotFound)
    ));
    assert!(matches!(
        store.stage_dispatch_state("/unknown"),
        Err(Error::NotFound)
    ));
}

#[test]
fn a_new_stage_needs_the_endpoint_a_newer_epoch_and_an_unused_name() {
    let (_dir, store) = setup();
    let conflict = |result| assert!(matches!(result, Err(Error::ConflictError)));
    authorize(&store, "/a", "one", 5, &["ticket-a"], None).unwrap();
    conflict(authorize(&store, "/a", "one", 5, &["ticket-a"], None));
    conflict(authorize(&store, "/a", "two", 6, &["ticket-a"], None));
    // Late messages of another stage or epoch cannot act.
    for (stage, epoch) in [("one", 4), ("zero", 5)] {
        conflict(
            store
                .reach_stage_endpoint("/a", stage, epoch, "host")
                .map(|_| ()),
        );
    }
    store.reach_stage_endpoint("/a", "one", 5, "host").unwrap();
    store
        .pause_stage_for_fault("/a", "one", 5, "fault", "host")
        .unwrap();
    conflict(authorize(&store, "/a", "two", 6, &["ticket-a"], None));
    store.resume_stage_fault("/a", "one", 5, "user").unwrap();
    authorize(&store, "/a", "two", 6, &["ticket-a"], None).unwrap();
    assert!(allowed(&store, "/a", "ticket-a"));
    store.reach_stage_endpoint("/a", "two", 6, "host").unwrap();
    conflict(authorize(&store, "/a", "one", 7, &["ticket-a"], None));
}

#[test]
fn a_stage_has_one_cleanup_ticket_and_it_never_was_a_planned_one() {
    let (_dir, store) = setup();
    assert!(matches!(
        authorize(&store, "/a", "one", 1, &["ticket-a"], Some("ticket-a")),
        Err(Error::Invalid(_))
    ));
    authorize(&store, "/a", "one", 1, &["ticket-a"], None).unwrap();
    let conflict = |result| assert!(matches!(result, Err(Error::ConflictError)));
    conflict(authorize(&store, "/a", "one", 2, &[], Some("ticket-a")));
    authorize(&store, "/a", "one", 2, &["ticket-a"], Some("clean")).unwrap();
    assert!(allowed(&store, "/a", "clean"));
    conflict(authorize(&store, "/a", "one", 3, &["ticket-a"], None));
    conflict(authorize(&store, "/a", "one", 3, &[], Some("clean-2")));
}

#[test]
fn stage_mode_refuses_remote_dispatches_it_cannot_count() {
    let (dir, store) = setup();
    let hub = store.project_hub("/a", "a").unwrap().0;
    let other = store.project_hub("/b", "b").unwrap().0;
    let send = |store: &Store, hub: &str, key: &str, ticket: &str, repo: &str| {
        store
            .charge_remote_dispatch(hub, key, "node", ticket, repo)
            .map(|_| ())
    };
    send(&store, &hub, "before", "ticket-a", "/a").unwrap();
    store
        .record_remote_dispatch_outcome(
            &hub,
            "before",
            polyclave_store::remote_dispatch::RemoteOutcome::Refused,
            None,
            None,
        )
        .unwrap();
    authorize(&store, "/a", "one", 1, &["ticket-a"], None).unwrap();
    drop(store);
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    for key in ["before", "after"] {
        assert!(matches!(
            send(&store, &hub, key, "ticket-a", "/a"),
            Err(Error::ConflictError)
        ));
    }
    // The refused debit was rolled back, and the other project is unaffected.
    let used: u32 = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT runs_used FROM tickets WHERE id='ticket-a'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(used, 1);
    send(&store, &other, "fine", "ticket-b", "/b").unwrap();
}
