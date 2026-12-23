//! F4: the prompts and tools a live Hub, Manager, Worker and Reviewer get read
//! memory through the D16 brief. Only the model behind the Hub is a fixture.
use super::*;
use polyclave_adapters::mcp::Mcp;
use polyclave_hub::provider::{
    FunctionCall, HubModelProvider, HubReply, HubRequest, ProviderEvent, ProviderFuture, Role,
    ToolCall,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::{broadcast, mpsc};

const RULE: &str = "Deferring must never cancel the task, except on project deletion.";

/// Asks for `memory_brief` once, then finishes. Every request is recorded.
struct AsksForMemory(mpsc::UnboundedSender<HubRequest>);
impl HubModelProvider for AsksForMemory {
    fn complete(
        &self,
        request: HubRequest,
        _events: broadcast::Sender<ProviderEvent>,
    ) -> ProviderFuture<'_> {
        let answered = request.messages.iter().any(|m| m.role == Role::Tool);
        self.0.send(request).unwrap();
        Box::pin(async move {
            Ok(HubReply {
                text: "ok".into(),
                calls: if answered {
                    vec![]
                } else {
                    vec![ToolCall {
                        id: "c1".into(),
                        kind: "function".into(),
                        function: FunctionCall {
                            name: "memory_brief".into(),
                            arguments: "{}".into(),
                        },
                    }]
                },
                ..Default::default()
            })
        })
    }
}

/// One early rule, one note on the ledger, then more receipts than the old
/// Hub page (50) and the old Worker page (12) held.
fn fill(fix: &Fixture) {
    fix.memory(
        "early",
        &fix.repo,
        "constraint",
        "Defer is not cancel",
        RULE,
        json!([]),
    );
    fix.memory(
        "on-topic",
        &fix.repo,
        "pitfall",
        "Ledger note",
        "The ledger is opened in src/db.rs",
        json!([]),
    );
    let repo = fix.repo.clone();
    fix.hub
        .store
        .write(move |db| {
            for n in 0..55 {
                db.execute(
                    "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,
                       status,created_by,created_at,updated_at)
                     VALUES(?1,'project',?2,'receipt','Checks passed','A later receipt','[]',
                       'verified','host',?3,?3)",
                    params![format!("receipt-{n:02}"), repo, format!("2026-12-{n:03}")],
                )?;
            }
            Ok(())
        })
        .unwrap();
}

/// Sends a message through the HTTP API and returns the two model requests.
async fn turn(fix: &Fixture, session: &str) -> [HubRequest; 2] {
    let (seen, mut requests) = mpsc::unbounded_channel();
    fix.hub.set_test_provider(Arc::new(AsksForMemory(seen)));
    fix.ok(
        &format!("/api/sessions/{session}/messages"),
        &json!({"request_id": "ask", "text": "Change src/db.rs"}),
    )
    .await;
    let mut next = async || {
        tokio::time::timeout(Duration::from_secs(20), requests.recv())
            .await
            .expect("the turn reached the model")
            .unwrap()
    };
    [next().await, next().await]
}

#[tokio::test]
async fn live_hub_prompt_and_memory_brief_tool_keep_an_early_constraint() {
    let fix = Fixture::new().await;
    fill(&fix);
    let [first, second] = turn(&fix, "hub").await;
    let prompt = &first.messages[0];
    assert_eq!(prompt.role, Role::System);
    let tool = second
        .messages
        .iter()
        .find(|m| m.role == Role::Tool)
        .unwrap();
    for (what, text) in [("prompt", &prompt.content), ("tool", &tool.content)] {
        assert!(text.contains(RULE), "{what}: {text}");
        assert!(text.contains("src/db.rs"), "{what}: {text}");
        assert!(!text.contains("A later receipt"), "{what}: {text}");
    }
    assert!(prompt
        .content
        .contains("<project_memory_brief role=\"hub\">"));
    fix.hub.close().await;
}

