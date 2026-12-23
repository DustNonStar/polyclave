use super::tests::{authed_get, authed_post, daemon_router, git_cmd, test_hub};
use super::*;
use axum::{body::Body, http::Request, http::StatusCode, Router};
use polyclave_store::ControlMode;
use tower::ServiceExt;

/// Stands for Ticket titles, instructions and reports. No answer may hold it.
const SECRET: &str = "secret-instructions";
const LIMIT: Duration = Duration::from_secs(60);

struct Fixture {
    _dir: tempfile::TempDir,
    hub: Hub,
    app: Router,
    repo: String,
    epoch: i64,
}

fn encode(input: &str) -> String {
    input.bytes().map(|b| format!("%{b:02X}")).collect()
}

async fn respond(app: Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = tokio::time::timeout(LIMIT, app.oneshot(request))
        .await
        .expect("the request must end")
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn fixture() -> Fixture {
    let (dir, hub, _rx) = test_hub().await;
    let repo: String = hub
        .store
        .read(|db| {
            Ok(
                db.query_row("SELECT repo_cwd FROM sessions WHERE id='hub'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    let epoch = hub
        .store
        .set_project_control_state(&repo, ControlMode::ExternalHub, None, Some("lead"))
        .unwrap()
        .control_epoch;
    let app = daemon_router(&hub);
    Fixture {
        _dir: dir,
        hub,
        app,
        repo,
        epoch,
    }
}

impl Fixture {
    fn wait_uri(&self, repo: &str, epoch: i64, timeout: u64) -> String {
        format!(
            "/api/controller/wait?repo_cwd={}&epoch={epoch}&timeout={timeout}",
            encode(repo)
        )
    }

    async fn wait(&self, timeout: u64) -> (StatusCode, Value) {
        let uri = self.wait_uri(&self.repo, self.epoch, timeout);
        respond(self.app.clone(), authed_get(&uri)).await
    }

    /// An answer with items, which must be there without waiting out a time.
    async fn items(&self) -> Value {
        let (status, body) = self.wait(30).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["timed_out"], false, "{body}");
        assert!(!body.to_string().contains(SECRET), "{body}");
        body
    }

    async fn quiet(&self) {
        let (status, body) = self.wait(1).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"timed_out": true, "items": []}));
    }

    async fn ack(&self, cursor: &Value) -> (StatusCode, Value) {
        let body = json!({"repo_cwd": self.repo, "epoch": self.epoch, "cursor": cursor});
        respond(self.app.clone(), authed_post("/api/controller/ack", body)).await
    }

    async fn acked(&self) -> Value {
        let body = self.items().await;
        assert_eq!(self.ack(&body["cursor"]).await.0, StatusCode::OK);
        body
    }

    /// Starts a wait and returns once it has found nothing and sleeps.
    async fn waiting(&self) -> tokio::task::JoinHandle<(StatusCode, Value)> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *self.hub.lifecycle.lead_waiting.lock().unwrap() = Some(tx);
        let request = authed_get(&self.wait_uri(&self.repo, self.epoch, 45));
        let task = tokio::spawn(respond(self.app.clone(), request));
        tokio::time::timeout(LIMIT, rx)
            .await
            .expect("the wait must go to sleep")
            .unwrap();
        task
    }

    fn sql(&self, topic: ChangeTopic, id: &str, sql: String) {
        let id = id.to_owned();
        self.hub
            .store
            .write(move |db| {
                db.execute_batch(&sql)?;
                Store::append_change(db, topic, &id, &json!({"instructions": SECRET}))?;
                Ok(())
            })
            .unwrap();
    }

    fn ticket_in(&self, repo: &str, id: &str, status: &str) {
        self.sql(
            ChangeTopic::Ticket,
            id,
            format!(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                 VALUES('{id}','hub','{repo}','{SECRET}','{{}}','explicit_user','{status}','now','now')"
            ),
        );
    }

    fn ticket(&self, id: &str, status: &str) {
        self.ticket_in(&self.repo, id, status);
    }

    fn run(&self, id: &str, ticket: &str, status: &str) {
        self.sql(
            ChangeTopic::Run,
            id,
            format!(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 SELECT 'w-{id}','worker','worker',repo_cwd,'api','m1','now' FROM tickets WHERE id='{ticket}';
                 INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,result_sha,detail,created_at,updated_at)
                 SELECT '{id}','{ticket}','hub','w-{id}','q-{id}',repo_cwd,'codex','{SECRET}','{SECRET}','main','base','{status}','sha-{id}','{SECRET}','now','now' FROM tickets WHERE id='{ticket}'"
            ),
        );
    }

    fn gate(&self, id: &str, run: &str, status: &str) {
        self.sql(
            ChangeTopic::PrGate,
            id,
            format!(
                "INSERT INTO pr_gates(id,run_id,ticket_id,repo_slug,branch,base_sha,head_sha,status,status_detail,created_at,updated_at)
                 SELECT '{id}',id,ticket_id,'{SECRET}','{SECRET}','base',result_sha,'{status}','{SECRET}','now','now' FROM runs WHERE id='{run}'"
            ),
        );
    }

    fn set_run(&self, id: &str, assignments: &str) {
        self.sql(
            ChangeTopic::Run,
            id,
            format!("UPDATE runs SET {assignments} WHERE id='{id}'"),
        );
    }

    fn set_ticket(&self, id: &str, status: &str) {
        self.sql(
            ChangeTopic::Ticket,
            id,
            format!("UPDATE tickets SET status='{status}' WHERE id='{id}'"),
        );
    }

    fn noise(&self, count: usize) {
        self.hub
            .store
            .write(move |db| {
                for _ in 0..count {
                    Store::append_change(db, ChangeTopic::Message, "1", &json!({}))?;
                }
                Ok(())
            })
            .unwrap();
    }

    fn count(&self, sql: &'static str) -> i64 {
        self.hub
            .store
            .read(move |db| Ok(db.query_row(sql, [], |r| r.get(0))?))
            .unwrap()
    }
}

