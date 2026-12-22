use polyclave_proto::ChangeTopic;
use polyclave_store::{maintenance::MaintenanceResult, Changes, Store};

const JOB: &str = "build_cache_sweep";

fn pass(store: &Store, at: i64, result: Option<(u64, u64)>) -> u32 {
    store.start_maintenance(JOB, "bytes", at, at + 1).unwrap();
    let result = result.map(|(eligible, effect)| MaintenanceResult {
        eligible,
        done: 0,
        effect,
        ..Default::default()
    });
    store.finish_maintenance(JOB, at, at + 10, result).unwrap();
    store.maintenance_job(JOB).unwrap().unwrap().ineffective
}

#[test]
fn an_existing_ledger_gains_the_table_once_and_keeps_its_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db.sqlite");
    let store = Store::open(&path).unwrap();
    store.project_hub("/a", "a").unwrap();
    // A ledger written before the table existed.
    store
        .write(|db| {
            db.execute_batch("DROP TABLE maintenance_jobs")?;
            Ok(())
        })
        .unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.maintenance_job(JOB).unwrap(), None);
    pass(&store, 100, Some((3, 0)));
    let row = store.maintenance_job(JOB).unwrap();
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.maintenance_job(JOB).unwrap(), row);
}

#[test]
fn unfinished_and_failed_passes_keep_unknown_values() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    pass(&store, 100, Some((3, 7)));
    store.start_maintenance(JOB, "bytes", 200, 201).unwrap();
    let row = store.maintenance_job(JOB).unwrap().unwrap();
    assert_eq!((row.started_at, row.finished_at), (Some(200), None));
    assert_eq!((row.eligible, row.done, row.effect), (None, None, None));
    assert_eq!(row.due_at, 201);
    store.finish_maintenance(JOB, 205, 300, None).unwrap();
    let row = store.maintenance_job(JOB).unwrap().unwrap();
    assert_eq!((row.finished_at, row.due_at), (Some(205), 300));
    assert_eq!((row.eligible, row.done, row.effect), (None, None, None));
    assert_eq!(row.reason.as_deref(), Some("failed"));
}

#[test]
fn the_consecutive_count_follows_the_effect_of_each_pass() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    let idle = Some((0, 0));
    let stuck = Some((2, 0));
    let works = Some((2, 9));
    for (at, (result, count)) in [
        (stuck, 1),
        (idle, 0), // not consecutive
        (stuck, 1),
        (stuck, 2),
        (stuck, 3),
        (idle, 0), // nothing is stuck any more, so a raised notice closes
        (stuck, 1),
        (stuck, 2),
        (works, 0),
        (None, 1),
        (None, 2),
        (idle, 0), // the job runs again and has nothing left
        (None, 1),
        (stuck, 2),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(pass(&store, at as i64, result), count, "pass {at}");
    }
}

/// The count after a pass that did not look at everything.
fn partial_pass(store: &Store, at: i64, eligible: u64, effect: u64) -> u32 {
    store.start_maintenance(JOB, "bytes", at, at + 1).unwrap();
    let result = MaintenanceResult {
        eligible,
        effect,
        partial: true,
        ..Default::default()
    };
    store
        .finish_maintenance(JOB, at, at + 10, Some(result))
        .unwrap();
    store.maintenance_job(JOB).unwrap().unwrap().ineffective
}

#[test]
fn a_partial_pass_leaves_the_count_unless_it_freed_something() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    pass(&store, 0, Some((2, 0)));
    for eligible in [0, 5] {
        assert_eq!(partial_pass(&store, 1, eligible, 0), 1);
    }
    pass(&store, 2, Some((2, 0)));
    for eligible in [0, 5] {
        assert_eq!(partial_pass(&store, 3, eligible, 0), 2);
    }
    assert_eq!(partial_pass(&store, 4, 5, 9), 0);
}

#[test]
fn a_pass_that_never_finished_counts_as_failed_when_the_next_starts() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("db.sqlite")).unwrap();
    // The first start finds no earlier pass; each later one finds a lost pass.
    let counts: Vec<_> = (0..4)
        .map(|at| {
            store.start_maintenance(JOB, "bytes", at, at + 1).unwrap();
            store.maintenance_job(JOB).unwrap().unwrap().ineffective
        })
        .collect();
    assert_eq!(counts, [0, 1, 2, 3]);
    let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
        panic!("journal trimmed");
    };
    let notices: Vec<_> = events
        .iter()
        .map(|e| (e.topic, e.entity_id.as_str(), e.payload["status"].as_str()))
        .collect();
    assert_eq!(notices, [(ChangeTopic::Notification, JOB, Some("failing"))]);
}