#[tokio::test]
async fn live_manager_memory_brief_holds_its_own_private_notes_only() {
    let fix = Fixture::new().await;
    fill(&fix);
    let repo = fix.repo.clone();
    fix.hub
        .store
        .write(move |db| {
            for owner in ["manager-1", "manager-2"] {
                db.execute(
                    "INSERT INTO memory_items(id,scope,repo_cwd,kind,title,content,tags_json,
                       evidence_json,status,created_by,created_at,updated_at)
                     VALUES(?1,'project',?2,'decision','Note',?1,'[\"private_note\"]',
                       ?3,'verified','claude','2026','2026')",
                    params![
                        format!("note-of-{owner}"),
                        repo,
                        json!({"owner_id": owner}).to_string()
                    ],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let [first, _] = turn(&fix, "manager-1").await;
    let prompt = &first.messages[0].content;
    assert!(prompt.contains("role=\"manager\""), "{prompt}");
    assert!(prompt.contains(RULE), "{prompt}");
    assert!(prompt.contains("note-of-manager-1"), "{prompt}");
    assert!(!prompt.contains("note-of-manager-2"), "{prompt}");
    fix.hub.close().await;
}

#[tokio::test]
async fn live_worker_mcp_memory_brief_keeps_an_early_constraint() {
    let fix = Fixture::new().await;
    fill(&fix);
    let repo = fix.repo.clone();
    fix.hub
        .store
        .write(move |db| {
            // A worker session owns one Run, and the shared fixture's Run has `worker-1`.
            db.execute(
                "INSERT INTO sessions(id,name,role,repo_cwd,profile_id,provider_model,created_at)
                 VALUES('worker-run','worker-run','worker',?1,'api','m1','now')",
                [&repo],
            )?;
            db.execute(
                "INSERT INTO tickets(id,hub_session_id,repo_cwd,title,mandate_json,source_kind,
                   status,created_at,updated_at)
                 VALUES('t','hub',?1,'Ledger','{}','explicit_user','active','now','now')",
                [&repo],
            )?;
            db.execute(
                "INSERT INTO runs(id,ticket_id,hub_session_id,worker_session_id,request_id,
                   repo_cwd,vendor,instructions,mirror_remote,base_branch,base_sha,status,
                   current_attempt,created_at,updated_at)
                 VALUES('run','t','hub','worker-run','r',?1,'codex','Change src/db.rs','mirror',
                   'main','base','running',1,'now','now')",
                [&repo],
            )?;
            // The shared fixture already owns an attempt, so take the id SQLite gives.
            db.execute(
                "INSERT INTO attempts(run_id,attempt_no,branch,worktree_path,status,created_at)
                 VALUES('run',1,'agent/run/a1','worktree','running','now')",
                [],
            )?;
            let attempt_id = db.last_insert_rowid();
            db.execute(
                "INSERT INTO turns(session_id,run_id,attempt_id,mode,status,phase,
                   host_instance_id,boot_epoch,mcp_token,started_at)
                 VALUES('worker-run','run',?1,'start','running','authorized','fixture-host',
                   'boot','worker-token','now')",
                [attempt_id],
            )?;
            Ok(())
        })
        .unwrap();
    // The endpoint as `main` builds it, without the loopback socket.
    let mcp = Mcp::new(
        fix.hub.store.clone(),
        "fixture-host",
        Arc::new(fix.hub.runs.clone()),
    )
    .router();
    let call = async || {
        let request = Request::post("/mcp")
            .header("authorization", "Bearer worker-token")
            .body(Body::from(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
                    "params":{"name":"memory_brief","arguments":{}}})
                .to_string(),
            ))
            .unwrap();
        let response = mcp.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let reply = call().await;
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("role=\"worker\""), "{text}");
    assert!(text.contains(RULE), "{text}");
    assert!(text.contains("The ledger is opened"), "{text}");
    assert!(!text.contains("A later receipt"), "{text}");

    // A review-only Run is still refused the tool altogether.
    fix.hub
        .store
        .write(|db| {
            db.execute("UPDATE runs SET review_only=1", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(call().await["error"]["code"], -32601);
    fix.hub.close().await;
}