fn ids(body: &Value) -> Vec<&str> {
    let items = body["items"].as_array().unwrap();
    items.iter().map(|i| i["id"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn lead_wait_requires_authentication_and_valid_parameters() {
    let f = fixture().await;
    let uri = f.wait_uri(&f.repo, f.epoch, 1);
    let bare = Request::get(&uri)
        .header("host", "127.0.0.1:4310")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        respond(f.app.clone(), bare).await.0,
        StatusCode::UNAUTHORIZED
    );
    let bare = Request::post("/api/controller/ack")
        .header("host", "127.0.0.1:4310")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"repo_cwd": f.repo, "epoch": f.epoch, "cursor": 0}).to_string(),
        ))
        .unwrap();
    assert_eq!(
        respond(f.app.clone(), bare).await.0,
        StatusCode::UNAUTHORIZED
    );
    for timeout in [0, 301] {
        assert_eq!(f.wait(timeout).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(f.ack(&json!(-1)).await.0, StatusCode::BAD_REQUEST);
    f.hub.close().await;
}

#[tokio::test]
async fn first_answer_is_a_resync_without_payloads_and_only_ack_moves_the_position() {
    let f = fixture().await;
    let empty = f.items().await;
    assert_eq!(empty["resync"], true);
    assert_eq!(empty["total"], 0);

    f.ticket("t1", "active");
    f.run("r1", "t1", "needs_review");
    let first = f.items().await;
    assert_eq!(first["resync"], true);
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    let item = first["items"][0].as_object().unwrap();
    let mut keys: Vec<_> = item.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["id", "seq", "status", "ticket_id", "topic"]);
    assert_eq!(
        first["items"][0],
        json!({"seq": first["cursor"], "topic": "run", "id": "r1",
               "status": "needs_review", "ticket_id": "t1"})
    );
    // Reading twice gives the same answer.
    assert_eq!(f.items().await, first);
    assert_eq!(f.count("SELECT count(*) FROM lead_positions"), 0);

    let (status, stored) = f.ack(&first["cursor"]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stored["position"], first["cursor"]);
    f.quiet().await;
    f.hub.close().await;
}

