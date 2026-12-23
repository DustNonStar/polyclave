//! D50 stage gate and the local cap through the real `Store` and `RunManager`.
mod common;
use common::repository;
use polyclave_core::{
    mirror::MirrorManager,
    runner::{RunnerConfig, TurnRunner},
    runs::{is_local_run_cap_error, AdmissionGuard, RunManager, RunRequest},
};
use polyclave_proto::{RunDto, RunStatus, TurnMode};
use polyclave_store::{Error, Result, Store};
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Arc, Barrier},
};

const STAGE: &str = "stage-2";

struct Fixture {
    tmp: tempfile::TempDir,
    runs: RunManager,
    request: RunRequest,
}

fn open(state: &Path) -> RunManager {
    let store = Store::open(state.join("test.sqlite")).unwrap();
    RunManager::new(store, Arc::new(MirrorManager::new(state).unwrap()))
}

fn fixture() -> Fixture {
    let (tmp, runs, mut request) = repository();
    let repo = request.repo_cwd.to_str().unwrap().to_owned();
    runs.store
        .write(move |db| {
            for (id, max) in [("t1", 20), ("t2", 20), ("small", 1)] {
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,status,created_at,updated_at)
                     VALUES(?1,'hub',?2,'Test','{\"goal\":\"g\",\"allowed_paths\":[\"README.md\"]}','explicit_user',?3,'active','now','now')",
                    rusqlite::params![id, repo, max],
                )?;
            }
            Ok(())
        })
        .unwrap();
    request.ticket_id = Some("t1".into());
    Fixture { tmp, runs, request }
}

impl Fixture {
    fn repo(&self) -> &str {
        self.request.repo_cwd.to_str().unwrap()
    }
    fn authorize(&self, epoch: u64, planned: u32) {
        let tickets = ["t1".to_owned(), "small".to_owned()];
        self.runs
            .store
            .authorize_stage(self.repo(), STAGE, epoch, planned, &tickets, None, "user")
            .unwrap();
    }
    fn request(&self, key: &str) -> RunRequest {
        let mut request = self.request.clone();
        request.request_id = key.into();
        request
    }
    fn reopen(mut self) -> Self {
        let state = self.tmp.path().join("state");
        let next = open(&state);
        drop(std::mem::replace(&mut self.runs, next));
        self
    }
    /// Everything an admission writes.
    fn rows(&self) -> Vec<i64> {
        self.runs
            .store
            .read(|db| {
                [
                    "SELECT COUNT(*) FROM runs",
                    "SELECT COUNT(*) FROM stage_runs",
                    "SELECT COUNT(*) FROM sessions",
                    "SELECT COUNT(*) FROM tickets",
                    "SELECT SUM(runs_used) FROM tickets",
                ]
                .iter()
                .map(|sql| Ok(db.query_row(sql, [], |r| r.get(0))?))
                .collect()
            })
            .unwrap()
    }
    /// Every admission entry point refuses with `text` and writes nothing.
    #[track_caller]
    fn all_refused(&self, text: &str) {
        let before = self.rows();
        for (entry, accept) in ENTRIES {
            match accept(&self.runs, self.request("refused")) {
                Err(Error::Refused(message)) => {
                    assert!(message.contains(text), "{entry}: {message}")
                }
                other => panic!("{entry}: {other:?}"),
            }
        }
        assert_eq!(self.rows(), before);
    }
}

/// A guard that allows everything and records no node admission.
struct Open;
impl AdmissionGuard for Open {
    fn check(&self, _: &Connection) -> Result<()> {
        Ok(())
    }
    fn admitted(&self, _: &Connection, _: &str) -> Result<()> {
        Ok(())
    }
}

type Entry = fn(&RunManager, RunRequest) -> Result<(RunDto, bool)>;
const ENTRIES: [(&str, Entry); 5] = [
    ("accept", |m, r| m.accept(r)),
    ("guarded", |m, r| m.accept_guarded(r, Some(Arc::new(Open)))),
    ("local worker", |m, r| m.accept_local_worker(r)),
    ("hub task", |m, r| m.accept_hub_task(r)),
    ("hub task for stage", |m, r| {
        m.accept_hub_task_for_stage(r, STAGE, 1)
    }),
];

