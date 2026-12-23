//! Stage combinations and failure receipts over the daemon's real router and
//! authentication, against real Git repositories. The Reviewer and the host
//! check commands are stand-ins, and nothing here talks to GitHub.
use super::{
    git_cmd, setup_git_run_fixture, setup_two_run_job_branch_fixture, test_hub, ApprovingB2Reviewer,
};
use crate::{auth::LocalAuth, hub_api::Hub, routes};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use polyclave_hub::{
    pr_gate::{
        HostCheckCommand, HostCheckOutcome, HostCheckRunner, ReviewOutcome, ReviewWorktreeRequest,
        ReviewerExecutor, ReviewerSpec,
    },
    scm::BoxFuture,
};
use polyclave_proto::{
    delivery_receipt::StructuredFailureReceipt, ClientKind, PrGateStatus, ReviewMode, ScmPolicy,
};
use polyclave_store::{stage3::DeviceAccess, NewPrGate};
use rusqlite::params;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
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
        let fixture = Self::over(dir, hub, run, base);
        fixture.commit(STAGE, "src/stage.rs", "pub fn stage() {}\n");
        fixture
    }

    /// A stage branch made of two verified Runs, with two registered checks.
    async fn gated(checks: &Arc<Checks>) -> Self {
        let (dir, hub, _rx) = test_hub().await;
        let (_, _, run, base, _, _) = setup_two_run_job_branch_fixture(dir.path(), &hub, STAGE);
        let fixture = Self::over(dir, hub, run, base);
        let store = &fixture.hub.store;
        store
            .set_review_policy(
                ReviewMode::DailyHeterogeneous,
                vec![],
                2,
                ScmPolicy::LocalOnly,
            )
            .unwrap();
        let repo = fixture.repo.to_str().unwrap();
        store
            .set_job_branch_host_checks_enabled(repo, true)
            .unwrap();
        let list: Vec<_> = ["first", "second"]
            .into_iter()
            .map(|id| {
                serde_json::from_value(json!({
                    "id": id, "name": id, "program": id, "is_test": false,
                    "executor": "host", "confirmed": true,
                }))
                .unwrap()
            })
            .collect();
        store.set_project_checks(repo, &list).unwrap();
        fixture.hub.set_reviewer(Arc::new(ApprovingB2Reviewer));
        fixture.hub.set_check_runner(checks.clone());
        fixture
    }

    fn over(dir: tempfile::TempDir, hub: Hub, run: String, base: String) -> Self {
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
        Self {
            _dir: dir,
            hub,
            app,
            repo,
            run,
            base,
        }
    }

    /// Starts the gate pipeline of a Run or a gate and waits for its end.
    async fn run_gate(&self, target: &str, body: Value) -> String {
        let gate = self.start_gate(target, body).await;
        self.hub.wait_pr_gate(&gate).await;
        gate
    }

    async fn start_gate(&self, target: &str, body: Value) -> String {
        let path = format!("/api/pr-gates/{target}/run");
        let (status, gate) = self.call(Some(OWNER), &path, Some(&body)).await;
        assert_eq!(status, StatusCode::OK, "{gate}");
        gate["id"].as_str().unwrap().to_owned()
    }

    async fn approve(&self, gate: &str, head: &str) -> StatusCode {
        let path = format!("/api/pr-gates/{gate}/approve");
        let body = json!({"expected_sha": head});
        self.call(Some(OWNER), &path, Some(&body)).await.0
    }

    /// Another Ticket whose accepted Run result is `candidate`.
    fn prove(&self, candidate: &Value, allowed: &str) {
        let repo = self.repo.to_str().unwrap().to_owned();
        let [ticket, base, head] = ["ticket_id", "base_sha", "head_sha"]
            .map(|key| candidate[key].as_str().unwrap().to_owned());
        let mandate = json!({"goal": "g", "allowed_paths": [allowed]}).to_string();
        self.hub
            .store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,vendor,repo_cwd,profile_id,provider_model,created_at)
                     VALUES('w-other','Other','worker','codex',?1,'api','gpt-5','now')",
                    [&repo],
                )?;
                db.execute(
                    "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,max_runs,runs_used,status,created_at,updated_at)
                     VALUES(?1,'hub',?2,'Other',?3,'explicit_user',4,1,'active','now','now')",
                    params![ticket, repo, mandate],
                )?;
                db.execute(
                    "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,model,instructions,mirror_remote,base_branch,base_sha,observed_sha,result_sha,status,accepted_attempt_id,result_source,created_at,updated_at)
                     SELECT 'rb0000003',?1,'hub','w-other','req-other',?2,'codex','gpt-5','other',mirror_remote,'main',?3,?4,?4,'done',83,'agent','now','now'
                     FROM runs WHERE id='rb0000002'",
                    params![ticket, repo, base, head],
                )?;
                db.execute(
                    "INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at,ended_at)
                     VALUES(83,'rb0000003',1,'agent/rb0000003/a1',?1,'completed','now','now')",
                    [&repo],
                )?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at,ended_at)
                     VALUES(83,'w-other','rb0000003',83,'start','completed','authorized','host','boot','tok-83','now','now')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
                     VALUES('rb0000003',83,83,1,?1,'now')",
                    [json!({"sha": head, "tests": null}).to_string()],
                )?;
                Ok(())
            })
            .unwrap();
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