#[tokio::test]
async fn ack_moves_only_forward_within_the_head_and_under_control() {
    let f = fixture().await;
    f.ticket("t1", "blocked_on_user");
    let first = f.items().await;
    let cursor = first["cursor"].as_i64().unwrap();
    assert_eq!(
        f.ack(&json!(cursor + 1)).await.0,
        StatusCode::BAD_REQUEST,
        "past the head"
    );
    for _ in 0..2 {
        assert_eq!(f.ack(&json!(cursor)).await.1["position"], cursor);
    }
    assert_eq!(f.ack(&json!(cursor - 1)).await.1["position"], cursor);

    let stale = json!({"repo_cwd": f.repo, "epoch": f.epoch - 1, "cursor": cursor});
    let (status, body) = respond(f.app.clone(), authed_post("/api/controller/ack", stale)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "control_conflict");
    let uri = f.wait_uri(&f.repo, f.epoch - 1, 1);
    let (status, body) = respond(f.app.clone(), authed_get(&uri)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "control_conflict");
    assert!(body.get("items").is_none());

    // The current epoch does not help once the internal Hub has control.
    let back = f
        .hub
        .store
        .set_project_control_state(&f.repo, ControlMode::InternalHub, None, None)
        .unwrap();
    let uri = f.wait_uri(&f.repo, back.control_epoch, 1);
    let (status, body) = respond(f.app.clone(), authed_get(&uri)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "control_conflict");
    let ack = json!({"repo_cwd": f.repo, "epoch": back.control_epoch, "cursor": cursor});
    let (status, _) = respond(f.app.clone(), authed_post("/api/controller/ack", ack)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    f.hub.close().await;
}

#[tokio::test]
async fn items_are_the_open_objects_of_this_project_in_their_present_state() {
    let f = fixture().await;
    f.acked().await;
    f.ticket("t1", "active");
    f.ticket("t-blocked", "blocked_on_user");
    f.ticket("t-proposed", "proposed");
    f.ticket("t-closed", "done");
    f.ticket_in("/another/project", "t-other", "blocked_on_user");
    f.run("r-failed", "t1", "failed");
    f.run("r-resolved", "t1", "failed");
    f.set_run("r-resolved", "resolution='fail'");
    f.run("r-merged", "t1", "done");
    f.gate("g-merged", "r-merged", "merged");
    f.run("r-gated", "t1", "interrupted");
    f.gate("g-open", "r-gated", "awaiting_human_approval");
    f.gate("g-quiet", "r-gated", "reviewing");
    f.run("r-closed", "t-closed", "failed");
    f.gate("g-closed", "r-closed", "failed");
    f.run("r-other", "t-other", "failed");
    // A second change of one object does not repeat it.
    f.set_run("r-failed", "updated_at='later'");

    let body = f.items().await;
    assert_eq!(body["resync"], false);
    let mut found = ids(&body);
    found.sort_unstable();
    assert_eq!(
        found,
        ["g-open", "r-failed", "r-gated", "t-blocked", "t-proposed"]
    );
    assert_eq!(body["total"], 5);
    f.hub.close().await;
}

#[tokio::test]
async fn done_run_is_held_until_its_ticket_has_no_work_left_or_something_needs_attention() {
    let f = fixture().await;
    f.acked().await;
    f.ticket("t1", "active");
    f.run("r-done", "t1", "done");
    f.run("r-next", "t1", "running");
    f.quiet().await;

    // Attention answers at once, and the answer holds the held Run too.
    f.ticket("t2", "active");
    f.run("r-bad", "t2", "needs_review");
    let body = f.items().await;
    assert_eq!(ids(&body), ["r-done", "r-bad"]);
    assert_eq!(f.ack(&body["cursor"]).await.0, StatusCode::OK);

    f.ticket("t3", "active");
    f.run("r-held", "t3", "done");
    f.run("r-last", "t3", "pending");
    let wait = f.waiting().await;
    f.set_run("r-last", "status='done'");
    let (status, body) = wait.await.unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), ["r-held", "r-last"]);
    f.hub.close().await;
}

