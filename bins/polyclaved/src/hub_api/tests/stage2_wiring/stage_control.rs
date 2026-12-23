//! B1: the owner puts a project in stage mode over HTTP, and the real
//! `POST /api/runs` admits Runs by the state that this leaves in SQLite. Only the
//! Worker CLI is missing, so an admitted Run ends without a result.
use super::*;
use crate::hub_api::tests::git_cmd;
use polyclave_core::{
    mirror::MirrorManager,
    runner::{RunnerConfig, TurnRunner},
    runs::RunManager,
};
use polyclave_store::Store;
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::broadcast;

const AUTHORIZE: &str = "/api/stage2/stage/authorize";
const STATE: &str = "/api/stage2/stage/state";
const ENDPOINT: &str = "/api/stage2/stage/endpoint";
const PAUSE: &str = "/api/stage2/stage/pause";
const RESUME: &str = "/api/stage2/stage/resume";
const REVOKE: &str = "/api/stage2/stage/revoke";
const CORRECT: &str = "/api/stage2/stage/correct";
const RUNS: &str = "/api/runs";

fn router(hub: &Hub) -> Router {
    routes::router(
        routes::App {
            store: hub.store.clone(),
            runs: hub.runs.clone(),
            runner: hub.runner.clone(),
            stream: hub.stream.clone(),
            hub: Some(hub.clone()),
        },
        LocalAuth::with_store(OWNER.into(), 4310, Some(hub.store.clone())),
    )
}

/// A daemon over the ledger that an earlier one left in `dir`.
async fn daemon(dir: &Path) -> Hub {
    let store = Store::open(dir.join("hub.db")).unwrap();
    let mirrors = Arc::new(MirrorManager::new(dir).unwrap());
    let runs = RunManager::new(store.clone(), mirrors);
    let config = RunnerConfig {
        supervisor: "offline".into(),
        mcp_url: "http://127.0.0.1:1/mcp".into(),
        codex: "offline".into(),
        claude: "offline".into(),
        worker_isolation: None,
    };
    let runner =
        TurnRunner::new(runs.clone(), dir, "fixture-host".into(), config, |_, _| {}).unwrap();
    let (stream, _) = broadcast::channel(64);
    Hub::new(
        store,
        runs,
        runner,
        "fixture-host".into(),
        dir.to_path_buf(),
        stream,
    )
    .await
    .unwrap()
}

