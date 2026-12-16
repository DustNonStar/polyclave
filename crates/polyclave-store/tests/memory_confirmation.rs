use polyclave_proto::{MemoryKind, MemoryStatus};
use polyclave_store::{Changes, Curator, Error, MemoryAction, Store};
use serde_json::json;
use std::sync::{Arc, Barrier};

fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("memory.sqlite")).unwrap();
    store
        .write(|db| {
            db.execute_batch(
                r#"INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,status,
                          created_by,evidence_json,created_at,updated_at)
                   VALUES
                   ('first','project','repo','constraint','Rule','One','candidate','hub',NULL,'now','now'),
                   ('second','project','repo','constraint','Rule','Two','candidate','manager',
                    '{"source":"fixture"}','now','now'),
                   ('third','project','repo','constraint','Rule','Three','candidate','hub',NULL,'now','now');"#,
            )?;
            Ok(())
        })
        .unwrap();
    (dir, store)
}

fn event_count(store: &Store) -> usize {
    let Changes::Events(events) = store.changes(None).unwrap() else {
        panic!("unexpected resync");
    };
    events.len()
}

#[test]
fn user_correction_cannot_lose_protection_through_an_ordinary_successor() {
    let (_dir, store) = fixture();
    let (hub, _) = store.project_hub("repo", "Test").unwrap();
    let message = store
        .hub_enqueue(&hub, "request", "Keep this rule")
        .unwrap();
    let draft = store
        .draft_correction(
            &hub,
            message.id,
            MemoryKind::Constraint,
            "Rule",
            "Keep this rule",
        )
        .unwrap();
    let old = store
        .curate_memory("repo", &draft.id, Curator::User, MemoryAction::Commit)
        .unwrap();
    let before = event_count(&store);
    let replace = MemoryAction::Supersede(old.id.clone());
    assert!(matches!(
        store.curate_memory("repo", "second", Curator::Hub, replace.clone()),
        Err(Error::ConflictError)
    ));
    assert_eq!(event_count(&store), before);
    assert_eq!(
        store.find_memory(Default::default()).unwrap(),
        std::slice::from_ref(&old)
    );

    let next = store
        .curate_memory("repo", "second", Curator::User, replace)
        .unwrap();
    assert_eq!(next.supersedes_id, Some(old.id));
    assert_eq!(next.status, MemoryStatus::Verified);
    assert_eq!(next.created_by, "manager");
    assert_eq!(
        next.evidence,
        Some(json!({"source":"fixture","requires_user_confirmation":true}))
    );
    assert!(matches!(
        store.curate_memory("repo", "second", Curator::Hub, MemoryAction::Archive),
        Err(Error::ConflictError)
    ));
    assert!(matches!(
        store.curate_memory(
            "repo",
            "third",
            Curator::Hub,
            MemoryAction::Supersede("second".into())
        ),
        Err(Error::ConflictError)
    ));
    assert_eq!(store.find_memory(Default::default()).unwrap(), [next]);
}

#[test]
fn confirmation_applies_to_both_sides_independently_of_provenance() {
    for (author, evidence) in [
        ("hub", Some(r#"{"requires_user_confirmation":true}"#)),
        ("user", None),
        ("host", None),
    ] {
        let (_dir, store) = fixture();
        store
            .write(move |db| {
                db.execute(
                    "UPDATE memory_items SET created_by=?1,evidence_json=?2 WHERE id='second'",
                    rusqlite::params![author, evidence],
                )?;
                Ok(())
            })
            .unwrap();
        store
            .curate_memory("repo", "first", Curator::Hub, MemoryAction::Commit)
            .unwrap();
        let replace = MemoryAction::Supersede("first".into());
        assert!(matches!(
            store.curate_memory("repo", "second", Curator::Hub, replace.clone()),
            Err(Error::ConflictError)
        ));
        let protected = store
            .curate_memory("repo", "second", Curator::User, replace)
            .unwrap();
        assert!(matches!(
            store.curate_memory(
                "repo",
                "third",
                Curator::Hub,
                MemoryAction::Supersede("second".into())
            ),
            Err(Error::ConflictError)
        ));
        assert_eq!(store.find_memory(Default::default()).unwrap(), [protected]);
    }
}

#[test]
fn competing_ordinary_supersedes_publish_only_one_successor() {
    let (_dir, store) = fixture();
    store
        .curate_memory("repo", "first", Curator::Hub, MemoryAction::Commit)
        .unwrap();
    let before = event_count(&store);
    let barrier = Arc::new(Barrier::new(2));
    let handles = ["second", "third"].map(|id| {
        let store = store.clone();
        let barrier = barrier.clone();
        std::thread::spawn(move || {
            barrier.wait();
            store.curate_memory(
                "repo",
                id,
                Curator::Hub,
                MemoryAction::Supersede("first".into()),
            )
        })
    });
    let winner = match handles.map(|handle| handle.join().unwrap()) {
        [Ok(item), Err(Error::ConflictError)] | [Err(Error::ConflictError), Ok(item)] => item,
        other => panic!("expected exactly one winning replacement: {other:?}"),
    };
    assert_eq!(winner.supersedes_id.as_deref(), Some("first"));
    assert_eq!(event_count(&store), before + 2);
    let winner_id = winner.id.clone();
    assert_eq!(store.find_memory(Default::default()).unwrap(), [winner]);

    // The loser remains a candidate and may target the new current version.
    let loser = if winner_id == "second" {
        "third"
    } else {
        "second"
    };
    let next = store
        .curate_memory(
            "repo",
            loser,
            Curator::Hub,
            MemoryAction::Supersede(winner_id.clone()),
        )
        .unwrap();
    assert_eq!(next.supersedes_id, Some(winner_id));
}

#[test]
fn failed_promotion_rolls_back_old_status_and_change_event() {
    let (_dir, store) = fixture();
    let old = store
        .curate_memory("repo", "first", Curator::Hub, MemoryAction::Commit)
        .unwrap();
    let before = event_count(&store);
    store.write(|db| {
        db.execute_batch(
            "CREATE TRIGGER fail_promotion BEFORE UPDATE OF status ON memory_items
             WHEN NEW.id='second' AND NEW.status='verified' BEGIN SELECT RAISE(ABORT,'fixture'); END;"
        )?;
        Ok(())
    }).unwrap();
    assert!(matches!(
        store.curate_memory(
            "repo",
            "second",
            Curator::Hub,
            MemoryAction::Supersede("first".into())
        ),
        Err(Error::Sql(_))
    ));
    assert_eq!(event_count(&store), before);
    assert_eq!(store.find_memory(Default::default()).unwrap(), [old]);
    store
        .curate_memory("repo", "second", Curator::Hub, MemoryAction::Archive)
        .unwrap();
    assert!(matches!(
        store.curate_memory(
            "repo",
            "second",
            Curator::Hub,
            MemoryAction::Supersede("first".into())
        ),
        Err(Error::ConflictError)
    ));
}