#[tokio::test]
async fn run_that_ends_after_a_read_is_not_hidden_by_its_ack() {
    let f = fixture().await;
    f.acked().await;
    f.ticket("t1", "active");
    f.ticket("t2", "active");
    f.run("r1", "t1", "done");
    f.run("r2", "t2", "running");
    let read = f.items().await;
    assert_eq!(ids(&read), ["r1"]);
    f.set_run("r2", "status='done'");
    assert_eq!(f.ack(&read["cursor"]).await.0, StatusCode::OK);
    assert_eq!(ids(&f.items().await), ["r2"]);
    f.hub.close().await;
}

#[tokio::test]
async fn run_resolved_while_the_lead_waits_is_not_reported() {
    let f = fixture().await;
    f.acked().await;
    f.ticket("t1", "active");
    f.run("r-held", "t1", "done");
    f.run("r-resolved", "t1", "running");
    let wait = f.waiting().await;
    f.set_run("r-resolved", "status='failed',resolution='fail'");
    let (_, body) = wait.await.unwrap();
    assert_eq!(ids(&body), ["r-held"]);
    f.hub.close().await;
}

#[tokio::test]
async fn run_that_ends_under_a_blocked_ticket_is_reported_at_once() {
    let f = fixture().await;
    f.acked().await;
    f.ticket("t1", "blocked_on_user");
    f.run("r1", "t1", "done");
    assert_eq!(ids(&f.acked().await), ["t1", "r1"]);
    // The Ticket changing again does not bring the confirmed Run back.
    f.set_ticket("t1", "active");
    f.quiet().await;
    f.hub.close().await;
}

#[tokio::test]
async fn second_waiter_gets_the_same_items_and_both_acks_are_harmless() {
    let f = fixture().await;
    f.acked().await;
    let one = f.waiting().await;
    let two = f.waiting().await;
    f.ticket("t1", "blocked_on_user");
    let (one, two) = (one.await.unwrap().1, two.await.unwrap().1);
    assert_eq!(ids(&one), ["t1"]);
    assert_eq!(one, two);
    assert_eq!(f.ack(&one["cursor"]).await.0, StatusCode::OK);
    assert_eq!(f.ack(&two["cursor"]).await.0, StatusCode::OK);
    f.quiet().await;
    f.hub.close().await;
}

#[tokio::test]
async fn trimmed_journal_answers_at_once_with_a_capped_resync() {
    let f = fixture().await;
    f.ticket("t-done", "active");
    for n in 0..55 {
        f.ticket(&format!("t{n}"), "blocked_on_user");
    }
    f.run("r-held", "t-done", "done");
    f.run("r-live", "t-done", "running");
    let first = f.acked().await;
    assert_eq!(first["total"], 56);
    assert_eq!(first["items"].as_array().unwrap().len(), 50);
    // The cap drops the held Run before anything that needs action.
    assert!(!ids(&first).contains(&"r-held"));
    f.quiet().await;

    // The journal keeps 10 000 rows.
    f.noise(10_001);
    let body = f.items().await;
    assert_eq!(body["resync"], true);
    assert_eq!(body["total"], 56);
    assert_eq!(body["items"].as_array().unwrap().len(), 50);
    assert!(body["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|i| i["seq"] == 0));
    assert_eq!(f.ack(&body["cursor"]).await.0, StatusCode::OK);
    f.quiet().await;
    f.hub.close().await;
}

#[tokio::test]
async fn epoch_change_during_a_wait_is_a_conflict_without_items() {
    let f = fixture().await;
    f.acked().await;
    let wait = f.waiting().await;
    f.hub
        .store
        .set_project_control_state(&f.repo, ControlMode::ExternalHub, Some(f.epoch), None)
        .unwrap();
    f.ticket("t1", "blocked_on_user");
    let (status, body) = wait.await.unwrap();
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["code"], "control_conflict");
    assert!(body.get("items").is_none());
    f.hub.close().await;
}

#[tokio::test]
async fn shutdown_ends_a_wait_at_once() {
    let f = fixture().await;
    f.acked().await;
    let wait = f.waiting().await;
    f.hub.begin_shutdown();
    let (status, body) = wait.await.unwrap();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["code"], "daemon_shutdown");
    f.hub.close().await;
}

