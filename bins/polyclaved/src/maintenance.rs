//! Runs each maintenance job by its ledger row instead of process uptime.

use polyclave_store::{maintenance::MaintenanceResult, Store};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Seconds from the end of one pass to the start of the next.
pub(crate) const INTERVAL: i64 = 3600;
/// Seconds before a pass that did not finish is due again.
pub(crate) const RETRY: i64 = 300;
/// A due time this much beyond a whole interval means the clock was set back.
const CLOCK_SLACK: i64 = 300;
/// Longest sleep between two looks at the wall clock, which also moves while
/// the host sleeps or when it is corrected.
const POLL: i64 = 60;

/// Never returns. The ledger and the pass both run off the async threads.
pub(crate) async fn schedule(
    store: Store,
    job: &'static str,
    pass: impl Fn() -> Option<MaintenanceResult> + Clone + Send + 'static,
) {
    loop {
        let (store, pass) = (store.clone(), pass.clone());
        let wait = tokio::task::spawn_blocking(move || run_job_if_due(&store, job, unix_now, pass))
            .await
            .unwrap_or_else(|err| {
                eprintln!("{job} task failed: {err}");
                Duration::from_secs(POLL as u64)
            });
        tokio::time::sleep(wait).await;
    }
}

/// Runs `pass` if the ledger says `job` is due and returns how long to wait
/// before looking again. A pass that returns `None` or panics is recorded as
/// failed.
fn run_job_if_due(
    store: &Store,
    job: &'static str,
    clock: impl Fn() -> i64,
    pass: impl FnOnce() -> Option<MaintenanceResult>,
) -> Duration {
    let run = || -> polyclave_store::Result<i64> {
        let now = clock();
        if let Some(row) = store.maintenance_job(job)? {
            let left = row.due_at.saturating_sub(now);
            if left > 0 && left <= INTERVAL + CLOCK_SLACK {
                return Ok(left.min(POLL));
            }
            if row.finished_at.is_none() {
                eprintln!("the previous {job} did not finish");
            }
        }
        // Without a record of the start, a crash would repeat the pass at once.
        store.start_maintenance(job, "bytes", now, now + RETRY)?;
        let result = catch_unwind(AssertUnwindSafe(pass)).unwrap_or(None);
        let end = clock();
        store.finish_maintenance(job, end, end + INTERVAL, result)?;
        Ok(POLL)
    };
    let wait = run().unwrap_or_else(|err| {
        eprintln!("{job} ledger unavailable: {err}");
        POLL
    });
    Duration::from_secs(wait as u64)
}