/// Stands in for the host sandbox. The commands in `failing` fail.
#[derive(Default)]
struct Checks {
    failing: Mutex<Vec<&'static str>>,
    ran: Mutex<Vec<(String, String)>>,
}

impl HostCheckRunner for Checks {
    fn commands_for_range(&self, _touched_files: &[String]) -> Vec<HostCheckCommand> {
        unreachable!("the project registered its own checks")
    }
    fn sandbox_available(&self) -> bool {
        true
    }
    fn run_check<'a>(
        &'a self,
        worktree_path: &'a Path,
        _base_sha: &'a str,
        head_sha: &'a str,
        cmd: &'a HostCheckCommand,
    ) -> BoxFuture<'a, Result<HostCheckOutcome, polyclave_hub::Error>> {
        assert_eq!(git_cmd(worktree_path, &["rev-parse", "HEAD"]), head_sha);
        let command = cmd.display_command();
        self.ran
            .lock()
            .unwrap()
            .push((command.clone(), head_sha.to_owned()));
        let passed = !self.failing.lock().unwrap().contains(&command.as_str());
        Box::pin(async move {
            Ok(HostCheckOutcome {
                command,
                exit_status: i32::from(!passed),
                output: "ran".into(),
                passed,
            })
        })
    }
}

/// The whole path of F1, only through the daemon's own entry points.
#[tokio::test]
async fn stage_combination_is_gated_and_merged_over_http() {
    let checks = Arc::new(Checks::default());
    let fix = Fixture::gated(&checks).await;
    let tickets = [
        fix.ticket("T1", "src/three.rs", "pub fn three() {}\n"),
        fix.ticket(
            "T2",
            "notes.txt",
            "outside the scope of the gate's ticket\n",
        ),
    ];
    fix.prove(&tickets[1], "notes.txt");
    let stage = fix.git(&["rev-parse", STAGE]);
    let gate = fix
        .run_gate(&fix.run, json!({"branch": STAGE, "kind": "job_branch"}))
        .await;
    assert_eq!(fix.status(&gate), PrGateStatus::AwaitingHumanApproval);

    let (status, result) = fix.combine(&fix.body(Some(&gate), &tickets)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    let combined = result["combined_head_sha"].as_str().unwrap().to_owned();
    assert_eq!(fix.status(&gate), PrGateStatus::Pending);
    assert_eq!(fix.git(&["rev-parse", STAGE]), stage);
    assert_eq!(fix.git(&["rev-parse", "main"]), fix.base);
    assert_ne!(fix.approve(&gate, &stage).await, StatusCode::OK);
    assert_ne!(fix.approve(&gate, &combined).await, StatusCode::OK);

    // Only one of the two registered checks passes on the combined commit.
    checks.failing.lock().unwrap().push("second");
    fix.run_gate(&gate, json!({})).await;
    assert_eq!(fix.status(&gate), PrGateStatus::AwaitingChecks);
    let (_, receipt) = fix.receipt(&gate).await;
    assert_eq!(receipt["category"], "host_check_failed", "{receipt}");
    assert_eq!(receipt["observed_sha"], combined.as_str());
    assert_ne!(fix.approve(&gate, &combined).await, StatusCode::OK);
    assert_eq!(fix.git(&["rev-parse", "main"]), fix.base);

    checks.failing.lock().unwrap().clear();
    fix.run_gate(&gate, json!({"head_sha": combined})).await;
    let ready = fix.hub.store.pr_gate(&gate).unwrap();
    assert_eq!(ready.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(ready.head_sha, combined);
    assert!(ready.reviews.iter().any(|r| r.reviewed_sha == combined));
    for command in ["first", "second"] {
        let ran = (command.to_owned(), combined.clone());
        assert!(checks.ran.lock().unwrap().contains(&ran), "{command}");
    }

    assert_eq!(fix.approve(&gate, &combined).await, StatusCode::OK);
    assert_eq!(fix.status(&gate), PrGateStatus::Merged);
    assert_eq!(fix.git(&["rev-parse", "main"]), combined);
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, Value::Null));
    fix.hub.close().await;
}