#[tokio::test]
async fn waiting_changes_nothing_and_wakes_nobody() {
    let f = fixture().await;
    f.ticket("t1", "active");
    f.run("r1", "t1", "failed");
    f.acked().await;
    let before = (
        f.count("SELECT COALESCE(MAX(seq),0) FROM change_log"),
        f.count("SELECT count(*) FROM turns"),
        f.count("SELECT count(*) FROM runs"),
        f.count("SELECT count(*) FROM messages"),
    );
    f.quiet().await;
    let after = (
        f.count("SELECT COALESCE(MAX(seq),0) FROM change_log"),
        f.count("SELECT count(*) FROM turns"),
        f.count("SELECT count(*) FROM runs"),
        f.count("SELECT count(*) FROM messages"),
    );
    assert_eq!(before, after);
    assert!(f.hub.lifecycle.sessions.lock().unwrap().is_empty());
    f.hub.close().await;
}

#[cfg(unix)]
#[tokio::test]
async fn project_stored_under_another_spelling_is_found() {
    let f = fixture().await;
    let alias = f._dir.path().join("alias");
    std::os::unix::fs::symlink(&f.repo, &alias).unwrap();
    let alias = alias.to_str().unwrap().to_owned();
    f.ticket_in(&alias, "t-alias", "blocked_on_user");
    let canonical = std::fs::canonicalize(&f.repo).unwrap();
    let canonical = canonical.to_str().unwrap();
    let uri = f.wait_uri(canonical, f.epoch, 30);
    let (status, body) = respond(f.app.clone(), authed_get(&uri)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), ["t-alias"]);
    // One position, whichever spelling acknowledges and reads.
    let ack = json!({"repo_cwd": alias, "epoch": f.epoch, "cursor": body["cursor"]});
    let (status, _) = respond(f.app.clone(), authed_post("/api/controller/ack", ack)).await;
    assert_eq!(status, StatusCode::OK);
    f.quiet().await;
    f.hub.close().await;
}

/// A repository and an active Ticket that admission through the API accepts.
fn admissible_ticket(f: &mut Fixture) {
    // Admission compares the canonical path with the stored text, and the
    // temporary folder can lie behind a link, as on macOS.
    let repo = polyclave_os::canonical_real_path(f.repo.as_ref()).unwrap();
    f.repo = repo.to_str().unwrap().to_owned();
    let stored = f.repo.clone();
    f.hub
        .store
        .write(move |db| {
            db.execute("UPDATE sessions SET repo_cwd=?1 WHERE id='hub'", [stored])?;
            Ok(())
        })
        .unwrap();
    git_cmd(&repo, &["init", "-b", "main", "--template="]);
    git_cmd(&repo, &["config", "user.name", "Fixture"]);
    git_cmd(&repo, &["config", "user.email", "fixture@example.invalid"]);
    git_cmd(&repo, &["add", "."]);
    git_cmd(&repo, &["commit", "-m", "initial"]);
    f.ticket("t-lead", "active");
    f.sql(
        ChangeTopic::Ticket,
        "t-lead",
        "UPDATE tickets SET mandate_json='{\"allowed_paths\":[\"hello.txt\"]}'".into(),
    );
}

