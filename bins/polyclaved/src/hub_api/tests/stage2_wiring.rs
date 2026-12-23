//! The Stage 2 engines over the daemon's real router, authentication and SQLite
//! ledger. The request bodies are fixtures: no model, Run, CI or acceptance
//! environment is behind them.
use super::test_hub;
use crate::{auth::LocalAuth, hub_api::Hub, routes};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use polyclave_hub::usage::stage_budget::{BudgetLimits, DispatchGuard, StageAuthorization};
use polyclave_proto::ClientKind;
use polyclave_store::stage3::DeviceAccess;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tower::ServiceExt;

mod live_memory;
mod stage_control;

const OWNER: &str = "owner";
const RETRO: &str = "/api/stage2/retrospective";
const REVIEW: &str = "/api/stage2/stage-review/plan";
const BUDGET: &str = "/api/stage2/budget/admit";
const BRIEF: &str = "/api/stage2/memory-brief";
const REPORT: &str = "/api/stage2/stage-report";
const WORKFLOW: &str = "/api/stage2/workflow-select";
const NOTEPAD: &str = "/api/stage2/notepad/recover";
const ACCEPT: &str = "/api/stage2/manager-acceptance/verify";

fn sha(digit: &str) -> String {
    digit.repeat(40)
}

struct Fixture {
    _dir: tempfile::TempDir,
    hub: Hub,
    app: Router,
    repo: String,
}

