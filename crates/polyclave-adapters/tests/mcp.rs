use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use polyclave_adapters::mcp::{AttemptScope, HostTools, Mcp};
use polyclave_store::{Error, Store};
use serde_json::{json, Value};
use std::sync::{Arc, Barrier};
use tower::ServiceExt;

const WORKER: &str = "fixture-active";
const CONSULT: &str = "fixture-consult";
struct TestHost {
    gate: Option<Arc<Barrier>>,
}
impl HostTools for TestHost {
    fn verified_tip(&self, attempt: &AttemptScope, sha: &str) -> Result<bool, Error> {
        assert_eq!(attempt.branch, "agent/run/a1");
        assert_eq!(attempt.mirror, "host-mirror");
        if let Some(gate) = &self.gate {
            gate.wait();
            gate.wait();
        }
        if sha == "b".repeat(40) {
            return Err(Error::Closed);
        }
        Ok(sha == "a".repeat(40))
    }
    fn consult_read_only(&self, attempt: &AttemptScope, q: &str) -> Result<String, Error> {
        Ok(format!("{}: {q}", attempt.run))
    }
}

fn fixture(gate: Option<Arc<Barrier>>) -> (tempfile::TempDir, Store, Router) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("temp.sqlite")).unwrap();
    store.write(|db|{
        db.execute_batch("
            INSERT INTO provider_profiles(id,display_name,kind,models_json,created_at)
                VALUES('p','Test','codex_cli','[]','now');
            INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                VALUES('s','Hub','hub','repo','p','test','now'), ('w','Worker','worker','repo','p','test','now');
            INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,status,created_at,updated_at)
                VALUES('t','s','repo','Test','{}','explicit_user','active','now','now');
            INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                VALUES('run','t','s','w','request','repo','codex','test','host-mirror','main','base','running',1,'now','now');
            INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
                VALUES('run',1,'agent/run/a1','worktree','running','now');
            INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                VALUES(1,'w','run',1,'start','running','authorized','host','boot','fixture-active','now'),
                      (2,'w','run',1,'worker_chat','completed','authorized','host','boot','fixture-ended','now'),
                      (3,'s',NULL,NULL,'hub','running','prepared','host','boot','fixture-prepared','now'),
                      (4,'s',NULL,NULL,'hub','completed','authorized','other','boot','fixture-other','now');
            INSERT INTO turns(id,session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                VALUES(5,'w','run',1,1,'consult','running','authorized','host','boot','fixture-consult','now');
        ")?;
        Ok(())
    }).unwrap();
    let app = Mcp::new(store.clone(), "host", Arc::new(TestHost { gate })).router();
    (dir, store, app)
}

async fn rpc(app: Router, token: &str, method: &str, args: Value) -> (StatusCode, Value) {
    let request = Request::post("/mcp")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            json!({"jsonrpc":"2.0","id":1,"method":method,"params":args}).to_string(),
        ))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    (
        response.status(),
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap())
            .unwrap_or(Value::Null),
    )
}
async fn call(app: Router, token: &str, name: &str, args: Value) -> (StatusCode, Value) {
    rpc(
        app,
        token,
        "tools/call",
        json!({"name":name,"arguments":args}),
    )
    .await
}
fn submit(sha: &str) -> Value {
    json!({"run_id":"run","branch":"agent/run/a1","sha":sha.repeat(40)})
}