async fn dispatch(f: &Fixture) -> Value {
    let body = json!({
        "ticket_id": "t-lead",
        "hub_session_id": "hub", "request_id": "lead-1", "vendor": "codex",
        "repo_cwd": f.repo, "instructions": SECRET, "base_branch": "main",
    });
    let (status, run) = respond(f.app.clone(), authed_post("/api/runs", body)).await;
    assert_eq!(status, StatusCode::OK, "{run}");
    run
}

/// The real path: a Run admitted through the API ends in the runner, and the
/// wait that was already asleep answers with it.
#[tokio::test]
async fn run_admitted_through_the_api_wakes_the_wait_when_it_ends() {
    let mut f = fixture().await;
    admissible_ticket(&mut f);
    f.acked().await;
    let wait = f.waiting().await;
    let run = dispatch(&f).await;
    let (status, body) = wait.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["timed_out"], false, "{body}");
    assert_eq!(ids(&body), [run["id"].as_str().unwrap()]);
    assert!(!body.to_string().contains(SECRET), "{body}");
    f.hub.close().await;
}

#[tokio::test]
async fn dispatch_does_not_bring_up_confirmed_runs_of_its_ticket() {
    let mut f = fixture().await;
    admissible_ticket(&mut f);
    f.run("r-done", "t-lead", "done");
    f.run("r-failed", "t-lead", "failed");
    assert_eq!(ids(&f.acked().await), ["r-done", "r-failed"]);
    let wait = f.waiting().await;
    let run = dispatch(&f).await;
    let (status, body) = wait.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(ids(&body), [run["id"].as_str().unwrap()], "{body}");
    let ended = body["items"][0]["status"].as_str().unwrap();
    assert!(!["pending", "running"].contains(&ended), "{body}");
    f.hub.close().await;
}

#[tokio::test]
async fn stored_empty_path_does_not_stop_the_wait() {
    let f = fixture().await;
    f.ticket("t1", "blocked_on_user");
    for (id, path) in [("t-empty", ""), ("t-blank", "  ")] {
        f.ticket_in(path, id, "active");
        f.run(&format!("r-{id}"), id, "failed");
    }
    assert_eq!(ids(&f.acked().await), ["t1"]);
    f.quiet().await;
    f.hub.close().await;
}

#[tokio::test]
async fn ack_from_a_device_that_cannot_manage_tickets_is_forbidden_and_moves_nothing() {
    let f = fixture().await;
    f.ticket("t1", "blocked_on_user");
    let first = f.items().await;
    let (_, invite) = f
        .hub
        .store
        .create_pairing_ticket(polyclave_proto::ClientKind::Cli, "paired", 60)
        .unwrap();
    let (_, token) = f
        .hub
        .store
        .exchange_pairing_ticket(&invite, Some("peer".into()))
        .unwrap();
    let app = crate::routes::router(
        crate::routes::App {
            store: f.hub.store.clone(),
            runs: f.hub.runs.clone(),
            runner: f.hub.runner.clone(),
            stream: f.hub.stream.clone(),
            hub: Some(f.hub.clone()),
        },
        crate::auth::LocalAuth::with_store("test-only".into(), 4310, Some(f.hub.store.clone())),
    );
    let body = json!({"repo_cwd": f.repo, "epoch": f.epoch, "cursor": first["cursor"]});
    let request = Request::post("/api/controller/ack")
        .header("host", "remote.example")
        .header("tailscale-user-login", "peer")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (status, body) = respond(app, request).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    // The handler refused it, not the middleware in front of every route.
    assert_eq!(body["code"], "forbidden");
    assert_eq!(f.count("SELECT count(*) FROM lead_positions"), 0);
    // Pairing moved the journal head, so only the items are compared.
    assert_eq!(f.items().await["items"], first["items"]);
    f.hub.close().await;
}