fn end(runs: &RunManager, id: &str, status: &'static str) {
    let id = id.to_owned();
    runs.store
        .write(move |db| {
            db.execute("UPDATE runs SET status=?2 WHERE id=?1", [&id, status])?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn stage_endpoint_blocks_every_entry_point_after_reopen() {
    let f = fixture();
    f.authorize(1, 10);
    let (running, _) = f.runs.accept(f.request("running")).unwrap();
    f.runs.begin(&running.id, TurnMode::Start).unwrap();
    let (pending, _) = f.runs.accept(f.request("pending")).unwrap();
    f.runs
        .store
        .reach_stage_endpoint(f.repo(), STAGE, 1, "host")
        .unwrap();

    let f = f.reopen();
    f.all_refused("endpoint is reached");
    // A Run admitted before the endpoint may not launch after it.
    assert!(matches!(
        f.runs.begin(&pending.id, TurnMode::Start),
        Err(Error::Refused(_))
    ));
    assert_eq!(f.runs.get(&pending.id).unwrap().current_attempt, 0);
    // Work in flight goes on, but an ended Run may not start again.
    assert_eq!(f.runs.get(&running.id).unwrap().status, RunStatus::Running);
    end(&f.runs, &running.id, "interrupted");
    assert!(matches!(
        f.runs.begin(&running.id, TurnMode::Retry),
        Err(Error::Refused(_))
    ));
    // A repeated request still finds its Run, and a renewal keeps the endpoint.
    assert_eq!(
        f.runs.accept(f.request("pending")).unwrap().0.id,
        pending.id
    );
    f.authorize(2, 20);
    let before = f.rows();
    assert!(matches!(
        f.runs.accept(f.request("late")),
        Err(Error::Refused(_))
    ));
    assert_eq!(f.rows(), before);
}

#[test]
fn stage_pauses_and_revocation_survive_reopen_and_lift_separately() {
    let f = fixture();
    f.authorize(1, 10);
    let (repo, store) = (f.repo().to_owned(), f.runs.store.clone());
    store
        .pause_stage_for_fault(&repo, STAGE, 1, "vendor outage", "host")
        .unwrap();
    store
        .pause_stage_for_user(&repo, STAGE, 1, "choose a platform", "hub")
        .unwrap();
    drop(store);
    let f = f.reopen();
    f.all_refused("choose a platform");
    f.runs
        .store
        .resume_stage_user(&repo, STAGE, 1, "user")
        .unwrap();
    let f = f.reopen();
    f.all_refused("vendor outage");
    f.runs
        .store
        .resume_stage_fault(&repo, STAGE, 1, "user")
        .unwrap();
    let state = f.runs.store.stage_dispatch_state(&repo).unwrap().unwrap();
    let audit: Vec<_> = state
        .audit
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["hold"].as_str().unwrap(), e["set"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        audit,
        [
            ("fault_pause", true),
            ("user_pause", true),
            ("user_pause", false),
            ("fault_pause", false)
        ]
    );
    f.runs.accept(f.request("open again")).unwrap();

    f.runs
        .store
        .revoke_stage(&repo, STAGE, 1, "user stopped", "user")
        .unwrap();
    let f = f.reopen();
    f.all_refused("user stopped");
    f.authorize(2, 10);
    // The old epoch stays dead; the new one works.
    assert!(matches!(
        f.runs
            .accept_hub_task_for_stage(f.request("stale"), STAGE, 1),
        Err(Error::Refused(_))
    ));
    f.runs
        .accept_hub_task_for_stage(f.request("renewed"), STAGE, 2)
        .unwrap();
}

/// The guard's check runs after the early stage check, so this change is only
/// visible to the admission transaction.
struct ChangeAfterCheck(Box<dyn Fn() + Send + Sync>);
impl AdmissionGuard for ChangeAfterCheck {
    fn check(&self, _: &Connection) -> Result<()> {
        (self.0)();
        Ok(())
    }
    fn admitted(&self, _: &Connection, _: &str) -> Result<()> {
        panic!("the transaction must refuse first")
    }
}

#[test]
fn a_stage_change_between_preflight_and_commit_leaves_no_run() {
    type Change = fn(&Store, &str);
    let changes: [Change; 4] = [
        |s, repo| {
            s.reach_stage_endpoint(repo, STAGE, 1, "host").unwrap();
        },
        |s, repo| {
            s.pause_stage_for_fault(repo, STAGE, 1, "fault", "host")
                .unwrap();
        },
        |s, repo| {
            s.revoke_stage(repo, STAGE, 1, "stop", "user").unwrap();
        },
        |s, repo| {
            let tickets = ["t1".to_owned()];
            s.authorize_stage(repo, STAGE, 2, 10, &tickets, None, "user")
                .unwrap();
        },
    ];
    for change in changes {
        let f = fixture();
        f.authorize(1, 10);
        let before = f.rows();
        let (store, repo) = (f.runs.store.clone(), f.repo().to_owned());
        let guard = ChangeAfterCheck(Box::new(move || change(&store, &repo)));
        assert!(matches!(
            f.runs
                .accept_guarded(f.request("race"), Some(Arc::new(guard))),
            Err(Error::Refused(_))
        ));
        assert_eq!(f.rows(), before);
    }
}

/// Runs `jobs` admissions at once, each through its own manager and gate, so
/// only the writer transaction can order them. Returns how many were admitted.
fn race(f: &Fixture, jobs: usize, refused: fn(&Error) -> bool) -> usize {
    let state = f.tmp.path().join("state");
    let barrier = Arc::new(Barrier::new(jobs));
    let threads: Vec<_> = (0..jobs)
        .map(|i| {
            let git = Arc::new(MirrorManager::new(&state).unwrap());
            let runs = RunManager::new(f.runs.store.clone(), git);
            let request = f.request(&format!("race-{i}"));
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                ENTRIES[i % ENTRIES.len()].1(&runs, request)
            })
        })
        .collect();
    let mut admitted = 0;
    for thread in threads {
        match thread.join().unwrap() {
            Ok(_) => admitted += 1,
            Err(err) => assert!(refused(&err), "{err:?}"),
        }
    }
    admitted
}

#[test]
fn the_local_cap_of_three_holds_across_all_entry_points() {
    let f = fixture();
    f.authorize(1, 20);
    assert_eq!(race(&f, 10, is_local_run_cap_error), 3);
    assert_eq!(f.runs.active_local_runs().unwrap(), 3);
    assert_eq!(f.rows()[..2], [3, 3]);
    f.all_refused("concurrency cap of 3");
    let first = f.runs.list().unwrap()[0].id.clone();
    end(&f.runs, &first, "done");
    f.runs
        .accept_guarded(f.request("freed"), Some(Arc::new(Open)))
        .unwrap();
}

#[test]
fn the_last_stage_slot_is_taken_once_and_usage_comes_from_run_rows() {
    let f = fixture();
    f.authorize(1, 1); // 2 Worker Runs, 1 review, 3 overall
    let (first, _) = f.runs.accept(f.request("first")).unwrap();
    assert_eq!(
        race(
            &f,
            5,
            |e| matches!(e, Error::Refused(m) if m.contains("worker budget of 2"))
        ),
        1
    );
    let f = f.reopen();
    f.all_refused("worker budget of 2");
    // Finished Runs stay charged.
    end(&f.runs, &first.id, "done");
    f.all_refused("worker budget of 2");
    let usage = |f: &Fixture| {
        let state = f.runs.store.stage_dispatch_state(f.repo());
        let used = state.unwrap().unwrap().used;
        (used.worker, used.review, used.infra_fault, used.overall)
    };
    assert_eq!(usage(&f), (2, 0, 0, 2));

    // Reviews have their own account and still count towards the whole.
    let mut review = f.request("review");
    review.review_only = true;
    f.runs.accept(review.clone()).unwrap();
    assert_eq!(usage(&f), (2, 1, 0, 3));
    review.request_id = "review-2".into();
    let before = f.rows();
    assert!(matches!(
        f.runs.accept(review),
        Err(Error::Refused(m)) if m.contains("review budget of 1")
    ));
    assert_eq!(f.rows(), before);

    // There is no counter to disagree with: usage follows the rows.
    f.runs
        .store
        .write(|db| {
            db.execute("DELETE FROM stage_runs WHERE account='review'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(usage(&f), (2, 0, 0, 2));
}

#[test]
fn a_corrected_fault_moves_the_charge_and_pauses_durably() {
    let f = fixture();
    f.authorize(1, 1); // 2 Worker Runs, 1 infrastructure fault
    let (run, _) = f.runs.accept(f.request("lost")).unwrap();
    let correct = |f: &Fixture, id: &str, attempt: u32, reason: &str| {
        f.runs
            .store
            .correct_stage_outcome(id, &run.id, attempt, "infra_fault", reason, "hub")
    };
    f.runs.begin(&run.id, TurnMode::Start).unwrap();
    // Not settled, then the wrong Attempt.
    assert!(matches!(
        correct(&f, "c1", 1, "outage"),
        Err(Error::ConflictError)
    ));
    end(&f.runs, &run.id, "failed");
    assert!(matches!(
        correct(&f, "c1", 2, "outage"),
        Err(Error::ConflictError)
    ));
    assert!(correct(&f, "c1", 1, "outage").unwrap());

    let f = f.reopen();
    f.all_refused("1 of 1 infrastructure faults");
    let state = f
        .runs
        .store
        .stage_dispatch_state(f.repo())
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            state.used.worker,
            state.used.infra_fault,
            state.used.overall
        ),
        (0, 1, 1)
    );
    // The row keeps what was reported.
    assert_eq!(f.runs.get(&run.id).unwrap().status, RunStatus::Failed);
    assert!(!correct(&f, "c1", 1, "outage").unwrap());
    for (id, reason) in [("c1", "other"), ("c2", "outage")] {
        assert!(matches!(
            correct(&f, id, 1, reason),
            Err(Error::ConflictError)
        ));
    }
    // A full fault account needs a larger approval before the pause can end.
    let resume = |epoch| {
        f.runs
            .store
            .resume_stage_fault(f.repo(), STAGE, epoch, "user")
    };
    assert!(matches!(resume(1), Err(Error::Refused(_))));
    f.authorize(2, 6);
    assert!(matches!(resume(1), Err(Error::ConflictError)));
    resume(2).unwrap();
    f.runs.accept(f.request("replacement")).unwrap();
}

#[test]
fn ticket_budget_scope_and_returned_reservations_hold_in_stage_mode() {
    let f = fixture();
    // Without a stage the project keeps the per-ticket mode.
    let mut outside = f.request("outside");
    outside.ticket_id = Some("t2".into());
    let (early, _) = f.runs.accept(outside.clone()).unwrap();
    end(&f.runs, &early.id, "done");
    assert!(matches!(
        f.runs
            .accept_hub_task_for_stage(f.request("none"), STAGE, 1),
        Err(Error::Refused(_))
    ));

    f.authorize(1, 1); // 2 Worker Runs
    let before = f.rows();
    outside.request_id = "outside-2".into();
    let mut direct = f.request("direct");
    direct.ticket_id = None;
    for request in [outside, direct] {
        assert!(matches!(
            f.runs.accept(request),
            Err(Error::Refused(m)) if m.contains("approved scope")
        ));
    }
    assert_eq!(f.rows(), before);

    // `max_runs` still binds inside an open stage.
    let mut small = f.request("small-1");
    small.ticket_id = Some("small".into());
    let (one, _) = f.runs.accept(small.clone()).unwrap();
    small.request_id = "small-2".into();
    let before = f.rows();
    assert!(matches!(
        f.runs.accept(small),
        Err(Error::BudgetExceededError)
    ));
    assert_eq!(f.rows(), before);

    // A Run that provably never started returns its stage slot, and must find
    // a free one to come back.
    // The pause arrives between admission and launch.
    let runner = TurnRunner::new(
        f.runs.clone(),
        &f.tmp.path().join("state"),
        "host".into(),
        RunnerConfig {
            supervisor: "fixture-only".into(),
            mcp_url: "http://127.0.0.1:4310/mcp".into(),
            codex: "fixture-only".into(),
            claude: "fixture-only".into(),
            worker_isolation: None,
        },
        |_, _| {},
    )
    .unwrap();
    f.runs
        .store
        .pause_stage_for_user(f.repo(), STAGE, 1, "wait", "hub")
        .unwrap();
    assert!(matches!(
        runner.schedule(&one.id, TurnMode::Start, "go".into()),
        Err(Error::Refused(_))
    ));
    assert_eq!(f.runs.get(&one.id).unwrap().status, RunStatus::Interrupted);
    f.runs
        .store
        .resume_stage_user(f.repo(), STAGE, 1, "user")
        .unwrap();
    let used = || {
        let state = f.runs.store.stage_dispatch_state(f.repo());
        state.unwrap().unwrap().used.worker
    };
    assert_eq!(used(), 0);
    f.runs.accept(f.request("a")).unwrap();
    f.runs.accept(f.request("b")).unwrap();
    assert!(matches!(
        f.runs.begin(&one.id, TurnMode::Start),
        Err(Error::Refused(m)) if m.contains("worker budget of 2")
    ));
    assert_eq!(used(), 2);
}