#[tokio::test]
async fn stage_combination_gate_is_resumed_after_a_restart() {
    let fix = Fixture::gated(&Arc::default()).await;
    let tickets = [
        fix.ticket("T1", "src/three.rs", "pub fn three() {}\n"),
        fix.ticket("T2", "src/four.rs", "pub fn four() {}\n"),
    ];
    let gate = fix.run_gate(&fix.run, json!({"branch": STAGE})).await;
    let (status, result) = fix.combine(&fix.body(Some(&gate), &tickets)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    // What startup does with a gate that nobody started yet.
    fix.hub.recover_job_branch_gates().await;
    fix.hub.wait_pr_gate(&gate).await;
    let ready = fix.hub.store.pr_gate(&gate).unwrap();
    assert_eq!(ready.status, PrGateStatus::AwaitingHumanApproval);
    assert_eq!(
        ready.head_sha,
        result["combined_head_sha"].as_str().unwrap()
    );
    fix.hub.close().await;
}

/// The owner names the candidates, but only a proven Ticket brings its scope.
#[tokio::test]
async fn stage_combination_out_of_scope_without_proof_is_a_scope_violation() {
    let fix = Fixture::gated(&Arc::default()).await;
    let tickets = [
        fix.ticket("T1", "src/three.rs", "pub fn three() {}\n"),
        fix.ticket("T2", "notes.txt", "nobody verified this\n"),
    ];
    let gate = fix.run_gate(&fix.run, json!({"branch": STAGE})).await;
    let (status, result) = fix.combine(&fix.body(Some(&gate), &tickets)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    fix.run_gate(&gate, json!({})).await;
    assert_eq!(fix.status(&gate), PrGateStatus::Escalated);
    let (_, receipt) = fix.receipt(&gate).await;
    assert_eq!(receipt["category"], "scope_violation");
    assert_eq!(receipt["affected_paths"], json!(["notes.txt"]));
    fix.hub.close().await;
}

/// Holds every review until the test releases it.
struct HeldReviewer {
    started: tokio::sync::Semaphore,
    release: tokio::sync::Semaphore,
}

impl ReviewerExecutor for HeldReviewer {
    fn check_available(&self, _spec: &ReviewerSpec) -> Result<(), polyclave_hub::Error> {
        Ok(())
    }
    fn run_review<'a>(
        &'a self,
        req: ReviewWorktreeRequest,
    ) -> BoxFuture<'a, Result<ReviewOutcome, polyclave_hub::Error>> {
        Box::pin(async move {
            self.started.add_permits(1);
            self.release.acquire().await.unwrap().forget();
            ApprovingB2Reviewer.run_review(req).await
        })
    }
}

#[tokio::test]
async fn stage_combination_never_replaces_the_candidate_of_a_running_gate() {
    let fix = Fixture::gated(&Arc::default()).await;
    let reviewer = Arc::new(HeldReviewer {
        started: tokio::sync::Semaphore::new(0),
        release: tokio::sync::Semaphore::new(0),
    });
    fix.hub.set_reviewer(reviewer.clone());
    let tickets = [fix.ticket("T1", "src/three.rs", "pub fn three() {}\n")];
    let gate = fix.start_gate(&fix.run, json!({"branch": STAGE})).await;
    reviewer.started.acquire().await.unwrap().forget();
    let request = fix.body(Some(&gate), &tickets);
    let (status, reply) = fix.combine(&request).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(reply["code"], "conflict", "{reply}");
    assert_eq!(fix.bound_head(&gate), None);
    reviewer.release.add_permits(1);
    fix.hub.wait_pr_gate(&gate).await;
    assert_eq!(fix.status(&gate), PrGateStatus::AwaitingHumanApproval);
    assert_eq!(fix.combine(&request).await.0, StatusCode::OK);
    fix.hub.close().await;
}

/// F5 over HTTP: the caller gets the receipt, the gate keeps its status.
#[tokio::test]
async fn stage_combination_bad_input_never_escalates_the_gate() {
    let fix = Fixture::gated(&Arc::default()).await;
    let ticket = fix.ticket("T1", "src/three.rs", "pub fn three() {}\n");
    let gate = fix.run_gate(&fix.run, json!({"branch": STAGE})).await;
    assert_eq!(fix.status(&gate), PrGateStatus::AwaitingHumanApproval);
    let mut typo = ticket.clone();
    typo["head_sha"] = json!("f".repeat(40));
    let mut short = ticket.clone();
    short["head_sha"] = json!("abc");
    let mut bad_target = fix.body(Some(&gate), &[ticket]);
    bad_target["target"]["expected_stage_sha"] = json!("abc");
    for request in [
        fix.body(Some(&gate), &[]),
        fix.body(Some(&gate), &[typo]),
        fix.body(Some(&gate), &[short]),
        bad_target,
    ] {
        let (status, receipt) = fix.combine(&request).await;
        assert_eq!(status, StatusCode::CONFLICT, "{receipt}");
        assert_eq!(receipt["category"], "policy_refused", "{receipt}");
        assert_eq!(fix.status(&gate), PrGateStatus::AwaitingHumanApproval);
        assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, receipt));
    }
    let stage = fix.git(&["rev-parse", STAGE]);
    assert_eq!(fix.approve(&gate, &stage).await, StatusCode::OK);
    fix.hub.close().await;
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
    assert_eq!(fix.bound_head(&gate), Some(combined.clone()));
    assert_eq!(fix.receipt(&gate).await, (StatusCode::OK, Value::Null));
    // Exactly one ref was added, and it is the gate's own.
    let own_ref = polyclave_hub::stage_delivery::combined_ref(&gate);
    assert_eq!(fix.git(&["rev-parse", &own_ref]), combined);
    fix.git(&["update-ref", "-d", &own_ref]);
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