#[cfg(test)]
pub(crate) fn run_if_due(
    store: &Store,
    clock: impl Fn() -> i64,
    pass: impl FnOnce() -> Option<MaintenanceResult>,
) -> Duration {
    run_job_if_due(
        store,
        polyclave_store::maintenance::BUILD_CACHE_SWEEP,
        clock,
        pass,
    )
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use polyclave_hub::notify::{
        dispatch_pending_notifications, NotificationMetadata, NotifyFuture, PrivateNotifier,
    };
    use polyclave_proto::{ChangeTopic, NotificationChannelDto, NotificationChannelKind};
    use polyclave_store::{
        maintenance::{BUILD_CACHE_SWEEP, WORKTREE_RECLAIM},
        stage3::NewNotificationChannel,
        Changes,
    };
    use std::{path::Path, sync::Mutex};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<String>>);

    impl PrivateNotifier for Recorder {
        fn notify<'a>(
            &'a self,
            _: &'a NotificationChannelDto,
            meta: &'a NotificationMetadata,
        ) -> NotifyFuture<'a> {
            self.0.lock().unwrap().push(meta.title.clone());
            Box::pin(async { Ok(()) })
        }
    }

    /// Opens the ledger again, as a new daemon does.
    fn restart(dir: &Path) -> Store {
        Store::open(dir.join("polyclave.sqlite")).unwrap()
    }

    /// Whether the entry ran the pass at `at`.
    fn tick(store: &Store, at: i64, found: Option<(u64, u64)>) -> bool {
        let mut ran = false;
        run_if_due(
            store,
            || at,
            || {
                ran = true;
                found.map(|(eligible, effect)| MaintenanceResult {
                    eligible,
                    effect,
                    ..Default::default()
                })
            },
        );
        ran
    }

    fn notices(store: &Store) -> Vec<String> {
        let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
            panic!("journal trimmed");
        };
        events
            .into_iter()
            .filter(|e| e.topic == ChangeTopic::Notification && e.entity_id == BUILD_CACHE_SWEEP)
            .map(|e| e.payload["status"].as_str().unwrap().to_owned())
            .collect()
    }

    fn row(store: &Store) -> polyclave_store::maintenance::MaintenanceJob {
        store.maintenance_job(BUILD_CACHE_SWEEP).unwrap().unwrap()
    }

    #[tokio::test]
    async fn eligible_work_without_effect_is_notified_once_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let store = restart(dir);
        store
            .upsert_notification_channel(NewNotificationChannel {
                id: None,
                kind: NotificationChannelKind::Ntfy,
                label: "Local".into(),
                endpoint: "http://127.0.0.1:9".into(),
                topic: "ops".into(),
                enabled: true,
            })
            .unwrap();
        let sent = Recorder::default();
        let stuck = Some((72, 0));

        assert!(tick(&store, 1_000, stuck), "never run is due");
        assert_eq!(row(&store).due_at, 1_000 + INTERVAL);
        assert!(notices(&store).is_empty());

        let store = restart(dir);
        assert!(!tick(&store, 999 + INTERVAL, stuck), "not due yet");
        assert!(tick(&store, 1_000 + INTERVAL, stuck));
        assert_eq!(notices(&store), ["ineffective"]);

        let store = restart(dir);
        assert!(tick(&store, 1_000 + 2 * INTERVAL, stuck));
        assert_eq!(notices(&store), ["ineffective"]);
        assert_eq!(row(&store).notice(), Some("ineffective"));
        for _ in 0..2 {
            dispatch_pending_notifications(&store, &sent).await.unwrap();
        }
        assert_eq!(
            *sent.0.lock().unwrap(),
            ["Build cache cleanup is freeing no space"]
        );

        assert!(tick(&store, 1_000 + 3 * INTERVAL, Some((72, 4096))));
        assert_eq!(row(&store).notice(), None);
        assert_eq!(notices(&store), ["ineffective", "recovered"]);
        dispatch_pending_notifications(&store, &sent).await.unwrap();
        assert_eq!(sent.0.lock().unwrap().len(), 1, "recovery wakes nobody");
    }

    #[test]
    fn windows_without_eligible_work_raise_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for window in 0..3 {
            let store = restart(dir.path());
            assert!(tick(&store, window * INTERVAL, Some((0, 0))));
            assert_eq!(row(&store).notice(), None);
            assert!(notices(&store).is_empty());
        }
    }

    #[test]
    fn a_sweep_that_always_fails_or_panics_becomes_visible() {
        let dir = tempfile::tempdir().unwrap();
        let store = restart(dir.path());
        assert!(tick(&store, 0, None));
        run_if_due(&store, || INTERVAL, || panic!("sweep"));
        let job = row(&store);
        assert_eq!((job.finished_at, job.effect), (Some(INTERVAL), None));
        assert_eq!(job.notice(), Some("failing"));
        assert_eq!(notices(&store), ["failing"]);
    }

    #[test]
    fn a_pass_that_always_ends_the_process_becomes_visible() {
        let dir = tempfile::tempdir().unwrap();
        for start in 0..3 {
            let store = restart(dir.path());
            // The process ends inside the pass, so nothing records its end.
            let at = start * RETRY;
            store
                .start_maintenance(BUILD_CACHE_SWEEP, "bytes", at, at + RETRY)
                .unwrap();
        }
        assert_eq!(notices(&restart(dir.path())), ["failing"]);
    }

    #[test]
    fn an_unfinished_pass_waits_for_its_retry_time() {
        let dir = tempfile::tempdir().unwrap();
        let store = restart(dir.path());
        // The process ended inside the pass.
        store
            .start_maintenance(BUILD_CACHE_SWEEP, "bytes", 1_000, 1_000 + RETRY)
            .unwrap();
        let store = restart(dir.path());
        assert!(!tick(&store, 1_001, Some((0, 0))));
        assert!(tick(&store, 1_000 + RETRY, Some((0, 0))));
    }

    #[test]
    fn worktree_reclaim_has_its_own_row_and_is_not_reported_as_the_cache_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let store = restart(dir.path());
        assert!(tick(&store, 0, Some((0, 0))));
        let sweep = row(&store);
        for window in 0..2 {
            run_job_if_due(&store, WORKTREE_RECLAIM, || window * INTERVAL, || None);
        }
        assert_eq!(row(&store), sweep);
        let job = store.maintenance_job(WORKTREE_RECLAIM).unwrap().unwrap();
        assert_eq!(job.notice(), Some("failing"));
        let Changes::Events(events) = store.changes(Some(0)).unwrap() else {
            panic!("journal trimmed");
        };
        let statuses: Vec<_> = events
            .iter()
            .filter(|e| e.entity_id == WORKTREE_RECLAIM)
            .map(|e| e.payload["status"].as_str().unwrap())
            .collect();
        assert_eq!(statuses, ["worktree_reclaim:failing"]);
    }

    #[test]
    fn a_clock_set_back_does_not_postpone_the_sweep() {
        let dir = tempfile::tempdir().unwrap();
        let store = restart(dir.path());
        assert!(tick(&store, 1_000_000, Some((0, 0))));
        assert!(!tick(&store, 999_990, Some((0, 0))), "a small correction");
        assert!(tick(&store, 1_000, Some((0, 0))));
        assert_eq!(row(&store).due_at, 1_000 + INTERVAL);
    }
}