fn accepted(store: &Store) -> i64 {
    store
        .read(|db| {
            Ok(
                db.query_row("SELECT count(*) FROM results WHERE accepted=1", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap()
}

#[tokio::test]
async fn blocked_report_validates_reason_and_allows_only_one_per_turn() {
    let (_dir, store, app) = fixture(None);
    for reason in [" ".to_string(), "x".repeat(4001)] {
        let (_, body) = call(
            app.clone(),
            WORKER,
            "report_blocked",
            json!({"reason":reason}),
        )
        .await;
        assert!(body.get("error").is_some(), "{body}");
    }
    let (_, body) = call(
        app.clone(),
        WORKER,
        "report_blocked",
        json!({"reason":"  conflict  "}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
    let (_, body) = call(app, WORKER, "report_blocked", json!({"reason":"another"})).await;
    assert_eq!(body["result"]["isError"], true);
    let reason: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT json_extract(payload_json,'$.reason') FROM results WHERE error='blocked'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(reason, "conflict");
}

#[tokio::test]
async fn blocked_reason_counts_unicode_characters() {
    let (_dir, _store, app) = fixture(None);
    let (_, body) = call(
        app.clone(),
        WORKER,
        "report_blocked",
        json!({"reason":"é".repeat(4001)}),
    )
    .await;
    assert!(body.get("error").is_some(), "{body}");
    let (_, body) = call(
        app,
        WORKER,
        "report_blocked",
        json!({"reason":"é".repeat(4000)}),
    )
    .await;
    assert_eq!(body["result"]["isError"], false);
}

#[tokio::test]
async fn blocked_report_after_accepted_result_is_rejected() {
    let (_dir, store, app) = fixture(None);
    let (_, body) = call(app.clone(), WORKER, "submit_result", submit("a")).await;
    assert_eq!(body["result"]["isError"], false);
    let (_, body) = call(app, WORKER, "report_blocked", json!({"reason":"conflict"})).await;
    assert_eq!(body["result"]["isError"], true);
    assert!(body.to_string().contains("already accepted"));
    let count: i64 = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM results WHERE error='blocked'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn submit_result_validates_and_stores_completion() {
    for value in [json!("false"), json!(0), json!([]), json!({})] {
        let (_dir, store, app) = fixture(None);
        let mut request = submit("a");
        request["complete"] = value;
        let (_, body) = call(app, WORKER, "submit_result", request).await;
        assert_eq!(body["result"]["isError"], true);
        assert_eq!(accepted(&store), 0);
    }
    let (_dir, store, app) = fixture(None);
    let mut request = submit("a");
    request["complete"] = json!(false);
    let (_, body) = call(app, WORKER, "submit_result", request).await;
    assert_eq!(body["result"]["isError"], false, "{body}");
    let payload: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT payload_json FROM results WHERE accepted=1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&payload).unwrap()["complete"],
        false
    );
    let (_dir, store, app) = fixture(None);
    let mut request = submit("a");
    request["complete"] = Value::Null;
    let (_, body) = call(app, WORKER, "submit_result", request).await;
    assert_eq!(body["result"]["isError"], false, "{body}");
    assert_eq!(accepted(&store), 1);
    let payload: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT payload_json FROM results WHERE accepted=1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(serde_json::from_str::<Value>(&payload)
        .unwrap()
        .get("complete")
        .is_none());
}

#[tokio::test]
async fn invalid_wrong_instance_prepared_and_ended_turn_tokens_are_rejected() {
    let (_dir, store, app) = fixture(None);
    store.write(|db| {
        db.execute_batch("UPDATE turns SET status='completed' WHERE id=3; UPDATE turns SET status='running' WHERE id=4;")?;
        Ok(())
    }).unwrap();
    assert_eq!(
        rpc(app.clone(), "fixture-other", "ping", json!({})).await.0,
        StatusCode::UNAUTHORIZED
    );
    store.write(|db| {
        db.execute_batch("UPDATE turns SET status='completed' WHERE id=4; UPDATE turns SET status='running' WHERE id=3;")?;
        Ok(())
    }).unwrap();
    for token in ["fixture-unknown", "fixture-prepared", "fixture-ended"] {
        assert_eq!(
            rpc(app.clone(), token, "ping", json!({})).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(rpc(app, WORKER, "ping", json!({})).await.0, StatusCode::OK);
}

#[tokio::test]
async fn idempotent_receipt_and_conflicting_sha_have_one_accepted_result() {
    let (_dir, store, app) = fixture(None);
    let req = submit("a");
    let (a, b) = tokio::join!(
        call(app.clone(), WORKER, "submit_result", req.clone()),
        call(app.clone(), WORKER, "submit_result", req)
    );
    assert_eq!(a.0, StatusCode::OK);
    assert_eq!(b.0, StatusCode::OK);
    let messages = [a, b].map(|(_, v)| {
        v["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    assert!(messages
        .iter()
        .any(|s| s == "Accepted and stored by the host."));
    assert!(messages.iter().any(|s| s == "Already accepted."));
    assert_eq!(accepted(&store), 1);
    let (_, result) = call(app, WORKER, "submit_result", submit("c")).await;
    assert_eq!(result["result"]["isError"], true);
    assert_eq!(accepted(&store), 1);
}

#[tokio::test]
async fn receipt_replay_distinguishes_notes_completion_and_delivery_without_rewriting_claims() {
    let (_dir, store, app) = fixture(None);
    let (_, invalid) = call(app.clone(), WORKER, "submit_result", submit("c")).await;
    assert_eq!(invalid["result"]["isError"], true);
    assert_eq!(accepted(&store), 0);

    let first = json!({
        "run_id":"run","branch":"agent/run/a1","sha":"a".repeat(40),
        "complete":false, "tests":"suite", "tests_status":"passed", "not_done":"docs"
    });
    let (_, ok) = call(app.clone(), WORKER, "submit_result", first.clone()).await;
    assert_eq!(ok["result"]["isError"], false);
    for (field, value, outcome, rejected) in [
        ("complete", json!(false), "duplicate", false),
        ("tests", json!("another suite"), "notes_changed", false),
        ("tests_status", json!("failed"), "notes_changed", false),
        ("not_done", json!("none"), "notes_changed", false),
        ("complete", json!(true), "completion_changed", true),
        // Omission means complete, NOT an idempotent replay of complete:false.
        ("complete", Value::Null, "completion_changed", true),
        ("sha", json!("c".repeat(40)), "different_result", true),
    ] {
        let mut next = first.clone();
        next[field] = value;
        let (_, body) = call(app.clone(), WORKER, "submit_result", next).await;
        let result = &body["result"];
        assert_eq!(result["isError"], rejected, "{body}");
        let info = &result["structuredContent"];
        assert_eq!(info["outcome"], outcome, "{body}");
        assert_eq!(info["completion_updated"], false);
        assert_eq!(info["accepted_complete"], false);
        assert!(result["content"]
            .to_string()
            .contains("Completion status was not updated"));
    }
    assert_eq!(accepted(&store), 1);
    let stored: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT payload_json FROM results WHERE accepted=1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&stored).unwrap(), first);
    assert_eq!(
        claim_rows(&store, &"a".repeat(40)),
        vec![("worker_claim".into(), "passed".into(), "suite".into())]
    );
}

#[tokio::test]
async fn racing_receipt_completion_changes_are_rechecked_in_the_writer() {
    // Both verifiers see no receipt before either can enter the writer.
    let (_dir, store, app) = fixture(Some(Arc::new(Barrier::new(2))));
    let mut partial = submit("a");
    partial["complete"] = json!(false);
    let (a, b) = tokio::join!(
        call(app.clone(), WORKER, "submit_result", partial),
        call(app, WORKER, "submit_result", submit("a"))
    );
    let results = [&a.1["result"], &b.1["result"]];
    assert_eq!(results.iter().filter(|r| r["isError"] == false).count(), 1);
    let loser = results.into_iter().find(|r| r["isError"] == true).unwrap();
    assert_eq!(loser["structuredContent"]["outcome"], "completion_changed");
    assert_eq!(loser["structuredContent"]["completion_updated"], false);
    assert_eq!(accepted(&store), 1);
    let stored_complete: bool = store
        .read(|db| {
            Ok(db.query_row(
        "SELECT COALESCE(json_extract(payload_json,'$.complete'),1) FROM results WHERE accepted=1",
        [], |r| r.get(0)
    )?)
        })
        .unwrap();
    assert_eq!(stored_complete, b.1["result"]["isError"] == false);
    assert_eq!(
        loser["structuredContent"]["accepted_complete"],
        stored_complete
    );
}

#[tokio::test]
async fn cancellation_during_host_verification_prevents_a_receipt() {
    let gate = Arc::new(Barrier::new(2));
    let (_dir, store, app) = fixture(Some(gate.clone()));
    let dispatch = tokio::spawn(call(app, WORKER, "submit_result", submit("a")));
    let s = store.clone();
    tokio::task::spawn_blocking(move || {
        gate.wait();
        let result = s.write(|db| {
            db.execute("UPDATE turns SET status='cancelled' WHERE id=1", [])?;
            Ok(())
        });
        gate.wait();
        result.unwrap();
    })
    .await
    .unwrap();
    assert_eq!(dispatch.await.unwrap().0, StatusCode::UNAUTHORIZED);
    assert_eq!(accepted(&store), 0);
}

#[tokio::test]
async fn candidate_proposal_cannot_escalate_or_be_read_as_verified() {
    let (_dir, store, app) = fixture(None);
    let p = json!({"kind":"decision","title":"candidateword","content":"candidateword"});
    let (_, proposed) = call(app.clone(), WORKER, "memory_propose", p.clone()).await;
    assert_eq!(proposed["result"]["isError"], false);
    let (_, read) = call(
        app.clone(),
        WORKER,
        "memory_search",
        json!({"query":"candidateword"}),
    )
    .await;
    assert_eq!(read["result"]["content"][0]["text"], "[]");
    let mut promotion = p;
    promotion["status"] = json!("verified");
    let (_, refused) = call(app.clone(), WORKER, "memory_propose", promotion).await;
    assert_eq!(refused["error"]["code"], -32602);
    for name in ["memory_commit", "dispatch_task"] {
        let (_, result) = call(app.clone(), WORKER, name, json!({})).await;
        assert_eq!(result["error"]["code"], -32601);
    }
    for name in ["consult", "memory_propose", "submit_result"] {
        let (_, result) = call(app.clone(), CONSULT, name, json!({})).await;
        assert_eq!(result["error"]["code"], -32601);
    }
    let (_, consulted) = call(app, WORKER, "consult", json!({"question":"what changed?"})).await;
    assert_eq!(
        consulted["result"]["content"][0]["text"],
        "run: what changed?"
    );
    let status = store
        .read(|db| {
            Ok(db.query_row("SELECT status FROM memory_items", [], |r| {
                r.get::<_, String>(0)
            })?)
        })
        .unwrap();
    assert_eq!(status, "candidate");
}

#[tokio::test]
async fn blind_review_only_has_reporting_tools_not_project_memory_or_advisors() {
    let (_dir, store, app) = fixture(None);
    store
        .write(|db| {
            db.execute(
                "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,status,created_by,created_at,updated_at)
                 VALUES('m','project','repo','decision','old judgment','priorassessment','[]','verified','user','now','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    // The same project memory is legitimately visible to an ordinary Worker.
    let (_, ordinary) = call(app.clone(), WORKER, "memory_brief", json!({})).await;
    assert!(ordinary.to_string().contains("priorassessment"));
    store
        .write(|db| {
            db.execute("UPDATE runs SET review_only=1 WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();

    for (name, args) in [
        ("memory_brief", json!({})),
        ("memory_search", json!({"query":"priorassessment"})),
        (
            "memory_propose",
            json!({"kind":"decision","title":"new","content":"new"}),
        ),
        ("consult", json!({"question":"Prior result?"})),
        ("commit_and_stage", json!({"message":"not allowed"})),
    ] {
        let (status, response) = call(app.clone(), WORKER, name, args).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(response["error"]["code"], -32601, "{name}: {response}");
    }
    let (_, listed) = rpc(app.clone(), WORKER, "tools/list", json!({})).await;
    let names: Vec<_> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["submit_result", "report_blocked", "report_progress"]
    );
    // A stale nested consult grant must not provide a second route to memory.
    let (_, nested) = rpc(app, CONSULT, "tools/list", json!({})).await;
    assert_eq!(nested["result"]["tools"], json!([]));
}

#[tokio::test]
async fn memory_brief_respects_serialized_json_byte_budget_and_search_requires_query() {
    let (_dir, store, app) = fixture(None);
    let (_, bad_search) = call(app.clone(), WORKER, "memory_search", json!({})).await;
    assert_eq!(bad_search["error"]["code"], -32602);
    store
        .write(|db| {
            for i in 0..8 {
                db.execute(
                    "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,status,created_by,created_at,updated_at)
                     VALUES(?1,'project','repo','decision',?2,?3,'[]','verified','user','now','now')",
                    rusqlite::params![format!("m{i}"), format!("Title {i}"), "x".repeat(1200)],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let (status, brief) = call(app, WORKER, "memory_brief", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let text = brief["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.len() <= 6000, "serialized json {} > 6000", text.len());
    assert!(!text.is_empty());
}

fn claim_rows(store: &Store, sha: &str) -> Vec<(String, String, String)> {
    store
        .read(move |db| {
            let mut q = db.prepare(
                "SELECT source,status,summary FROM test_results WHERE run_id='run' AND sha=?1",
            )?;
            let rows = q
                .query_map([sha], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .unwrap()
}

#[tokio::test]
async fn submit_result_records_the_workers_test_claim_for_the_submitted_sha() {
    let (_dir, store, app) = fixture(None);
    let sha = "a".repeat(40);
    let (status, body) = call(
        app.clone(),
        WORKER,
        "submit_result",
        json!({
            "run_id":"run","branch":"agent/run/a1","sha":sha,
            "tests":"cargo test: 42 passed","tests_status":"passed",
            "not_done":"Windows path tests not run"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Accepted"));
    assert_eq!(
        claim_rows(&store, &sha),
        vec![(
            "worker_claim".to_owned(),
            "passed".to_owned(),
            "cargo test: 42 passed".to_owned()
        )]
    );
    // The notes are kept with the receipt, so the card can show them verbatim.
    let payload: String = store
        .read(|db| {
            Ok(db.query_row(
                "SELECT payload_json FROM results WHERE accepted=1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(payload.contains("Windows path tests not run"), "{payload}");

    // A resend that only rewords its notes is the same receipt: the first is kept.
    let (status, body) = call(
        app,
        WORKER,
        "submit_result",
        json!({
            "run_id":"run","branch":"agent/run/a1","sha":sha,
            "tests":"cargo test: 42 passed, plus one flaky rerun","tests_status":"failed"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Already accepted"));
    assert_eq!(
        claim_rows(&store, &sha),
        vec![(
            "worker_claim".to_owned(),
            "passed".to_owned(),
            "cargo test: 42 passed".to_owned()
        )]
    );
}

#[tokio::test]
async fn submit_result_refuses_a_claim_it_cannot_understand() {
    let (_dir, store, app) = fixture(None);
    let sha = "a".repeat(40);
    for bad in [
        json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"tests":"all good","tests_status":"green"}),
        json!({"run_id":"run","branch":"agent/run/a1","sha":sha,"tests_status":"passed"}),
    ] {
        let (status, body) = call(app.clone(), WORKER, "submit_result", bad).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("Rejected: invalid test summary"),
            "{body}"
        );
    }
    assert_eq!(accepted(&store), 0);
    assert!(claim_rows(&store, &sha).is_empty());

    // A plain submission with no notes still works and records no claim.
    let (status, body) = call(
        app,
        WORKER,
        "submit_result",
        json!({"run_id":"run","branch":"agent/run/a1","sha":sha}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(accepted(&store), 1, "{body}");
    assert!(claim_rows(&store, &sha).is_empty());
}

#[tokio::test]
async fn r31_launch_material_is_scoped_and_rejected_before_worker_tool_writes() {
    use polyclave_adapters::output::{contains_secret, launch_secrets};
    let (_dir, store, app) = fixture(None);
    store
        .write(|db| {
            db.execute("UPDATE turns SET os_proc_id=42 WHERE id=1", [])?;
            Ok(())
        })
        .unwrap();
    let marker = "synthetic-launch-value";
    let material =
        launch_secrets(WORKER, &[("CLAUDE_CODE_OAUTH_TOKEN".into(), marker.into())]).unwrap();
    let guard = store
        .guard_turn_output(1, move |value| !contains_secret(value, &material))
        .unwrap();
    assert!(store.guard_turn_output(1, |_| true).is_err());
    let mut report = submit("a");
    report["report"] = json!(marker);
    for (tool, args) in [
        ("submit_result", report),
        ("report_progress", json!({"text":marker})),
        ("report_blocked", json!({"reason":marker})),
        ("commit_and_stage", json!({"message":marker})),
        (
            "memory_propose",
            json!({"kind":"decision","title":"t","content":marker}),
        ),
    ] {
        let (_, reply) = call(app.clone(), WORKER, tool, args).await;
        assert_eq!(reply["error"]["code"], -32602);
        assert!(!reply.to_string().contains(marker));
    }
    assert_eq!(accepted(&store), 0);
    let (_, ok) = call(
        app.clone(),
        WORKER,
        "report_progress",
        json!({"text":"normal step"}),
    )
    .await;
    assert_eq!(ok["result"]["isError"], false);
    assert!(store.turn_output_allowed(5, &json!(marker)).unwrap());
    drop(guard);
    // A late call while the DB has not yet recorded settlement is denied.
    let (_, late) = call(app, WORKER, "submit_result", submit("a")).await;
    assert!(late.get("error").is_some());
    assert_eq!(accepted(&store), 0);
    store
        .read(move |db| {
            for table in ["events", "change_log", "results"] {
                let sql = format!("SELECT count(*) FROM {table} WHERE instr(payload_json,?1)>0");
                assert_eq!(db.query_row(&sql, [marker], |r| r.get::<_, i64>(0))?, 0);
            }
            Ok(())
        })
        .unwrap();
}

fn effect_counts(store: &Store) -> (i64, i64, i64, i64) {
    store
        .read(|db| {
            Ok((
                db.query_row("SELECT count(*) FROM results", [], |r| r.get(0))?,
                db.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?,
                db.query_row("SELECT count(*) FROM memory_items", [], |r| r.get(0))?,
                db.query_row("SELECT count(*) FROM test_results", [], |r| r.get(0))?,
            ))
        })
        .unwrap()
}

fn tool_names(body: &Value) -> Vec<&str> {
    body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn worker_endpoint_rejects_wrong_role_missing_or_mismatched_scope_and_unknown_modes() {
    let (_dir, store, app) = fixture(None);
    store
        .write(|db| {
            db.execute_batch(
                "
                DELETE FROM turns WHERE id = 5;
                DELETE FROM turns WHERE id IN (1, 2, 3, 4);
                INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                    VALUES('m','Manager','manager','repo','p','test','now'),
                          ('w2','Worker 2','worker','repo','p','test','now'),
                          ('wh','Hub acting as worker','hub','repo2','p','test','now');
                INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,repo_cwd,vendor,instructions,
                    mirror_remote,base_branch,base_sha,status,current_attempt,created_at,updated_at)
                    VALUES('run2','t','s','w2','request2','repo','codex','test','host-mirror','main','base','running',1,'now','now'),
                          ('run-bad-role','t','s','wh','request3','repo2','codex','test','host-mirror','main','base','running',1,'now','now');
                INSERT INTO attempts(id,run_id,attempt_no,branch,worktree_path,status,created_at)
                    VALUES(2,'run2',1,'agent/run2/a1','worktree2','running','now'),
                          (3,'run',2,'agent/run/a2','worktree-a2','running','now'),
                          (4,'run-bad-role',1,'agent/run-bad-role/a1','worktree-wh','running','now');
                -- Valid parent turn row (completed) for consult cases.
                INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                    VALUES(1,'w','run',1,'start','completed','authorized','host','boot','fixture-parent','now');
                ",
            )?;
            Ok(())
        })
        .unwrap();

    let before = effect_counts(&store);
    let cases = [
        (
            "live_hub_no_run",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'s',NULL,NULL,'hub','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "live_manager_no_run",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'m',NULL,NULL,'manager','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "live_hub_forged_with_run",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'s','run',1,'hub','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "live_manager_forged_with_run",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'m','run',1,'manager','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "consult_missing_run_and_attempt",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w',NULL,NULL,1,'consult','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "consult_missing_attempt",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w','run',NULL,1,'consult','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "consult_missing_parent",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w','run',1,NULL,'consult','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "start_missing_run_and_attempt",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w',NULL,NULL,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "start_missing_attempt",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w','run',NULL,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "start_missing_run_with_attempt",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w',NULL,1,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "mismatched_run_and_attempt",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w2','run2',1,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "non_current_attempt",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w','run',3,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "wrong_session_for_run",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'s','run',1,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "worker_session_wrong_role",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'wh','run-bad-role',4,'start','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "unknown_mode",
            true,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'w','run',1,'unknown','running','authorized','host','boot','tok-case','now')",
        ),
        (
            "revoked_valid_turn",
            false,
            "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,mcp_revoked,started_at) VALUES(10,'w','run',1,'start','running','authorized','host','boot','tok-case',1,'now')",
        ),
    ];

    for (label, bypass_check, insert_sql) in cases {
        store
            .write(move |db| {
                db.execute("DELETE FROM turns WHERE id=10", [])?;
                if bypass_check {
                    db.execute_batch("PRAGMA ignore_check_constraints = ON;")?;
                }
                let result = db.execute_batch(insert_sql);
                if bypass_check {
                    let _ = db.execute_batch("PRAGMA ignore_check_constraints = OFF;");
                }
                result?;
                Ok(())
            })
            .unwrap();

        let (list_status, list_body) = rpc(app.clone(), "tok-case", "tools/list", json!({})).await;
        assert_eq!(
            list_status,
            StatusCode::UNAUTHORIZED,
            "{label} tools/list: {list_body}"
        );
        let (init_status, init_body) = rpc(
            app.clone(),
            "tok-case",
            "initialize",
            json!({"protocolVersion":"2025-06-18"}),
        )
        .await;
        assert_eq!(
            init_status,
            StatusCode::UNAUTHORIZED,
            "{label} initialize: {init_body}"
        );
        for (tool, args) in [
            ("submit_result", submit("a")),
            ("report_progress", json!({"text":"should not save"})),
            ("report_blocked", json!({"reason":"should not save"})),
            (
                "memory_propose",
                json!({"kind":"decision","title":"t","content":"should not save"}),
            ),
        ] {
            let (call_status, call_body) = call(app.clone(), "tok-case", tool, args).await;
            assert_eq!(
                call_status,
                StatusCode::UNAUTHORIZED,
                "{label} tools/call {tool}: {call_body}"
            );
        }
        let (ping_status, _) = rpc(app.clone(), "tok-case", "ping", json!({})).await;
        assert_eq!(ping_status, StatusCode::UNAUTHORIZED, "{label} ping");
        assert_eq!(effect_counts(&store), before, "{label} mutated ledger");
    }
    // Verify malformed JSON on a live wrong-role turn also returns 401.
    store
        .write(|db| {
            db.execute("DELETE FROM turns WHERE id=10", [])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at) VALUES(10,'s',NULL,NULL,'hub','running','authorized','host','boot','tok-case','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let bad_req = Request::post("/mcp")
        .header("authorization", "Bearer tok-case")
        .body(Body::from("{not json"))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(bad_req).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(effect_counts(&store), before);

    // Malformed review_only value (outside 0/1) fails closed.
    store
        .write(|db| {
            db.execute("DELETE FROM turns WHERE id=10", [])?;
            db.execute_batch("PRAGMA ignore_check_constraints = ON;")?;
            let result = db.execute_batch(
                "UPDATE runs SET review_only=2 WHERE id='run';
                 INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(10,'w','run',1,'start','running','authorized','host','boot','tok-bad-review','now');",
            );
            let _ = db.execute_batch("PRAGMA ignore_check_constraints = OFF;");
            result?;
            Ok(())
        })
        .unwrap();
    let (status, _) = rpc(app, "tok-bad-review", "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(effect_counts(&store), before);
}

#[tokio::test]
async fn worker_endpoint_preserves_valid_run_modes_and_status_checks() {
    let (_dir, store, app) = fixture(None);
    store
        .write(|db| {
            db.execute("DELETE FROM turns WHERE id=5", [])?;
            db.execute("DELETE FROM turns WHERE id=1", [])?;
            Ok(())
        })
        .unwrap();

    for (idx, mode) in ["start", "correction", "retry", "worker_chat"]
        .into_iter()
        .enumerate()
    {
        let turn_id = 20 + idx as i64;
        let token = format!("tok-ok-{mode}");
        let tok_ref = token.clone();
        store
            .write(move |db| {
                db.execute("UPDATE turns SET status='completed' WHERE status='running' AND run_id='run'", [])?;
                db.execute(
                    "INSERT INTO turns(id,session_id,run_id,attempt_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                     VALUES(?1,'w','run',1,?2,'running','authorized','host','boot',?3,'now')",
                    rusqlite::params![turn_id, mode, tok_ref],
                )?;
                Ok(())
            })
            .unwrap();
        let (init_status, init_body) = rpc(
            app.clone(),
            &token,
            "initialize",
            json!({"protocolVersion":"2025-06-18"}),
        )
        .await;
        assert_eq!(init_status, StatusCode::OK, "{mode}: {init_body}");
        let (list_status, list_body) = rpc(app.clone(), &token, "tools/list", json!({})).await;
        assert_eq!(list_status, StatusCode::OK, "{mode}: {list_body}");
        let names = tool_names(&list_body);
        assert!(names.contains(&"commit_and_stage"), "{mode}: {names:?}");
        assert!(names.contains(&"submit_result"), "{mode}: {names:?}");
        assert!(names.contains(&"consult"), "{mode}: {names:?}");
        let (call_status, call_body) = call(
            app.clone(),
            &token,
            "report_progress",
            json!({"text":format!("ok {mode}")}),
        )
        .await;
        assert_eq!(call_status, StatusCode::OK, "{mode}: {call_body}");
        assert_eq!(call_body["result"]["isError"], false, "{mode}: {call_body}");
    }

    // Valid consult turn on an ordinary run retains read-only memory tools.
    store
        .write(|db| {
            db.execute("UPDATE turns SET status='completed' WHERE status='running' AND run_id='run'", [])?;
            db.execute(
                "INSERT INTO turns(id,session_id,run_id,attempt_id,parent_turn_id,mode,status,phase,host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES(30,'w','run',1,20,'consult','running','authorized','host','boot','tok-consult','now')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let (init_status, _) = rpc(
        app.clone(),
        "tok-consult",
        "initialize",
        json!({"protocolVersion":"2025-06-18"}),
    )
    .await;
    assert_eq!(init_status, StatusCode::OK);
    let (list_status, list_body) = rpc(app.clone(), "tok-consult", "tools/list", json!({})).await;
    assert_eq!(list_status, StatusCode::OK);
    assert_eq!(tool_names(&list_body), ["memory_brief", "memory_search"]);
    let (brief_status, brief_body) =
        call(app.clone(), "tok-consult", "memory_brief", json!({})).await;
    assert_eq!(brief_status, StatusCode::OK);
    assert_eq!(brief_body["result"]["isError"], false);

    // Existing empty nested review consult policy stays intact.
    store
        .write(|db| {
            db.execute("UPDATE runs SET review_only=1 WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    let (list_status, list_body) = rpc(app.clone(), "tok-consult", "tools/list", json!({})).await;
    assert_eq!(list_status, StatusCode::OK);
    assert_eq!(list_body["result"]["tools"], json!([]));
    let (_, denied_brief) = call(app.clone(), "tok-consult", "memory_brief", json!({})).await;
    assert_eq!(denied_brief["error"]["code"], -32601);

    // Existing status exclusions for done/failed runs and superseded/cancelled attempts.
    for (label, sql) in [
        ("attempt_superseded", "UPDATE runs SET review_only=0 WHERE id='run'; UPDATE attempts SET status='superseded' WHERE id=1;"),
        ("attempt_cancelled", "UPDATE attempts SET status='cancelled' WHERE id=1;"),
        ("run_done", "UPDATE attempts SET status='running' WHERE id=1; UPDATE runs SET status='done' WHERE id='run';"),
        ("run_failed", "UPDATE runs SET status='failed' WHERE id='run';"),
    ] {
        store.write(move |db| { db.execute_batch(sql)?; Ok(()) }).unwrap();
        let (status, _) = rpc(app.clone(), "tok-consult", "tools/list", json!({})).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{label}");
    }
}

#[test]
fn worker_tool_definitions_matches_role_expectations_and_fails_closed_on_inconsistent_flags() {
    use polyclave_adapters::mcp::worker_tool_definitions;

    let cases = [
        (
            false,
            false,
            false,
            vec![
                "memory_brief",
                "memory_search",
                "submit_result",
                "report_blocked",
                "report_progress",
                "consult",
                "memory_propose",
            ],
            Some(vec!["run_id", "branch", "sha"]),
        ),
        (
            false,
            true,
            false,
            vec![
                "memory_brief",
                "memory_search",
                "commit_and_stage",
                "submit_result",
                "report_blocked",
                "report_progress",
                "consult",
                "memory_propose",
            ],
            Some(vec!["run_id", "branch", "sha"]),
        ),
        (
            false,
            false,
            true,
            vec!["submit_result", "report_blocked", "report_progress"],
            Some(vec!["run_id", "branch", "report"]),
        ),
        (
            true,
            false,
            false,
            vec!["memory_brief", "memory_search"],
            None,
        ),
        (true, false, true, vec![], None),
    ];

    for (read_only, can_stage, review_only, expected_names, submit_req) in cases {
        let defs = worker_tool_definitions(read_only, can_stage, review_only);
        let names: Vec<_> = defs.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, expected_names);
        for tool in &defs {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        let submit = defs.iter().find(|t| t["name"] == "submit_result");
        match submit_req {
            Some(req) => {
                let got: Vec<_> = submit.unwrap()["inputSchema"]["required"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap())
                    .collect();
                assert_eq!(got, req);
            }
            None => assert!(submit.is_none()),
        }
    }

    // Inconsistent role capabilities fail closed.
    for (read_only, can_stage, review_only) in
        [(true, true, false), (true, true, true), (false, true, true)]
    {
        assert!(worker_tool_definitions(read_only, can_stage, review_only).is_empty());
    }
}

#[tokio::test]
async fn live_list_and_direct_calls_recheck_caller_rights_and_revocation() {
    let (_dir, store, app) = fixture(None);

    // Staging-capable worker sees exact 8 tools; foreign tool direct call denied.
    let (status, listed) = rpc(app.clone(), WORKER, "tools/list", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        tool_names(&listed),
        [
            "memory_brief",
            "memory_search",
            "commit_and_stage",
            "submit_result",
            "report_blocked",
            "report_progress",
            "consult",
            "memory_propose",
        ]
    );
    let (_, foreign) = call(app.clone(), WORKER, "runpod__create", json!({})).await;
    assert_eq!(foreign["error"]["code"], -32601);

    // Live transition to review_only drops memory/consult/staging immediately.
    store
        .write(|db| {
            db.execute("UPDATE runs SET review_only=1 WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    let (_, review_list) = rpc(app.clone(), WORKER, "tools/list", json!({})).await;
    assert_eq!(
        tool_names(&review_list),
        ["submit_result", "report_blocked", "report_progress"]
    );
    for (tool, args) in [
        ("memory_brief", json!({})),
        ("commit_and_stage", json!({"message": "blocked"})),
        ("consult", json!({"question": "blocked"})),
        (
            "memory_propose",
            json!({"kind":"decision","title":"t","content":"c"}),
        ),
    ] {
        let (_, body) = call(app.clone(), WORKER, tool, args).await;
        assert_eq!(body["error"]["code"], -32601, "{tool}: {body}");
    }

    // Restoring ordinary/staging state re-exposes the cached catalog unchanged.
    store
        .write(|db| {
            db.execute("UPDATE runs SET review_only=0 WHERE id='run'", [])?;
            Ok(())
        })
        .unwrap();
    let (_, restored) = rpc(app.clone(), WORKER, "tools/list", json!({})).await;
    assert_eq!(restored, listed);

    // Consult role lists only read-only memory tools and denies direct write calls.
    let (_, consult_list) = rpc(app.clone(), CONSULT, "tools/list", json!({})).await;
    assert_eq!(tool_names(&consult_list), ["memory_brief", "memory_search"]);
    for tool in [
        "commit_and_stage",
        "submit_result",
        "report_progress",
        "consult",
        "memory_propose",
    ] {
        let (_, body) = call(app.clone(), CONSULT, tool, json!({})).await;
        assert_eq!(body["error"]["code"], -32601, "consult {tool}: {body}");
    }

    // Revocation blocks list, initialize, and direct calls immediately with zero writes.
    let before = effect_counts(&store);
    store
        .write(|db| {
            db.execute("UPDATE turns SET mcp_revoked=1 WHERE id IN (1, 5)", [])?;
            Ok(())
        })
        .unwrap();
    for (token, tool, args) in [
        (WORKER, "report_progress", json!({"text": "after revoke"})),
        (WORKER, "submit_result", submit("a")),
        (CONSULT, "memory_brief", json!({})),
    ] {
        assert_eq!(
            rpc(app.clone(), token, "tools/list", json!({})).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            rpc(
                app.clone(),
                token,
                "initialize",
                json!({"protocolVersion":"2025-06-18"}),
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            call(app.clone(), token, tool, args).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(effect_counts(&store), before);
}

#[tokio::test]
async fn worker_memory_brief_keeps_an_early_constraint_behind_newer_receipts() {
    let (_dir, store, app) = fixture(None);
    let rule = "Deferring must never cancel the task, except on project deletion.";
    store
        .write(move |db| {
            let mut add = db.prepare(
                "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,status,created_by,created_at,updated_at)
                 VALUES(?1,'project','repo',?2,'Title',?3,'[]','verified','user',?4,?4)",
            )?;
            add.execute(["early", "constraint", rule, "2026-01-01"])?;
            for n in 0..55 {
                add.execute([
                    format!("receipt-{n:02}").as_str(),
                    "receipt",
                    "A later receipt",
                    &format!("2026-12-01T00:00:{n:02}"),
                ])?;
            }
            Ok(())
        })
        .unwrap();
    for token in [WORKER, CONSULT] {
        let (_, reply) = call(app.clone(), token, "memory_brief", json!({})).await;
        assert_eq!(reply["result"]["isError"], false, "{reply}");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(rule), "{text}");
        assert!(!text.contains("A later receipt"), "{text}");
    }
    let (_, refused) = call(app, WORKER, "memory_brief", json!({"query":"x"})).await;
    assert_eq!(refused["error"]["code"], -32602);
}
