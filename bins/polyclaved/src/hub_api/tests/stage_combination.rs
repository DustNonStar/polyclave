//! Stage combinations and failure receipts over the daemon's real router and
//! authentication, against real Git repositories. No Reviewer, host check or
//! GitHub request runs here.
use super::{git_cmd, setup_git_run_fixture, test_hub};
use crate::{auth::LocalAuth, hub_api::Hub, routes};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use polyclave_proto::{delivery_receipt::StructuredFailureReceipt, ClientKind, PrGateStatus};
use polyclave_store::{stage3::DeviceAccess, NewPrGate};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower::ServiceExt;

const COMBINE: &str = "/api/pr-gates/stage-combination";
const OWNER: &str = "owner";
const STAGE: &str = "lead/stage-1";

struct Fixture {
    _dir: tempfile::TempDir,
    hub: Hub,
    app: Router,
    repo: PathBuf,
    run: String,
    base: String,
}

impl Fixture {
    /// A real repository with a Run, and a stage branch one commit after main.
    async fn new() -> Self {
        let (dir, hub, _rx) = test_hub().await;
        let (run, base, _) = setup_git_run_fixture(dir.path(), &hub);
        let repo = polyclave_os::canonical_real_path(&dir.path().join("repo")).unwrap();
        let app = routes::router(
            routes::App {
                store: hub.store.clone(),
                runs: hub.runs.clone(),
                runner: hub.runner.clone(),
                stream: hub.stream.clone(),
                hub: Some(hub.clone()),
            },
            LocalAuth::with_store(OWNER.into(), 4310, Some(hub.store.clone())),
        );
        let fixture = Self {
            _dir: dir,
            hub,
            app,
            repo,
            run,
            base,
        };
        fixture.commit(STAGE, "src/stage.rs", "pub fn stage() {}\n");
        fixture
    }

    fn git(&self, args: &[&str]) -> String {
        git_cmd(&self.repo, args)
    }

    /// One commit on a new branch from main.
    fn commit(&self, branch: &str, file: &str, content: &str) -> String {
        self.git(&["checkout", "-q", "-b", branch, "main"]);
        std::fs::write(self.repo.join(file), content).unwrap();
        self.git(&["add", "--", file]);
        self.git(&["commit", "-q", "-m", branch]);
        let head = self.git(&["rev-parse", "HEAD"]);
        self.git(&["checkout", "-q", "main"]);
        head
    }

    fn ticket(&self, id: &str, file: &str, content: &str) -> Value {
        let head = self.commit(&format!("agent/{id}"), file, content);
        json!({"ticket_id": id, "base_sha": self.base, "head_sha": head})
    }

    fn body(&self, gate: Option<&str>, candidates: &[Value]) -> Value {
        let mut body = json!({
            "repo_cwd": self.repo,
            "target": {
                "kind": "stage_branch",
                "stage_branch": STAGE,
                "expected_stage_sha": self.git(&["rev-parse", STAGE]),
                "base_main": "main",
                "expected_main_sha": self.base,
            },
            "candidates": candidates,
        });
        if let Some(gate) = gate {
            body["gate_id"] = json!(gate);
        }
        body
    }

    /// The gate of the stage branch itself.
    fn gate(&self) -> String {
        let gate = self
            .hub
            .store
            .create_pr_gate(NewPrGate {
                run_id: self.run.clone(),
                repo_slug: "org/repo".into(),
                branch: STAGE.into(),
                base_sha: self.base.clone(),
                head_sha: self.git(&["rev-parse", STAGE]),
                touched_paths: vec![],
            })
            .unwrap();
        let id = gate.id.clone();
        self.hub
            .store
            .write(move |db| {
                db.execute(
                    "UPDATE pr_gates SET kind='job_branch', job_branch=?2, base_branch='main'
                     WHERE id=?1",
                    [id.as_str(), STAGE],
                )?;
                Ok(())
            })
            .unwrap();
        gate.id
    }

    fn device(&self, access: Option<DeviceAccess>) -> String {
        let store = &self.hub.store;
        let (_, secret) = match access {
            Some(access) => store
                .create_device_invite(ClientKind::Ios, "test".into(), 60, access)
                .unwrap(),
            None => store
                .create_pairing_ticket(ClientKind::Ios, "legacy", 60)
                .unwrap(),
        };
        store.exchange_pairing_ticket(&secret, None).unwrap().1
    }