impl Fixture {
    /// A real repository with two Tickets that `POST /api/runs` accepts.
    async fn dispatchable() -> Self {
        let mut fix = Self::new().await;
        // Admission compares the canonical path with the stored one, and the
        // temporary folder can lie behind a link.
        let repo = polyclave_os::canonical_real_path(Path::new(&fix.repo)).unwrap();
        fix.repo = repo.to_str().unwrap().to_owned();
        git_cmd(&repo, &["init", "-b", "main", "--template="]);
        git_cmd(&repo, &["config", "user.name", "Fixture"]);
        git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
        git_cmd(&repo, &["add", "."]);
        git_cmd(&repo, &["commit", "-m", "initial"]);
        let stored = fix.repo.clone();
        fix.hub
            .store
            .write(move |db| {
                db.execute("UPDATE sessions SET repo_cwd=?1", [&stored])?;
                for id in ["T1", "T2"] {
                    db.execute(
                        "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,
                           source_kind,max_runs,status,created_at,updated_at)
                         VALUES(?1,'hub',?2,'Test','{\"allowed_paths\":[\"hello.txt\"]}',
                           'explicit_user',20,'active','now','now')",
                        [id, &stored],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        fix
    }

    /// Closes the daemon and starts another one from the same SQLite file.
    async fn restart(self) -> Self {
        let Self {
            _dir,
            hub,
            app,
            repo,
        } = self;
        hub.close().await;
        drop((hub, app));
        let hub = daemon(_dir.path()).await;
        Self {
            app: router(&hub),
            _dir,
            hub,
            repo,
        }
    }

    fn authorization(&self, epoch: u64) -> Value {
        json!({
            "repo_cwd": self.repo, "stage_id": "stage-2", "auth_epoch": epoch,
            "planned_tasks": 4, "tickets": ["T1"], "cleanup_ticket": null,
        })
    }

    /// The fields that name the stage in force, and `extra`.
    fn on_stage(&self, epoch: u64, extra: Value) -> Value {
        let mut body = json!({"repo_cwd": self.repo, "stage_id": "stage-2", "auth_epoch": epoch});
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    }

    async fn state(&self) -> Value {
        self.ok(STATE, &json!({"repo_cwd": self.repo})).await
    }

    fn run_request(&self, request_id: &str, ticket: &str) -> Value {
        json!({
            "hub_session_id": "hub", "ticket_id": ticket, "request_id": request_id,
            "vendor": "codex", "repo_cwd": self.repo, "instructions": "edit hello.txt",
            "base_branch": "main",
        })
    }

    fn run_count(&self) -> i64 {
        self.hub
            .store
            .read(|db| Ok(db.query_row("SELECT count(*) FROM runs", [], |r| r.get(0))?))
            .unwrap()
    }

    /// A Run through the real admission. Returns its ID after its turn ended.
    async fn dispatch(&self, request_id: &str) -> String {
        let run = self.ok(RUNS, &self.run_request(request_id, "T1")).await;
        let runner = self.hub.runner.clone();
        let idle =
            tokio::task::spawn_blocking(move || runner.wait_idle(Duration::from_secs(20))).await;
        assert!(idle.unwrap(), "the turn of {request_id} ended");
        run["id"].as_str().unwrap().to_owned()
    }

    /// The real admission refuses with `why` and writes no Run.
    async fn dispatch_refused(&self, ticket: &str, why: &str) {
        let before = self.run_count();
        let request = self.run_request("refused", ticket);
        let reply = self
            .refused(RUNS, &request, StatusCode::CONFLICT, "conflict")
            .await;
        assert!(reply["message"].as_str().unwrap().contains(why), "{reply}");
        assert_eq!(self.run_count(), before);
    }
}

#[tokio::test]
async fn stage_control_needs_the_owner_and_valid_fields() {
    let fix = Fixture::dispatchable().await;
    let legacy = fix.device(None);
    let reader = fix.device(Some(DeviceAccess::ReadOnly {
        project_ids: vec!["hub".into()],
    }));
    let owner = fix.device(Some(DeviceAccess::Owner));
    let correction = json!({
        "correction_id": "c1", "run_id": "r1", "attempt_no": 1,
        "new_outcome": "infra_fault", "reason": "host crashed",
    });
    let routes = [
        (AUTHORIZE, fix.authorization(1)),
        (STATE, json!({"repo_cwd": fix.repo})),
        (ENDPOINT, fix.on_stage(1, json!({}))),
        (
            PAUSE,
            fix.on_stage(1, json!({"kind": "user", "reason": "r"})),
        ),
        (RESUME, fix.on_stage(1, json!({"kind": "user"}))),
        (REVOKE, fix.on_stage(1, json!({"reason": "r"}))),
        (CORRECT, correction.clone()),
    ];
    for (path, good) in &routes {
        for (token, expected) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some("wrong"), StatusCode::UNAUTHORIZED),
            (Some(reader.as_str()), StatusCode::FORBIDDEN),
            (Some(legacy.as_str()), StatusCode::FORBIDDEN),
        ] {
            // The body must make no difference to a caller without the right.
            for body in [good, &json!({"surprise": true})] {
                let (status, reply) = fix.call(token, path, body).await;
                assert_eq!(status, expected, "{path} {token:?}: {reply}");
            }
        }
        let mut unknown = good.clone();
        unknown["approved_by"] = json!("somebody else");
        for body in [&unknown, &json!({})] {
            fix.refused(path, body, StatusCode::BAD_REQUEST, "invalid_request")
                .await;
        }
    }
    let bad = [
        (AUTHORIZE, with(&routes[0].1, "/repo_cwd", json!("repo"))),
        (AUTHORIZE, with(&routes[0].1, "/stage_id", json!(" "))),
        (AUTHORIZE, with(&routes[0].1, "/planned_tasks", json!(0))),
        (AUTHORIZE, with(&routes[0].1, "/tickets", json!([]))),
        (AUTHORIZE, with(&routes[0].1, "/tickets", json!([""]))),
        (
            AUTHORIZE,
            with(&routes[0].1, "/cleanup_ticket", json!("T1")),
        ),
        (STATE, json!({"repo_cwd": "repo"})),
        (ENDPOINT, with(&routes[2].1, "/stage_id", json!(""))),
        (PAUSE, with(&routes[3].1, "/kind", json!("other"))),
        (PAUSE, with(&routes[3].1, "/reason", json!(" "))),
        (RESUME, with(&routes[4].1, "/kind", json!("other"))),
        (REVOKE, with(&routes[5].1, "/reason", json!(""))),
        (CORRECT, with(&correction, "/new_outcome", json!("done"))),
        (CORRECT, with(&correction, "/reason", json!(""))),
    ];
    for (path, body) in &bad {
        fix.refused(path, body, StatusCode::BAD_REQUEST, "invalid_request")
            .await;
    }
    // Nothing above reached the ledger, and there is no stage to change yet.
    assert_eq!(fix.state().await, Value::Null);
    for (path, good) in &routes[2..6] {
        fix.refused(path, good, StatusCode::NOT_FOUND, "not_found")
            .await;
    }
    let unknown_run = with(&correction, "/run_id", json!("missing"));
    fix.refused(CORRECT, &unknown_run, StatusCode::NOT_FOUND, "not_found")
        .await;
    let elsewhere = json!({"repo_cwd": fix._dir.path()});
    fix.refused(STATE, &elsewhere, StatusCode::NOT_FOUND, "not_found")
        .await;

    // A paired owner may act, and the ledger names the device that did.
    let (status, state) = fix.call(Some(&owner), AUTHORIZE, &routes[0].1).await;
    assert_eq!(status, StatusCode::OK, "{state}");
    let (status, paused) = fix.call(Some(&owner), PAUSE, &routes[3].1).await;
    assert_eq!(status, StatusCode::OK, "{paused}");
    let by = paused["audit"][0]["by"].as_str().unwrap();
    assert!(by.starts_with("device:"), "{paused}");
    // The same epoch again, a late epoch and a Run without a charge are refused.
    for (path, body) in [
        (AUTHORIZE, &routes[0].1),
        (ENDPOINT, &fix.on_stage(7, json!({}))),
        (CORRECT, &correction),
    ] {
        fix.refused(path, body, StatusCode::CONFLICT, "conflict")
            .await;
    }
    assert_eq!(fix.state().await, paused);
    fix.hub.close().await;
}

/// The whole path of B1, only through the daemon's own entry points.
#[tokio::test]
async fn stage_endpoint_stops_real_dispatch_after_a_restart() {
    let fix = Fixture::dispatchable().await;
    assert_eq!(fix.state().await, Value::Null);
    let authorized = fix.ok(AUTHORIZE, &fix.authorization(1)).await;
    assert_eq!(authorized["stage_id"], "stage-2");
    assert_eq!(authorized["limits"]["worker"], 6);
    assert_eq!(authorized["used"]["overall"], 0);
    assert_eq!(fix.state().await, authorized);

    let run = fix.dispatch("within budget").await;
    let admitted: (String, u64) = fix
        .hub
        .store
        .read(move |db| {
            Ok(db.query_row(
                "SELECT stage_id,auth_epoch FROM stage_runs WHERE run_id=?1",
                [run],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(admitted, ("stage-2".to_owned(), 1));
    fix.dispatch_refused("T2", "outside its approved scope")
        .await;

    let reached = fix.ok(ENDPOINT, &fix.on_stage(1, json!({}))).await;
    assert_eq!(reached["endpoint_reached"], true);

    let fix = fix.restart().await;
    assert_eq!(fix.state().await, reached);
    fix.dispatch_refused("T1", "endpoint is reached").await;
    fix.hub.close().await;
}

#[tokio::test]
async fn stage_pause_resume_revoke_and_correct_govern_real_dispatch() {
    let fix = Fixture::dispatchable().await;
    fix.ok(AUTHORIZE, &fix.authorization(1)).await;
    let mut last = String::new();
    for kind in ["user", "fault"] {
        let other = if kind == "user" { "fault" } else { "user" };
        let field = format!("{kind}_pause");
        let why = format!("waiting for {kind}");
        let pause = fix.on_stage(1, json!({"kind": kind, "reason": why}));
        assert_eq!(fix.ok(PAUSE, &pause).await[&field], why.as_str());
        fix.dispatch_refused("T1", &why).await;
        // Resuming the other kind leaves this pause in force.
        let wrong = fix.on_stage(1, json!({"kind": other}));
        assert_eq!(fix.ok(RESUME, &wrong).await[&field], why.as_str());
        fix.dispatch_refused("T1", &why).await;
        let right = fix.on_stage(1, json!({"kind": kind}));
        assert_eq!(fix.ok(RESUME, &right).await[&field], Value::Null);
        last = fix.dispatch(&format!("after {kind}")).await;
    }

    // The offline host never started a Worker, which returns the reservation.
    // This makes the last Run one that did start and then failed.
    let failed = last.clone();
    fix.hub
        .store
        .write(move |db| {
            if db.table_exists(None, "run_ticket_releases")? {
                db.execute("DELETE FROM run_ticket_releases WHERE run_id=?1", [&failed])?;
            }
            db.execute(
                "UPDATE runs SET status='failed', result_sha=NULL WHERE id=?1",
                [&failed],
            )?;
            Ok(())
        })
        .unwrap();
    let before = fix.state().await;
    let correction = json!({
        "correction_id": "c1", "run_id": last, "attempt_no": 1,
        "new_outcome": "infra_fault", "reason": "host crashed",
    });
    let corrected = fix.ok(CORRECT, &correction).await;
    let used = |state: &Value, account: &str| state["used"][account].as_u64().unwrap();
    assert_eq!(used(&corrected, "worker") + 1, used(&before, "worker"));
    assert_eq!(used(&corrected, "infra_fault"), 1);
    assert_eq!(used(&corrected, "overall"), used(&before, "overall"));
    // One fault fills the account of four planned tasks, so the stage pauses.
    assert!(corrected["fault_pause"].is_string(), "{corrected}");
    // A replay changes nothing; the same ID with other facts is refused.
    assert_eq!(fix.ok(CORRECT, &correction).await, corrected);
    let changed = with(&correction, "/reason", json!("another reason"));
    fix.refused(CORRECT, &changed, StatusCode::CONFLICT, "conflict")
        .await;
    assert_eq!(fix.state().await, corrected);
    let resume = fix.on_stage(1, json!({"kind": "fault"}));
    fix.refused(RESUME, &resume, StatusCode::CONFLICT, "conflict")
        .await;

    let revoke = fix.on_stage(1, json!({"reason": "the user stopped it"}));
    let revoked = fix.ok(REVOKE, &revoke).await;
    assert_eq!(revoked["revoked"], "the user stopped it");
    fix.dispatch_refused("T1", "the user stopped it").await;
    for kind in ["user", "fault"] {
        // Neither resume may end a revocation, whether or not it is accepted.
        let resume = fix.on_stage(1, json!({"kind": kind}));
        fix.call(Some(OWNER), RESUME, &resume).await;
    }
    let fix = fix.restart().await;
    fix.dispatch_refused("T1", "the user stopped it").await;
    fix.hub.close().await;
}