impl Fixture {
    async fn new() -> Self {
        let (dir, hub, _rx) = test_hub().await;
        let repo = dir.path().join("repo").to_str().unwrap().to_owned();
        let sessions_repo = repo.clone();
        hub.store
            .write(move |db| {
                for (id, role) in [("manager-1", "manager"), ("worker-1", "worker")] {
                    db.execute(
                        "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                         VALUES(?1,?1,?2,?3,'api','m1','now')",
                        params![id, role, sessions_repo],
                    )?;
                }
                insert_run(db, &sessions_repo, "worker-1", "r1", false, "Done")?;
                db.execute(
                    "INSERT INTO test_results(run_id,sha,source,check_id,status,summary,recorded_at)
                     VALUES('r1','sha','ci','2','passed','ok','now')",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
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
        }
    }

    async fn call(&self, token: Option<&str>, path: &str, body: &Value) -> (StatusCode, Value) {
        let mut request = Request::post(path)
            .header("host", "127.0.0.1:4310")
            .header("content-type", "application/json");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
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

    async fn ok(&self, path: &str, body: &Value) -> Value {
        let (status, reply) = self.call(Some(OWNER), path, body).await;
        assert_eq!(status, StatusCode::OK, "{path}: {reply}");
        reply
    }

    async fn refused(&self, path: &str, body: &Value, status: StatusCode, code: &str) -> Value {
        let (actual, reply) = self.call(Some(OWNER), path, body).await;
        assert_eq!(actual, status, "{path}: {reply}");
        assert_eq!(reply["code"], code, "{path}: {reply}");
        assert!(!reply["message"].as_str().unwrap().is_empty());
        reply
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

    /// A verified row, as another part of the daemon would have written it.
    fn memory(&self, id: &str, repo: &str, kind: &str, title: &str, content: &str, tags: Value) {
        let row = [id, repo, kind, title, content, &tags.to_string()].map(str::to_owned);
        self.hub
            .store
            .write(move |db| {
                db.execute(
                    "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,
                       status,created_by,created_at,updated_at)
                     VALUES(?1,'project',?2,?3,?4,?5,?6,'verified','claude','2026','2026')",
                    rusqlite::params_from_iter(row),
                )?;
                Ok(())
            })
            .unwrap();
    }

    fn memory_rows(&self) -> i64 {
        self.hub
            .store
            .read(|db| Ok(db.query_row("SELECT count(*) FROM memory_items", [], |r| r.get(0))?))
            .unwrap()
    }

    fn memory_status(&self, id: &str) -> String {
        let id = id.to_owned();
        self.hub
            .store
            .read(move |db| {
                Ok(
                    db.query_row("SELECT status FROM memory_items WHERE id=?1", [id], |r| {
                        r.get(0)
                    })?,
                )
            })
            .unwrap()
    }

    fn lesson(&self) -> Value {
        json!({
            "repo_cwd": self.repo,
            "source_event_key": "stage-2/lesson-1",
            "source_run_id": "r1",
            "author_session_id": "worker-1",
            "scope": "project",
            "kind": "pitfall",
            "category": "engineering",
            "topic_key": "wal checkpoint",
            "title": "WAL checkpoint",
            "content": "Close readers before a checkpoint in src/db.rs",
            "evidence_refs": ["run:r1/check:2"],
        })
    }

    /// An accepted `review_only` Run that approved `digest`; returns its session.
    fn review_run(&self, id: &str, digest: &str) -> String {
        let session = format!("session-{id}");
        let report = format!("None found\nLESSON-DIGEST: {digest}\n\nVERDICT: APPROVE");
        let (id, repo, worker) = (id.to_owned(), self.repo.clone(), session.clone());
        self.hub
            .store
            .write(move |db| {
                db.execute(
                    "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                     VALUES(?1,?1,'worker',?2,'api','m1','now')",
                    [&worker, &repo],
                )?;
                insert_run(db, &repo, &worker, &id, true, &report)
            })
            .unwrap();
        session
    }

    fn sql(&self, statement: &'static str) {
        self.hub
            .store
            .write(move |db| Ok(db.execute_batch(statement)?))
            .unwrap();
    }

    /// The user's memory route, which the page calls.
    async fn curate(&self, body: Value) -> (StatusCode, Value) {
        self.call(Some(OWNER), "/api/sessions/hub/memory", &body)
            .await
    }

    /// A correction the user drafted, with the digest they were shown.
    async fn draft(&self, content: &str) -> (String, String) {
        let message = self
            .hub
            .store
            .hub_enqueue("hub", content, content)
            .unwrap()
            .id;
        let (status, item) = self
            .curate(json!({
                "action": "draft", "message_id": message, "kind": "constraint",
                "title": "Merge", "content": content,
            }))
            .await;
        assert_eq!(status, StatusCode::OK, "{item}");
        let text = |key: &str| item[key].as_str().unwrap().to_owned();
        (text("id"), text("content_digest"))
    }

    fn brief(&self, role: &str) -> Value {
        json!({
            "repo_cwd": self.repo,
            "role": role,
            "task_id": "T1",
            "targets": {"paths": ["src/db.rs"], "modules": [], "symbols": [], "keywords": []},
        })
    }
}

/// A finished Run of the Hub with the receipt the host stores for `submit_result`.
fn insert_run(
    db: &Connection,
    repo: &str,
    worker: &str,
    id: &str,
    review_only: bool,
    report: &str,
) -> polyclave_store::Result<()> {
    let hub = "hub";
    db.execute(
        "INSERT OR IGNORE INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
         VALUES(?1,?2,?3,'Fixture','{}','explicit_user','active','now','now')",
        params![format!("ticket-{hub}"), hub, repo],
    )?;
    db.execute(
        "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,
           instructions,mirror_remote,base_branch,base_sha,review_only,status,current_attempt,
           result_source,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?1,?5,'claude','','','main','base',?6,'done',1,'agent','now','now')",
        params![id, format!("ticket-{hub}"), hub, worker, repo, review_only],
    )?;
    db.execute(
        "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
         VALUES(?1,1,?1,'','completed','now')",
        [id],
    )?;
    let attempt = db.last_insert_rowid();
    db.execute(
        "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
         VALUES(?1,?2,?3,'start','completed','authorized','host','boot',?2,'now')",
        params![worker, id, attempt],
    )?;
    db.execute(
        "INSERT INTO results(run_id,attempt_id,turn_id,accepted,payload_json,created_at)
         VALUES(?1,?2,?3,1,?4,'now')",
        params![
            id,
            attempt,
            db.last_insert_rowid(),
            json!({"report": report}).to_string()
        ],
    )?;
    db.execute(
        "UPDATE runs SET accepted_attempt_id=?2 WHERE id=?1",
        params![id, attempt],
    )?;
    Ok(())
}

fn with(body: &Value, pointer: &str, value: Value) -> Value {
    let mut body = body.clone();
    *body.pointer_mut(pointer).expect(pointer) = value;
    body
}

fn review_plan() -> Value {
    let checklist: Vec<_> = [
        "design_conformance",
        "functional_completeness",
        "cross_task_integration",
        "real_path_verification",
        "exception_and_recovery",
        "code_health",
        "delivery_consistency",
    ]
    .iter()
    .map(|dimension| {
        json!({
            "id": format!("item-{dimension}"),
            "dimension": dimension,
            "requirement": format!("Check {dimension}"),
            "mandatory": true,
            "required_evidence": "host_check",
        })
    })
    .collect();
    json!({
        "hub": {"model": "hub-flagship", "session_id": "hub-session"},
        "requested_model": "other-flagship",
        "roster": [
            {"model": "other-flagship", "flagship": true, "availability": "available"},
            {"model": "spent-flagship", "flagship": true, "availability": "exhausted"},
        ],
        "participation": [
            {"role": "worker", "model": "other-flagship", "session_id": "worker-session"},
        ],
        "material": {
            "stage_id": "stage-2",
            "goals": [{"id": "G1", "text": "Wire the engines", "approval_refs": ["decision-1"]}],
            "checklist": checklist,
            "start_sha": sha("a"),
            "end_sha": sha("b"),
            "tickets": [{"ticket_id": "T1", "head_sha": sha("c"), "combined_sha": sha("b")}],
            "evidence": [],
        },
    })
}

fn guard() -> DispatchGuard {
    DispatchGuard::new(
        StageAuthorization::new("stage-2", ["T1".to_owned()], 4).unwrap(),
        BudgetLimits::for_planned_tasks(1),
    )
}

fn admit(guard: &DispatchGuard) -> Value {
    json!({
        "guard": guard,
        "dispatch": {
            "stage_id": "stage-2",
            "auth_epoch": 4,
            "run_id": "r1",
            "attempt_no": 1,
            "bucket": "worker",
            "role": "worker",
            "ticket_id": "T1",
            "vendor": "claude",
            "model": "worker-model",
            "rework_round": 0,
        },
    })
}

fn report() -> Value {
    json!({"input": {
        "stage": {
            "stage_id": "stage-2",
            "start_sha": sha("a"),
            "end_sha": sha("b"),
            "branch_or_main": "main",
            "status": "awaiting_user",
        },
        "tickets": [{
            "ticket_id": "T1", "sequence": 1, "title": "Wire the engines", "kind": "feature",
            "evidence": "real", "delivered_sha": sha("b"), "commits": [sha("c")],
        }, {
            "ticket_id": "T2", "sequence": 2, "title": "Claimed only", "kind": "feature",
            "evidence": "real", "delivered_sha": null, "commits": [],
        }],
        "runs": [],
        "required_tests": [],
        "tests": [],
        "required_ci_platforms": ["windows"],
        "ci_jobs": [],
        "reviews": [],
        "retrospective": null,
        "obligations": [],
        "health_candidates": [],
        "prior_cleanup_commits": [],
    }})
}

fn workflow() -> Value {
    json!({
        "requested": "direct_fix",
        "touched_paths": ["README.md"],
        "estimated_changed_lines": 5,
    })
}

fn notepad() -> Value {
    json!({
        "project_brief": "Polyclave",
        "notepad": {
            "revision": 3,
            "entries": [
                {"kind": "confirmed_decision", "id": "D1", "text": "Stop at the endpoint", "source": "msg-1"},
                {"kind": "open_question", "id": "Q1", "text": "Which platform first?"},
                {"kind": "progress_note", "id": "N1", "text": "x".repeat(2000)},
            ],
            "compacted_count": 0,
            "dropped_note_ids": [],
            "applied_event_ids": ["e1"],
        },
        "max_bytes": 600,
        "events": [
            {"cursor": 3, "event_id": "e3", "ticket_id": "T1", "topic": "run", "summary": "third"},
            {"cursor": 1, "event_id": "e1", "ticket_id": "T1", "topic": "run", "summary": "first"},
            {"cursor": 2, "event_id": "e2", "ticket_id": null, "topic": "gate", "summary": "second"},
        ],
        "wake_events": [
            {"event_id": "w1", "ticket_id": "T1", "cursor": 1, "topic": "run", "urgency": "normal"},
            {"event_id": "w2", "ticket_id": "T1", "cursor": 2, "topic": "gate", "urgency": "normal"},
            {"event_id": "w3", "ticket_id": "T1", "cursor": 3, "topic": "run", "urgency": "p0"},
        ],
    })
}

fn acceptance() -> Value {
    let env = json!({"kind": "isolated_env", "id": "vm-1"});
    json!({
        "session_id": "acceptance-1",
        "plan": {
            "candidate_sha": sha("b"),
            "decision_id": "D34",
            "decision_version": 2,
            "environment": {"isolated_env": "vm-1", "real_desktop": "desk-1"},
            "required_devices": ["screen"],
        },
        "decision": {
            "decision_id": "D34",
            "version": 2,
            "criteria": [{"id": "C1", "required": true}, {"id": "C2", "required": false}],
        },
        "current_candidate_sha": sha("b"),
        "available_environments": [
            {"environment": env, "devices": ["screen"]},
            {"environment": {"kind": "real_desktop", "id": "desk-1"}, "devices": ["screen"]},
        ],
        "observations": [{
            "criterion_id": "C1",
            "kind": "real_interactive",
            "observed_candidate_sha": sha("b"),
            "result": "passed",
            "evidence_ref": "recording-1",
        }],
        "outbox": {"last_sequence": 0, "entries": []},
    })
}

#[tokio::test]
async fn stage2_routes_need_the_owner_and_refuse_unknown_fields() {
    let fix = Fixture::new().await;
    let legacy = fix.device(None);
    let reader = fix.device(Some(DeviceAccess::ReadOnly {
        project_ids: vec!["hub".into()],
    }));
    let owner = fix.device(Some(DeviceAccess::Owner));
    let routes = [
        (RETRO, fix.lesson()),
        (REVIEW, review_plan()),
        (BUDGET, admit(&guard())),
        (BRIEF, fix.brief("worker")),
        (REPORT, report()),
        (WORKFLOW, workflow()),
        (NOTEPAD, notepad()),
        (ACCEPT, acceptance()),
    ];
    for (path, good) in &routes {
        let mut unknown = good.clone();
        unknown["surprise"] = json!(true);
        for (token, expected) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some("wrong"), StatusCode::UNAUTHORIZED),
            (Some(reader.as_str()), StatusCode::FORBIDDEN),
            (Some(legacy.as_str()), StatusCode::FORBIDDEN),
        ] {
            // The body must make no difference to a caller without the right.
            for body in [good, &unknown] {
                let (status, reply) = fix.call(token, path, body).await;
                assert_eq!(status, expected, "{path} {token:?}: {reply}");
            }
        }
        for body in [&unknown, &json!("text")] {
            fix.refused(path, body, StatusCode::BAD_REQUEST, "invalid_request")
                .await;
        }
        assert_eq!(fix.memory_rows(), 0, "{path}");
    }
    // The same bodies pass for a paired owner, so only the caller was refused.
    for (path, good) in &routes {
        let (status, reply) = fix.call(Some(&owner), path, good).await;
        assert_eq!(status, StatusCode::OK, "{path}: {reply}");
    }
    assert_eq!(fix.memory_rows(), 1);
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_retrospective_promotes_a_signed_lesson_and_refuses_contradictions() {
    let fix = Fixture::new().await;
    let lesson = fix.lesson();
    let filed = fix.ok(RETRO, &lesson).await;
    assert_eq!(filed["intake"], "created");
    assert_eq!(filed["outcome"], "needs_review");
    let id = filed["item"]["id"].as_str().unwrap().to_owned();
    assert_eq!(fix.memory_status(&id), "candidate");

    // F3: naming a session proves nothing, whatever its role. Only a stored
    // review by another session promotes the lesson, for exactly this text.
    let digest = filed["content_digest"].as_str().unwrap();
    let other = fix.review_run("review-other", &"0".repeat(64));
    let reviewer = fix.review_run("review-1", digest);
    let mut signed = lesson.clone();
    for (reviewer, digest, outcome) in [
        ("worker-1", &filed["content_digest"], "needs_review"),
        ("manager-1", &json!("0".repeat(64)), "needs_review"),
        ("manager-1", &filed["content_digest"], "needs_review"),
        ("hub", &filed["content_digest"], "needs_review"),
        (&other, &filed["content_digest"], "needs_review"),
        (&reviewer, &json!("0".repeat(64)), "needs_review"),
        (&reviewer, &filed["content_digest"], "promoted"),
        (&reviewer, &filed["content_digest"], "already_decided"),
    ] {
        assert_eq!(
            fix.memory_status(&id) == "verified",
            outcome == "already_decided",
            "before {reviewer}"
        );
        signed["review"] = json!({"reviewer_session_id": reviewer, "content_digest": digest});
        let reply = fix.ok(RETRO, &signed).await;
        assert_eq!(reply["intake"], "replayed");
        assert_eq!(reply["outcome"], outcome, "{reviewer}");
        assert_eq!(reply["item"]["id"], id.as_str());
    }
    assert_eq!(fix.memory_status(&id), "verified");
    assert_eq!(fix.memory_rows(), 1);

    // The promoted lesson reaches the next Worker through the other route.
    let brief = fix.ok(BRIEF, &fix.brief("worker")).await;
    assert!(brief["text"].as_str().unwrap().contains(&id), "{brief}");

    // The same event with other content is refused and writes nothing.
    let changed = with(&lesson, "/content", json!("Keep readers open"));
    fix.refused(RETRO, &changed, StatusCode::CONFLICT, "conflict")
        .await;
    assert_eq!(fix.memory_rows(), 1);

    // A contradicting lesson is kept as a candidate and names its rival.
    let rival = with(&changed, "/source_event_key", json!("stage-2/lesson-2"));
    let reply = fix
        .refused(RETRO, &rival, StatusCode::CONFLICT, "memory_conflict")
        .await;
    assert_eq!(reply["outcome"], "conflict");
    assert_eq!(reply["conflicts_with"], id.as_str());
    assert_eq!(
        fix.memory_status(reply["item"]["id"].as_str().unwrap()),
        "candidate"
    );
    assert_eq!(fix.memory_status(&id), "verified");

    // Permission changes always wait for the user.
    let mut permission = with(&lesson, "/source_event_key", json!("stage-2/lesson-3"));
    permission["category"] = json!("permission");
    permission["topic_key"] = json!("worker network");
    permission["title"] = json!("Worker network");
    let reply = fix.ok(RETRO, &permission).await;
    assert_eq!(reply["outcome"], "awaiting_user");

    for (pointer, value, status, code) in [
        (
            "/repo_cwd",
            json!("repo"),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            "/title",
            json!(" "),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            "/author_session_id",
            json!("nobody"),
            StatusCode::NOT_FOUND,
            "not_found",
        ),
    ] {
        fix.refused(RETRO, &with(&lesson, pointer, value), status, code)
            .await;
    }
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_review_plan_schedules_only_what_the_milestone_left_open() {
    let fix = Fixture::new().await;
    let good = review_plan();
    let plan = fix.ok(REVIEW, &good).await;
    assert_eq!(plan["seat"]["model"], "other-flagship");
    assert_eq!(plan["seat"]["same_model_limitation_warning"], false);
    assert_eq!(
        plan["seat"]["prior_participation"][0]["session_id"],
        "worker-session"
    );
    assert_eq!(plan["blind_initial"]["required"], true);
    assert_eq!(
        plan["blind_initial"]["checklist"],
        good["material"]["checklist"]
    );

    // One item has an independent milestone verdict, one was discussed first.
    let checklist = good["material"]["checklist"].as_array().unwrap();
    let verdict = json!({
        "opinion": "pass",
        "rationale": "Read the router",
        "citations": [{"kind": "source", "path": "src/lib.rs", "line": 1}],
    });
    let review = |item: &Value, blind: Value| {
        json!({
            "item": item, "manager": "M1", "model": "manager-model",
            "blind_initial": blind, "revisions": [],
        })
    };
    let mut milestone = good.clone();
    milestone["milestone"] = json!({
        "stage_id": "stage-2",
        "start_sha": sha("a"),
        "end_sha": sha("b"),
        "reviews": [review(&checklist[0], verdict), review(&checklist[1], Value::Null)],
        "findings": [],
    });
    let plan = fix.ok(REVIEW, &milestone).await;
    assert_eq!(
        plan["blind_initial"]["checklist"].as_array().unwrap()[..],
        checklist[1..]
    );
    let covered = plan["milestone"]["covered_reviews"].as_array().unwrap();
    assert_eq!(covered.len(), 1);
    assert_eq!(covered[0]["item_id"], checklist[0]["id"]);
    assert_eq!(plan["milestone"]["scope_mismatch"], false);

    // A milestone of another commit covers nothing.
    let other = with(&milestone, "/milestone/end_sha", json!(sha("d")));
    let plan = fix.ok(REVIEW, &other).await;
    assert_eq!(plan["milestone"]["scope_mismatch"], true);
    assert_eq!(
        plan["blind_initial"]["checklist"],
        good["material"]["checklist"]
    );

    for model in ["spent-flagship", "unlisted"] {
        let body = with(&good, "/requested_model", json!(model));
        fix.refused(REVIEW, &body, StatusCode::CONFLICT, "model_unavailable")
            .await;
    }
    // The Hub's own model is refused while another flagship could review.
    let own = with(&good, "/hub/model", json!("spent-flagship"));
    let mut own = with(&own, "/roster/1/availability", json!("available"));
    own["requested_model"] = json!("spent-flagship");
    fix.refused(REVIEW, &own, StatusCode::CONFLICT, "conflict")
        .await;
    for (pointer, value) in [
        ("/requested_model", json!(" ")),
        ("/material/end_sha", json!("bbbb")),
        ("/material/goals", json!([])),
    ] {
        let body = with(&good, pointer, value);
        fix.refused(REVIEW, &body, StatusCode::BAD_REQUEST, "invalid_request")
            .await;
    }
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_budget_admits_once_and_stops_at_the_endpoint() {
    let fix = Fixture::new().await;
    let good = admit(&guard());
    let first = fix.ok(BUDGET, &good).await;
    assert_eq!(first["admission"], "admitted");
    assert_eq!(first["pause_state"], "running");
    let entry = &first["guard"]["ledger"]["dispatches"][0];
    assert_eq!(entry["request"], good["dispatch"]);
    assert_eq!(entry["state"]["state"], "reserved");

    // The returned guard is a valid input: a retry is charged once.
    let saved = with(&good, "/guard", first["guard"].clone());
    let replay = fix.ok(BUDGET, &saved).await;
    assert_eq!(replay["admission"], "replayed");
    assert_eq!(replay["guard"], first["guard"]);

    // One planned task allows two Worker Runs.
    let second = fix
        .ok(BUDGET, &with(&saved, "/dispatch/run_id", json!("r2")))
        .await;
    let spent = with(&saved, "/guard", second["guard"].clone());
    let spent = with(&spent, "/dispatch/run_id", json!("r3"));
    fix.refused(BUDGET, &spent, StatusCode::CONFLICT, "budget_exhausted")
        .await;

    let mut endpoint = guard();
    endpoint.reach_stage_endpoint("stage-2", 4).unwrap();
    let mut paused = guard();
    paused.pause_for_user_decision("P0 finding").unwrap();
    let mut revoked = guard();
    revoked.revoke("handover");
    for (guard, code) in [
        (endpoint, "stage_endpoint_reached"),
        (paused, "paused"),
        (revoked, "revoked"),
    ] {
        fix.refused(BUDGET, &admit(&guard), StatusCode::CONFLICT, code)
            .await;
    }
    for (pointer, value, status, code) in [
        (
            "/dispatch/auth_epoch",
            json!(3),
            StatusCode::CONFLICT,
            "stale_epoch",
        ),
        (
            "/dispatch/ticket_id",
            json!("T9"),
            StatusCode::CONFLICT,
            "conflict",
        ),
        (
            "/dispatch/vendor",
            json!(""),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            "/guard/ledger/stage_id",
            json!("stage-1"),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
    ] {
        fix.refused(BUDGET, &with(&good, pointer, value), status, code)
            .await;
    }
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_memory_brief_reads_the_ledger_and_keeps_the_reviewer_blind() {
    let fix = Fixture::new().await;
    fix.memory(
        "m-rule",
        &fix.repo,
        "constraint",
        "Ledger rule",
        "Never delete rows in src/db.rs",
        json!([]),
    );
    fix.memory(
        "m-claim",
        &fix.repo,
        "pitfall",
        "Worker note",
        "The src/db.rs change is correct",
        json!(["self_claim"]),
    );
    fix.memory(
        "m-verdict",
        &fix.repo,
        "pitfall",
        "Earlier round",
        "The src/db.rs change was accepted",
        json!(["review_verdict"]),
    );
    fix.memory(
        "m-other",
        "/elsewhere",
        "constraint",
        "Foreign rule",
        "Rewrite src/db.rs",
        json!([]),
    );
    let status_of = |brief: &Value, id: &str| -> Vec<String> {
        brief["exposures"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["memory_id"] == id)
            .map(|e| e["status"].as_str().unwrap().to_owned())
            .collect()
    };

    let worker = fix.ok(BRIEF, &fix.brief("worker")).await;
    let text = worker["text"].as_str().unwrap();
    for id in ["m-rule", "m-claim", "m-verdict"] {
        assert!(text.contains(id), "{id}: {text}");
        assert!(
            status_of(&worker, id).contains(&"delivered".to_owned()),
            "{id}: {worker}"
        );
    }
    assert_eq!(worker["exclusions"], json!([]));

    let reviewer = fix.ok(BRIEF, &fix.brief("reviewer")).await;
    let text = reviewer["text"].as_str().unwrap();
    assert!(text.contains("Never delete rows"), "{text}");
    for hidden in ["m-claim", "m-verdict", "is correct", "was accepted"] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
    let mut excluded: Vec<_> = reviewer["exclusions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["memory_id"].as_str().unwrap(),
                e["reason"].as_str().unwrap(),
            )
        })
        .collect();
    excluded.sort_unstable();
    assert_eq!(
        excluded,
        [
            ("m-claim", "worker_self_claim"),
            ("m-verdict", "prior_review_outcome")
        ]
    );
    assert_eq!(
        status_of(&reviewer, "m-claim"),
        ["excluded_by_blind_policy"]
    );
    for brief in [&worker, &reviewer] {
        assert!(!brief.to_string().contains("m-other"), "{brief}");
    }

    // An unknown project is an error, not a project without conventions.
    let unknown = with(&fix.brief("worker"), "/repo_cwd", json!(fix._dir.path()));
    fix.refused(BRIEF, &unknown, StatusCode::NOT_FOUND, "not_found")
        .await;
    let mut small = fix.brief("worker");
    small["byte_budget"] = json!(10);
    let mut contracts = fix.brief("worker");
    contracts["authorized_contracts"] =
        json!([{"repo_cwd": "/elsewhere", "memory_id": "m-other", "version": null}]);
    for body in [
        small,
        contracts,
        with(&fix.brief("worker"), "/task_id", json!(" ")),
        with(&fix.brief("worker"), "/repo_cwd", json!("repo")),
    ] {
        fix.refused(BRIEF, &body, StatusCode::BAD_REQUEST, "invalid_request")
            .await;
    }
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_report_returns_the_facts_and_their_markdown() {
    let fix = Fixture::new().await;
    let good = report();
    let reply = fix.ok(REPORT, &good).await;
    let facts = &reply["report"];
    assert_eq!(facts["stage"], good["input"]["stage"]);
    assert_eq!(facts["tickets"]["real"][0]["ticket_id"], "T1");
    // A claim without a delivered commit is not reported as real.
    assert_eq!(facts["tickets"]["unverified"][0]["ticket_id"], "T2");
    let gaps = facts["evidence_gaps"].as_array().unwrap();
    for gap in [
        json!({"gap": "missing_ci", "platform": "windows"}),
        json!({"gap": "real_claim_without_delivery", "ticket_id": "T2"}),
        json!({"gap": "stage_review_missing"}),
    ] {
        assert!(gaps.contains(&gap), "{gap}: {gaps:?}");
    }
    let markdown = reply["markdown"].as_str().unwrap();
    assert!(
        markdown.starts_with("## Stage report: stage-2\n"),
        "{markdown}"
    );
    assert!(markdown.contains("Claimed only"), "{markdown}");

    for (pointer, value) in [
        ("/input/stage/end_sha", json!("bbbb")),
        ("/input/stage/stage_id", json!("")),
        ("/input/prior_cleanup_commits", json!(["short"])),
    ] {
        let body = with(&good, pointer, value);
        fix.refused(REPORT, &body, StatusCode::CONFLICT, "conflict")
            .await;
    }
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_workflow_upgrades_a_risky_direct_fix_and_keeps_every_gate() {
    let fix = Fixture::new().await;
    let gates = json!([
        "independent_review",
        "host_gate",
        "privacy_scan",
        "exact_head_ci"
    ]);
    let small = fix.ok(WORKFLOW, &workflow()).await;
    assert_eq!(small["selection"]["workflow"], "direct_fix");
    assert_eq!(small["selection"]["upgraded_from"], Value::Null);
    assert_eq!(small["mandatory_gates"], gates);

    let mut risky = workflow();
    risky["touched_paths"] = json!(["bins/polyclaved/src/auth.rs"]);
    risky["waive_gates"] = json!(["independent_review"]);
    let risky = fix.ok(WORKFLOW, &risky).await;
    assert_eq!(risky["selection"]["workflow"], "design_and_review");
    assert_eq!(risky["selection"]["upgraded_from"], "direct_fix");
    assert_eq!(risky["selection"]["risk"]["level"], "high");
    assert_eq!(risky["requires_design_review"], true);
    assert_eq!(risky["mandatory_gates"], gates);
    assert_eq!(
        risky["selection"]["refused_gate_waivers"],
        json!(["independent_review"])
    );
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_notepad_recovery_is_compact_repeatable_and_refuses_two_truths() {
    let fix = Fixture::new().await;
    let good = notepad();
    let reply = fix.ok(NOTEPAD, &good).await;
    assert_eq!(reply["compaction"]["within_budget"], true);
    assert_eq!(reply["compaction"]["compacted_count"], 1);
    assert_eq!(reply["notepad"]["revision"], 4);
    assert_eq!(
        reply["notepad"]["entries"][0],
        good["notepad"]["entries"][0]
    );
    let brief = &reply["brief"];
    assert_eq!(brief["notepad_revision"], 4);
    assert_eq!(brief["included_event_ids"], json!(["e2", "e3"]));
    assert_eq!(brief["already_applied_event_ids"], json!(["e1"]));
    let prompt = brief["prompt"].as_str().unwrap();
    assert!(prompt.contains("Stop at the endpoint"), "{prompt}");
    assert!(prompt.contains("Which platform first?"), "{prompt}");
    assert!(!prompt.contains(&"x".repeat(200)), "{prompt}");
    assert_eq!(reply["wakes"]["immediate"][0]["event_ids"], json!(["w3"]));
    let merged = reply["wakes"]["coalesced"].as_array().unwrap();
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0]["event_ids"], json!(["w1", "w2"]));
    assert_eq!(merged[0]["cursor"], 2);

    // Event order does not matter, and the reply can be sent back.
    let mut shuffled = good.clone();
    shuffled["events"].as_array_mut().unwrap().reverse();
    assert_eq!(fix.ok(NOTEPAD, &shuffled).await["brief"], *brief);
    let again = with(&good, "/notepad", reply["notepad"].clone());
    let again = fix.ok(NOTEPAD, &again).await;
    assert_eq!(again["brief"], *brief);
    assert_eq!(again["compaction"]["compacted_count"], 0);

    // Protected entries stay, even over budget.
    let tight = fix.ok(NOTEPAD, &with(&good, "/max_bytes", json!(1))).await;
    assert_eq!(tight["compaction"]["within_budget"], false);
    assert_eq!(tight["notepad"]["entries"].as_array().unwrap().len(), 2);

    for second in [
        json!({"kind": "confirmed_decision", "id": "D1", "text": "Go on", "source": "msg-2"}),
        good["notepad"]["entries"][0].clone(),
    ] {
        let mut twice = good.clone();
        twice["notepad"]["entries"]
            .as_array_mut()
            .unwrap()
            .push(second);
        fix.refused(NOTEPAD, &twice, StatusCode::CONFLICT, "conflict")
            .await;
    }
    fix.hub.close().await;
}

#[tokio::test]
async fn stage2_acceptance_needs_current_real_evidence_from_a_ready_environment() {
    let fix = Fixture::new().await;
    let good = acceptance();
    let reply = fix.ok(ACCEPT, &good).await;
    let verification = &reply["verification"];
    assert_eq!(verification["satisfied"], true);
    assert_eq!(verification["coverage"][1]["status"], "missing");
    assert_eq!(
        verification["mandatory_gates"],
        json!(["independent_review", "ci"])
    );
    assert_eq!(reply["environment"]["kind"], "isolated_env");
    assert_eq!(reply["revocation"]["reason"], "completed");
    assert_eq!(reply["revocation"]["revoked_grant_ids"], json!([]));
    assert_eq!(reply["pending_notifications"][0]["sequence"], 1);

    // Verifying again queues nothing new.
    let again = with(&good, "/outbox", reply["outbox"].clone());
    let again = fix.ok(ACCEPT, &again).await;
    assert_eq!(again["outbox"], reply["outbox"]);
    let silent = fix.ok(ACCEPT, &with(&good, "/outbox", Value::Null)).await;
    assert_eq!(silent["outbox"], Value::Null);

    // The ready real desktop does not replace the configured environment.
    let desktop = good["available_environments"][1].clone();
    let no_device = with(&good, "/available_environments/0/devices", json!([]));
    for body in [
        with(&good, "/available_environments", json!([desktop])),
        no_device,
    ] {
        fix.refused(
            ACCEPT,
            &body,
            StatusCode::CONFLICT,
            "environment_unavailable",
        )
        .await;
    }

    let synthetic = with(&good, "/observations/0/kind", json!("synthetic_fixture"));
    let reply = fix
        .refused(
            ACCEPT,
            &synthetic,
            StatusCode::CONFLICT,
            "synthetic_only_evidence",
        )
        .await;
    assert_eq!(reply["verification"]["satisfied"], false);
    assert_eq!(
        reply["verification"]["coverage"][0]["status"],
        "synthetic_only"
    );
    assert!(reply.get("outbox").is_none(), "{reply}");

    for (pointer, value, status, code) in [
        (
            "/observations",
            json!([]),
            StatusCode::CONFLICT,
            "acceptance_unsatisfied",
        ),
        (
            "/observations/0/result",
            json!("failed"),
            StatusCode::CONFLICT,
            "acceptance_unsatisfied",
        ),
        (
            "/observations/0/criterion_id",
            json!("C9"),
            StatusCode::CONFLICT,
            "conflict",
        ),
        (
            "/observations/0/observed_candidate_sha",
            json!(sha("a")),
            StatusCode::CONFLICT,
            "stale_candidate",
        ),
        (
            "/current_candidate_sha",
            json!(sha("a")),
            StatusCode::CONFLICT,
            "stale_candidate",
        ),
        (
            "/decision/version",
            json!(3),
            StatusCode::CONFLICT,
            "stale_decision",
        ),
        (
            "/decision/decision_id",
            json!("D35"),
            StatusCode::CONFLICT,
            "stale_decision",
        ),
        (
            "/observations/0/evidence_ref",
            json!(""),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
        (
            "/outbox/entries",
            json!([{}]),
            StatusCode::BAD_REQUEST,
            "invalid_request",
        ),
    ] {
        fix.refused(ACCEPT, &with(&good, pointer, value), status, code)
            .await;
    }
    fix.hub.close().await;
}

/// F10: a confirmation holds only for the versions the user was shown.
#[tokio::test]
async fn user_confirmation_is_bound_to_the_shown_versions() {
    let fix = Fixture::new().await;
    let commit =
        |id: &str, digest: &str| json!({"action": "commit", "id": id, "content_digest": digest});
    let (old, old_digest) = fix.draft("Ask the user").await;
    // No route edits a text in place. By hand, the embedding trigger nests a
    // second full-text update that SQLite can refuse, so it is dropped here.
    fix.sql(
        "DROP TRIGGER memory_items_invalidate_emb;
         UPDATE memory_items SET content='Ask nobody'",
    );
    let (status, reply) = fix.curate(commit(&old, &old_digest)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{reply}");
    assert_eq!(reply["code"], "conflict");
    assert_eq!(fix.memory_status(&old), "candidate");
    fix.sql("UPDATE memory_items SET content='Ask the user'");
    let (status, reply) = fix.curate(commit(&old, &old_digest)).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(reply["status"], "verified");

    // The list shows the digest of the active rule that a new one replaces.
    let request = Request::get("/api/sessions/hub/memory")
        .header("host", "127.0.0.1:4310")
        .header("authorization", format!("Bearer {OWNER}"))
        .body(Body::empty())
        .unwrap();
    let response = fix.app.clone().oneshot(request).await.unwrap();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let list: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(list[0]["id"], old.as_str());
    let target = list[0]["content_digest"].as_str().unwrap().to_owned();

    let (new, digest) = fix.draft("Ask the lead").await;
    let replace = |digest: Value, target: Value| {
        json!({
            "action": "supersede", "id": new, "prior": old,
            "content_digest": digest, "target_digest": target,
        })
    };
    let wrong = "0".repeat(64);
    for (body, expected) in [
        (replace(json!(wrong), json!(target)), StatusCode::CONFLICT),
        (replace(json!(digest), json!(wrong)), StatusCode::CONFLICT),
        (replace(json!(digest), Value::Null), StatusCode::BAD_REQUEST),
        (replace(Value::Null, json!(target)), StatusCode::BAD_REQUEST),
    ] {
        let (status, reply) = fix.curate(body).await;
        assert_eq!(status, expected, "{reply}");
        assert_eq!(fix.memory_status(&new), "candidate");
        assert_eq!(fix.memory_status(&old), "verified");
    }
    let (status, reply) = fix.curate(replace(json!(digest), json!(target))).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(fix.memory_status(&new), "verified");
    assert_eq!(fix.memory_status(&old), "superseded");

    // A client that sends no digest still works as before.
    let (plain, _) = fix.draft("Ask the user again").await;
    let (status, reply) = fix
        .curate(json!({"action": "supersede", "id": plain, "prior": new}))
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    fix.hub.close().await;
}