    async fn call(
        &self,
        token: Option<&str>,
        path: &str,
        body: Option<&Value>,
    ) -> (StatusCode, Value) {
        let mut request = match body {
            Some(_) => Request::post(path),
            None => Request::get(path),
        }
        .header("host", "127.0.0.1:4310")
        .header("content-type", "application/json");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
        let response = self
            .app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
        // Authentication refusals have no body. Nothing else may omit JSON.
        let body = if bytes.is_empty() {
            json!("<empty>")
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body)
    }

    async fn combine(&self, body: &Value) -> (StatusCode, Value) {
        self.call(Some(OWNER), COMBINE, Some(body)).await
    }

    async fn receipt(&self, gate: &str) -> (StatusCode, Value) {
        let path = format!("/api/pr-gates/{gate}/failure-receipt");
        self.call(Some(OWNER), &path, None).await
    }

    fn status(&self, gate: &str) -> PrGateStatus {
        self.hub.store.pr_gate(gate).unwrap().status
    }

    fn bound_head(&self, gate: &str) -> Option<String> {
        self.hub.store.pr_gate_combined_head(gate).unwrap()
    }
}

#[tokio::test]
async fn stage_combination_of_two_tickets_binds_the_gate_to_the_combined_sha() {
    let fix = Fixture::new().await;
    let tickets = [
        fix.ticket("T1", "src/one.rs", "pub fn one() {}\n"),
        fix.ticket("T2", "src/two.rs", "pub fn two() {}\n"),
    ];
    let refs = fix.git(&["for-each-ref"]);

    let (status, unbound) = fix.combine(&fix.body(None, &tickets)).await;
    assert_eq!(status, StatusCode::OK, "{unbound}");
    assert_eq!(unbound["requires_full_gate_on_combined_sha"], true);
    assert_eq!(unbound["integrated_tickets"], json!(["T1", "T2"]));
    for key in ["combined_head_sha", "combined_tree_sha"] {
        assert_eq!(unbound[key].as_str().unwrap().len(), 40, "{key}");
    }
    let combined = unbound["combined_head_sha"].as_str().unwrap().to_owned();
    for ticket in &tickets {
        assert_ne!(ticket["head_sha"], combined.as_str());
    }

    let gate = fix.gate();
    assert_eq!(fix.bound_head(&gate), None);
    let (status, bound) = fix.combine(&fix.body(Some(&gate), &tickets)).await;
    assert_eq!(status, StatusCode::OK, "{bound}");
    assert_eq!(bound, unbound);
    assert_eq!(fix.bound_head(&gate), Some(combined));
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, Value::Null));
    assert_eq!(fix.git(&["for-each-ref"]), refs);
    fix.hub.close().await;
}

#[tokio::test]
async fn stage_combination_conflict_is_409_with_the_receipt_the_gate_keeps() {
    let fix = Fixture::new().await;
    let tickets = [
        fix.ticket("T1", "src/same.rs", "pub fn one() {}\n"),
        fix.ticket("T2", "src/same.rs", "pub fn two() {}\n"),
    ];
    let refs = fix.git(&["for-each-ref"]);
    let gate = fix.gate();
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, Value::Null));

    let request = fix.body(Some(&gate), &tickets);
    let (status, receipt) = fix.combine(&request).await;
    assert_eq!(status, StatusCode::CONFLICT, "{receipt}");
    assert_eq!(receipt["category"], "merge_conflict");
    assert_eq!(receipt["affected_paths"], json!(["src/same.rs"]));
    serde_json::from_value::<StructuredFailureReceipt>(receipt.clone()).unwrap();

    assert_eq!(fix.status(&gate), PrGateStatus::Escalated);
    assert_eq!(fix.bound_head(&gate), None);
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, receipt.clone()));
    assert_eq!(fix.git(&["for-each-ref"]), refs);

    // The gate is closed now: an ordinary error, and the receipt stays.
    let (status, closed) = fix.combine(&request).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(closed["code"], "conflict", "{closed}");
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, receipt));
    fix.hub.close().await;
}

#[tokio::test]
async fn stage_combination_moved_target_is_409_with_both_shas() {
    let fix = Fixture::new().await;
    let tickets = [fix.ticket("T1", "src/one.rs", "pub fn one() {}\n")];
    let gate = fix.gate();
    let request = fix.body(Some(&gate), &tickets);
    let expected = fix.git(&["rev-parse", STAGE]);
    let moved = fix.commit("elsewhere", "src/moved.rs", "pub fn moved() {}\n");
    fix.git(&["update-ref", &format!("refs/heads/{STAGE}"), &moved]);

    let (status, receipt) = fix.combine(&request).await;
    assert_eq!(status, StatusCode::CONFLICT, "{receipt}");
    assert_eq!(receipt["category"], "target_moved");
    assert_eq!(receipt["expected_sha"], expected.as_str());
    assert_eq!(receipt["observed_sha"], moved.as_str());
    assert_eq!(fix.status(&gate), PrGateStatus::Escalated);
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, receipt));
    fix.hub.close().await;
}

#[tokio::test]
async fn stage_combination_rejects_other_callers_before_it_touches_the_gate() {
    let fix = Fixture::new().await;
    // This would escalate the gate if it were let through.
    let tickets = [
        fix.ticket("T1", "src/same.rs", "pub fn one() {}\n"),
        fix.ticket("T2", "src/same.rs", "pub fn two() {}\n"),
    ];
    let gate = fix.gate();
    let request = fix.body(Some(&gate), &tickets);
    let gate_path = format!("/api/pr-gates/{gate}");
    let receipt_path = format!("{gate_path}/failure-receipt");
    let before = fix.status(&gate);

    let legacy = fix.device(None);
    let reader = fix.device(Some(DeviceAccess::ReadOnly {
        project_ids: vec!["hub".into()],
    }));
    for (token, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some("wrong"), StatusCode::UNAUTHORIZED),
        (Some(legacy.as_str()), StatusCode::FORBIDDEN),
        (Some(reader.as_str()), StatusCode::FORBIDDEN),
    ] {
        let (status, body) = fix.call(token, COMBINE, Some(&request)).await;
        assert_eq!(status, expected, "{body}");
    }
    // Reading follows `GET /api/pr-gates/{id}`.
    for (token, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(reader.as_str()), StatusCode::FORBIDDEN),
        (Some(legacy.as_str()), StatusCode::OK),
    ] {
        assert_eq!(fix.call(token, &gate_path, None).await.0, expected);
        assert_eq!(fix.call(token, &receipt_path, None).await.0, expected);
    }
    assert_eq!(fix.status(&gate), before);
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, Value::Null));

    // A paired owner device has the right.
    let owner = fix.device(Some(DeviceAccess::Owner));
    let (status, body) = fix.call(Some(&owner), COMBINE, Some(&request)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["category"], "merge_conflict", "{body}");
    fix.hub.close().await;
}

#[tokio::test]
async fn stage_combination_rejects_bad_requests_without_changing_the_gate() {
    let fix = Fixture::new().await;
    let tickets = [fix.ticket("T1", "src/one.rs", "pub fn one() {}\n")];
    let gate = fix.gate();
    let good = fix.body(Some(&gate), &tickets);
    let before = fix.status(&gate);
    let with = |key: &str, value: Value| {
        let mut body = good.clone();
        body[key] = value;
        body
    };
    let other = tempfile::tempdir().unwrap();
    let mut other_branch = good.clone();
    other_branch["target"]["stage_branch"] = json!("lead/other");

    let bad = (StatusCode::BAD_REQUEST, "invalid_request");
    let conflict = (StatusCode::CONFLICT, "conflict");
    for (body, (expected, code)) in [
        (with("force", json!(true)), bad),
        (with("target", json!({"kind": "nowhere"})), bad),
        (with("repo_cwd", json!("repo")), bad),
        (with("repo_cwd", json!(fix.repo.join("missing"))), bad),
        (with("repo_cwd", json!(fix.repo.join("hello.txt"))), bad),
        (
            with("gate_id", json!("missing")),
            (StatusCode::NOT_FOUND, "not_found"),
        ),
        // Another repository or branch says nothing about this gate.
        (with("repo_cwd", json!(other.path())), conflict),
        (other_branch, conflict),
    ] {
        let (status, reply) = fix.combine(&body).await;
        assert_eq!(status, expected, "{body}: {reply}");
        assert_eq!(reply["code"], code, "{body}: {reply}");
    }
    let (status, reply) = fix.receipt("missing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(reply["code"], "not_found");

    // Well-formed but refused by policy: that is a receipt, not a 400.
    let (status, reply) = fix.combine(&fix.body(None, &[])).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply["category"], "policy_refused", "{reply}");

    assert_eq!(fix.status(&gate), before);
    assert_eq!(fix.bound_head(&gate), None);
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, Value::Null));
    // The unchanged request was good.
    assert_eq!(fix.combine(&good).await.0, StatusCode::OK);
    fix.hub.close().await;
}
